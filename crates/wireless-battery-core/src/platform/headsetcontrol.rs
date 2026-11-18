//! Optional pinned HeadsetControl executable, run without a shell and with bounded output/time.
use crate::{
    device::{DeviceStatus, PollContext},
    drivers::system::headsetcontrol::parse,
};
use std::{
    collections::BTreeSet,
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{Pipes::PeekNamedPipe, Threading::CREATE_NO_WINDOW},
};
type Devices = Vec<(u16, u16, DeviceStatus)>;
#[derive(Default)]
pub struct HeadsetControl {
    devices: Devices,
    updated: Option<Instant>,
    running: Option<Receiver<Devices>>,
}
fn find_exe() -> Option<PathBuf> {
    if let Ok(path) = std::env::current_exe() {
        let local = path.with_file_name("headsetcontrol.exe");
        if local.is_file() {
            return Some(local);
        }
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|p| p.join("headsetcontrol.exe"))
            .find(|p| p.is_file())
    })
}
fn run(exe: &Path, id: Option<(u16, u16)>, deadline: Instant) -> Vec<u8> {
    let mut command = Command::new(exe);
    command
        .args(["-b", "-o", "json", "--timeout", "1500"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    if let Some((vid, pid)) = id {
        command.args(["--device", &format!("{vid:04x}:{pid:04x}")]);
    }
    let Ok(mut child) = command.spawn() else {
        return Vec::new();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Vec::new();
    };
    let mut bytes = Vec::new();
    let mut failed = false;
    loop {
        if Instant::now() >= deadline {
            failed = true;
            break;
        }
        let mut available = 0;
        // SAFETY: stdout owns this pipe handle throughout PeekNamedPipe and subsequent reads.
        let live = unsafe {
            PeekNamedPipe(
                stdout.as_raw_handle() as HANDLE,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        } != 0;
        if available > 0 {
            let mut buf = [0u8; 4096];
            let size = (available as usize).min(buf.len());
            match stdout.read(&mut buf[..size]) {
                Ok(0) | Err(_) => break,
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
            }
            if bytes.len() > 1024 * 1024 {
                failed = true;
                break;
            }
            continue;
        }
        if !live {
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    failed = true;
                }
                break;
            }
            Err(_) => {
                failed = true;
                break;
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
        }
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    if failed { Vec::new() } else { bytes }
}
fn refresh(exe: PathBuf, filter: Option<Vec<(u16, u16)>>) -> Devices {
    let deadline = Instant::now() + Duration::from_secs(30);
    match filter {
        None => parse(&run(&exe, None, deadline)),
        Some(ids) => ids
            .into_iter()
            .take_while(|_| Instant::now() < deadline)
            .flat_map(|id| parse(&run(&exe, Some(id), deadline)))
            .collect(),
    }
}
impl HeadsetControl {
    pub fn poll(&mut self, ctx: &mut PollContext<'_>, ignored: &BTreeSet<(u16, u16)>) {
        let Some(exe) = find_exe() else {
            return;
        };
        if let Some(rx) = &self.running {
            match rx.try_recv() {
                Ok(devices) => {
                    self.devices = devices;
                    self.updated = Some(Instant::now());
                    self.running = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.running = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // HeadsetControl's normal --device VID:PID restricts enumeration itself. When an ignore
        // list is active, never invoke an unrestricted external scan.
        let filter = (!ignored.is_empty()).then(|| {
            ctx.colls
                .iter()
                .filter(|c| {
                    !ctx.is_claimed(c.vid, c.pid)
                        && !ignored.contains(&(c.vid, c.pid))
                        && c.vid != 0
                        && c.pid != 0
                })
                .map(|c| (c.vid, c.pid))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        });
        if self.updated.is_none() {
            self.devices = refresh(exe, filter);
            self.updated = Some(Instant::now());
        } else if self.running.is_none()
            && self
                .updated
                .is_some_and(|t| t.elapsed() > Duration::from_secs(50))
        {
            let (tx, rx) = mpsc::channel();
            self.running = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(refresh(exe, filter));
            });
        }
        for (vid, pid, s) in &self.devices {
            if !ctx.is_claimed(*vid, *pid) && !ignored.contains(&(*vid, *pid)) {
                ctx.add(s.clone(), *vid, *pid);
            }
        }
    }
}

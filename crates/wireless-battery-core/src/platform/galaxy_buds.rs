//! Passive Galaxy Buds RFCOMM status reader with bounded connect/read deadlines.
use super::bluetooth;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    drivers::system::galaxy_buds::{Status, find_status},
};
use std::{
    mem::size_of,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{Devices::Bluetooth::*, Networking::WinSock::*},
    core::GUID,
};
const SERVICES: &[(GUID, bool)] = &[
    (
        GUID::from_u128(0x2e73a4ad_332d_41fc_90e2_16bef06523f2),
        false,
    ),
    (
        GUID::from_u128(0x00001101_0000_1000_8000_00805f9b34fb),
        false,
    ),
    (
        GUID::from_u128(0x00001102_0000_1000_8000_00805f9b34fd),
        true,
    ),
];
struct Socket(SOCKET);
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.0);
        }
    }
}
struct Winsock;
impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe {
            WSACleanup();
        }
    }
}
fn wait(socket: SOCKET, write: bool, millis: u32) -> bool {
    let mut set = FD_SET {
        fd_count: 1,
        ..Default::default()
    };
    set.fd_array[0] = socket;
    let mut err = set;
    let tv = TIMEVAL {
        tv_sec: (millis / 1000) as i32,
        tv_usec: ((millis % 1000) * 1000) as i32,
    };
    let result = unsafe {
        select(
            0,
            if write { null_mut() } else { &mut set },
            if write { &mut set } else { null_mut() },
            &mut err,
            &tv,
        )
    };
    result > 0 && set.fd_count > 0 && err.fd_count == 0
}
fn read_status(address: u64, service: GUID, legacy: bool) -> Option<Status> {
    let raw = unsafe { socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
    if raw == INVALID_SOCKET {
        return None;
    }
    let socket = Socket(raw);
    let mut nonblocking = 1u32;
    if unsafe { ioctlsocket(socket.0, FIONBIO, &mut nonblocking) } != 0 {
        return None;
    }
    let addr = SOCKADDR_BTH {
        addressFamily: AF_BTH,
        btAddr: address,
        serviceClassId: service,
        port: 0,
    };
    if unsafe {
        connect(
            socket.0,
            (&addr as *const SOCKADDR_BTH).cast(),
            size_of::<SOCKADDR_BTH>() as i32,
        )
    } != 0
    {
        if unsafe { WSAGetLastError() } != WSAEWOULDBLOCK || !wait(socket.0, true, 4000) {
            return None;
        }
        let mut error = 0i32;
        let mut length = size_of::<i32>() as i32;
        if unsafe {
            getsockopt(
                socket.0,
                SOL_SOCKET,
                SO_ERROR,
                (&mut error as *mut i32).cast(),
                &mut length,
            )
        } != 0
            || error != 0
        {
            return None;
        }
    }
    let end = Instant::now() + Duration::from_secs(3);
    let mut bytes = Vec::new();
    let mut found = None;
    while bytes.len() < 8192 {
        let remaining = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        if remaining == 0 || !wait(socket.0, false, remaining) {
            break;
        }
        let mut chunk = [0u8; 512];
        let n = unsafe { recv(socket.0, chunk.as_mut_ptr(), chunk.len() as i32, 0) };
        if n <= 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n as usize]);
        found = find_status(&bytes, legacy);
        if found.is_some() {
            break;
        }
    }
    found
}
fn pct(p: Option<u8>) -> String {
    p.map_or_else(|| "-".into(), |p| format!("{p}%"))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let devices: Vec<_> = bluetooth::nodes()
        .into_iter()
        .filter(|n| {
            n.instance.starts_with("BTHENUM\\DEV_")
                && n.connected == Some(true)
                && n.name.to_lowercase().contains("buds")
        })
        .collect();
    if devices.is_empty() {
        return;
    }
    let mut wsa = WSADATA::default();
    if unsafe { WSAStartup(0x0202, &mut wsa) } != 0 {
        return;
    }
    let _wsa = Winsock;
    for node in devices {
        let Some(hex) = node.instance.get(12..24) else {
            continue;
        };
        let Ok(address) = u64::from_str_radix(hex, 16) else {
            continue;
        };
        if address == 0 {
            continue;
        }
        let Some(status) = SERVICES
            .iter()
            .find_map(|&(uuid, legacy)| read_status(address, uuid, legacy))
        else {
            continue;
        };
        let mut s = DeviceStatus::new(format!("galaxybuds:{hex}"), node.name, DeviceKind::Headset);
        s.via = "Bluetooth".into();
        s.percent = match (status.left, status.right) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        s.detail = format!("L {}, R {}", pct(status.left), pct(status.right));
        if status.case.is_some() {
            s.detail.push_str(&format!(", case {}", pct(status.case)));
        }
        s.grace_secs = 180;
        ctx.out.push(s);
    }
}

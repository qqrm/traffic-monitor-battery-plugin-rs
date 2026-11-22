//! One process-lifetime worker, with coalesced requests and a copy-only snapshot.
//!
//! TrafficMonitor has no unload callback. Before starting any background work, the DLL
//! is pinned with GetModuleHandleExW. The operating system reclaims it on process exit;
//! no Rust code or destructor is run from DllMain and no loader-lock join is attempted.
use crate::{
    abi::{WbOptions, WbSlot, WbSnapshot, write_text},
    config::Config,
    model::{Model, preview_devices},
};
use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

pub static RUNTIME: OnceLock<Runtime> = OnceLock::new();

#[derive(Debug)]
pub enum Error {
    Invalid(String),
    NotReady(String),
    Io(io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::NotReady(message) => formatter.write_str(message),
            Self::Io(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn poisoned() -> Error {
    Error::Io(io::Error::other("battery plugin state lock was poisoned"))
}

struct State {
    config: Config,
    directory: Option<PathBuf>,
    model: Model,
    generation: u64,
    persistence_error: String,
    operation_error: String,
}

impl Default for State {
    fn default() -> Self {
        let config = Config::default();
        let model = Model::new(&config);
        Self {
            config,
            directory: None,
            model,
            generation: 0,
            persistence_error: String::new(),
            operation_error: String::new(),
        }
    }
}

struct Shared {
    state: Mutex<State>,
    /// Serializes disk configuration updates without blocking snapshot copies on I/O.
    config_io: Mutex<()>,
    force: AtomicBool,
    started: Instant,
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    fn error(&self, message: impl Into<String>) {
        if let Ok(mut state) = self.state.lock() {
            state.model.fail(message);
        }
    }
}

pub struct Runtime {
    shared: Arc<Shared>,
    worker: Mutex<Option<SyncSender<()>>>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                config_io: Mutex::new(()),
                force: AtomicBool::new(false),
                started: Instant::now(),
            }),
            worker: Mutex::new(None),
        }
    }
}

impl Runtime {
    pub fn snapshot(&self) -> WbSnapshot {
        match self.shared.state.lock() {
            Ok(state) => {
                let slots = state
                    .model
                    .slots(self.shared.now_ms(), state.config.poll_interval_secs);
                let mut snapshot = WbSnapshot {
                    revision: state.model.revision,
                    slots: std::array::from_fn(|index| WbSlot::from(&slots[index])),
                    ..WbSnapshot::default()
                };
                let mut tooltip = state.model.tooltip(&slots);
                let error = if !state.operation_error.is_empty() {
                    &state.operation_error
                } else if state.persistence_error.is_empty() {
                    &state.model.error
                } else {
                    &state.persistence_error
                };
                if !state.persistence_error.is_empty() || !state.operation_error.is_empty() {
                    tooltip.push_str(&format!("\nConfiguration error: {error}"));
                }
                write_text(&mut snapshot.tooltip, &tooltip);
                write_text(&mut snapshot.error, error);
                snapshot
            }
            Err(_) => {
                let mut snapshot = WbSnapshot::default();
                write_text(&mut snapshot.error, &poisoned().to_string());
                write_text(
                    &mut snapshot.tooltip,
                    "Battery plugin state unavailable; restart TrafficMonitor",
                );
                snapshot
            }
        }
    }

    pub fn record_error(&self, message: impl Into<String>) {
        // A rejected option or invalid caller buffer is not a failed device scan.
        // Keep last successful readings intact while surfacing the operation error.
        if let Ok(mut state) = self.shared.state.lock() {
            state.operation_error = message.into();
        }
    }

    pub fn options(&self) -> Result<WbOptions, Error> {
        let state = self.shared.state.lock().map_err(|_| poisoned())?;
        Ok(WbOptions {
            poll_interval_secs: state.config.poll_interval_secs,
            preview: u32::from(state.config.preview),
            show_percent: u32::from(state.config.show_percent),
            ..WbOptions::default()
        })
    }

    pub fn configure(&self, directory: PathBuf) -> Result<(), Error> {
        if !directory.is_absolute() {
            return Err(Error::Invalid(
                "configuration directory must be absolute".into(),
            ));
        }
        let _io = self.shared.config_io.lock().map_err(|_| poisoned())?;
        {
            let state = self.shared.state.lock().map_err(|_| poisoned())?;
            if state.directory.as_ref() == Some(&directory) {
                return Ok(());
            }
        }
        let config = Config::load(&directory)?;
        let mut model = Model::new(&config);
        if config.preview {
            model.update(preview_devices(), self.shared.now_ms());
        }
        {
            let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
            state.config = config;
            state.directory = Some(directory);
            state.model = model;
            state.generation = state.generation.saturating_add(1);
            state.persistence_error.clear();
            state.operation_error.clear();
        }
        self.signal(true)
    }

    pub fn set_options(&self, options: WbOptions) -> Result<(), Error> {
        let _io = self.shared.config_io.lock().map_err(|_| poisoned())?;
        let (mut config, directory) = self.config_for_update()?;
        let old_preview = config.preview;
        config.poll_interval_secs = options.poll_interval_secs;
        config.preview = options.preview != 0;
        config.show_percent = options.show_percent != 0;
        config
            .validate()
            .map_err(|error| Error::Invalid(error.to_string()))?;
        config.save(&directory)?;
        {
            let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
            if old_preview != config.preview {
                state.model = Model::new(&config);
                if config.preview {
                    state.model.update(preview_devices(), self.shared.now_ms());
                }
            }
            state.config = config;
            state.generation = state.generation.saturating_add(1);
            state.persistence_error.clear();
            state.operation_error.clear();
        }
        self.signal(true)
    }

    pub fn hidden_keys(&self) -> Result<Vec<String>, Error> {
        let state = self.shared.state.lock().map_err(|_| poisoned())?;
        Ok(state.config.hidden_keys.clone())
    }

    /// Persist the user's per-device show/hide choices from the options dialog.
    /// Each entry is a stable device key (WbSlot.key).
    pub fn set_hidden(&self, keys: &[String]) -> Result<(), Error> {
        let _io = self.shared.config_io.lock().map_err(|_| poisoned())?;
        let (mut config, directory) = self.config_for_update()?;
        config.hidden_keys = keys.to_vec();
        config
            .validate()
            .map_err(|error| Error::Invalid(error.to_string()))?;
        config.save(&directory)?;
        {
            let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
            state.model.set_hidden(&config.hidden_keys);
            state.config = config;
            state.generation = state.generation.saturating_add(1);
            state.persistence_error.clear();
        }
        self.signal(false)
    }

    pub fn reset_bindings(&self) -> Result<(), Error> {
        let _io = self.shared.config_io.lock().map_err(|_| poisoned())?;
        let (mut config, directory) = self.config_for_update()?;
        config.bindings.fill(None);
        config.save(&directory)?;
        {
            let mut state = self.shared.state.lock().map_err(|_| poisoned())?;
            state.model = Model::new(&config);
            if config.preview {
                state.model.update(preview_devices(), self.shared.now_ms());
            }
            state.config = config;
            state.generation = state.generation.saturating_add(1);
            state.persistence_error.clear();
            state.operation_error.clear();
        }
        self.signal(true)
    }

    fn config_for_update(&self) -> Result<(Config, PathBuf), Error> {
        let state = self.shared.state.lock().map_err(|_| poisoned())?;
        let directory = state.directory.clone().ok_or_else(|| {
            Error::NotReady("TrafficMonitor has not supplied a configuration directory".into())
        })?;
        Ok((state.config.clone(), directory))
    }

    /// Tick starts one worker, then performs only a bounded coalesced channel operation.
    pub fn tick(&self, force: bool) -> Result<(), Error> {
        self.tick_with(force, worker_main)
    }

    fn tick_with(
        &self,
        force: bool,
        run: impl FnOnce(&Shared, Receiver<()>) -> Result<(), Error> + Send + 'static,
    ) -> Result<(), Error> {
        self.config_for_update()?;
        let mut worker = self.worker.lock().map_err(|_| poisoned())?;
        if worker.is_none() {
            pin_module()?;
            let (sender, receiver) = mpsc::sync_channel(1);
            let shared = Arc::clone(&self.shared);
            thread::Builder::new()
                .name("tm-battery-poll".into())
                .spawn(move || {
                    let result = catch_unwind(AssertUnwindSafe(|| run(&shared, receiver)));
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => shared.error(error.to_string()),
                        Err(_) => {
                            shared.error("Battery device worker panicked; restart TrafficMonitor")
                        }
                    }
                })?;
            *worker = Some(sender);
        }
        if force {
            self.shared.force.store(true, Ordering::Release);
        }
        if let Some(sender) = &*worker {
            match sender.try_send(()) {
                Ok(()) | Err(TrySendError::Full(())) => Ok(()),
                Err(TrySendError::Disconnected(())) => Err(Error::NotReady(
                    "Battery device worker stopped; restart TrafficMonitor".into(),
                )),
            }
        } else {
            Err(Error::NotReady(
                "Battery device worker could not start".into(),
            ))
        }
    }

    /// Configuration may arrive before DataRequired; never spawn a worker in GetInstance.
    fn signal(&self, force: bool) -> Result<(), Error> {
        if force {
            self.shared.force.store(true, Ordering::Release);
        }
        let worker = self.worker.lock().map_err(|_| poisoned())?;
        if let Some(sender) = &*worker {
            match sender.try_send(()) {
                Ok(()) | Err(TrySendError::Full(())) => {}
                Err(TrySendError::Disconnected(())) => {
                    return Err(Error::NotReady(
                        "Battery device worker stopped; restart TrafficMonitor".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn worker_main(shared: &Shared, receiver: Receiver<()>) -> Result<(), Error> {
    #[cfg(windows)]
    let mut engine =
        wireless_battery::model::Engine::new(wireless_battery::platform::hid::WindowsHid)
            .with_native();
    worker_loop(shared, receiver, |_config| {
        #[cfg(windows)]
        {
            engine.ignored = wireless_battery::model::parse_ignored(&_config.ignored_devices);
            engine.poll()
        }
        #[cfg(not(windows))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Native battery discovery requires Windows",
            ))
        }
    })
}

// The scheduler, generation check and publication path are shared by native
// discovery and controlled transport tests. Only the device I/O is substituted.
fn worker_loop(
    shared: &Shared,
    receiver: Receiver<()>,
    mut poll: impl FnMut(&Config) -> io::Result<Vec<wireless_battery::device::DeviceStatus>>,
) -> Result<(), Error> {
    let mut next_poll = Instant::now();
    loop {
        let forced = shared.force.swap(false, Ordering::AcqRel);
        if forced || Instant::now() >= next_poll {
            let (config, generation) = {
                let state = shared.state.lock().map_err(|_| poisoned())?;
                (state.config.clone(), state.generation)
            };
            let result = if config.preview {
                Ok(preview_devices())
            } else {
                poll(&config)
            };
            // Configuration writes and adoption of new bindings share one I/O lock. A
            // poll started under an older configuration is discarded after an option change.
            let _io = shared.config_io.lock().map_err(|_| poisoned())?;
            let pending_save = {
                let mut state = shared.state.lock().map_err(|_| poisoned())?;
                if generation != state.generation {
                    shared.force.store(true, Ordering::Release);
                    None
                } else {
                    match result {
                        Ok(devices) => {
                            state.model.update(devices, shared.now_ms());
                            state.operation_error.clear();
                        }
                        Err(error) => state.model.fail(format!("Device scan failed: {error}")),
                    }
                    if !config.preview
                        && (state.config.bindings != state.model.bindings
                            || !state.persistence_error.is_empty())
                    {
                        state.config.bindings = state.model.bindings.clone();
                        state
                            .directory
                            .clone()
                            .map(|directory| (state.config.clone(), directory))
                    } else {
                        None
                    }
                }
            };
            if let Some((updated, directory)) = pending_save {
                let saved = updated.save(&directory);
                let mut state = shared.state.lock().map_err(|_| poisoned())?;
                state.persistence_error = saved.err().map_or_else(String::new, |error| {
                    format!("Could not save device slot assignments: {error}")
                });
            }
            next_poll = Instant::now() + Duration::from_secs(u64::from(config.poll_interval_secs));
        }
        if shared.force.load(Ordering::Acquire) {
            continue;
        }
        let wait = next_poll.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(wait) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

#[cfg(windows)]
fn pin_module() -> Result<(), Error> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    // SAFETY: FROM_ADDRESS interprets this argument as a code address, not a string.
    // This function lives in the same DLL as every Rust worker and the C++ adapter.
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            pin_module as *const () as *const u16,
            &mut module,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error().into())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn pin_module() -> Result<(), Error> {
    Ok(())
}

#[cfg(test)]
#[path = "runtime_contract_tests.rs"]
mod contract_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{abi::ABI_VERSION, config::CONFIG_FILE};

    fn temporary() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tm-battery-runtime-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn options_and_preview_roundtrip_without_starting_hardware_worker() {
        let runtime = Runtime::default();
        let dir = temporary();
        runtime.configure(dir.clone()).unwrap();
        runtime
            .set_options(WbOptions {
                abi_version: ABI_VERSION,
                poll_interval_secs: 30,
                preview: 1,
                show_percent: 0,
            })
            .unwrap();
        assert_eq!(runtime.snapshot().slots[0].percent, 72);
        assert!(runtime.worker.lock().unwrap().is_none());
        assert!(Config::load(&dir).unwrap().preview);
        runtime.set_options(WbOptions::default()).unwrap();
        assert_eq!(runtime.snapshot().slots[0].percent, -1);
        assert!(
            Config::load(&dir)
                .unwrap()
                .bindings
                .iter()
                .all(Option::is_none)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_file_is_visible_and_never_overwritten_by_defaults() {
        let runtime = Runtime::default();
        let dir = temporary();
        std::fs::write(dir.join(CONFIG_FILE), "not-json").unwrap();
        assert!(runtime.configure(dir.clone()).is_err());
        assert!(runtime.set_options(WbOptions::default()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(),
            "not-json"
        );
        assert!(runtime.worker.lock().unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn worker_requests_are_coalesced_and_preview_is_explicit() {
        let runtime = Runtime::default();
        let dir = temporary();
        let config = Config {
            preview: true,
            ..Config::default()
        };
        config.save(&dir).unwrap();
        runtime.configure(dir.clone()).unwrap();
        for _ in 0..1000 {
            runtime.tick(false).unwrap();
        }
        assert_eq!(runtime.snapshot().slots[0].percent, 72);
        // Dropping this local test runtime closes the channel; production uses OnceLock.
        drop(runtime);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

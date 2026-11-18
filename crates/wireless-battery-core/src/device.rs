use crate::hid::{AccessMode, HidBackend, HidCollection, HidIo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    #[default]
    Other,
    Mouse,
    Headset,
    Keyboard,
    Gamepad,
    Phone,
}

/// A device reading with a stable identity across polling cycles.
///
/// An unknown battery level is represented by `None`, not zero. Keep that distinction
/// when rendering or serializing telemetry; `Some(0)` means a measured empty battery.
///
/// ```
/// use wireless_battery::device::{DeviceKind, DeviceStatus};
///
/// let mut reading = DeviceStatus::new("mouse:receiver-1", "Wireless mouse", DeviceKind::Mouse);
/// assert!(reading.percent.is_none());
/// let unknown = serde_json::to_value(&reading)?;
/// assert!(unknown["percent"].is_null());
///
/// reading.percent = Some(0);
/// let empty = serde_json::to_value(&reading)?;
/// assert_eq!(empty["percent"], 0);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceStatus {
    pub key: String,
    pub name: String,
    pub via: String,
    pub kind: DeviceKind,
    pub percent: Option<u8>,
    pub detail: String,
    pub level_text: String,
    pub charging: bool,
    pub asleep: bool,
    pub connected: bool,
    pub millivolts: u32,
    pub grace_secs: u64,
    pub vid: u16,
}
impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            via: String::new(),
            kind: DeviceKind::Other,
            percent: None,
            detail: String::new(),
            level_text: String::new(),
            charging: false,
            asleep: false,
            connected: true,
            millivolts: 0,
            grace_secs: 0,
            vid: 0,
        }
    }
}
impl DeviceStatus {
    /// Start an unknown reading using the default wireless receiver connection label.
    pub fn new(key: impl Into<String>, name: impl Into<String>, kind: DeviceKind) -> Self {
        Self {
            key: key.into(),
            name: name.into(),
            kind,
            via: "2.4 GHz receiver".into(),
            ..Self::default()
        }
    }
}

/// State survives polls, but belongs to a single engine (never process-global).
#[derive(Default)]
pub struct DriverMemory {
    pub handles: HashMap<String, Box<dyn HidIo>>,
    pub cached: HashMap<String, (u64, DeviceStatus)>,
    pub numbers: HashMap<String, u64>,
    pub bytes: HashMap<String, Vec<u8>>,
}
pub struct PollContext<'a> {
    pub colls: Vec<HidCollection>,
    pub ignored: &'a BTreeSet<(u16, u16)>,
    pub claimed: BTreeSet<(u16, u16)>,
    pub bt_containers: BTreeSet<String>,
    pub out: Vec<DeviceStatus>,
    pub backend: &'a dyn HidBackend,
    pub memory: &'a mut DriverMemory,
    pub now_ms: u64,
}
impl PollContext<'_> {
    pub fn is_claimed(&self, vid: u16, pid: u16) -> bool {
        self.claimed.contains(&(vid, pid))
    }
    pub fn claim(&mut self, vid: u16, pid: u16) {
        self.claimed.insert((vid, pid));
    }
    pub fn add(&mut self, mut status: DeviceStatus, vid: u16, pid: u16) {
        if status.vid == 0 {
            status.vid = vid;
        }
        self.out.push(status);
        self.claim(vid, pid);
    }
    pub fn products(&self, vid: u16) -> Vec<(u16, u16)> {
        self.colls
            .iter()
            .filter(|c| c.vid == vid && !self.is_claimed(c.vid, c.pid))
            .map(|c| (c.vid, c.pid))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub fn find(
        &self,
        vid: u16,
        pid: u16,
        pred: impl Fn(&HidCollection) -> bool,
    ) -> Vec<HidCollection> {
        self.colls
            .iter()
            .filter(|c| c.vid == vid && c.pid == pid && pred(c))
            .cloned()
            .collect()
    }
    pub fn open(&self, c: &HidCollection, access: AccessMode) -> std::io::Result<Box<dyn HidIo>> {
        self.backend.open(c, access)
    }
}

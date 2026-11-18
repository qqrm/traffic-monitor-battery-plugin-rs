//! HID operations use hidapi's report-ID convention; platform code owns all handles.
use crate::device::DeviceKind;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidCollection {
    pub path: String,
    pub product: String,
    pub vid: u16,
    pub pid: u16,
    pub iface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub in_len: usize,
    pub out_len: usize,
    pub feature_len: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessMode {
    ReadWrite,
    ReadOnly,
    FeatureOnly,
}
pub trait HidIo: Send {
    fn delay(&mut self, millis: u32) {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(millis)));
    }
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.write_timeout(data, 500)
    }
    fn write_timeout(&mut self, data: &[u8], timeout_ms: u32) -> io::Result<()>;
    fn read(&mut self, timeout_ms: u32) -> io::Result<Vec<u8>>;
    fn set_feature(&mut self, data: &[u8]) -> io::Result<()>;
    fn get_feature(&mut self, report_id: u8) -> io::Result<Vec<u8>>;
    fn get_input_report(&mut self, report_id: u8) -> io::Result<Vec<u8>>;
    fn set_output_and_read(&mut self, data: &[u8], timeout_ms: u32) -> io::Result<Vec<u8>>;
    fn flush(&mut self);
    fn get_feature_byte(&mut self, report_id: u8) -> io::Result<u8> {
        self.get_feature(report_id)?
            .get(1)
            .copied()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short feature report"))
    }
}
pub trait HidBackend: Send + Sync {
    fn enumerate(&self) -> io::Result<Vec<HidCollection>>;
    fn open(&self, collection: &HidCollection, access: AccessMode) -> io::Result<Box<dyn HidIo>>;
}
pub fn clamp100(value: i32) -> u8 {
    value.clamp(0, 100) as u8
}
/// Convert a vendor's raw battery range into a bounded percentage.
///
/// Values outside the range saturate at an endpoint. An empty or reversed range
/// falls back to clamping the input directly; the calculation never divides by zero.
///
/// ```
/// use wireless_battery::hid::map_to100;
///
/// assert_eq!(map_to100(30, 10, 50), 50);
/// assert_eq!(map_to100(-1, 10, 50), 0);
/// assert_eq!(map_to100(255, 10, 50), 100);
/// assert_eq!(map_to100(42, 10, 10), 42);
/// ```
pub fn map_to100(value: i32, lo: i32, hi: i32) -> u8 {
    if hi <= lo {
        return clamp100(value);
    }
    clamp100(
        ((i64::from(value) - i64::from(lo)) * 100 / (i64::from(hi) - i64::from(lo))).clamp(0, 100)
            as i32,
    )
}
pub fn interpolate(mv: i32, table: &[(i32, i32)]) -> u8 {
    let Some(&(first, pct)) = table.first() else {
        return 0;
    };
    if mv >= first {
        return clamp100(pct);
    }
    for pair in table.windows(2) {
        let ((v1, p1), (v2, p2)) = (pair[0], pair[1]);
        if mv >= v2 && v1 > v2 {
            return clamp100(p2 + (p1 - p2) * (mv - v2) / (v1 - v2));
        }
    }
    clamp100(table.last().map_or(0, |p| p.1))
}
pub fn guess_kind(name: &str) -> DeviceKind {
    let n = name.to_lowercase();
    if ["mouse", "mice", "trackball"].iter().any(|s| n.contains(s)) {
        DeviceKind::Mouse
    } else if ["keyboard", "keys"].iter().any(|s| n.contains(s)) {
        DeviceKind::Keyboard
    } else if [
        "controller",
        "gamepad",
        "xbox",
        "dualsense",
        "dualshock",
        "joy-con",
    ]
    .iter()
    .any(|s| n.contains(s))
    {
        DeviceKind::Gamepad
    } else if [
        "head", "buds", "pods", "ear", "wh-", "wf-", "audio", "speaker", "arctis", "cloud", "void",
        "virtuoso",
    ]
    .iter()
    .any(|s| n.contains(s))
    {
        DeviceKind::Headset
    } else {
        DeviceKind::Other
    }
}
pub fn kind_from_collections(all: &[HidCollection], vid: u16, pid: u16) -> DeviceKind {
    let has = |usage| {
        all.iter().any(|c| {
            c.vid == vid
                && c.pid == pid
                && (c.usage_page == 1 || (cfg!(target_os = "linux") && c.usage_page == 0))
                && c.usage == usage
        })
    };
    if has(2) {
        DeviceKind::Mouse
    } else if has(4) || has(5) {
        DeviceKind::Gamepad
    } else if has(6) {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Other
    }
}
pub fn hex4(value: u16) -> String {
    format!("{value:04X}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classification_preserves_upstream_keywords_and_precedence() {
        for (name, expected) in [
            ("Cloud Mouse", DeviceKind::Mouse),
            ("MX Keys", DeviceKind::Keyboard),
            ("Joy-Con (L)", DeviceKind::Gamepad),
            ("WH-1000XM5", DeviceKind::Headset),
            ("Wireless Speaker", DeviceKind::Headset),
            ("Receiver", DeviceKind::Other),
        ] {
            assert_eq!(guess_kind(name), expected, "{name}");
        }
    }
    #[test]
    fn collection_classification_is_device_scoped() {
        let all = [
            HidCollection {
                vid: 1,
                pid: 2,
                usage_page: 1,
                usage: 6,
                ..Default::default()
            },
            HidCollection {
                vid: 1,
                pid: 2,
                usage_page: 1,
                usage: 5,
                ..Default::default()
            },
            HidCollection {
                vid: 9,
                pid: 2,
                usage_page: 1,
                usage: 2,
                ..Default::default()
            },
            HidCollection {
                vid: 1,
                pid: 2,
                usage_page: 0xff00,
                usage: 2,
                ..Default::default()
            },
        ];
        assert_eq!(kind_from_collections(&all, 1, 2), DeviceKind::Gamepad);
        assert_eq!(kind_from_collections(&all, 1, 3), DeviceKind::Other);
    }
}

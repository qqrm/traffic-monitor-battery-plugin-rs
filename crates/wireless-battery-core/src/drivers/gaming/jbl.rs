//! JBL QuantumENGINE HIDV1 and HIDV3 read-only battery protocols.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
const MODELS: &[(u16, &str, bool)] = &[
    (0x2125, "JBL Quantum 650 Wireless", true),
    (0x2126, "JBL Quantum 650 Wireless", false),
    (0x213b, "JBL Quantum 650X Wireless", true),
    (0x213d, "JBL Quantum 650X Wireless", false),
    (0x2127, "JBL Quantum 950 Wireless", true),
    (0x2128, "JBL Quantum 950 Wireless", false),
    (0x213e, "JBL Quantum 950X Wireless", true),
    (0x2140, "JBL Quantum 950X Wireless", false),
    (0x218d, "JBL Quantum 520 Wireless", true),
    (0x218e, "JBL Quantum 520 Wireless", false),
    (0x21a7, "JBL Quantum 520X Wireless", true),
    (0x21a9, "JBL Quantum 520X Wireless", false),
    (0x219a, "JBL Quantum 850 Wireless", true),
    (0x219b, "JBL Quantum 850 Wireless", false),
];
fn get_battery(d: &mut dyn HidIo) -> Option<u8> {
    d.flush();
    d.set_feature(&[0x88, 0, 0xdd, 1, 0, 1, 0, 2, 0, 0x0d, 0])
        .ok()?;
    let end = Deadline::new(800);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if r.len() < 16 {
            return None;
        }
        if r[..6] != [0x86, 0, 0xdd, 1, 0, 1] {
            continue;
        }
        if r[10] & 0x80 != 0 {
            return None;
        }
        if r[11] != 0x0d || r[12] != 0 || (r[13] == 0 && r[14] == 0) {
            continue;
        }
        return (r[15] & 0x7f <= 100).then_some(r[15]);
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if !ctx.is_claimed(0x0ecb, 0x206b) {
        for c in ctx.find(0x0ecb, 0x206b, |c| {
            c.iface == 3 && c.usage_page == 1 && c.usage == 0 && c.feature_len >= 2
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadOnly) else {
                continue;
            };
            if d.get_feature_byte(0x68).ok() != Some(1) {
                continue;
            }
            let Ok(p) = d.get_feature_byte(0x49) else {
                continue;
            };
            if p > 100 {
                continue;
            }
            let mut s =
                DeviceStatus::new("jbl:206B", "JBL Quantum 350 Wireless", DeviceKind::Headset);
            s.percent = Some(p);
            ctx.add(s, 0x0ecb, 0x206b);
            break;
        }
    }
    for &(pid, name, dongle) in MODELS {
        if ctx.is_claimed(0x0ecb, pid) {
            continue;
        }
        for c in ctx.find(0x0ecb, pid, |c| {
            c.usage_page == 0xff12 && c.feature_len >= 11 && c.in_len >= 16
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(info) = get_battery(d.as_mut()) else {
                continue;
            };
            let mut s = DeviceStatus::new(format!("jbl:{pid:04X}"), name, DeviceKind::Headset);
            s.via = if dongle {
                "2.4 GHz receiver"
            } else {
                "USB cable"
            }
            .into();
            s.percent = Some(info & 0x7f);
            s.charging = info & 0x80 != 0;
            ctx.add(s, 0x0ecb, pid);
            break;
        }
    }
}

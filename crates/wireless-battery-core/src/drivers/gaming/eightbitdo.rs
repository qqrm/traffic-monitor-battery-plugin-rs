//! 8BitDo D-input telemetry and the read-only vendor channel, including dock transitions.
use super::{Deadline, read_matching};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, HidIo},
};
const MODELS: &[(u16, &str, bool)] = &[
    (0x310b, "8BitDo Ultimate 2 Wireless", false),
    (0x6012, "8BitDo Ultimate 2", false),
    (0x6013, "8BitDo Ultimate 2 Wireless", false),
    (0x202f, "8BitDo Ultimate 3-mode", false),
    (0x202e, "8BitDo Ultimate 3-mode", false),
    (0x301b, "8BitDo Ultimate 2C Wireless", false),
    (0x301a, "8BitDo Ultimate 2C Wireless", false),
    (0x310a, "8BitDo Ultimate 2C Wireless", false),
    (0x3012, "8BitDo Ultimate 2.4G", false),
    (0x3013, "8BitDo Ultimate 2.4G", false),
    (0x3109, "8BitDo Ultimate 2.4G", false),
    (0x6007, "8BitDo Ultimate Bluetooth", false),
    (0x6009, "8BitDo Pro 3", true),
    (0x6003, "8BitDo Pro 2", true),
    (0x6006, "8BitDo Pro 2", true),
    (0x6001, "8BitDo SN30 Pro", true),
    (0x6101, "8BitDo SN30 Pro", true),
    (0x6000, "8BitDo SF30 Pro", true),
    (0x6100, "8BitDo SF30 Pro", true),
];
fn ultimate2(pid: u16) -> bool {
    matches!(pid, 0x310b | 0x6012 | 0x6013)
}
fn model(pid: u16) -> Option<&'static (u16, &'static str, bool)> {
    MODELS.iter().find(|m| m.0 == pid)
}
fn model_name(c: &HidCollection) -> String {
    if let Some(m) = model(c.pid) {
        return m.1.into();
    }
    if c.product.is_empty() {
        return "8BitDo Wireless Controller".into();
    }
    if c.product.starts_with("8BitDo") || c.product.starts_with("8Bitdo") {
        c.product.clone()
    } else {
        format!("8BitDo {}", c.product)
    }
}
fn status(c: &HidCollection) -> DeviceStatus {
    DeviceStatus::new(
        if ultimate2(c.pid) {
            "8bitdo:ultimate2".into()
        } else {
            format!("8bitdo:{:04X}", c.pid)
        },
        model_name(c),
        DeviceKind::Gamepad,
    )
}
fn query_vendor(d: &mut dyn HidIo, req: &[u8], lo: u8, hi: u8) -> Option<Vec<u8>> {
    d.flush();
    d.write(req).ok()?;
    let end = Deadline::new(300);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if r.len() < 19 {
            break;
        }
        if r[0] == 2 && r[1] == 4 && r[4] == lo && r[5] == hi {
            return Some(r);
        }
    }
    None
}
fn vendor(ctx: &mut PollContext<'_>, c: &HidCollection) -> Option<DeviceStatus> {
    let mut d = ctx.open(c, AccessMode::ReadWrite).ok()?;
    let ult2 = ultimate2(c.pid);
    let mut s = status(c);
    s.via = "2.4 GHz dongle or USB".into();
    s.grace_secs = 1800;
    let linked = query_vendor(d.as_mut(), &[0x81, 4, 0x20, 1], 0x20, 1).map(|r| r[18] != 0);
    if linked != Some(false)
        && let Some(r) = query_vendor(d.as_mut(), &[0x81, 4, 0x21, 1, 0, 0, 6], 0x21, 1)
    {
        let pct = r[18] & 0x7f;
        if (1..=100).contains(&pct) {
            s.percent = Some(pct);
            s.charging = r[18] & 0x80 != 0 && pct < 100;
            if ult2 {
                ctx.memory
                    .numbers
                    .insert("8bitdo:last_ultimate2".into(), u64::from(pct));
            }
            return Some(s);
        }
    }
    let last = ctx
        .memory
        .numbers
        .get("8bitdo:last_ultimate2")
        .copied()
        .filter(|v| *v <= 100)
        .map(|v| v as u8);
    if let Some(r) = query_vendor(d.as_mut(), &[0x81, 4, 0, 1], 0, 1).filter(|r| r.len() >= 24) {
        let internal = u16::from_le_bytes([r[22], r[23]]);
        if !matches!(internal, 0x6013 | 0x3109) {
            s.via = "USB cable".into();
            s.charging = true;
            if ult2 {
                s.percent = last;
            }
            return Some(s);
        }
        if ult2 && last.is_some() {
            s.asleep = true;
        } else {
            s.connected = false;
        }
        return Some(s);
    }
    if matches!(c.pid, 0x6013 | 0x3109) {
        if ult2 && last.is_some() {
            s.asleep = true;
        } else {
            s.connected = false;
        }
        return Some(s);
    }
    None
}
fn dinput(ctx: &mut PollContext<'_>, c: &HidCollection) -> Option<DeviceStatus> {
    let mut device = None;
    if model(c.pid).is_some_and(|m| m.2)
        && c.feature_len > 0
        && let Ok(mut d) = ctx.open(c, AccessMode::ReadWrite)
    {
        let _ = d.get_feature(6);
        device = Some(d);
    }
    let mut d = match device {
        Some(d) => d,
        None => ctx.open(c, AccessMode::ReadOnly).ok()?,
    };
    let min = if c.pid == 0x6012 { 34 } else { 15 };
    let (pct, chg) = read_matching(d.as_mut(), 600, |r| {
        (r.len() >= min && matches!(r[0], 1 | 4) && r[14] & 0x7f <= 100)
            .then(|| (r[14] & 0x7f, r[14] & 0x80 != 0))
    })?;
    let mut s = status(c);
    s.via = if c.path.contains("00001124") {
        "Bluetooth"
    } else {
        "2.4 GHz dongle or USB"
    }
    .into();
    s.percent = Some(pct);
    s.charging = chg && pct < 100;
    s.grace_secs = 180;
    if ultimate2(c.pid) && pct > 0 {
        ctx.memory
            .numbers
            .insert("8bitdo:last_ultimate2".into(), u64::from(pct));
    }
    Some(s)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x2dc8) {
        for c in ctx.find(vid, pid, |c| {
            matches!(c.usage_page, 0xff7a | 0xffa0)
                && c.usage == 1
                && c.in_len >= 64
                && c.out_len >= 64
        }) {
            if let Some(s) = vendor(ctx, &c) {
                ctx.add(s, vid, pid);
                break;
            }
        }
        if !ctx.is_claimed(vid, pid) && model(pid).is_some() {
            for c in ctx.find(vid, pid, |c| {
                c.usage_page == 1 && matches!(c.usage, 4 | 5) && c.in_len >= 15
            }) {
                if let Some(s) = dinput(ctx, &c) {
                    ctx.add(s, vid, pid);
                    break;
                }
            }
        }
    }
}

//! Passive legacy and 2026 Steam Controller telemetry (Linux hid-steam layout).
use super::{Deadline, path_hash, product};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};
fn transport(pid: u16) -> Option<&'static str> {
    match pid {
        0x1142 | 0x1304 | 0x1305 => Some("Wireless adapter"),
        0x1302 => Some("USB cable"),
        0x1303 => Some("Bluetooth"),
        _ => None,
    }
}
fn parse(r: &[u8], legacy: bool) -> Option<(u8, bool)> {
    if r.len() < 15 {
        return None;
    }
    if legacy {
        (r[..4] == [1, 0, 4, 11] && r[14] <= 100).then_some((r[14], false))
    } else {
        (r[0] == 0x43 && r[2] <= 100).then_some((r[2], r[1] == 2))
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for c in ctx.colls.clone() {
        if c.vid != 0x28de || c.usage_page != 0xff00 || c.in_len < 15 {
            continue;
        }
        let Some(via) = transport(c.pid) else {
            continue;
        };
        let puck = c.pid == 0x1304;
        if puck && c.usage != 1 {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let legacy = c.pid == 0x1142;
        let end = Deadline::new(5000);
        let mut received = false;
        let mut found = None;
        while let Some(left) = end.remaining() {
            let first = puck && !received;
            let timeout = if first { left.min(250) } else { left };
            let Ok(r) = d.read(timeout) else {
                break;
            };
            if !r.is_empty() {
                received = true;
            }
            if let Some(b) = parse(&r, legacy) {
                found = Some(b);
                break;
            }
        }
        let Some((pct, chg)) = found else {
            continue;
        };
        let name = if legacy || puck || c.pid == 0x1305 {
            "Steam Controller".into()
        } else {
            product(&c, "Steam Controller")
        };
        let mut s = DeviceStatus::new(
            format!("steam:{:04X}:{}", c.pid, path_hash(&c.path)),
            name,
            DeviceKind::Gamepad,
        );
        s.via = via.into();
        s.percent = Some(pct);
        s.charging = chg;
        ctx.add(s, c.vid, c.pid);
    }
}

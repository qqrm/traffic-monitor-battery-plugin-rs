//! Flydigi device battery protocols.
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn reply(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    read_matching(d, 800, |r| {
        let r = if r.len() >= 4 && r[..3] == [4, 0x5a, 0xa5] {
            &r[1..]
        } else {
            r
        };
        (r.len() >= 5 && r[..3] == [0x5a, 0xa5, cmd]).then(|| r.to_vec())
    })
}
fn try_protocol(ctx: &mut PollContext<'_>, pid: u16, name: &str, kind: DeviceKind) {
    if ctx.is_claimed(0x37d7, pid) {
        return;
    }
    for c in ctx.find(0x37d7, pid, |c| {
        c.usage_page == 0xffa0 && c.usage == 1 && c.in_len >= 12 && c.out_len >= 6
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        if d.write(&[0, 0x5a, 0xa5, 7, 0, 0]).is_err() {
            continue;
        }
        let modern = reply(d.as_mut(), 7).is_some_and(|r| r[3] == 1 && r[4] == 0);
        if d.write(&[0, 0x5a, 0xa5, 1, 2, 0]).is_err() {
            continue;
        }
        let Some(r) = reply(d.as_mut(), 1) else {
            continue;
        };
        if r.len() < 12 || r[5] != 130 {
            continue;
        }
        let (level, state) = (r[11] & 0x0f, r[11] >> 4);
        if state > 2 || level > 5 {
            continue;
        }
        let connection = r[6];
        if if modern {
            connection > 1
        } else {
            !matches!(connection, 1 | 2)
        } {
            continue;
        }
        let mut s = DeviceStatus::new(format!("flydigi:{}", c.path), name, kind);
        s.via = if connection == if modern { 1 } else { 2 } {
            "2.4 GHz receiver"
        } else {
            "USB cable"
        }
        .into();
        s.percent = Some(if state == 2 { 100 } else { level * 20 });
        s.charging = state == 1;
        ctx.add(s, 0x37d7, pid);
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    // Vader 5 Pro
    try_protocol(ctx, 0x2401, "Flydigi Vader 5 Pro", DeviceKind::Gamepad);
    // APEX 6 (try same protocol)
    try_protocol(ctx, 0x2502, "Flydigi APEX 6", DeviceKind::Gamepad);
}

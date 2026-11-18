//! WalkPlay GM01 Pro read-only battery/link queries and cable identity.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn query(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    d.flush();
    d.write(&[0x4b, 0x80, cmd, 0]).ok()?;
    let end = Deadline::new(400);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if r.len() < 5 {
            return None;
        }
        if r[..3] == [0x4b, 0x80, cmd] {
            return Some(r);
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x35d8, 0x0133) {
        return;
    }
    let mut s = DeviceStatus::new("moondrop:0133", "MOONDROP GM01 Pro", DeviceKind::Headset);
    s.grace_secs = 1800;
    let mut found = false;
    let mut unlinked = false;
    for c in ctx.find(0x35d8, 0x0133, |c| c.iface == 3 && c.usage_page == 0x0c) {
        found = true;
        if c.out_len < 4 || c.in_len < 10 {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        if let Some(r) = query(d.as_mut(), 0x27)
            && r.len() >= 10
            && r[3] >= 6
            && r[8] != 0
            && r[9] <= 100
        {
            s.percent = Some(r[9]);
            ctx.add(s, 0x35d8, 0x0133);
            return;
        }
        if query(d.as_mut(), 0x31).is_some_and(|r| r[3] >= 1 && r[4] == 0) {
            unlinked = true;
        }
    }
    if !found {
        return;
    }
    let cable = ctx
        .find(0x35d8, 0x0133, |c| c.iface == 3)
        .iter()
        .any(|c| !c.path.to_lowercase().contains("&col"));
    if cable {
        s.via = "USB cable".into();
        s.charging = true;
        ctx.add(s, 0x35d8, 0x0133);
    } else if unlinked {
        s.connected = false;
        ctx.add(s, 0x35d8, 0x0133);
    } else {
        ctx.claim(0x35d8, 0x0133);
    }
}

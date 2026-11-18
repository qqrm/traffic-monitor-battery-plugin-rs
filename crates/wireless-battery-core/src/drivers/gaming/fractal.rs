//! Fractal Adjust Pro GET_DEVICE_STATE commands; no settings are written.
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn get_state(d: &mut dyn HidIo, kind: u8) -> Option<Vec<u8>> {
    d.flush();
    d.write(&[2, kind, 0x21]).ok()?;
    read_matching(d, 1000, |r| {
        (r.len() >= 24 && r[..3] == [2, kind, 0x21]).then(|| r.to_vec())
    })
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x36bc) {
        if !matches!(pid, 0x0001 | 0x2001) {
            continue;
        }
        let cable = pid == 0x2001;
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff00 && c.usage == 1 && c.out_len >= 4 && c.in_len >= 24
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let mut s = DeviceStatus::new("fractal:scape", "Fractal Scape", DeviceKind::Headset);
            s.via = if cable { "USB cable" } else { "2.4 GHz dongle" }.into();
            if !cable {
                let Some(r) = get_state(d.as_mut(), 0x11) else {
                    continue;
                };
                if r[4] != 1 {
                    s.connected = false;
                    ctx.add(s, vid, pid);
                    break;
                }
            }
            let Some(r) = get_state(d.as_mut(), 0xf1) else {
                continue;
            };
            if r[15] > 100 {
                continue;
            }
            s.percent = Some(r[15]);
            s.charging = r[23] == 1;
            ctx.add(s, vid, pid);
            break;
        }
    }
}

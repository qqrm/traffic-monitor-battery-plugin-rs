//! GameSir Nova and Cyclone 2 vendor battery channels (read-only device information).
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x3537) {
        if !matches!(pid, 0x1098 | 0x100f | 0x1040) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| c.usage_page == 0xff7a && c.out_len >= 3) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[0, 1, 1]).is_err() {
                continue;
            }
            let Some(level) = read_matching(d.as_mut(), 800, |r| {
                (r.len() >= 19 && r[0] == 1).then(|| r[18])
            }) else {
                continue;
            };
            if level > 100 && level != 0xff {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("gamesir:{pid:04X}"),
                "GameSir Nova",
                DeviceKind::Gamepad,
            );
            s.via = if pid == 0x100f {
                "USB cable"
            } else {
                "2.4 GHz receiver"
            }
            .into();
            s.charging = level == 0xff;
            s.percent = (level <= 100).then_some(level);
            ctx.add(s, vid, pid);
            break;
        }
    }
}
pub fn poll_cyclone(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x3537) {
        if pid != 0x100b {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xfff0 && c.usage == 0x40 && c.out_len >= 3 && c.in_len >= 37
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[0x0f, 3]).is_err() {
                continue;
            }
            let Some((pct, chg)) = read_matching(d.as_mut(), 1500, |r| {
                (r.len() >= 37 && r[0] == 0x12 && r[36] <= 100).then(|| (r[36], r[35] == 1))
            }) else {
                continue;
            };
            let mut s = DeviceStatus::new(
                format!("gamesir:{pid:04X}"),
                "GameSir Cyclone 2",
                DeviceKind::Gamepad,
            );
            s.via = "2.4 GHz receiver or USB".into();
            s.percent = Some(pct);
            s.charging = chg;
            ctx.add(s, vid, pid);
            break;
        }
    }
}

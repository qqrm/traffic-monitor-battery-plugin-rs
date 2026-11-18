//! Nova Elite's split-collection direct/pushed status exchange, from HaloBattery.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x1038, 0x2244) {
        return;
    }
    let mut colls = ctx.find(0x1038, 0x2244, |c| {
        c.iface == 3 && (c.in_len > 0 || c.out_len > 0)
    });
    colls.sort_by_key(|c| {
        if c.usage_page == 0xffc0 {
            0
        } else if c.usage_page >= 0xff00 {
            1
        } else {
            2
        }
    });
    let mut handles: Vec<(bool, Box<dyn HidIo>)> = Vec::new();
    for c in colls {
        if let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) {
            d.flush();
            handles.push((c.usage_page >= 0xff00 && c.out_len > 0, d));
        }
    }
    let mut req = [0; 64];
    req[..2].copy_from_slice(&[1, 0xb0]);
    if !handles
        .iter_mut()
        .any(|(send, d)| *send && d.write(&req).is_ok())
    {
        return;
    }
    let (mut level, mut power, mut charging) = (None, None, false);
    let end = Deadline::new(1000);
    while end.remaining().is_some() && (level.is_none() || power.is_none()) {
        for (_, d) in &mut handles {
            let Ok(r) = d.read(30) else {
                continue;
            };
            if r.len() < 5 {
                continue;
            }
            match (r[0], r[1]) {
                (1, 0xb0) if r.len() > 15 => {
                    if r[6] <= 100 {
                        level = Some(r[6]);
                    }
                    charging = r[15] == 2;
                    power = Some(r[14]);
                }
                (7, 0xb7) if r[2] <= 100 => {
                    level = Some(r[2]);
                    charging = r[4] == 2;
                }
                (7, 0xb5) => power = Some(r[4]),
                _ => {}
            }
        }
        if power == Some(1) {
            break;
        }
    }
    if power == Some(1) {
        return;
    }
    let Some(level) = level else {
        return;
    };
    let mut s = DeviceStatus::new(
        "steelseries:2244",
        "SteelSeries Arctis Nova Elite",
        DeviceKind::Headset,
    );
    s.via = "Base station".into();
    s.percent = Some(level);
    s.charging = charging || power == Some(2);
    ctx.add(s, 0x1038, 0x2244);
}

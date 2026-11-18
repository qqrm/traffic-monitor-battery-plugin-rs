//! Razer PA framing, based on HaloBattery's Barracuda Pro provider.
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn frame(prefix: &[u8]) -> [u8; 64] {
    let mut b = [0; 64];
    b[..prefix.len()].copy_from_slice(prefix);
    b
}
fn query(cmd: u8) -> [u8; 64] {
    frame(&[1, 0x80, 8, b'P', b'A', 8, 8, 3, cmd])
}
fn remote(on: bool) -> [u8; 64] {
    frame(&[1, 0x80, 7, b'P', b'A', 0x0e, 8, 2, 0xe1, u8::from(on)])
}
fn drain(d: &mut dyn HidIo) {
    for _ in 0..8 {
        if d.read(20).map_or(true, |b| b.is_empty()) {
            break;
        }
    }
}
fn ask(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    for _ in 0..4 {
        drain(d);
        d.write(&query(cmd)).ok()?;
        for _ in 0..6 {
            let Ok(r) = d.read(150) else {
                continue;
            };
            if r.len() >= 17 && r[13] == cmd && matches!(r[14], 1 | 2) && (1..=32).contains(&r[15])
            {
                return Some(r[16]);
            }
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x1532, 0x053a) {
        return;
    }
    let Some(c) = ctx
        .find(0x1532, 0x053a, |c| {
            c.usage_page == 0xff00 && c.out_len >= 64
        })
        .into_iter()
        .next()
    else {
        return;
    };
    let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
        return;
    };
    let mut enabled = false;
    for attempt in 0..3 {
        drain(d.as_mut());
        enabled = d.write(&remote(true)).is_ok();
        if enabled {
            break;
        }
        d.delay(150 * (attempt + 1));
    }
    let (mut level, mut charging) = (None, None);
    if enabled {
        d.delay(50);
        level = ask(d.as_mut(), 0x21);
        if level.is_some() {
            charging = ask(d.as_mut(), 0x2a);
        }
        drain(d.as_mut());
        let _ = d.write(&remote(false));
    }
    let mut s = DeviceStatus::new("barracuda:053A", "Razer Barracuda Pro", DeviceKind::Headset);
    s.percent = level.filter(|p| *p <= 100);
    s.connected = s.percent.is_some();
    s.charging = s.connected && charging.is_some_and(|v| v > 0);
    ctx.add(s, 0x1532, 0x053a);
}

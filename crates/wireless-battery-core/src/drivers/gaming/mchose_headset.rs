//! MCHOSE M HUB MC frames for the V9 Pro 2. The untested R9 is intentionally excluded.
use super::{product, read_matching};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Off,
    Level(u8, bool),
}
fn parse(r: &[u8]) -> Option<Reply> {
    if r.len() < 9 || r[0] != 0x55 {
        return None;
    }
    let f = &r[1..];
    if f[0] != 0xaa || f[1] != 1 || f[4] != 0 {
        return None;
    }
    if !((f[5] == 1 && f[6] == 0x0b) || (f[5] == 4 && f[6] == 0x22)) {
        return None;
    }
    let len = usize::from(f[3]);
    if len < 3 || 6 + len >= f.len() {
        return None;
    }
    let check = if f[2] == 1 {
        f[2..6 + len].iter().fold(0, |a, b| a ^ b)
    } else {
        0
    };
    if f[6 + len] != check {
        return None;
    }
    if f[7] == 0 {
        return Some(Reply::Off);
    }
    let percent = f[8] & 0x7f;
    (percent <= 100).then_some(Reply::Level(percent, f[8] & 0x80 != 0))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x3837, 0x6011) {
        return;
    }
    for c in ctx.find(0x3837, 0x6011, |c| {
        c.usage_page == 0xff07 && c.usage == 0x0222 && c.out_len >= 64 && c.in_len >= 64
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        if d.write(&[0x55, 0xaa, 1, 0, 1, 0, 1, 0x0b, 0]).is_err() {
            continue;
        }
        let Some(reply) = read_matching(d.as_mut(), 1000, parse) else {
            continue;
        };
        let mut s = DeviceStatus::new(
            "mchose:v9pro2",
            product(&c, "MCHOSE V9 Pro 2"),
            DeviceKind::Headset,
        );
        s.grace_secs = 1800;
        match reply {
            Reply::Off => s.asleep = true,
            Reply::Level(p, ch) => {
                s.percent = Some(p);
                s.charging = ch;
            }
        }
        ctx.add(s, 0x3837, 0x6011);
        break;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_frame_length_checksum_and_charge() {
        let r = [0x55, 0xaa, 1, 0, 3, 0, 1, 0x0b, 1, 0x80 | 72, 0];
        assert_eq!(parse(&r), Some(Reply::Level(72, true)));
        for len in 0..r.len() {
            assert!(parse(&r[..len]).is_none());
        }
        let mut bad = r;
        bad[10] = 1;
        assert!(parse(&bad).is_none());
        bad = r;
        bad[9] = 101;
        assert!(parse(&bad).is_none());
    }
}

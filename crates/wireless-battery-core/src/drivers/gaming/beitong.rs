//! BEITONG KP20 get-base-info protocol and its fixed nibble substitution.
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};
const NIBBLE: [u8; 16] = [0, 0xa, 6, 0xf, 1, 0xc, 2, 9, 0xe, 3, 7, 0xd, 4, 0xb, 5, 8];
fn enc(x: u8) -> u8 {
    (NIBBLE[usize::from(x >> 4)] << 4) | ((x & 15) ^ 8)
}
fn dec(x: u8) -> u8 {
    let mut hi = 0;
    for (i, n) in NIBBLE.iter().enumerate() {
        if *n == x >> 4 {
            hi = i as u8;
            break;
        }
    }
    (hi << 4) | ((x & 15) ^ 8)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x20bc) {
        if pid != 0x5128 {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff && c.usage == 3 && c.out_len >= 3 && c.in_len >= 5
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[2, enc(0x15)]).is_err() {
                continue;
            }
            let Some((level, charging)) = read_matching(d.as_mut(), 800, |r| {
                (r.len() >= 5 && r[0] == 2 && dec(r[1]) == 0x15)
                    .then(|| (dec(r[2]), dec(r[4]) == 1))
            }) else {
                continue;
            };
            if level > 100 {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("beitong:{pid:04X}"),
                "BEITONG KP20",
                DeviceKind::Gamepad,
            );
            s.percent = Some(level);
            s.charging = charging;
            ctx.add(s, vid, pid);
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cipher_is_bijective_for_all_bytes() {
        for byte in 0..=255 {
            assert_eq!(dec(enc(byte)), byte);
        }
        assert_eq!(enc(0x15), 0xad);
    }
}

//! AW920H checksummed battery telemetry captured from Alienware Command Center.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn decode(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 14 || r[..4] != [7, 0xc0, 0x0a, 9] || r[6] == 0 {
        return None;
    }
    if r[3..13].iter().fold(0, |a, b| a ^ b) != r[13] {
        return None;
    }
    let pct = if r[8] == 1 { r[11] } else { r[6] };
    (pct <= 100).then_some((pct, r[7] == 1))
}
fn request() -> [u8; 62] {
    let mut r = [0; 62];
    r[..3].copy_from_slice(&[6, 0xc0, 0x0a]);
    r
}
fn query(d: &mut dyn HidIo) -> Option<(u8, bool)> {
    let end = Deadline::new(600);
    for _ in 0..3 {
        end.remaining()?;
        if let Ok(r) = d.set_output_and_read(&request(), 20)
            && let Some(b) = decode(&r)
        {
            return Some(b);
        }
        let attempt = Deadline::new(180);
        // Twelve 15 ms waits cap both the real exchange and a deterministic test transport.
        for _ in 0..12 {
            end.remaining()?;
            d.delay(15);
            if let Ok(r) = d.get_input_report(7)
                && let Some(b) = decode(&r)
            {
                return Some(b);
            }
            if attempt.remaining().is_none() {
                break;
            }
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x413c, 0xa515) {
        return;
    }
    for c in ctx.find(0x413c, 0xa515, |c| {
        c.iface == 5 && c.usage_page == 0xff13 && c.usage == 1 && c.in_len == 62 && c.out_len == 62
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let Some((pct, chg)) = query(d.as_mut()) else {
            ctx.claim(0x413c, 0xa515);
            break;
        };
        let mut s = DeviceStatus::new("alienware:A515", "Alienware AW920H", DeviceKind::Headset);
        s.via = "2.4 GHz dongle".into();
        s.percent = Some(pct);
        s.charging = chg;
        s.grace_secs = 180;
        ctx.add(s, 0x413c, 0xa515);
        break;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn battery(p: u8, c: u8, critical: u8, cp: u8) -> Vec<u8> {
        let mut r = vec![7, 0xc0, 0x0a, 9, 0, 1, p, c, critical, 0x1c, 0x10, cp, 2, 0];
        r[13] = r[3..13].iter().fold(0, |a, b| a ^ b);
        r.resize(62, 0);
        r
    }
    #[test]
    fn upstream_captured_alienware_frames() {
        for r in [
            &[
                7, 0xc0, 0x0a, 9, 0, 1, 0x5f, 0, 0, 0x0b, 0x10, 0x5f, 2, 0x11,
            ][..],
            &[7, 0xc0, 0x0a, 9, 0, 1, 0x5f, 0, 0, 0x1c, 0x10, 0x5f, 2, 6][..],
        ] {
            assert_eq!(decode(r), Some((95, false)));
            for len in 0..14 {
                assert!(decode(&r[..len]).is_none());
            }
        }
        assert_eq!(decode(&battery(10, 0, 1, 4)), Some((4, false)));
        assert_eq!(decode(&battery(60, 1, 0, 60)), Some((60, true)));
        assert_eq!(decode(&battery(60, 2, 0, 60)), Some((60, false)));
        assert!(decode(&battery(0, 0, 0, 0)).is_none());
        assert!(decode(&battery(101, 0, 0, 101)).is_none());
    }
    #[test]
    fn reject_checksum_and_command_corruption() {
        let valid = battery(42, 0, 0, 42);
        for field in [0, 1, 2, 3, 13] {
            let mut r = valid.clone();
            r[field] ^= 1;
            assert!(decode(&r).is_none());
        }
    }
}

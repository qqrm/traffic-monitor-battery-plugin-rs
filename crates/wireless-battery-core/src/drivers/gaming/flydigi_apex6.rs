//! Flydigi APEX 6 battery from the GPA6 command 1 (info) reply.
//!
//! Unlike the Vader 5 Pro driver, APEX 6 uses a 0..10 battery scale and a
//! 32-byte unnumbered vendor report. Captured with an APEX 6 seated on its
//! charging dock; see tests/fixtures/flydigi-apex6-info.md.

use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};

const VID: u16 = 0x37d7;
const PID: u16 = 0x2502;

/// Returns `(level_0_10, charging)` for a GPA6 command 1 reply.
fn parse(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 32 || r[..3] != [0x5a, 0xa5, 1] || r[3..5] != [1, 0] {
        return None;
    }
    let sum = r[2..31].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    if sum != r[31] {
        return None;
    }
    let raw = r[11];
    let level = raw & 0x0f;
    (level <= 10).then_some((level, raw >> 4 != 0))
}

pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(VID, PID) {
        return;
    }
    for c in ctx.find(VID, PID, |c| {
        c.usage_page == 0xffa0 && c.usage == 1 && c.in_len >= 32 && c.out_len >= 32
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        let mut request = [0u8; 33];
        request[1..5].copy_from_slice(&[0x5a, 0xa5, 1, 2]);
        request[32] = request[2..32].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        if d.write(&request).is_err() {
            continue;
        }
        let Some((level, charging)) = read_matching(d.as_mut(), 2000, parse) else {
            continue;
        };
        let mut s = DeviceStatus::new("flydigi:apex6:2502", "Flydigi APEX 6", DeviceKind::Gamepad);
        s.percent = Some(level * 10);
        s.charging = charging;
        s.via = "Wireless".into();
        s.grace_secs = 120;
        ctx.add(s, VID, PID);
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(raw: u8) -> Vec<u8> {
        let mut r = vec![0u8; 32];
        r[..5].copy_from_slice(&[0x5a, 0xa5, 1, 1, 0]);
        r[11] = raw;
        r[31] = r[2..31].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        r
    }

    #[test]
    fn captured_full_and_charging() {
        // Verbatim prefix: 5a a5 01 01 00 96 01 00 00 00 00 2a ...
        let mut r = reply(0x2a);
        r[5] = 0x96;
        r[6] = 1;
        r[31] = r[2..31].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(parse(&r), Some((10, true)));
    }

    #[test]
    fn level_scale_and_charging_flag() {
        assert_eq!(parse(&reply(7)), Some((7, false)));
        assert_eq!(parse(&reply(0x17)), Some((7, true)));
        assert_eq!(parse(&reply(0x0b)), None);
    }

    #[test]
    fn malformed_replies_are_rejected() {
        let mut r = reply(5);
        r[1] = 0;
        assert_eq!(parse(&r), None);
        let mut r = reply(5);
        r[31] ^= 1;
        assert_eq!(parse(&r), None);
        for n in 0..32 {
            assert_eq!(parse(&r[..n]), None);
        }
    }
}

//! Flydigi Dock 2 Pro (CD2) battery relay from its unsolicited status report.
//!
//! The dock has no battery of its own: report 0xEF carries the seated
//! controller's charge. Captured on 2026-11-20 with an APEX 6 seated and
//! charging; see tests/fixtures/flydigi-dock-report-239.md.

use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};

const VID: u16 = 0x37d7;
const PID: u16 = 0x6001;
const STATUS: u8 = 0xef;

/// Returns `(docked, raw_battery)` for a valid 0xEF status report.
fn parse(r: &[u8]) -> Option<(bool, u8)> {
    if r.len() < 11 || r[..2] != [0x5a, 0xa5] || r[2] != STATUS {
        return None;
    }
    let len = usize::from(r[3]);
    if len < 8 || 2 + len >= r.len() {
        return None;
    }
    let sum = r[2..2 + len].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    if sum != r[2 + len] || r[8] > 6 {
        return None;
    }
    Some((r[7] != 0, r[8]))
}

pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(VID, PID) {
        return;
    }
    for c in ctx.find(VID, PID, |c| {
        c.usage_page == 0xffa0 && c.usage == 1 && c.in_len >= 11
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadOnly) else {
            continue;
        };
        d.flush();
        // Read-only: the status report is pushed roughly once per second.
        let Some((docked, raw)) = read_matching(d.as_mut(), 2500, parse) else {
            continue;
        };
        if !docked {
            // Nothing seated: the dock is not a battery device.
            continue;
        }
        let mut s = DeviceStatus::new(
            "flydigi:dock:6001",
            "Flydigi Dock 2 Pro",
            DeviceKind::Gamepad,
        );
        s.via = "Docking station".into();
        s.grace_secs = 120;
        if raw == 6 {
            // Flydigi's charger scale: 0..5 are levels, 6 means charging.
            s.charging = true;
        } else {
            s.percent = Some(raw.saturating_mul(20));
        }
        ctx.add(s, VID, PID);
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(docked: u8, raw: u8) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[..4].copy_from_slice(&[0x5a, 0xa5, STATUS, 8]);
        r[4] = 1;
        r[7] = docked;
        r[8] = raw;
        r[10] = r[2..10].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        r
    }

    #[test]
    fn captured_charging_report() {
        // Verbatim prefix from the seated-and-charging APEX 6 capture.
        let mut r = [0u8; 64];
        r[..11].copy_from_slice(&[0x5a, 0xa5, 0xef, 8, 1, 0, 0x39, 1, 6, 1, 0x39]);
        assert_eq!(parse(&r), Some((true, 6)));
    }

    #[test]
    fn levels_and_undocked_state() {
        for raw in 0..=5 {
            assert_eq!(parse(&frame(1, raw)), Some((true, raw)));
        }
        assert_eq!(parse(&frame(0, 3)), Some((false, 3)));
    }

    #[test]
    fn malformed_reports_are_rejected() {
        let mut r = frame(1, 3);
        r[0] = 0x59;
        assert_eq!(parse(&r), None);
        let mut r = frame(1, 3);
        r[10] ^= 1;
        assert_eq!(parse(&r), None);
        let mut r = frame(1, 3);
        r[8] = 7;
        assert_eq!(parse(&r), None);
        for n in 0..11 {
            assert_eq!(parse(&r[..n]), None);
        }
    }
}

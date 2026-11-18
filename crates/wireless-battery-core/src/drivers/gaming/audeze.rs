//! Audeze Maxwell's single, read-only battery query. No initialization write fallback.
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
const MODELS: &[(u16, bool)] = &[
    (0x4b1a, true),
    (0x4b1e, true),
    (0x4b19, false),
    (0x4b18, false),
    (0x4b29, false),
    (0x4b28, false),
];
fn find_level(b: &[u8]) -> Option<u8> {
    b.windows(5)
        .find_map(|w| (w[..4] == [0xd6, 0x0c, 0, 0] && w[4] <= 100).then_some(w[4]))
}
fn read_level(d: &mut dyn HidIo) -> Option<u8> {
    let mut req = [0; 62];
    req[..9].copy_from_slice(&[6, 7, 0x80, 5, 0x5a, 3, 0, 0xd6, 0x0c]);
    d.write(&req).ok()?;
    let mut level = None;
    for _ in 0..3 {
        d.delay(60);
        if let Ok(r) = d.get_input_report(7)
            && let Some(p) = find_level(&r)
        {
            level = Some(p);
        }
    }
    level
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for &(pid, cable) in MODELS {
        if ctx.is_claimed(0x3329, pid) {
            continue;
        }
        let first = format!("audeze:first:{pid:04X}");
        let Some(c) = ctx
            .find(0x3329, pid, |c| {
                c.usage_page == 0xff13 && c.usage == 1 && c.in_len > 0
            })
            .into_iter()
            .next()
        else {
            ctx.memory.numbers.remove(&first);
            continue;
        };
        if !cable && c.product.to_lowercase().ends_with("dongle") {
            ctx.claim(0x3329, pid);
            ctx.memory.numbers.remove(&first);
            continue;
        }
        let level = ctx
            .open(&c, AccessMode::ReadWrite)
            .ok()
            .and_then(|mut d| read_level(d.as_mut()));
        let since = *ctx.memory.numbers.entry(first).or_insert(ctx.now_ms);
        let mut s = DeviceStatus::new("audeze:maxwell", "Audeze Maxwell", DeviceKind::Headset);
        s.via = if cable { "USB cable" } else { "2.4 GHz dongle" }.into();
        s.grace_secs = 300;
        if level.is_none() || (level == Some(0) && ctx.now_ms.saturating_sub(since) < 90_000) {
            s.asleep = true;
        } else {
            s.percent = level;
            s.charging = cable;
        }
        ctx.add(s, 0x3329, pid);
        for &(other, _) in MODELS {
            ctx.claim(0x3329, other);
        }
        return;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recognizes_only_complete_valid_battery_markers() {
        assert_eq!(find_level(&[6, 1, 0xd6, 0x0c, 0, 0, 87]), Some(87));
        assert_eq!(find_level(&[0xd6, 0x0c, 0, 0]), None);
        assert_eq!(find_level(&[0xd6, 0x0c, 0, 0, 101]), None);
    }
}

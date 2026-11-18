//! Passive Switch Pro full reports. No takeover or report-mode command is sent.
use super::{path_hash, product, read_matching};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::AccessMode,
};
fn parse(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 13 || r[0] != 0x30 {
        return None;
    }
    let level = (r[2] & 0xe0) >> 5;
    (level <= 4).then_some((level, r[2] & 0x10 != 0 && level < 4))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for c in ctx.find(0x057e, 0x2009, |c| {
        c.usage_page == 1 && matches!(c.usage, 4 | 5) && c.in_len >= 13
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadOnly) else {
            continue;
        };
        let Some((level, charging)) = read_matching(d.as_mut(), 350, parse) else {
            continue;
        };
        let mut s = DeviceStatus::new(
            format!("switchpro:{}", path_hash(&c.path)),
            product(&c, "Nintendo Switch Pro Controller"),
            DeviceKind::Gamepad,
        );
        s.via = "Switch mode".into();
        s.percent = Some(25 * level);
        s.level_text = ["Empty", "Critical", "Low", "Medium", "Full"][usize::from(level)].into();
        s.charging = charging;
        s.grace_secs = 300;
        ctx.add(s, 0x057e, 0x2009);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_partial_and_invalid_levels() {
        for level in 0..8 {
            let mut r = [0; 13];
            r[0] = 0x30;
            r[2] = (level << 5) | 0x10;
            assert_eq!(
                parse(&r),
                if level <= 4 {
                    Some((level, level < 4))
                } else {
                    None
                }
            );
            for n in 0..13 {
                assert!(parse(&r[..n]).is_none());
            }
        }
    }
}

//! Apple proximity TLVs. Matching uses the paired model and signal strength, as upstream;
//! an advertisement is not cryptographic proof of the identity of a particular headset.
use crate::device::{DeviceKind, DeviceStatus};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Advert {
    pub model: u16,
    pub single: bool,
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
    pub left_charging: bool,
    pub right_charging: bool,
    pub case_charging: bool,
    pub rssi: i16,
    pub tick: u64,
}
fn level(value: u8) -> Option<u8> {
    (value <= 10).then(|| value * 10)
}
pub fn single(model: u16) -> bool {
    matches!(
        model,
        0x200a
            | 0x201f
            | 0x202d
            | 0x2003
            | 0x2005
            | 0x2006
            | 0x2009
            | 0x200c
            | 0x200d
            | 0x2010
            | 0x2017
            | 0x2025
    )
}
pub fn parse(data: &[u8]) -> Option<Advert> {
    let mut rest = data;
    while rest.len() >= 2 {
        let len = usize::from(rest[1]) + 2;
        if rest.len() < len {
            break;
        }
        let d = &rest[..len];
        rest = &rest[len..];
        if d.len() < 27 || d[0] != 7 || d[1] != 0x19 || d[2] != 1 {
            continue;
        }
        let model = u16::from_le_bytes([d[3], d[4]]);
        if model & 0xff00 != 0x2000 {
            continue;
        }
        let mut a = Advert {
            model,
            single: single(model),
            ..Default::default()
        };
        let (current, other, charge) = (d[6] & 15, d[6] >> 4, d[7] >> 4);
        if a.single {
            let reverse = current == 0 && (1..=10).contains(&other);
            a.left = level(if reverse { other } else { current });
            a.left_charging = charge & if reverse { 2 } else { 1 } != 0;
            if a.left.is_some() {
                return Some(a);
            }
            continue;
        }
        let left = d[5] & 0x20 != 0;
        a.left = level(if left { current } else { other });
        a.right = level(if left { other } else { current });
        a.case = level(d[7] & 15);
        a.left_charging = a.left.is_some() && charge & if left { 1 } else { 2 } != 0;
        a.right_charging = a.right.is_some() && charge & if left { 2 } else { 1 } != 0;
        a.case_charging = a.case.is_some() && charge & 4 != 0;
        if a.left.is_some() || a.right.is_some() || a.case.is_some() {
            return Some(a);
        }
    }
    None
}
pub fn pick(adverts: &[Advert], model: u16, connected: bool, now: u64) -> Option<Advert> {
    let max_age = if connected { 300_000 } else { 90_000 };
    let min_rssi = if connected { -90 } else { -80 };
    let mut best: Option<Advert> = None;
    for a in adverts {
        if model != 0 && a.model != model
            || now.saturating_sub(a.tick) > max_age
            || a.rssi < min_rssi
        {
            continue;
        }
        let fresh = now.saturating_sub(a.tick) < 90_000;
        let better = best.as_ref().is_none_or(|b| {
            let b_fresh = now.saturating_sub(b.tick) < 90_000;
            fresh && !b_fresh
                || fresh && b_fresh && a.rssi > b.rssi
                || !fresh && !b_fresh && a.tick > b.tick
        });
        if better {
            best = Some(a.clone());
        }
    }
    let mut b = best?;
    if !b.single {
        for a in adverts {
            if a.model != b.model || a.single || b.tick.abs_diff(a.tick) > 15_000 {
                continue;
            }
            if b.left.is_none() && a.left.is_some() {
                b.left = a.left;
                b.left_charging = a.left_charging;
            }
            if b.right.is_none() && a.right.is_some() {
                b.right = a.right;
                b.right_charging = a.right_charging;
            }
            if b.case.is_none() && a.case.is_some() {
                b.case = a.case;
                b.case_charging = a.case_charging;
            }
        }
    }
    Some(b)
}
fn pct(v: Option<u8>) -> String {
    v.map_or_else(|| "?".into(), |p| format!("{p}%"))
}
pub fn status(name: &str, model: u16, connected: bool, a: &Advert) -> DeviceStatus {
    let name = if name.is_empty() { "AirPods" } else { name };
    let mut s = DeviceStatus::new(
        format!("airpods:{model:04X}:{name}"),
        name,
        DeviceKind::Headset,
    );
    s.via = "Bluetooth".into();
    if a.single {
        s.percent = a.left;
        s.charging = a.left_charging;
    } else {
        let mut discharge = None;
        let mut charging = None;
        for (level, chg) in [(a.left, a.left_charging), (a.right, a.right_charging)] {
            if let Some(p) = level {
                let dest = if chg { &mut charging } else { &mut discharge };
                *dest = Some(dest.map_or(p, |v: u8| v.min(p)));
            }
        }
        if let Some(p) = discharge {
            s.percent = Some(p);
        } else if let Some(p) = charging {
            s.percent = Some(p);
            s.charging = true;
        } else {
            s.percent = a.case;
            s.charging = a.case_charging;
        }
        s.detail = format!(
            "L {}{}, R {}{}, case {}{}",
            pct(a.left),
            if a.left_charging { "⚡" } else { "" },
            pct(a.right),
            if a.right_charging { "⚡" } else { "" },
            pct(a.case),
            if a.case_charging { "⚡" } else { "" }
        );
    }
    s.grace_secs = if connected { 300 } else { 0 };
    s
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    fn frame(model: u16, battery: u8, flags: u8) -> Vec<u8> {
        let mut f = vec![0; 27];
        f[..8].copy_from_slice(&[
            7,
            0x19,
            1,
            model as u8,
            (model >> 8) as u8,
            0x20,
            battery,
            flags,
        ]);
        f
    }
    #[test]
    fn max_uses_only_single_battery() {
        let a = parse(&frame(0x200a, 8, 0x80)).unwrap();
        assert_eq!(a.left, Some(80));
        assert!(a.right.is_none());
        assert!(!a.left_charging);
        let s = status("Max", 0x200a, true, &a);
        assert_eq!(s.percent, Some(80));
    }
    #[test]
    fn in_use_bud_wins_over_charging_bud() {
        let a = parse(&frame(0x2014, 0x48, 0x1a)).unwrap();
        assert_eq!(a.left, Some(80));
        assert!(a.left_charging);
        assert_eq!(a.right, Some(40));
        let s = status("Pro", 0x2014, true, &a);
        assert_eq!(s.percent, Some(40));
        assert!(!s.charging);
    }
    #[test]
    fn pairing_wrong_model_and_truncation_rejected() {
        let mut f = frame(0x2014, 0x99, 0x0f);
        for i in 0..f.len() {
            assert!(parse(&f[..i]).is_none());
        }
        f[2] = 0;
        assert!(parse(&f).is_none());
    }
    #[test]
    fn model_age_and_signal_filter() {
        let a = Advert {
            model: 0x2014,
            left: Some(80),
            rssi: -50,
            tick: 100,
            ..Default::default()
        };
        assert!(pick(std::slice::from_ref(&a), 0x200a, true, 100).is_none());
        assert!(pick(std::slice::from_ref(&a), 0x2014, false, 91_000).is_none());
        assert!(pick(&[a], 0x2014, true, 91_000).is_some());
    }
    proptest! {#[test]fn random_tlv_is_safe(data in proptest::collection::vec(any::<u8>(),0..1024)){if let Some(a)=parse(&data){for v in [a.left,a.right,a.case].into_iter().flatten(){prop_assert!(v<=100);}}}}
}

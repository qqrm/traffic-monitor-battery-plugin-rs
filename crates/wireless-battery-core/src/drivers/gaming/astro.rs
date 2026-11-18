//! ASTRO A50 X/Gen 5 and the legacy A50/A20 base-station protocols.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
const LEGACY: &[(u16, &str)] = &[
    (0x002c, "ASTRO A50 Gen 4"),
    (0x002d, "ASTRO A50 Gen 4"),
    (0x002a, "ASTRO A50 Gen 4"),
    (0x0015, "ASTRO A50 Gen 3"),
    (0x0014, "ASTRO A50 Gen 3"),
    (0x0018, "ASTRO A50 Gen 3"),
    (0x001d, "ASTRO A50 Gen 3"),
    (0x0026, "ASTRO A50 Gen 3"),
    (0x0037, "ASTRO A20 Wireless"),
    (0x0038, "ASTRO A20 Wireless"),
    (0x0039, "ASTRO A20 Wireless"),
    (0x0043, "ASTRO A20 Wireless"),
    (0x0044, "ASTRO A20 Wireless"),
    (0x0045, "ASTRO A20 Wireless"),
];
fn query_legacy(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    for _ in 0..2 {
        d.flush();
        d.write(&[2, cmd]).ok()?;
        let end = Deadline::new(500);
        while let Some(left) = end.remaining() {
            let Ok(r) = d.read(left) else {
                break;
            };
            if r.len() < 4 {
                break;
            }
            if r[0] != 2 {
                continue;
            }
            if r[1] == 1 {
                return None;
            }
            if r[1] == 2 {
                return Some(r[3]);
            }
        }
    }
    None
}
fn parse_modern(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 9
        || r[0] != 2
        || r[1] != 0x0c
        || r[2] < 6
        || usize::from(r[2]) + 3 > r.len()
        || r[3] != 0
        || r[4] != 6
        || !matches!(r[5], 0 | 0x0c)
        || r[6] > 100
    {
        return None;
    }
    Some((r[6], r[8] != 0))
}
fn modern_request() -> [u8; 64] {
    let mut r = [0; 64];
    r[..6].copy_from_slice(&[2, 0x0c, 3, 0, 6, 0x0c]);
    r
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for c in ctx.colls.clone() {
        if c.vid != 0x046d
            || !matches!(c.pid, 0x0b0b | 0x0b1c)
            || ctx.is_claimed(c.vid, c.pid)
            || c.usage_page != 0xff32
            || c.usage != 0x74
            || c.in_len != 64
            || c.out_len != 64
        {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        if d.write(&modern_request()).is_err() {
            continue;
        }
        let end = Deadline::new(1000);
        for _ in 0..8 {
            let Some(left) = end.remaining() else {
                break;
            };
            let Ok(r) = d.read(left) else {
                break;
            };
            let Some((pct, chg)) = parse_modern(&r) else {
                continue;
            };
            let mut s = DeviceStatus::new(
                format!("astro:{}", c.path),
                if c.pid == 0x0b0b {
                    "ASTRO A50 X"
                } else {
                    "ASTRO A50 Gen 5"
                },
                DeviceKind::Headset,
            );
            s.via = "USB base station".into();
            s.percent = Some(pct);
            s.charging = chg;
            ctx.add(s, c.vid, c.pid);
            break;
        }
    }
    for &(pid, name) in LEGACY {
        if ctx.is_claimed(0x9886, pid) {
            continue;
        }
        for c in ctx.find(0x9886, pid, |c| {
            (matches!(c.usage_page, 0xff32 | 0xff31 | 0xff00) && c.in_len >= 64 && c.out_len >= 64)
                || (c.usage_page == 0 && matches!(c.iface, 6 | -1))
        }) {
            let mut s = DeviceStatus::new(format!("astro:{pid:04X}"), name, DeviceKind::Headset);
            s.via = "USB base station".into();
            s.grace_secs = 1800;
            match ctx.open(&c, AccessMode::ReadWrite) {
                Ok(mut d) => {
                    let Some(st) = query_legacy(d.as_mut(), 0x54) else {
                        continue;
                    };
                    let docked = st & 1 != 0;
                    s.connected = docked || st & 2 != 0;
                    if s.connected
                        && let Some(bat) = query_legacy(d.as_mut(), 0x7c)
                    {
                        let pct = bat & 0x7f;
                        if pct <= 100 {
                            s.percent = Some(pct);
                            s.charging = bat & 0x80 != 0 || (docked && pct < 100);
                            if docked {
                                s.detail = "docked".into();
                            }
                            ctx.memory
                                .cached
                                .insert(s.key.clone(), (ctx.now_ms, s.clone()));
                        }
                    }
                }
                Err(_) => {
                    if let Some((_, cached)) = ctx.memory.cached.get(&s.key) {
                        s.percent = cached.percent;
                        s.charging = cached.charging;
                        s.detail = if cached.detail == "docked" {
                            "docked, Astro Command Center"
                        } else {
                            "Astro Command Center"
                        }
                        .into();
                    } else {
                        s.detail = "Astro Command Center".into();
                    }
                }
            }
            ctx.add(s, 0x9886, pid);
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upstream_astro_golden_and_rejections() {
        let r = vec![2, 12, 6, 0, 6, 12, 99, 100, 0];
        assert_eq!(parse_modern(&r), Some((99, false)));
        let mut zero = r.clone();
        zero[6] = 0;
        zero[8] = 1;
        assert_eq!(parse_modern(&zero), Some((0, true)));
        let mut push = r.clone();
        push[5] = 0;
        push[6] = 100;
        assert_eq!(parse_modern(&push), Some((100, false)));
        for field in 0..7 {
            let mut bad = r.clone();
            bad[field] = 255;
            assert!(parse_modern(&bad).is_none(), "field {field}");
        }
        for len in 0..r.len() {
            assert!(parse_modern(&r[..len]).is_none());
        }
        let req = modern_request();
        assert_eq!(&req[..6], &[2, 12, 3, 0, 6, 12]);
        assert!(req[6..].iter().all(|b| *b == 0));
    }
}

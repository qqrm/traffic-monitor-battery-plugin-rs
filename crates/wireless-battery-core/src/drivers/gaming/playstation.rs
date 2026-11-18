//! DualShock 4 / DualSense input battery layouts from Linux hid-playstation.
use super::{Deadline, path_hash};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, clamp100},
};
fn ds4(pid: u16) -> bool {
    matches!(pid, 0x05c4 | 0x09cc | 0x0ba0)
}
fn parse(pid: u16, bt: bool, r: &[u8]) -> Option<(u8, bool)> {
    let id = *r.first()?;
    if id == 1 && bt {
        return None;
    }
    if ds4(pid) {
        let at = match id {
            1 => 30,
            0x11 => 32,
            _ => return None,
        };
        let info = *r.get(at)?;
        if pid == 0x0ba0 && info == 0 {
            return None;
        }
        let level = i32::from(info & 0x0f);
        let cable = info & 0x10 != 0;
        Some((
            if cable {
                if level >= 11 {
                    100
                } else {
                    clamp100(level * 10)
                }
            } else {
                clamp100(level * 10 + 5)
            },
            cable && level < 11,
        ))
    } else {
        let at = match id {
            1 => 53,
            0x31 => 54,
            _ => return None,
        };
        let info = *r.get(at)?;
        let state = info >> 4;
        Some((
            if state == 2 {
                100
            } else {
                clamp100(i32::from(info & 0x0f) * 10 + 5)
            },
            matches!(state, 1 | 2),
        ))
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for c in ctx.colls.clone() {
        if c.vid != 0x054c
            || !(ds4(c.pid) || matches!(c.pid, 0x0ce6 | 0x0df2))
            || c.usage_page != 1
            || c.usage != 5
        {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let bt = c.in_len > 64;
        if bt {
            let _ = d.get_feature(5);
        }
        let end = Deadline::new(500);
        let mut found = None;
        while let Some(left) = end.remaining() {
            let Ok(r) = d.read(left) else {
                break;
            };
            if r.len() < 10 {
                continue;
            }
            if ds4(c.pid) && c.pid == 0x0ba0 && r.first() == Some(&1) && r.get(30) == Some(&0) {
                break;
            }
            if let Some(v) = parse(c.pid, bt, &r) {
                found = Some(v);
                break;
            }
        }
        let Some((pct, chg)) = found else {
            continue;
        };
        let name = if ds4(c.pid) {
            "DualShock 4"
        } else if c.pid == 0x0df2 {
            "DualSense Edge"
        } else {
            "DualSense"
        };
        let mut s = DeviceStatus::new(
            format!("ps:{:04X}:{}", c.pid, path_hash(&c.path)),
            name,
            DeviceKind::Gamepad,
        );
        s.via = if bt {
            "Bluetooth"
        } else if c.pid == 0x0ba0 {
            "Wireless adapter"
        } else {
            "USB cable"
        }
        .into();
        s.percent = Some(pct);
        s.charging = chg;
        ctx.add(s, c.vid, c.pid);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn battery_layouts_and_short_reports() {
        let mut r = vec![0; 64];
        r[0] = 1;
        r[30] = 0x15;
        assert_eq!(parse(0x05c4, false, &r), Some((50, true)));
        r[53] = 0x25;
        assert_eq!(parse(0x0ce6, false, &r), Some((100, true)));
        assert_eq!(parse(0x0ce6, true, &r), None);
        for n in 0..54 {
            assert!(parse(0x0ce6, false, &r[..n]).is_none());
        }
    }
}

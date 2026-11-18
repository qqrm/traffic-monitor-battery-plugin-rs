//! Logitech HID++ 1.0/2.0 feature discovery, based on the Logitech specification and Solaar.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, HidIo, guess_kind, interpolate},
};
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Data(Vec<u8>),
    Error(u8),
    None,
}
fn parse_reply(r: &[u8], header: [u8; 3]) -> Option<Reply> {
    if r.len() < 7 || !matches!(r[0], 0x10 | 0x11) || r[1] != header[0] {
        return None;
    }
    if r[2..4] == header[1..3] {
        return Some(Reply::Data(r[4..].to_vec()));
    }
    if matches!(r[2], 0xff | 0x8f) && r[3..5] == header[1..3] {
        return Some(Reply::Error(r[5]));
    }
    None
}
struct Hidpp {
    short: Option<Box<dyn HidIo>>,
    long: Option<Box<dyn HidIo>>,
}
impl Hidpp {
    fn open(
        ctx: &PollContext<'_>,
        short: Option<&HidCollection>,
        long: Option<&HidCollection>,
    ) -> Option<Self> {
        let s = Self {
            short: short.and_then(|c| ctx.open(c, AccessMode::ReadWrite).ok()),
            long: long.and_then(|c| ctx.open(c, AccessMode::ReadWrite).ok()),
        };
        (s.short.is_some() || s.long.is_some()).then_some(s)
    }
    fn request(
        &mut self,
        header: [u8; 3],
        params: &[u8],
        force_short: bool,
        timeout: u32,
    ) -> Reply {
        let long = self.long.is_some() && !force_short;
        let mut msg = vec![0; if long { 20 } else { 7 }];
        msg[0] = if long { 0x11 } else { 0x10 };
        msg[1..4].copy_from_slice(&header);
        let n = params.len().min(msg.len() - 4);
        msg[4..4 + n].copy_from_slice(&params[..n]);
        let writer = if long {
            self.long.as_mut()
        } else {
            self.short.as_mut()
        };
        let Some(writer) = writer else {
            return Reply::None;
        };
        if writer.write(&msg).is_err() {
            return Reply::None;
        }
        let end = Deadline::new(timeout);
        while let Some(left) = end.remaining() {
            for device in [&mut self.long, &mut self.short].into_iter().flatten() {
                let Ok(r) = device.read(left.min(15)) else {
                    continue;
                };
                if let Some(reply) = parse_reply(&r, header) {
                    return reply;
                }
            }
        }
        Reply::None
    }
    fn call(&mut self, idx: u8, feature: u8, function: u8, params: &[u8]) -> Option<Vec<u8>> {
        match self.request([idx, feature, (function << 4) | 0x0d], params, false, 500) {
            Reply::Data(p) => Some(p),
            _ => None,
        }
    }
    fn feature(&mut self, idx: u8, id: u16) -> Option<u8> {
        self.call(idx, 0, 0, &id.to_be_bytes())
            .and_then(|p| p.first().copied())
            .filter(|v| *v != 0)
    }
}
fn li_ion_percent(mv: i32) -> u8 {
    interpolate(
        mv,
        &[
            (4186, 100),
            (4067, 90),
            (3989, 80),
            (3922, 70),
            (3859, 60),
            (3811, 50),
            (3778, 40),
            (3751, 30),
            (3717, 20),
            (3671, 10),
            (3646, 5),
            (3579, 2),
            (3500, 0),
        ],
    )
}
fn headset_percent(pid: u16, mv: i32) -> u8 {
    let curve: &[(i32, i32)] = match pid {
        0x0a66 => &[
            (4200, 100),
            (3850, 50),
            (3790, 30),
            (3750, 20),
            (3680, 5),
            (3330, 0),
        ],
        0x0ac4 => &[
            (4175, 100),
            (3817, 50),
            (3766, 30),
            (3730, 20),
            (3664, 5),
            (3310, 0),
        ],
        0x0a5c | 0x0a89 | 0x0a5b | 0x0a87 | 0x0ab5 | 0x0afe => &[
            (4100, 100),
            (3950, 80),
            (3850, 60),
            (3750, 40),
            (3650, 20),
            (3500, 10),
            (3300, 5),
            (3150, 0),
        ],
        0x0aa7 | 0x0aaa | 0x0aba | 0x0afb => &[
            (4150, 100),
            (3830, 50),
            (3780, 30),
            (3740, 20),
            (3670, 5),
            (3320, 0),
        ],
        _ => &[
            (4100, 100),
            (3850, 50),
            (3780, 30),
            (3730, 20),
            (3650, 5),
            (3300, 0),
        ],
    };
    interpolate(mv, curve)
}
fn kind_from_type(t: u8) -> DeviceKind {
    match t {
        0 | 2 => DeviceKind::Keyboard,
        3..=5 => DeviceKind::Mouse,
        8 => DeviceKind::Headset,
        0x0b | 0x0c => DeviceKind::Gamepad,
        _ => DeviceKind::Other,
    }
}
fn battery20(h: &mut Hidpp, idx: u8, pid: u16, s: &mut DeviceStatus) -> bool {
    for id in [0x1004, 0x1000, 0x1001, 0x1f20] {
        let Some(f) = h.feature(idx, id) else {
            continue;
        };
        let Some(p) = h
            .call(idx, f, u8::from(id == 0x1004), &[])
            .filter(|p| p.len() >= 3)
        else {
            continue;
        };
        match id {
            0x1004 => {
                let (soc, level, st) = (p[0], p[1], p[2]);
                if (1..=100).contains(&soc) {
                    s.percent = Some(soc);
                } else if level != 0 {
                    let (pct, text) = if level & 8 != 0 {
                        (100, "Full")
                    } else if level & 4 != 0 {
                        (60, "Good")
                    } else if level & 2 != 0 {
                        (20, "Low")
                    } else {
                        (5, "Critical")
                    };
                    s.percent = Some(pct);
                    s.level_text = text.into();
                }
                s.charging = matches!(st, 1..=3);
            }
            0x1000 => {
                s.charging = matches!(p[2], 1..=4);
                s.percent = (p[0] <= 100).then_some(p[0]);
                if s.percent == Some(0) && p[2] == 3 {
                    s.percent = Some(100);
                }
            }
            0x1001 => {
                s.millivolts = u32::from(u16::from_be_bytes([p[0], p[1]]));
                s.charging = p[2] & 0x80 != 0;
                if s.millivolts != 0 {
                    s.percent = Some(li_ion_percent(s.millivolts as i32));
                }
            }
            _ => {
                s.millivolts = u32::from(u16::from_be_bytes([p[0], p[1]]));
                s.charging = p[2] == 3;
                if s.millivolts != 0 {
                    s.percent = Some(headset_percent(pid, s.millivolts as i32));
                }
            }
        }
        return true;
    }
    false
}
fn name_and_type(h: &mut Hidpp, idx: u8, s: &mut DeviceStatus) {
    let Some(f) = h.feature(idx, 5) else {
        return;
    };
    if let Some(p) = h.call(idx, f, 0, &[]).filter(|p| !p.is_empty()) {
        let len = usize::from(p[0]);
        let mut name = Vec::new();
        while name.len() < len {
            let Some(p) = h
                .call(idx, f, 1, &[name.len() as u8])
                .filter(|p| !p.is_empty())
            else {
                break;
            };
            let before = name.len();
            for byte in p {
                if name.len() >= len || byte == 0 {
                    break;
                }
                name.push(byte);
            }
            if name.len() == before {
                break;
            }
        }
        if !name.is_empty() {
            let name = String::from_utf8_lossy(&name);
            s.name =
                if name.starts_with("Logitech") || name.starts_with("G ") || name.starts_with("MX")
                {
                    name.into_owned()
                } else {
                    format!("Logitech {name}")
                };
        }
    }
    if let Some(p) = h.call(idx, f, 2, &[]).filter(|p| !p.is_empty()) {
        s.kind = kind_from_type(p[0]);
    }
}
fn unit_id(h: &mut Hidpp, idx: u8) -> Option<String> {
    let f = h.feature(idx, 3)?;
    let p = h.call(idx, f, 0, &[])?;
    if p.len() < 5 || p[1..5].iter().all(|b| *b == 0) {
        return None;
    }
    Some(format!("{:02X}{:02X}{:02X}{:02X}", p[1], p[2], p[3], p[4]))
}
fn battery10(h: &mut Hidpp, idx: u8, s: &mut DeviceStatus) -> bool {
    if let Reply::Data(p) = h.request([idx, 0x81, 0x0d], &[], true, 500)
        && p.len() >= 3
        && (1..=100).contains(&p[0])
    {
        s.percent = Some(p[0]);
        s.charging = (0x21..=0x26).contains(&p[2]);
        return true;
    }
    if let Reply::Data(p) = h.request([idx, 0x81, 7], &[], true, 500)
        && p.len() >= 2
        && p[0] != 0
    {
        s.percent = Some([0, 5, 10, 20, 35, 50, 75, 100][usize::from(p[0].min(7))]);
        s.level_text = if p[0] >= 7 {
            "Full"
        } else if p[0] >= 5 {
            "Good"
        } else if p[0] >= 3 {
            "Low"
        } else {
            "Critical"
        }
        .into();
        s.charging = (0x21..=0x26).contains(&p[1]);
        return true;
    }
    false
}
fn physical_key(c: &HidCollection) -> String {
    let path = c.path.to_lowercase();
    let mut parts = path.split('#');
    let _ = parts.next();
    let Some(hw) = parts.next() else {
        return String::new();
    };
    let Some(instance) = parts.next() else {
        return String::new();
    };
    if parts.next().is_none() {
        return String::new();
    }
    let mut hw = hw.to_owned();
    if let Some(col) = hw.find("&col")
        && hw.get(col..col + 6).is_some()
    {
        hw.replace_range(col..col + 6, "");
    }
    let instance = instance.rsplit_once('&').map_or(instance, |(base, _)| base);
    format!("{hw}#{instance}")
}
fn poll_device(
    ctx: &mut PollContext<'_>,
    pid: u16,
    short: &[HidCollection],
    long: &[HidCollection],
    suffix: &str,
) -> bool {
    let Some(c) = long.first().or_else(|| short.first()) else {
        return false;
    };
    let Some(mut h) = Hidpp::open(ctx, short.first(), long.first()) else {
        return false;
    };
    let product = &c.product;
    let receiver = product.contains("Receiver") || product.contains("USB Receiver");
    let path = c.path.to_lowercase();
    let bluetooth = path.contains("{00001812-") || path.contains("{00001124-");
    let passthrough = pid == 0xc54f;
    let direct = if passthrough {
        false
    } else if bluetooth {
        true
    } else if receiver {
        false
    } else {
        matches!(h.request([0xff,0,0x1d],&[0,0,0x5a],false,400),Reply::Data(ref p)if p.len()>=3&&p[0]>=2)
    };
    let indices: &[u8] = if passthrough {
        &[1]
    } else if direct {
        &[0xff]
    } else {
        &[1, 2, 3, 4, 5, 6]
    };
    let mut any = false;
    for &idx in indices {
        let name = if idx == 0xff && !product.is_empty() {
            product.as_str()
        } else {
            "Logitech wireless device"
        };
        let mut s = DeviceStatus::new(
            format!("logi:{pid:04X}{suffix}:{idx}"),
            name,
            if passthrough {
                DeviceKind::Mouse
            } else {
                guess_kind(name)
            },
        );
        s.via = if idx == 0xff {
            "USB / Bluetooth"
        } else {
            "Logitech receiver"
        }
        .into();
        s.grace_secs = if idx == 0xff { 0 } else { 1800 };
        s.vid = 0x046d;
        let found = match h.request([idx, 0, 0x1d], &[0, 0, 0x5a], false, 400) {
            Reply::Data(p) if p.len() >= 3 && p[0] >= 2 => {
                name_and_type(&mut h, idx, &mut s);
                let found = battery20(&mut h, idx, pid, &mut s);
                if found {
                    if let Some(unit) = unit_id(&mut h, idx) {
                        s.key = format!("logi:unit:{unit}");
                        if idx == 0xff {
                            s.grace_secs = 60;
                        }
                    }
                    if s.kind == DeviceKind::Other
                        && long.first().is_some_and(|c| c.usage_page == 0xff43)
                    {
                        s.kind = DeviceKind::Headset;
                    }
                }
                found
            }
            Reply::Error(1) => battery10(&mut h, idx, &mut s),
            _ => false,
        };
        if found {
            if s.kind == DeviceKind::Other {
                s.kind = guess_kind(&s.name);
            }
            ctx.out.push(s);
            any = true;
        }
    }
    any
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x046d) {
        let passthrough = pid == 0xc54f;
        let shorts = ctx.find(vid, pid, |c| {
            c.out_len == 7
                && ((c.usage_page == 0xff00 && c.usage == 1)
                    || (passthrough && c.usage_page == 0xff43 && c.usage == 0x0301))
        });
        let longs = ctx.find(vid, pid, |c| {
            c.out_len == 20
                && ((c.usage_page == 0xff00 && c.usage == 2)
                    || (c.usage_page == 0xff43
                        && (c.usage == 0x0202 || (passthrough && c.usage == 0x0302))))
        });
        let mut groups = Vec::new();
        for c in shorts.iter().chain(longs.iter()) {
            let key = physical_key(c);
            if !groups.contains(&key) {
                groups.push(key);
            }
        }
        let mut any = false;
        for (g, key) in groups.iter().enumerate() {
            let short: Vec<_> = shorts
                .iter()
                .filter(|c| physical_key(c) == *key)
                .cloned()
                .collect();
            let long: Vec<_> = longs
                .iter()
                .filter(|c| physical_key(c) == *key)
                .cloned()
                .collect();
            let suffix = if g == 0 {
                String::new()
            } else {
                format!("#{}", g + 1)
            };
            any |= poll_device(ctx, pid, &short, &long, &suffix);
        }
        if any {
            ctx.claim(vid, pid);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidpp_replies_are_scoped_to_device_feature_and_software() {
        let r = [0x11, 1, 4, 0x1d, 88, 0, 1];
        assert_eq!(
            parse_reply(&r, [1, 4, 0x1d]),
            Some(Reply::Data(vec![88, 0, 1]))
        );
        assert!(parse_reply(&r, [2, 4, 0x1d]).is_none());
        assert!(parse_reply(&r, [1, 4, 0x1e]).is_none());
        assert_eq!(
            parse_reply(&[0x10, 1, 0x8f, 0, 0x1d, 1, 0], [1, 0, 0x1d]),
            Some(Reply::Error(1))
        );
        for n in 0..7 {
            assert!(parse_reply(&r[..n], [1, 4, 0x1d]).is_none());
        }
    }
    #[test]
    fn collections_group_without_collapsing_identical_receivers() {
        let mut c = HidCollection {
            path: r"\\?\hid#vid_046d&pid_c547&mi_02&col01#8&2a2b3c4d&0&0000#{guid}".into(),
            ..HidCollection::default()
        };
        let a = physical_key(&c);
        c.path = c.path.replace("col01", "col02").replace("0000#", "0001#");
        assert_eq!(physical_key(&c), a);
        c.path = c.path.replace("2a2b3c4d", "other");
        assert_ne!(physical_key(&c), a);
        assert_eq!(physical_key(&HidCollection::default()), "");
    }
    #[test]
    fn all_voltage_curves_preserve_calibration_points() {
        assert_eq!(li_ion_percent(3811), 50);
        assert_eq!(headset_percent(0x0a66, 3850), 50);
        assert_eq!(headset_percent(0x0ac4, 3766), 30);
        assert_eq!(headset_percent(0x0a5c, 3500), 10);
        assert_eq!(headset_percent(0x0aa7, 3830), 50);
    }
}

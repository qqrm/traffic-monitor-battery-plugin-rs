//! OpenRazer's 90-byte feature-report mailbox protocol and exact device-kind tables.
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, HidIo, clamp100, guess_kind, kind_from_collections},
};
fn keyboard_tid(pid: u16) -> Option<u8> {
    match pid {
        0x025c | 0x0271 | 0x0290 | 0x0296 | 0x02ba | 0x02c9 | 0x02d2 | 0x02d5 => Some(0x9f),
        0x0258 | 0x0292 | 0x0298 | 0x02b9 | 0x02cd | 0x02d4 | 0x02d7 => Some(0x1f),
        0x025a => Some(0x3f),
        _ => None,
    }
}
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Data(Vec<u8>),
    Busy,
    Offline,
    Unsupported,
    Missing,
}
fn request(tid: u8, cls: u8, id: u8, size: u8) -> [u8; 91] {
    let mut rep = [0; 91];
    rep[2] = tid;
    rep[6] = size;
    rep[7] = cls;
    rep[8] = id;
    rep[89] = rep[3..89].iter().fold(0, |a, b| a ^ b);
    rep
}
fn parse(resp: &[u8], tid: u8, cls: u8, id: u8, size: u8) -> Option<Reply> {
    if resp.len() < 91 {
        return None;
    }
    let a = &resp[1..91];
    let crc = a[2..88].iter().fold(0, |a, b| a ^ b);
    if a[1] != tid
        || a[2..5] != [0, 0, 0]
        || a[5] != size
        || a[6] != cls
        || a[7] != id
        || a[88] != crc
    {
        return None;
    }
    Some(match a[0] {
        1 => Reply::Busy,
        2 => Reply::Data(a[8..88].to_vec()),
        4 => Reply::Offline,
        3 | 5 => Reply::Unsupported,
        _ => Reply::Missing,
    })
}
fn command(d: &mut dyn HidIo, pid: u16, tid: u8, id: u8) -> Reply {
    let rep = request(tid, 7, id, 2);
    let mut send = true;
    let mut result = Reply::Missing;
    for attempt in 0..8 {
        if send && d.set_feature(&rep).is_err() {
            return Reply::Missing;
        }
        d.delay(if keyboard_tid(pid).is_some() {
            5
        } else if attempt == 0 {
            15
        } else {
            40
        });
        send = true;
        result = Reply::Missing;
        let Ok(resp) = d.get_feature(0) else {
            continue;
        };
        match parse(&resp, tid, 7, id, 2) {
            Some(Reply::Busy) => send = false,
            Some(Reply::Data(p)) => return Reply::Data(p),
            Some(Reply::Unsupported) => return Reply::Unsupported,
            Some(Reply::Offline) => result = Reply::Offline,
            _ => {}
        }
    }
    result
}
fn clean_name(mut name: String) -> String {
    for suffix in [
        " Dongle",
        " (Wired)",
        " (Wireless)",
        " Wireless Receiver",
        " Receiver",
        " HyperSpeed Dongle",
    ] {
        if name.len() > suffix.len() && name.ends_with(suffix) {
            name.truncate(name.len() - suffix.len());
        }
    }
    if name.is_empty() {
        "Razer device".into()
    } else {
        name
    }
}
fn kind(colls: &[HidCollection], vid: u16, pid: u16) -> DeviceKind {
    if vid == 0x1532 {
        if KEYBOARD_PIDS.contains(&pid) {
            return DeviceKind::Keyboard;
        }
        if MOUSE_PIDS.contains(&pid) {
            return DeviceKind::Mouse;
        }
    }
    kind_from_collections(colls, vid, pid)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut seen = Vec::<String>::new();
    for (vid, pid) in ctx.products(0x1532) {
        for c in ctx.find(vid, pid, |c| c.feature_len == 91) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let tids =
                keyboard_tid(pid).map_or_else(|| vec![0x1f, 0x3f, 0xff, 8, 0x9f], |tid| vec![tid]);
            let mut result = Reply::Missing;
            let mut tid = 0;
            let mut saw_offline = false;
            for t in tids {
                match command(d.as_mut(), pid, t, 0x80) {
                    Reply::Data(args) => {
                        result = Reply::Data(args);
                        tid = t;
                        break;
                    }
                    Reply::Offline => saw_offline = true,
                    _ => {}
                }
            }
            if !matches!(result, Reply::Data(_)) && saw_offline {
                result = Reply::Offline;
            }
            if !matches!(result, Reply::Data(_) | Reply::Offline) {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("razer:{pid:04X}"),
                clean_name(c.product.clone()),
                kind(&ctx.colls, vid, pid),
            );
            if s.kind == DeviceKind::Other {
                s.kind = guess_kind(&s.name);
            }
            s.via = "Razer receiver".into();
            s.grace_secs = 120;
            match result {
                Reply::Offline => s.connected = false,
                Reply::Data(args) => {
                    s.percent = Some(clamp100((i32::from(args[1]) * 100 + 127) / 255));
                    if let Reply::Data(ch) = command(d.as_mut(), pid, tid, 0x84) {
                        s.charging = ch[1] == 1;
                    }
                }
                _ => {}
            }
            if !seen.contains(&s.name) {
                seen.push(s.name.clone());
                ctx.add(s, vid, pid);
            } else {
                ctx.claim(vid, pid);
                if s.charging {
                    for other in &mut ctx.out {
                        if other.name == s.name {
                            other.charging = true;
                        }
                    }
                }
            }
            break;
        }
    }
}
// Exact OpenRazer ID table retained from the pinned upstream source.
const KEYBOARD_PIDS: &[u16] = &[
    0x010D, 0x010E, 0x010F, 0x0111, 0x0113, 0x0118, 0x011A, 0x011B, 0x011C, 0x0201, 0x0202, 0x0203,
    0x0204, 0x0205, 0x0207, 0x0208, 0x0209, 0x020F, 0x0210, 0x0211, 0x0214, 0x0216, 0x0217, 0x021A,
    0x021E, 0x021F, 0x0220, 0x0221, 0x0224, 0x0225, 0x0226, 0x0227, 0x0228, 0x022A, 0x022B, 0x022C,
    0x022D, 0x022F, 0x0232, 0x0233, 0x0234, 0x0235, 0x0237, 0x0239, 0x023A, 0x023B, 0x023F, 0x0240,
    0x0241, 0x0243, 0x0244, 0x0245, 0x0246, 0x024A, 0x024B, 0x024C, 0x024D, 0x024E, 0x0252, 0x0253,
    0x0255, 0x0256, 0x0257, 0x0258, 0x0259, 0x025A, 0x025C, 0x025D, 0x025E, 0x0266, 0x0268, 0x0269,
    0x026A, 0x026B, 0x026C, 0x026D, 0x026E, 0x026F, 0x0270, 0x0271, 0x0276, 0x0279, 0x027A, 0x0282,
    0x0287, 0x028A, 0x028B, 0x028C, 0x028D, 0x028F, 0x0290, 0x0292, 0x0293, 0x0294, 0x0295, 0x0296,
    0x0298, 0x029D, 0x029E, 0x029F, 0x02A0, 0x02A1, 0x02A2, 0x02A3, 0x02A5, 0x02A6, 0x02A7, 0x02B0,
    0x02B6, 0x02B8, 0x02B9, 0x02BA, 0x02C5, 0x02C6, 0x02C7, 0x02C9, 0x02CD, 0x02CF, 0x02D2, 0x02D4,
    0x02D5, 0x02D7, 0x02E0, 0x02E1, 0x02EA, 0x0A24,
];

// Exact OpenRazer ID table retained from the pinned upstream source.
const MOUSE_PIDS: &[u16] = &[
    0x0013, 0x0015, 0x0016, 0x001F, 0x0020, 0x0024, 0x0025, 0x0029, 0x002E, 0x002F, 0x0032, 0x0034,
    0x0036, 0x0037, 0x0038, 0x0039, 0x003E, 0x003F, 0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045,
    0x0046, 0x0048, 0x004C, 0x004F, 0x0050, 0x0053, 0x0054, 0x0059, 0x005A, 0x005B, 0x005C, 0x005E,
    0x005F, 0x0060, 0x0062, 0x0064, 0x0065, 0x0067, 0x006A, 0x006B, 0x006C, 0x006E, 0x006F, 0x0070,
    0x0071, 0x0072, 0x0073, 0x0077, 0x0078, 0x007A, 0x007B, 0x007C, 0x007D, 0x0080, 0x0083, 0x0084,
    0x0085, 0x0086, 0x0088, 0x008A, 0x008C, 0x008D, 0x008F, 0x0090, 0x0091, 0x0094, 0x0095, 0x0096,
    0x0098, 0x0099, 0x009A, 0x009C, 0x009E, 0x009F, 0x00A1, 0x00A3, 0x00A5, 0x00A6, 0x00A7, 0x00A8,
    0x00AA, 0x00AB, 0x00AF, 0x00B0, 0x00B2, 0x00B3, 0x00B4, 0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BE,
    0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C7, 0x00C8, 0x00CB, 0x00CC, 0x00CD,
    0x00D0, 0x00D1, 0x00D3, 0x00D4, 0x00D6, 0x00D7, 0x00DA, 0x00DB, 0x00DE, 0x00DF, 0x00E0, 0x00E5,
    0x00E6,
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_foreign_or_corrupt_mailbox_replies() {
        let mut r = request(0x9f, 7, 0x80, 2);
        r[1] = 2;
        r[10] = 128;
        r[89] = r[3..89].iter().fold(0, |a, b| a ^ b);
        assert!(matches!(parse(&r, 0x9f, 7, 0x80, 2), Some(Reply::Data(_))));
        for n in 0..91 {
            assert!(parse(&r[..n], 0x9f, 7, 0x80, 2).is_none());
        }
        for field in [2, 3, 4, 5, 6, 7, 8, 89] {
            let mut bad = r;
            bad[field] ^= 1;
            assert!(parse(&bad, 0x9f, 7, 0x80, 2).is_none());
        }
    }
    #[test]
    fn exact_keyboard_and_mouse_ids_override_macro_collections() {
        assert_eq!(kind(&[], 0x1532, 0x02c9), DeviceKind::Keyboard);
        assert_eq!(kind(&[], 0x1532, 0x00e6), DeviceKind::Mouse);
        assert_eq!(keyboard_tid(0x02c9), Some(0x9f));
    }
}

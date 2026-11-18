//! ASUS ROG, Omni Receiver, Pelta and Delta II query protocols from the upstream ROG driver.
//! Model data also originates in SteveWang92/peripheral-battery-tray and 1gcat/BatteryTool.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Model {
    pid: u16,
    name: &'static str,
    kind: DeviceKind,
    report_id: u8,
    iface: i32,
    col: Option<&'static str>,
    offset: usize,
    scale: u16,
}
const MODELS: &[Model] = &[
    Model {
        pid: 0x1A85,
        name: "ROG Azoth",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A85,
        name: "ROG Azoth",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A83,
        name: "ROG Azoth",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B42,
        name: "ROG Azoth Extreme",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B3F,
        name: "ROG Azoth Extreme",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1CF1,
        name: "ROG Azoth Extreme SE",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1CEF,
        name: "ROG Azoth Extreme SE",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1C25,
        name: "ROG Azoth X",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1C24,
        name: "ROG Azoth X",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x193E,
        name: "ROG Falchion",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x193C,
        name: "ROG Falchion",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1B04,
        name: "ROG Falchion RX",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: -1,
        col: None,
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1B06,
        name: "ROG Falchion RX Low Profile",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 11,
        scale: 1,
    },
    Model {
        pid: 0x1AB0,
        name: "ROG Strix Scope II 96",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1AAE,
        name: "ROG Strix Scope II 96",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B7A,
        name: "ROG Strix Scope II 96 RX",
        kind: DeviceKind::Keyboard,
        report_id: 2,
        iface: 2,
        col: Some("col02"),
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1B78,
        name: "ROG Strix Scope II 96 RX",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x1A07,
        name: "ROG Strix Scope RX TKL",
        kind: DeviceKind::Keyboard,
        report_id: 0,
        iface: -1,
        col: None,
        offset: 6,
        scale: 1,
    },
    Model {
        pid: 0x18E5,
        name: "ROG Chakram",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x18E3,
        name: "ROG Chakram",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A1A,
        name: "ROG Chakram X",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A18,
        name: "ROG Chakram X",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x18A0,
        name: "ROG Gladius II Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 2,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x197F,
        name: "ROG Gladius III Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x197D,
        name: "ROG Gladius III Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A72,
        name: "ROG Gladius III Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A70,
        name: "ROG Gladius III Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B0C,
        name: "ROG Gladius III Aimpoint EVA-02",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B0A,
        name: "ROG Gladius III Aimpoint EVA-02",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A94,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A92,
        name: "ROG Harpe Ace Aim Lab Edition",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B68,
        name: "ROG Harpe Ace Extreme",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B69,
        name: "ROG Harpe Ace Extreme",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B67,
        name: "ROG Harpe Ace Extreme",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B65,
        name: "ROG Harpe Ace Mini",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B63,
        name: "ROG Harpe Ace Mini",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1AD0,
        name: "ROG Harpe II Ace",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C69,
        name: "ROG Harpe II Ace",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1960,
        name: "ROG Keris Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x195E,
        name: "ROG Keris Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A59,
        name: "ROG Keris Wireless EVA Edition",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A57,
        name: "ROG Keris Wireless EVA Edition",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A6A,
        name: "ROG Keris Wireless Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A68,
        name: "ROG Keris Wireless Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1A66,
        name: "ROG Keris Wireless Aimpoint",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B1A,
        name: "ROG Keris II Ace",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B18,
        name: "ROG Keris II Ace",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1B16,
        name: "ROG Keris II Ace",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C0E,
        name: "ROG Keris II Origin",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1C0C,
        name: "ROG Keris II Origin",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1D4E,
        name: "ROG Keris II Origin KJP",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1D4C,
        name: "ROG Keris II Origin KJP",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1908,
        name: "ROG Pugio II",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1906,
        name: "ROG Pugio II",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1979,
        name: "ROG Spatha X",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x1977,
        name: "ROG Spatha X",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 1,
    },
    Model {
        pid: 0x18B4,
        name: "ROG Strix Carry",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 1,
        col: None,
        offset: 7,
        scale: 25,
    },
    Model {
        pid: 0x1949,
        name: "ROG Strix Impact II Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1947,
        name: "ROG Strix Impact II Wireless",
        kind: DeviceKind::Mouse,
        report_id: 0,
        iface: 0,
        col: None,
        offset: 5,
        scale: 25,
    },
    Model {
        pid: 0x1AD7,
        name: "ROG Strix Impact III Wireless",
        kind: DeviceKind::Mouse,
        report_id: 3,
        iface: 2,
        col: Some("col03"),
        offset: 5,
        scale: 1,
    },
];

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Ok(Vec<u8>),
    Asleep,
}
fn query(d: &mut dyn HidIo, rid: u8, cmd: u8, sub: u8) -> Option<Reply> {
    d.flush();
    d.write(&[rid, cmd, sub]).ok()?;
    let end = Deadline::new(500);
    while let Some(left) = end.remaining() {
        let mut r = d.read(left).ok()?;
        if r.len() < 11 {
            return None;
        }
        // HidIo removes only an unnumbered report's leading zero. Restore its slot.
        if rid == 0 {
            r.insert(0, 0);
        }
        if r.len() < 12 {
            continue;
        }
        if r[1..3] == [0xff, 0xaa] {
            return Some(Reply::Asleep);
        }
        if r[1] == cmd && r[2] == sub {
            return Some(Reply::Ok(r));
        }
    }
    None
}
fn read_model(d: &mut dyn HidIo, m: &Model) -> Option<DeviceStatus> {
    let reply = query(
        d,
        m.report_id,
        0x12,
        if m.kind == DeviceKind::Keyboard { 1 } else { 7 },
    )?;
    let mut s = DeviceStatus::new(
        format!(
            "rog:{:04X}:{}",
            m.pid,
            if m.kind == DeviceKind::Keyboard {
                "kb"
            } else {
                "ms"
            }
        ),
        m.name,
        m.kind,
    );
    s.vid = 0x0b05;
    s.via = if m.report_id != 0 {
        "ROG Omni Receiver"
    } else {
        "2.4 GHz receiver / USB"
    }
    .into();
    match reply {
        Reply::Asleep => s.asleep = true,
        Reply::Ok(r) => {
            let battery = *r.get(m.offset)?;
            if m.kind == DeviceKind::Keyboard {
                s.percent = (battery <= 100).then_some(battery);
                s.charging = r[9] == 1;
            } else {
                let value = u16::from(battery) * m.scale;
                if (1..=100).contains(&value) {
                    s.percent = Some(value as u8);
                } else {
                    s.asleep = true;
                }
                s.charging = r[10] != 0;
            }
        }
    }
    Some(s)
}
fn add_once(ctx: &mut PollContext<'_>, seen: &mut BTreeSet<String>, s: DeviceStatus) {
    if seen.insert(s.name.clone()) {
        ctx.out.push(s);
    }
}
fn poll_omni(ctx: &mut PollContext<'_>, seen: &mut BTreeSet<String>) {
    if ctx.is_claimed(0x0b05, 0x1ace) {
        return;
    }
    let Some(c) = ctx
        .find(0x0b05, 0x1ace, |c| {
            c.iface == 2 && c.out_len >= 12 && c.path.to_ascii_lowercase().contains("col01")
        })
        .into_iter()
        .next()
    else {
        return;
    };
    let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
        return;
    };
    let Some(Reply::Ok(r)) = query(d.as_mut(), 1, 0xa0, 0) else {
        return;
    };
    ctx.claim(0x0b05, 0x1ace);
    for slot in r[5..].chunks(4) {
        if slot.len() < 2 {
            break;
        }
        let pid = u16::from_le_bytes([slot[0], slot[1]]);
        if pid == 0 {
            break;
        }
        let Some(m) = MODELS.iter().find(|m| m.pid == pid && m.report_id != 0) else {
            continue;
        };
        let Some(tag) = m.col else {
            continue;
        };
        for c in ctx.find(0x0b05, 0x1ace, |c| {
            c.iface == 2 && c.out_len >= 12 && c.path.to_ascii_lowercase().contains(tag)
        }) {
            let Ok(mut dev) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            if let Some(s) = read_model(dev.as_mut(), m) {
                add_once(ctx, seen, s);
                break;
            }
        }
    }
}
fn pelta_reply(r: &[u8], cmd: u8) -> Option<Reply> {
    if r.len() < 8 || r[0] != 0xcc {
        return None;
    }
    if r[1..3] == [0xff, 0xaa] {
        return Some(Reply::Asleep);
    }
    if r[1] != 0x12 {
        return None;
    }
    if r[5..7] == [0xff, 0xaa] {
        return Some(Reply::Asleep);
    }
    (r[2] == cmd).then(|| Reply::Ok(r.to_vec()))
}
fn pelta_query(d: &mut dyn HidIo, cmd: u8) -> Option<Reply> {
    d.flush();
    let end = Deadline::new(1200);
    let out = [0xcc, 0x12, cmd];
    let mut r = match d.set_output_and_read(&out, 1200) {
        Ok(r) => r,
        Err(_) => {
            d.write(&out).ok()?;
            d.read(end.remaining()?).ok()?
        }
    };
    while r.len() >= 8 {
        if let Some(reply) = pelta_reply(&r, cmd) {
            return Some(reply);
        }
        r = d.read(end.remaining()?).ok()?;
    }
    None
}
fn poll_pelta(ctx: &mut PollContext<'_>) {
    for (pid, name) in [(0x1b84, "ROG Pelta"), (0x1afa, "ROG Delta II")] {
        if ctx.is_claimed(0x0b05, pid) {
            continue;
        }
        for c in ctx.find(0x0b05, pid, |c| {
            c.iface == 3
                && c.usage_page == 0xff00
                && c.usage == 1
                && c.in_len >= 8
                && c.out_len >= 8
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(reply) = pelta_query(d.as_mut(), 7) else {
                continue;
            };
            let mut s = DeviceStatus::new(format!("rog:{pid:04X}:hs"), name, DeviceKind::Headset);
            match reply {
                Reply::Asleep => s.asleep = true,
                Reply::Ok(r) => {
                    if r[6] <= 100 {
                        s.percent = Some(r[6]);
                    } else {
                        s.asleep = true;
                    }
                    if let Some(Reply::Ok(charge)) = pelta_query(d.as_mut(), 8) {
                        s.charging = charge[5] == 1;
                    }
                }
            }
            ctx.add(s, 0x0b05, pid);
            break;
        }
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut seen = BTreeSet::new();
    poll_pelta(ctx);
    poll_omni(ctx, &mut seen);
    for m in MODELS {
        if ctx.is_claimed(0x0b05, m.pid) {
            continue;
        }
        for c in ctx.find(0x0b05, m.pid, |c| {
            c.out_len >= 12
                && c.usage_page >= 0xff00
                && (m.iface < 0 || c.iface == m.iface)
                && m.col
                    .is_none_or(|tag| c.path.to_ascii_lowercase().contains(tag))
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(s) = read_model(d.as_mut(), m) else {
                continue;
            };
            let awake = format!("rog:awake:{:04X}", m.pid);
            if m.report_id != 0 {
                if s.asleep && !ctx.memory.numbers.contains_key(&awake) {
                    continue;
                }
                if !s.asleep {
                    ctx.memory.numbers.insert(awake, 1);
                }
            }
            add_once(ctx, &mut seen, s);
            ctx.claim(0x0b05, m.pid);
            break;
        }
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::test_support::{Backend, Op};
    use super::*;
    use crate::hid::HidCollection;
    fn coll(pid: u16, iface: i32, path: &str) -> HidCollection {
        HidCollection {
            vid: 0x0b05,
            pid,
            iface,
            path: path.into(),
            usage_page: 0xff00,
            usage: 1,
            in_len: 64,
            out_len: 64,
            ..HidCollection::default()
        }
    }
    #[test]
    fn numbered_and_unnumbered_offsets() {
        for (pid, iface, path, rid, offset, sub, raw, expected, charge_at) in [
            (0x1a85, 2, "foo&Col02", 2, 6, 1, 86, 86, 9),
            (0x193e, 1, "foo", 0, 11, 1, 75, 75, 9),
            (0x18e5, 0, "foo", 0, 5, 7, 3, 75, 10),
        ] {
            let mut r = vec![0; 12];
            r[0] = rid;
            r[1] = 0x12;
            r[2] = sub;
            r[offset] = raw;
            r[charge_at] = 1;
            if rid == 0 {
                r.remove(0);
            }
            let b = Backend::new(vec![coll(pid, iface, path)], vec![r]);
            let (out, claimed) = b.run(poll);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].percent, Some(expected));
            assert!(out[0].charging);
            assert!(claimed.contains(&(0x0b05, pid)));
            assert!(
                b.state
                    .lock()
                    .unwrap()
                    .calls
                    .contains(&Op::Write(vec![rid, 0x12, sub]))
            );
        }
    }
    #[test]
    fn unpaired_omni_channel_does_not_create_phantom_device() {
        let mut sleep = vec![0; 12];
        sleep[..3].copy_from_slice(&[3, 0xff, 0xaa]);
        let b = Backend::new(vec![coll(0x1ad0, 2, "col03")], vec![sleep]);
        assert!(b.run(poll).0.is_empty());
        let b = Backend::new(vec![coll(0x1ad0, 2, "col02")], Vec::new());
        assert!(b.run(poll).0.is_empty());
        assert!(b.state.lock().unwrap().calls.is_empty());
    }
    #[test]
    fn pelta_sleep_codes_bounds_and_unrelated_commands() {
        assert_eq!(
            pelta_reply(&[0xcc, 0xff, 0xaa, 0, 0, 0, 0, 0], 7),
            Some(Reply::Asleep)
        );
        assert_eq!(
            pelta_reply(&[0xcc, 0x12, 7, 0, 0, 0xff, 0xaa, 0], 7),
            Some(Reply::Asleep)
        );
        assert!(pelta_reply(&[0xcc, 0x12, 8, 0, 0, 1, 85, 0], 7).is_none());
        for n in 0..8 {
            assert!(pelta_reply(&vec![0; n], 7).is_none());
        }
    }
    #[test]
    fn pelta_output_report_and_battery_charge_queries() {
        let b = Backend::new(vec![coll(0x1b84, 3, "pelta")], Vec::new());
        b.state.lock().unwrap().output_replies.extend([
            vec![0xcc, 0x12, 7, 0, 0, 10, 56, 10],
            vec![0xcc, 0x12, 8, 0, 0, 1, 0, 0],
        ]);
        let (out, _) = b.run(poll);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, Some(56));
        assert!(out[0].charging);
        let calls = &b.state.lock().unwrap().calls;
        assert!(calls.contains(&Op::SetOutput(vec![0xcc, 0x12, 7])));
        assert!(calls.contains(&Op::SetOutput(vec![0xcc, 0x12, 8])));
    }
}

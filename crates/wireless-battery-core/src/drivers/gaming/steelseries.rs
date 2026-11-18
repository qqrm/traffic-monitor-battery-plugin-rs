//! SteelSeries headset (HeadsetControl) and mouse (rivalcfg) protocols.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, HidIo, clamp100, map_to100},
};
#[derive(Clone, Copy)]
enum Protocol {
    Arctis1,
    Arctis7,
    Arctis9,
    Pro,
    NovaPro,
    Nova,
    Aerox,
    Rival,
    RivalPro,
}
fn protocol(c: &HidCollection) -> Option<Protocol> {
    let (p, filter) = match c.pid {
        0x12b3 | 0x12b6 | 0x12d7 => (
            Protocol::Arctis1,
            c.usage_page == 0xff43 && c.usage == 0x0202,
        ),
        0x1260 | 0x12ad | 0x1252 => (
            Protocol::Arctis7,
            c.usage_page == 0xff43 && c.usage == 0x0202,
        ),
        0x12c2 => (Protocol::Arctis9, c.iface == 0 && c.out_len > 0),
        0x1290 => (Protocol::Pro, c.iface == 0 && c.out_len > 0),
        0x12e0 | 0x225d => (Protocol::NovaPro, c.iface == 4 && c.out_len > 0),
        0x220e | 0x2212 | 0x2216 | 0x2236 | 0x2269 | 0x226d | 0x2232 | 0x2253 | 0x230a | 0x2202
        | 0x22a1 | 0x227e | 0x2206 | 0x2258 | 0x229e | 0x22ad | 0x223a | 0x22a9 | 0x227a
        | 0x22a4 | 0x22a5 | 0x220a | 0x22a7 => {
            (Protocol::Nova, c.usage_page == 0xffc0 && c.usage == 1)
        }
        0x1838 | 0x183a | 0x1852 | 0x1854 | 0x1858 | 0x185a | 0x1840 | 0x1842 => {
            (Protocol::Aerox, c.iface == 3 && c.out_len > 0)
        }
        0x1830 | 0x1872 => (Protocol::Rival, c.iface == 3 && c.out_len > 0),
        0x172b | 0x1726 => (Protocol::Rival, c.iface == 0 && c.out_len > 0),
        0x1880 => (Protocol::RivalPro, c.iface == 2 && c.out_len > 0),
        _ => return None,
    };
    filter.then_some(p)
}
fn write_read(d: &mut dyn HidIo, req: &[u8], timeout: u32) -> Option<Vec<u8>> {
    d.flush();
    d.write(req).ok()?;
    let r = d.read(timeout).ok()?;
    (!r.is_empty()).then_some(r)
}
fn headset(pid: u16, name: &str) -> DeviceStatus {
    DeviceStatus::new(format!("steelseries:{pid:04X}"), name, DeviceKind::Headset)
}
fn mouse(pid: u16, name: &str, wired: bool) -> DeviceStatus {
    let mut s = DeviceStatus::new(format!("steelseries:{pid:04X}"), name, DeviceKind::Mouse);
    if wired {
        s.via = "USB cable".into();
    }
    s
}
fn pro_cmd(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    write_read(d, &[0, cmd, 0xaa], 1000).or_else(|| write_read(d, &[cmd, 0xaa], 1000))
}
fn poll_protocol(d: &mut dyn HidIo, pid: u16, p: Protocol) -> Option<DeviceStatus> {
    let mut s = match p {
        Protocol::Arctis1 => {
            let r = write_read(d, &[6, 0x12], 1000)?;
            if r.len() < 4 {
                return None;
            }
            let mut s = headset(pid, "SteelSeries Arctis 1 Wireless");
            s.connected = r[2] != 1;
            if s.connected {
                s.percent = Some(clamp100(i32::from(r[3])));
            }
            s
        }
        Protocol::Arctis7 => {
            let r = write_read(d, &[6, 0x18], 1000)?;
            if r.len() < 3 {
                return None;
            }
            let mut s = headset(
                pid,
                if pid == 0x1252 {
                    "SteelSeries Arctis Pro"
                } else {
                    "SteelSeries Arctis 7"
                },
            );
            s.percent = Some(clamp100(i32::from(r[2])));
            s.connected = r[2] != 0;
            s
        }
        Protocol::Arctis9 => {
            let r = write_read(d, &[0, 0x20], 1000)?;
            if r.len() < 5 {
                return None;
            }
            let mut s = headset(pid, "SteelSeries Arctis 9");
            s.percent = Some(map_to100(i32::from(r[3]), 0x64, 0x9a));
            s.charging = r[4] == 1;
            s
        }
        Protocol::Pro => {
            let r = pro_cmd(d, 0x41)?;
            let mut s = headset(pid, "SteelSeries Arctis Pro Wireless");
            s.connected = r[0] != 2;
            if s.connected
                && let Some(r) = pro_cmd(d, 0x40).filter(|r| r[0] <= 4)
            {
                s.percent = Some(map_to100(i32::from(r[0]), 0, 4));
            }
            s
        }
        Protocol::NovaPro => {
            let r = write_read(d, &[6, 0xb0], 1000)?;
            if r.len() < 16 {
                return None;
            }
            let mut s = headset(pid, "SteelSeries Arctis Nova Pro Wireless");
            s.connected = r[15] != 1;
            s.charging = r[15] == 2;
            if s.connected {
                s.percent = Some(map_to100(i32::from(r[6]), 0, 8));
            }
            s
        }
        Protocol::Nova => {
            let r = write_read(d, &[0, 0xb0], 1000)?;
            if r.len() < 7 {
                return None;
            }
            let mut s;
            if matches!(pid, 0x220e | 0x2212 | 0x2216 | 0x2236) {
                s = headset(pid, "SteelSeries Arctis 7+");
                s.connected = r[1] != 1;
                s.percent = Some(map_to100(i32::from(r[2]), 0, 4));
                s.charging = r[3] == 1;
            } else if matches!(pid, 0x2269 | 0x226d | 0x2232 | 0x2253) {
                s = headset(
                    pid,
                    if matches!(pid, 0x2232 | 0x2253) {
                        "SteelSeries Arctis Nova 5"
                    } else {
                        "SteelSeries Arctis Nova 3P Wireless"
                    },
                );
                s.connected = r[1] != 2;
                s.percent = Some(clamp100(i32::from(r[3])));
                s.charging = r[4] == 1;
            } else if pid == 0x230a {
                s = headset(pid, "SteelSeries Arctis GameBuds");
                s.percent = [(r[3] == 3).then_some(r[5]), (r[4] == 3).then_some(r[6])]
                    .into_iter()
                    .flatten()
                    .min()
                    .map(|v| clamp100(i32::from(v)));
                s.connected = s.percent.is_some();
            } else {
                s = headset(pid, "SteelSeries Arctis Nova 7");
                s.connected = r[3] != 0;
                s.charging = matches!(r[3], 1 | 2);
                s.percent = Some(
                    if matches!(pid, 0x2202 | 0x2206 | 0x220a | 0x223a | 0x227a | 0x22a4) {
                        map_to100(i32::from(r[2]), 0, 4)
                    } else {
                        clamp100(i32::from(r[2]))
                    },
                );
            }
            if !s.connected {
                s.percent = None;
            }
            s
        }
        Protocol::Aerox => {
            let wired = matches!(pid, 0x183a | 0x1854 | 0x185a | 0x1842);
            let r = write_read(d, &[0, if wired { 0x92 } else { 0xd2 }], 300)?;
            if r.len() < 2 {
                return None;
            }
            let name = match pid {
                0x1838 | 0x183a => "SteelSeries Aerox 3 Wireless",
                0x1852 | 0x1854 => "SteelSeries Aerox 5 Wireless",
                0x1858 | 0x185a => "SteelSeries Aerox 9 Wireless",
                _ => "SteelSeries Prime Wireless",
            };
            let mut s = mouse(pid, name, wired);
            let raw = r[1] & 0x7f;
            if raw == 0 {
                s.connected = false;
            } else if raw <= 21 {
                s.percent = Some((raw - 1) * 5);
                s.charging = r[1] & 0x80 != 0;
            }
            s
        }
        Protocol::Rival => {
            let r = write_read(d, &[0, 0xaa, 1], 300)?;
            if r.len() < 3 {
                return None;
            }
            let r650 = matches!(pid, 0x172b | 0x1726);
            let mut s = mouse(
                pid,
                if r650 {
                    "SteelSeries Rival 650 Wireless"
                } else if pid == 0x1872 {
                    "SteelSeries Rival 3 Wireless Gen 2"
                } else {
                    "SteelSeries Rival 3 Wireless"
                },
                pid == 0x172b,
            );
            if r650 {
                s.key = "steelseries:172B".into();
            }
            s.percent = Some(clamp100(i32::from(r[0])));
            s.charging = r[2] != 0;
            s
        }
        Protocol::RivalPro => {
            d.flush();
            d.write(&[0, 0x92]).ok()?;
            let end = Deadline::new(500);
            let r = loop {
                let r = d.read(end.remaining()?).ok()?;
                if r.len() < 3 {
                    return None;
                }
                if r[..2] == [0x92, 0] {
                    break r;
                }
            };
            if r[2] > 100 {
                return None;
            }
            let mut s = mouse(pid, "SteelSeries Rival Pro", false);
            s.via = "UWB base station".into();
            s.percent = Some(r[2]);
            s
        }
    };
    s.vid = 0x1038;
    Some(s)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x1038) {
        for c in ctx.find(vid, pid, |c| protocol(c).is_some()) {
            let Some(p) = protocol(&c) else {
                continue;
            };
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(s) = poll_protocol(d.as_mut(), pid, p) else {
                continue;
            };
            if let Some(existing) = ctx.out.iter_mut().find(|o| o.key == s.key) {
                if s.via == "USB cable" {
                    *existing = s;
                }
                ctx.claim(vid, pid);
            } else {
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::test_support::{Backend, Op};
    use super::*;
    fn collection(pid: u16, iface: i32) -> HidCollection {
        HidCollection {
            vid: 0x1038,
            pid,
            iface,
            usage_page: 0xffc0,
            usage: 1,
            in_len: 64,
            out_len: 64,
            ..HidCollection::default()
        }
    }
    #[test]
    fn upstream_nova_pro_full_poller_cases() {
        for pid in [0x225d, 0x12e0] {
            for (level, state, expected, charging, connected) in [
                (4, 8, Some(50), false, true),
                (0, 2, Some(0), true, true),
                (8, 2, Some(100), true, true),
                (4, 1, None, false, false),
            ] {
                let mut r = vec![0; 64];
                r[..2].copy_from_slice(&[6, 0xb0]);
                r[6] = level;
                r[15] = state;
                let b = Backend::new(vec![collection(pid, 4)], vec![r]);
                let (out, claimed) = b.run(poll);
                assert_eq!(out.len(), 1);
                assert_eq!(
                    (out[0].percent, out[0].charging, out[0].connected),
                    (expected, charging, connected)
                );
                assert!(claimed.contains(&(0x1038, pid)));
                assert!(
                    b.state
                        .lock()
                        .unwrap()
                        .calls
                        .contains(&Op::Write(vec![6, 0xb0]))
                );
            }
        }
        for len in [0, 15] {
            let b = Backend::new(vec![collection(0x225d, 4)], vec![vec![0; len]]);
            let (out, claims) = b.run(poll);
            assert!(out.is_empty() && claims.is_empty());
        }
        for field in 0..4 {
            let mut c = collection(0x225d, 4);
            match field {
                0 => c.vid = 0x1039,
                1 => c.pid = 0x225e,
                2 => c.iface = 3,
                _ => c.out_len = 0,
            }
            let b = Backend::new(vec![c], Vec::new());
            assert!(b.run(poll).0.is_empty());
            assert!(b.state.lock().unwrap().calls.is_empty());
        }
    }
    #[test]
    fn upstream_eight_aerox_prime_models_all_gauges() {
        for (pid, wired) in [
            (0x1838, false),
            (0x183a, true),
            (0x1852, false),
            (0x1854, true),
            (0x1858, false),
            (0x185a, true),
            (0x1840, false),
            (0x1842, true),
        ] {
            for (raw, pct, charging, connected) in [
                (1, Some(0), false, true),
                (0x13, Some(90), false, true),
                (0x15, Some(100), false, true),
                (0x81, Some(0), true, true),
                (0x93, Some(90), true, true),
                (0x95, Some(100), true, true),
                (0xff, None, false, true),
                (0x7f, None, false, true),
                (0x16, None, false, true),
                (0x96, None, false, true),
                (0, None, false, false),
                (0x80, None, false, false),
            ] {
                let cmd = if wired { 0x92 } else { 0xd2 };
                let b = Backend::new(vec![collection(pid, 3)], vec![vec![cmd, raw]]);
                let (out, _) = b.run(poll);
                assert_eq!(out.len(), 1);
                assert_eq!(
                    (out[0].percent, out[0].charging, out[0].connected),
                    (pct, charging, connected),
                    "{pid:04X}/{raw:02X}"
                );
                assert_eq!(
                    out[0].via,
                    if wired {
                        "USB cable"
                    } else {
                        "2.4 GHz receiver"
                    }
                );
                assert!(
                    b.state
                        .lock()
                        .unwrap()
                        .calls
                        .contains(&Op::Write(vec![0, cmd]))
                );
            }
        }
    }
}

//! HyperX HP/Kingston headset and Pulsefire Haste 2 vendor protocols.
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidCollection, HidIo, clamp100, interpolate},
};
#[derive(Clone, Copy)]
enum Protocol {
    Cloud3,
    Cloud3s,
    Cloud2,
    Cloud2Kingston,
    Alpha,
    Alpha2,
    Haste,
    Flight,
    Stinger,
}
fn protocol(c: &HidCollection) -> Option<Protocol> {
    let (p, ok) = match (c.vid, c.pid) {
        (0x03f0, 0x05b7 | 0x0c9d) => (Protocol::Cloud3, c.out_len == 62 && c.in_len == 62),
        (0x03f0, 0x069f | 0x0995) => (
            Protocol::Cloud3,
            c.usage_page >= 0xff00 && c.out_len >= 62 && c.in_len >= 62,
        ),
        (0x03f0, 0x06be | 0x02cc) => (Protocol::Cloud3s, c.out_len == 64 && c.in_len == 64),
        (0x03f0, 0x0696 | 0x018b | 0x0d93) => (
            Protocol::Cloud2,
            c.usage_page == 0xff90 && c.usage == 0x0303,
        ),
        (0x0951, 0x1718) => (Protocol::Cloud2Kingston, c.out_len == 62),
        (0x03f0, 0x098d) => (Protocol::Alpha, c.usage_page >= 0xff00 && c.out_len >= 3),
        (0x03f0, 0x08be) => (
            Protocol::Alpha2,
            c.usage_page == 0xff13 && c.usage == 0xff00,
        ),
        (0x03f0, 0x0ab5 | 0x0d97 | 0x0f98) => (
            Protocol::Haste,
            c.usage_page >= 0xff00 && c.out_len >= 2 && c.in_len >= 8,
        ),
        (0x0951, 0x16c4 | 0x1723 | 0x1749) | (0x03f0, 0x0e90) => {
            (Protocol::Flight, c.usage_page >= 0xff00 && c.out_len >= 3)
        }
        (0x03f0, 0x0a93) | (0x0951, 0x170b | 0x1713 | 0x173f) => (
            Protocol::Stinger,
            c.usage_page == 0xff00 && c.usage == 1 && c.feature_len >= 32,
        ),
        _ => return None,
    };
    ok.then_some(p)
}
fn query(
    d: &mut dyn HidIo,
    req: &[u8],
    timeout: u32,
    accept: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    d.write(req).ok()?;
    read_matching(d, timeout, |r| accept(r).then(|| r.to_vec()))
}
fn q3(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    query(d, &[0x66, cmd], 800, |r| {
        r.len() >= 5 && r[..2] == [0x66, cmd]
    })
}
fn q2(d: &mut dyn HidIo, cmd: u8, kingston: bool) -> Option<Vec<u8>> {
    let req = if kingston {
        vec![
            6, 0, 2, 0, 0x9a, 0, 0, 0x68, 0x4a, 0x8e, 0x0a, 0, 0, 0, 0xbb, cmd, 0,
        ]
    } else {
        vec![6, 0xff, 0xbb, cmd]
    };
    query(d, &req, 1000, |r| {
        r.len() >= 8
            && r[0] == if kingston { 0x0b } else { 6 }
            && (kingston || r[1] == 0xff)
            && r[2] == 0xbb
            && r[3] == cmd
    })
}
fn qa(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    query(d, &[0x21, 0xbb, cmd], 1000, |r| {
        r.len() >= 4 && r[0] == 0x21 && r[2] == cmd
    })
}
fn qa2(d: &mut dyn HidIo, cmd: u8, sub: u8) -> Option<Vec<u8>> {
    query(d, &[cmd, sub], 1000, |r| {
        r.len() >= 8 && r[0] == cmd.wrapping_add(1) && r[1] == sub
    })
}
fn q3s(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    query(d, &[0x0c, 2, 3, 1, 0, cmd], 1000, |r| {
        r.len() >= 7 && r[0] == 0x0c && r[5] == cmd && r[6] != 0xff
    })
}
fn base(pid: u16, name: &str) -> DeviceStatus {
    DeviceStatus::new(format!("hyperx:{pid:04X}"), name, DeviceKind::Headset)
}
fn flight_percent(mv: u32) -> Option<u8> {
    if mv > 0x100b {
        None
    } else if mv <= 3648 {
        Some(clamp100((0.00125 * f64::from(mv)) as i32))
    } else if mv > 3975 {
        Some(100)
    } else {
        let v = f64::from(mv);
        Some(clamp100(
            (0.00000002547505 * v.powi(4) - 0.0003900299 * v.powi(3) + 2.238321 * v * v
                - 5706.256 * v
                + 5452299.0)
                .round() as i32,
        ))
    }
}
fn stinger_exchange(d: &mut dyn HidIo, req: &[u8], ps: bool, battery: bool) -> (bool, Vec<u8>) {
    if d.set_feature(req).is_err() {
        return (false, Vec::new());
    }
    let mut last = Vec::new();
    for _ in 0..if ps { 10 } else { 1 } {
        d.delay(20);
        let Ok(r) = d.get_feature(0xff) else {
            return (false, last);
        };
        if r.len() < 13 {
            return (false, r);
        }
        let good = if battery {
            r[..3] == [0xff, 0x12, 5]
        } else {
            r[1] != 1 || r[2] != 0
        };
        if !ps || good {
            return (true, r);
        }
        last = r;
    }
    (false, last)
}
fn stinger(d: &mut dyn HidIo, c: &HidCollection) -> Option<DeviceStatus> {
    const CONNECTION: &[u8] = &[
        0xff, 7, 0, 0xfd, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0f, 0, 0, 3, 0x68, 0x10, 0, 0,
    ];
    const BATTERY: &[u8] = &[0xff, 7, 0, 0xfd, 4, 0x0c, 0xf1, 2, 1, 4, 0xf0, 0x0c];
    const CHARGE: &[(i32, i32)] = &[
        (4130, 100),
        (4090, 90),
        (4050, 80),
        (4000, 70),
        (3967, 60),
        (3946, 50),
        (3930, 40),
        (3916, 30),
        (3871, 20),
        (3831, 10),
        (3400, 0),
    ];
    const DISCHARGE: &[(i32, i32)] = &[
        (4121, 100),
        (4042, 90),
        (3954, 80),
        (3905, 70),
        (3838, 60),
        (3785, 50),
        (3763, 40),
        (3738, 30),
        (3700, 20),
        (3651, 10),
        (3517, 0),
    ];
    let ps = matches!(c.pid, 0x0a93 | 0x1713 | 0x173f);
    let (ok, r) = stinger_exchange(d, CONNECTION, ps, false);
    if !ok && !(ps && r.len() >= 13 && r[1] == 1 && r[2] == 0) {
        return None;
    }
    let mut s = base(
        c.pid,
        if c.pid == 0x173f {
            "HyperX Cloud Core Wireless"
        } else {
            "HyperX Cloud Stinger Core Wireless"
        },
    );
    s.connected = r[11] == 1;
    if !s.connected {
        return Some(s);
    }
    let (ok, r) = stinger_exchange(d, BATTERY, ps, true);
    if !ok || !matches!(r[9], 3 | 5 | 6) {
        return Some(s);
    }
    s.millivolts = u32::from(u16::from_le_bytes([r[11], r[12]]));
    s.charging = r[9] == 5;
    s.percent = Some(if r[9] == 6 {
        100
    } else {
        interpolate(
            s.millivolts as i32,
            if s.charging { CHARGE } else { DISCHARGE },
        )
    });
    Some(s)
}
fn haste(ctx: &mut PollContext<'_>, d: &mut dyn HidIo, c: &HidCollection) -> Option<DeviceStatus> {
    let link = qa2(d, 0x52, 1);
    let linked = link.as_ref().is_none_or(|r| r[2] != 0);
    let battery = if linked {
        qa2(d, 0x50, 2).filter(|r| r[2] <= 100)
    } else {
        None
    };
    if link.is_none() && battery.is_none() {
        return None;
    }
    // Keep power-on settling independent for each physical device and each engine.
    let key = format!("hyperx:haste:{:04X}:{}", c.pid, c.path);
    let seen = format!("{key}:seen");
    let since = format!("{key}:since");
    let trusted = format!("{key}:trusted");
    let first = !ctx.memory.numbers.contains_key(&seen);
    let settled = if !linked {
        ctx.memory.numbers.remove(&since);
        ctx.memory.numbers.remove(&trusted);
        false
    } else if first {
        ctx.memory.numbers.insert(trusted.clone(), 1);
        true
    } else if ctx.memory.numbers.contains_key(&trusted) {
        true
    } else {
        let at = *ctx.memory.numbers.entry(since).or_insert(ctx.now_ms);
        ctx.now_ms.saturating_sub(at) >= 6000
    };
    ctx.memory.numbers.insert(seen, 1);
    let mut s = base(
        c.pid,
        if c.pid == 0x0ab5 {
            "HyperX Pulsefire Haste 2 Core Wireless"
        } else {
            "HyperX Pulsefire Haste 2 Wireless"
        },
    );
    s.kind = DeviceKind::Mouse;
    s.connected = linked;
    if let Some(r) = battery.filter(|_| settled) {
        s.percent = Some(r[2]);
        s.charging = matches!(r[3], 1 | 2);
        s.millivolts = u32::from(u16::from_le_bytes([r[6], r[7]]));
    }
    Some(s)
}
fn poll_one(ctx: &mut PollContext<'_>, c: &HidCollection, p: Protocol) -> Option<DeviceStatus> {
    let mut d = ctx.open(c, AccessMode::ReadWrite).ok()?;
    let d = d.as_mut();
    match p {
        Protocol::Cloud3 => {
            let r = q3(d, 0x82)?;
            let mut s = base(
                c.pid,
                if matches!(c.pid, 0x069f | 0x0995) {
                    "HyperX Cloud II Core Wireless"
                } else {
                    "HyperX Cloud III Wireless"
                },
            );
            s.connected = r[2] != 0;
            if s.connected {
                if let Some(r) = q3(d, 0x8a) {
                    s.charging = r[2] == 1;
                }
                if let Some(r) = q3(d, 0x89).filter(|r| r[4] <= 100) {
                    s.percent = Some(r[4]);
                    s.millivolts = u32::from(u16::from_be_bytes([r[2], r[3]]));
                }
            }
            Some(s)
        }
        Protocol::Cloud2 | Protocol::Cloud2Kingston => {
            let kingston = matches!(p, Protocol::Cloud2Kingston);
            let r = q2(d, 2, kingston)?;
            if r[7] > 100 {
                return None;
            }
            let mut s = base(c.pid, "HyperX Cloud II Wireless");
            s.percent = Some(r[7]);
            if !kingston {
                s.millivolts = u32::from(u16::from_be_bytes([r[5], r[6]]));
            }
            if let Some(r) = q2(d, 3, kingston) {
                s.charging = r[4] == 1;
            }
            Some(s)
        }
        Protocol::Alpha => {
            let r = qa(d, 3)?;
            let mut s = base(c.pid, "HyperX Cloud Alpha Wireless");
            s.connected = r[3] != 1;
            if s.connected {
                if let Some(r) = qa(d, 0x0c) {
                    s.charging = r[3] == 1;
                }
                if let Some(r) = qa(d, 0x0b).filter(|r| r[3] <= 100) {
                    s.percent = Some(r[3]);
                }
            }
            Some(s)
        }
        Protocol::Alpha2 => {
            let r = qa2(d, 0x52, 1)?;
            let mut s = base(c.pid, "HyperX Cloud Alpha 2 Wireless");
            s.connected = r[2] != 0;
            if s.connected
                && let Some(r) = qa2(d, 0x50, 2).filter(|r| r[2] <= 100)
            {
                s.percent = Some(r[2]);
                s.charging = r[3] == 1;
                s.millivolts = u32::from(u16::from_le_bytes([r[6], r[7]]));
            }
            Some(s)
        }
        Protocol::Haste => haste(ctx, d, c),
        Protocol::Flight => {
            let r = query(d, &[0x21, 0xff, 5], 1000, |r| r.len() >= 5)?;
            let mut s = base(c.pid, "HyperX Cloud Flight");
            s.millivolts = u32::from(u16::from_be_bytes([r[3], r[4]]));
            s.charging = s.millivolts > 0x100b;
            s.percent = flight_percent(s.millivolts);
            Some(s)
        }
        Protocol::Cloud3s => {
            let r = q3s(d, 2)?;
            let mut s = base(c.pid, "HyperX Cloud III S Wireless");
            s.connected = r[6] == 2;
            if s.connected {
                if let Some(r) = q3s(d, 6).filter(|r| r[6] <= 100) {
                    s.percent = Some(r[6]);
                }
                if let Some(r) = q3s(d, 0x48) {
                    s.charging = matches!(r[6], 1 | 2);
                }
            }
            Some(s)
        }
        Protocol::Stinger => stinger(d, c),
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for c in ctx.colls.clone() {
        if ctx.is_claimed(c.vid, c.pid) {
            continue;
        }
        let Some(p) = protocol(&c) else {
            continue;
        };
        if let Some(s) = poll_one(ctx, &c, p) {
            ctx.add(s, c.vid, c.pid);
        }
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::test_support::{Backend, Op};
    use super::*;
    fn collection(pid: u16) -> HidCollection {
        HidCollection {
            vid: 0x03f0,
            pid,
            usage_page: 0xff00,
            usage: 1,
            in_len: 64,
            out_len: 64,
            ..HidCollection::default()
        }
    }
    fn report(id: u8, sub: u8, value: u8, charge: u8) -> Vec<u8> {
        let mut r = vec![0; 64];
        r[..4].copy_from_slice(&[id, sub, value, charge]);
        r
    }
    #[test]
    fn upstream_haste_golden_values_and_filtering() {
        for pid in [0x0ab5, 0x0d97, 0x0f98] {
            for (percent, charge, expected) in [
                (70, 0, false),
                (55, 1, true),
                (100, 2, true),
                (40, 3, false),
                (0, 0, false),
            ] {
                let b = Backend::new(
                    vec![collection(pid)],
                    vec![
                        report(0x44, 1, 0, 0),
                        report(0x45, 2, 0, 0),
                        report(0x53, 1, 1, 0),
                        report(0xfb, 1, 1, 0),
                        report(0x51, 2, percent, charge),
                    ],
                );
                let (out, claims) = b.run(poll);
                assert_eq!(out.len(), 1);
                assert_eq!(
                    (out[0].percent, out[0].charging, out[0].kind),
                    (Some(percent), expected, DeviceKind::Mouse)
                );
                assert!(claims.contains(&(0x03f0, pid)));
                let calls = &b.state.lock().unwrap().calls;
                assert!(
                    calls.contains(&Op::Write(vec![0x52, 1]))
                        && calls.contains(&Op::Write(vec![0x50, 2]))
                );
            }
        }
        let b = Backend::new(vec![collection(0x0ab5)], vec![report(0x53, 1, 0, 0)]);
        let (out, _) = b.run(poll);
        assert!(!out[0].connected);
        assert!(
            !b.state
                .lock()
                .unwrap()
                .calls
                .contains(&Op::Write(vec![0x50, 2]))
        );
        let mut c = collection(0x0ab5);
        c.usage_page = 1;
        let b = Backend::new(vec![c], Vec::new());
        assert!(b.run(poll).0.is_empty());
        assert!(b.state.lock().unwrap().calls.is_empty());
    }
    #[test]
    fn upstream_haste_missing_link_voltage_and_power_on_settle_window() {
        use crate::device::DriverMemory;
        let b = Backend::new(vec![collection(0x0ab5)], Vec::new());
        let mut memory = DriverMemory::default();
        let mut battery = report(0x51, 2, 80, 0);
        battery[6..8].copy_from_slice(&0x0fa4u16.to_le_bytes());
        b.state
            .lock()
            .unwrap()
            .on_write
            .insert(vec![0x50, 2], vec![report(0xfb, 1, 1, 0), battery.clone()]);
        // The link query can time out after reconnect; the battery command still succeeds.
        let (out, _) = b.run_at(poll, &mut memory, 100_000);
        assert_eq!(out[0].percent, Some(80));
        assert_eq!(out[0].millivolts, 0x0fa4);
        assert!(out[0].connected);
        b.state
            .lock()
            .unwrap()
            .on_write
            .insert(vec![0x52, 1], vec![report(0x53, 1, 0, 0)]);
        let (out, _) = b.run_at(poll, &mut memory, 101_000);
        assert!(!out[0].connected);
        assert_eq!(out[0].percent, None);
        b.state
            .lock()
            .unwrap()
            .on_write
            .insert(vec![0x52, 1], vec![report(0x53, 1, 1, 0)]);
        battery[2] = 40;
        b.state
            .lock()
            .unwrap()
            .on_write
            .insert(vec![0x50, 2], vec![battery]);
        let (out, _) = b.run_at(poll, &mut memory, 102_000);
        assert!(out[0].connected);
        assert_eq!(out[0].percent, None);
        assert_eq!(b.run_at(poll, &mut memory, 107_999).0[0].percent, None);
        assert_eq!(b.run_at(poll, &mut memory, 108_000).0[0].percent, Some(40));
        b.state
            .lock()
            .unwrap()
            .on_write
            .insert(vec![0x50, 2], vec![report(0x51, 2, 101, 0)]);
        let (out, _) = b.run_at(poll, &mut memory, 110_000);
        assert!(out[0].connected);
        assert_eq!(out[0].percent, None);
        b.state.lock().unwrap().on_write.clear();
        let (out, claimed) = b.run_at(poll, &mut memory, 120_000);
        assert!(out.is_empty() && claimed.is_empty());
    }
    #[test]
    fn haste_settling_is_isolated_between_physical_devices() {
        use crate::device::DriverMemory;
        let b = Backend::new(vec![collection(0x0ab5)], vec![report(0x53, 1, 0, 0)]);
        let mut memory = DriverMemory::default();
        b.run_at(poll, &mut memory, 100_000);
        let other = Backend::new(
            vec![collection(0x0f98)],
            vec![report(0x53, 1, 1, 0), report(0x51, 2, 86, 1)],
        );
        let (out, _) = other.run_at(poll, &mut memory, 101_000);
        assert_eq!(out[0].percent, Some(86));
        assert!(out[0].charging);
    }
}

//! BlackShark and Barracuda X vendor protocols, ported from upstream razer_headset.cpp.
//! Queries preserve each receiver's transport, handshake and five-minute V3 link-protection interval.
use super::{Deadline, logitech_g435_0adf::crc16, read_matching};
use crate::{
    device::{DeviceKind, DeviceStatus, DriverMemory, PollContext},
    hid::{AccessMode, HidIo},
};

const VID: u16 = 0x1532;
const MIN_INTERVAL_MS: u64 = 5 * 60 * 1000;
fn packet(dir: u8, cls: u8) -> [u8; 64] {
    let mut b = [0; 64];
    b[0] = 2;
    b[2] = 0x60;
    b[6] = 4;
    b[9] = dir;
    b[10] = cls;
    b[62] = b[..62].iter().fold(0, |a, b| a ^ b);
    b
}
fn get(d: &mut dyn HidIo, cls: u8) -> Option<Vec<u8>> {
    d.write(&packet(0x80, cls)).ok()?;
    let end = Deadline::new(600);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if r.len() < 15 {
            return None;
        }
        if r[0] == 2 && r[2] == 0x60 && r[10] == cls {
            return Some(r);
        }
    }
    None
}
fn status(pid: u16, name: &str, percent: u8, charging: bool) -> DeviceStatus {
    let mut s = DeviceStatus::new(format!("blackshark:{pid:04X}"), name, DeviceKind::Headset);
    s.percent = Some(percent);
    s.charging = charging;
    s
}
fn cached(ctx: &mut PollContext<'_>, pid: u16) -> bool {
    let key = format!("blackshark:{pid:04X}");
    let Some((at, s)) = ctx.memory.cached.get(&key) else {
        return false;
    };
    if ctx.now_ms.saturating_sub(*at) >= MIN_INTERVAL_MS {
        return false;
    }
    let s = s.clone();
    ctx.add(s, VID, pid);
    true
}
fn cache_and_add(ctx: &mut PollContext<'_>, pid: u16, s: DeviceStatus) {
    ctx.memory
        .cached
        .insert(s.key.clone(), (ctx.now_ms, s.clone()));
    ctx.add(s, VID, pid);
}

fn hs_query_frame(cmd: u8, seq: u8) -> [u8; 64] {
    let mut b = packet(0x80, cmd);
    b[2] = seq;
    b[62] = b[..62].iter().fold(0, |a, b| a ^ b);
    b
}
fn hs_reply(r: &[u8], cmd: u8, seq: u8) -> Option<u8> {
    if r.len() < 64 || r[0] != 2 || r[2] != seq || r[10] != cmd || r[12] < 1 {
        return None;
    }
    (r[1..62].iter().fold(0, |a, b| a ^ b) == r[62]).then_some(r[13])
}
fn hs_query(d: &mut dyn HidIo, cmd: u8, memory: &mut DriverMemory) -> Option<u8> {
    let counter = memory
        .numbers
        .entry("blackshark:hs:seq".into())
        .or_default();
    let seq = 0x60 | (*counter as u8 & 0x1f);
    *counter = counter.wrapping_add(1);
    d.flush();
    d.write(&hs_query_frame(cmd, seq)).ok()?;
    read_matching(d, 650, |r| hs_reply(r, cmd, seq))
}
fn poll_hyperspeed(ctx: &mut PollContext<'_>) {
    const PID: u16 = 0x0565;
    if ctx.is_claimed(VID, PID) {
        return;
    }
    let colls = ctx.find(VID, PID, |c| {
        matches!(c.usage_page, 0xff14 | 0xff00) && c.usage == 1 && c.out_len >= 64 && c.in_len >= 64
    });
    for page in [0xff14, 0xff00] {
        for c in colls.iter().filter(|c| c.usage_page == page) {
            let Ok(mut d) = ctx.open(c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(level) = hs_query(d.as_mut(), 0x21, ctx.memory).filter(|v| *v <= 100) else {
                continue;
            };
            let charging = hs_query(d.as_mut(), 0x2a, ctx.memory).is_some_and(|v| v > 0);
            ctx.add(
                status(PID, "Razer BlackShark V2 HyperSpeed", level, charging),
                VID,
                PID,
            );
            return;
        }
    }
}
fn poll_v2_pro_2020(ctx: &mut PollContext<'_>) {
    const PID: u16 = 0x0528;
    if ctx.is_claimed(VID, PID) {
        return;
    }
    const FRESH: &[u8] = &[0xff, 0x0f, 5, 0xfe, 0x12, 4, 0x1f, 8, 5];
    const STALE: &[u8] = &[0xff, 1, 0, 0xfe, 0x12, 4, 0x1f, 8, 5];
    for c in ctx.find(VID, PID, |c| {
        c.iface == 3 && c.usage_page == 0xff00 && c.usage == 1 && c.feature_len == 64
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
            continue;
        };
        if d.set_feature(&[0xff, 0x0a, 0, 0xfd, 4, 0x12, 0xf1, 2, 5])
            .is_err()
        {
            continue;
        }
        for attempt in 0..5 {
            d.delay(100);
            let Ok(r) = d.get_feature(0xff) else {
                continue;
            };
            if r.len() != 64 {
                continue;
            }
            let fresh = r.starts_with(FRESH);
            let offline = attempt == 4 && r.starts_with(STALE);
            if !fresh && !offline {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("blackshark:{PID:04X}"),
                "Razer BlackShark V2 Pro (2020)",
                DeviceKind::Headset,
            );
            s.millivolts = if fresh {
                u32::from(u16::from_be_bytes([r[12], r[13]]))
            } else {
                0
            };
            s.connected = s.millivolts != 0;
            if s.connected {
                s.charging = r[11] == 9;
                if !s.charging && r[14] <= 100 {
                    s.percent = Some(r[14]);
                }
            }
            ctx.add(s, VID, PID);
            return;
        }
    }
}
fn pa_frame(total_len: u8, inner_len: u8, kind: u8, cmd: u8, flag: u8) -> [u8; 64] {
    let mut b = [0; 64];
    b[0] = 2;
    b[1] = 0x80;
    b[2] = total_len;
    b[5] = b'P';
    b[6] = b'A';
    b[7] = inner_len;
    b[9] = kind;
    b[10] = cmd;
    b[11] = flag;
    b
}
fn pa_remote(d: &mut dyn HidIo, on: bool) {
    let _ = d.write(&pa_frame(7, 0x0e, 2, 0xe1, u8::from(on)));
    d.delay(35);
}
fn pa_query(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    d.flush();
    pa_remote(d, true);
    let mut value = None;
    for _ in 0..3 {
        pa_remote(d, true);
        if d.write(&pa_frame(8, 8, 3, cmd, 0)).is_err() {
            break;
        }
        let end = Deadline::new(150);
        while let Some(left) = end.remaining() {
            let Ok(r) = d.read(left) else {
                break;
            };
            if r.len() < 16 {
                break;
            }
            if r[0] == 2 && r[12] == cmd && r[13] == 1 && r[14] >= 1 {
                value = Some(r[15]);
                break;
            }
        }
        if value.is_some() {
            break;
        }
    }
    pa_remote(d, false);
    value
}
fn poll_v2_pro_2023(ctx: &mut PollContext<'_>) {
    const PID: u16 = 0x0555;
    if ctx.is_claimed(VID, PID) {
        return;
    }
    for c in ctx.find(VID, PID, |c| {
        c.usage_page == 0xff00 && c.out_len >= 64 && c.in_len >= 16
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let Some(level) = pa_query(d.as_mut(), 0x21).filter(|v| *v <= 100) else {
            continue;
        };
        let charging = pa_query(d.as_mut(), 0x2a).is_some_and(|v| v > 0);
        ctx.add(
            status(PID, "Razer BlackShark V2 Pro (2023)", level, charging),
            VID,
            PID,
        );
        return;
    }
}

/// Airoha's byte stream may be fragmented across HID reports or include unrelated events.
#[derive(Default)]
struct FrameStream(Vec<u8>);
impl FrameStream {
    fn append(&mut self, r: &[u8], macronix: bool) {
        let payload = if macronix {
            if r.len() < 3 || r[0] != 1 || r[1] != 0x80 {
                return;
            }
            r.get(3..3 + usize::from(r[2]))
        } else {
            if r.len() < 2 || r[0] != 2 {
                return;
            }
            r.get(2..2 + usize::from(r[1]))
        };
        if let Some(payload) = payload {
            self.0.extend_from_slice(payload);
        }
    }
    fn next(&mut self) -> Option<Vec<u8>> {
        if self.0.len() >= 2 {
            if let Some(start) = self.0.windows(2).position(|p| p == [0x50, 0x49]) {
                self.0.drain(..start);
            } else {
                // Keep a partial magic word when its second byte arrives in the next HID report.
                let keep = usize::from(self.0.last() == Some(&0x50));
                self.0.drain(..self.0.len() - keep);
                return None;
            }
            if self.0.len() < 10 {
                return None;
            }
            let len = 10 + usize::from(u16::from_le_bytes([self.0[8], self.0[9]]));
            if self.0.len() < len {
                return None;
            }
            return Some(self.0.drain(..len).collect());
        }
        None
    }
}
struct BarracudaLink {
    dev: Box<dyn HidIo>,
    stream: FrameStream,
    seq: u8,
    macronix: bool,
}
impl BarracudaLink {
    fn new(mut dev: Box<dyn HidIo>, macronix: bool) -> Option<Self> {
        if macronix {
            dev.flush();
            dev.write(&[1, 0x40]).ok()?;
            let end = Deadline::new(500);
            loop {
                let r = dev.read(end.remaining()?).ok()?;
                if r.len() < 4 {
                    return None;
                }
                if r[0..2] == [1, 0x40] {
                    if r[2..4] != [1, 1] {
                        return None;
                    }
                    break;
                }
            }
        }
        Some(Self {
            dev,
            stream: FrameStream::default(),
            seq: 0,
            macronix,
        })
    }
    fn command(&mut self, group: u8, body: &[u8]) -> bool {
        self.seq = self.seq % 127 + 1;
        let mut payload = vec![0x50, 0x41, group, self.seq];
        payload.extend_from_slice(body);
        let offset = if self.macronix { 3 } else { 5 };
        if payload.len() > 64 - offset {
            return false;
        }
        let mut f = [0; 64];
        f[0] = if self.macronix { 1 } else { 2 };
        f[1] = 0x80;
        f[2] = payload.len() as u8;
        f[offset..offset + payload.len()].copy_from_slice(&payload);
        if self.macronix {
            return self.dev.write(&f).is_ok();
        }
        let crc = crc16(&f);
        f[3..5].copy_from_slice(&crc.to_le_bytes());
        for attempt in 0..5 {
            if attempt > 0 {
                self.dev.delay(50);
            }
            if self.dev.write(&f).is_err() {
                return false;
            }
            let Ok(status) = self.dev.get_input_report(2) else {
                return false;
            };
            match status.get(1) {
                Some(b'O') => return true,
                Some(b'F') => {}
                _ => return false,
            }
        }
        false
    }
    fn wait(&mut self, timeout: u32, accept: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
        let end = Deadline::new(timeout);
        loop {
            while let Some(frame) = self.stream.next() {
                if accept(&frame) {
                    return Some(frame);
                }
            }
            let r = self.dev.read(end.remaining()?).ok()?;
            if r.len() < 2 {
                return None;
            }
            self.stream.append(&r, self.macronix);
        }
    }
    fn remote(&mut self, on: bool) -> bool {
        if !self.command(0x0e, &[2, 0xe1, u8::from(on)]) {
            return false;
        }
        let seq = self.seq;
        self.wait(800, |r| {
            r.len() >= 13 && r[10] == 0x0e && r[11] == 0x80 | seq
        })
        .is_some_and(|f| f[12] == 0)
    }
    fn get(&mut self, cmd: u8) -> Option<u8> {
        if !self.command(8, &[3, cmd, 0, 0]) {
            return None;
        }
        let f = self.wait(1000, |r| {
            r.len() >= 13 && r[2] == 8 && r[10] == cmd && r[11] == 1
        })?;
        if f[12] >= 1 { f.get(13).copied() } else { None }
    }
}
fn poll_barracuda_x(ctx: &mut PollContext<'_>) {
    for pid in [0x0550, 0x0552] {
        if ctx.is_claimed(VID, pid) {
            continue;
        }
        let macronix = pid == 0x0552;
        let usage = if macronix { 0 } else { 1 };
        for c in ctx.find(VID, pid, |c| {
            c.usage_page == 0xff00 && c.usage == usage && c.out_len >= 64 && c.in_len >= 64
        }) {
            let Ok(d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(mut link) = BarracudaLink::new(d, macronix) else {
                continue;
            };
            if !link.remote(true) {
                continue;
            }
            let level = link.get(0x21);
            let cable = if level.is_some() {
                link.get(0x2a)
            } else {
                None
            };
            link.remote(false);
            let Some(level) = level.filter(|v| *v <= 100) else {
                continue;
            };
            let mut s = status(pid, "Razer Barracuda X (2022)", level, cable == Some(1));
            s.key = format!("barracuda:{pid:04X}");
            ctx.add(s, VID, pid);
            break;
        }
    }
}
fn v3x_get(d: &mut dyn HidIo, cmd: u8, memory: &mut DriverMemory) -> Option<u8> {
    for _ in 0..4 {
        let counter = memory
            .numbers
            .entry("blackshark:v3x:txid".into())
            .or_insert(0x40);
        *counter = counter.wrapping_add(1);
        let txid = *counter as u8;
        let mut req = [0; 64];
        req[0] = 7;
        req[2] = txid;
        req[6] = 2;
        req[7] = 7;
        req[8] = cmd;
        req[62] = req[3..=60].iter().fold(0, |a, b| a ^ b);
        d.set_feature(&req).ok()?;
        d.delay(60);
        let Ok(r) = d.get_feature(7) else {
            continue;
        };
        if r.len() < 63 || r[2] != txid || r[7] != 7 || r[8] != cmd || r[6] < 2 {
            continue;
        }
        // Both response statuses are accepted by the upstream firmware implementation.
        if !matches!(r[1], 1 | 2) {
            return None;
        }
        return Some(r[10]);
    }
    None
}
fn poll_v3x(ctx: &mut PollContext<'_>) {
    for pid in [0x057d, 0x057c] {
        if ctx.is_claimed(VID, pid) {
            continue;
        }
        let Some(c) = ctx
            .find(VID, pid, |c| c.iface == 0 && c.feature_len >= 64)
            .into_iter()
            .next()
        else {
            continue;
        };
        if cached(ctx, pid) {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
            continue;
        };
        let Some(level) = v3x_get(d.as_mut(), 0x80, ctx.memory).filter(|v| *v <= 100) else {
            continue;
        };
        let charge = v3x_get(d.as_mut(), 0x84, ctx.memory) == Some(1);
        let mut s = status(pid, "Razer BlackShark V3 X", level, charge);
        if pid == 0x057c {
            s.via = "USB cable".into();
        }
        cache_and_add(ctx, pid, s);
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    poll_hyperspeed(ctx);
    poll_barracuda_x(ctx);
    poll_v2_pro_2020(ctx);
    poll_v2_pro_2023(ctx);
    poll_v3x(ctx);
    for pid in [0x0576, 0x0577, 0x0579, 0x057a] {
        if ctx.is_claimed(VID, pid) {
            continue;
        }
        let Some(c) = ctx
            .find(VID, pid, |c| {
                c.iface == 5 && c.out_len >= 64 && c.in_len >= 15
            })
            .into_iter()
            .next()
        else {
            continue;
        };
        if cached(ctx, pid) {
            continue;
        }
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let _ = d.write(&packet(0, 2));
        let _ = d.write(&packet(0, 0x2a));
        let _ = d.write(&packet(0x80, 0x2a));
        d.delay(250);
        d.flush();
        let Some(r) = get(d.as_mut(), 0x21) else {
            continue;
        };
        if r[13] > 100 {
            continue;
        }
        let name = if matches!(pid, 0x0576 | 0x0577) {
            "Razer BlackShark V3 Pro"
        } else {
            "Razer BlackShark V3"
        };
        cache_and_add(ctx, pid, status(pid, name, r[13], r[14] != 0));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::test_support::{Backend, Op};
    use super::*;
    use crate::hid::HidCollection;
    fn coll(pid: u16, iface: i32) -> HidCollection {
        HidCollection {
            vid: VID,
            pid,
            iface,
            path: format!("razer:{pid}"),
            usage_page: 0xff00,
            usage: 1,
            out_len: 64,
            in_len: 64,
            feature_len: 64,
            ..HidCollection::default()
        }
    }
    fn hs_response(cmd: u8, seq: u8, value: u8) -> Vec<u8> {
        let mut r = vec![0; 64];
        r[0] = 2;
        r[2] = seq;
        r[10] = cmd;
        r[12] = 1;
        r[13] = value;
        r[62] = r[1..62].iter().fold(0, |a, b| a ^ b);
        r
    }
    #[test]
    fn hyperspeed_golden_checksum_excludes_reply_report_id() {
        let q = hs_query_frame(0x21, 0x65);
        assert_eq!(
            &q[..14],
            &[2, 0, 0x65, 0, 0, 0, 4, 0, 0, 0x80, 0x21, 0, 0, 0]
        );
        assert_eq!(q[62], q[..62].iter().fold(0, |a, b| a ^ b));
        let mut r = hs_response(0x21, 0x65, 76);
        assert_eq!(hs_reply(&r, 0x21, 0x65), Some(76));
        assert!(hs_reply(&r, 0x2a, 0x65).is_none());
        assert!(hs_reply(&r, 0x21, 0x66).is_none());
        for n in 0..64 {
            assert!(hs_reply(&r[..n], 0x21, 0x65).is_none());
        }
        r[13] ^= 1;
        assert!(hs_reply(&r, 0x21, 0x65).is_none());
    }
    #[test]
    fn hyperspeed_polls_battery_and_charge_with_distinct_sequences() {
        let b = Backend::new(
            vec![coll(0x0565, 3)],
            vec![hs_response(0x21, 0x60, 48), hs_response(0x2a, 0x61, 1)],
        );
        let (out, claimed) = b.run(poll);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, Some(48));
        assert!(out[0].charging);
        assert!(claimed.contains(&(VID, 0x0565)));
        let state = b.state.lock().unwrap();
        assert!(
            state
                .calls
                .contains(&Op::Write(hs_query_frame(0x21, 0x60).to_vec()))
        );
        assert!(
            state
                .calls
                .contains(&Op::Write(hs_query_frame(0x2a, 0x61).to_vec()))
        );
    }
    #[test]
    fn pa_remote_mode_is_always_released_on_missing_reply() {
        let b = Backend::new(vec![coll(0x0555, 3)], Vec::new());
        assert!(b.run(poll).0.is_empty());
        assert_eq!(
            b.state.lock().unwrap().calls.last(),
            Some(&Op::Write(pa_frame(7, 0x0e, 2, 0xe1, 0).to_vec()))
        );
    }
    fn stream_frame(group: u8, body: &[u8]) -> Vec<u8> {
        let mut f = vec![0x50, 0x49, group, 0, 0, 0, 0, 0, body.len() as u8, 0];
        f.extend_from_slice(body);
        f
    }
    #[test]
    fn airoha_stream_reassembles_split_magic_and_multiple_frames() {
        let first = stream_frame(8, &[0x21, 1, 1, 73]);
        let second = stream_frame(0x0e, &[0x0e, 0x81, 0]);
        let mut s = FrameStream::default();
        s.append(&[2, 3, 9, 9, 0x50], false);
        assert!(s.next().is_none());
        let mut payload = first[1..].to_vec();
        payload.extend_from_slice(&second);
        let mut report = vec![2, payload.len() as u8];
        report.extend(payload);
        s.append(&report, false);
        assert_eq!(s.next(), Some(first));
        assert_eq!(s.next(), Some(second));
        assert!(s.next().is_none());
    }
    #[test]
    fn malformed_airhoa_hid_lengths_are_not_appended() {
        for (r, macronix) in [
            (vec![], false),
            (vec![2], false),
            (vec![2, 3, 9], false),
            (vec![1, 0x80], true),
            (vec![1, 0x80, 2, 9], true),
        ] {
            let mut s = FrameStream::default();
            s.append(&r, macronix);
            assert!(s.0.is_empty());
        }
    }
    fn hid_stream(body: &[u8], mac: bool) -> Vec<u8> {
        let mut r = if mac {
            vec![1, 0x80, body.len() as u8]
        } else {
            vec![2, body.len() as u8]
        };
        r.extend_from_slice(body);
        r
    }
    #[test]
    fn both_barracuda_receivers_share_data_protocol_and_release_remote_mode() {
        for pid in [0x0550, 0x0552] {
            let mac = pid == 0x0552;
            let mut c = coll(pid, 3);
            c.usage = if mac { 0 } else { 1 };
            let mut reads = if mac {
                vec![vec![1, 0x40, 1, 1]]
            } else {
                Vec::new()
            };
            for frame in [
                stream_frame(0x0e, &[0x0e, 0x81, 0]),
                stream_frame(8, &[0x21, 1, 1, 73]),
                stream_frame(8, &[0x2a, 1, 1, 1]),
                stream_frame(0x0e, &[0x0e, 0x84, 0]),
            ] {
                reads.push(hid_stream(&frame, mac));
            }
            let b = Backend::new(vec![c], reads);
            if !mac {
                b.state.lock().unwrap().inputs.extend([
                    vec![2, b'O'],
                    vec![2, b'O'],
                    vec![2, b'O'],
                    vec![2, b'O'],
                ]);
            }
            let (out, claimed) = b.run(poll);
            assert_eq!(out.len(), 1, "receiver {pid:04X}");
            assert_eq!(out[0].percent, Some(73));
            assert!(out[0].charging);
            assert!(claimed.contains(&(VID, pid)));
            let state = b.state.lock().unwrap();
            let writes = state
                .calls
                .iter()
                .filter_map(|op| if let Op::Write(b) = op { Some(b) } else { None })
                .collect::<Vec<_>>();
            let last = writes.last().unwrap();
            let offset = if mac { 3 } else { 5 };
            assert_eq!(
                &last[offset..offset + 7],
                &[0x50, 0x41, 0x0e, 4, 2, 0xe1, 0]
            );
            if !mac {
                for f in writes {
                    let mut z = f.clone();
                    z[3] = 0;
                    z[4] = 0;
                    assert_eq!(u16::from_le_bytes([f[3], f[4]]), crc16(&z));
                }
            }
        }
    }
    #[test]
    fn v2_pro_2020_ignores_spurious_charging_percent_and_stale_payload() {
        for charge in [0, 9] {
            let mut r = vec![0; 64];
            r[..9].copy_from_slice(&[0xff, 0x0f, 5, 0xfe, 0x12, 4, 0x1f, 8, 5]);
            r[11] = charge;
            r[12] = 0x0e;
            r[13] = 0xd8;
            r[14] = 80;
            let b = Backend::new(vec![coll(0x0528, 3)], Vec::new());
            b.state.lock().unwrap().features.push_back(r);
            let (out, _) = b.run(poll);
            assert_eq!(out[0].millivolts, 3800);
            assert_eq!(out[0].charging, charge == 9);
            assert_eq!(out[0].percent, if charge == 9 { None } else { Some(80) });
        }
        let mut stale = vec![0; 64];
        stale[..9].copy_from_slice(&[0xff, 1, 0, 0xfe, 0x12, 4, 0x1f, 8, 5]);
        stale[12] = 15;
        stale[13] = 99;
        stale[14] = 100;
        let b = Backend::new(vec![coll(0x0528, 3)], Vec::new());
        b.state
            .lock()
            .unwrap()
            .features
            .extend(std::iter::repeat_n(stale, 5));
        let (out, _) = b.run(poll);
        assert!(!out[0].connected);
        assert_eq!(out[0].millivolts, 0);
        assert_eq!(out[0].percent, None);
    }
    #[test]
    fn v3_cache_protects_rf_link_and_expires_after_five_minutes() {
        let mut r = vec![0; 64];
        r[0] = 2;
        r[2] = 0x60;
        r[10] = 0x21;
        r[13] = 66;
        r[14] = 1;
        let b = Backend::new(vec![coll(0x0576, 5)], vec![r.clone()]);
        let mut memory = DriverMemory::default();
        let first = b.run_at(poll, &mut memory, 1000).0;
        assert_eq!(first[0].percent, Some(66));
        let calls = b.state.lock().unwrap().calls.len();
        let cached = b.run_at(poll, &mut memory, 300_999).0;
        assert_eq!(cached, first);
        assert_eq!(b.state.lock().unwrap().calls.len(), calls);
        r[13] = 64;
        b.state.lock().unwrap().reads.push_back(r);
        let updated = b.run_at(poll, &mut memory, 301_000).0;
        assert_eq!(updated[0].percent, Some(64));
        assert!(b.state.lock().unwrap().calls.len() > calls);
    }
    #[test]
    fn v3x_feature_transactions_use_matching_ids_and_cache() {
        let b = Backend::new(vec![coll(0x057d, 0)], Vec::new());
        for (cmd, id, value) in [(0x80, 0x41, 91), (0x84, 0x42, 1)] {
            let mut r = vec![0; 64];
            r[0] = 7;
            r[1] = 2;
            r[2] = id;
            r[6] = 2;
            r[7] = 7;
            r[8] = cmd;
            r[10] = value;
            b.state.lock().unwrap().features.push_back(r);
        }
        let mut memory = DriverMemory::default();
        let (out, _) = b.run_at(poll, &mut memory, 1000);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].percent, Some(91));
        assert!(out[0].charging);
        let calls = b.state.lock().unwrap().calls.len();
        assert_eq!(b.run_at(poll, &mut memory, 2000).0, out);
        assert_eq!(b.state.lock().unwrap().calls.len(), calls);
        let state = b.state.lock().unwrap();
        assert!(state.calls.contains(&Op::Open(AccessMode::FeatureOnly)));
        for op in &state.calls {
            if let Op::SetFeature(f) = op {
                assert_eq!(f[62], f[3..=60].iter().fold(0, |a, b| a ^ b));
            }
        }
    }
}

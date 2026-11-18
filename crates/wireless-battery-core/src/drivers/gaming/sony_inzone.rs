//! Sony's checksummed, transaction-tagged INZONE command layer (HeadsetControl protocol).
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};

#[derive(Debug, PartialEq, Eq)]
struct Event {
    id: u8,
    kind: u8,
    tid: u16,
    payload: Vec<u8>,
}
fn parse_event(b: &[u8]) -> Option<Event> {
    if b.len() < 15 || b[0] != 2 {
        return None;
    }
    let len = usize::from(b[1]);
    if !(12..=62).contains(&len) || b.len() < len + 2 {
        return None;
    }
    if b[2] != 4 || b[3] != 0xff || b[5] != 0 || b[6] != 0x96 || b[7] != 0xc3 || b[8] >> 4 != 1 {
        return None;
    }
    if b[5..=len]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte))
        != b[len + 1]
    {
        return None;
    }
    Some(Event {
        id: b[9],
        kind: b[10],
        tid: u16::from_le_bytes([b[11], b[12]]),
        payload: b[13..=len].to_vec(),
    })
}
fn request(tid: u16) -> [u8; 64] {
    let mut req = [0; 64];
    req[..13].copy_from_slice(&[
        2,
        12,
        1,
        0,
        0xfc,
        8,
        0x96,
        0xc3,
        0x41,
        4,
        1,
        tid as u8,
        (tid >> 8) as u8,
    ]);
    req[13] = req[6..13].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
    req
}
enum Reply {
    Ok(Vec<u8>),
    Missing,
    Failed,
}
fn get_battery(d: &mut dyn HidIo, tid: u16, minimum: usize) -> Reply {
    d.flush();
    if d.write(&request(tid)).is_err() {
        return Reply::Failed;
    }
    let end = Deadline::new(1500);
    while let Some(left) = end.remaining() {
        let Ok(r) = d.read(left) else {
            return Reply::Missing;
        };
        if r.len() < 15 {
            return Reply::Missing;
        }
        let Some(e) = parse_event(&r) else {
            continue;
        };
        if e.id == 4 && e.tid == tid && e.payload.len() >= minimum && matches!(e.kind, 0x10 | 0xa0)
        {
            return Reply::Ok(e.payload);
        }
    }
    Reply::Missing
}
fn lowest_bud(p: &[u8]) -> Option<u8> {
    [p.get(1), p.get(3)]
        .into_iter()
        .flatten()
        .copied()
        .filter(|v| *v <= 100)
        .min()
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (pid, name, buds) in [
        (0x0fa8, "Sony INZONE H9 II", false),
        (0x0ebf, "Sony INZONE H5", false),
        (0x0ec2, "Sony INZONE Buds", true),
    ] {
        if ctx.is_claimed(0x054c, pid) {
            continue;
        }
        let mut added = false;
        let mut no_reply = false;
        for c in ctx.find(0x054c, pid, |c| c.usage_page == 0xff04 && c.out_len >= 64) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let previous = ctx.memory.numbers.get("inzone:tid").copied().unwrap_or(1) as u16;
            let mut tid = previous.wrapping_add(1);
            if tid <= 1 {
                tid = 2;
            }
            ctx.memory
                .numbers
                .insert("inzone:tid".into(), u64::from(tid));
            let reply = get_battery(d.as_mut(), tid, if buds { 6 } else { 2 });
            let p = match reply {
                Reply::Ok(p) => p,
                Reply::Missing => {
                    no_reply = true;
                    continue;
                }
                Reply::Failed => continue,
            };
            let mut s = DeviceStatus::new(format!("inzone:{pid:04X}"), name, DeviceKind::Headset);
            if buds {
                s.percent = lowest_bud(&p);
                s.connected = s.percent.is_some();
            } else {
                s.connected = p[1] != 0xff;
                s.percent = (p[1] <= 100).then_some(p[1]);
                s.charging = p[0] != 0;
            }
            ctx.add(s, 0x054c, pid);
            added = true;
            break;
        }
        if buds && no_reply && !added {
            let mut s = DeviceStatus::new(format!("inzone:{pid:04X}"), name, DeviceKind::Headset);
            s.connected = false;
            ctx.add(s, 0x054c, pid);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sony_event_checksum_and_length() {
        let mut r = vec![
            2, 14, 4, 0xff, 0, 0, 0x96, 0xc3, 0x14, 4, 0x10, 2, 0, 1, 73, 0,
        ];
        r[15] = r[5..15].iter().fold(0u8, |sum, b| sum.wrapping_add(*b));
        assert_eq!(parse_event(&r).map(|e| e.payload), Some(vec![1, 73]));
        for len in 0..r.len() {
            assert!(parse_event(&r[..len]).is_none());
        }
        r[15] ^= 1;
        assert!(parse_event(&r).is_none());
        assert_eq!(lowest_bud(&[0, 0xff, 0, 42, 0, 90]), Some(42));
        assert_eq!(lowest_bud(&[0, 0xff, 0, 0xff]), None);
    }
}

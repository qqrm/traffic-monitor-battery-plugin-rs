//! Jabra GNP protocol, Link 380/390 dongles (jabridge protocol).
use super::read_matching;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Ok(Vec<u8>),
    Nak,
}
fn parse(r: &[u8], dst: u8, seq: u8, cls: u8, op: u8) -> Option<Reply> {
    if r.len() < 6 || r[0] != 5 || r[1] != 0 || r[2] != dst || r[3] != seq || r[4] & 0xc0 != 0xc0 {
        return None;
    }
    if r[5] == 0xfe {
        return Some(Reply::Nak);
    }
    let len = usize::from(r[4] & 0x3f);
    if r.len() < 7 || r[5] != cls || r[6] != op || len < 6 || len + 1 > r.len() {
        return None;
    }
    Some(Reply::Ok(r[7..len + 1].to_vec()))
}
fn query(d: &mut dyn HidIo, seq: &mut u8, cls: u8, op: u8, timeout: u32) -> Option<Reply> {
    let current = *seq;
    *seq = seq.wrapping_add(1);
    d.flush();
    d.write_timeout(&[5, 4, 0, current, 0x46, cls, op], 300)
        .ok()?;
    read_matching(d, timeout, |r| parse(r, 4, current, cls, op))
}
fn name(d: &mut dyn HidIo, seq: &mut u8) -> Option<String> {
    let Reply::Ok(p) = query(d, seq, 2, 0, 400)? else {
        return None;
    };
    let len = usize::from(*p.first()?);
    if len == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(p.get(1..len + 1)?).into_owned())
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut seq = ctx.memory.numbers.get("jabra:seq").copied().unwrap_or(0x20) as u8;
    for pid in [
        0x24c7, 0x24c8, 0x24c9, 0x24ca, 0x24e9, 0x2e50, 0x2e51, 0x2e56, 0x2e57,
    ] {
        if ctx.is_claimed(0x0b0e, pid) {
            continue;
        }
        for c in ctx.find(0x0b0e, pid, |c| {
            c.usage_page == 0xff00 && c.out_len >= 64 && c.in_len >= 64
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(rep) = query(d.as_mut(), &mut seq, 0x12, 2, 700) else {
                continue;
            };
            let key = format!("jabra:{pid:04X}");
            let mut s = DeviceStatus::new(&key, "Jabra headset", DeviceKind::Headset);
            s.via = "Jabra Link dongle".into();
            match rep {
                Reply::Ok(p) => {
                    if p.len() < 2 {
                        continue;
                    }
                    s.percent = (p[1] <= 100).then_some(p[1]);
                    s.charging = p[0] & 1 != 0;
                    let bytes = ctx.memory.bytes.entry(key.clone()).or_insert_with(|| {
                        name(d.as_mut(), &mut seq)
                            .unwrap_or_else(|| "Jabra headset".into())
                            .into_bytes()
                    });
                    s.name = String::from_utf8_lossy(bytes).into_owned();
                }
                Reply::Nak => {
                    s.connected = false;
                    if let Some(bytes) = ctx.memory.bytes.remove(&key) {
                        s.name = String::from_utf8_lossy(&bytes).into_owned();
                    }
                }
            }
            ctx.add(s, 0x0b0e, pid);
            break;
        }
    }
    ctx.memory
        .numbers
        .insert("jabra:seq".into(), u64::from(seq));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_sequence_and_payload_bounds() {
        let r = [5, 0, 4, 0x20, 0xc8, 0x12, 2, 1, 77];
        assert_eq!(parse(&r, 4, 0x20, 0x12, 2), Some(Reply::Ok(vec![1, 77])));
        for len in 0..r.len() {
            assert!(parse(&r[..len], 4, 0x20, 0x12, 2).is_none());
        }
        assert!(parse(&r, 4, 0x21, 0x12, 2).is_none());
        assert_eq!(
            parse(&[5, 0, 4, 0x20, 0xc6, 0xfe], 4, 0x20, 0x12, 2),
            Some(Reply::Nak)
        );
    }
}

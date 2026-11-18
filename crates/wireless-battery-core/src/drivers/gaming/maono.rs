//! MAONO PD200W register 0x0042 GET. No SET, charging, or link-state inference.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn checksum(data: &[u8]) -> u16 {
    0u16.wrapping_sub(data.iter().fold(0u16, |a, b| a.wrapping_add(u16::from(*b))))
}
fn request() -> [u8; 64] {
    let mut r = [0; 64];
    r[..7].copy_from_slice(&[0xc4, 9, 0, 0, 4, 0x42, 0]);
    let check = checksum(&r[..7]);
    r[7..9].copy_from_slice(&check.to_le_bytes());
    r
}
fn parse(r: &[u8]) -> Option<u8> {
    if r.len() < 11 || r[0] != 0xc4 {
        return None;
    }
    let len = usize::from(r[1]);
    if len < 11 || len > r.len() || r[2..5] != [0, 0, 4] {
        return None;
    }
    let end = len - 2;
    if (end - 5) % 4 != 0 || u16::from_le_bytes([r[end], r[end + 1]]) != checksum(&r[..end]) {
        return None;
    }
    for pair in r[5..end].as_chunks::<4>().0 {
        if u16::from_le_bytes([pair[0], pair[1]]) == 0x42 {
            let v = u16::from_le_bytes([pair[2], pair[3]]);
            return (v <= 100).then_some(v as u8);
        }
    }
    None
}
fn read(d: &mut dyn HidIo) -> Option<u8> {
    let end = Deadline::new(1000);
    d.flush();
    d.write_timeout(&request(), end.remaining()?.min(250))
        .ok()?;
    for _ in 0..128 {
        let r = d.read(end.remaining()?).ok()?;
        end.remaining()?;
        if let Some(v) = parse(&r) {
            return Some(v);
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x352f, 0x040e) {
        return;
    }
    for c in ctx.find(0x352f, 0x040e, |c| {
        c.iface == 3
            && c.usage_page == 0x0c
            && c.usage == 1
            && c.in_len == 64
            && c.out_len == 64
            && c.feature_len == 0
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let Some(pct) = read(d.as_mut()) else {
            continue;
        };
        let mut s = DeviceStatus::new(
            format!("maono:pd200w:{}", c.path),
            "MAONO PD200W",
            DeviceKind::Other,
        );
        s.percent = Some(pct);
        ctx.add(s, 0x352f, 0x040e);
        return;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn register_checksum_bounds_and_request() {
        assert_eq!(&request()[..9], &[0xc4, 9, 0, 0, 4, 0x42, 0, 0xed, 0xfe]);
        let mut r = vec![0xc4, 11, 0, 0, 4, 0x42, 0, 63, 0];
        r.extend_from_slice(&checksum(&r).to_le_bytes());
        assert_eq!(parse(&r), Some(63));
        for n in 0..r.len() {
            assert!(parse(&r[..n]).is_none());
        }
        r[7] = 101;
        let c = checksum(&r[..9]);
        r[9..11].copy_from_slice(&c.to_le_bytes());
        assert_eq!(parse(&r), None);
    }
}

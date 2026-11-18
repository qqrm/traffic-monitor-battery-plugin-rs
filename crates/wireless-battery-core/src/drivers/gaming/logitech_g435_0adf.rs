//! G435 046D:0ADF framing and voltage curve from portyporty/g435-battery-percentage.
use super::Deadline;
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
pub(super) fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}
fn frame(cmd: u8, body: &[u8]) -> Option<[u8; 64]> {
    if body.len() > 60 {
        return None;
    }
    let mut f = [0; 64];
    f[0] = cmd;
    f[1] = body.len() as u8;
    f[4..4 + body.len()].copy_from_slice(body);
    let crc = crc16(&f);
    f[2..4].copy_from_slice(&crc.to_le_bytes());
    Some(f)
}
fn pa(category: u8, seq: u8, len: u8, payload: &[u8]) -> Vec<u8> {
    let mut c = vec![0x50, 0x41, category, seq, len];
    c.extend_from_slice(payload);
    c
}
fn millivolts(data: &[u8]) -> Option<u16> {
    data.windows(8).find_map(|w| {
        if w[..4] != [0, 7, 0, 6] || w[5] != 0 {
            return None;
        }
        let mv = u16::from_le_bytes([w[6], w[7]]);
        (2500..=4500).contains(&mv).then_some(mv)
    })
}
fn percent(mv: u16) -> u8 {
    const CURVE: &[(u16, u16)] = &[
        (4200, 100),
        (4150, 95),
        (4100, 90),
        (4050, 85),
        (4000, 80),
        (3950, 75),
        (3900, 70),
        (3850, 62),
        (3800, 55),
        (3750, 45),
        (3700, 35),
        (3650, 25),
        (3600, 15),
        (3550, 10),
        (3500, 5),
        (3400, 0),
    ];
    if mv >= 4200 {
        return 100;
    }
    for w in CURVE.windows(2) {
        let ((hi, p1), (lo, p2)) = (w[0], w[1]);
        if mv >= lo {
            return (p2 + ((p1 - p2) * (mv - lo) + (hi - lo) / 2) / (hi - lo)) as u8;
        }
    }
    0
}
fn transact(
    d: &mut dyn HidIo,
    cmd: u8,
    body: &[u8],
    wait: u32,
    want_battery: bool,
) -> Result<Option<u16>, ()> {
    let f = frame(cmd, body).ok_or(())?;
    let mut out = vec![0];
    out.extend_from_slice(&f);
    d.flush();
    d.write(&out).map_err(|_| ())?;
    let end = Deadline::new(wait);
    while let Some(left) = end.remaining() {
        // Keep the captured session's pacing even when an immediate transport error ends a read.
        // Normal timeout errors have already consumed the remaining interval.
        let Ok(r) = d.read(left) else {
            if let Some(remaining) = end.remaining() {
                d.delay(remaining);
            }
            break;
        };
        if want_battery && let Some(mv) = millivolts(&r) {
            return Ok(Some(mv));
        }
    }
    Ok(None)
}
fn read_millivolts(d: &mut dyn HidIo) -> Option<u16> {
    transact(d, 0x84, &[1], 50, false).ok()?;
    let _ = transact(d, 0x85, &[1], 50, false);
    let _ = transact(
        d,
        0x80,
        &[
            0x50, 0x41, 6, 1, 0x0d, 0, 0x25, 0x34, 0x12, 0x5a, 0x5a, 1, 0, 0, 0, 0xf0, 0, 0, 0,
        ],
        450,
        false,
    );
    let _ = transact(d, 0x80, &pa(0x0e, 2, 1, &[0xe0]), 120, false);
    let _ = transact(d, 0x80, &pa(0x0e, 3, 2, &[0xe1, 1]), 120, false);
    let _ = transact(d, 0x80, &pa(0x0e, 4, 1, &[0xe0]), 120, false);
    let mv = transact(d, 0x80, &pa(6, 5, 1, &[0, 0x31]), 250, true)
        .ok()
        .flatten();
    // Cleanup is unconditional after the open succeeds, including failed intermediate commands.
    let _ = transact(d, 0x85, &[2], 50, false);
    mv
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x046d, 0x0adf) {
        return;
    }
    let Some(c) = ctx
        .find(0x046d, 0x0adf, |c| {
            c.usage_page == 0xff00 && c.usage == 1 && c.in_len == 65 && c.out_len == 65
        })
        .into_iter()
        .next()
    else {
        return;
    };
    let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
        return;
    };
    let mut s = DeviceStatus::new("g435:0ADF", "Logitech G435", DeviceKind::Headset);
    if let Some(mv) = read_millivolts(d.as_mut()) {
        s.millivolts = u32::from(mv);
        s.percent = Some(percent(mv));
    } else {
        s.connected = false;
    }
    ctx.add(s, 0x046d, 0x0adf);
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn upstream_g435_golden_vectors() {
        assert_eq!(crc16(b"123456789"), 0x31c3);
        let f = frame(0x84, &[1]).unwrap();
        assert_eq!(&f[..2], &[0x84, 1]);
        assert_eq!(&f[4..6], &[1, 0]);
        let mut z = f;
        z[2] = 0;
        z[3] = 0;
        assert_eq!(u16::from_le_bytes([f[2], f[3]]), crc16(&z));
        assert_eq!(pa(6, 5, 1, &[0, 0x31]), [0x50, 0x41, 6, 5, 1, 0, 0x31]);
        let mut r = [0; 64];
        r[10..20].copy_from_slice(&[0x50, 0x49, 0, 7, 0, 6, 0x85, 0, 0xc4, 0x0e]);
        assert_eq!(millivolts(&r), Some(3780));
        r[18] = 0xd2;
        r[19] = 0;
        assert_eq!(millivolts(&r), None);
        for (mv, pct) in [
            (4250, 100),
            (4200, 100),
            (3800, 55),
            (3775, 50),
            (3400, 0),
            (3000, 0),
        ] {
            assert_eq!(percent(mv), pct);
        }
    }
    #[test]
    fn rejects_short_frames_and_oversized_commands() {
        for n in 0..8 {
            assert!(millivolts(&vec![0; n]).is_none());
        }
        assert!(frame(0x80, &[0; 61]).is_none());
    }
}

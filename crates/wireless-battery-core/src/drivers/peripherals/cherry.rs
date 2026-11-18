use super::*;
fn frame() -> [u8; 64] {
    let mut q = [0; 64];
    q[0] = 4;
    q[3] = 0x1a;
    q[4] = 3;
    q[7] = 0x55;
    let sum = q[3..].iter().map(|v| u16::from(*v)).sum::<u16>();
    q[1..3].copy_from_slice(&sum.to_le_bytes());
    q
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for pid in [0x00e3, 0x00ea] {
        if ctx.is_claimed(0x046a, pid) {
            continue;
        }
        for c in ctx.find(0x046a, pid, |c| {
            c.usage_page == 0xff1c && c.usage == 0x92 && c.in_len == 64 && c.out_len == 64
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            let mut reply = None;
            for _ in 0..2 {
                if d.write_timeout(&frame(), 300).is_err() {
                    break;
                }
                reply = read_match(&mut *d, 400, |r| r.len() >= 10 && r[0] == 4 && r[3] == 0x1a);
                if reply.is_some() {
                    break;
                }
            }
            let Some(r) = reply else { continue };
            let mut s = DeviceStatus::new(
                "cherry:mx30s",
                "CHERRY MX 3.0S Wireless",
                DeviceKind::Keyboard,
            );
            if pid == 0xe3 {
                s.via = "USB cable".into();
            }
            s.grace_secs = 1800;
            if r[8] <= 100 {
                s.percent = Some(r[8]);
                s.charging = r[9] != 0;
            } else {
                s.asleep = true;
            }
            ctx.add(s, 0x046a, pid);
            return;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn golden_query() {
        let q = frame();
        assert_eq!(&q[..10], &[4, 0x72, 0, 0x1a, 3, 0, 0, 0x55, 0, 0]);
        assert!(q[10..].iter().all(|v| *v == 0));
    }
}

use super::*;
fn parse(r: &[u8]) -> Option<Option<(u8, bool)>> {
    if r.len() < 10 || r[0] != 0x4d || r[4..6] != [0, 9] {
        return None;
    }
    let len = usize::from(r[3]);
    if 8 + len >= r.len() {
        return None;
    }
    if len < 14 {
        return Some(None);
    }
    if r[8 + len] != r[2..8 + len].iter().fold(0, |a, b| a ^ b) || r[8..10] != [0x37, 0x38] {
        return None;
    }
    if r[18] == 0 {
        return Some(None);
    }
    (r[20] <= 100).then_some(Some((r[20], r[19] == 1)))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for pid in [0x1014, 0x1018, 0x1016, 0x102c, 0x102d] {
        for c in ctx.find(0x3837, pid, |c| {
            [0xff01, 0xff0b].contains(&c.usage_page) && c.out_len >= 64 && c.in_len >= 21
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            let mut result = None;
            for attempt in 0..3 {
                if attempt > 0 {
                    d.delay(150);
                }
                let mut q = vec![0; c.out_len];
                q[0] = 0x4d;
                q[1] = 1;
                q[2] = 1;
                q[5] = 9;
                q[8] = 8;
                if d.write(&q).is_err() {
                    continue;
                }
                if let Some(r) = read_match(&mut *d, 1000, |r| parse(r).is_some()) {
                    result = parse(&r);
                    break;
                }
            }
            let Some(result) = result else { continue };
            let mut s = mouse(
                format!("mchose:3837:{pid:04X}"),
                if c.product.is_empty() {
                    "MCHOSE mouse"
                } else {
                    &c.product
                },
                false,
            );
            s.grace_secs = 1800;
            if let Some((pct, charging)) = result {
                s.percent = Some(pct);
                s.charging = charging;
            } else {
                s.asleep = true;
            }
            ctx.add(s, 0x3837, pid);
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn online_and_sleep_frames() {
        let mut r = [0; 64];
        r[..8].copy_from_slice(&[0x4d, 1, 1, 14, 0, 9, 0, 0]);
        r[8..10].copy_from_slice(&[0x37, 0x38]);
        r[18] = 1;
        r[20] = 29;
        r[22] = r[2..22].iter().fold(0, |a, b| a ^ b);
        assert_eq!(parse(&r), Some(Some((29, false))));
        r[22] ^= 1;
        assert_eq!(parse(&r), None);
        r[3] = 1;
        r[8] = 0xff;
        assert_eq!(parse(&r), Some(None));
        for n in 0..10 {
            assert_eq!(parse(&r[..n]), None);
        }
    }
}

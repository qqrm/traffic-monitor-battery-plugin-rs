use super::*;
fn decode(r: &[u8], cable: bool) -> Option<DeviceStatus> {
    if r.len() != 21
        || r[0] != 0x51
        || r[1] != 6
        || r[4..8] != [0x8a, 0x24, 0x4e, 0xff]
        || (r[10] & 7) != u8::from(!cable)
    {
        return None;
    }
    let connected = cable || (r[10] & 8) != 0;
    if connected && (r[11] > 100 || r[12] > 1) {
        return None;
    }
    Some(DeviceStatus {
        connected,
        percent: connected.then_some(r[11]),
        charging: connected && r[12] == 1,
        ..Default::default()
    })
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut have_cable = false;
    for pid in [0xff4e, 0xff4c] {
        if ctx.is_claimed(0x248a, pid) {
            continue;
        }
        let cable = pid == 0xff4e;
        for mut c in ctx.find(0x248a, pid, |c| {
            c.iface == (if cable { 2 } else { 1 })
                && c.usage_page == 0x8c
                && c.usage == 1
                && c.in_len == 33
                && c.out_len == 33
                && c.feature_len == 1001
        }) {
            if c.product != "L7 Mix" {
                continue;
            }
            ctx.claim(0x248a, pid);
            if have_cable {
                break;
            }
            c.feature_len = 21;
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                break;
            };
            let mut q = [0; 21];
            q[0] = 0x51;
            q[1] = 6;
            let end = Instant::now() + Duration::from_millis(200);
            if d.set_feature(&q).is_err() {
                break;
            }
            let mut result = None;
            loop {
                d.delay(10);
                if let Ok(r) = d.get_feature(0x51) {
                    result = decode(&r, cable);
                }
                if result.is_some() || Instant::now() >= end {
                    break;
                }
            }
            if let Some(mut s) = result {
                s.key = "machenike:l7".into();
                s.name = "Machenike L7 Arctic / L7 Mix".into();
                s.kind = DeviceKind::Mouse;
                s.via = if cable {
                    "USB cable"
                } else {
                    "2.4 GHz receiver"
                }
                .into();
                s.grace_secs = if cable { 0 } else { 1800 };
                ctx.add(s, 0x248a, pid);
                have_cable = cable;
            }
            break;
        }
    }
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn zero_is_a_battery_not_offline() {
        let mut r = [0; 21];
        r[..2].copy_from_slice(&[0x51, 6]);
        r[4..8].copy_from_slice(&[0x8a, 0x24, 0x4e, 0xff]);
        r[10] = 9;
        let s = decode(&r, false).unwrap();
        assert!(s.connected);
        assert_eq!(s.percent, Some(0));
        r[10] = 1;
        assert!(!decode(&r, false).unwrap().connected);
        for n in 0..21 {
            assert!(decode(&r[..n], false).is_none());
        }
    }
}

use super::*;
fn decode(r: &[u8]) -> Option<(u8, bool)> {
    (r.len() == 17 && r[0] == 9 && r[1] == 4 && r[2] == 0 && r[6] <= 100).then(|| (r[6], r[7] != 0))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let vid = 0x260d;
    for pid in [0x1090, 0x1074] {
        if ctx.is_claimed(vid, pid) {
            continue;
        }
        let inputs = ctx.find(vid, pid, |c| {
            c.iface == 1 && c.usage_page == 0xff01 && c.usage == 0 && c.in_len == 17
        });
        let features = ctx.find(vid, pid, |c| {
            c.iface == 1 && c.usage_page == 0xff02 && c.usage == 2 && c.feature_len == 17
        });
        if inputs.len() != 1 || features.len() != 1 {
            continue;
        }
        let Ok(mut input) = ctx.open(&inputs[0], AccessMode::ReadWrite) else {
            continue;
        };
        let Ok(mut feature) = ctx.open(&features[0], AccessMode::FeatureOnly) else {
            continue;
        };
        let mut req = [0; 17];
        req[0] = 8;
        req[1] = 4;
        req[16] = 0x49;
        input.flush();
        if feature.set_feature(&req).is_err() {
            continue;
        }
        let end = Instant::now() + Duration::from_millis(1000);
        for _ in 0..32 {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                break;
            };
            let Ok(r) = input.read(left.as_millis().max(1) as u32) else {
                break;
            };
            if let Some((pct, charging)) = decode(&r) {
                let mut s = mouse(
                    format!("dareu:{vid:04X}:{pid:04X}"),
                    "DAREU EM901X",
                    pid == 0x1090,
                );
                s.percent = Some(pct);
                s.charging = charging;
                ctx.add(s, vid, pid);
                return;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_reply() {
        let mut r = [0; 17];
        r[0] = 9;
        r[1] = 4;
        r[6] = 73;
        r[7] = 1;
        assert_eq!(decode(&r), Some((73, true)));
        for n in 0..17 {
            assert_eq!(decode(&r[..n]), None);
        }
        r[2] = 1;
        assert_eq!(decode(&r), None);
        r[2] = 0;
        r[6] = 101;
        assert_eq!(decode(&r), None);
    }
}

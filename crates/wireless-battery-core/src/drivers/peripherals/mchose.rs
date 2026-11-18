use super::*;
fn parse(r: &[u8], vid: u16, alt: u16) -> Option<Option<(u8, u8, u8)>> {
    if r.len() < 13 || r[0] != 0x12 || r[1] != 0xf9 {
        return None;
    }
    let p: Vec<_> = r[2..13].iter().map(|v| v ^ 0xff).collect();
    if p.iter().all(|v| *v == 0) {
        return Some(None);
    }
    let field = u16::from_le_bytes([p[0], p[1]]);
    ((field == vid || field == alt) && p[9] <= 100).then_some(Some((p[9], p[10], p[8])))
}
fn product(ctx: &mut PollContext<'_>, vid: u16, pid: u16, field: u16, alt: u16) {
    for c in ctx.find(vid, pid, |c| {
        c.usage_page == 0xff01 && c.usage == 1 && c.feature_len >= 65
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
            continue;
        };
        let mut q = vec![0xff; c.feature_len];
        q[0] = 0x12;
        q[1] = 0xf9;
        let mut result = None;
        for attempt in 0..5 {
            if attempt > 0 {
                d.delay(100);
            }
            if d.set_feature(&q).is_err() {
                break;
            }
            d.delay(120);
            if let Ok(r) = d.get_feature(0x12)
                && let Some(rep) = parse(&r, field, alt)
            {
                result = Some(rep);
                if rep.is_some() {
                    break;
                }
            }
        }
        let Some(rep) = result else { continue };
        let mut s = mouse(
            format!("mchose:{pid:04X}"),
            if c.product.is_empty() {
                "MCHOSE mouse"
            } else {
                &c.product
            },
            false,
        );
        if let Some((pct, chg, flags)) = rep {
            s.percent = Some(pct);
            s.charging = chg != 0;
            if flags == 0 && chg != 0 {
                s.via = "USB cable".into();
            }
        } else {
            s.asleep = true;
        }
        ctx.add(s, vid, pid);
        break;
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x5253) {
        product(ctx, vid, pid, vid, vid);
    }
    for pid in [0x100c, 0x100b, 0x100a, 0x1001, 0x1012] {
        if !ctx.is_claimed(0x3837, pid) {
            product(ctx, 0x3837, pid, 0x41e4, 0x3837);
        }
    }
}

use super::*;
fn query(d: &mut dyn HidIo) -> Option<Option<(u8, bool)>> {
    let mut q = [0; 65];
    q[3] = 2;
    q[4] = 2;
    q[6] = 0x83;
    for _ in 0..2 {
        d.set_feature(&q).ok()?;
        for _ in 0..6 {
            d.delay(60);
            let r = d.get_feature(0).ok()?;
            if r.len() < 9 {
                return None;
            }
            if r[3] != 2 || r[4] != 2 || r[6] != 0x83 {
                continue;
            }
            if r[1] == 0xa0 {
                return Some(None);
            }
            if ![0xa1, 0xa2].contains(&r[1]) {
                continue;
            }
            return (r[8] <= 100).then_some(Some((r[8], r[7] == 1)));
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (pid, receiver, name, pair) in [
        (0xa879, false, "WLMouse Sword X 8K", 0xa878),
        (0xa884, false, "WLMouse Beast X 8K", 0xa883),
        (0xa860, false, "WLMouse mouse", 0),
        (0xa866, false, "WLMouse mouse", 0),
        (0xa867, false, "WLMouse mouse", 0),
        (0xa856, true, "WLMouse Beast X V2", 0),
        (0xa868, true, "WLMouse Beast X Mini Pro", 0),
        (0xa870, true, "WLMouse Beast X Pro", 0),
        (0xa878, true, "WLMouse Sword X 8K", 0),
        (0xa880, true, "WLMouse Beast MAX", 0),
        (0xa883, true, "WLMouse Beast X 8K", 0),
        (0xa885, true, "WLMouse Beast X Mini", 0),
    ] {
        if ctx.is_claimed(0x36a7, pid) {
            continue;
        }
        let mut colls = ctx.find(0x36a7, pid, |c| {
            c.usage_page == 0xffff && c.feature_len >= 65
        });
        colls.sort_by_key(|c| c.usage != 0);
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let Some(rep) = query(&mut *d) else { continue };
            let mut s = mouse(format!("wlmouse:{pid:04X}"), name, !receiver);
            if receiver {
                s.grace_secs = 1800;
            }
            if let Some((pct, chg)) = rep {
                s.percent = Some(pct);
                s.charging = chg;
            } else {
                s.asleep = true;
            }
            ctx.add(s, 0x36a7, pid);
            if pair != 0 {
                ctx.claim(0x36a7, pair);
            }
            break;
        }
    }
}

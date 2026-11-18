use super::*;
fn query(d: &mut dyn HidIo) -> Option<Option<u8>> {
    let mut q = [0; 65];
    q[2] = 8;
    q[3] = 0x81;
    q[4] = 1;
    q[63] = 0x8a;
    let mut offline = false;
    for _ in 0..3 {
        d.set_feature(&q).ok()?;
        for _ in 0..6 {
            d.delay(50);
            let r = d.get_feature(0).ok()?;
            if r.len() < 65 {
                return None;
            }
            if r[2..5] != [8, 0x81, 1] {
                continue;
            }
            if r[1] == 1 {
                return (r[7] <= 100).then_some(Some(r[7]));
            }
            offline = r[1] == 5;
        }
    }
    offline.then_some(None)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (pid, cable, name) in [
        (0x3402, true, "Pulsar X2 V3"),
        (0x3406, true, "Pulsar X2 V3 eS"),
        (0x5402, false, ""),
        (0x5403, false, ""),
    ] {
        if ctx.is_claimed(0x3710, pid) {
            continue;
        }
        let mut colls = ctx.find(0x3710, pid, |c| c.feature_len >= 65);
        colls.sort_by_key(|c| std::cmp::Reverse(c.iface));
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let Some(rep) = query(&mut *d) else { continue };
            let name = if cable {
                name
            } else if c.product.is_empty()
                || c.product.contains("Dongle")
                || c.product.contains("Receiver")
            {
                "Pulsar wireless mouse"
            } else {
                &c.product
            };
            let mut s = mouse(format!("pulsar:{pid:04X}"), name, cable);
            if cable {
                s.charging = true;
            } else {
                s.connected = rep.is_some_and(|p| p > 0);
            }
            s.percent = rep.filter(|p| *p > 0 || cable);
            ctx.add(s, 0x3710, pid);
            break;
        }
    }
}

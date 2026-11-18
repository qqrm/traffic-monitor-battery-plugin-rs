use super::*;
const RECEIVERS: &[u32] = &[
    0x0DB0197E, 0x0DB08E9A, 0x145F0376, 0x145F038D, 0x14A5C045, 0x25AA2008, 0x25AA4008, 0x25AA4018,
    0x31514011, 0x31514014, 0x31514017, 0x31514021, 0x31514027, 0x3151402D, 0x31514038, 0x31515006,
    0x31515007, 0x31515008, 0x31515020, 0x31515026, 0x3151502B, 0x31515031, 0x31515037, 0x31515038,
    0x3151503D, 0x3151503F, 0x31515040, 0x31515042, 0x31515045, 0x3151504B, 0x3151504E, 0x31515050,
    0x31515052, 0x31515055, 0x3151505A, 0x342DE3E0, 0x342DE3E1, 0x342DE3E2, 0x342DE3E6, 0x342DE3E7,
    0x342DE3E8, 0x342DE3F5, 0x342DE3F6, 0x342DE3F7, 0x342DE3FB, 0x342DE3FC, 0x342DE3FD, 0x347AA302,
    0x347AA305, 0x374AA205, 0x374AA217, 0x374AA220, 0x374AA223, 0x374AA226, 0x374AA229, 0x374AA234,
    0x374AA237, 0x374AA251, 0x374AA263, 0x374AA268, 0x374AA311, 0x374AA314, 0x374AA319, 0x374AA322,
    0x374AA329, 0x374AA355, 0x379A1804, 0x379A1807, 0x38A90002, 0x38EE0000, 0x38EE0002, 0x38EE0039,
    0x391D1A04, 0x391D1A08, 0x391D1A0E, 0x391D1A13, 0x391D1A25, 0x391D1A2B, 0x391D1A34, 0x391D2017,
    0x391D2A05,
];
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut products = Vec::new();
    for c in &ctx.colls {
        let p = (c.vid, c.pid);
        if RECEIVERS.contains(&((u32::from(c.vid) << 16) | u32::from(c.pid)))
            && !ctx.is_claimed(c.vid, c.pid)
            && !products.contains(&p)
        {
            products.push(p);
        }
    }
    for (vid, pid) in products {
        for c in ctx.find(vid, pid, |c| {
            c.iface == 2 && c.usage_page == 0xffff && c.usage == 2 && c.feature_len >= 7
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let mut reply = None;
            for attempt in 0..3 {
                if attempt > 0 {
                    d.delay(100);
                }
                let mut q = vec![0; c.feature_len];
                q[1] = 0xf7;
                if d.set_feature(&q).is_err() {
                    break;
                }
                d.delay(20);
                if let Ok(r) = d.get_feature(0)
                    && r.len() >= 7
                    && r[2..7].iter().any(|v| *v != 0)
                {
                    reply = Some(r);
                    break;
                }
            }
            let Some(r) = reply else { continue };
            let generic = c.product.is_empty()
                || c.product.contains("Receiver")
                || c.product.contains("2.4G");
            for slot in 0..2 {
                if r[4 + slot] != 0 {
                    continue;
                }
                let keyboard = slot == 0;
                let name = if vid == 0x3151 && pid == 0x402d && !keyboard {
                    "Attack Shark R3"
                } else if generic {
                    if keyboard {
                        "Wireless keyboard"
                    } else {
                        "Wireless mouse"
                    }
                } else {
                    &c.product
                };
                let mut s = DeviceStatus::new(
                    format!(
                        "rongyuan:{vid:04X}:{pid:04X}:{}",
                        if keyboard { "kb" } else { "ms" }
                    ),
                    name,
                    if keyboard {
                        DeviceKind::Keyboard
                    } else {
                        DeviceKind::Mouse
                    },
                );
                s.percent = (1..=100).contains(&r[2 + slot]).then_some(r[2 + slot]);
                ctx.out.push(s);
            }
            ctx.claim(vid, pid);
            break;
        }
    }
}

use super::*;
fn query(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    let mut q = [0; 64];
    q[..5].copy_from_slice(&[0x0e, 0xa5, cmd, 1, 1]);
    d.set_feature(&q).ok()?;
    d.delay(100);
    let r = d.get_feature(0xe).ok()?;
    (r.len() >= 6 && r[0] == 0xe && r[1] == 0xa5 && r[2] == cmd && r[4] == 1).then(|| r[5])
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let missing: Vec<_> = ctx
        .memory
        .cached
        .keys()
        .filter(|k| {
            k.starts_with("vaxee:path:")
                && !ctx
                    .colls
                    .iter()
                    .any(|c| c.path == k.trim_start_matches("vaxee:path:"))
        })
        .cloned()
        .collect();
    for key in missing {
        if let Some((_, mut s)) = ctx.memory.cached.remove(&key) {
            s.connected = false;
            s.percent = None;
            s.charging = false;
            ctx.out.push(s);
        }
    }
    for (vid, pid) in ctx.products(0x3057) {
        if ![0x1002, 0x2002, 0x1011].contains(&pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff05 && c.usage == 1 && c.feature_len == 64
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let mut battery = None;
            for _ in 0..2 {
                battery = query(&mut *d, 0xb).filter(|v| *v <= 20);
                if battery.is_some() {
                    break;
                }
            }
            let Some(b) = battery else { continue };
            let mut s = mouse(
                format!("vaxee:{}", c.path),
                match pid {
                    0x1011 => "ZYGEN NP-01S V2 Wireless",
                    0x2002 => "VAXEE 8K Wireless",
                    _ => "VAXEE wireless mouse",
                },
                pid == 0x1011,
            );
            s.percent = Some(b * 5);
            s.grace_secs = 1800;
            s.charging = query(&mut *d, 0x10).is_some_and(|v| v != 0);
            ctx.memory
                .cached
                .insert(format!("vaxee:path:{}", c.path), (ctx.now_ms, s.clone()));
            ctx.add(s, vid, pid);
            break;
        }
    }
}

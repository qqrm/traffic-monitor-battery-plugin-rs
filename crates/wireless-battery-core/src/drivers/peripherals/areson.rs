use super::*;
fn query(cmd: &mut dyn HidIo, input: &mut dyn HidIo) -> Option<(u8, bool)> {
    let mut q = [0; 17];
    q[0] = 8;
    q[1] = 4;
    q[16] = 0x49;
    for attempt in 0..2 {
        if attempt > 0 {
            cmd.delay(200);
        }
        input.flush();
        cmd.set_feature(&q).ok()?;
        let Ok(r) = input.read(1800) else { continue };
        if r.len() >= 17
            && r.iter().fold(0u8, |s, v| s.wrapping_add(*v)) == 0x55
            && r[0..3] == [9, 4, 0]
            && r[6] <= 10
        {
            return Some((r[6] * 10, r[7] != 0));
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x25a7) {
        if ![0xfa07, 0xfa08].contains(&pid) {
            continue;
        }
        'product: for c in ctx.find(vid, pid, |c| {
            c.iface == 1 && c.usage_page == 0xff02 && c.usage == 2 && c.feature_len >= 17
        }) {
            for i in ctx.find(vid, pid, |c| {
                c.iface == 1 && c.usage_page == 0xff01 && c.usage == 0 && c.in_len >= 17
            }) {
                let Ok(mut cmd) = ctx.open(&c, AccessMode::FeatureOnly) else {
                    continue;
                };
                let Ok(mut input) = ctx.open(&i, AccessMode::ReadWrite) else {
                    continue;
                };
                let Some((pct, chg)) = query(&mut *cmd, &mut *input) else {
                    continue;
                };
                let mut s = mouse(
                    format!("areson:{vid:04X}:{pid:04X}"),
                    "Redragon wireless mouse",
                    false,
                );
                s.percent = Some(pct);
                s.charging = chg;
                s.grace_secs = 1800;
                ctx.add(s, vid, pid);
                break 'product;
            }
        }
    }
}

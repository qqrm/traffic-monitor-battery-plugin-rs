use super::*;
fn telemetry(ctx: &PollContext<'_>, c: &HidCollection) -> Option<(u8, u32, bool)> {
    let mut d = ctx.open(c, AccessMode::ReadWrite).ok()?;
    d.flush();
    let mut q = [0; 65];
    q[1] = 0x4e;
    q[2] = 2;
    q[3] = 0x81;
    q[5] = 0xb0;
    d.write(&q).ok()?;
    for _ in 0..10 {
        let r = d.read(150).ok()?;
        if r.len() < 27 || r[0] != 0x4e || r[1] != 2 || r[2] != 0x97 {
            continue;
        }
        let level = u16::from_le_bytes([r[17], r[18]]);
        return (level <= 100).then_some((
            level as u8,
            u32::from(u16::from_be_bytes([r[8], r[9]])),
            r[22] & 1 != 0,
        ));
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut any = false;
    let mut result = None;
    for pid in [0x2129, 0x2101] {
        if ctx.is_claimed(0x1e71, pid) {
            continue;
        }
        let colls = ctx.find(0x1e71, pid, |c| c.usage_page == 0xffca && c.usage == 1);
        if colls.is_empty() {
            continue;
        }
        any = true;
        ctx.claim(0x1e71, pid);
        for c in colls {
            if result.is_none() {
                result = telemetry(ctx, &c);
            }
        }
    }
    if !any {
        return;
    }
    let mut s = mouse("nzxt:2101", "NZXT Lift Elite", false);
    s.grace_secs = 1800;
    if let Some((pct, mv, chg)) = result {
        s.percent = Some(pct);
        s.charging = chg;
        if (3000..=4500).contains(&mv) {
            s.millivolts = mv;
        }
    } else {
        s.asleep = true;
    }
    ctx.out.push(s);
}

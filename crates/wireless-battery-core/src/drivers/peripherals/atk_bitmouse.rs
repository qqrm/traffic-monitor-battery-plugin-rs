use super::*;
fn query(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    let mut req = [0; 64];
    req[0] = 8;
    req[2] = 0x72;
    req[3] = 2;
    req[5] = 1;
    req[6] = cmd;
    req[7] = 1;
    req[1] = req[2..].iter().fold(0u8, |s, v| s.wrapping_add(*v));
    d.flush();
    d.write(&req).ok()?;
    let r = read_match(d, 700, |r| {
        r.len() >= 8 && r[0] == 8 && r[1] == 0x72 && r[5] == cmd
    })?;
    (r[2] != 0xff).then_some(r[7])
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x373b, 0x1216) {
        return;
    }
    for c in ctx.find(0x373b, 0x1216, |c| {
        c.usage_page == 0xff05 && c.usage == 1 && c.out_len >= 64 && c.in_len >= 8
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let Some(pct) = query(&mut *d, 7).filter(|v| (1..=100).contains(v)) else {
            continue;
        };
        let mut s = mouse("atknk:1216", "ATK / VXE NK mouse", false);
        s.grace_secs = 1800;
        s.percent = Some(pct);
        s.charging = query(&mut *d, 0x0f) == Some(1);
        ctx.add(s, 0x373b, 0x1216);
        break;
    }
}

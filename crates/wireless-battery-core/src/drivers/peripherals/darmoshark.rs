use super::*;
fn query(d: &mut dyn HidIo, opcode: u8, receiver_end: Instant) -> Option<Vec<u8>> {
    let end = receiver_end.min(Instant::now() + Duration::from_millis(500));
    if Instant::now() >= end {
        return None;
    }
    d.flush();
    d.set_feature(&[0x51, opcode]).ok()?;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if let Ok(r) = d.read(left.as_millis().clamp(1, 20) as u32)
            && r.starts_with(&[0x54, 0xe4, 2])
        {
            return None;
        }
        if Instant::now() >= end {
            return None;
        }
        if let Ok(r) = d.get_feature(0x51)
            && r.len() >= 12
            && r[0] == 0x51
            && r[1] == opcode
            && Instant::now() < end
        {
            return Some(r);
        }
    }
    None
}
fn battery(d: &mut dyn HidIo, end: Instant) -> Option<u8> {
    let r = query(d, 3, end)?;
    if r[3..5] != [0x8a, 0x24] || r[5..7] != [0x12, 0xff] || r[7] == 0 {
        return None;
    }
    let r = query(d, 6, end)?;
    (r[2] == 1 && r[4..6] == [0x8a, 0x24] && r[6..8] == [0x12, 0xff] && r[11] <= 100)
        .then_some(r[11])
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x248a, 0xff30) {
        return;
    }
    for c in ctx.find(0x248a, 0xff30, |c| {
        c.iface == 1
            && c.usage_page == 0x8c
            && c.usage == 1
            && c.in_len == 33
            && c.out_len == 33
            && c.feature_len == 1001
    }) {
        let end = Instant::now() + Duration::from_millis(1000);
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        let pct = battery(
            &mut *d,
            end.min(Instant::now() + Duration::from_millis(300)),
        )
        .or_else(|| battery(&mut *d, end));
        if let Some(pct) = pct {
            let mut s = mouse(format!("darmoshark:{}", c.path), "Darmoshark M3", false);
            s.percent = Some(pct);
            ctx.add(s, 0x248a, 0xff30);
            return;
        }
    }
}

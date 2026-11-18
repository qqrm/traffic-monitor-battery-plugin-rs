use super::*;
fn percent(mv: u32) -> u8 {
    [
        (4200, 100),
        (4100, 90),
        (4000, 80),
        (3900, 70),
        (3800, 60),
        (3700, 50),
        (3500, 40),
        (3400, 30),
        (3200, 20),
    ]
    .into_iter()
    .find(|(v, _)| mv >= *v)
    .map_or(10, |(_, p)| p)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x248a, 0xfa02) {
        return;
    }
    for c in ctx.find(0x248a, 0xfa02, |c| {
        c.iface == 0 && c.usage_page == 1 && c.usage == 0 && c.in_len == 33 && c.out_len == 33
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        if d.write(&[5, 0x24, 0xfa, 0x48]).is_err() {
            continue;
        }
        let Some(r) = read_match(&mut *d, 500, |r| {
            r.len() >= 7 && r[0] == 5 && r[2] == 0xfa && r[3] == 0x48
        }) else {
            continue;
        };
        let mut s = mouse("niceboy:FA02", "Niceboy MW400", false);
        s.grace_secs = 1800;
        if r[4] | r[5] | r[6] == 0 {
            s.asleep = true;
        } else {
            s.millivolts = u32::from(u16::from_le_bytes([r[4], r[5]])) * 990 / 240;
            s.percent = Some(percent(s.millivolts));
            s.charging = r[6] != 0;
        }
        ctx.add(s, 0x248a, 0xfa02);
        break;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_voltage() {
        assert_eq!(u32::from(0x03eau16) * 990 / 240, 4133);
        assert_eq!(percent(4133), 90);
        assert_eq!(percent(4199), 90);
        assert_eq!(percent(4200), 100);
        assert_eq!(percent(3199), 10);
    }
}

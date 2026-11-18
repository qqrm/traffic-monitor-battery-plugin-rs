use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut found = false;
    for pid in [0x418c, 0x4245] {
        if ctx.is_claimed(0x3837, pid) {
            continue;
        }
        for c in ctx.find(0x3837, pid, |c| {
            c.usage_page == 0xff01 && c.usage == 0x10 && c.out_len >= 65 && c.in_len >= 65
        }) {
            if found {
                ctx.claim(0x3837, pid);
                break;
            }
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[0, 0x55, 0x30, 0xa5, 0xb, 0x2e, 1, 1, 1, 0, 0])
                .is_err()
            {
                continue;
            }
            let Some(r) = read_match(&mut *d, 1000, |r| {
                r.len() >= 10 && r[0] == 0xaa && r[1] == 0x30
            }) else {
                continue;
            };
            if !(1..=100).contains(&r[8]) {
                continue;
            }
            let mut s = mouse(
                "mchose:g3v2",
                if c.product.is_empty() {
                    "MCHOSE G3 V2"
                } else {
                    &c.product
                },
                pid == 0x418c,
            );
            s.percent = Some(r[8]);
            s.charging = r[9] == 1;
            s.grace_secs = 1800;
            ctx.add(s, 0x3837, pid);
            found = true;
            break;
        }
    }
}

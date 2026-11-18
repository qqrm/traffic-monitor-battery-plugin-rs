use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x2e3c) {
        if ![0xa5, 0xa6, 0xe5, 0xe6].contains(&pid) {
            continue;
        }
        let cable = [0xa5, 0xe5].contains(&pid);
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == (if cable { 0xfff2 } else { 0xff00 })
                && c.usage == 1
                && c.out_len == 65
                && c.in_len == 65
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let mut answered = false;
            let mut status = None;
            for attempt in 0..3 {
                if attempt > 0 {
                    d.delay(100);
                }
                d.flush();
                if d.write(&[0, 1, 1, 2, 1]).is_err() {
                    break;
                }
                let Some(r) = read_match_min(&mut *d, 600, 11, |r| {
                    r[0] & 0x1f == 1 && r[1] & 0xf == 1 && r[2] == 2
                }) else {
                    continue;
                };
                answered = true;
                if r[3] & 0x10 == 0 {
                    continue;
                }
                let pct = u16::from_le_bytes([r[6], r[7]]);
                if pct > 100 {
                    continue;
                }
                status = Some((
                    pct as u8,
                    u32::from(u16::from_le_bytes([r[4], r[5]])),
                    r[10] != 0,
                ));
                break;
            }
            if !answered {
                continue;
            }
            let mut s = mouse(format!("rk:{vid:04X}:{pid:04X}"), "RK MG6 Pro", cable);
            if let Some((pct, mv, plugged)) = status {
                s.percent = Some(pct);
                if (3000..=4500).contains(&mv) {
                    s.millivolts = mv;
                }
                s.charging = plugged || cable;
            } else {
                s.asleep = true;
            }
            ctx.add(s, vid, pid);
            break;
        }
    }
}

use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x2516) {
        if ![0x1b7, 0x169, 0x167].contains(&pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| c.iface == 3 && c.usage_page == 0xff0a) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[0, 0x46, 0x81, 0]).is_err() {
                continue;
            }
            let Some(r) = read_match_min(&mut *d, 500, 13, |r| r[0] == 0x47 && r[1] == 0x81) else {
                continue;
            };
            let name = if pid == 0x169 || (pid == 0x1b7 && r[2] == 0x50) {
                "Cooler Master MM712"
            } else if pid == 0x167 || (pid == 0x1b7 && r[2] == 0x70) {
                "Cooler Master MM731"
            } else {
                "Cooler Master wireless mouse"
            };
            let mut s = mouse(format!("coolermaster:{pid:04X}"), name, r[12] == 0);
            s.percent = (1..=100).contains(&r[10]).then_some(r[10]);
            s.charging = r[11] != 0;
            s.grace_secs = 1800;
            let mut duplicate = false;
            for old in &mut ctx.out {
                if old.name == s.name {
                    duplicate = true;
                    old.charging |= s.charging;
                }
            }
            if duplicate {
                ctx.claim(vid, pid);
            } else {
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
}

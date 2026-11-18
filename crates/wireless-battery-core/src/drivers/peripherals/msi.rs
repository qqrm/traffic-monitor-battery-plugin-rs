use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x0db0, 0x9e22) {
        return;
    }
    for (pid, cable, passive, page, usage, name) in [
        (
            0x9e22,
            false,
            false,
            0xff0d,
            0xb0,
            "MSI VERSA 300 ELITE WIRELESS",
        ),
        (
            0xd3c,
            false,
            false,
            0xff00,
            1,
            "MSI Clutch GM31 Lightweight Wireless",
        ),
        (
            0xd3b,
            true,
            false,
            0xff00,
            1,
            "MSI Clutch GM31 Lightweight Wireless",
        ),
        (
            0xd4c,
            false,
            true,
            0xff10,
            6,
            "MSI Clutch GM41 Lightweight Wireless",
        ),
        (
            0xd4b,
            true,
            true,
            0xff10,
            6,
            "MSI Clutch GM41 Lightweight Wireless",
        ),
    ] {
        if ctx.is_claimed(0xdb0, pid) {
            continue;
        }
        let Some(c) = ctx
            .find(0xdb0, pid, |c| {
                c.iface == 1
                    && c.usage_page == page
                    && c.usage == usage
                    && if passive {
                        c.in_len >= 7
                    } else {
                        c.out_len >= 65 && c.in_len >= 65
                    }
            })
            .into_iter()
            .next()
        else {
            continue;
        };
        let Ok(mut d) = ctx.open(
            &c,
            if passive {
                AccessMode::ReadOnly
            } else {
                AccessMode::ReadWrite
            },
        ) else {
            continue;
        };
        let mut s = mouse(format!("msi:{pid:04X}"), name, cable);
        let (pct, chg) = if passive {
            let Some(r) = read_match(&mut *d, 2000, |r| r.len() >= 7 && r[0] == 0xa0 && r[2] == 7)
            else {
                continue;
            };
            s.detail = format!("approximate (raw 0x{:02X}, flags 0x{:02X})", r[1], r[3]);
            (clamp100((i32::from(r[1]) * 51 + 1810) / 100), false)
        } else {
            d.flush();
            if d.write(&[0, 0xf, 0x20]).is_err() {
                continue;
            }
            let Some(r) = read_match(&mut *d, 1000, |r| {
                r.len() >= 15 && r[0] == 0xf && r[1] == 0x20
            }) else {
                continue;
            };
            let pct = r[14] & 0x7f;
            if pct > 100 {
                continue;
            }
            (pct, r[14] & 0x80 != 0)
        };
        if pct == 0 && !chg {
            s.asleep = true;
        } else {
            s.percent = Some(pct);
            s.charging = chg;
        }
        s.grace_secs = 1800;
        ctx.add(s, 0xdb0, pid);
    }
}

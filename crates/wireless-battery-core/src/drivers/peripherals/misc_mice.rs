use super::*;
mod pixart;
mod xenta;
pub use xenta::dump_xenta_frames;
fn motospeed(ctx: &mut PollContext<'_>) {
    for pid in [0xffe0, 0xfff2, 0xfff1] {
        if ctx.is_claimed(0xbda, pid) {
            continue;
        }
        for c in ctx.find(0xbda, pid, |c| c.iface == 4 && c.out_len >= 21) {
            let mut s = mouse(
                format!("motospeed:{pid:04X}"),
                "Motospeed X6",
                pid == 0xfff1,
            );
            if pid == 0xfff1 {
                s.charging = true;
                ctx.add(s, 0xbda, pid);
                break;
            }
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            if d.write(&[0xb5, 6]).is_err() {
                continue;
            }
            let Some(r) = read_match(&mut *d, 1500, |r| r.len() > 20 && r[0] == 0xb4) else {
                continue;
            };
            s.charging = r[20] >= 128;
            s.percent = Some(clamp100(i32::from(r[20] & 0x7f)));
            ctx.add(s, 0xbda, pid);
            break;
        }
    }
}
fn ajazz(ctx: &mut PollContext<'_>) {
    for vid in [0x249a, 0x248a] {
        for (_, pid) in ctx.products(vid) {
            for c in ctx.find(vid, pid, |c| {
                c.iface == 2 && c.out_len == 33 && c.in_len == 33
            }) {
                let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                    continue;
                };
                d.flush();
                if d.write(&[0, 0x10]).is_err() {
                    continue;
                }
                let Some(r) = read_match(&mut *d, 1500, |r| {
                    r.len() >= 32
                        && r[0] == 0x10
                        && r[1] == 0
                        && r[4..31].iter().fold(0u8, |s, v| s.wrapping_add(*v)) == r[31]
                }) else {
                    continue;
                };
                if r[13] > 100 {
                    continue;
                }
                let model = &r[4..8];
                let name = if model.iter().all(|v| (0x20..0x7f).contains(v)) && model[0] == b'M' {
                    format!("Ajazz AJ{}", String::from_utf8_lossy(&model[1..]))
                } else {
                    "Ajazz mouse".into()
                };
                let mut s = mouse(format!("ajazz:{vid:04X}:{pid:04X}"), name, vid == 0x248a);
                s.connected = vid != 0x249a || r[14] != 0;
                s.charging = r[12] != 0;
                s.percent = s.connected.then_some(r[13]);
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}
fn aj_series(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x3151) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xffff && c.usage == 2 && c.feature_len >= 65
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let mut q = vec![0; c.feature_len];
            q[1] = 0xf7;
            if d.set_feature(&q).is_err() {
                continue;
            }
            d.delay(30);
            let Ok(r) = d.get_feature(5) else { continue };
            if r.len() < 4 || r[..3] != [5, 0, 0] || r[3] > 100 {
                continue;
            }
            let mut s = mouse(
                format!("ajazzaj:{vid:04X}:{pid:04X}"),
                if c.product.is_empty() {
                    "AJAZZ mouse"
                } else {
                    &c.product
                },
                false,
            );
            s.connected = r[3] > 0;
            s.percent = s.connected.then_some(r[3]);
            ctx.add(s, vid, pid);
            break;
        }
    }
}
fn aj139(ctx: &mut PollContext<'_>) {
    for vid in [0xa8a5, 0xa8a4] {
        let pid = 0x2255;
        if ctx.is_claimed(vid, pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff01 && c.usage == 0x10 && c.out_len >= 65 && c.in_len >= 65
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            d.flush();
            let mut result = None;
            for (q, wait) in [
                (&[0, 0x55, 0x30, 0xa5, 0x2e, 0x2e][..], 700),
                (&[0, 0x55, 0x30, 0xa5, 0xb, 0x2e, 1, 1][..], 800),
            ] {
                if d.write(q).is_ok() {
                    result = read_match(&mut *d, wait, |r| {
                        r.len() > 9 && r[0] == 0xaa && r[1] == 0x30
                    });
                    if result.is_some() {
                        break;
                    }
                }
            }
            let Some(r) = result else { continue };
            if r[8] > 100 {
                continue;
            }
            let cable = vid == 0xa8a4;
            let mut s = mouse(
                format!("ajazz139:{vid:04X}:{pid:04X}"),
                "AJAZZ wireless mouse",
                cable,
            );
            s.charging = r[9] != 0;
            s.connected = cable || r[8] > 0;
            s.percent = s.connected.then_some(r[8]);
            ctx.add(s, vid, pid);
            break;
        }
    }
}
fn delux(ctx: &mut PollContext<'_>) {
    for pid in [0x5b2e, 0x5b2f] {
        if ctx.is_claimed(0x248a, pid) {
            continue;
        }
        for c in ctx.find(0x248a, pid, |c| {
            c.usage_page == 0xff00 && c.usage == 1 && c.feature_len >= 33
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let receiver = pid == 0x5b2f;
            let seq = ctx.memory.numbers.entry("delux:seq".into()).or_default();
            *seq = (*seq + 1) & 255;
            let mut q = vec![0; c.feature_len];
            q[0] = 0xc;
            q[1] = 1;
            q[2] = 0x20;
            q[4] = *seq as u8;
            if d.set_feature(&q).is_err() {
                continue;
            }
            d.delay(20);
            let Ok(mut r) = d.get_feature(0xc) else {
                continue;
            };
            if r.len() < 20 || r[0] != 0xc || r[2] != 0x20 {
                continue;
            }
            if receiver && r[6] == 0 {
                *seq = (*seq + 1) & 255;
                q[4] = *seq as u8;
                if d.set_feature(&q).is_ok() {
                    d.delay(20);
                    if let Ok(r2) = d.get_feature(0xc)
                        && r2.len() >= 20
                        && r2[0] == 0xc
                        && r2[2] == 0x20
                    {
                        r = r2;
                    }
                }
            }
            let pct = r[18];
            if pct > 100 {
                continue;
            }
            let mut s = mouse("delux:m800", "Delux M800 Pro", !receiver);
            s.connected = r[6] != 0 || pct > 0;
            match r[19] {
                2 => {
                    s.percent = Some(100);
                    s.charging = true;
                }
                1 => {
                    s.charging = true;
                    if s.connected && pct > 0 {
                        s.percent = Some(pct);
                    }
                }
                _ => {
                    if s.connected && pct > 0 {
                        s.percent = Some(pct);
                    }
                }
            }
            if !receiver && s.connected {
                ctx.claim(0x248a, 0x5b2f);
            }
            ctx.add(s, 0x248a, pid);
            break;
        }
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    motospeed(ctx);
    xenta::poll(ctx);
    delux(ctx);
    ajazz(ctx);
    aj_series(ctx);
    aj139(ctx);
    pixart::wraith(ctx);
    pixart::incott(ctx);
}

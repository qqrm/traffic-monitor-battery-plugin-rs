use super::*;
fn query(d: &mut dyn HidIo, cmd: u8, sub: u8) -> Option<Vec<u8>> {
    let mut q = [0; 65];
    q[1] = cmd;
    q[3] = 0x81;
    q[4] = sub;
    q[64] = 0xa1u8.wrapping_sub(q[1..64].iter().fold(0u8, |s, v| s.wrapping_add(*v)));
    d.flush();
    d.write(&q).ok()?;
    read_match_min(d, 600, 13, |r| r[0] == cmd && r[3] == sub)
}
fn raw(d: &mut dyn HidIo, cmd: &[u8]) -> Option<Vec<u8>> {
    let mut q = [0; 33];
    q[1..1 + cmd.len()].copy_from_slice(cmd);
    d.flush();
    d.write(&q).ok()?;
    read_match(d, 600, |r| r.len() >= cmd.len() + 2 && r.starts_with(cmd))
}
fn nape(ctx: &mut PollContext<'_>) {
    for pid in [0xd026, 0x0440] {
        for c in ctx.find(0x3434, pid, |c| {
            c.usage_page == 0xff60 && c.usage == 0x61 && c.out_len == 33
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            if pid == 0xd026 {
                let Some(r) = raw(&mut *d, &[0xb2]).filter(|r| r.len() >= 17) else {
                    continue;
                };
                let mut connected = false;
                for off in [2, 7, 12] {
                    if u16::from_be_bytes([r[off + 2], r[off + 3]]) == 0x4004 {
                        connected = r[off + 4] == 1;
                    }
                }
                if !connected {
                    continue;
                }
            }
            let Some(r) = raw(&mut *d, &[0xa7, 0x31]).filter(|r| r[2] <= 100) else {
                continue;
            };
            let mut s = mouse("keychron:nape", "Keychron Nape Pro", pid == 0x440);
            s.percent = Some(r[2]);
            s.charging = r[3] != 0;
            ctx.add(s, 0x3434, pid);
            return;
        }
    }
}
fn legacy_name(pid: u16) -> &'static str {
    match pid {
        0xd032 | 0xd033 => "Keychron M3",
        0xd035 => "Keychron M1",
        0xd036 | 0xd03e => "Keychron M3 mini",
        0xd03b => "Keychron M2",
        0xd03d => "Keychron M2 mini",
        0xd03f => "Keychron M6",
        0xd044 => "Keychron M7",
        _ => "Keychron mouse",
    }
}
fn legacy(ctx: &mut PollContext<'_>) {
    for pid in [0xd030, 0xd031] {
        for c in ctx.find(0x3434, pid, |c| c.usage_page == 0x8c && c.feature_len >= 16) {
            let Ok(mut d) = ctx
                .open(&c, AccessMode::ReadWrite)
                .or_else(|_| ctx.open(&c, AccessMode::FeatureOnly))
            else {
                continue;
            };
            if d.set_feature(&[0x51, 6]).is_err() {
                continue;
            }
            let mut result = None;
            for _ in 0..5 {
                d.delay(40);
                if let Ok(r) = d.get_feature(0x51)
                    && r.len() >= 13
                    && r[0] == 0x51
                    && r[1] == 6
                {
                    result = Some(r);
                    break;
                }
            }
            let Some(r) = result else { continue };
            if r[2] != 1 || r[4..6] != [0x34, 0x34] || r[11] > 100 {
                continue;
            }
            let mpid = u16::from_le_bytes([r[6], r[7]]);
            let mut s = mouse(format!("keychron:{mpid:04X}"), legacy_name(mpid), false);
            s.percent = Some(r[11]);
            s.charging = r[12] == 1;
            ctx.add(s, 0x3434, pid);
            break;
        }
    }
}
fn clean(n: &str) -> &str {
    if n.is_empty() || n.contains("Link") || n.contains("Receiver") {
        "Keychron mouse"
    } else {
        n
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    nape(ctx);
    legacy(ctx);
    for (vid, pid) in ctx.products(0x3434) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page >= 0xff00 && c.out_len == 65 && c.in_len == 65
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let r1 = query(&mut *d, 1, 1);
            let tag = r1.as_ref().map_or(0, |r| u16::from_le_bytes([r[6], r[7]]));
            let mut s = mouse(format!("keychron:{pid:04X}"), clean(&c.product), false);
            if r1.is_some()
                && c.usage_page == 0xff0a
                && c.usage == 1
                && ![0x3434, 0x362d].contains(&tag)
            {
                let Some(r) = query(&mut *d, 0x41, 1).filter(|r| (1..=100).contains(&r[6])) else {
                    continue;
                };
                if let Some(st) = query(&mut *d, 0x40, 0) {
                    let n = match u16::from_le_bytes([st[4], st[5]]) {
                        0x620 | 0x622 => Some("Keychron M3 mini 4K"),
                        0x621 => Some("Keychron M4 4K"),
                        0x624 => Some("Keychron M6 4K"),
                        0x7a0 => Some("Keychron M3 4K"),
                        _ => None,
                    };
                    if let Some(n) = n {
                        s.name = n.into();
                    }
                }
                s.percent = Some(r[6]);
                s.charging = r[5] != 0;
                ctx.add(s, vid, pid);
                break;
            }
            if let Some(r) = r1.as_ref().filter(|r| tag == 0x3434 && r[11] <= 100) {
                s.percent = Some(r[11]);
                s.charging = r[10] != 0;
            } else if let Some(r) = query(&mut *d, 0x41, 1).filter(|r| r[10] <= 3 && r[11] <= 100) {
                s.percent = Some(r[11]);
                s.charging = r[10] == 1;
            } else if let Some(r) = r1
                .as_ref()
                .filter(|r| r[10] <= 3 && (1..=100).contains(&r[11]) && (1..=8).contains(&r[5]))
            {
                s.percent = Some(r[11]);
                s.charging = r[10] == 1;
                s.via = "USB cable".into();
            }
            if s.percent.is_none() {
                continue;
            }
            ctx.add(s, vid, pid);
            break;
        }
    }
}

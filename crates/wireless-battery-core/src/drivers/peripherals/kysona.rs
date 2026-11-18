use super::*;
fn vxe(vid: u16, pid: u16) -> bool {
    vid == 0x3554 && [0xf58a, 0xf58c, 0xf58e, 0xf58f, 0xf505, 0xf506].contains(&pid)
}
fn name(mut n: String, vid: u16, pid: u16) -> String {
    if vid == 0x33e4 {
        return super::glorious::gwolves_name(pid).into();
    }
    if vid == 0x3554 && [0xf55d, 0xf5d5, 0xf55e].contains(&pid) {
        return "Redragon wireless mouse".into();
    }
    if vxe(vid, pid) {
        return "VXE Dragonfly R1".into();
    }
    for suffix in [" Dongle", " Receiver", " 2.4G", " Wireless Receiver"] {
        if let Some(clean) = n.strip_suffix(suffix).filter(|s| !s.is_empty()) {
            n = clean.to_string();
        }
    }
    if vid == 0x3770 {
        return "Hitscan Hyperlight".into();
    }
    if vid == 0x35bb {
        return "HECATE mouse".into();
    }
    if n.is_empty() {
        n = if vid == 0x373b {
            "ATK wireless mouse"
        } else {
            "Wireless mouse"
        }
        .into();
    }
    n
}
fn cable(vid: u16, pid: u16) -> bool {
    (vid == 0x33e4 && super::glorious::gwolves_cable(pid))
        || (vid == 0x35bb && [0xd3fa, 0xd3fc, 0xd3fd].contains(&pid))
        || (vid == 0x3554 && [0xf55e, 0xf58c, 0xf58f, 0xf506].contains(&pid))
}
fn query(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    let mut q = [0; 17];
    q[0] = 8;
    q[1] = cmd;
    q[16] = checksum55(&q[..16]);
    d.flush();
    d.write(&q).ok()?;
    read_match_min(d, 500, 17, |r| {
        r.len() >= 17 && r[0] == 8 && r[1] == cmd && r[16] == checksum55(&r[..16])
    })
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut seen = Vec::new();
    for vid in [0x3554, 0x373b, 0x3770, 0x33e4, 0x3710, 0x35bb] {
        for (_, pid) in ctx.products(vid) {
            if vid == 0x373b && [0x11ca, 0x11cb, 0x1203, 0x1204].contains(&pid) {
                continue;
            }
            let mut colls = ctx.find(vid, pid, |c| {
                (c.out_len == 17 && c.in_len == 17)
                    || (c.usage_page >= 0xff00 && c.out_len >= 17 && c.in_len >= 17)
            });
            colls.sort_by_key(|c| !(c.usage_page == 0xff02 && c.usage == 2));
            for c in colls {
                let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                    continue;
                };
                let mut s = DeviceStatus::default();
                let mut answered = false;
                if let Some(r) = query(&mut *d, 3) {
                    answered = true;
                    s.connected = r[6] != 0;
                }
                if !answered || s.connected {
                    if let Some(r) = query(&mut *d, 4) {
                        answered = true;
                        s.connected = true;
                        s.percent = (r[6] <= 100).then_some(r[6]);
                        s.charging = r[7] != 0;
                        s.millivolts = u32::from(u16::from_be_bytes([r[8], r[9]]));
                    } else if answered && s.connected {
                        s.asleep = true;
                    }
                }
                if !answered {
                    continue;
                }
                if !s.connected {
                    ctx.claim(vid, pid);
                    break;
                }
                s.key = format!("kysona:{vid:04X}:{pid:04X}");
                s.name = name(c.product.clone(), vid, pid);
                s.kind = crate::hid::kind_from_collections(&ctx.colls, vid, pid);
                if s.kind == DeviceKind::Other {
                    s.kind = DeviceKind::Mouse;
                }
                s.via = if cable(vid, pid) {
                    "USB cable"
                } else {
                    "2.4 GHz receiver"
                }
                .into();
                s.grace_secs = 1800;
                if seen.contains(&s.name) {
                    ctx.claim(vid, pid);
                    for old in &mut ctx.out {
                        if old.name == s.name && s.charging {
                            old.charging = true;
                        }
                    }
                } else {
                    seen.push(s.name.clone());
                    ctx.add(s, vid, pid);
                }
                break;
            }
        }
    }
}

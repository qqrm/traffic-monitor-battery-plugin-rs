use super::*;
pub(super) fn gwolves_name(pid: u16) -> &'static str {
    match pid {
        0x3808 | 0x3817 => "G-Wolves HTM Plus",
        0x6808 | 0x6817 => "G-Wolves HSK Pro 2.0",
        0x5608 | 0x5617 | 0x5618 | 0x5619 => "G-Wolves HTXU",
        0x3608 | 0x3617 | 0x3619 => "G-Wolves Fenrir Pro",
        0x3908 | 0x3917 => "G-Wolves VUK",
        0x7904 | 0x7913 => "G-Wolves HT-S2",
        0x3708 | 0x3717 => "G-Wolves Fenrir Max",
        0x5308 | 0x5317 => "G-Wolves HTS Ultra",
        0x7704 | 0x7713 => "G-Wolves HTR",
        0x3508 | 0x3517 => "G-Wolves Fenrir",
        0x7908 | 0x7917 => "G-Wolves HT-S2 Pro",
        0x5808 | 0x5817 => "G-Wolves HSK Pro",
        0x2708 | 0x2717 | 0x2719 => "G-Wolves HTX Mini",
        0x5408 | 0x5417 | 0x5418 | 0x5419 => "G-Wolves HTS Plus",
        0x5708 | 0x5717 => "G-Wolves HTX",
        0x5908 | 0x5917 => "G-Wolves HSK Plus",
        0x7204 | 0x7203 => "G-Wolves HSK Lite",
        0x7708 | 0x7717 => "G-Wolves HTR Pro",
        0x5804 | 0x5803 => "G-Wolves HSK Pro ACE",
        0x5404 | 0x5403 => "G-Wolves HTS Plus ACE",
        0x5704 | 0x5703 => "G-Wolves HTX ACE",
        0x5904 | 0x5903 => "G-Wolves HSK Plus ACE",
        0x4718 | 0x4719 => "G-Wolves Lycan",
        0x4219 => "G-Wolves WARG",
        0x5219 => "G-Wolves HTS Plus Pro",
        0x3519 => "G-Wolves Fenrir Asym",
        0x2619 => "G-Wolves HTX Mini Asym",
        0x1619 => "G-Wolves Fenrir Max Asym",
        0x2119 => "G-Wolves VUK Mini",
        _ => "G-Wolves wireless mouse",
    }
}
pub(super) fn gwolves_cable(pid: u16) -> bool {
    [
        0x1619, 0x2119, 0x2619, 0x2708, 0x2719, 0x3508, 0x3519, 0x3608, 0x3619, 0x3708, 0x3808,
        0x3908, 0x4219, 0x4718, 0x4719, 0x5219, 0x5308, 0x5404, 0x5408, 0x5418, 0x5419, 0x5608,
        0x5618, 0x5619, 0x5704, 0x5708, 0x5804, 0x5808, 0x5904, 0x5908, 0x6808, 0x7204, 0x7704,
        0x7708, 0x7904, 0x7908,
    ]
    .contains(&pid)
}
fn glorious_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2022 | 0x2011 => Some("Glorious Model O Wireless"),
        0x2023 | 0x2012 => Some("Glorious Model D Wireless"),
        0x2024 | 0x2013 => Some("Glorious Model O- Wireless"),
        0x2025 | 0x2014 => Some("Glorious Model D- Wireless"),
        0x2033 => Some("Glorious Model O 2 Wireless"),
        0x2034 | 0x2036 | 0x201a => Some("Glorious Model D 2 PRO"),
        _ => None,
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, prefix, delay_ms) in [
        (0x258a, "glorious", 50),
        (0x3770, "hitscan", 200),
        (0x33e4, "gwolves", 100),
        (0x36a7, "wlmouse", 100),
    ] {
        for (_, pid) in ctx.products(vid) {
            for c in ctx.find(vid, pid, |c| {
                c.feature_len == 65
                    && (vid != 0x36a7
                        || (c.pid == 0xa874 && c.usage_page == 0xffff && c.usage == 0))
            }) {
                let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                    continue;
                };
                let mut reply = None;
                for attempt in 0..2 {
                    let mut q = [0; 65];
                    q[3] = 2;
                    q[4] = 2;
                    q[6] = 0x83;
                    if d.set_feature(&q).is_err() {
                        break;
                    }
                    d.delay(delay_ms);
                    let Ok(r) = d.get_feature(0) else { break };
                    if r.len() < 9 || r[6] != 0x83 || r[1] & 0xf0 != 0xa0 {
                        break;
                    }
                    if r[1] == 0xa0 && attempt == 0 {
                        d.delay(400);
                        continue;
                    }
                    reply = Some(r);
                    break;
                }
                let Some(r) = reply else { continue };
                let known = match vid {
                    0x258a => glorious_name(pid),
                    0x3770 => Some(match pid {
                        0x136 => "Hitscan Hyperlight X",
                        0x194 => "Hitscan Hyperlight N",
                        _ => "Hitscan Hyperlight",
                    }),
                    0x33e4 => Some(gwolves_name(pid)),
                    _ => Some("WLMouse YING"),
                };
                let cable = match vid {
                    0x258a => [0x2011, 0x2012, 0x2013, 0x2014, 0x201a].contains(&pid),
                    0x3770 => [0x136, 0x194].contains(&pid),
                    0x33e4 => gwolves_cable(pid),
                    _ => false,
                };
                let mut s = mouse(
                    format!("{prefix}:{pid:04X}"),
                    known.unwrap_or_else(|| {
                        if c.product.is_empty() {
                            "Wireless device"
                        } else {
                            &c.product
                        }
                    }),
                    cable,
                );
                if known.is_none() {
                    s.kind = crate::hid::guess_kind(&s.name);
                    if s.kind == DeviceKind::Other {
                        s.kind = if ctx
                            .colls
                            .iter()
                            .filter(|c| {
                                c.vid == vid && c.pid == pid && c.usage_page == 1 && c.usage == 6
                            })
                            .count()
                            >= 2
                        {
                            DeviceKind::Keyboard
                        } else {
                            crate::hid::kind_from_collections(&ctx.colls, vid, pid)
                        };
                    }
                }
                s.charging = cable || r[7] == 1;
                if r[1] == 0xa1 && r[8] <= 100 {
                    s.percent = Some(r[8].max(1));
                } else {
                    s.asleep = true;
                }
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}

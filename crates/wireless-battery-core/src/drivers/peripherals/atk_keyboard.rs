use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    for pid in [0x5055, 0x5088] {
        if ctx.is_claimed(0x320f, pid) {
            continue;
        }
        let cable = pid == 0x5055;
        for c in ctx.find(0x320f, pid, |c| c.usage_page == 0xff1c && c.usage == 0x92) {
            if !c
                .product
                .trim_end_matches(' ')
                .eq_ignore_ascii_case(if cable {
                    "ATK V75X"
                } else {
                    "ATK V75X 2.4G Dongle"
                })
            {
                continue;
            }
            let key = "atk_keyboard:5088";
            let mut s = DeviceStatus::new(key, "ATK V75X", DeviceKind::Keyboard);
            if cable {
                s.via = "USB cable".into();
            }
            s.grace_secs = 1800;
            let ask = cable
                || ctx
                    .memory
                    .numbers
                    .get(key)
                    .is_none_or(|last| ctx.now_ms.saturating_sub(*last) >= 600_000);
            if ask {
                ctx.memory.numbers.insert(key.into(), ctx.now_ms);
                let seq = ctx
                    .memory
                    .numbers
                    .entry("atk_keyboard:seq".into())
                    .or_default();
                *seq = *seq % 65535 + 1;
                let seq = *seq as u16;
                if let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) {
                    d.flush();
                    let mut req = [0; 32];
                    req[0] = 4;
                    req[1..3].copy_from_slice(&seq.to_le_bytes());
                    req[3] = 0x1a;
                    if d.write(&req).is_ok()
                        && let Some(r) = read_match(&mut *d, 1000, |r| {
                            r.len() >= 10
                                && r[0] == 4
                                && r[1..3] == seq.to_le_bytes()
                                && r[3] == 0x1a
                                && r[5] == 0
                                && r[6] == 0
                        })
                        && r[8] <= 100
                        && r[9] <= 2
                    {
                        s.percent = Some(r[8]);
                        s.charging = r[9] != 0;
                        ctx.memory
                            .cached
                            .insert(key.into(), (ctx.now_ms, s.clone()));
                    }
                }
                s.asleep = s.percent.is_none();
            } else if let Some((_, old)) = ctx.memory.cached.get(key) {
                s.percent = old.percent;
                s.charging = old.charging;
                s.asleep = s.percent.is_none();
            } else {
                s.asleep = true;
            }
            ctx.add(s, 0x320f, pid);
            if cable {
                ctx.claim(0x320f, 0x5088);
            }
            return;
        }
    }
}

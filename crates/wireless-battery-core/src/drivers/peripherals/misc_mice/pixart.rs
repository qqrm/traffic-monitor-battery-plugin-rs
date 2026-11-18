use super::*;
fn button(d: &mut dyn HidIo, b: u8) -> bool {
    if d.set_feature(&[9, 0x86, b]).is_err() {
        return false;
    }
    for ms in [150, 20] {
        d.delay(ms);
        let Ok(r) = d.get_feature(9) else { return true };
        if r.len() >= 4 && r[1] == 0x86 {
            break;
        }
    }
    true
}
fn listen(ins: &mut [Box<dyn HidIo>], ms: u64) -> Option<u8> {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        for d in ins.iter_mut() {
            if let Ok(r) = d.read(50)
                && r.len() >= 2
                && r[0] == 9
                && r[1] & 0x7f <= 100
            {
                return Some(r[1]);
            }
        }
    }
    None
}
pub(super) fn wraith(ctx: &mut PollContext<'_>) {
    for pid in [0x522c, 0x622c] {
        if ctx.is_claimed(0x093a, pid) {
            continue;
        }
        let key = format!("wraith:model:{pid:04X}");
        let mut model = ctx.memory.numbers.get(&key).copied().unwrap_or(0) as u8;
        let mut colls = ctx.find(0x093a, pid, |c| {
            c.usage_page == 0xff05 && c.feature_len >= 9
        });
        if colls.is_empty() {
            continue;
        }
        colls.reverse();
        let mut handle = None;
        let mut reply = None;
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            if d.set_feature(&[9, 0x8f]).is_err() {
                continue;
            }
            for _ in 0..10 {
                d.delay(50);
                let Ok(r) = d.get_feature(9) else { break };
                if r.len() >= 4 && r[0] == 9 && r[1] == 0x8f {
                    reply = Some(if [18, 20].contains(&r[3]) { r[3] } else { 0 });
                    break;
                }
            }
            if reply.is_some() {
                handle = Some(d);
                break;
            }
        }
        if reply == Some(0) {
            ctx.memory.numbers.remove(&key);
            continue;
        }
        if let Some(r) = reply {
            model = r;
            ctx.memory.numbers.insert(key, model.into());
        }
        if model == 0 {
            continue;
        }
        let cable = pid == 0x622c;
        let mut s = mouse(
            format!("wraithw1:{pid:04X}"),
            if model == 20 {
                "Wraith W1 Freestyle"
            } else {
                "Wraith W1"
            },
            cable,
        );
        if !cable {
            s.grace_secs = 1800;
        }
        s.connected = false;
        if let Some(mut d) = handle {
            let mut ins = Vec::new();
            for c in ctx.find(0x093a, pid, |c| c.usage_page == 0xff05 && c.in_len >= 2) {
                if let Ok(mut input) = ctx.open(&c, AccessMode::ReadOnly) {
                    input.flush();
                    ins.push(input);
                }
            }
            let mut got = None;
            if !ins.is_empty() {
                d.delay(200);
                let mut sent = false;
                for b in [0, 1, 2, 4, 3] {
                    sent |= button(&mut *d, b);
                }
                if sent {
                    got = listen(&mut ins, 400);
                    for _ in 0..4 {
                        if got.is_some() || !button(&mut *d, 0) {
                            break;
                        }
                        got = listen(&mut ins, 550);
                    }
                }
            }
            if let Some(raw) = got {
                let pct = raw & 0x7f;
                s.charging = raw & 0x80 != 0;
                s.connected = cable || pct > 0 || s.charging;
                s.percent = s.connected.then_some(pct);
            }
        }
        ctx.add(s, 0x093a, pid);
    }
}
pub(super) fn incott(ctx: &mut PollContext<'_>) {
    for pid in [0x522c, 0x622c] {
        if ctx.is_claimed(0x093a, pid) {
            continue;
        }
        let mut colls = ctx.find(0x093a, pid, |c| {
            c.usage_page == 0xff05 && c.feature_len >= 9
        });
        colls.reverse();
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            if d.set_feature(&[9, 0x89]).is_err() {
                continue;
            }
            let mut reply = None;
            for _ in 0..10 {
                d.delay(50);
                let Ok(r) = d.get_feature(9) else { break };
                if r.len() >= 4 && r[0] == 9 && r[1] == 0x89 && r[2] | r[3] != 0 {
                    reply = Some(r);
                    break;
                }
            }
            let Some(r) = reply else { continue };
            let pct = r[2] & 0x7f;
            if pct > 100 {
                continue;
            }
            let cable = pid == 0x622c;
            let mut s = mouse(format!("incott:{pid:04X}"), "Incott mouse", cable);
            s.charging = r[2] & 0x80 != 0;
            s.connected = cable || pct > 0;
            s.percent = s.connected.then_some(pct);
            if !cable {
                s.grace_secs = 1800;
            }
            ctx.add(s, 0x093a, pid);
            break;
        }
    }
}

use super::*;
#[derive(Debug, PartialEq)]
enum Reply {
    Battery(u8, bool),
    Asleep,
}
fn decode(r: &[u8]) -> Option<Reply> {
    let (status, chg, pct) = if r.len() >= 9 && r[4] == 2 && r[6] == 0x83 {
        (r[1], r[7], r[8])
    } else if r.len() >= 8 && r[3] == 2 && r[5] == 0x83 {
        (r[0], r[6], r[7])
    } else {
        return None;
    };
    if status == 0xa0 {
        return Some(Reply::Asleep);
    }
    ((status == 0xa1 || status == 0xa2) && pct <= 100).then_some(Reply::Battery(pct, chg == 1))
}
fn query(d: &mut dyn HidIo) -> Option<Reply> {
    let mut q = [0; 65];
    q[3] = 2;
    q[4] = 2;
    q[6] = 0x83;
    for _ in 0..2 {
        d.set_feature(&q).ok()?;
        for n in 0..3 {
            d.delay(if n == 0 { 100 } else { 60 });
            let r = d.get_feature(0).ok()?;
            if let Some(rep) = decode(&r) {
                return Some(rep);
            }
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (pid, receiver, name, pair) in [
        (9, false, "Arbiter Studio Akitsu", 10),
        (0x38, false, "Arbiter Studio Akitsu 3950", 0x39),
        (0x66, false, "Arbiter Studio Akitsu Medium", 0x67),
        (10, true, "Arbiter Studio Akitsu", 0),
        (0x39, true, "Arbiter Studio Akitsu 3950", 0),
        (0x67, true, "Arbiter Studio Akitsu Medium", 0),
    ] {
        if ctx.is_claimed(0x373e, pid) {
            continue;
        }
        let mut colls = ctx.find(0x373e, pid, |c| {
            c.usage_page == 0xffff && c.feature_len == 65
        });
        if colls.is_empty() {
            continue;
        }
        colls.sort_by_key(|c| c.usage != 0);
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let Some(r) = query(&mut *d) else { continue };
            let mut s = mouse(
                format!("arbiter:373E:{:04X}", if pair != 0 { pair } else { pid }),
                name,
                !receiver,
            );
            if receiver
                || !ctx
                    .find(0x373e, pair, |c| {
                        c.usage_page == 0xffff && c.feature_len == 65
                    })
                    .is_empty()
            {
                s.grace_secs = 1800;
            }
            match r {
                Reply::Asleep => s.asleep = true,
                Reply::Battery(pct, chg) => {
                    s.connected = pct > 0 || !receiver;
                    if s.connected {
                        s.percent = Some(pct);
                    }
                    s.charging = chg;
                }
            }
            ctx.add(s, 0x373e, pid);
            if pair != 0 {
                ctx.claim(0x373e, pair);
            }
            break;
        }
        ctx.claim(0x373e, pid);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_layouts() {
        let r = [0, 0xa1, 0, 0, 2, 0, 0x83, 1, 68];
        assert_eq!(decode(&r), Some(Reply::Battery(68, true)));
        assert_eq!(decode(&r[1..]), Some(Reply::Battery(68, true)));
        let mut asleep = r;
        asleep[1] = 0xa0;
        assert_eq!(decode(&asleep), Some(Reply::Asleep));
        for n in 0..8 {
            assert_eq!(decode(&r[..n]), None);
        }
        let mut bad = r;
        bad[8] = 101;
        assert_eq!(decode(&bad), None);
    }
}

use super::*;
fn command(d: &mut dyn HidIo, cmd: u8, target: u8) -> Option<Vec<u8>> {
    let mut q = [0; 64];
    q[0] = 0xa1;
    q[1] = cmd;
    q[2] = target;
    d.set_feature(&q).ok()?;
    let mut last = None;
    for attempt in 0..3 {
        d.delay(150 + attempt * 100);
        let r = d.get_feature(0xa1).ok()?;
        if r.len() < 20 || r[0] != 0xa1 {
            return None;
        }
        let busy = r[1] == 3;
        last = Some(r);
        if !busy {
            break;
        }
    }
    last
}
pub fn poll(ctx: &mut PollContext<'_>) {
    if ctx.is_claimed(0x3367, 0x1970) {
        return;
    }
    for c in ctx.find(0x3367, 0x1970, |c| {
        c.usage_page == 0xff01 && c.usage == 2 && c.feature_len >= 64
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
            continue;
        };
        let mut r = command(&mut *d, 0xb4, 0);
        if !r.as_ref().is_some_and(|r| matches!(r[1], 1 | 8 | 0x11)) {
            command(&mut *d, 0xf, 1);
            command(&mut *d, 0xf, 0xf);
            r = command(&mut *d, 0xb4, 0);
        }
        let Some(r) = r else { continue };
        let awake = r[1] == 1 && r[16] <= 100;
        let asleep = matches!(r[1], 8 | 0x11);
        if !awake && !asleep {
            continue;
        }
        let mut s = mouse("endgame:1970", "Endgame Gear 4k wireless mouse", false);
        s.asleep = asleep;
        let namekey = format!("endgame:name:{}", c.path);
        if awake {
            s.percent = Some(r[16]);
            if let Some(i) = command(&mut *d, 0xe, 0)
                && i[1] == 1
                && i[16..18] == [0x67, 0x33]
            {
                let name = match u16::from_le_bytes([i[18], i[19]]) {
                    0x1972 => Some("Endgame Gear OP1w 4k"),
                    0x1984 => Some("Endgame Gear OP1w 4k v2"),
                    0x1968 => Some("Endgame Gear XM2w 4k"),
                    0x1982 => Some("Endgame Gear XM2w 4k v2"),
                    _ => None,
                };
                if let Some(n) = name {
                    ctx.memory
                        .bytes
                        .insert(namekey.clone(), n.as_bytes().to_vec());
                }
            }
        }
        if let Some(n) = ctx
            .memory
            .bytes
            .get(&namekey)
            .and_then(|b| std::str::from_utf8(b).ok())
        {
            s.name = n.into();
        }
        ctx.add(s, 0x3367, 0x1970);
        break;
    }
}

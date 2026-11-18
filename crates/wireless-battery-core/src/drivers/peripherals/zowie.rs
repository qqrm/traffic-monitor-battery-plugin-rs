use super::*;
fn percent(mv: u32) -> u8 {
    interpolate(
        mv as i32,
        &[
            (4200, 100),
            (4000, 75),
            (3890, 50),
            (3760, 25),
            (3680, 10),
            (3500, 0),
        ],
    )
}
fn trend(ctx: &mut PollContext<'_>, pid: u16, mv: u32) -> bool {
    let base = format!("zowie:trend:{pid:04X}");
    let mut charging = ctx
        .memory
        .numbers
        .get(&(base.clone() + ":charging"))
        .copied()
        .map_or(mv >= 4250, |n| n != 0);
    let mut peak = ctx
        .memory
        .numbers
        .get(&(base.clone() + ":peak"))
        .copied()
        .unwrap_or(mv.into()) as u32;
    let mut trough = ctx
        .memory
        .numbers
        .get(&(base.clone() + ":trough"))
        .copied()
        .unwrap_or(mv.into()) as u32;
    if charging {
        peak = peak.max(mv);
        if mv <= peak.saturating_sub(20) {
            charging = false;
            trough = mv;
        }
    } else {
        trough = trough.min(mv);
        if mv >= trough + 50 {
            charging = true;
            peak = mv;
        }
    }
    ctx.memory
        .numbers
        .insert(base.clone() + ":charging", u64::from(charging));
    ctx.memory
        .numbers
        .insert(base.clone() + ":peak", peak.into());
    ctx.memory.numbers.insert(base + ":trough", trough.into());
    charging
}
fn cw(ctx: &mut PollContext<'_>, pid: u16) {
    for c in ctx.find(0x04a5, pid, |c| {
        (c.usage_page >= 0xff00 || c.usage_page == 0xff) && c.out_len == 65
    }) {
        let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
            continue;
        };
        d.flush();
        if d.write(&[0, 0xa5, 3]).is_err() {
            continue;
        }
        let Ok(r) = d.read(1000) else { continue };
        if r.len() < 3 {
            continue;
        }
        let mv = u32::from(u16::from_le_bytes([r[0], r[1]]));
        if mv != 0 && !(3000..=4500).contains(&mv) {
            continue;
        }
        let mut s = mouse(format!("zowie:{pid:04X}"), "ZOWIE EC-CW", pid == 0x8005);
        s.charging = pid == 0x8005;
        if mv == 0 {
            s.connected = false;
        } else {
            s.millivolts = mv;
            s.percent = Some(if (1..=100).contains(&r[2]) {
                r[2]
            } else {
                percent(mv)
            });
        }
        ctx.add(s, 0x04a5, pid);
        break;
    }
}
fn dw(ctx: &mut PollContext<'_>, pid: u16) {
    let cmd = ctx.find(0x04a5, pid, |c| c.usage_page == 0xff03 && c.out_len == 16);
    let rep = ctx.find(0x04a5, pid, |c| c.usage_page == 0xff04 && c.in_len == 16);
    let (Some(c), Some(i)) = (cmd.first(), rep.first()) else {
        return;
    };
    let Ok(mut input) = ctx.open(i, AccessMode::ReadWrite) else {
        return;
    };
    let Ok(mut output) = ctx.open(c, AccessMode::ReadWrite) else {
        return;
    };
    input.flush();
    if output.write(&[8, 0xb4, 0x15]).is_err() {
        return;
    }
    let Some(r) = read_match_min(&mut *input, 1500, 5, |r| r[0] == 9) else {
        return;
    };
    if r[1] == 0xe6 || r[4] != 0xc8 {
        return;
    }
    let mv = u32::from(u16::from_be_bytes([r[1], r[2]])) * 10;
    let cable = ![0x800a, 0x8008].contains(&pid);
    let name = if pid == 0x8008 {
        "ZOWIE U2"
    } else if c.product.is_empty() || c.product.contains("Receiver") {
        "ZOWIE DW mouse"
    } else {
        &c.product
    };
    let mut s = mouse(format!("zowie:{pid:04X}"), name, cable);
    if mv == 0 {
        s.connected = false;
    } else {
        s.millivolts = mv;
        s.percent = Some(percent(mv));
        s.charging = cable || trend(ctx, pid, mv);
    }
    ctx.add(s, 0x04a5, pid);
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (_, pid) in ctx.products(0x04a5) {
        if [0x8005, 0x8006].contains(&pid) {
            cw(ctx, pid);
        } else {
            dw(ctx, pid);
        }
    }
}

use super::*;
#[derive(Clone, Copy)]
struct Battery {
    pct: u8,
    charging: bool,
    checksum: bool,
}
fn parse(r: &[u8]) -> Option<Battery> {
    let checksum = r.len() >= 17 && r[..17].iter().fold(0u8, |s, v| s.wrapping_add(*v)) == 0x55;
    let plausible = |power: usize, charge: usize| {
        (r.len() > charge && (1..=100).contains(&r[power]) && r[charge] <= 1).then(|| Battery {
            pct: r[power],
            charging: r[charge] != 0,
            checksum,
        })
    };
    if r.len() >= 7
        && r[0] == 4
        && let Some(b) = plausible(5, 6).or_else(|| plausible(4, 5))
    {
        return Some(b);
    }
    if r.len() >= 8 && r[1] == 4 {
        return plausible(6, 7);
    }
    None
}
fn remember(found: &mut Option<Battery>, r: &[u8]) {
    if let Some(b) = parse(r)
        && found.is_none_or(|old| b.checksum && !old.checksum)
    {
        *found = Some(b);
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x25a7) {
        if ![0xfa7b, 0xfa7c, 0xfa7e].contains(&pid) {
            continue;
        }
        let all = ctx.find(vid, pid, |_| true);
        let Some(feat) = all.iter().find(|c| c.feature_len >= 17) else {
            continue;
        };
        let Ok(mut cmd) = ctx
            .open(feat, AccessMode::ReadWrite)
            .or_else(|_| ctx.open(feat, AccessMode::FeatureOnly))
        else {
            continue;
        };
        let mut readers = Vec::new();
        for c in &all {
            if !std::ptr::eq(c, feat)
                && c.in_len >= 6
                && let Ok(d) = ctx.open(c, AccessMode::ReadWrite)
            {
                readers.push(d);
            }
        }
        let mut q = [0; 17];
        q[0] = 8;
        q[1] = 4;
        q[16] = 0x49;
        cmd.flush();
        if cmd.set_feature(&q).is_err() {
            continue;
        }
        let mut found = None;
        let end = Instant::now() + Duration::from_millis(500);
        while Instant::now() < end {
            if feat.in_len >= 6 {
                let left = end
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, 40) as u32;
                if let Ok(r) = cmd.read(left) {
                    remember(&mut found, &r);
                }
            }
            for d in &mut readers {
                let left = end
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(40) as u32;
                if left > 0
                    && let Ok(r) = d.read(left)
                {
                    remember(&mut found, &r);
                }
            }
            if found.is_some_and(|b| b.checksum) {
                break;
            }
        }
        if let Ok(f) = cmd.get_feature(8) {
            remember(&mut found, &f);
        }
        let Some(b) = found else { continue };
        let mut s = mouse(
            format!(
                "{}:{pid:04X}",
                if pid == 0xfa7e { "redragon" } else { "fantech" }
            ),
            if pid == 0xfa7e {
                "Redragon Invader Pro"
            } else {
                "Fantech Helios Go XD5"
            },
            pid == 0xfa7b,
        );
        s.percent = Some(if pid == 0xfa7e {
            clamp100(i32::from(b.pct) * 10)
        } else {
            b.pct
        });
        s.charging = b.charging;
        s.grace_secs = 1800;
        ctx.add(s, vid, pid);
        break;
    }
}

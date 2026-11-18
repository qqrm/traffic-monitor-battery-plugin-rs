use super::*;
/// Shared NinjaForce report; Sprime differs only in the interpretation of full/zero.
pub(super) fn status(d: &mut dyn HidIo, cable: bool, sprime: bool) -> Option<DeviceStatus> {
    let mut q = [0; 32];
    q[0] = 5;
    q[1] = 0x15;
    q[4] = 1;
    let mut result = None;
    for attempt in 0..4 {
        if attempt > 0 {
            d.delay(90);
        }
        if d.set_feature(&q).is_err() {
            break;
        }
        d.delay(15);
        let Ok(r) = d.get_feature(5) else { continue };
        if r.len() < 13 || r[0] != 5 || r[1] != 0x15 || r[9] > 100 {
            continue;
        }
        let connected = cable || r[12] != 0;
        let full = sprime && r[11] != 0;
        let s = DeviceStatus {
            connected,
            percent: connected.then_some(if full || (!sprime && r[9] == 0) {
                100
            } else {
                r[9]
            }),
            charging: connected && r[10] != 0 && !full,
            ..Default::default()
        };
        result = Some(s);
        if connected {
            break;
        }
    }
    result
}
fn ten(d: &mut dyn HidIo, cmd: u8) -> Option<u8> {
    let mut q = [0; 16];
    q[0] = 6;
    q[1] = cmd;
    q[4] = 1;
    d.set_feature(&q).ok()?;
    for _ in 0..3 {
        d.delay(30);
        if let Ok(r) = d.get_feature(6)
            && r.len() == 16
            && r[0] == 6
            && r[1] == cmd
        {
            return Some(r[8]);
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for pid in [0xae1c, 0xae11] {
        if ctx.is_claimed(0x1915, pid) {
            continue;
        }
        for c in ctx.find(0x1915, pid, |c| {
            c.usage_page == 0xffa0 && c.usage == 1 && c.feature_len >= 32
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let Some(mut s) = status(&mut *d, pid == 0xae11, false) else {
                continue;
            };
            s.key = format!("ninjutso:1915:{pid:04X}");
            s.name = "Ninjutso Sora V2".into();
            s.kind = DeviceKind::Mouse;
            s.via = if pid == 0xae11 {
                "USB cable"
            } else {
                "2.4 GHz receiver"
            }
            .into();
            ctx.add(s, 0x1915, pid);
            break;
        }
    }
    for (vid, pid) in ctx.products(0x093a) {
        if ![0xeb01, 0xe020].contains(&pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff01 && c.usage == 1 && c.feature_len == 16
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            if ten(&mut *d, 0x13) != Some(1) {
                continue;
            }
            let Some(pct) = ten(&mut *d, 0x12).filter(|p| *p <= 100) else {
                continue;
            };
            let Some(chg) = ten(&mut *d, 0x11) else {
                continue;
            };
            let mut s = mouse(
                format!("ninjutso-ten:{pid:04X}"),
                if c.product.is_empty() {
                    "Ninjutso Ten / Ten Air"
                } else {
                    &c.product
                },
                pid == 0xe020,
            );
            s.percent = Some(pct);
            s.charging = chg != 0;
            ctx.add(s, vid, pid);
            break;
        }
    }
}

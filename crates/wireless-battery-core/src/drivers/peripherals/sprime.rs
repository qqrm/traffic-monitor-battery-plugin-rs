use super::*;
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x1915) {
        let cable = [0xac11, 0xac12, 0xac13].contains(&pid);
        if !cable && ![0xac1c, 0xad8c].contains(&pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xffa0 && c.usage == 1 && c.feature_len >= 32
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                continue;
            };
            let Some(mut s) = super::ninjutso::status(&mut *d, cable, true) else {
                continue;
            };
            s.key = format!("sprime:{vid:04X}:{pid:04X}");
            s.name = "Sprime PM1".into();
            s.kind = DeviceKind::Mouse;
            s.via = if cable {
                "USB cable"
            } else {
                "2.4 GHz receiver"
            }
            .into();
            ctx.add(s, vid, pid);
            break;
        }
    }
}

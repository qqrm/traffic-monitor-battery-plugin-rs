use super::*;
fn name(vid: u16, pid: u16) -> &'static str {
    let table: &[(u16, &[u16], &str)] = &[
        (0x373e, &[0x1c, 0x1d, 0x1e], "LAMZU Maya X"),
        (0x373e, &[0x16], "LAMZU Maya X V2"),
        (0x37b0, &[0x1f], "LAMZU Maya X V2"),
        (0x37b0, &[5, 0xb, 0xc], "LAMZU Tachi"),
        (0x37b0, &[0x1c, 0x1e], "LAMZU Tachi Lite"),
        (0x37b0, &[9, 0xf, 0x10], "LAMZU Inca"),
        (0x37b0, &[0x11, 0x13, 0x15], "LAMZU Maya"),
        (0x37b0, &[7, 0xd, 0xe], "LAMZU Paro"),
        (0x37b0, &[0x17, 0x19, 0x1b], "LAMZU Thorn"),
        (0x37b0, &[0x21, 3, 0x23, 0x30, 0x32, 0x40], "LAMZU Thorn V2"),
        (0x37b0, &[0x25, 0x27], "LAMZU Atlantis OG Champion"),
        (
            0x37b0,
            &[0x28, 0x2b, 0x2a, 0x3e, 0x3f],
            "LAMZU Atlantis Mini",
        ),
        (0x37b0, &[0x2c, 0x52], "LAMZU Maya M"),
        (0x37b0, &[0x3a, 0x3b, 0x44], "LAMZU Maya X"),
        (0x37b0, &[0x3c, 0x50], "LAMZU Maya"),
        (0x37b0, &[0x42, 0x56], "LAMZU Orcus"),
        (0x37b0, &[0x46, 0x54], "LAMZU Mini"),
    ];
    table
        .iter()
        .find(|(v, p, _)| *v == vid && p.contains(&pid))
        .map_or("LAMZU wireless mouse", |(_, _, n)| *n)
}
fn cable(vid: u16, pid: u16) -> bool {
    if vid == 0x373e {
        pid == 0x1c
    } else {
        [
            5, 7, 9, 0x11, 0x17, 0x1c, 0x1f, 0x21, 0x25, 0x28, 0x2c, 0x30, 0x34, 0x38, 0x3a, 0x3c,
            0x3e, 0x40, 0x42, 0x44, 0x46, 0x50, 0x52, 0x56,
        ]
        .contains(&pid)
    }
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for vendor in [0x373e, 0x37b0] {
        for (vid, pid) in ctx.products(vendor) {
            for c in ctx.find(vid, pid, |c| c.feature_len == 65) {
                let Ok(mut d) = ctx.open(&c, AccessMode::FeatureOnly) else {
                    continue;
                };
                let mut q = [0; 65];
                q[3] = 2;
                q[4] = 2;
                q[6] = 0x83;
                if d.set_feature(&q).is_err() {
                    continue;
                }
                d.delay(100);
                let Ok(r) = d.get_feature(0) else { continue };
                if r.len() < 10 {
                    continue;
                }
                let (chg, pct) = if r[1] == 0xa1 && r[4] == 2 && r[6] == 0x83 {
                    (r[7], r[8])
                } else if r[0] == 0xa1 && r[3] == 2 && r[5] == 0x83 {
                    (r[6], r[7])
                } else {
                    continue;
                };
                if pct > 100 {
                    continue;
                }
                let is_cable = cable(vid, pid);
                let mut s = mouse(
                    format!("lamzu:{vid:04X}:{pid:04X}"),
                    name(vid, pid),
                    is_cable,
                );
                s.connected = pct > 0 || is_cable;
                if pct > 0 {
                    s.percent = Some(pct);
                }
                s.charging = chg == 1;
                ctx.add(s, vid, pid);
                break;
            }
        }
    }
}

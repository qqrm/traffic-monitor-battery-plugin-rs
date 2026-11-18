use super::*;
fn query(d: &mut dyn HidIo) -> Option<u8> {
    let mut q = [0; 33];
    q[1] = 0x20;
    q[2] = 1;
    q[32] = 0x21;
    d.flush();
    d.write(&q).ok()?;
    let r = read_match(d, 500, |r| {
        r.len() >= 32
            && r[0] == 0x20
            && r[1] == 1
            && r[31] == r[..31].iter().fold(0u8, |s, v| s.wrapping_add(*v))
    })?;
    Some(r[3])
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in [(0x05ac, 0x024f), (0x0c45, 0xfefe)] {
        if ctx.is_claimed(vid, pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.iface == 3
                && c.usage_page == 0xff60
                && c.usage == 0x61
                && c.out_len == 33
                && c.in_len == 33
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(pct) = query(&mut *d).or_else(|| query(&mut *d)) else {
                continue;
            };
            let name = c
                .product
                .strip_suffix(" 2.4G")
                .filter(|n| !n.is_empty())
                .unwrap_or(&c.product);
            let mut s = DeviceStatus::new(
                format!("sonix:{vid:04X}:{pid:04X}"),
                if name.is_empty() {
                    "Wireless keyboard"
                } else {
                    name
                },
                DeviceKind::Keyboard,
            );
            s.connected = (1..=100).contains(&pct);
            s.percent = s.connected.then_some(pct);
            s.grace_secs = 1800;
            ctx.add(s, vid, pid);
            break;
        }
    }
}

use super::*;
fn model(pid: u16) -> Option<&'static str> {
    match pid {
        0xa034 => Some("Attack Shark X98"),
        0xa036 => Some("AJAZZ AK820 Max Plus"),
        _ => None,
    }
}
fn parse(r: &[u8]) -> Option<Option<u8>> {
    if r.len() < 7 || r[..5] != [0xaa, 0x55, 0xcc, 0x33, 0xe] {
        return None;
    }
    if r[6] == 0 {
        return Some(None);
    }
    if r[6] > 3 || r[5] > 100 {
        return None;
    }
    Some(Some(r[5]))
}
fn query(d: &mut dyn HidIo) -> Option<Option<u8>> {
    let mut q = [0; 65];
    q[1..6].copy_from_slice(&[0xaa, 0x55, 0xcc, 0x33, 0xe]);
    d.flush();
    d.write_timeout(&q, 500).ok()?;
    let r = read_match(d, 600, |r| {
        r.len() >= 7 && r[..5] == [0xaa, 0x55, 0xcc, 0x33, 0xe]
    })?;
    parse(&r)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut products = ctx.products(0x1a2c);
    let known = products
        .iter()
        .filter_map(|(_, pid)| model(*pid))
        .next_back();
    products.sort_by_key(|(_, pid)| *pid != 0x8fff);
    let mut offline = Vec::new();
    let mut online = false;
    for &(vid, pid) in &products {
        if ![0x8fff, 0xa034, 0xa036].contains(&pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.iface == 0
                && c.usage_page == 0xff02
                && c.usage == 2
                && c.in_len == 65
                && c.out_len == 65
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(result) = query(&mut *d) else {
                continue;
            };
            let Some(pct) = result else {
                offline.push(pid);
                break;
            };
            let name = model(pid).or(known).unwrap_or_else(|| {
                if c.product.is_empty()
                    || ["2.4 Wireless Device", "USB Gaming Keyboard"].contains(&c.product.as_str())
                {
                    "Wireless keyboard"
                } else {
                    &c.product
                }
            });
            let mut s = DeviceStatus::new("semico:1A2C", name, DeviceKind::Keyboard);
            if model(pid).is_some() {
                s.via = "USB cable".into();
            }
            s.percent = Some(pct);
            s.grace_secs = 1800;
            ctx.add(s, vid, pid);
            online = true;
            break;
        }
        if online {
            break;
        }
    }
    if online {
        for (vid, pid) in products {
            if [0x8fff, 0xa034, 0xa036].contains(&pid) {
                ctx.claim(vid, pid);
            }
        }
    } else if !offline.is_empty() {
        let mut s = DeviceStatus::new(
            "semico:1A2C",
            known.unwrap_or("Wireless keyboard"),
            DeviceKind::Keyboard,
        );
        s.connected = false;
        ctx.out.push(s);
        for pid in offline {
            ctx.claim(0x1a2c, pid);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn charging_is_not_inferred_from_online() {
        for state in 1..=3 {
            assert_eq!(
                parse(&[0xaa, 0x55, 0xcc, 0x33, 0xe, 96, state]),
                Some(Some(96))
            );
        }
        assert_eq!(parse(&[0xaa, 0x55, 0xcc, 0x33, 0xe, 255, 0]), Some(None));
        assert_eq!(parse(&[0xaa, 0x55, 0xcc, 0x33, 0xe, 101, 1]), None);
        assert_eq!(parse(&[0xaa, 0x55, 0xcc, 0x33, 0xe, 95, 4]), None);
        for n in 0..7 {
            assert_eq!(parse(&[0xaa, 0x55, 0xcc, 0x33, 0xe, 96, 1][..n]), None);
        }
    }
}

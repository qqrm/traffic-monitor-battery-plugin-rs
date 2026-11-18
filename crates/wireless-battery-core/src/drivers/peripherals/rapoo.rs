use super::*;
#[derive(Debug, Default, PartialEq)]
struct Battery {
    percent: Option<u8>,
    charging: bool,
    connection: u8,
    mouse_pid: u16,
}
fn decode(r: &[u8], legacy: bool) -> Option<Battery> {
    let (mut b, state, pct) = if !legacy && r.first() == Some(&7) {
        if r.len() < 9 || r[1] & 0xf > 2 {
            return None;
        }
        let b = Battery {
            connection: (r[1] & 0xf) + 1,
            mouse_pid: if r.len() >= 15 {
                u16::from_le_bytes([r[13], r[14]])
            } else {
                0
            },
            ..Default::default()
        };
        (b, r[7], r[8])
    } else if legacy && r.first() == Some(&0xbb) {
        if r.len() < 7 || r[1] != 0xb0 {
            return None;
        }
        (Battery::default(), r[5], r[6])
    } else {
        return None;
    };
    if ![1, 2].contains(&state) || (pct > 100 && !(legacy && state == 2 && pct == 0x7f)) {
        return None;
    }
    b.charging = state == 2;
    b.percent = (pct <= 100).then_some(pct);
    Some(b)
}
const MODELS: &[(u16, u16, &str)] = &[
    (0x4610, 0x1410, "Rapoo VT0"),
    (0x4620, 0x1420, "Rapoo VT0 Max"),
    (0x4615, 0x1415, "Rapoo VT1"),
    (0x4644, 0x1444, "Rapoo VT1 Max"),
    (0x4622, 0x1422, "Rapoo VT2"),
    (0x4623, 0x1423, "Rapoo VT2 Max"),
    (0x4612, 0x1412, "Rapoo VT3"),
    (0x4617, 0x1417, "Rapoo VT3 Max (Gen 2)"),
    (0x4b06, 0x1b06, "Rapoo VT3 Max V2"),
    (0x4611, 0x1411, "Rapoo VT3S"),
    (0x4621, 0x1421, "Rapoo VT3S Max"),
    (0x4613, 0x1413, "Rapoo VT7"),
    (0x4616, 0x1416, "Rapoo VT7 Max"),
    (0x4614, 0x1414, "Rapoo VT9 (Gen 2)"),
    (0x4618, 0x1418, "Rapoo VT9 Max"),
    (0x4415, 0x1215, "Rapoo VT3 Pro"),
    (0x4433, 0x1233, "Rapoo VT1 Pro Max"),
];
fn drain(d: &mut dyn HidIo, legacy: bool) -> Option<Battery> {
    let mut found = None;
    for _ in 0..64 {
        let Ok(r) = d.read(30) else { break };
        if let Some(b) = decode(&r, legacy) {
            found = Some(b);
        }
    }
    found
}
fn wait(d: &mut dyn HidIo, legacy: bool, end: Instant) -> Option<Battery> {
    let left = end.checked_duration_since(Instant::now())?;
    let r = read_match(d, left.as_millis().max(1) as u32, |r| {
        decode(r, legacy).is_some()
    })?;
    decode(&r, legacy)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    let mut present = std::collections::BTreeSet::new();
    for (vid, pid) in ctx.products(0x24ae) {
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff00
                && c.usage == 2
                && ([16, 19].contains(&c.in_len)
                    || (c.in_len == 7 && [0x1215, 0x4415, 0x1233, 0x4433].contains(&pid)))
        }) {
            let key = format!("rapoo:handle:{}", c.path);
            present.insert(key.clone());
            let old = ctx.memory.handles.remove(&key);
            let fresh = old.is_none();
            let mut d = if let Some(d) = old {
                d
            } else {
                let Ok(d) = ctx.open(&c, AccessMode::ReadWrite) else {
                    continue;
                };
                d
            };
            let legacy = c.in_len == 7;
            let mut b = if fresh { None } else { drain(&mut *d, legacy) };
            if b.is_none() {
                let start = Instant::now();
                let end = start + Duration::from_millis(5000);
                b = wait(&mut *d, legacy, end);
                if b.is_none() && !fresh && start.elapsed() < Duration::from_millis(50) {
                    drop(d);
                    let Ok(opened) = ctx.open(&c, AccessMode::ReadWrite) else {
                        continue;
                    };
                    d = opened;
                    b = wait(&mut *d, legacy, end);
                }
            }
            ctx.memory.handles.insert(key, d);
            let Some(b) = b else { continue };
            let model = MODELS.iter().find(|(c, r, _)| {
                *c == (if b.mouse_pid != 0 { b.mouse_pid } else { pid })
                    || *r == (if b.mouse_pid != 0 { b.mouse_pid } else { pid })
            });
            let identity = model.map_or(if b.mouse_pid != 0 { b.mouse_pid } else { pid }, |m| m.0);
            let name = model.map_or(c.product.as_str(), |m| m.2);
            let mut s = mouse(
                format!("rapoo:{identity:04X}"),
                if name.is_empty() || name == "Rapoo Gaming Device" {
                    "Rapoo wireless mouse"
                } else {
                    name
                },
                b.connection == 3 || (b.connection == 0 && model.is_some_and(|m| pid == m.0)),
            );
            if b.connection == 2 {
                s.via = "Bluetooth".into();
            }
            s.percent = b.percent;
            s.charging = b.charging;
            s.grace_secs = 1800;
            if let Some(old) = ctx.out.iter_mut().find(|o| o.key == s.key) {
                if s.via == "USB cable" {
                    let prior = old.percent;
                    *old = s;
                    if old.percent.is_none() {
                        old.percent = prior;
                    }
                } else if old.percent.is_none() {
                    old.percent = s.percent;
                }
                ctx.claim(vid, pid);
            } else {
                ctx.add(s, vid, pid);
            }
            break;
        }
    }
    ctx.memory
        .handles
        .retain(|k, _| !k.starts_with("rapoo:handle:") || present.contains(k));
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn captured_vt1_frames() {
        assert_eq!(
            decode(&[0xbb, 0xb0, 0x71, 0x84, 3, 1, 100], true)
                .unwrap()
                .percent,
            Some(100)
        );
        let b = decode(&[0xbb, 0xb0, 0x71, 0x84, 3, 2, 95], true).unwrap();
        assert!(b.charging);
        assert_eq!(b.percent, Some(95));
        assert_eq!(
            decode(&[0xbb, 0xb0, 0x71, 0x84, 3, 2, 0x7f], true)
                .unwrap()
                .percent,
            None
        );
        assert!(decode(&[0xbb, 0xb0, 0x71, 0x84, 3, 2, 95], false).is_none());
    }
    #[test]
    fn nordic_validation() {
        let mut r = [0; 19];
        r[0] = 7;
        r[1] = 2;
        r[7] = 2;
        r[8] = 0;
        r[13] = 0x18;
        r[14] = 0x46;
        let b = decode(&r, false).unwrap();
        assert_eq!(b.mouse_pid, 0x4618);
        assert_eq!(b.percent, Some(0));
        assert_eq!(b.connection, 3);
        for n in 0..9 {
            assert!(decode(&r[..n], false).is_none());
        }
        r[8] = 101;
        assert!(decode(&r, false).is_none());
    }
}

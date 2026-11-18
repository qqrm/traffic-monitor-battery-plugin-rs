use super::*;
fn parse(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == 3 && [0x40, 0x41].contains(&r[2])
}
fn ardor(r: &[u8]) -> Option<u8> {
    if r.len() < 5 || r[..3] != [3, 0, 0x40] || r[3] & 0xf != 3 {
        return None;
    }
    match r[3] >> 4 {
        1 => Some(25),
        3 => Some(50),
        7 => Some(75),
        15 => Some(100),
        _ => None,
    }
}
#[derive(Default)]
struct State {
    last: Vec<u8>,
    prev: Vec<u8>,
    last_at: u64,
    confirmed: Option<u8>,
    candidate: Option<u8>,
    count: u8,
    confirmed_at: u64,
}
impl State {
    fn from_bytes(bytes: Option<&Vec<u8>>) -> Self {
        let Some(b) = bytes.filter(|b| b.len() == 30) else {
            return Self::default();
        };
        let Ok(last_at) = b[10..18].try_into() else {
            return Self::default();
        };
        let Ok(confirmed_at) = b[21..29].try_into() else {
            return Self::default();
        };
        Self {
            last: if b[29] & 1 != 0 {
                b[..5].to_vec()
            } else {
                Vec::new()
            },
            prev: if b[29] & 2 != 0 {
                b[5..10].to_vec()
            } else {
                Vec::new()
            },
            last_at: u64::from_le_bytes(last_at),
            confirmed: (b[18] <= 100).then_some(b[18]),
            candidate: (b[19] <= 100).then_some(b[19]),
            count: b[20],
            confirmed_at: u64::from_le_bytes(confirmed_at),
        }
    }
    fn bytes(&self) -> Vec<u8> {
        let mut b = vec![0; 30];
        if self.last.len() == 5 {
            b[..5].copy_from_slice(&self.last);
            b[29] |= 1;
        }
        if self.prev.len() == 5 {
            b[5..10].copy_from_slice(&self.prev);
            b[29] |= 2;
        }
        b[10..18].copy_from_slice(&self.last_at.to_le_bytes());
        b[18] = self.confirmed.unwrap_or(255);
        b[19] = self.candidate.unwrap_or(255);
        b[20] = self.count;
        b[21..29].copy_from_slice(&self.confirmed_at.to_le_bytes());
        b
    }
    fn accept(&mut self, r: &[u8], pid: u16, now: u64) {
        self.prev = std::mem::replace(&mut self.last, r[..5].to_vec());
        self.last_at = now;
        if pid == 0xfa60
            && r[1] == 0
            && let Some(pct) = ardor(r)
        {
            if self.candidate == Some(pct) {
                self.count = self.count.saturating_add(1).min(2);
            } else {
                self.candidate = Some(pct);
                self.count = 1;
            }
            if self.count >= 2 {
                self.confirmed = Some(pct);
                self.confirmed_at = now;
            }
        }
    }
}
fn status(st: &State, pid: u16, now: u64) -> Option<DeviceStatus> {
    let active =
        pid == 0xfa60 && st.confirmed.is_some() && now.saturating_sub(st.confirmed_at) <= 45_000;
    if st.last.is_empty()
        || (!active && now.saturating_sub(st.last_at) > 15_000)
        || !parse(&st.last)
    {
        return None;
    }
    let r = &st.last;
    let cable = [0xfa55, 0x2155].contains(&pid);
    let model = match r[1] {
        0x3d | 0x30 | 0x50 => Some(("Delux M900 Pro", false)),
        0x55 => Some(("Attack Shark X11", false)),
        0x4e => Some(("Attack Shark X3 Max", false)),
        0xe5 => Some(("Attack Shark V3 Pro", false)),
        0x24 => Some(("Attack Shark V6", false)),
        0x10 => Some(("Attack Shark X6 / R1", true)),
        _ => None,
    };
    let mut s = mouse(
        format!("xenta:{pid:04X}"),
        model.map_or("Wireless mouse", |m| m.0),
        cable,
    );
    let agreed = st.prev == st.last;
    let a = if pid == 0xfa60 && !cable {
        ardor(r)
    } else {
        None
    };
    if pid == 0xfa65 && [0x30, 0x50].contains(&r[1]) {
        if r[3] == 2 {
            s.percent = Some(100);
        } else if r[3] == 3 {
            s.charging = true;
            s.percent = (r[4] <= 100).then_some(r[4]);
        } else if agreed && r[3] == 1 && (1..=100).contains(&r[4]) {
            s.percent = Some(r[4]);
        }
    } else if a.is_some() {
        s.name = "ARDOR GAMING Fury V2".into();
        if active {
            s.percent = st.confirmed;
        }
    } else if cable || [2, 3].contains(&r[3]) {
        s.charging = true;
        if r[3] == 2 && !cable {
            s.percent = Some(100);
        }
    } else if agreed {
        if model.is_some_and(|m| m.1) {
            if (1..=10).contains(&r[4]) {
                s.percent = Some(r[4] * 10);
            }
        } else if r[3] == 1 && (1..=100).contains(&r[4]) {
            s.percent = Some(r[4]);
        }
    }
    s.asleep = s.percent.is_none() && !s.charging;
    Some(s)
}
pub(super) fn poll(ctx: &mut PollContext<'_>) {
    let mut present = std::collections::BTreeSet::new();
    for pid in [0xfa60, 0xfa65, 0xfa55, 0x2155] {
        if ctx.is_claimed(0x1d57, pid) {
            continue;
        }
        for c in ctx.find(0x1d57, pid, |c| c.usage_page == 0xa && c.in_len >= 5) {
            let key = format!("xenta:{}", c.path);
            present.insert(key.clone());
            let old = ctx.memory.handles.remove(&key);
            let fresh = old.is_none();
            let mut d = if let Some(d) = old {
                d
            } else {
                let Ok(d) = ctx.open(&c, AccessMode::ReadOnly) else {
                    ctx.memory.bytes.remove(&key);
                    continue;
                };
                d
            };
            let mut state = State::from_bytes(ctx.memory.bytes.get(&key));
            let start = Instant::now();
            let until = start + Duration::from_millis(5000);
            let mut got = 0;
            loop {
                let wait = if fresh && got < 2 {
                    let Some(left) = until.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    left.as_millis().max(1) as u32
                } else {
                    30
                };
                let Ok(r) = d.read(wait) else { break };
                if r.len() < 5 {
                    break;
                }
                if !parse(&r) {
                    continue;
                }
                state.accept(&r, pid, ctx.now_ms + start.elapsed().as_millis() as u64);
                got += 1;
            }
            let s = status(&state, pid, ctx.now_ms + start.elapsed().as_millis() as u64);
            ctx.memory.bytes.insert(key.clone(), state.bytes());
            ctx.memory.handles.insert(key, d);
            if let Some(s) = s {
                ctx.add(s, 0x1d57, pid);
                break;
            }
        }
    }
    ctx.memory
        .handles
        .retain(|k, _| !k.starts_with("xenta:") || present.contains(k));
    ctx.memory
        .bytes
        .retain(|k, _| !k.starts_with("xenta:") || present.contains(k));
}
pub fn dump_xenta_frames(backend: &dyn crate::hid::HidBackend) -> String {
    let mut out = String::new();
    let Ok(colls) = backend.enumerate() else {
        return out;
    };
    for c in colls {
        if c.vid != 0x1d57 || c.usage_page != 0xa || c.in_len < 5 {
            continue;
        }
        out.push_str(&format!(
            "\nXenta {:04X}:{:04X} status frames (6 s):\n",
            c.vid, c.pid
        ));
        let mut d = match backend.open(&c, AccessMode::ReadOnly) {
            Ok(d) => d,
            Err(e) => {
                out.push_str(&format!("  cannot open ({e})\n"));
                continue;
            }
        };
        let end = Instant::now() + Duration::from_millis(6000);
        let mut frames = 0;
        while frames < 16 {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                break;
            };
            let Ok(r) = d.read(left.as_millis().max(1) as u32) else {
                break;
            };
            for b in r {
                out.push_str(&format!(" {b:02X}"));
            }
            out.push('\n');
            frames += 1;
        }
        if frames == 0 {
            out.push_str("  none (mouse off, asleep or on Bluetooth?)\n");
        }
    }
    out
}
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn ardor_tiers_require_confirmation() {
        let mut s = State::default();
        s.accept(&[3, 0, 0x40, 0x33, 7], 0xfa60, 100);
        assert!(status(&s, 0xfa60, 100).unwrap().asleep);
        s.accept(&[3, 0, 0x40, 0x33, 7], 0xfa60, 200);
        assert_eq!(status(&s, 0xfa60, 200).unwrap().percent, Some(50));
        s.accept(&[3, 0, 0x40, 0x73, 8], 0xfa60, 300);
        assert_eq!(status(&s, 0xfa60, 300).unwrap().percent, Some(50));
        s.accept(&[3, 0, 0x40, 0x73, 9], 0xfa60, 400);
        assert_eq!(status(&s, 0xfa60, 400).unwrap().percent, Some(75));
        let restored = State::from_bytes(Some(&s.bytes()));
        assert_eq!(restored.confirmed, Some(75));
        assert!(status(&s, 0xfa60, 46_000).is_none());
    }
    #[test]
    fn event41_and_short_frames() {
        assert!(parse(&[3, 0x24, 0x41, 1, 100]));
        for n in 0..5 {
            assert!(!parse(&[3, 0x24, 0x41, 1, 100][..n]));
        }
        assert_eq!(ardor(&[3, 0, 0x41, 0x33, 7]), None);
    }
}

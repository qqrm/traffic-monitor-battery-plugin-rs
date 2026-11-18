use super::*;
#[derive(Default)]
struct Status {
    soc: Option<u8>,
    mv: u32,
    charging: Option<u8>,
    link: Option<u8>,
}
fn percent(mv: u32) -> u8 {
    let points = [
        (3000, 0.2),
        (3620, 5.0),
        (3660, 10.0),
        (3740, 25.0),
        (3880, 50.0),
        (4170, 75.0),
        (4380, 100.0),
    ];
    if mv <= 3000 {
        return 0;
    }
    for w in points.windows(2) {
        if mv <= w[1].0 {
            let frac = f64::from(mv - w[0].0) / f64::from(w[1].0 - w[0].0);
            return (w[0].1 + (w[1].1 - w[0].1) * frac + 0.5).floor() as u8;
        }
    }
    100
}
fn decode(r: &[u8], id: u8, s: &mut Status) {
    if r.len() < 4 || r[0] != id {
        return;
    }
    let inner = usize::from(r[1]).min(r.len() - 2);
    if inner < 2 {
        return;
    }
    let n = usize::from(r[3]).min(inner - 2);
    let p = &r[4..4 + n];
    let valid = |mv: u16| mv > 0 && mv < 5000;
    match r[2] {
        5 if n >= 2 => {
            let mv = u16::from_le_bytes([p[0], p[1]]);
            if valid(mv) {
                s.mv = mv.into();
            }
        }
        38 if n >= 3 && p[0] <= 100 => {
            s.soc = Some(p[0]);
            let mv = u16::from_le_bytes([p[1], p[2]]);
            if valid(mv) {
                s.mv = mv.into();
            }
        }
        37 if n >= 1 => s.charging = Some(p[0]),
        36 if n >= 1 => s.link = Some(p[0]),
        _ => {}
    }
}
fn query(d: &mut dyn HidIo, slx: bool, out: u8, input: u8, first: u8) -> Option<Status> {
    d.write(&[out, 2, 0x80 | first, 0]).ok()?;
    d.write(&[out, 2, 0xe0, 0]).ok()?;
    let mut s = Status::default();
    let mut end = Instant::now() + Duration::from_millis(1000);
    let mut shortened = false;
    loop {
        let level = s.soc.is_some() || (!slx && s.mv > 0);
        if level && s.charging.is_some() {
            break;
        }
        if level && !shortened {
            end = end.min(Instant::now() + Duration::from_millis(150));
            shortened = true;
        }
        let Some(left) = end.checked_duration_since(Instant::now()) else {
            break;
        };
        let Ok(r) = d.read(left.as_millis().max(1) as u32) else {
            break;
        };
        decode(&r, input, &mut s);
    }
    Some(s)
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (pid, name, slx, out, input, first) in [
        (0x100, "Finalmouse UltralightX", false, 4, 5, 21),
        (0x300, "Finalmouse Starlight X", true, 1, 2, 57),
        (0x301, "Finalmouse Starlight X", true, 1, 2, 57),
    ] {
        if ctx.is_claimed(0x361d, pid) {
            continue;
        }
        let mut colls = ctx.find(0x361d, pid, |c| {
            c.usage_page == 0xff00 && (slx || c.usage == 1) && c.in_len >= 4 && c.out_len >= 4
        });
        colls.sort_by_key(|c| c.usage != 1);
        for c in colls {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some(st) = query(&mut *d, slx, out, input, first) else {
                continue;
            };
            let mut s = mouse(format!("finalmouse:{pid:04X}"), name, false);
            if let Some(pct) = st.soc {
                s.percent = Some(pct);
            } else if st.mv > 0 {
                s.percent = Some(percent(st.mv));
            } else if st.link == Some(0) {
                s.asleep = true;
            } else {
                continue;
            }
            s.millivolts = st.mv;
            s.charging = st.charging == Some(1);
            s.grace_secs = 1800;
            ctx.add(s, 0x361d, pid);
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voltage_curve() {
        for (mv, pct) in [
            (3000, 0),
            (3620, 5),
            (3660, 10),
            (3740, 25),
            (3880, 50),
            (4170, 75),
            (4380, 100),
            (5000, 100),
        ] {
            assert_eq!(percent(mv), pct);
        }
    }
    #[test]
    fn bounded_burst_decoder() {
        let mut s = Status::default();
        decode(&[5, 5, 38, 3, 91, 0x48, 0x10], 5, &mut s);
        assert_eq!(s.soc, Some(91));
        assert_eq!(s.mv, 4168);
        for n in 0..4 {
            decode(&[5, 255, 38, 255][..n], 5, &mut s);
        }
        decode(&[5, 255, 38, 255], 5, &mut s);
        assert_eq!(s.soc, Some(91));
    }
}

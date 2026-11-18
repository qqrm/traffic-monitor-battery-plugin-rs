use super::*;
fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |s, v| s.wrapping_add(*v))
}
const MODELS: &[([u8; 6], &str)] = &[
    ([3, 0, 0, 0, 2, 0x1c], "MCHOSE G87"),
    ([3, 0, 0, 0, 0, 0x77], "MCHOSE K99"),
    ([3, 0, 0, 0, 1, 0xdf], "MCHOSE K99 V2"),
    ([3, 0, 0, 0, 1, 0x32], "MCHOSE G98"),
    ([3, 0, 0, 0, 0, 0xd6], "MCHOSE X75"),
    ([10, 0, 0, 0, 0, 3], "MCHOSE G98 Pro"),
    ([3, 0, 0, 0, 1, 0xc6], "MCHOSE X75 V2"),
    ([3, 0, 0, 0, 1, 0x15], "MCHOSE G75 Pro"),
    ([10, 0, 0, 0, 0, 0x18], "MCHOSE G98 V2"),
    ([10, 0, 0, 0, 0, 0x2b], "MCHOSE UT98"),
    ([10, 0, 0, 0, 0, 1], "MCHOSE Z75"),
    ([10, 0, 0, 0, 0, 9], "MCHOSE Z75S"),
    ([3, 0, 0, 0, 1, 0xc7], "MCHOSE KX75"),
    ([3, 0, 0, 0, 1, 0x74], "MCHOSE GX87"),
    ([3, 0, 0, 0, 1, 0xed], "MCHOSE GX87 V2"),
    ([3, 0, 0, 0, 1, 0x35], "MCHOSE K87"),
    ([3, 0, 0, 0, 3, 0x35], "MCHOSE G75 V2"),
    ([10, 0, 0, 0, 0, 0x34], "MCHOSE G87 V2"),
];
fn exchange(d: &mut dyn HidIo, cmd: u8, total: u64) -> Option<Vec<u8>> {
    let start = Instant::now();
    let end = start + Duration::from_millis(total);
    let mut sent = 0;
    d.flush();
    loop {
        let now = Instant::now();
        if now >= end {
            return None;
        }
        if now >= start + Duration::from_millis(sent * 1300) {
            let mut q = [0; 20];
            q[0] = 0x13;
            q[1] = cmd;
            q[2] = (sent & 1) as u8;
            q[19] = sum(&q[..19]);
            d.write(&q).ok()?;
            sent += 1;
        }
        let wait = (start + Duration::from_millis(sent * 1300))
            .min(end)
            .saturating_duration_since(now)
            .as_millis()
            .max(1) as u32;
        let before = Instant::now();
        match d.read(wait) {
            Ok(r) => {
                if r.len() < 20
                    || r[0] != 0x13
                    || r[1] & 0x7f != cmd
                    || r[4..19].iter().all(|v| *v == 0)
                {
                    continue;
                }
                if r[19] == sum(&r[..19]) || (r[19] == 0 && r[2] == 1 && r[3] == 0) {
                    return Some(r);
                }
            }
            Err(_) => {
                if before.elapsed().as_millis() + 20 < u128::from(wait) {
                    return None;
                }
            }
        }
    }
}
fn identify(d: &mut dyn HidIo) -> Option<&'static str> {
    let r = exchange(d, 5, 1300)?;
    for off in [5, 4] {
        if let Some((_, n)) = MODELS.iter().find(|(code, _)| r[off..off + 6] == *code) {
            return Some(n);
        }
    }
    None
}
fn header(counter: u8, index: u8, kind: u8) -> [u8; 20] {
    let mut f = [0; 20];
    f[0] = 9;
    f[1] = 0x66;
    f[2] = 5 | if counter & 4 != 0 { 0x80 } else { 0 };
    f[3] = index | if counter & 2 != 0 { 0x80 } else { 0 };
    f[4] = kind | if counter & 1 != 0 { 0x80 } else { 0 };
    f
}
fn data_frame(counter: u8, index: u8, msg: &[u8; 56]) -> [u8; 20] {
    let mut f = header(counter, index, 0xe);
    let off = usize::from(index - 1) * 14;
    f[5..19].copy_from_slice(&msg[off..off + 14]);
    f[19] = sum(&f[1..19]);
    f
}
fn trailer(counter: u8, msg: &[u8; 56]) -> [u8; 20] {
    let mut f = header(counter, 5, 8);
    f[12] = 0xffu8.wrapping_sub(sum(msg));
    f[13] = sum(&f[1..13]);
    f
}
fn ack(r: &[u8]) -> [u8; 20] {
    let mut f = [0; 20];
    f[0] = 9;
    f[1] = 0x66;
    f[2] = r[2];
    f[3] = r[3];
    f[4] = r[4] & 0x80;
    f[5] = sum(&f[1..5]);
    f
}
struct Hero<'a> {
    d: &'a mut dyn HidIo,
    end: Instant,
    battery: Option<(u8, u8)>,
    in_reply: bool,
    done: bool,
    io_error: bool,
}
impl Hero<'_> {
    fn read(&mut self, wait: u32) -> Option<Vec<u8>> {
        let deadline = (Instant::now() + Duration::from_millis(wait.into())).min(self.end);
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())?
                .as_millis()
                .max(1) as u32;
            let before = Instant::now();
            let r = match self.d.read(left) {
                Ok(r) => r,
                Err(_) => {
                    if before.elapsed().as_millis() + 20 < u128::from(left) {
                        self.io_error = true;
                    }
                    return None;
                }
            };
            if r.len() < 20 || r[0] != 9 || r[1] != 0x66 {
                continue;
            }
            match r[4] & 0x7f {
                0xe => {
                    if r[19] != sum(&r[1..19]) {
                        continue;
                    }
                    let _ = self.d.write(&ack(&r));
                    if r[3] & 0x7f == 1 {
                        self.in_reply = false;
                        if r[5] == 0x87 && (1..=100).contains(&r[11]) {
                            self.battery = Some((r[11], r[12]));
                            self.in_reply = true;
                        } else if r[5] == 0xfe
                            && r[6] == 5
                            && (1..=100).contains(&r[7])
                            && self.battery.is_none()
                        {
                            self.battery = Some((r[7], r[8]));
                        }
                    }
                }
                7 => {
                    let _ = self.d.write(&ack(&r));
                    if self.in_reply {
                        self.done = true;
                    }
                    self.in_reply = false;
                }
                _ => {}
            }
            return Some(r);
        }
    }
    fn send(&mut self, f: &[u8; 20]) -> bool {
        while Instant::now() < self.end {
            if self.d.write(f).is_err() {
                return false;
            }
            let resend = (Instant::now() + Duration::from_millis(150)).min(self.end);
            while let Some(wait) = resend.checked_duration_since(Instant::now()) {
                let Some(r) = self.read(wait.as_millis().max(1) as u32) else {
                    if self.io_error {
                        return false;
                    }
                    break;
                };
                if r[4] & 0x7f == 0
                    && r[2] == f[2]
                    && r[3] == f[3]
                    && r[4] & 0x80 == f[4] & 0x80
                    && r[5] == sum(&r[1..5])
                {
                    return true;
                }
            }
        }
        false
    }
}
fn hero(d: &mut dyn HidIo) -> Option<(u8, bool)> {
    let mut msg = [0; 56];
    msg[0] = 9;
    msg[1] = 0x87;
    msg[4] = 1;
    d.flush();
    let mut link = Hero {
        d,
        end: Instant::now() + Duration::from_millis(1000),
        battery: None,
        in_reply: false,
        done: false,
        io_error: false,
    };
    let mut counter = 1;
    for index in 1..=4 {
        if !link.send(&data_frame(counter, index, &msg)) {
            return None;
        }
        counter = (counter + 1) & 7;
    }
    if !link.send(&trailer(counter, &msg)) {
        return None;
    }
    while !(link.battery.is_some() && link.done) {
        let wait = link
            .end
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        if wait == 0 || link.read(wait).is_none() {
            break;
        }
    }
    link.battery.map(|(pct, flags)| (pct, flags & 0x10 != 0))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in [(0x3554, 0xfa09), (0x3554, 0xfb40), (0x41e4, 0x2001)] {
        if ctx.is_claimed(vid, pid) {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            [0xff02, 0xff04].contains(&c.usage_page)
                && c.usage == 2
                && c.out_len >= 20
                && c.in_len >= 20
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let generic = c.product.contains("2.4G Wireless Receiver")
                || c.product.contains("MCHOSE 2.4G Wireless");
            let model = if generic { identify(&mut *d) } else { None };
            let Some(r) = exchange(&mut *d, 0x4a, 4000) else {
                continue;
            };
            if !(1..=100).contains(&r[5]) {
                continue;
            }
            let mut s = DeviceStatus::new(
                format!("aula:{vid:04X}:{pid:04X}"),
                model.unwrap_or(if vid == 0x41e4 {
                    "MCHOSE wireless keyboard"
                } else {
                    "AULA wireless keyboard"
                }),
                DeviceKind::Keyboard,
            );
            s.percent = Some(r[5]);
            s.charging = r[6] >> 4 == 1;
            s.grace_secs = 1800;
            ctx.add(s, vid, pid);
            break;
        }
    }
    for (vid, pid) in ctx.products(0x372e) {
        if pid != 0x106c {
            continue;
        }
        for c in ctx.find(vid, pid, |c| {
            c.usage_page == 0xff60 && c.usage == 0x61 && c.out_len >= 20 && c.in_len >= 20
        }) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some((pct, chg)) = hero(&mut *d) else {
                continue;
            };
            let mut s = DeviceStatus::new(
                format!("aula:{vid:04X}:{pid:04X}"),
                "AULA wireless keyboard",
                DeviceKind::Keyboard,
            );
            s.percent = Some(pct);
            s.charging = chg;
            ctx.add(s, vid, pid);
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hero_frames_and_ack_checksums() {
        let mut msg = [0; 56];
        msg[0] = 9;
        msg[1] = 0x87;
        msg[4] = 1;
        let f = data_frame(1, 1, &msg);
        assert_eq!(&f[..11], &[9, 0x66, 5, 1, 0x8e, 9, 0x87, 0, 0, 1, 0]);
        assert_eq!(f[19], sum(&f[1..19]));
        let a = ack(&f);
        assert_eq!(a[4], 0x80);
        assert_eq!(a[5], sum(&a[1..5]));
        let t = trailer(5, &msg);
        assert_eq!(t[12], 0x6e);
        assert_eq!(t[13], sum(&t[1..13]));
    }
}

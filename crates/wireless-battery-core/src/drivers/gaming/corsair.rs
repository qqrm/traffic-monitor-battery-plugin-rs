//! Corsair Void, Bragi/Slipstream and Compx read-only battery protocols.
use super::{Deadline, product};
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo, clamp100, guess_kind, kind_from_collections},
};
const VOID: &[u16] = &[
    0x1b1c, 0x1b27, 0x0a14, 0x0a16, 0x0a17, 0x0a1d, 0x0a1a, 0x1b2a, 0x1b23, 0x1b29, 0x0a55, 0x0a51,
    0x0a52, 0x0a38, 0x0a4f, 0x0a2b, 0x0a75, 0x0a56,
];
const BRAGI: &[u16] = &[
    0x2a08, 0x2a02, 0x0a97, 0x0a64, 0x0a62, 0x0a3e, 0x0a3d, 0x2b00,
];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Unknown,
    Prefixed,
    Plain,
}
struct Bragi {
    io: Box<dyn HidIo>,
    numbered: bool,
    mode: Mode,
}
impl Bragi {
    fn get(&mut self, target: u8, prop: u8) -> Option<u32> {
        if self.mode != Mode::Plain
            && let Some(v) = self.framed(false, target, prop)
        {
            self.mode = Mode::Prefixed;
            return Some(v);
        }
        if self.mode == Mode::Prefixed {
            return None;
        }
        let v = self.framed(true, target, prop)?;
        self.mode = Mode::Plain;
        Some(v)
    }
    fn framed(&mut self, plain: bool, target: u8, prop: u8) -> Option<u32> {
        let req = if plain {
            vec![0, target, 2, prop]
        } else if self.numbered {
            vec![2, target, 2, prop]
        } else {
            vec![0, 2, target, 2, prop]
        };
        self.io.flush();
        self.io.write(&req).ok()?;
        let source = if target == 8 { 0 } else { 1 };
        let o = usize::from(!plain);
        let end = Deadline::new(300);
        while let Some(left) = end.remaining() {
            let r = self.io.read(left).ok()?;
            if r.len() < o + 7 || r[o + 1] != 2 || r[o] != source {
                continue;
            }
            if r[o + 2] != 0 {
                return None;
            }
            return Some(u32::from_le_bytes([r[o + 3], r[o + 4], r[o + 5], r[o + 6]]));
        }
        None
    }
}
fn compx_checksum(b: &[u8]) -> u8 {
    0x55u8.wrapping_sub(b.iter().take(16).fold(0u8, |a, b| a.wrapping_add(*b)))
}
fn compx_query(d: &mut dyn HidIo, cmd: u8) -> Option<Vec<u8>> {
    let mut req = [0; 17];
    req[0] = 8;
    req[1] = cmd;
    req[16] = compx_checksum(&req);
    d.flush();
    d.write(&req).ok()?;
    let end = Deadline::new(500);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if r.len() < 17 {
            return None;
        }
        if r[0] == 8 && r[1] == cmd && r[16] == compx_checksum(&r) {
            return Some(r);
        }
    }
    None
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for (vid, pid) in ctx.products(0x1b1c) {
        if VOID.contains(&pid) {
            for c in ctx.find(vid, pid, |c| {
                matches!(c.usage_page, 0xffc5 | 0xff00) && c.out_len > 0
            }) {
                let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                    continue;
                };
                d.flush();
                if d.write(&[0xc9, 0x64]).is_err() {
                    continue;
                }
                let Ok(r) = d.read(1000) else {
                    continue;
                };
                if r.len() < 5 {
                    continue;
                }
                let st = r[4];
                let mut s = DeviceStatus::new(
                    format!("corsair:{pid:04X}"),
                    product(&c, "Corsair wireless headset"),
                    DeviceKind::Headset,
                );
                s.connected = st != 0;
                s.charging = matches!(st, 4 | 5);
                if matches!(st, 1 | 2) || s.charging {
                    s.percent = Some(clamp100(i32::from(r[2] & 0x7f)));
                }
                ctx.add(s, vid, pid);
                break;
            }
            continue;
        }
        if pid == 0x2b2a {
            for c in ctx.find(vid, pid, |c| {
                c.usage_page == 0xff02 && c.usage == 2 && c.out_len >= 17 && c.in_len >= 17
            }) {
                let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                    continue;
                };
                let mut s = DeviceStatus::new(
                    format!("corsair:{pid:04X}"),
                    "Corsair Sabre V2 Pro Ultralight",
                    DeviceKind::Mouse,
                );
                s.grace_secs = 1800;
                let mut answered = false;
                if let Some(r) = compx_query(d.as_mut(), 3) {
                    answered = true;
                    s.connected = r[6] != 0;
                }
                let battery = if !answered || s.connected {
                    compx_query(d.as_mut(), 4)
                } else {
                    None
                };
                if let Some(r) = battery {
                    answered = true;
                    s.connected = true;
                    s.percent = (r[6] <= 100).then_some(r[6]);
                    s.charging = r[7] != 0;
                    s.millivolts = u32::from(u16::from_be_bytes([r[8], r[9]]));
                } else if answered && s.connected {
                    s.asleep = true;
                }
                if !answered {
                    continue;
                }
                if s.connected {
                    ctx.add(s, vid, pid);
                } else {
                    ctx.claim(vid, pid);
                }
                break;
            }
            continue;
        }
        let known = BRAGI.contains(&pid);
        for c in ctx.find(vid, pid, |c| {
            matches!(c.out_len, 64 | 65)
                && matches!(c.in_len, 64 | 65)
                && (c.usage_page == 0xff42
                    || (known && c.usage_page >= 0xff00)
                    || (known && c.iface == 4))
        }) {
            let Ok(d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let mut b = Bragi {
                io: d,
                numbered: c.out_len == 64,
                mode: Mode::Unknown,
            };
            let mut any = false;
            for target in [9, 10, 11, 8] {
                if target == 8 && any {
                    break;
                }
                let mut level = b.get(target, 0x0f);
                for _ in 0..2 {
                    if level.is_some_and(|v| v == 0 || v > 1000) {
                        level = b.get(target, 0x0f);
                    } else {
                        break;
                    }
                }
                let Some(level) = level.filter(|v| *v <= 1000) else {
                    continue;
                };
                let name = product(&c, "Corsair wireless device");
                let mut s = DeviceStatus::new(
                    format!("corsair:{pid:04X}:{target}"),
                    &name,
                    guess_kind(&name),
                );
                if target != 8
                    && let Some(dev_pid) = b.get(target, 0x12)
                {
                    if dev_pid == 0x1b7e {
                        s.name = "Corsair Dark Core RGB Pro SE".into();
                        s.kind = DeviceKind::Mouse;
                    } else if dev_pid >> 8 == 0x0a {
                        s.kind = DeviceKind::Headset;
                        if c.product.contains("Receiver") {
                            s.name = "Corsair wireless headset".into();
                        }
                    }
                }
                if s.kind == DeviceKind::Other && pid >> 8 == 0x0a {
                    s.kind = DeviceKind::Headset;
                }
                if s.kind == DeviceKind::Other {
                    s.kind = kind_from_collections(&ctx.colls, vid, pid);
                }
                s.via = if target == 8 {
                    "USB / Bluetooth"
                } else {
                    "Corsair receiver"
                }
                .into();
                s.percent = Some(clamp100(((level + 5) / 10) as i32));
                s.charging = b.get(target, 0x10).is_some_and(|v| matches!(v, 1 | 3));
                s.vid = vid;
                ctx.out.push(s);
                any = true;
            }
            if any {
                ctx.claim(vid, pid);
                break;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compx_checksum_wraps_as_wire_byte() {
        let mut r = [0u8; 17];
        r[0] = 8;
        r[1] = 4;
        r[6] = 97;
        r[7] = 1;
        r[8] = 0x0f;
        r[9] = 0xe1;
        r[16] = compx_checksum(&r);
        assert_eq!(r.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0x55);
    }
}

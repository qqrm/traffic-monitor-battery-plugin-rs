//! Poly/Plantronics BT600 attach handshake and read-only battery item GET.
use crate::{
    device::{DeviceKind, DeviceStatus, PollContext},
    hid::{AccessMode, HidIo},
};
fn frame(op: u8, group: u8, item: u8, addr: u8) -> [u8; 64] {
    let mut f = [0; 64];
    f[..11].copy_from_slice(&[
        7,
        1,
        1,
        0x10,
        if op == 2 { 6 } else { 7 },
        addr,
        0,
        0,
        op,
        group,
        item,
    ]);
    f
}
fn is_reply(r: &[u8], op: u8, group: u8, item: u8, addr: u8) -> bool {
    r.len() > 10
        && r[..4] == [7, 1, 1, 0x10]
        && r[5] == addr
        && r[8] == op
        && r[9] == group
        && r[10] == item
}
fn wait(d: &mut dyn HidIo, op: u8, group: u8, item: u8, addr: u8) -> Option<Vec<u8>> {
    for _ in 0..16 {
        let r = d.read(1000).ok()?;
        if r.is_empty() {
            return None;
        }
        if is_reply(&r, op, group, item, addr) {
            return Some(r);
        }
    }
    None
}
fn read_battery(d: &mut dyn HidIo) -> Option<(u8, bool)> {
    d.flush();
    let _ = d.write(&[6, 1]);
    let _ = d.write(&frame(1, 1, 2, 0));
    let _ = wait(d, 8, 1, 2, 0);
    d.write(&frame(1, 1, 2, 0x20)).ok()?;
    wait(d, 8, 1, 2, 2)?;
    d.write(&frame(2, 0x0a, 0x1a, 0x20)).ok()?;
    let r = wait(d, 3, 0x0a, 0x1a, 2)?;
    if r.len() < 14 {
        return None;
    }
    let (level, count) = (u16::from(r[11]), u16::from(r[12]));
    if count < 2 || level >= count {
        return None;
    }
    Some(((level * 100 / (count - 1)) as u8, r[13] != 0))
}
pub fn poll(ctx: &mut PollContext<'_>) {
    for pid in [0x02ee, 0x02f7] {
        if ctx.is_claimed(0x047f, pid) {
            continue;
        }
        for c in ctx.find(0x047f, pid, |c| c.usage_page == 0xffa2 && c.usage == 3) {
            let Ok(mut d) = ctx.open(&c, AccessMode::ReadWrite) else {
                continue;
            };
            let Some((pct, chg)) = read_battery(d.as_mut()) else {
                continue;
            };
            let mut s = DeviceStatus::new(
                format!("plantronics:{pid:04X}"),
                "Poly / Plantronics headset",
                DeviceKind::Headset,
            );
            s.via = "BT600 adapter".into();
            s.percent = Some(pct);
            s.charging = chg;
            ctx.add(s, 0x047f, pid);
            break;
        }
    }
}

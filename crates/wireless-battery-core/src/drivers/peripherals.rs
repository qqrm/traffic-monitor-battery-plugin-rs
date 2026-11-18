//! Peripheral protocols ported from Wireless Battery, GPL-3.0-or-later.
//! Upstream: krisgfx9/Wireless-Device-Battery-Monitor @ 958a60a4b219189248c97497291fb362aab2a684.
use crate::device::{DeviceKind, DeviceStatus, PollContext};
use crate::hid::{AccessMode, HidCollection, HidIo, clamp100, interpolate};
use std::time::{Duration, Instant};

fn read_match(
    d: &mut dyn HidIo,
    timeout: u32,
    predicate: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    read_match_min(d, timeout, 0, predicate)
}
/// Some vendor protocols treat a truncated report as a failed exchange; others skip it.
fn read_match_min(
    d: &mut dyn HidIo,
    timeout: u32,
    minimum: usize,
    predicate: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    let end = Instant::now() + Duration::from_millis(timeout.into());
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let r = d
            .read(left.as_millis().max(1).min(u128::from(u32::MAX)) as u32)
            .ok()?;
        if r.len() < minimum {
            return None;
        }
        if predicate(&r) {
            return Some(r);
        }
    }
    None
}
fn mouse(key: impl Into<String>, name: impl Into<String>, cable: bool) -> DeviceStatus {
    let mut s = DeviceStatus::new(key, name, DeviceKind::Mouse);
    if cable {
        s.via = "USB cable".into();
    }
    s
}
fn checksum55(data: &[u8]) -> u8 {
    0x55u8.wrapping_sub(data.iter().fold(0u8, |sum, &v| sum.wrapping_add(v)))
}

mod dareu;
pub use dareu::poll as poll_dareu;
mod darmoshark;
pub use darmoshark::poll as poll_darmoshark;
mod atk_keyboard;
pub use atk_keyboard::poll as poll_atk_keyboard;
mod atk_bitmouse;
pub use atk_bitmouse::poll as poll_atk_bitmouse;
mod cherry;
pub use cherry::poll as poll_cherry;
mod arbiter;
pub use arbiter::poll as poll_arbiter;
mod lamzu;
pub use lamzu::poll as poll_lamzu;
mod endgame;
pub use endgame::poll as poll_endgame;
mod endgame_we;
pub use endgame_we::poll as poll_endgame_we;
mod vaxee;
pub use vaxee::poll as poll_vaxee;
mod wlmouse;
pub use wlmouse::poll as poll_wlmouse;
mod ninjutso;
pub use ninjutso::poll as poll_ninjutso;
mod sprime;
pub use sprime::poll as poll_sprime;
mod areson;
pub use areson::poll as poll_areson;
mod mchose_g3;
pub use mchose_g3::poll as poll_mchose_g3;
mod machenike;
pub use machenike::poll as poll_machenike;
mod niceboy;
pub use niceboy::poll as poll_niceboy;
mod mchose_modern;
pub use mchose_modern::poll as poll_mchose_modern;
mod nzxt;
pub use nzxt::poll as poll_nzxt;
mod coolermaster;
pub use coolermaster::poll as poll_coolermaster;
mod pulsar;
pub use pulsar::poll as poll_pulsar;
mod mchose;
pub use mchose::poll as poll_mchose;
mod rongyuan;
pub use rongyuan::poll as poll_rongyuan;
mod sonix;
pub use sonix::poll as poll_sonix;
mod semico;
pub use semico::poll as poll_semico;
mod royal_kludge;
pub use royal_kludge::poll as poll_royal_kludge;
mod msi;
pub use msi::poll as poll_msi;
mod glorious;
pub use glorious::poll as poll_glorious;
mod kysona;
pub use kysona::poll as poll_kysona;
mod keychron;
pub use keychron::poll as poll_keychron;
mod finalmouse;
pub use finalmouse::poll as poll_finalmouse;
mod rapoo;
pub use rapoo::poll as poll_rapoo;
mod zowie;
pub use zowie::poll as poll_zowie;
mod fantech;
pub use fantech::poll as poll_fantech;
mod aula;
pub use aula::poll as poll_aula;
mod misc_mice;
pub use misc_mice::{dump_xenta_frames, poll as poll_misc_mice};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod test_support;
#[cfg(test)]
mod transport_tests;

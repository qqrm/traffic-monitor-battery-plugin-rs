//! Native Rust implementations of the upstream gaming peripheral and headset protocols.
//! Protocol provenance is recorded in each module and in the repository's port manifest.
use crate::hid::{HidCollection, HidIo};
use std::time::{Duration, Instant};

pub mod alienware;
pub mod astro;
pub mod audeze;
pub mod barracuda_pro;
pub mod beitong;
pub mod corsair;
pub mod eightbitdo;
pub mod flydigi;
pub mod flydigi_apex6;
pub mod flydigi_dock;
pub mod fractal;
pub mod gamesir;
pub mod hyperx;
pub mod jabra;
pub mod jbl;
pub mod logitech;
pub mod logitech_g435_0adf;
pub mod maono;
pub mod mchose_headset;
pub mod moondrop;
pub mod plantronics;
pub mod playstation;
pub mod razer;
pub mod razer_headset;
pub mod rog;
pub mod sony_inzone;
pub mod steam_controller;
pub mod steelseries;
pub mod steelseries_elite;
pub mod switch_pro;

fn product(c: &HidCollection, fallback: &str) -> String {
    if c.product.is_empty() {
        fallback.to_owned()
    } else {
        c.product.clone()
    }
}

/// One absolute timeout for a transaction, including unrelated input reports.
struct Deadline(Instant);
impl Deadline {
    fn new(ms: u32) -> Self {
        Self(Instant::now() + Duration::from_millis(u64::from(ms)))
    }
    fn remaining(&self) -> Option<u32> {
        let duration = self.0.checked_duration_since(Instant::now())?;
        Some(duration.as_millis().max(1).min(u128::from(u32::MAX)) as u32)
    }
}

fn read_matching<T>(
    d: &mut dyn HidIo,
    ms: u32,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    let end = Deadline::new(ms);
    while let Some(left) = end.remaining() {
        let r = d.read(left).ok()?;
        if let Some(value) = parse(&r) {
            return Some(value);
        }
    }
    None
}

fn path_hash(path: &str) -> u32 {
    path.encode_utf16().fold(2_166_136_261, |hash, ch| {
        (hash ^ u32::from(ch)).wrapping_mul(16_777_619)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod test_support;

// Stable registry names mirror the upstream driver source names.
pub use alienware::poll as poll_alienware;
pub use astro::poll as poll_astro;
pub use audeze::poll as poll_audeze;
pub use barracuda_pro::poll as poll_barracuda_pro;
pub use beitong::poll as poll_beitong;
pub use corsair::poll as poll_corsair;
pub use eightbitdo::poll as poll_eightbitdo;
pub use flydigi::poll as poll_flydigi;
pub use flydigi_apex6::poll as poll_flydigi_apex6;
pub use flydigi_dock::poll as poll_flydigi_dock;
pub use fractal::poll as poll_fractal;
pub use gamesir::poll as poll_gamesir;
pub use gamesir::poll_cyclone as poll_gamesir_cyclone;
pub use hyperx::poll as poll_hyperx;
pub use jabra::poll as poll_jabra;
pub use jbl::poll as poll_jbl;
pub use logitech::poll as poll_logitech;
pub use logitech_g435_0adf::poll as poll_logitech_g435_0adf;
pub use maono::poll as poll_maono;
pub use mchose_headset::poll as poll_mchose_headset;
pub use moondrop::poll as poll_moondrop;
pub use plantronics::poll as poll_plantronics;
pub use playstation::poll as poll_playstation;
pub use razer::poll as poll_razer;
pub use razer_headset::poll as poll_razer_headset;
pub use rog::poll as poll_rog;
pub use sony_inzone::poll as poll_sony_inzone;
pub use steam_controller::poll as poll_steam_controller;
pub use steelseries::poll as poll_steelseries;
pub use steelseries_elite::poll as poll_steelseries_elite;
pub use switch_pro::poll as poll_switch_pro;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod transport_tests;

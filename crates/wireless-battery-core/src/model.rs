//! Poll orchestration and input validation shared by the CLI and native UI.
use crate::{
    device::{DeviceStatus, DriverMemory, PollContext},
    hid::HidBackend,
};
use std::{collections::BTreeSet, io, time::Instant};

/// Strict VID:PID parsing: malformed or overflowing IDs never wrap to another device.
///
/// Commas, semicolons and whitespace separate hexadecimal pairs. Duplicate pairs are
/// removed. Invalid entries are ignored, while valid entries remain effective.
///
/// ```
/// use std::collections::BTreeSet;
/// use wireless_battery::model::parse_ignored;
///
/// let ignored = parse_ignored("046D:C547, 28bd:0947; 046d:c547 1046d:C547 invalid");
/// assert_eq!(ignored, BTreeSet::from([(0x046d, 0xc547), (0x28bd, 0x0947)]));
/// ```
pub fn parse_ignored(text: &str) -> BTreeSet<(u16, u16)> {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter_map(|item| {
            let (vid, pid) = item.split_once(':')?;
            if vid.is_empty() || pid.is_empty() || vid.len() > 4 || pid.len() > 4 {
                return None;
            }
            Some((
                u16::from_str_radix(vid, 16).ok()?,
                u16::from_str_radix(pid, 16).ok()?,
            ))
        })
        .collect()
}

/// Polls devices through one transport backend and owns their protocol state.
///
/// Each engine keeps its own handles and caches. Its [`Self::ignored`] device pairs
/// are removed before vendor drivers can open their HID collections. Native Windows
/// system sources remain disabled until explicitly enabled with `with_native`.
pub struct Engine<B> {
    backend: B,
    native: bool,
    memory: DriverMemory,
    start: Instant,
    pub ignored: BTreeSet<(u16, u16)>,
    #[cfg(windows)]
    sources: crate::platform::NativeSources,
}
impl<B: HidBackend> Engine<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            native: false,
            memory: DriverMemory::default(),
            start: Instant::now(),
            ignored: BTreeSet::new(),
            #[cfg(windows)]
            sources: crate::platform::NativeSources::default(),
        }
    }
    /// Enable native Windows system sources on the dedicated polling thread.
    #[cfg(windows)]
    pub fn with_native(mut self) -> Self {
        self.native = true;
        self
    }
    pub fn poll(&mut self) -> io::Result<Vec<DeviceStatus>> {
        let all_collections = self.backend.enumerate()?;
        let colls = all_collections
            .iter()
            .filter(|c| !self.ignored.contains(&(c.vid, c.pid)))
            .cloned()
            .collect();
        let mut ctx = PollContext {
            colls,
            ignored: &self.ignored,
            claimed: BTreeSet::new(),
            bt_containers: BTreeSet::new(),
            out: Vec::new(),
            backend: &self.backend,
            memory: &mut self.memory,
            now_ms: self.start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
        };
        crate::drivers::poll(&mut ctx, self.native);
        #[cfg(windows)]
        if self.native {
            self.sources.poll(&mut ctx, &self.ignored, &all_collections);
        } else {
            crate::drivers::poll_tail(&mut ctx);
        }
        #[cfg(not(windows))]
        crate::drivers::poll_tail(&mut ctx);
        Ok(ctx.out)
    }
    pub fn collections(&self) -> io::Result<Vec<crate::hid::HidCollection>> {
        self.backend.enumerate()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        device::{DeviceKind, DeviceStatus},
        hid::{AccessMode, HidCollection, HidIo},
    };
    use proptest::prelude::*;
    #[test]
    fn ignore_is_strict_and_deduplicated() {
        assert_eq!(
            parse_ignored("046D:C547, 28bd:0947;046d:c547 bad 1046d:C547"),
            BTreeSet::from([(0x046d, 0xc547), (0x28bd, 0x947)])
        );
    }
    struct Ignored;
    impl HidBackend for Ignored {
        fn enumerate(&self) -> io::Result<Vec<HidCollection>> {
            Ok(vec![HidCollection {
                vid: 0x046d,
                pid: 0xc547,
                ..Default::default()
            }])
        }
        fn open(&self, _: &HidCollection, _: AccessMode) -> io::Result<Box<dyn HidIo>> {
            panic!("ignored hardware must never be opened by a driver")
        }
    }
    #[test]
    fn ignored_products_are_removed_before_any_driver() {
        let mut engine = Engine::new(Ignored);
        engine.ignored.insert((0x046d, 0xc547));
        assert!(engine.poll().unwrap().is_empty());
    }
    #[test]
    fn unknown_is_distinct_from_zero() {
        let mut status = DeviceStatus::new("a", "A", DeviceKind::Mouse);
        let json = serde_json::to_value(&status).unwrap();
        assert!(json["percent"].is_null());
        status.percent = Some(0);
        assert_eq!(serde_json::to_value(&status).unwrap()["percent"], 0);
    }
    proptest! {
        #[test]
        fn range_scaling_stays_bounded(v in any::<i32>(), lo in any::<i32>(), hi in any::<i32>()) {
            prop_assert!(crate::hid::map_to100(v,lo,hi)<=100);
        }
        #[test]
        fn ignored_parser_never_panics(s in ".*") {let _=parse_ignored(&s);}
    }
}

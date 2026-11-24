//! Copy-only C ABI. The adapter never receives pointers to mutable Rust-owned strings.
use crate::{config::SLOT_COUNT, model::SlotView};

pub const ABI_VERSION: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WbSlot {
    // Stable device identity so the adapter can toggle per-device visibility.
    pub key: [u16; 256],
    pub name: [u16; 128],
    pub label: [u16; 64],
    pub value: [u16; 48],
    pub percent: i32,
    pub flags: u32,
    // DeviceKind as u8: 1 mouse, 2 headset, 3 keyboard, 4 gamepad (0 unknown).
    pub kind: u32,
}

impl Default for WbSlot {
    fn default() -> Self {
        Self {
            key: [0; 256],
            name: [0; 128],
            label: [0; 64],
            value: [0; 48],
            percent: -1,
            flags: 0,
            kind: 0,
        }
    }
}

impl From<&SlotView> for WbSlot {
    fn from(view: &SlotView) -> Self {
        let mut slot = Self {
            percent: view.percent.map_or(-1, i32::from),
            flags: view.flags,
            kind: view.kind,
            ..Self::default()
        };
        write_text(&mut slot.key, &view.key);
        write_text(&mut slot.name, &view.name);
        write_text(&mut slot.label, &view.label);
        write_text(&mut slot.value, &view.value);
        slot
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WbSnapshot {
    pub abi_version: u32,
    pub slot_count: u32,
    pub revision: u64,
    pub slots: [WbSlot; SLOT_COUNT],
    pub tooltip: [u16; 4096],
    pub error: [u16; 512],
}

impl Default for WbSnapshot {
    fn default() -> Self {
        Self {
            abi_version: ABI_VERSION,
            slot_count: SLOT_COUNT as u32,
            revision: 0,
            slots: [WbSlot::default(); SLOT_COUNT],
            tooltip: [0; 4096],
            error: [0; 512],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WbOptions {
    pub abi_version: u32,
    pub poll_interval_secs: u32,
    pub preview: u32,
    /// 1 = draw the percent text inside each tile, 0 = icon only.
    pub show_percent: u32,
}

impl Default for WbOptions {
    fn default() -> Self {
        Self {
            abi_version: ABI_VERSION,
            poll_interval_secs: 60,
            preview: 0,
            show_percent: 0,
        }
    }
}

/// Write a terminated UTF-16 string without cutting a surrogate pair in half.
pub fn write_text<const N: usize>(destination: &mut [u16; N], value: &str) {
    destination.fill(0);
    let mut at = 0;
    for character in value.chars() {
        let character = if character == '\0' {
            '\u{fffd}'
        } else {
            character
        };
        let mut units = [0; 2];
        let encoded = character.encode_utf16(&mut units);
        if at + encoded.len() >= N {
            break;
        }
        destination[at..at + encoded.len()].copy_from_slice(encoded);
        at += encoded.len();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn abi_layout_is_fixed_and_matches_the_cpp_header() {
        assert_eq!(std::mem::size_of::<WbSlot>(), 1004);
        assert_eq!(std::mem::size_of::<WbSnapshot>(), 25_296);
        assert_eq!(std::mem::size_of::<WbOptions>(), 16);
        assert_eq!(std::mem::offset_of!(WbSnapshot, slots), 16);
        assert_eq!(std::mem::offset_of!(WbSnapshot, tooltip), 16_080);
    }

    #[test]
    fn utf16_output_is_terminated_and_never_contains_partial_surrogates() {
        let mut three = [9; 3];
        write_text(&mut three, "🎮x");
        assert_eq!(String::from_utf16(&three[..2]).unwrap(), "🎮");
        assert_eq!(three[2], 0);
        let mut two = [9; 2];
        write_text(&mut two, "🎮");
        assert_eq!(two, [0, 0]);
        write_text(&mut three, "a\0b");
        assert_eq!(three, ['a' as u16, 0xfffd, 0]);
        write_text(&mut [0u16; 0], "valid zero-capacity buffer");
    }
}

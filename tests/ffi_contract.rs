//! Exercise the exported Rust C ABI with valid aligned storage and hostile sizes.
use std::mem::size_of;
use traffic_monitor_battery_plugin::{
    abi::{ABI_VERSION, WbOptions, WbSnapshot, write_text},
    wb_copy_snapshot, wb_get_options, wb_set_config_dir, wb_set_options,
};

const CANARY: u64 = 0xa55a_c33c_9669_f00f;
const GUARD_WORDS: usize = 4;

#[test]
fn rejected_ffi_output_sizes_preserve_every_byte_and_success_preserves_canaries() {
    let snapshot_words = size_of::<WbSnapshot>().div_ceil(size_of::<u64>());
    let mut storage = vec![CANARY; snapshot_words + 2 * GUARD_WORDS];
    for size in [
        0,
        1,
        size_of::<WbSnapshot>() - 1,
        size_of::<WbSnapshot>() + 1,
        usize::MAX,
    ] {
        // SAFETY: the allocation is aligned for WbSnapshot and has enough live
        // storage. Rejected sizes must not read/write beyond the supplied pointer.
        let result =
            unsafe { wb_copy_snapshot(storage.as_mut_ptr().add(GUARD_WORDS).cast(), size) };
        assert_eq!(result, 1, "wrong output size {size} was not rejected");
        assert!(storage.iter().all(|word| *word == CANARY));
    }
    // SAFETY: the pointer is aligned, writable, and holds one complete snapshot.
    let output = unsafe { storage.as_mut_ptr().add(GUARD_WORDS).cast::<WbSnapshot>() };
    assert_eq!(
        unsafe { wb_copy_snapshot(output, size_of::<WbSnapshot>()) },
        0
    );
    assert_eq!(&storage[..GUARD_WORDS], &[CANARY; GUARD_WORDS]);
    assert_eq!(
        &storage[GUARD_WORDS + snapshot_words..],
        &[CANARY; GUARD_WORDS]
    );
    // SAFETY: a successful export initialized every field of this copy-only ABI.
    let snapshot = unsafe { output.read() };
    assert_eq!(snapshot.abi_version, ABI_VERSION);
    assert_eq!(snapshot.slot_count, 16);
    for slot in &snapshot.slots {
        assert_eq!(
            slot.percent, -1,
            "startup must not fabricate a measured zero"
        );
        assert_eq!(slot.value[0], '—' as u16);
        assert_eq!(slot.value[1], 0);
    }

    let option_words = size_of::<WbOptions>().div_ceil(size_of::<u64>());
    let mut storage = vec![CANARY; option_words + 2 * GUARD_WORDS];
    for size in [
        0,
        1,
        size_of::<WbOptions>() - 1,
        size_of::<WbOptions>() + 1,
        usize::MAX,
    ] {
        // SAFETY: aligned, writable storage; a size mismatch must not modify it.
        let result = unsafe { wb_get_options(storage.as_mut_ptr().add(GUARD_WORDS).cast(), size) };
        assert_eq!(result, 1);
        assert!(storage.iter().all(|word| *word == CANARY));
    }
    // SAFETY: aligned allocation contains a full WbOptions plus both red zones.
    let output = unsafe { storage.as_mut_ptr().add(GUARD_WORDS).cast::<WbOptions>() };
    assert_eq!(unsafe { wb_get_options(output, size_of::<WbOptions>()) }, 0);
    assert_eq!(&storage[..GUARD_WORDS], &[CANARY; GUARD_WORDS]);
    assert_eq!(
        &storage[GUARD_WORDS + option_words..],
        &[CANARY; GUARD_WORDS]
    );
    // SAFETY: the successful getter initialized the complete value.
    assert_eq!(unsafe { output.read() }, WbOptions::default());
}

#[test]
fn malformed_options_and_utf16_paths_do_not_change_configuration() {
    let before = WbOptions::default();
    let invalid = [
        WbOptions {
            abi_version: 0,
            ..before
        },
        WbOptions {
            abi_version: ABI_VERSION + 1,
            ..before
        },
        WbOptions {
            preview: 2,
            ..before
        },
        WbOptions {
            reserved: 1,
            ..before
        },
    ];
    for options in invalid {
        // SAFETY: each input is an aligned, initialized options object.
        assert_eq!(
            unsafe { wb_set_options(&options, size_of::<WbOptions>()) },
            1
        );
    }
    for size in [
        0,
        size_of::<WbOptions>() - 1,
        size_of::<WbOptions>() + 1,
        usize::MAX,
    ] {
        // SAFETY: a valid object is passed; unsupported sizes are rejected first.
        assert_eq!(unsafe { wb_set_options(&before, size) }, 1);
    }
    for units in [&[0xd800][..], &[0xdc00], &[0xdc00, 0xd800], &[65, 0, 66]] {
        // SAFETY: the complete input slice is readable and correctly aligned.
        assert_eq!(unsafe { wb_set_config_dir(units.as_ptr(), units.len()) }, 1);
    }
    let too_long = vec![65; 32_768];
    // SAFETY: the whole over-limit input exists; rejection must precede path I/O.
    assert_eq!(
        unsafe { wb_set_config_dir(too_long.as_ptr(), too_long.len()) },
        1
    );
    let mut after = WbOptions::default();
    // SAFETY: output is writable and has the declared size and alignment.
    assert_eq!(
        unsafe { wb_get_options(&mut after, size_of::<WbOptions>()) },
        0
    );
    assert_eq!(before, after);
}

fn check_text<const N: usize>(input: &str) {
    let mut output = [0xffff; N];
    write_text(&mut output, input);
    if N == 0 {
        return;
    }
    assert_eq!(output[N - 1], 0, "terminator space is part of the ABI");
    let used = output.iter().position(|unit| *unit == 0).unwrap_or(N);
    assert!(output[used..].iter().all(|unit| *unit == 0));
    let decoded = String::from_utf16(&output[..used]);
    assert!(decoded.is_ok(), "truncation split a surrogate pair");
    let decoded = decoded.unwrap_or_default();
    let sanitized = input.replace('\0', "�");
    assert!(sanitized.starts_with(&decoded));
    if let Some(next) = sanitized[decoded.len()..].chars().next() {
        assert!(
            used + next.len_utf16() >= N,
            "a complete character was lost despite available room"
        );
    }
}

#[test]
fn utf16_boundary_truncation_is_valid_terminated_and_maximal() {
    let long = "🦀e\u{301}\0漢字".repeat(700);
    for text in [
        "",
        "\0",
        "ab\0cd",
        "🦀",
        "a🦀b",
        "e\u{301}漢字",
        long.as_str(),
    ] {
        check_text::<0>(text);
        check_text::<1>(text);
        check_text::<2>(text);
        check_text::<3>(text);
        check_text::<4>(text);
        check_text::<5>(text);
        check_text::<48>(text);
        check_text::<64>(text);
        check_text::<128>(text);
        check_text::<512>(text);
        check_text::<4096>(text);
    }
}

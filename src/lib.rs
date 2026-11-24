//! Wireless batteries as native TrafficMonitor items.
//!
//! TrafficMonitor owns rendering and layout. Rust owns discovery, stable device slots,
//! configuration and a background polling worker. The small MSVC adapter implements the
//! upstream C++ interfaces, exchanging bounded UTF-16 copies through this C ABI.
pub mod abi;
pub mod config;
#[cfg(windows)]
mod device_events;
pub mod model;
mod runtime;

use abi::{ABI_VERSION, WbOptions, WbSnapshot};
use runtime::{Error, RUNTIME, Runtime};
use std::{
    mem::size_of,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
};

const OK: i32 = 0;
const INVALID: i32 = 1;
const NOT_READY: i32 = 2;
const IO_ERROR: i32 = 3;
const PANIC: i32 = 4;

fn global() -> &'static Runtime {
    RUNTIME.get_or_init(Runtime::default)
}

fn boundary(operation: impl FnOnce() -> Result<(), Error>) -> i32 {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(())) => OK,
        Ok(Err(error)) => {
            let code = match &error {
                Error::Invalid(_) => INVALID,
                Error::NotReady(_) => NOT_READY,
                Error::Io(_) => IO_ERROR,
            };
            if let Some(runtime) = RUNTIME.get() {
                runtime.record_error(error.to_string());
            }
            code
        }
        Err(_) => {
            if let Some(runtime) = RUNTIME.get() {
                runtime.record_error("A plugin operation panicked; restart TrafficMonitor");
            }
            PANIC
        }
    }
}

/// Copy a complete snapshot. Strings are always terminated, including unknown readings.
///
/// # Safety
/// `output` must be writable and aligned for one WbSnapshot. `output_size` must equal
/// its size. A null pointer or wrong size is rejected without writing to the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wb_copy_snapshot(output: *mut WbSnapshot, output_size: usize) -> i32 {
    boundary(|| {
        if output.is_null() || output_size != size_of::<WbSnapshot>() {
            return Err(Error::Invalid("invalid snapshot output buffer".into()));
        }
        let snapshot = global().snapshot();
        // SAFETY: the caller supplies a writable aligned buffer of the checked size.
        unsafe {
            output.write(snapshot);
        }
        Ok(())
    })
}

/// Start the pinned polling worker if necessary; later calls do not force extra scans.
#[unsafe(no_mangle)]
pub extern "C" fn wb_tick() -> i32 {
    boundary(|| global().tick(false))
}

/// Request a new scan. Concurrent requests coalesce instead of queueing device writes.
#[unsafe(no_mangle)]
pub extern "C" fn wb_refresh() -> i32 {
    boundary(|| global().tick(true))
}

/// Set the absolute configuration directory provided by TrafficMonitor.
///
/// # Safety
/// `path` must point to `path_len` readable UTF-16 code units (excluding the terminator).
/// Length is bounded to 32,767 units, UTF-16 must be valid, and embedded NULs are rejected.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wb_set_config_dir(path: *const u16, path_len: usize) -> i32 {
    boundary(|| {
        if path.is_null() || path_len == 0 || path_len > 32_767 {
            return Err(Error::Invalid(
                "invalid configuration directory buffer".into(),
            ));
        }
        // SAFETY: readable UTF-16 storage of the checked length is the caller's contract.
        let units = unsafe { std::slice::from_raw_parts(path, path_len) };
        if units.contains(&0) {
            return Err(Error::Invalid(
                "configuration path contains an embedded NUL".into(),
            ));
        }
        let path = String::from_utf16(units)
            .map_err(|_| Error::Invalid("configuration path is not valid UTF-16".into()))?;
        global().configure(PathBuf::from(path))
    })
}

/// Copy current options without exposing Rust-owned memory.
///
/// # Safety
/// `output` must be writable and aligned for one WbOptions; size must match exactly.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wb_get_options(output: *mut WbOptions, output_size: usize) -> i32 {
    boundary(|| {
        if output.is_null() || output_size != size_of::<WbOptions>() {
            return Err(Error::Invalid("invalid options output buffer".into()));
        }
        let options = global().options()?;
        // SAFETY: writable storage of the checked size is the caller's contract.
        unsafe {
            output.write(options);
        }
        Ok(())
    })
}

/// Validate and atomically persist options before applying them to the worker.
///
/// # Safety
/// `input` must be readable and aligned for one WbOptions; size must match exactly.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wb_set_options(input: *const WbOptions, input_size: usize) -> i32 {
    boundary(|| {
        if input.is_null() || input_size != size_of::<WbOptions>() {
            return Err(Error::Invalid("invalid options input buffer".into()));
        }
        // SAFETY: readable storage of the checked size is the caller's contract.
        let options = unsafe { input.read() };
        if options.abi_version != ABI_VERSION || options.preview > 1 || options.show_percent > 1 {
            return Err(Error::Invalid(
                "unsupported options ABI or option flags".into(),
            ));
        }
        global().set_options(options)
    })
}

/// Show or hide one device by its stable key (from WbSlot.key).
///
/// # Safety
/// `key` must point to `key_len` readable UTF-16 code units (excluding the terminator).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wb_set_device_visible(
    key: *const u16,
    key_len: usize,
    visible: u8,
) -> i32 {
    boundary(|| {
        if key.is_null() || key_len == 0 || key_len > 32_767 || visible > 1 {
            return Err(Error::Invalid("invalid device visibility arguments".into()));
        }
        // SAFETY: readable UTF-16 storage of the checked length is the caller's contract.
        let units = unsafe { std::slice::from_raw_parts(key, key_len) };
        if units.contains(&0) {
            return Err(Error::Invalid("device key contains an embedded NUL".into()));
        }
        let key = String::from_utf16(units)
            .map_err(|_| Error::Invalid("device key is not valid UTF-16".into()))?;
        let mut hidden = global().hidden_keys()?;
        if visible != 0 {
            hidden.retain(|existing| existing != &key);
        } else if !hidden.contains(&key) {
            hidden.push(key);
        }
        global().set_hidden(&hidden)
    })
}

/// Clear saved slot assignments only when the user explicitly requests reassignment.
#[unsafe(no_mangle)]
pub extern "C" fn wb_reset_bindings() -> i32 {
    boundary(|| global().reset_bindings())
}

/// Stop the background worker so the host can unload/reload the DLL.
#[unsafe(no_mangle)]
pub extern "C" fn wb_shutdown() {
    if let Some(runtime) = RUNTIME.get() {
        runtime.shutdown();
    }
}

#[cfg(windows)]
unsafe extern "C" {
    fn wb_plugin_instance() -> *mut std::ffi::c_void;
}

/// TrafficMonitor's required entry point; the C++ compiler owns its actual C++ ABI.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn TMPluginGetInstance() -> *mut std::ffi::c_void {
    // No hardware, threads, files or Rust singleton initialization occurs here.
    // SAFETY: the linked MSVC adapter returns its process-lifetime singleton and is noexcept.
    unsafe { wb_plugin_instance() }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn invalid_ffi_buffers_are_rejected_before_dereference() {
        // SAFETY: null/wrong-size inputs must be rejected before dereferencing them.
        unsafe {
            assert_eq!(
                wb_copy_snapshot(std::ptr::null_mut(), size_of::<WbSnapshot>()),
                INVALID
            );
            assert_eq!(
                wb_get_options(std::ptr::null_mut(), size_of::<WbOptions>()),
                INVALID
            );
            assert_eq!(
                wb_set_options(std::ptr::null(), size_of::<WbOptions>()),
                INVALID
            );
            assert_eq!(wb_set_config_dir(std::ptr::null(), 1), INVALID);
            let mut output = WbOptions {
                abi_version: 99,
                ..WbOptions::default()
            };
            assert_eq!(wb_get_options(&mut output, 0), INVALID);
            assert_eq!(output.abi_version, 99);
            let malformed = [0xd800];
            assert_eq!(
                wb_set_config_dir(malformed.as_ptr(), malformed.len()),
                INVALID
            );
        }
    }

    #[test]
    fn panic_cannot_cross_the_c_boundary() {
        assert_eq!(
            boundary(|| panic!("intentional containment control")),
            PANIC
        );
        assert_eq!(boundary(|| Ok(())), OK);
    }

    #[test]
    fn startup_snapshot_is_well_formed_without_hardware() {
        let snapshot = Runtime::default().snapshot();
        assert_eq!(snapshot.abi_version, ABI_VERSION);
        assert_eq!(snapshot.slot_count, 16);
        assert_eq!(snapshot.slots[0].percent, -1);
        assert_eq!(snapshot.slots[0].value[0], '—' as u16);
        assert_eq!(snapshot.slots[0].value[1], 0);
    }
}

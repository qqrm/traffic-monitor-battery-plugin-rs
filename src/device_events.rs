//! Windows device-arrival notifications on a dedicated, process-lifetime thread.
//!
//! A message-only window receives `WM_DEVICECHANGE` for HID interface arrival and
//! removal and turns it into a forced poll. This only removes the polling-interval
//! latency: the notification carries no battery level, so the level still comes
//! from the normal HID engine on the polling worker. Nothing is created in DllMain
//! or on TrafficMonitor's UI thread, and the worker is never joined from a callback.
#![cfg(windows)]

use std::{
    cell::RefCell,
    ffi::c_void,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    thread,
};
use windows_sys::{
    Win32::{
        Foundation::{GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE,
            DBT_DEVTYP_DEVICEINTERFACE, DEV_BROADCAST_DEVICEINTERFACE_W,
            DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
            GetMessageW, HWND_MESSAGE, MSG, PostQuitMessage, RegisterClassW,
            RegisterDeviceNotificationW, TranslateMessage, UnregisterDeviceNotification,
            WM_DESTROY, WM_DEVICECHANGE, WNDCLASSW,
        },
    },
    core::GUID,
};

/// The subset of worker state a notification needs. Kept separate so the
/// polling worker and the notifier never contend for the same mutex.
#[derive(Clone)]
pub(crate) struct NotifierState {
    pub force: Arc<AtomicBool>,
    pub wake: SyncSender<()>,
}

thread_local! {
    static ACTIVE: RefCell<Option<NotifierState>> = const { RefCell::new(None) };
}

fn set_error(error: &Mutex<String>, message: impl Into<String>) {
    if let Ok(mut slot) = error.lock() {
        *slot = message.into();
    }
}

fn signal_arrival(state: &NotifierState) {
    state.force.store(true, Ordering::Release);
    // Capacity one is deliberate: a channel that is already full means a scan
    // is pending, so a burst of arrivals coalesces into one wake-up.
    let _ = state.wake.try_send(());
}

// GUID_DEVINTERFACE_HID {4d1e55b2-f16f-11cf-88cb-001111000030}
const GUID_DEVINTERFACE_HID: GUID = GUID {
    data1: 0x4d1e_55b2,
    data2: 0xf16f,
    data3: 0x11cf,
    data4: [0x88, 0xcb, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30],
};

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Win32 calls a window procedure with a valid HWND and message
    // parameters; all state lives in this thread's thread_local storage.
    unsafe {
        match message {
            WM_DEVICECHANGE
                if matches!(wparam as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE) =>
            {
                ACTIVE.with(|slot| {
                    if let Some(state) = slot.borrow().as_ref() {
                        signal_arrival(state);
                    }
                });
                1
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn run(state: NotifierState, error: Arc<Mutex<String>>, window_slot: Arc<Mutex<Option<usize>>>) {
    // A per-process class name avoids a collision if another copy of the DLL
    // happens to be loaded in the same session.
    let class_name: Vec<u16> = format!("TmBatteryDeviceNotify-{}", std::process::id())
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: every structure is zero-initialized and every pointer is either
    // a valid null, a live local slice, or the module handle of this process.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.lpszClassName = class_name.as_ptr();
        if RegisterClassW(&class) == 0 {
            set_error(&error, format!("RegisterClassW failed: {}", GetLastError()));
            return;
        }
        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            set_error(
                &error,
                format!(
                    "Notification window could not be created: {}",
                    GetLastError()
                ),
            );
            return;
        }
        if let Ok(mut slot) = window_slot.lock() {
            *slot = Some(window as usize);
        }
        let mut filter: DEV_BROADCAST_DEVICEINTERFACE_W = std::mem::zeroed();
        filter.dbcc_size = std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32;
        filter.dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE;
        filter.dbcc_classguid = GUID_DEVINTERFACE_HID;
        // Install the state before registering so no arrival can be missed in
        // the gap between the two calls.
        ACTIVE.with(|slot| *slot.borrow_mut() = Some(state));
        let notification = RegisterDeviceNotificationW(
            window as HANDLE,
            &filter as *const DEV_BROADCAST_DEVICEINTERFACE_W as *const c_void,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        if notification.is_null() {
            ACTIVE.with(|slot| *slot.borrow_mut() = None);
            set_error(
                &error,
                format!("RegisterDeviceNotificationW failed: {}", GetLastError()),
            );
            DestroyWindow(window);
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        ACTIVE.with(|slot| *slot.borrow_mut() = None);
        if let Ok(mut slot) = window_slot.lock() {
            *slot = None;
        }
        UnregisterDeviceNotification(notification);
        DestroyWindow(window);
    }
}

/// Start the notifier. Failure degrades to interval-only polling; it must never
/// prevent the polling worker from starting.
pub(crate) fn spawn(
    state: NotifierState,
    error: Arc<Mutex<String>>,
    window_slot: Arc<Mutex<Option<usize>>>,
) -> io::Result<thread::JoinHandle<()>> {
    let wait_slot = Arc::clone(&window_slot);
    let handle = thread::Builder::new()
        .name("tm-battery-devnotify".into())
        .spawn(move || {
            let report = Arc::clone(&error);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(state, error, window_slot)
            }));
            if result.is_err() {
                set_error(&report, "Device notification thread panicked");
            }
        })?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        if let Ok(slot) = wait_slot.lock() {
            if slot.is_some() {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(handle)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn arrivals_force_a_scan_and_coalesce_into_one_wakeup() {
        let force = Arc::new(AtomicBool::new(false));
        let (wake, receiver) = mpsc::sync_channel(1);
        let state = NotifierState {
            force: Arc::clone(&force),
            wake,
        };
        signal_arrival(&state);
        signal_arrival(&state);
        assert!(force.load(Ordering::Acquire));
        assert!(receiver.try_recv().is_ok());
        assert!(receiver.try_recv().is_err());
    }
}

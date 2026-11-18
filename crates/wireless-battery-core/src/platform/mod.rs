//! Native Windows backends. Protocol logic remains portable and independently testable.
pub mod airpods;
pub mod bluetooth;
pub mod galaxy_buds;
pub mod headsetcontrol;
pub mod hid;
pub mod serial;
pub mod xinput;
use crate::device::PollContext;
use std::collections::BTreeSet;
pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
pub fn from_wide(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|&v| v == 0).unwrap_or(value.len())])
}
#[derive(Default)]
pub struct NativeSources {
    airpods: airpods::AirPods,
    headsets: headsetcontrol::HeadsetControl,
}
impl NativeSources {
    pub fn poll(
        &mut self,
        ctx: &mut PollContext<'_>,
        ignored: &BTreeSet<(u16, u16)>,
        all_collections: &[crate::hid::HidCollection],
    ) {
        // The BLE watcher remains active between polls. Keep the polling thread's WinRT
        // apartment alive until that thread exits, rather than uninitializing it every minute.
        APARTMENT.with(|_| {
            self.airpods.poll(ctx);
            crate::drivers::system::phonelink::poll(ctx);
            galaxy_buds::poll(ctx);
            crate::drivers::poll_tail(ctx);
            self.headsets.poll(ctx, ignored);
            bluetooth::poll(ctx, ignored, all_collections);
            bluetooth::poll_generic_hid(ctx);
            xinput::poll(ctx);
        });
    }
}

struct Apartment(bool);
thread_local! {
    static APARTMENT: Apartment = Apartment::new();
}
impl Apartment {
    fn new() -> Self {
        Self(
            unsafe {
                windows::Win32::System::WinRT::RoInitialize(
                    windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
                )
            }
            .is_ok(),
        )
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                windows::Win32::System::WinRT::RoUninitialize();
            }
        }
    }
}

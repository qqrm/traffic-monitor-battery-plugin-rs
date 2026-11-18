//! Wireless battery protocol engine and native Windows transports.
//!
//! Extracted without protocol changes from wireless-device-battery-monitor-rs.
pub mod device;
pub mod drivers;
pub mod hid;
pub mod model;
#[cfg(windows)]
pub mod platform;

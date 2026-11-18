# Repository Agent Instructions

Build a native TrafficMonitor plugin. TrafficMonitor owns all taskbar placement, drawing,
theme, fonts and item visibility. Never create a standalone taskbar overlay or start the
old wireless-battery application from this plugin.

Keep the device engine in Rust. Use the upstream, pinned TrafficMonitor C++ interface
and a minimal MSVC adapter; do not invent Rust C++ vtables. Bound every FFI buffer and
contain errors/panics at the C boundary. Keep HID polling off the host UI/monitor thread.
Document DLL and worker lifetime; never wait for a worker from DllMain.

Preserve protocol report IDs, timeouts, reply validation, collection filters, allowlists,
and claiming order inherited from wireless-device-battery-monitor-rs. No new hardware
write/configuration commands just for testing. Keep GPL and third-party provenance.

Use isolated task branches/worktrees and separate Cargo target directories. Pin Actions,
Rust and Cargo.lock. Before integration run fmt, Clippy with warnings denied, unit tests,
docs, dependency/license/security checks, and native Windows acceptance with the actual
TrafficMonitor host and the packaged DLL. A harness alone is not a host integration test;
fixtures are not physical-device validation. Merge through a PR after ci-gate and
workflow-security-gate pass for its current revision.

Project workflow conventions follow qqrm-labs/template-project-rs and Windows validation
follows qqrm/rust-switcher-rs. Prefer small, explicit modules, typed state and useful tests.
Do not add advisory ignores, blanket lint allowances, or continue-on-error to force green.

Release archives must include the exact validated DLL, source revision, checksums,
license/third-party notices and installation instructions. A DLL plugin is installed into
TrafficMonitor/plugins; do not claim that cargo install installs a plugin.

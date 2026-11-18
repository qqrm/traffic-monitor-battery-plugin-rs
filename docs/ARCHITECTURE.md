# Architecture

## Ownership

TrafficMonitor owns the taskbar window and all drawing, font, theme, width,
ordering and item-visibility decisions. The plugin supplies 16 ordinary
`IPluginItem` instances with stable IDs. `IsCustomDraw()` is false: there is no
second compositor, Explorer overlay or independent taskbar-positioning code.

`native/plugin.cpp` implements the official API 7 C++ interfaces using MSVC.
The compiler generates the actual C++ ABI, virtual tables and calling
conventions. Rust exports `TMPluginGetInstance`, which returns the adapter's
stable singleton. The adapter calls a bounded C interface in Rust; Rust never
pretends its trait objects are C++ interface objects.

`crates/wireless-battery-core` contains the inherited protocol engine and Windows
transports. It does not depend on TrafficMonitor, the plugin options dialog or
taskbar placement. The plugin model adds stable slot assignments and presentation
of unknown, empty, charging, asleep and unavailable readings.

## Polling and snapshots

The native engine and its handles belong to one worker thread. That thread keeps
the Windows/WinRT state alive across polls. Host `DataRequired` calls only schedule
work and read cached state; repeated requests are coalesced. The host never waits
for a receiver timeout or Bluetooth discovery while drawing its panel.

The C boundary copies complete fixed-capacity UTF-16 snapshots. Pointers to Rust
strings or mutable vectors never escape. Structure sizes and ABI versions are
checked. Unknown percentages use an explicit sentinel rather than pretending to
be 0%. FFI failures preserve an error report and cannot unwind into the C++ host.

Slots are assigned using stable device identities. Disappearance marks a reading
unavailable; it does not reuse an occupied slot. Assignments survive restart and
are reset only by the explicit options action. This keeps TrafficMonitor's saved
visibility and ordering attached to the same devices.

## DLL lifetime

TrafficMonitor's API has no plugin shutdown callback. Its plugin manager frees
modules at process shutdown. A polling thread must not continue executing code
after Windows has unmapped its DLL, and joining it from DllMain risks the loader
lock. Before starting the worker, the plugin pins its own module with
`GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS)`.
The module remains resident until the host exits. No worker wait, hardware access
or Rust runtime initialization happens in DllMain. Updating or removing the DLL
therefore requires exiting TrafficMonitor; hot unloading is deliberately absent.

## Configuration and preview

TrafficMonitor supplies the plugin configuration directory through
`OnExtenedInfo(EI_CONFIG_DIR, ...)`. The plugin stores its JSON settings there and
saves atomically. The native options dialog is owned by the TrafficMonitor parent
window and uses standard keyboard-accessible Win32 controls.

Preview is a deliberate user option, off by default. The production DLL can show
example devices for checking the host layout, with `Demo` readings and an explicit
tooltip. CI uses that mode to test the exact release DLL's host integration, then
tests normal mode independently. Preview evidence never counts as physical-device
validation.

## Distribution boundary

The release ZIP contains the plugin DLL directly under `plugins`. Its documents,
licenses, notices, build identity and bundled HeadsetControl source archive are
namespaced under `plugins/traffic-monitor-battery`, preserving the host's own
documents during extraction. The optional pinned HeadsetControl executable sits
beside the host executable, where the device engine looks for it. The TrafficMonitor
executable is obtained separately by the user. CI downloads an official host archive
with an explicit SHA-256 pin for integration tests; the host is not redistributed
in plugin releases.

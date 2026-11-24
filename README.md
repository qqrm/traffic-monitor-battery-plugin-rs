# TrafficMonitor Battery Plugin

Wireless-device battery levels **inside TrafficMonitor's own taskbar panel**.
The plugin supplies normal display items; TrafficMonitor controls their placement,
font, color, background, spacing and visibility. It creates no taskbar overlay and
does not launch the standalone Wireless Device Battery Monitor.

The device engine is Rust. A small MSVC C++ adapter implements the official
TrafficMonitor plugin interface, using its MIT-licensed SDK. The complete plugin
ships as `traffic_monitor_battery_plugin.dll`.

The MSVC runtime is linked into the plugin so it does not require a separate
Visual C++ runtime installation. Native acceptance checks the DLL's imports.

## Install

Use **TrafficMonitor 1.86 x64** and the plugin's **Windows x86_64** release archive.
The plugin's architecture must match the host; the x64 DLL cannot load in an x86
or ARM64EC host.

1. Exit TrafficMonitor. Also exit the old standalone `wireless-battery.exe` and
   turn off its autostart if it was enabled; that separate application would still
   draw its own taskbar widget.
2. Download `traffic-monitor-battery-<version>-windows-x86_64.zip` from this
   [repository's Releases](https://github.com/qqrm/traffic-monitor-battery-plugin-rs/releases). Verify it against the attached `SHA256SUMS` if desired.
3. Extract the archive into the directory containing `TrafficMonitor.exe`, merging
   its `plugins` directory. The DLL belongs at
   `TrafficMonitor/plugins/traffic_monitor_battery_plugin.dll`. The optional
   `headsetcontrol.exe` fallback belongs beside `TrafficMonitor.exe`.
4. Restart TrafficMonitor. Open **Plugin Manager** from its context menu and
   confirm that **Wireless Battery** is loaded. The same dialog is also available
   through **Options → General Settings**.
5. Right-click TrafficMonitor's taskbar panel and open **Display Settings**. Select
   the Battery items you want alongside upload/download speed. TrafficMonitor's
   settings control their ordering and appearance.

The first available devices are assigned to stable Battery slots automatically.
Open the plugin's **Options** in Plugin Manager to see the slot-to-device mapping,
refresh readings, change the polling interval or reset the device slots.

For a manual build, copying just the DLL to `plugins` enables native device support.
HeadsetControl is an optional fallback for additional headsets. Keep the license
and third-party notices with any redistributed build.

The archive uses this layout relative to the TrafficMonitor directory:

| Path | Contents |
| --- | --- |
| `plugins/traffic_monitor_battery_plugin.dll` | Native plugin DLL |
| `plugins/traffic-monitor-battery/` | Plugin README, licenses, notices, build identity and HeadsetControl source archive |
| `headsetcontrol.exe` | Optional battery-query helper |

Plugin documents are kept in their own directory so extracting an update preserves
TrafficMonitor's README, licenses and other documents.

### Updating and uninstalling

Exit TrafficMonitor before replacing the DLL. Restart after installing the update.
To uninstall, exit TrafficMonitor and remove this DLL and the
`plugins/traffic-monitor-battery` documentation directory.
Remove the optional helper only if you installed it for this plugin and do not use
it elsewhere. The plugin does not create an autostart entry or install a service.

## Readings and settings

There are 16 stable display items, `qqrm.battery.01` through `qqrm.battery.16`.
TrafficMonitor enumerates plugin items when loading a DLL, so each slot keeps its
identity while devices connect, sleep and disconnect. A newly discovered device
fills an unused slot; a missing device does not silently give its slot to another
device. **Reset device slots** explicitly clears the assignments.

The plugin distinguishes a measured **0%** from an unknown reading. Charging,
sleeping and unavailable readings are represented explicitly. The tooltip includes
device names and status. Hardware polls run on a dedicated worker; host rendering
and `DataRequired` use cached snapshots instead of waiting for HID or Bluetooth.
On Windows, HID interface arrival and removal notifications request an immediate
re-poll, so a newly connected device does not have to wait for the whole interval.
The interval still refreshes levels that change with no device event; notifications
carry no battery reading of their own.

Options include:

- **Refresh now**: request an immediate background poll.
- **Poll every**: interval in seconds, from 5 to 3600; the default is 60.
- **Reset device slots**: deliberately assign the currently available devices anew.
- **Preview with example devices (demo)**: show deterministic example readings for
  checking layout without hardware. This is off by default. Preview readings and
  tooltips are visibly marked as demo data.

Configuration is stored as `traffic-monitor-battery.json` in the plugin settings
directory supplied by TrafficMonitor. Changes are saved atomically. A malformed
configuration produces an error instead of silently overwriting the original.

## Build from source

Install Rust **1.100.0** and Visual Studio Build Tools with the **Desktop development
with C++** workload and Windows SDK. Use the x64 MSVC Rust toolchain on Windows:

```powershell
gh repo clone qqrm/traffic-monitor-battery-plugin-rs
cd traffic-monitor-battery-plugin-rs
cargo build --release --locked
Copy-Item target/release/traffic_monitor_battery_plugin.dll C:/Tools/TrafficMonitor/plugins/
```

For a private repository, authenticate GitHub CLI before cloning.

The C++ adapter is compiled by `build.rs` through `cc`; a separate CMake or MFC
installation is not required. TrafficMonitor itself uses MFC, but its plugin ABI
does not require plugin implementations to use MFC.

`cargo install` installs Rust executable packages. This project is a DLL plugin,
so install the release archive or copy the DLL after `cargo build`; it is not a
crates.io executable package.

Portable protocol/model tests can run on Linux, but a Linux build is not an
installable TrafficMonitor plugin and does not verify Windows execution.

## Validation and development

```text
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo doc --locked --workspace --no-deps --all-features
cargo audit --deny warnings
cargo deny --locked check
cargo machete
```

The CI workflow builds the production MSVC DLL on `windows-2025`, exercises it
through an independent C++ ABI host, launches the official TrafficMonitor 1.86
binary with the plugin installed, captures native UI evidence, and repeats host
acceptance after extracting the release ZIP into a fresh path containing spaces.
Reports bind the source revision, host version and DLL checksum. Test fixtures
verify integration and rendering; they do not certify a physical peripheral.
Release assets include `trafficmonitor-with-batteries.png` and
`trafficmonitor-plugin-settings.png`, captured during that Windows acceptance run.
The example readings in these screenshots are visibly marked as demo data.

The workflow conventions follow `qqrm-labs/template-project-rs`; native Windows
validation follows `qqrm/rust-switcher-rs`. See
[CONTRIBUTING.md](CONTRIBUTING.md), [architecture](docs/ARCHITECTURE.md),
[source provenance](docs/PORTING.md) and [release procedure](docs/RELEASING.md).

CodeQL runs for Actions, Rust and the MSVC adapter when the repository is public.
If the repository is private without Code Security entitlement, CI explicitly
reports CodeQL as unavailable. That is a coverage limitation, not a passed scan.

## Compatibility and limits

The Windows engine preserves the upstream vendor HID drivers, BLE/Bluetooth,
Windows game-controller, phone and optional HeadsetControl sources. Support for
a model still depends on its transport, firmware, Windows device exposure and
the inherited protocol implementation. Not all Bluetooth devices publish a
battery reading. Hosted CI has no physical wireless peripherals attached.

**Device support scope.** Only devices the maintainer can test on physical
hardware are treated as supported and validated. Many upstream drivers are
retained in the engine but remain unverified on real hardware; their code may
need small adjustments for a specific firmware or transport variant. If you
need support for a device that is not currently working, please open an issue
(or a pull request) with captured HID frames and device metadata — see
`docs/PORTING.md` for the list of drivers without dedicated golden tests.
Contributions for additional devices are welcome and reviewed against the
same ABI and protocol invariants.

The initial binary targets x64 TrafficMonitor 1.86. x86 and ARM64EC binaries are
not included. Plug-in installation and changes require restarting TrafficMonitor;
the host interface provides no worker-shutdown callback for safe hot unloading.

## License and attribution

GPL-3.0-or-later; see [LICENSE](LICENSE). The device engine derives from
[Wireless Device Battery Monitor](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor)
and its [Rust port](https://github.com/qqrm/wireless-device-battery-monitor-rs).
The official TrafficMonitor plugin SDK retains its MIT license. See
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and
[THIRD_PARTY_RUST_LICENSES.txt](THIRD_PARTY_RUST_LICENSES.txt) for exact sources,
versions, copyright notices and dependency licenses.

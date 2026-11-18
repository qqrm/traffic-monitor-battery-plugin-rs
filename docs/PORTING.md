# Source provenance

The protocol extraction starts from
`qqrm/wireless-device-battery-monitor-rs` commit
`ae895c29eaaf68a65fd70d591035ddc264bfea89`. That Rust port derives from
`krisgfx9/Wireless-Device-Battery-Monitor` commit
`958a60a4b219189248c97497291fb362aab2a684`.

The extracted crate retains the device model, HID interfaces, engine orchestration,
vendor drivers, inline tests and Windows transport modules. The old standalone
UI, taskbar positioning, tray icons, autostart management, Linux desktop frontend,
application assets and executable entry point are excluded. Protocol commands,
timeouts, filters and driver claiming order are preserved.

The new root crate supplies TrafficMonitor-specific lifecycle, a background poll
worker, stable device-slot binding, cached display snapshots, configuration and
the bounded C ABI. `native/plugin.cpp` is a small MSVC adapter to the official SDK.

The SDK is copied verbatim from the MIT-licensed
`zhongyang219/TrafficMonitorPlugins` commit
`eb7fc9e56f93fb69c99b185c6b8c395153d78bc6`, file `include/PluginInterface.h`.
Its SHA-256 is
`4271312f255f8d39c289b25303007be82bdbb6e484399f09fa5c5bb5e4323c83`.
Its API 7 `ITMPlugin` and `IPluginItem` match the V1.86 host definitions. The host's
additional trailing `ITrafficMonitor::GetStringRes` is not used by this plugin.

Native CI obtains TrafficMonitor V1.86 x64 from:

`https://github.com/zhongyang219/TrafficMonitor/releases/download/V1.86/TrafficMonitor_V1.86_x64.zip`

Archive SHA-256:
`948ddc12cc582e8cf0b7b32e0064544f6f711265a7671c2e47343a6a0ff4908e`.

The host is test infrastructure, not a redistributed component of the plugin.
The SDK license, protocol research credits and exact Cargo dependency licenses
are included in the distribution. See `THIRD_PARTY_NOTICES.md`.

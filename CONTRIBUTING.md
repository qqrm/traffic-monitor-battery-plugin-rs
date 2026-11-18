# Contributing

Use Rust 1.100.0 from `rust-toolchain.toml`. On Windows, install the MSVC C++ tools
and Windows SDK. Keep the dependency lockfile committed.

Use a task branch and a separate worktree. Submit a pull request into `main` and
wait for `ci-gate` and `workflow-security-gate` on its current revision. Do not
merge failing checks. If GitHub cannot enforce protection on the current private
account plan, follow the same review and gate requirements explicitly.

Keep hardware protocol changes separate from display/settings changes. Preserve
report IDs, reply validation, device allowlists, timeouts and driver claiming
order unless the change has device-specific evidence. Never send configuration
or firmware writes merely to make a test pass.

Run formatting, workspace Clippy with warnings denied, tests and doctests before
opening a pull request. Windows changes require the native TrafficMonitor host
acceptance, not only cross-compilation or the C++ harness. Fixture results are not
physical-hardware results; state the tested device, connection and firmware when
reporting a hardware fix.

Dependency changes must pass `cargo audit`, `cargo deny check` and `cargo machete`.
Regenerate exact bundled notices after changing `Cargo.lock`:

```text
cargo fetch --locked
python scripts/rust-notices.py --write
```

Pin Actions by full commit SHA. Validate workflow edits with `actionlint` and
`zizmor --min-severity medium .`; run the release tampering controls with
`node scripts/test-release-workflow.cjs`. Keep read-only tokens in build jobs,
and keep the release writer separate from repository code execution and caches.

The plugin must remain an ordinary TrafficMonitor display-item provider. It
must not create its own taskbar overlay, change Explorer placement or start the
old application. Keep FFI buffers bounded, maintain the documented C++ ABI and
contain errors at the Rust/C boundary. No waiting or device operations in DllMain.

Preserve GPL and third-party provenance with all derived code. Contributions to
this project are distributed under GPL-3.0-or-later unless an individual imported
file retains a compatible upstream license stated in its notices.

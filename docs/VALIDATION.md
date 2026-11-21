# Native Windows validation

The acceptance gate loads the **same production DLL** in two independent consumers:
an MSVC ABI harness and the official TrafficMonitor 1.86 x64 release. The host is
downloaded from its [upstream release](https://github.com/zhongyang219/TrafficMonitor/releases/tag/V1.86),
and its ZIP is accepted only if its SHA-256 is
`948ddc12cc582e8cf0b7b32e0064544f6f711265a7671c2e47343a6a0ff4908e`.
TrafficMonitor itself is a test dependency and is not redistributed in plugin archives.

## Checks below the host integration layer

The production adapter is compiled with MSVC `/W4 /WX /analyze`. An analyzer diagnostic
fails the build; `/analyze:WX-` is not enabled. The original SDK's narrowly scoped unused
parameter suppression remains limited to that unmodified header.

Rust integration tests call the exported C ABI with aligned storage surrounded by
canaries. They check exact, short, long and extreme buffer sizes, unchanged output on
rejection, ABI/flag rejection, malformed UTF-16, startup unknown readings and bounded
UTF-16 truncation. Controlled transport tests run the **production worker scheduler**
with device I/O held behind a channel. While the poll is blocked, snapshot reads,
ordinary host ticks and option changes must finish. The tests also verify ordinary-tick
coalescing and rejection of an in-flight result after the configuration generation
changes. These tests make no physical-device compatibility claim.

The UTF-16 rejection test pairs each malformed absolute path with the valid path
that lossy decoding would produce. The valid path contains a real configuration and
must first be accepted. This isolates the encoding check from absolute-path and I/O
validation. Global-FFI tests are serialized and their temporary files are cleaned up
on success or assertion failure.

`native/tests/adapter_contract.cpp` compiles the actual `native/plugin.cpp` translation
unit with deterministic C ABI fixtures. It checks the C++ consumer's invalid-version,
invalid-slot-count and failed-copy fallback, recovery, and a borrowed string pointer's
thread-local lifetime. Thread ordering is explicit: the second thread finishes its
getter before the first re-reads its retained pointer.

The dependency-free Rust runner `scripts/native-contract-controls.rs` first requires
that this unmodified native suite passes under MSVC `/analyze /WX`. It then compiles
two separate source copies with one intentionally injected defect each:

| Injected control | Required failing contract |
| --- | --- |
| Replace the adapter's thread-local snapshot with shared static storage | Another thread must not overwrite a caller's retained pointer |
| Remove successful-copy ABI version/slot-count validation | Invalid snapshots must produce unknown values and a failure tooltip |

Each control must compile and then exit with the dedicated contract-failure code and
the exact expected assertion. A compiler error, timeout, crash, unrelated failure or
surviving mutation fails the gate. Missing/ambiguous mutation anchors also fail. The
runner never patches the checkout or the production DLL. Its JSON explicitly records
`production_dll_tested: false`; the separate harness and real host below test that DLL.

## What the gate establishes

`scripts/windows-plugin-smoke.ps1` builds `native/tests/plugin_host.cpp` with MSVC
against the pinned upstream `PluginInterface.h`. It tests the actual Windows DLL's
export, C++ vtable, API version, metadata, all sixteen stable item IDs and enumeration
bounds. It also exercises the copy-only C ABI: null and short buffers, invalid settings,
bounded UTF-16 strings, red zones around successful and rejected FFI copies,
concurrent host callbacks, refresh, persistent bindings, and
DLL lifetime after the host releases its loader reference. Hardware polling must not
block `DataRequired`.

In preview mode the concurrency test forces eight refreshes, confirms each published
revision, and requires all four active readers to observe a revision newer than their
initial snapshot. This prevents an idle polling interval from turning the test into
read-only concurrency. Real mode stresses getters without multiplying hardware scans.
The receipts include publication and reader counts, not just a thread count.
Each reader must observe at least one newer revision, not every publication. The
preview payload is unchanged between refreshes; this progress check does not prove
cross-field coherence under every possible publication interleaving. The controlled
Rust test covers ordinary ticks, not a burst of forced refresh requests.

The gate also records `dumpbin /DEPENDENTS` output and rejects dependencies on separately
installed Visual C++ or MFC runtime DLLs. This prevents a developer runner's installed
redistributable from hiding a missing dependency on the user's machine.

The harness runs in separate processes for these cases:

| Case | Input | Required observation |
| --- | --- | --- |
| Preview | Explicit `preview: true` configuration | 72% mouse, 12% headset, 38% charging controller, unknown keyboard; every example value is marked `Demo` |
| Real | `preview: false` | Native Windows enumeration completes; no demo devices are substituted when the VM has no supported peripherals |
| Invalid configuration | Malformed JSON | Visible error, rejected configuration, original file preserved |

The desktop probe then launches the unmodified TrafficMonitor executable in an isolated
portable installation whose path contains spaces. It selects battery items alongside
TrafficMonitor's native upload/download items. Independent Windows module enumeration
must observe the exact DLL in the host process, and the real host's plugin manager must
report **Load succeed**. UI Automation and native window messages verify the visible,
responsive TrafficMonitor taskbar panel, its battery tooltip, the plugin settings
dialog, Refresh, Cancel, Save, reopening saved settings, and switching from explicit
preview to real enumeration. The probe checks that no old `WirelessBatteryRust*`
overlay or standalone `wireless-battery` process appears. TrafficMonitor must exit
promptly through its ordinary Exit command while the plugin worker is active. Its
exit code must match a second, byte-identical official host instance without any
plugins, and the result must be `0` or the MFC dialog cancel result `2`. Harness and
UI-probe processes must still return `0`. The isolated control copy preserves the
tested host's settings and evidence.

Packaging acceptance reruns this suite against the DLL extracted from the release ZIP.
A successful build or a harness-only result is not sufficient to pass host integration.

## Evidence

Each invocation writes `acceptance.json` with:

- source commit and GitHub Actions run ID;
- SHA-256 of the DLL actually supplied to the test;
- pinned host release URL and archive hash;
- Windows module path and base address observed in the real host;
- shutdown exit codes for both the plugin host and the unmodified control host;
- individual harness and UI checks, plus a non-null failure on any error;
- `physical_hardware_tested: false`.

The same artifact contains `native-contracts/native-contract-controls.json`, the exact
MSVC command lines and output for the baseline and both controls, individual harness receipts, UI Automation snapshots,
captured settings, process stdout/stderr, compiler output, and actual desktop images:

- `trafficmonitor-with-batteries.png` and `taskbar-batteries.png` show the host rendering
  the explicit preview readings;
- `trafficmonitor-plugin-manager.png` shows the host's load result;
- `trafficmonitor-plugin-settings.png` shows the working native options dialog;
- `trafficmonitor-real-mode.png` shows the host after preview has been disabled.

Screenshots are captured from the live hosted Windows desktop. They are not mockups.
The full receipts are authoritative for the checks executed in a particular revision;
test counts are not copied into this document as a substitute for a matching green run.

## Scope and limits

The desktop gate is restricted to an interactive, disposable GitHub-hosted Windows job.
It does not attach to an existing TrafficMonitor instance or alter a user's normal
TrafficMonitor configuration. Do not spoof its environment guard on a working desktop.

The hosted runner verifies native Windows execution and actual TrafficMonitor
integration. It does **not** establish physical compatibility with every mouse, headset,
controller or Bluetooth stack, and does not simulate a Windows 11 workstation. Protocol
unit tests cover deterministic responses; the original driver's supported-device lists
and hardware behavior remain separate from that evidence. The first distributable
architecture is x64; a plugin DLL must match the host process architecture.

## Independent mutation audit (2026-11-21)

Three additional faults were selected independently of the two native controls and
tested against published revision `0af54208e267681e4cb3fe9d8264448a0d889aee`.
The source snapshot matched the published Git blobs. Each mutant compiled before
the unchanged Linux plugin unit and FFI integration suites were executed.

| Mutation | Original suite | Suite with the absolute-path UTF-16 regression |
| --- | --- | --- |
| Discard no stale-generation results | Failed: five assigned slots instead of four | Same failure |
| Make every ordinary tick force a scan | Failed: bounded wait for the expected published reading | Same failure |
| Decode invalid UTF-16 lossily | Passed all 24 tests | Failed: success returned where invalid input must be rejected |

The original malformed UTF-16 examples were also relative paths. The absolute-path
check masked the missing encoding check in the third mutant. The added test removes
that second rejection reason. The clean baseline passes 21 plugin unit tests and
four FFI integration tests; all three compiled mutants are now detected. Neither
pass counts nor these selected mutations are a whole-project mutation score.
No build failures or external process timeouts were counted as behavioral detection.
The ordinary-tick mutant fails an internal five-second test deadline, rather than
an exact value assertion. This experiment did not execute Windows or real devices;
the Windows CI and actual-host acceptance remain separate gates.

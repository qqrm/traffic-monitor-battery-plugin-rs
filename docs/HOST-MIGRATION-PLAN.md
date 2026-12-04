# Migration plan: MFC host → Rust host (staged)

Status: agreed 2026-12-04, execution postponed — resume when time allows.
This document supersedes the WASM-based sketch in the public fork's
`sdk/README.md` (`qqrm/TrafficMonitor`). The approach proven by this
repository — native Rust plugin + minimal MSVC adapter to the pinned upstream
`ITMPlugin` ABI — is the way forward; no WASM layer.

## Motivation

The 2026-12-04 production hang was a host deadlock, not a plugin bug: the
monitor thread held the plugin lock `m_cs` while making blocking `SendMessage`
calls (its own `WM_MONITOR_INFO_UPDATED`, plus ones issued inside plugin
`DataRequired` callbacks — this plugin's adapter included), while the UI thread
waited on the same lock in `CheckAndReloadPlugins`. Fixed in the host fork
(`qqrm/TrafficMonitor`, branch `task/hot-reload-pointer-fix`, commit
"fix: break plugin-lock deadlock between monitor and UI threads").

The bug class — "host holds a lock while synchronously calling foreign code" —
is structural in the MFC host. The future Rust host must make it impossible by
construction:

- no host lock is ever held across a plugin call;
- plugin calls run on a worker with a bounded timeout;
- a wedged plugin degrades to a stale tile, never to a frozen host.

## Where we are

| Piece | State |
|---|---|
| Battery plugin | **Done** — this repo: native Rust core + MSVC adapter, validated in production |
| AI-usage plugin | C++ (`qqrm/better-trafficmonitor-ai-usage-plugin`) |
| MFC host | Patched fork, stays as compatibility bridge until the Rust host is stable |

## Honest constraints

- The MFC host is ~35k LOC. Its value is the long tail: taskbar embedding on
  Win10/11, skins, settings dialogs, traffic history, multi-monitor/DPI,
  autostart, hardware monitoring via LibreHardwareMonitorLib (a .NET assembly).
  That tail is months, not weeks — plan to cut it by feature.
- This plugin's own adapter sends `SendMessage` to the host from a worker tick.
  Legal per ABI and now safe with the patched host, but the Rust host should
  offer a non-blocking notification path so plugins never need it.
- Golden pixel comparisons are fragile across machines (font smoothing, DPI);
  use tolerance metrics, not exact hashes.

## Stages and verification

| Stage | Work | Verification |
|---|---|---|
| 1 | Extract the reusable porting kit from this repo: ABI adapter pattern, worker/DllMain lifetime rules, validation harness, native acceptance setup | a second plugin ports with only device logic written fresh |
| 2 | AI-usage plugin → native Rust on the kit | same gates as this repo: fmt/clippy/tests + native acceptance in the real host; behaviour parity vs the C++ build |
| 3 | Rust host shell: taskbar window, positioning, rendering, loader for the classic `ITMPlugin` ABI so existing C++ plugins keep working | side-by-side with the MFC host, behaviour diff, 1-week soak; deadlock-impossible calling convention per Motivation |
| 4 | Parity: settings UI, skins, history, hardware monitoring | feature checklist; hardware likely a LibreHardwareMonitor helper process over JSON IPC |

## Kill criterion

If stage 3 shows Win11 taskbar embedding is unstable in the Rust shell, or the
estimate balloons, stop at the hybrid: patched MFC host + native Rust plugins.
That is already a win on its own.

## Rough sizing

Stage 1: days. Stage 2: ~1 week with gates. Stage 3: several weeks. Stage 4:
the main debt (months), sliced by feature.

## Notes

- Host fork: `qqrm/TrafficMonitor` (public; forks cannot be made private).
  Keep only host patches there — plans and strategy live here.
- The fork's `sdk/` directory with the WASM sketch is stale; delete or mark
  superseded when the fork is next touched.

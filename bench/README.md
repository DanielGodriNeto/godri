# bench/ performance harness

Reproducible Windows harness for Godri, PowerShell 7 + Node stdlib only.
It reuses `app/src/startup_trace.rs` (`GODRI_TRACE_STARTUP=1`) and the existing
`scripts/vivaldi-baseline-bench.ps1` / `scripts/top100-stress-bench.ps1` benchmarks.

## Run

```powershell
# gate (smoke): startup, cold, 1 warmup + 10 repetitions + background load gate
pwsh -NoProfile -File bench\harness.ps1 -Smoke -CpuLoadThresholdPct 70 -GpuLoadThresholdPct 10 -Out bench-out\harness-smoke

# full local cases (cold and warm reported separately)
pwsh -NoProfile -File bench\harness.ps1 -Action startup,fixture -Case both -Repeat 10 -Out bench-out\harness

# network action (reported apart from local in JSON/Markdown)
pwsh -NoProfile -File bench\harness.ps1 -Action network -Url https://example.com/ -Repeat 10 -Out bench-out\harness

# reuse existing benchmarks (delegated one at a time, hidden with logs)
pwsh -NoProfile -File bench\harness.ps1 -Action vivaldi -Repeat 10 -Out bench-out\harness
pwsh -NoProfile -File bench\harness.ps1 -Action top100  -Repeat 10 -Out bench-out\harness

# hidden-desktop throttling probe
pwsh -NoProfile -File bench\throttle-probe.ps1 -Runs 2 -Out bench-out\throttle-probe
```

`-SelfTest` checks stats (median, p95, sample variance/SD), action classification,
release-path validation and the native snapshot helper without launching the browser.
Exit codes: 0 ok, 1 self-test failure, 2 could not measure.

## Clean data rules enforced

- Release build under `target\release\godri.exe` (path checked; SHA-256, size and mtime recorded).
- Throw-away profile under `%TEMP%` (`APPDATA`, `LOCALAPPDATA`, `WEBVIEW2_USER_DATA_FOLDER`);
  user profile is never used.
- One warmup launch discarded, then 10 repetitions by default (`-Smoke` is 1 warmup + 10 too).
- Cold = fresh profile directory per launch; warm = one isolated profile reused after warmup.
  They are separate rows in JSON and Markdown.
- Background load gate before every launch: CPU <= threshold (default 50% of total capacity)
  and GPU <= threshold (default 10%, sum of GPU Engine utilization). Rejected launches are
  logged with CPU/GPU readings and retried; after `-MaxRejects` the run fails.
- Actions run strictly sequentially; one process tree at a time.
- Local actions (`startup`, `fixture` via the local loopback server `fixture-server.mjs`)
  and network actions (`network`, `vivaldi`, `top100`) are in separate sections/tables.
- Only processes descended from the run's own root PID are measured and stopped; user
  browsers are never touched.

## Metrics (per action)

- **wall**: process creation to `startup_trace` mark `first paint done` (ms, median + p95 +
  mean/SD/variance/CV across repetitions). Trace marks are kept in each raw run.
- **CPU**: sum of kernel+user seconds of the whole launched process tree.
- **GPU**: sum and max single-engine `GPU Engine(*)\Utilization Percentage` (PDH English
  counter path) for the tree PIDs.
- **RAM**: peak private working set (MB) of the tree during the settle window.
- **Disk**: read/write bytes (MB) summed over the tree.
- **Variance**: sample SD, variance, CV%, min, max in `results.json` (SD/CV also in the table).

`BenchNative.cs` provides fast Toolhelp/PSAPI/PDH snapshots so metrics are readable even for
short-lived processes. Startup uses `stealth-run.ps1 -Desktop` (hidden helper PowerShell with
`-Wait`, `SW_SHOWMINNOACTIVE`); URL actions use the same hidden Win32 desktop mechanism
directly because the provided `stealth-run.ps1`'s `-Args` parameter is shadowed by
PowerShell's automatic `$Args` variable and cannot forward URLs. No visible window is opened
and focus is never stolen.

## Existing benchmark reuse

`-Action vivaldi|top100` invokes the existing scripts hidden (`Start-Process ... -WindowStyle
Hidden` with stdout/stderr logs), sequentially, with a private scratch folder and an isolated
result file per repetition. Those scripts only expose launch wall / private RAM / process
count, so in the delegated table CPU/GPU/disk are `n/a` and the limitation is recorded in JSON.

## Hidden desktop throttling verification

`bench/throttle-probe.ps1` launches installed Chrome with a throw-away profile on a hidden
Win32 desktop and, as control, minimized (`SW_SHOWMINNOACTIVE`) on the current desktop, loads
the local fixture page and measures `requestAnimationFrame` rate through CDP plus PDH GPU
usage. Result (commit `9e06b13`, 1-2 runs per mode, fixture page on 127.0.0.1):

| Mode | rAF fps | frames | visibility | GPU sum % |
|---|---:|---:|---|---:|
| hidden desktop | ~107 | 108 | visible | ~0.1 |
| minimized control | 0 | 0 | hidden | 0 |

The hidden desktop does not throttle rendering or GPU for this Chromium/WebView2 path:
rAF runs at the virtual display rate (~107 fps) while visible. Minimizing the window is what
pauses rAF (`visibilityState=hidden`), so benchmarks must use the hidden desktop, not a
minimized window. Godri's own release binary currently exits with `0xC0000374` (heap
corruption) shortly after first paint; the harness still captures the startup trace and the
last live snapshot and records `earlyExits` per result, and the throttle probe uses Chrome
for the rendering measurement. No app behaviour was changed.

## Output

`results.json` (machine conditions, commit hash, git dirty flag, thresholds, settings, raw
runs, rejections, stats) and `results.md` (local/network tables, delegated benchmarks,
rejected launches). `results.incremental.json` is refreshed after every action case. Raw
delegated outputs are copied to `<Out>/legacy/` with `sampleUrls`/`sessionSource` stripped;
the file name is synthetic (no machine paths).

## Review fixes and limits

- Legacy `vivaldi`/`top100` delegation now runs the whole helper pwsh on its own hidden
  Win32 desktop, so their browser processes are invisible too; a null `ExitCode` is treated
  as success; `MaxRejects` is per action/case.
- Tree discovery filters by process creation time (`BenchNative.cs`) to ignore orphaned
  processes with a stale `ParentProcessId` after PID reuse (a fixture run previously summed
  90 s of CPU from an unrelated process); cleanup uses the same filter.
- A failed action case is recorded as an error row and does not abort the remaining cases.
- Limits: GPU is one PDH rate sample per run (~90 ms after first paint, sometimes diluted by
  wrapper startup); CPU/disk/RAM only snapshots the live tree every ~20 ms, so exited
  children and sub-sample RAM peaks are missed; wall ends at `first paint done` (not page
  load or interactive latency); legacy cases only expose launch/RAM/processes (no
  CPU/GPU/disk) and count a dead root as one process; the noise gate is a pre-launch point
  sample and fails open on null readings; UI interactions and per-action latency are not
  covered.

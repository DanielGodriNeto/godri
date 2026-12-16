<#
  Automated stress playtest for Godri.

  Opens 50+ tabs against a local HTTP server (light and heavy pages), switches
  between them rapidly, assigns groups, hibernates tabs and closes tabs in
  bursts. Collects p50/p95 latency, private memory of the run's process tree
  and verifies that no run process is left behind at the end.

  Safety:
   - Always runs with a throw-away profile (APPDATA, LOCALAPPDATA and
     WEBVIEW2_USER_DATA_FOLDER under -Scratch). The real profile is never used.
   - Launches the app minimized without activating it (SW_SHOWMINNOACTIVE) and
     runs the Node driver hidden.
   - Only processes in the launched process tree or whose command line holds
     the run's scratch folder are measured and stopped.
  Usage:
    scripts/playtest-stress.ps1 [-GodriExe path] [-Tabs 56] [-Out dir]
  Exit codes: 0 ok, 1 test failure, 2 could not measure.
#>
param(
  [string]$GodriExe = '',
  [int]$Tabs = 56,
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out\playtest-stress'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-playtest-stress'),
  [int]$TimeoutSec = 240,
  [switch]$KeepScratch
)

$ErrorActionPreference = 'Stop'

function Resolve-GodriExe {
  if ($GodriExe) {
    if (-not (Test-Path $GodriExe)) { throw "godri.exe not found: $GodriExe" }
    return (Resolve-Path $GodriExe).Path
  }
  $candidates = @(
    (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
    (Join-Path $PSScriptRoot '..\..\..\godri\target\release\godri.exe')
  )
  foreach ($c in $candidates) {
    if (Test-Path $c) { return (Resolve-Path $c).Path }
  }
  foreach ($c in $candidates) { Write-Host "checked: $c" }
  throw 'godri.exe not found; build release or pass -GodriExe'
}

# ---------- process tree and memory (same rules as scripts/bench.ps1) ----------
function Get-RunProcesses([int]$root, [string]$marker) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine)
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  $queue = [System.Collections.Generic.Queue[int]]::new()
  $queue.Enqueue($root)
  while ($queue.Count -gt 0) {
    $p = $queue.Dequeue()
    if (-not $ids.Add($p)) { continue }
    foreach ($c in $all) { if ($c.ParentProcessId -eq $p -and $c.ProcessId -ne $p) { $queue.Enqueue([int]$c.ProcessId) } }
  }
  foreach ($c in $all) {
    if ($c.CommandLine -and $c.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$c.ProcessId) }
  }
  $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-PrivateMB($procs) {
  if (-not $procs -or @($procs).Count -eq 0) { return 0 }
  $set = @($procs | ForEach-Object { [int]$_.ProcessId })
  try {
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $set -contains [int]$_.IDProcess }
    return [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 0)
  } catch { return 0 }
}

function Stop-Run([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $procs = @(Get-RunProcesses $root $marker)
    if ($procs.Count -eq 0) { return }
    foreach ($p in $procs) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 700
  }
}

# ---------- hidden launcher (same technique as the repo's stealth launcher) ----------
if (-not ('PlaytestLaunch' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class PlaytestLaunch {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)]
  public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
}
"@
}

function Start-HiddenProcess([string]$Exe, [string]$Arguments, [string]$Log, [string]$WorkDir) {
  $fs = [IO.File]::Open($Log, 'Append', 'Write', 'ReadWrite')
  try {
    $h = $fs.SafeFileHandle.DangerousGetHandle()
    [void][PlaytestLaunch]::SetHandleInformation($h, 1, 1)
    $si = New-Object PlaytestLaunch+SI
    $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
    $si.flags = 0x1 -bor 0x100          # STARTF_USESHOWWINDOW | STARTF_USESTDHANDLES
    $si.show = 7                        # SW_SHOWMINNOACTIVE: minimized, does not steal focus
    $si.hout = $h; $si.herr = $h
    $pi = New-Object PlaytestLaunch+PI
    $cmd = "`"$Exe`" $Arguments"
    # 0x08000000 = CREATE_NO_WINDOW
    $ok = [PlaytestLaunch]::CreateProcess($Exe, $cmd, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, $WorkDir, [ref]$si, [ref]$pi)
    if (-not $ok) { throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
    return [int]$pi.pid
  } finally { $fs.Close() }
}

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}

# Fast process tree lookup (Toolhelp32) for frequent memory sampling; WMI above stays for
# marker checks and final cleanup.
if (-not ('PlaytestTree' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class PlaytestTree {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct PE {
    public uint dwSize, cntUsage, th32ProcessID;
    public IntPtr th32DefaultHeapID;
    public uint th32ModuleID, cntThreads, th32ParentProcessID;
    public int pcPriClassBase;
    public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
  }
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32First(IntPtr h, ref PE e);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32Next(IntPtr h, ref PE e);
  [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr h);
  public static int[] Descendants(int root) {
    var parent = new Dictionary<int, int>();
    IntPtr snap = CreateToolhelp32Snapshot(2, 0);
    if (snap == new IntPtr(-1)) return new int[0];
    try {
      var e = new PE(); e.dwSize = (uint)Marshal.SizeOf(typeof(PE));
      if (Process32First(snap, ref e)) {
        do { parent[(int)e.th32ProcessID] = (int)e.th32ParentProcessID; } while (Process32Next(snap, ref e));
      }
    } finally { CloseHandle(snap); }
    var seen = new HashSet<int>();
    var queue = new Queue<int>();
    queue.Enqueue(root);
    while (queue.Count > 0) {
      int p = queue.Dequeue();
      if (!seen.Add(p)) continue;
      foreach (var kv in parent) {
        if (kv.Value == p && kv.Key != p && !seen.Contains(kv.Key)) queue.Enqueue(kv.Key);
      }
    }
    var list = new List<int>(seen);
    return list.ToArray();
  }
}
"@
}

function Get-RunProcessIdsFast([int]$root) {
  try { return @([PlaytestTree]::Descendants($root)) } catch { return @() }
}

function Get-PrivateMBIds([int[]]$ids) {
  if (-not $ids -or $ids.Count -eq 0) { return 0 }
  $set = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($i in $ids) { [void]$set.Add([int]$i) }
  try {
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $set.Contains([int]$_.IDProcess) }
    return [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 0)
  } catch { return 0 }
}

function Quote-Arg([string]$s) { '"' + ($s -replace '"', '\"') + '"' }

# ---------- local HTTP server + CDP driver (Node, run hidden) ----------
$driverJs = @'
import http from 'node:http';
import fs from 'node:fs';

const [scratchDir, devPortStr, driverOut, tabsStr] = process.argv.slice(2);
const devPort = Number(devPortStr);
const TABS = Number(tabsStr) || 56;
const stageFile = `${scratchDir}/stage.txt`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const stage = (s) => { try { fs.writeFileSync(stageFile, s); } catch {} };

// ---------- local pages ----------
const lightPage = `<!doctype html><html><head><meta charset="utf-8"><title>stress-light</title>
<style>body{font:14px sans-serif;margin:16px}.card{padding:8px;margin:4px;border:1px solid #ccc}</style></head>
<body><h1>Light page</h1><div id="root"></div>
<script>const r=[];for(let i=0;i<20;i++)r.push('<div class="card">light '+i+'</div>');document.getElementById('root').innerHTML=r.join('');</script>
</body></html>`;

const heavyPage = `<!doctype html><html><head><meta charset="utf-8"><title>stress-heavy</title>
<style>body{font:12px sans-serif;margin:8px}.grid{display:grid;grid-template-columns:repeat(6,1fr);gap:4px}
.row{padding:6px;border:1px solid #999;background:linear-gradient(135deg,#eef,#dde)}</style></head>
<body><h1>Heavy page</h1><div class="grid" id="root"></div>
<script>
const r=[];
for(let i=0;i<1200;i++) r.push('<div class="row"><b>row '+i+'</b><span> lorem ipsum dolor sit amet consectetur adipiscing elit '+((i*2654435761)>>>0).toString(36)+'</span></div>');
document.getElementById('root').innerHTML=r.join('');
let h=0; for(let i=0;i<250000;i++) h=(h*31+i)>>>0; window.__stressHash=h;
</script></body></html>`;

const served = { light: 0, heavy: 0 };
const server = http.createServer((req, res) => {
  const path = (req.url || '/').split('?')[0];
  const kind = path.startsWith('/heavy/') ? 'heavy' : path.startsWith('/light/') ? 'light' : null;
  if (!kind) { res.writeHead(404, { 'content-type': 'text/plain' }); res.end('not found'); return; }
  served[kind]++;
  const body = Buffer.from(kind === 'heavy' ? heavyPage : lightPage, 'utf8');
  res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-length': body.length, 'cache-control': 'no-store' });
  res.end(body);
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const httpBase = `http://127.0.0.1:${server.address().port}`;

// ---------- CDP helpers ----------
async function findUiTarget() {
  for (let i = 0; i < 240; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${devPort}/json/list`, { signal: AbortSignal.timeout(2000) })).json();
      const ui = list.find((t) => t.type === 'page' && /tandem\.localhost/i.test(t.url || ''));
      if (ui) return ui;
    } catch {}
    await sleep(250);
  }
  throw new Error('UI DevTools target not found');
}

const ui = await findUiTarget();
const ws = new WebSocket(ui.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = () => reject(new Error('CDP websocket failed')); });
let msgId = 0;
const pending = new Map();
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); p(m); }
};
const send = (method, params = {}) => new Promise((resolve) => {
  const id = ++msgId; pending.set(id, resolve);
  ws.send(JSON.stringify({ id, method, params }));
});
async function evRaw(expression) {
  const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (r.result && r.result.exceptionDetails) {
    const d = r.result.exceptionDetails;
    throw new Error(d.exception?.description || d.text || 'evaluate exception');
  }
  return r.result?.result?.value;
}
const evJson = async (expression) => {
  const v = await evRaw(expression);
  if (typeof v !== 'string') throw new Error(`expected JSON string, got ${typeof v}`);
  return JSON.parse(v);
};

// Wait for the UI boot and the first state snapshot.
const readyExpr = `JSON.stringify((()=>{ if(!window.T||!T.store||!T.ipc||T.ipc.isMock||!window.godri) return null;
  const s=T.store.get(); return {tabs:s.tabs.length, workspaces:(s.workspaces||[]).length, ready:document.readyState}; })())`;
let initial = null;
for (let i = 0; i < 300; i++) {
  try {
    const r = await evRaw(readyExpr);
    if (r) {
      const v = JSON.parse(r);
      if (v && (v.tabs > 0 || v.workspaces > 0)) { initial = v; break; }
    }
  } catch {}
  await sleep(200);
}
if (!initial) throw new Error('UI did not become ready');

// In-page helpers: state waits hook window.godri.onState, so no timer polling is needed.
const setupExpr = `JSON.stringify((()=>{
  if (window.__pt) return true;
  const S = T.store;
  const waiters = [];
  const orig = window.godri.onState;
  window.godri.onState = function(s) {
    try { orig(s); } catch (e) {}
    for (let i = waiters.length - 1; i >= 0; i--) {
      let hit = null;
      try { hit = waiters[i].pred(s); } catch (e) {}
      if (hit) { const w = waiters.splice(i, 1)[0]; clearTimeout(w.timer); w.resolve(hit); }
    }
  };
  function wait(pred, timeoutMs) {
    return new Promise((resolve) => {
      const w = { pred, resolve, timer: null };
      w.timer = setTimeout(() => { const i = waiters.indexOf(w); if (i >= 0) { waiters.splice(i, 1); resolve(null); } }, timeoutMs);
      waiters.push(w);
    });
  }
  async function timed(pred, fire, timeoutMs) {
    const p = wait(pred, timeoutMs);
    const t0 = performance.now();
    fire();
    const r = await p;
    return { ok: !!r, ms: performance.now() - t0, r };
  }
  window.__pt = {
    tabs() { return S.get().tabs.map((t) => ({ id: t.id, active: t.active, group: t.group, hibernated: t.hibernated, loading: t.loading, engine: t.engine, url: t.url })); },
    summary() { const s = S.get(); return { tabs: this.tabs(), groups: s.groups, memory: s.memory }; },
    async open(url) {
      const before = new Set(S.get().tabs.map((t) => t.id));
      const r = await timed((s) => {
        const t = s.tabs.find((x) => !before.has(x.id));
        return t ? { id: t.id, url: t.url, loading: t.loading, engine: t.engine } : null;
      }, () => T.ipc.send('new_tab', { url }), 25000);
      return r;
    },
    async select(id) {
      const r = await timed((s) => {
        const t = s.tabs.find((x) => x.id === id);
        return t && t.active ? { id: t.id } : null;
      }, () => T.ipc.send('select', { id }), 10000);
      return r;
    },
    async group(id, group) {
      const r = await timed((s) => {
        const t = s.tabs.find((x) => x.id === id);
        return t && t.group === group ? { id: t.id, group: t.group } : null;
      }, () => T.ipc.send('set_group', { id, group }), 10000);
      return r;
    },
    async hibernate(id) {
      const r = await timed((s) => {
        const t = s.tabs.find((x) => x.id === id);
        return t && t.hibernated ? { id: t.id, hibernated: true } : null;
      }, () => T.ipc.send('hibernate', { id }), 15000);
      return r;
    },
    async closeBurst(ids) {
      const sentAt = new Map();
      const closed = [];
      const p = wait((s) => {
        const now = performance.now();
        for (const id of Array.from(sentAt.keys())) {
          if (!s.tabs.some((t) => t.id === id)) { closed.push({ id, ms: now - sentAt.get(id) }); sentAt.delete(id); }
        }
        return sentAt.size === 0 ? { remaining: s.tabs.length } : null;
      }, 20000);
      const t0 = performance.now();
      for (const id of ids) { sentAt.set(id, performance.now()); T.ipc.send('close', { id }); }
      const r = await p;
      return { ok: !!r, totalMs: performance.now() - t0, closed, remaining: S.get().tabs.length };
    }
  };
  return true;
})())`;
await evJson(setupExpr);

const metrics = {
  ok: true,
  httpBase,
  initialTabs: initial.tabs,
  open: { samples: [], failures: [] },
  switch: { requested: 0, samples: [], failures: [] },
  settle: {},
  group: { samples: [], failures: [] },
  hibernate: { samples: [], failures: [] },
  close: { bursts: [], samples: [], failures: [] },
  pages: served,
  tabs: {}
};

try {
  // ---------- open 50+ tabs ----------
  stage('open');
  const openedIds = [];
  for (let i = 0; i < TABS; i++) {
    const kind = (i % 6 === 0) ? 'heavy' : 'light';
    const url = `${httpBase}/${kind}/${i}`;
    const r = await evJson(`(async()=>JSON.stringify(await window.__pt.open(${JSON.stringify(url)})))()`);
    if (r.ok && r.r && r.r.id) {
      openedIds.push(r.r.id);
      metrics.open.samples.push({ ms: r.ms, id: r.r.id, kind, engine: r.r.engine });
    } else {
      metrics.open.failures.push({ ms: r.ms, url });
    }
  }
  metrics.tabs.opened = openedIds.length;
  metrics.tabs.afterOpen = (await evJson('JSON.stringify(window.__pt.tabs())')).length;
  if (openedIds.length < TABS) throw new Error(`opened ${openedIds.length}/${TABS} tabs`);
  if (metrics.tabs.afterOpen < 51) throw new Error(`expected 51+ tabs, got ${metrics.tabs.afterOpen}`);
  metrics.pages = { ...served };
  const engines = {};
  for (const t of await evJson('JSON.stringify(window.__pt.tabs())')) engines[t.engine] = (engines[t.engine] || 0) + 1;
  metrics.tabs.enginesAfterOpen = engines;
  stage('opened');
  await sleep(700);

  // ---------- fast switching ----------
  stage('switch');
  let activeTab = (await evJson('JSON.stringify(window.__pt.tabs())')).find((t) => t.active);
  let activeId = activeTab ? activeTab.id : null;
  const switches = Math.max(200, TABS * 4);
  metrics.switch.requested = switches;
  for (let i = 0; i < switches; i++) {
    let target = openedIds[(i * 13 + 1) % openedIds.length];
    if (target === activeId) target = openedIds[(i * 13 + 2) % openedIds.length];
    const r = await evJson(`(async()=>JSON.stringify(await window.__pt.select(${target})))()`);
    if (r.ok) { metrics.switch.samples.push(r.ms); activeId = target; }
    else metrics.switch.failures.push({ i, target, ms: r.ms });
  }
  stage('switched');
  await sleep(500);

  // ---------- settle loads ----------
  stage('settle');
  const settleStart = Date.now();
  let pendingTabs = -1;
  while (Date.now() - settleStart < 25000) {
    const tabs = await evJson('JSON.stringify(window.__pt.tabs())');
    pendingTabs = tabs.filter((t) => openedIds.includes(t.id) && t.loading).length;
    if (pendingTabs === 0) break;
    await sleep(250);
  }
  metrics.settle = { ms: Date.now() - settleStart, pending: Math.max(0, pendingTabs), timeout: Date.now() - settleStart >= 25000 && pendingTabs > 0 };
  await sleep(1000);

  // ---------- groups ----------
  stage('group');
  const groupTargets = openedIds.slice(0, Math.min(20, openedIds.length));
  for (let i = 0; i < groupTargets.length; i++) {
    const name = i % 2 === 0 ? 'Stress A' : 'Stress B';
    const r = await evJson(`(async()=>JSON.stringify(await window.__pt.group(${groupTargets[i]}, ${JSON.stringify(name)})))()`);
    if (r.ok) metrics.group.samples.push(r.ms);
    else metrics.group.failures.push({ id: groupTargets[i], name, ms: r.ms });
  }
  {
    const tabs = await evJson('JSON.stringify(window.__pt.tabs())');
    metrics.group.grouped = tabs.filter((t) => t.group === 'Stress A' || t.group === 'Stress B').length;
  }
  stage('grouped');
  await sleep(500);

  // ---------- hibernate ----------
  stage('hibernate');
  const tabsBeforeHib = await evJson('JSON.stringify(window.__pt.tabs())');
  const hibActive = (tabsBeforeHib.find((t) => t.active) || {}).id;
  const hibTargets = openedIds.filter((id) => id !== hibActive).slice(0, Math.min(16, openedIds.length - 1));
  for (const id of hibTargets) {
    const r = await evJson(`(async()=>JSON.stringify(await window.__pt.hibernate(${id})))()`);
    if (r.ok) metrics.hibernate.samples.push(r.ms);
    else metrics.hibernate.failures.push({ id, ms: r.ms });
  }
  {
    const tabs = await evJson('JSON.stringify(window.__pt.tabs())');
    metrics.hibernate.hibernated = tabs.filter((t) => t.hibernated).length;
  }
  stage('hibernated');
  await sleep(1200);

  // ---------- close in bursts ----------
  stage('close');
  const half = Math.ceil(openedIds.length / 2);
  const bursts = [openedIds.slice(0, half), openedIds.slice(half)];
  for (const ids of bursts) {
    if (!ids.length) continue;
    const r = await evJson(`(async()=>JSON.stringify(await window.__pt.closeBurst(${JSON.stringify(ids)})))()`);
    metrics.close.bursts.push({ count: ids.length, ok: r.ok, totalMs: r.totalMs });
    for (const c of r.closed) metrics.close.samples.push(c.ms);
    if (!r.ok) metrics.close.failures.push({ count: ids.length });
    await sleep(150);
  }
  {
    const tabs = await evJson('JSON.stringify(window.__pt.tabs())');
    metrics.tabs.afterClose = tabs.length;
    const left = tabs.filter((t) => openedIds.includes(t.id)).length;
    metrics.close.leftOpen = left;
    if (left !== 0) metrics.ok = false;
  }
  metrics.pages = { ...served };
  stage('closed');
  await sleep(700);
  metrics.completedAt = new Date().toISOString();
  stage('done');
  fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2));
} catch (err) {
  metrics.ok = false;
  metrics.error = String(err && err.stack || err);
  try { fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2)); } catch {}
  stage('done');
}

// Ask the app to close like the user would (window close button), then leave.
try { await evRaw(`T.ipc.send('window_close'); true`); } catch {}
await sleep(1800);
try { ws.close(); } catch {}
await new Promise((resolve) => server.close(resolve));
process.exit(metrics.ok ? 0 : 1);
'@

$Out = [IO.Path]::GetFullPath($Out)
$Scratch = [IO.Path]::GetFullPath($Scratch)
$exe = Resolve-GodriExe
$nodeCmd = (Get-Command node -ErrorAction SilentlyContinue).Source
if (-not $nodeCmd) { Write-Host 'ERROR node not found'; exit 2 }
if ($Tabs -lt 51) { Write-Host 'ERROR -Tabs must be 51 or more'; exit 2 }
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null

$profileRoot = Join-Path $Scratch 'profile'
$appData = Join-Path $profileRoot 'appdata'
$localAppData = Join-Path $profileRoot 'localappdata'
$wv2 = Join-Path $profileRoot 'wv2'
New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localAppData, $wv2 | Out-Null
$settingsPath = Join-Path $appData 'Godri\settings.json'
Set-Content -Path $settingsPath -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":0,"autoGroup":false}'

$driverPath = Join-Path $Scratch 'driver.mjs'
Set-Content -Path $driverPath -Value $driverJs -Encoding utf8
$driverOut = Join-Path $Scratch 'driver-metrics.json'
$stageFile = Join-Path $Scratch 'stage.txt'
$nodeLog = Join-Path $Scratch 'node.log'
$nodeErr = Join-Path $Scratch 'node.err.log'
$appLog = Join-Path $Scratch 'app.log'

$devPort = Get-FreePort
$rootPid = 0
$nodeProc = $null
$driverMetrics = $null
$fatal = $null
$timedOut = $false
$peakMB = 0
$maxProcs = 0
$sampleCount = 0
$samples = [System.Collections.Generic.List[object]]::new()
$byPhase = [ordered]@{}
$startedAt = Get-Date
$cleanup = $null

try {
  # Always launch with the throw-away profile.
  $overrides = @{
    APPDATA = $appData
    LOCALAPPDATA = $localAppData
    WEBVIEW2_USER_DATA_FOLDER = $wv2
    GODRI_DEVTOOLS_PORT = "$devPort"
  }
  $savedEnv = @{}
  foreach ($k in $overrides.Keys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k)
    [Environment]::SetEnvironmentVariable($k, $overrides[$k])
  }
  try {
    Write-Host "launching: $exe (isolated profile under $profileRoot)"
    $rootPid = Start-HiddenProcess $exe '' $appLog (Split-Path $exe)
  } finally {
    foreach ($k in $savedEnv.Keys) { [Environment]::SetEnvironmentVariable($k, $savedEnv[$k]) }
  }

  # Wait for the UI WebView2 target on the control port.
  $uiReady = $false
  $deadline = (Get-Date).AddSeconds(90)
  while ((Get-Date) -lt $deadline) {
    try {
      $targets = Invoke-RestMethod "http://127.0.0.1:$devPort/json/list" -TimeoutSec 2
      if ($targets | Where-Object { $_.type -eq 'page' -and $_.url -match 'tandem\.localhost' }) { $uiReady = $true; break }
    } catch {}
    if (-not (Get-Process -Id $rootPid -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 250
  }
  if (-not $uiReady) { throw "Godri UI target did not appear on port $devPort" }

  # Warm up the performance counter provider so the first sample is not delayed.
  try { Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Select-Object -First 1 | Out-Null } catch {}

  # Run the Node driver hidden and sample the run's process tree while it works.
  $nodeArgLine = @(
    (Quote-Arg $driverPath),
    (Quote-Arg $Scratch),
    (Quote-Arg "$devPort"),
    (Quote-Arg $driverOut),
    (Quote-Arg "$Tabs")
  ) -join ' '
  $nodeProc = Start-Process -FilePath $nodeCmd -ArgumentList $nodeArgLine -WindowStyle Hidden -PassThru -RedirectStandardOutput $nodeLog -RedirectStandardError $nodeErr
  $runStart = Get-Date
  while ($true) {
    try { $nodeProc.Refresh() } catch {}
    if ($nodeProc.HasExited) { break }
    if (((Get-Date) - $runStart).TotalSeconds -gt $TimeoutSec) {
      $timedOut = $true
      try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {}
      break
    }
    $phase = 'startup'
    try { if (Test-Path $stageFile) { $p = (Get-Content $stageFile -Raw -ErrorAction SilentlyContinue).Trim(); if ($p) { $phase = $p } } } catch {}
    $ids = @()
    try { $ids = @(Get-RunProcessIdsFast $rootPid) } catch {}
    $procCount = 0
    try { if ($ids.Count -gt 0) { $procCount = @(Get-Process -Id $ids -ErrorAction SilentlyContinue).Count } } catch {}
    $mb = 0
    try { $mb = Get-PrivateMBIds $ids } catch {}
    if ($mb -gt $peakMB) { $peakMB = [int]$mb }
    if ($procCount -gt $maxProcs) { $maxProcs = $procCount }
    if (-not $byPhase.Contains($phase)) { $byPhase[$phase] = [ordered]@{ maxMB = 0; lastMB = 0; samples = 0 } }
    $entry = $byPhase[$phase]
    if ($mb -gt $entry.maxMB) { $entry.maxMB = [int]$mb }
    $entry.lastMB = [int]$mb
    $entry.samples++
    $sampleCount++
    if ($samples.Count -lt 400) {
      $samples.Add([ordered]@{ t = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 2); phase = $phase; privateMB = [int]$mb; procs = $procCount })
    }
    Start-Sleep -Milliseconds 250
  }
  try { $nodeProc.WaitForExit(2000) | Out-Null } catch {}
  if ($timedOut) { throw "driver timed out after $TimeoutSec s" }
  if ($nodeProc.ExitCode -ne 0) {
    $errText = ''
    try { $errText = (Get-Content $nodeErr -Raw -ErrorAction SilentlyContinue) } catch {}
    throw "driver exited $($nodeProc.ExitCode): $errText"
  }
  if (-not (Test-Path $driverOut)) { throw 'driver did not write metrics' }
  $driverMetrics = Get-Content $driverOut -Raw | ConvertFrom-Json
  if (-not $driverMetrics.ok) { throw "driver reported failure: $($driverMetrics.error)" }
} catch {
  $fatal = $_.Exception.Message
} finally {
  # Graceful close already requested by the driver; give it a moment, then clean the run's tree.
  $graceDeadline = (Get-Date).AddSeconds(5)
  while ((Get-Date) -lt $graceDeadline) {
    $left = @()
    try { $left = @(Get-RunProcesses $rootPid $Scratch) } catch {}
    if ($left.Count -eq 0) { break }
    Start-Sleep -Milliseconds 400
  }
  $afterGrace = @()
  try { $afterGrace = @(Get-RunProcesses $rootPid $Scratch) } catch {}
  try { Stop-Run $rootPid $Scratch } catch {}
  $remaining = @()
  try { $remaining = @(Get-RunProcesses $rootPid $Scratch) } catch {}
  $rootAlive = $false
  try { $rootAlive = [bool](Get-Process -Id $rootPid -ErrorAction SilentlyContinue) } catch {}
  $cleanup = [ordered]@{
    remainingAfterGrace = $afterGrace.Count
    forcedStops = $afterGrace.Count
    remaining = $remaining.Count
    rootExited = (-not $rootAlive)
    clean = ($remaining.Count -eq 0 -and -not $rootAlive)
  }
}

# Isolation evidence collected before the scratch folder is removed.
$wv2Files = 0
try { if (Test-Path $wv2) { $wv2Files = @(Get-ChildItem $wv2 -Recurse -File -ErrorAction SilentlyContinue).Count } } catch {}
$isolation = [ordered]@{
  profileRoot = $profileRoot
  appData = $appData
  localAppData = $localAppData
  webview2Data = $wv2
  appDataDiffersFromUserProfile = ($appData -ne [Environment]::GetEnvironmentVariable('APPDATA'))
  localAppDataDiffersFromUserProfile = ($localAppData -ne [Environment]::GetEnvironmentVariable('LOCALAPPDATA'))
  settingsInScratch = (Test-Path (Join-Path $appData 'Godri\settings.json'))
  webview2Files = $wv2Files
  webview2Populated = ($wv2Files -gt 0)
  launch = 'CreateProcess SW_SHOWMINNOACTIVE | CREATE_NO_WINDOW'
}
$isolated = $isolation.appDataDiffersFromUserProfile -and $isolation.localAppDataDiffersFromUserProfile -and $isolation.settingsInScratch -and $isolation.webview2Populated

# Latency summaries.
function Get-Percentile($values, [double]$q) {
  $arr = @($values | Where-Object { $null -ne $_ } | Sort-Object)
  if ($arr.Count -eq 0) { return $null }
  $idx = [int][math]::Min($arr.Count - 1, [math]::Max(0, [math]::Ceiling($q * $arr.Count) - 1))
  return [math]::Round([double]$arr[$idx], 1)
}
function Get-Stats($values) {
  $arr = @($values | Where-Object { $null -ne $_ })
  [ordered]@{
    n = $arr.Count
    p50Ms = Get-Percentile $arr 0.50
    p95Ms = Get-Percentile $arr 0.95
    maxMs = if ($arr.Count) { [math]::Round(($arr | Measure-Object -Maximum).Maximum, 1) } else { $null }
  }
}

$lat = [ordered]@{}
if ($driverMetrics) {
  $lat.open = Get-Stats @($driverMetrics.open.samples | ForEach-Object { $_.ms })
  $lat.switch = Get-Stats $driverMetrics.switch.samples
  $lat.group = Get-Stats $driverMetrics.group.samples
  $lat.hibernate = Get-Stats $driverMetrics.hibernate.samples
  $lat.close = Get-Stats $driverMetrics.close.samples
  $lat.close.bursts = @($driverMetrics.close.bursts)
}

$result = [ordered]@{
  issue = 123
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  exe = $exe
  exeMB = [math]::Round((Get-Item $exe).Length / 1MB, 1)
  machine = [ordered]@{
    os = [Environment]::OSVersion.VersionString
    ps = $PSVersionTable.PSVersion.ToString()
    node = (& node --version)
  }
  config = [ordered]@{
    tabsRequested = $Tabs
    timeoutSec = $TimeoutSec
    enginePolicy = 'auto'
    targetWindow = 'minimized, no focus (SW_SHOWMINNOACTIVE)'
  }
  isolation = $isolation
  isolated = [bool]$isolated
  latencies = $lat
  ram = [ordered]@{
    peakMB = $peakMB
    maxProcesses = $maxProcs
    samples = $sampleCount
    byPhase = $byPhase
  }
  cleanup = $cleanup
  driver = $driverMetrics
  timeline = @($samples)
  durationSec = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 1)
  error = $fatal
  exitCode = 0
}

if ($fatal) { $result.exitCode = 2 }
elseif (-not $driverMetrics -or -not $driverMetrics.ok) { $result.exitCode = 1 }
elseif (-not $cleanup.clean) { $result.exitCode = 1 }
elseif (-not $isolated) { $result.exitCode = 1 }

$resultPath = Join-Path $Out 'results.json'
$result | ConvertTo-Json -Depth 10 | Set-Content -Path $resultPath -Encoding utf8

Write-Host ("latency open p50={0} p95={1} ms | switch p50={2} p95={3} ms | group p50={4} p95={5} ms | hibernate p50={6} p95={7} ms | close p50={8} p95={9} ms" -f `
  $lat.open.p50Ms, $lat.open.p95Ms, $lat.switch.p50Ms, $lat.switch.p95Ms, $lat.group.p50Ms, $lat.group.p95Ms, $lat.hibernate.p50Ms, $lat.hibernate.p95Ms, $lat.close.p50Ms, $lat.close.p95Ms)
Write-Host ("RAM peak={0} MB maxProcs={1} | cleanup clean={2} remaining={3} | isolated={4} | duration={5}s" -f `
  $peakMB, $maxProcs, $cleanup.clean, $cleanup.remaining, $isolated, $result.durationSec)
Write-Host "results: $resultPath"
if ($fatal) { Write-Host "ERROR $fatal" }

if (-not $KeepScratch) {
  try { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue } catch {}
}
exit ([int]$result.exitCode)

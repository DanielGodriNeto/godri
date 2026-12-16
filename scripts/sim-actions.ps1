<#
  Simulador de acoes de usuario do Godri (issue #143).

  Abre o godri.exe num perfil descartavel (APPDATA, LOCALAPPDATA e
  WEBVIEW2_USER_DATA_FOLDER sob -Scratch), numa area de trabalho Win32 separada
  (invisivel para o usuario, sem roubo de foco). Cliques reais vao por CDP; o
  resize da janela usa SetWindowPos no HWND do app. Mede, por acao:
    abrir aba, carregar startpage, trocar de aba, resize da janela, fechar aba
  e valida p95 < 100 ms em cada uma. Mede tambem a RAM privada (soma do working
  set privado dos processos do run) com 1 aba (baseline) e com 5 abas, e compara
  com o baseline do Vivaldi (5 abas) em docs/PERFORMANCE.md (meta: 10x menos RAM).

  Usage:
    scripts/sim-actions.ps1 [-GodriExe path] [-Out dir] [-KeepScratch] [-SelfTest]
  Exit codes: 0 ok, 1 gate reprovado, 2 nao foi possivel medir.
#>
param(
  [string]$GodriExe = '',
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out\sim-actions'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-sim-actions'),
  [int]$TimeoutSec = 180,
  [int]$OpenCount = 12,
  [int]$SwitchCount = 24,
  [int]$ResizeCount = 12,
  [switch]$KeepScratch,
  [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'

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

# Returns the list of actions whose p95 is not below $LimitMs.
function Get-LatencyFailures($lat, [double]$LimitMs = 100) {
  $names = [ordered]@{ open = 'abrir aba'; startpage = 'carregar startpage'; switch = 'trocar de aba'; resize = 'resize da janela'; close = 'fechar aba' }
  $failed = @()
  foreach ($k in $names.Keys) {
    if (-not $lat.Contains($k) -or $null -eq $lat[$k].p95Ms) { $failed += $names[$k]; continue }
    if ([double]$lat[$k].p95Ms -ge $LimitMs) { $failed += $names[$k] }
  }
  $failed
}

# RAM gate: measuredMB must be at most vivaldiMB / 10 (10x less RAM).
function Test-RamGate([double]$measuredMB, [double]$vivaldiMB) {
  ($measuredMB -gt 0) -and ($vivaldiMB -gt 0) -and ($measuredMB * 10 -le $vivaldiMB)
}

function Get-VivaldiBaselineMB([string]$docPath = (Join-Path $PSScriptRoot '..\docs\PERFORMANCE.md')) {
  try {
    foreach ($line in (Get-Content $docPath -ErrorAction Stop)) {
      if ($line -match '^\|\s*Vivaldi\s*\|' -and $line -match '\*\*(\d+)\*\*') { return [double]$Matches[1] }
    }
  } catch {}
  if (Test-Path $docPath) {
    try {
      $raw = Get-Content $docPath -Raw -ErrorAction Stop
      if ($raw -match 'Vivaldi[^\r\n]*\|\s*(\d+)\s*\|\s*(\d+)\s*\|\s*(\d+)\s*\|\s*(\d+)\s*\|\s*\*\*(\d+)\*\*') { return [double]$Matches[5] }
    } catch {}
  }
  return 604.0
}

function Invoke-SelfTest {
  $failed = 0
  $check = {
    param([string]$Name, [bool]$Pass)
    if ($Pass) { Write-Host "ok     $Name" } else { Write-Host "FAIL   $Name"; $script:stFail++ }
  }
  $script:stFail = 0
  $s = Get-Stats @(10, 20, 30, 40, 200)
  & $check 'stats n' ($s.n -eq 5)
  & $check 'stats p50' ([double]$s.p50Ms -eq 30)
  & $check 'stats p95' ([double]$s.p95Ms -eq 200)
  & $check 'stats max' ([double]$s.maxMs -eq 200)
  $pass = [ordered]@{ open = @{ p95Ms = 40 }; startpage = @{ p95Ms = 50 }; switch = @{ p95Ms = 60 }; resize = @{ p95Ms = 70 }; close = @{ p95Ms = 80 } }
  $slow = [ordered]@{ open = @{ p95Ms = 40 }; startpage = @{ p95Ms = 50 }; switch = @{ p95Ms = 60 }; resize = @{ p95Ms = 100 }; close = @{ p95Ms = 200 } }
  & $check 'all latencies under limit pass' (@(Get-LatencyFailures $pass 100).Count -eq 0)
  $f = @(Get-LatencyFailures $slow 100)
  & $check 'p95 at/over limit fails' ($f.Count -eq 2 -and ($f -contains 'resize da janela') -and ($f -contains 'fechar aba'))
  & $check 'ram 10x pass at exact tenth' (Test-RamGate 60.4 604)
  & $check 'ram 10x fail above tenth' (-not (Test-RamGate 61 604))
  & $check 'ram baseline parse' ((Get-VivaldiBaselineMB) -eq 604)
  exit ([int]($script:stFail -gt 0))
}

if ($SelfTest) { Invoke-SelfTest }

function Resolve-GodriExe {
  if ($GodriExe) {
    if (-not (Test-Path $GodriExe)) { throw "godri.exe not found: $GodriExe" }
    return (Resolve-Path $GodriExe).Path
  }
  $candidates = @(
    (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
    (Join-Path $PSScriptRoot '..\..\..\godri\target\release\godri.exe'),
    (Join-Path $env:USERPROFILE 'Documents\Github\godri\target\release\godri.exe')
  )
  foreach ($c in $candidates) {
    if (Test-Path $c) { return (Resolve-Path $c).Path }
  }
  foreach ($c in $candidates) { Write-Host "checked: $c" }
  throw 'godri.exe not found; build release or pass -GodriExe'
}

function Quote-Arg([string]$s) { '"' + ($s -replace '"', '\"') + '"' }

if (-not ('SimHost' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class SimHost {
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
  [DllImport("kernel32", SetLastError = true)] public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("user32", CharSet = CharSet.Unicode)] public static extern IntPtr CreateDesktop(string name, IntPtr d, IntPtr dm, int f, int access, IntPtr sa);
  [DllImport("user32")] public static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] public static extern bool EnumDesktopWindows(IntPtr d, Proc f, IntPtr l);
  [DllImport("user32")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public delegate bool Proc(IntPtr h, IntPtr l);
  public static IntPtr FindWindow(IntPtr desk, uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumDesktopWindows(desk, (h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid) return true;
      var t = new StringBuilder(256); GetWindowText(h, t, 256);
      if (t.ToString() == title) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
}

if (-not ('SimTree' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class SimTree {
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
    if ($c.CommandLine -and $marker -and $c.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$c.ProcessId) }
  }
  $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-RunProcessIdsFast([int]$root) {
  try { return @([SimTree]::Descendants($root)) } catch { return @() }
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

function Stop-Run([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $procs = @(Get-RunProcesses $root $marker)
    if ($procs.Count -eq 0) { return }
    foreach ($p in $procs) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 700
  }
}

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}

$resizeCs = @'
using System;
using System.Runtime.InteropServices;
public static class SimResize {
  [DllImport("user32.dll", SetLastError = true)]
  static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32", CharSet = CharSet.Unicode)]
  static extern IntPtr OpenDesktop(string name, int flags, bool inherit, int access);
  [DllImport("user32", SetLastError = true)]
  static extern bool SetThreadDesktop(IntPtr h);
  public static void Main(string[] args) {
    long h = long.Parse(args[0]);
    int x = int.Parse(args[1]), y = int.Parse(args[2]);
    string desk = args[3];
    IntPtr hdesk = OpenDesktop(desk, 0, false, 0x10000000);
    if (hdesk != IntPtr.Zero) SetThreadDesktop(hdesk);
    IntPtr hwnd = new IntPtr(h);
    Console.WriteLine("READY");
    Console.Out.Flush();
    string line;
    while ((line = Console.ReadLine()) != null) {
      var p = line.Trim().Split(' ');
      if (p.Length == 1 && p[0] == "quit") break;
      if (p.Length != 3 || p[0] != "resize") { Console.WriteLine("ERR bad"); Console.Out.Flush(); continue; }
      int w = int.Parse(p[1]), hh = int.Parse(p[2]);
      bool ok = SetWindowPos(hwnd, IntPtr.Zero, x, y, w, hh, 0x14);
      Console.WriteLine((ok ? "OK" : "ERR") + " " + Marshal.GetLastWin32Error());
      Console.Out.Flush();
    }
  }
}
'@

$driverJs = @'
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import readline from 'node:readline';

const [scratchDir, devPortStr, driverOut, helperExe, hwndStr, deskName, openCountStr, switchCountStr, resizeCountStr] = process.argv.slice(2);
const devPort = Number(devPortStr);
const OPEN_COUNT = Number(openCountStr) || 12;
const SWITCH_COUNT = Number(switchCountStr) || 24;
const RESIZE_COUNT = Number(resizeCountStr) || 12;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const stageFile = `${scratchDir}/stage.txt`;
const stage = (s) => { try { fs.writeFileSync(stageFile, s); } catch {} };

const metrics = {
  ok: true,
  samples: { open: [], startpage: [], switch: [], resize: [], close: [] },
  details: { open: [], switch: [], resize: [], close: [] },
  errors: []
};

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

let ws, helper;
try {
  const ui = await findUiTarget();
  ws = new WebSocket(ui.webSocketDebuggerUrl);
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

  let initial = null;
  for (let i = 0; i < 300; i++) {
    try {
      const r = await evRaw(`JSON.stringify((()=>{ if(!window.T||!T.store||!T.ipc||T.ipc.isMock||!window.godri) return null; const s=T.store.get(); if(!s.tabs.length) return null; const a=s.tabs.find(t=>t.active); return {tabs:s.tabs.length, active:a?a.id:null, url:a?a.url:null}; })())`);
      if (r) {
        const v = JSON.parse(r);
        if (v && v.tabs > 0) { initial = v; break; }
      }
    } catch {}
    await sleep(150);
  }
  if (!initial) throw new Error('UI did not become ready');
  let osReducedMotion = null;
  try { osReducedMotion = await evRaw(`window.matchMedia('(prefers-reduced-motion: reduce)').matches`); } catch {}
  // Measure the default UI path (animations on) even when the machine/session has reduced motion set.
  let motionEmulated = false;
  try {
    await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
    motionEmulated = true;
  } catch {}
  try {
    metrics.environment = await evJson(`JSON.stringify({ osReducedMotion: ${JSON.stringify(osReducedMotion)}, motionEmulated: ${JSON.stringify(motionEmulated)}, reducedMotion: T.util.reducedMotion(), visibility: document.visibilityState, dpr: devicePixelRatio, innerW: innerWidth, innerH: innerHeight })`);
  } catch {}

  const install = `(() => {
    if (window.__sa) return true;
    const sa = window.__sa = { t0: 0, tabCount: 0, tabsActive: null, tabsUrl: null, tabsAt: 0, contentAt: 0, contentUrl: null, startAt: 0, layoutAt: 0, layoutRect: null, winStateAt: 0, resizeEventAt: 0, innerW: innerWidth, innerH: innerHeight };
    const origTabs = T.tabs.render;
    T.tabs.render = function () {
      origTabs.apply(this, arguments);
      const s = T.store.get();
      sa.tabCount = s.tabs.length;
      const a = s.tabs.find((t) => t.active);
      sa.tabsActive = a ? a.id : null;
      sa.tabsUrl = a ? a.url : null;
      sa.tabsAt = performance.now();
    };
    const origContent = T.content.render;
    T.content.render = function () {
      origContent.apply(this, arguments);
      const a = T.store.activeTab();
      sa.contentUrl = a ? a.url : null;
      sa.contentAt = performance.now();
    };
    const origStart = T.startpage.update;
    T.startpage.update = function () {
      origStart.apply(this, arguments);
      sa.startAt = performance.now();
    };
    const origSend = T.ipc.send;
    T.ipc.send = function (cmd, fields) {
      if (cmd === "layout") { sa.layoutAt = performance.now(); sa.layoutRect = fields; }
      return origSend(cmd, fields);
    };
    const origWs = window.godri.onWindowState;
    window.godri.onWindowState = function (x) {
      sa.winStateAt = performance.now();
      try { origWs(x); } catch (e) {}
    };
    window.addEventListener("resize", function () {
      sa.resizeEventAt = performance.now();
      sa.innerW = innerWidth;
      sa.innerH = innerHeight;
    }, true);
    sa.armClick = function () {
      sa.t0 = 0;
      const h = function () { sa.t0 = performance.now(); window.removeEventListener("click", h, true); };
      window.addEventListener("click", h, true);
    };
    sa.mark = function () { sa.t0 = performance.now(); return sa.t0; };
    sa.waitFor = function (cond, timeoutMs) {
      return new Promise((resolve) => {
        const limit = performance.now() + (timeoutMs || 6000);
        let mo = null, raf = 0, timer = 0, finished = false;
        const finish = (ok) => {
          if (finished) return; finished = true;
          try { if (mo) mo.disconnect(); } catch (e) {}
          cancelAnimationFrame(raf); clearTimeout(timer);
          resolve({ ok, ms: performance.now() - sa.t0, at: performance.now() });
        };
        const check = () => {
          let v = false;
          try { v = !!cond(sa, T.store.get(), document); } catch (e) {}
          if (v) { finish(true); return true; }
          if (performance.now() > limit) { finish(false); return true; }
          return false;
        };
        mo = new MutationObserver(check);
        mo.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "data-id", "aria-selected", "style"] });
        const tick = () => { if (!finished && !check()) raf = requestAnimationFrame(tick); };
        raf = requestAnimationFrame(tick);
        timer = setTimeout(() => check(), timeoutMs || 6000);
      });
    };
    return true;
  })()`;
  if ((await evRaw(install)) !== true) throw new Error('failed to install instrumentation');

  const mouse = (type, x, y) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
  async function clickPoint(x, y) {
    await mouse('mouseMoved', x, y);
    await mouse('mousePressed', x, y);
    await mouse('mouseReleased', x, y);
  }
  async function armAndClick(sel) {
    const pt = await evJson(`JSON.stringify((()=>{ const e=document.querySelector(${JSON.stringify(sel)}); if(!e) return null; const r=e.getBoundingClientRect(); if(r.width<1||r.height<1) return null; const x=Math.round(r.left+r.width/2), y=Math.round(r.top+r.height/2); const top=document.elementFromPoint(x,y); if(!top || !e.contains(top)) return { x, y, blocked: top ? String(top.className || top.tagName) : 'null' }; return { x, y }; })())`);
    if (!pt) throw new Error('element not found or invisible: ' + sel);
    if (pt.blocked) throw new Error('element covered: ' + sel + ' by ' + pt.blocked);
    await evRaw('window.__sa.armClick(); true');
    await clickPoint(pt.x, pt.y);
  }
  async function waitFor(condSrc, timeoutMs) {
    return await evJson(`(async()=>JSON.stringify(await window.__sa.waitFor(${condSrc}, ${timeoutMs || 6000})))()`);
  }
  async function snap() {
    return await evJson(`JSON.stringify((()=>{ const s=window.__sa; const a=T.store.activeTab(); return { t0:s.t0, tabCount:s.tabCount, tabsActive:s.tabsActive, tabsUrl:s.tabsUrl, tabsAt:s.tabsAt, contentAt:s.contentAt, contentUrl:s.contentUrl, startAt:s.startAt, layoutAt:s.layoutAt, layoutRect:s.layoutRect, winStateAt:s.winStateAt, resizeEventAt:s.resizeEventAt, innerW:s.innerW, innerH:s.innerH, stateTabs:T.store.get().tabs.length, active:a?{id:a.id,url:a.url}:null, domTab: !!document.querySelector('#tabbar .tabs-scroll .tab[data-id="' + (s.tabsActive||'') + '"]'), domActive: !!document.querySelector('#tabbar .tabs-scroll .tab.active'), startMounted: !!document.querySelector('#internal .start'), startVisible: !!document.querySelector('#internal.on .start'), internalOn: document.querySelector('#internal').classList.contains('on') }; })())`);
  }
  async function waitIdle(maxMs = 450) {
    const end = Date.now() + maxMs;
    while (Date.now() < end) {
      const busy = await evRaw(`document.querySelectorAll('.tab.anim, .stack.anim').length`);
      if (!busy) return;
      await sleep(25);
    }
  }
  async function ensureTabVisible(id) {
    await evRaw(`(()=>{ const bar=document.querySelector('#tabbar .tabs-scroll'); if(!bar) return false; const el=bar.querySelector('.tab[data-id="${id}"]'); if(!el) return false; const br=bar.getBoundingClientRect(), r=el.getBoundingClientRect(); if(r.left < br.left+2 || r.right > br.right-2) el.scrollIntoView({block:'nearest',inline:'center'}); return true; })()`);
    await evRaw('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(true))))');
  }
  async function visibleTabIds() {
    return await evJson(`JSON.stringify((()=>{ const s=T.store.get(), bar=document.querySelector('#tabbar .tabs-scroll'); if(!bar) return []; const sr=bar.getBoundingClientRect(); const out=[]; for(const t of s.tabs){ const el=bar.querySelector('.tab[data-id="'+t.id+'"]'); if(!el) continue; const r=el.getBoundingClientRect(); const cx=r.left+r.width/2, cy=r.top+r.height/2; if(cx<=sr.left+2||cx>=sr.right-2||cy<=sr.top||cy>=sr.bottom) continue; const top=document.elementFromPoint(cx,cy); if(top && el.contains(top)) out.push(t.id); } return out; })())`);
  }

  async function openOnce() {
    const before = await evJson(`JSON.stringify((()=>{ const s=T.store.get(); return { count:s.tabs.length, ids:s.tabs.map(t=>t.id), active:(s.tabs.find(t=>t.active)||{}).id }; })())`);
    await armAndClick('#tabbar button[aria-label="Nova aba"]');
    const condOpen = `(sa, s, d) => sa.t0 > 0 && s.tabs.length === ${before.count + 1} && sa.tabCount === ${before.count + 1} && sa.tabsActive != null && !${JSON.stringify(before.ids)}.includes(sa.tabsActive) && sa.tabsAt > sa.t0 && !!d.querySelector('#tabbar .tabs-scroll .tab.active[data-id="' + sa.tabsActive + '"]')`;
    const wOpen = await waitFor(condOpen, 6000);
    const sOpen = await snap();
    if (!wOpen.ok) return { ok: false, stage: 'open', snap: sOpen };
    const condStart = `(sa, s, d) => sa.t0 > 0 && sa.startAt > sa.t0 && sa.contentUrl === 'godri://start' && !!d.querySelector('#internal.on .start') && !!d.querySelector('#internal.on .start .dial')`;
    const wStart = await waitFor(condStart, 6000);
    const sStart = await snap();
    return { ok: wStart.ok, id: sOpen.tabsActive, openMs: sOpen.tabsAt - sOpen.t0, startpageMs: sStart.startAt - sStart.t0, activeUrl: sStart.active ? sStart.active.url : null, startMounted: sStart.startMounted, startVisible: sStart.startVisible, snap: sStart };
  }

  async function closeOnce(id, expectCount) {
    await ensureTabVisible(id);
    await waitIdle(250);
    await armAndClick(`#tabbar .tabs-scroll .tab[data-id="${id}"] .x`);
    const cond = `(sa, s, d) => sa.t0 > 0 && s.tabs.length === ${expectCount} && sa.tabCount === ${expectCount} && sa.tabsAt > sa.t0 && !s.tabs.some(t => t.id === ${id}) && !d.querySelector('#tabbar .tabs-scroll .tab[data-id="${id}"]')`;
    const w = await waitFor(cond, 8000);
    const sp = await snap();
    return { ok: w.ok, id, closeMs: sp.tabsAt - sp.t0, remaining: sp.stateTabs };
  }

  // Warm-up (not recorded): open one tab and close it.
  stage('warmup');
  try {
    const w = await openOnce();
    await waitIdle();
    if (w.ok && w.id) {
      await sleep(60);
      const beforeCount = (await evJson(`JSON.stringify(T.store.get().tabs.length)`));
      await closeOnce(w.id, beforeCount - 1);
    }
  } catch (e) { metrics.warmupError = String(e && e.message || e); }
  await sleep(250);
  const boot = await evJson(`JSON.stringify((()=>{ const s=T.store.get(); return { tabs:s.tabs.map(t=>({id:t.id,url:t.url,active:t.active,engine:t.engine})) }; })())`);
  if (boot.tabs.length !== 1) throw new Error('expected 1 tab after warmup, got ' + boot.tabs.length);

  // 1) open tabs + load startpage
  stage('open');
  const openedIds = [];
  for (let i = 0; i < OPEN_COUNT; i++) {
    const r = await openOnce();
    metrics.details.open.push({ ok: r.ok, id: r.id, openMs: r.openMs, startpageMs: r.startpageMs, activeUrl: r.activeUrl, startMounted: r.startMounted, startVisible: r.startVisible });
    if (!r.ok) { metrics.errors.push('open sample ' + i + ' failed'); continue; }
    openedIds.push(r.id);
    metrics.samples.open.push(r.openMs);
    metrics.samples.startpage.push(r.startpageMs);
    await waitIdle();
    await sleep(20);
  }
  stage('opened');
  await sleep(700);

  // 2) switch tabs
  stage('switch');
  let active = (await evJson(`JSON.stringify((T.store.activeTab()||{}).id || null)`));
  let visible = await visibleTabIds();
  for (let i = 0; i < SWITCH_COUNT; i++) {
    const all = await evJson(`JSON.stringify(T.store.get().tabs.map(t => ({ id: t.id, active: !!t.active })))`);
    const others = all.filter((t) => !t.active).map((t) => t.id);
    if (!others.length) throw new Error('no other tab to switch to');
    let target = null;
    let cand = await visibleTabIds();
    cand = cand.filter((id) => others.includes(id));
    if (cand.length) target = cand[i % cand.length];
    else { target = others[i % others.length]; await ensureTabVisible(target); cand = (await visibleTabIds()).filter((id) => others.includes(id) && id === target); if (!cand.length) { target = null; } }
    if (target == null) { await ensureTabVisible(others[0]); target = others[0]; }
    await ensureTabVisible(target);
    await armAndClick(`#tabbar .tabs-scroll .tab[data-id="${target}"]`);
    const cond = `(sa, s, d) => sa.t0 > 0 && sa.tabsActive === ${target} && sa.tabsAt > sa.t0 && sa.contentAt > sa.t0 && !!d.querySelector('#tabbar .tabs-scroll .tab.active[data-id="${target}"]')`;
    const w = await waitFor(cond, 6000);
    const sp = await snap();
    const ms = Math.max(sp.tabsAt, sp.contentAt) - sp.t0;
    metrics.details.switch.push({ ok: w.ok, id: target, ms, active: sp.tabsActive, contentUrl: sp.contentUrl });
    if (!w.ok) { metrics.errors.push('switch sample ' + i + ' failed'); continue; }
    metrics.samples.switch.push(ms);
    active = target;
    await sleep(20);
  }
  stage('switched');
  await sleep(400);

  // 3) window resize via native helper process
  stage('resize');
  if (!helperExe || !hwndStr) throw new Error('resize helper not provided');
  helper = spawn(helperExe, [hwndStr, '80', '80', deskName], { windowsHide: true, stdio: ['pipe', 'pipe', 'ignore'] });
  const rl = readline.createInterface({ input: helper.stdout });
  const helperLines = [];
  let helperWaiter = null;
  rl.on('line', (l) => { if (helperWaiter) { const w = helperWaiter; helperWaiter = null; w(l); } else helperLines.push(l); });
  const nextHelper = () => {
    if (helperLines.length) return Promise.resolve(helperLines.shift());
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error('resize helper timeout')), 3000);
      helperWaiter = (l) => { clearTimeout(timer); resolve(l); };
    });
  };
  const readyLine = await nextHelper();
  if (readyLine !== 'READY') throw new Error('resize helper not ready: ' + readyLine);
  const sizes = [[1200, 760], [1400, 880]];
  for (let i = 0; i < RESIZE_COUNT; i++) {
    const [w, h] = sizes[i % sizes.length];
    const t0 = await evRaw('window.__sa.mark()');
    helper.stdin.write(`resize ${w} ${h}\n`);
    const ack = await nextHelper();
    const cond = `(sa, s, d) => sa.t0 >= ${t0} && sa.resizeEventAt > sa.t0 && sa.layoutAt > sa.t0 && sa.winStateAt > sa.t0 && innerWidth === ${w} && innerHeight === ${h}`;
    const wait = await waitFor(cond, 5000);
    const sp = await snap();
    const ms = Math.max(sp.resizeEventAt, sp.layoutAt, sp.winStateAt) - sp.t0;
    metrics.details.resize.push({ ok: wait.ok && ack.startsWith('OK'), ack, ms, w, h, innerW: sp.innerW, innerH: sp.innerH, layoutRect: sp.layoutRect, layoutMs: sp.layoutAt - sp.t0, eventMs: sp.resizeEventAt - sp.t0, winStateMs: sp.winStateAt - sp.t0 });
    if (!(wait.ok && ack.startsWith('OK'))) { metrics.errors.push('resize sample ' + i + ' failed: ' + ack + ' wait=' + wait.ok); continue; }
    metrics.samples.resize.push(ms);
    await sleep(80);
  }
  stage('resized');
  await sleep(300);

  // 4) close tabs; pause at 5 tabs for the RAM comparison
  stage('close');
  const closeIds = openedIds.slice();
  let remaining = (await evJson(`JSON.stringify(T.store.get().tabs.length)`));
  const pauseAt = 5;
  const closesForFive = Math.max(0, remaining - pauseAt);
  for (let i = 0; i < closeIds.length; i++) {
    const id = closeIds[i];
    const beforeCount = remaining;
    const r = await closeOnce(id, beforeCount - 1);
    remaining = beforeCount - 1;
    metrics.details.close.push({ ok: r.ok, id, closeMs: r.closeMs });
    if (!r.ok) { metrics.errors.push('close sample ' + i + ' failed'); }
    else metrics.samples.close.push(r.closeMs);
    if (i + 1 === closesForFive) {
      stage('five');
      await sleep(4200);
      stage('close-tail');
    }
    await sleep(20);
  }
  stage('closed');
  await sleep(200);

  const final = await snap();
  metrics.final = { tabs: final.stateTabs, active: final.active };
  metrics.completedAt = new Date().toISOString();
  if (metrics.errors.length) metrics.ok = false;
  try { await evRaw(`T.ipc.send('window_close'); true`); } catch {}
  try { if (helper) { helper.stdin.write('quit\n'); helper.kill(); } } catch {}
  await sleep(1200);
  try { ws.close(); } catch {}
} catch (err) {
  metrics.ok = false;
  metrics.error = String(err && err.stack || err);
  try { fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2)); } catch {}
  try { if (helper) helper.kill(); } catch {}
  try { await evRaw(`T.ipc.send('window_close'); true`); } catch {}
  try { if (ws) ws.close(); } catch {}
  await sleep(800);
  process.exit(1);
}

fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2));
process.exit(metrics.ok ? 0 : 1);
'@

# ---------- main ----------
$Out = [IO.Path]::GetFullPath($Out)
$Scratch = [IO.Path]::GetFullPath($Scratch)
$exe = Resolve-GodriExe
$nodeCmd = (Get-Command node -ErrorAction SilentlyContinue).Source
if (-not $nodeCmd) { Write-Host 'ERROR node not found'; exit 2 }
$vivaldiMB = Get-VivaldiBaselineMB
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null

$profileRoot = Join-Path $Scratch 'profile'
$appData = Join-Path $profileRoot 'appdata'
$localAppData = Join-Path $profileRoot 'localappdata'
$wv2 = Join-Path $profileRoot 'wv2'
New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localAppData, $wv2 | Out-Null
$settingsPath = Join-Path $appData 'Godri\settings.json'
Set-Content -Path $settingsPath -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}' -Encoding utf8

$driverPath = Join-Path $Scratch 'driver.mjs'
Set-Content -Path $driverPath -Value $driverJs -Encoding utf8
$driverOut = Join-Path $Scratch 'driver-metrics.json'
$stageFile = Join-Path $Scratch 'stage.txt'
$nodeLog = Join-Path $Scratch 'node.log'
$nodeErr = Join-Path $Scratch 'node.err.log'
$appLog = Join-Path $Scratch 'app.log'

# Native resize helper (tiny C# exe so Node can call SetWindowPos with low latency).
$resizeCsPath = Join-Path $Scratch 'resize-helper.cs'
$resizeExe = Join-Path $Scratch 'resize-helper.exe'
Set-Content -Path $resizeCsPath -Value $resizeCs -Encoding utf8
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) { $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319\csc.exe' }
if (-not (Test-Path $csc)) { Write-Host 'ERROR csc.exe not found (needed for the resize helper)'; exit 2 }
$cscOut = Join-Path $Scratch 'csc.out.log'
$cscErr = Join-Path $Scratch 'csc.err.log'
$cscArgs = '/nologo /optimize+ /out:' + (Quote-Arg $resizeExe) + ' ' + (Quote-Arg $resizeCsPath)
$cscProc = Start-Process -FilePath $csc -ArgumentList $cscArgs -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput $cscOut -RedirectStandardError $cscErr
if ($cscProc.ExitCode -ne 0 -or -not (Test-Path $resizeExe)) {
  Write-Host "ERROR failed to build resize helper: $(Get-Content $cscErr -Raw -ErrorAction SilentlyContinue)"
  exit 2
}

$devPort = Get-FreePort
$deskName = "godri-sim-$PID"
$desk = [IntPtr]::Zero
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
$fgBefore = [SimHost]::GetForegroundWindow()
$fgAfterLaunch = $fgBefore
$fgAfter = $fgBefore
$hwnd = [IntPtr]::Zero
$baselineMB = 0

try {
  $desk = [SimHost]::CreateDesktop($deskName, [IntPtr]::Zero, [IntPtr]::Zero, 0, 0x10000000, [IntPtr]::Zero)
  if ($desk -eq [IntPtr]::Zero) { throw 'CreateDesktop failed' }
  $savedEnv = @{}
  $overrides = @{
    APPDATA = $appData
    LOCALAPPDATA = $localAppData
    WEBVIEW2_USER_DATA_FOLDER = $wv2
    GODRI_DEVTOOLS_PORT = "$devPort"
  }
  foreach ($k in $overrides.Keys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k)
    [Environment]::SetEnvironmentVariable($k, $overrides[$k])
  }
  try {
    Write-Host "launching: $exe (hidden desktop $deskName, isolated profile under $profileRoot)"
    $fs = [IO.File]::Open($appLog, 'Append', 'Write', 'ReadWrite')
    try {
      $h = $fs.SafeFileHandle.DangerousGetHandle()
      [void][SimHost]::SetHandleInformation($h, 1, 1)
      $si = New-Object SimHost+SI
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.flags = 0x1 -bor 0x100
      $si.show = 1
      $si.desk = $deskName
      $si.hout = $h; $si.herr = $h
      $pi = New-Object SimHost+PI
      $ok = [SimHost]::CreateProcess($exe, "`"$exe`"", [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exe), [ref]$si, [ref]$pi)
      if (-not $ok) { throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
      $rootPid = [int]$pi.pid
    } finally { $fs.Close() }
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

  $hwnd = [IntPtr]::Zero
  for ($i = 0; $i -lt 40 -and $hwnd -eq [IntPtr]::Zero; $i++) {
    $hwnd = [SimHost]::FindWindow($desk, [uint32]$rootPid, 'Godri')
    if ($hwnd -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 150 }
  }
  if ($hwnd -eq [IntPtr]::Zero) { throw 'Godri main window not found on hidden desktop' }
  $fgAfterLaunch = [SimHost]::GetForegroundWindow()

  # Warm up perf counters and sample the 1-tab baseline after settling.
  try { Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Select-Object -First 1 | Out-Null } catch {}
  Start-Sleep -Milliseconds 2500
  $baselineMB = 0
  for ($i = 0; $i -lt 2; $i++) {
    $ids = @(Get-RunProcessIdsFast $rootPid)
    $mb = Get-PrivateMBIds $ids
    $baselineMB = [int]$mb
    $samples.Add([ordered]@{ t = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 2); phase = 'baseline'; privateMB = [int]$mb; procs = @($ids).Count })
    $sampleCount++
    Start-Sleep -Milliseconds 350
  }
  $byPhase['baseline'] = [ordered]@{ maxMB = $baselineMB; lastMB = $baselineMB; samples = 2 }

  $nodeArgLine = @(
    (Quote-Arg $driverPath),
    (Quote-Arg $Scratch),
    (Quote-Arg "$devPort"),
    (Quote-Arg $driverOut),
    (Quote-Arg $resizeExe),
    (Quote-Arg "$($hwnd.ToInt64())"),
    (Quote-Arg $deskName),
    (Quote-Arg "$OpenCount"),
    (Quote-Arg "$SwitchCount"),
    (Quote-Arg "$ResizeCount")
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
    $phase = 'start'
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
    if ($samples.Count -lt 800) {
      $samples.Add([ordered]@{ t = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 2); phase = $phase; privateMB = [int]$mb; procs = $procCount })
    }
    Start-Sleep -Milliseconds 250
  }
  try { $nodeProc.WaitForExit(2000) | Out-Null } catch {}
  if ($timedOut) { throw "driver timed out after $TimeoutSec s" }
  if ($nodeProc.ExitCode -ne 0) {
    $errText = ''
    try { $errText = (Get-Content $nodeErr -Raw -ErrorAction SilentlyContinue) } catch {}
    if (Test-Path $driverOut) {
      $driverMetrics = Get-Content $driverOut -Raw | ConvertFrom-Json
    }
    throw "driver exited $($nodeProc.ExitCode): $errText"
  }
  if (-not (Test-Path $driverOut)) { throw 'driver did not write metrics' }
  $driverMetrics = Get-Content $driverOut -Raw | ConvertFrom-Json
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
  $fgAfter = [SimHost]::GetForegroundWindow()
  if ($desk -ne [IntPtr]::Zero) { try { [void][SimHost]::CloseDesktop($desk) } catch {} }
}

# Isolation evidence collected before the scratch folder is removed.
$wv2Files = 0
try { if (Test-Path $wv2) { $wv2Files = @(Get-ChildItem $wv2 -Recurse -File -ErrorAction SilentlyContinue).Count } } catch {}
$fgSame = ($fgBefore -eq $fgAfterLaunch) -and ($fgBefore -eq $fgAfter)
$appNotForeground = ($hwnd -ne [IntPtr]::Zero -and $fgAfterLaunch -ne $hwnd)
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
  foregroundBefore = $fgBefore.ToInt64()
  foregroundAfterLaunch = $fgAfterLaunch.ToInt64()
  foregroundAfter = $fgAfter.ToInt64()
  foregroundUnchanged = $fgSame
  appWindowNotForeground = $appNotForeground
  launch = "CreateDesktop($deskName) + CREATE_NO_WINDOW"
}
$isolated = $isolation.appDataDiffersFromUserProfile -and $isolation.localAppDataDiffersFromUserProfile -and $isolation.settingsInScratch -and $isolation.webview2Populated

$lat = [ordered]@{}
if ($driverMetrics) {
  foreach ($k in 'open', 'startpage', 'switch', 'resize', 'close') {
    $vals = @($driverMetrics.samples.PSObject.Properties[$k].Value)
    $lat[$k] = Get-Stats $vals
  }
}

$fiveMB = $null
if ($driverMetrics) {
  $fiveSamples = @($samples | Where-Object { $_.phase -eq 'five' })
  if ($fiveSamples.Count) { $fiveMB = [int]$fiveSamples[-1].privateMB }
  elseif ($byPhase.Contains('five')) { $fiveMB = [int]$byPhase['five'].lastMB }
}
if ($null -eq $fiveMB) { $fiveMB = 0 }
$targetMB = [math]::Round($vivaldiMB / 10, 1)
$ratio = if ($fiveMB -gt 0) { [math]::Round($vivaldiMB / $fiveMB, 1) } else { $null }
$ramGate = Test-RamGate $fiveMB $vivaldiMB

$failedLatency = @()
if ($driverMetrics) { $failedLatency = @(Get-LatencyFailures $lat 100) }
$latencyGate = ($failedLatency.Count -eq 0)

$result = [ordered]@{
  issue = 143
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  exe = $exe
  exeMB = [math]::Round((Get-Item $exe).Length / 1MB, 1)
  machine = [ordered]@{
    os = [Environment]::OSVersion.VersionString
    ps = $PSVersionTable.PSVersion.ToString()
    node = (& node --version)
  }
  config = [ordered]@{
    openCount = $OpenCount
    switchCount = $SwitchCount
    resizeCount = $ResizeCount
    timeoutSec = $TimeoutSec
    enginePolicy = 'auto'
    settlement = 'fresh isolated profile, hidden desktop, 1 startpage tab baseline / 5 tabs RAM'
    latencyLimitMs = 100
    ramMultiplierTarget = 10
  }
  isolation = $isolation
  isolated = [bool]$isolated
  latencies = $lat
  latencyGate = [ordered]@{
    passed = [bool]$latencyGate
    failing = @($failedLatency)
  }
  ram = [ordered]@{
    baselineMB = [int]$baselineMB
    fiveTabsMB = [int]$fiveMB
    peakMB = [int]$peakMB
    maxProcesses = [int]$maxProcs
    samples = $sampleCount
    byPhase = $byPhase
    vivaldiFiveTabsMB = [double]$vivaldiMB
    targetMB = [double]$targetMB
    ratioVsVivaldi = $ratio
    gatePassed = [bool]$ramGate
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
elseif (-not $latencyGate) { $result.exitCode = 1 }
elseif (-not $ramGate) { $result.exitCode = 1 }
elseif (-not $cleanup.clean) { $result.exitCode = 1 }
elseif (-not $isolated) { $result.exitCode = 1 }
elseif (-not $appNotForeground) { $result.exitCode = 1 }

$resultPath = Join-Path $Out 'results.json'
$result | ConvertTo-Json -Depth 12 | Set-Content -Path $resultPath -Encoding utf8

if ($driverMetrics) {
  $parts = foreach ($k in 'open', 'startpage', 'switch', 'resize', 'close') {
    $s = $lat[$k]
    ("{0} p50={1} p95={2} max={3}" -f $k, $s.p50Ms, $s.p95Ms, $s.maxMs)
  }
  Write-Host ("latency ms: " + ($parts -join ' | '))
  Write-Host ("RAM private: baseline={0} MB fiveTabs={1} MB peak={2} MB | Vivaldi 5tabs={3} MB target={4} MB ratio={5}x (10x met={6})" -f $baselineMB, $fiveMB, $peakMB, $vivaldiMB, $targetMB, $ratio, $ramGate)
  Write-Host ("latency gate (<100 ms p95) met={0} failing=[{1}]" -f $latencyGate, ($failedLatency -join ', '))
} else {
  Write-Host ("latency: no data | RAM baseline={0} MB peak={1} MB" -f $baselineMB, $peakMB)
}
Write-Host ("cleanup clean={0} remaining={1} | isolated={2} | appNotForeground={3} | duration={4}s" -f $cleanup.clean, $cleanup.remaining, $isolated, $appNotForeground, $result.durationSec)
Write-Host "results: $resultPath"
if ($fatal) { Write-Host "ERROR $fatal" }

if (-not $KeepScratch) {
  try { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue } catch {}
}
exit ([int]$result.exitCode)

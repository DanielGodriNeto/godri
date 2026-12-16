<#
  Native UI parity screenshot probe (GODRI_NATIVE_UI=1).

  Launches godri.exe in a throw-away profile under -Scratch (APPDATA,
  LOCALAPPDATA, WEBVIEW2_USER_DATA_FOLDER), hidden/minimized without stealing
  focus (SW_SHOWMINNOACTIVE | CREATE_NO_WINDOW via CreateProcess), serves a
  local test page on 127.0.0.1 via HttpListener and captures real PNGs with
  PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT=2):
    01-startpage, 02-menu, 03-sidebar, 04-new-tab, 05-navigated
  Clicks/keys go through PostMessageW only (no focus stealing, no SendInput).
  Validates each PNG (> 2048 bytes, >= 4 distinct sampled pixel colors) and
  cleans only this run's process tree / scratch-marked processes.

  Usage:
    scripts/native-ui-parity.ps1 [-GodriExe path] [-Out dir] [-Scratch dir]
                                 [-TimeoutSec 60] [-KeepScratch]
  Exit codes: 0 ok, 1 gate reprovado, 2 nao foi possivel medir.
#>
param(
  [string]$GodriExe = '',
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out\native-ui-parity'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-native-parity'),
  [int]$TimeoutSec = 60,
  [switch]$KeepScratch
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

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
  foreach ($c in $candidates) { if (Test-Path $c) { return (Resolve-Path $c).Path } }
  foreach ($c in $candidates) { Write-Host "checked: $c" }
  throw 'godri.exe not found; build release or pass -GodriExe'
}

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}

$winCs = @'
using System;
using System.Runtime.InteropServices;

public static class ParityWin {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential)]
  public struct RECT { public int Left, Top, Right, Bottom; }

  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)] public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("user32.dll", SetLastError = true)] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeoutW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam, uint flags, uint timeout, out IntPtr result);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint code, uint mapType);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern short VkKeyScan(char ch);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);
}
'@

if (-not ('ParityWin' -as [type])) {
  Add-Type -TypeDefinition $winCs
}

$capCs = @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class ParityCap {
  [StructLayout(LayoutKind.Sequential)]
  public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);

  public static int Main(string[] args) {
    if (args.Length < 3 || args[0] != "capture") {
      Console.Error.WriteLine("usage: capture <hwnd> <path>");
      return 2;
    }
    try {
      SetProcessDPIAware();
      IntPtr hwnd = new IntPtr(long.Parse(args[1]));
      RECT r;
      if (!GetWindowRect(hwnd, out r)) { Console.Error.WriteLine("GetWindowRect failed"); return 3; }
      int w = r.Right - r.Left, h = r.Bottom - r.Top;
      if (w <= 0 || h <= 0) { Console.Error.WriteLine("bad window size"); return 3; }
      using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb)) {
        using (var g = Graphics.FromImage(bmp)) {
          IntPtr dc = g.GetHdc();
          try { PrintWindow(hwnd, dc, 2); } finally { g.ReleaseHdc(dc); }
        }
        bmp.Save(args[2], ImageFormat.Png);
      }
      Console.WriteLine("OK " + w + "x" + h);
      return 0;
    } catch (Exception e) {
      Console.Error.WriteLine(e.Message);
      return 4;
    }
  }
}
'@

function Quote-Arg([string]$s) { '"' + ($s -replace '"', '\"') + '"' }

function Start-ParityHttp([int]$Port, [string]$Html) {
  $l = [System.Net.HttpListener]::new()
  $l.Prefixes.Add("http://127.0.0.1:$Port/")
  $l.Start()
  $script:httpListener = $l
  $script:httpHtml = $Html
  $script:httpHits = 0
  $script:httpPending = $null
}

function Pump-ParityHttp([int]$WaitMs = 100, [int]$MaxRequests = 4) {
  if (-not $script:httpListener) { return }
  if (-not $script:httpPending) { $script:httpPending = $script:httpListener.GetContextAsync() }
  $served = 0
  while ($served -lt $MaxRequests) {
    try {
      if (-not $script:httpPending.Wait($WaitMs)) { break }
    } catch { break }
    $task = $script:httpPending
    $script:httpPending = $null
    try {
      $ctx = $task.Result
      if ($ctx.Request.Url.AbsolutePath -eq '/favicon.ico') {
        $ctx.Response.StatusCode = 204
        $ctx.Response.OutputStream.Close()
      } else {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($script:httpHtml)
        $ctx.Response.ContentType = 'text/html; charset=utf-8'
        $ctx.Response.ContentLength64 = $bytes.Length
        $ctx.Response.OutputStream.Write($bytes, 0, $bytes.Length)
        $ctx.Response.OutputStream.Close()
        $script:httpHits++
      }
      $served++
    } catch {}
    try { $script:httpPending = $script:httpListener.GetContextAsync() } catch { break }
  }
}

function Stop-ParityHttp {
  try { if ($script:httpListener) { $script:httpListener.Abort() } } catch {}
  try { if ($script:httpListener) { $script:httpListener.Close() } } catch {}
  $script:httpListener = $null
  $script:httpPending = $null
}

if (-not ('ParityTree' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class ParityTree {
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

function Get-SelfChainIds {
  $set = [System.Collections.Generic.HashSet[int]]::new()
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
    $map = @{}
    foreach ($p in $all) { $map[[int]$p.ProcessId] = [int]$p.ParentProcessId }
    $cur = $PID
    while ($cur -and $set.Add($cur)) {
      if (-not $map.ContainsKey($cur)) { break }
      $par = $map[$cur]
      if (-not $par -or $par -eq $cur) { break }
      $cur = $par
    }
  } catch { [void]$set.Add($PID) }
  return $set
}

function Get-RunProcesses([int]$root, [string]$marker) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine)
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  if ($root -gt 0) {
    $queue = [System.Collections.Generic.Queue[int]]::new()
    $queue.Enqueue($root)
    while ($queue.Count -gt 0) {
      $p = $queue.Dequeue()
      if (-not $ids.Add($p)) { continue }
      foreach ($c in $all) { if ($c.ParentProcessId -eq $p -and $c.ProcessId -ne $p) { $queue.Enqueue([int]$c.ProcessId) } }
    }
  }
  foreach ($c in $all) {
    if ($c.CommandLine -and $marker -and $c.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
      [void]$ids.Add([int]$c.ProcessId)
    }
  }
  foreach ($ex in $selfIds) { [void]$ids.Remove([int]$ex) }
  $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-RunProcessIdsFast([int]$root) {
  try { return @([ParityTree]::Descendants($root)) } catch { return @() }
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

function Get-PixelStats([string]$Path) {
  $bmp = [System.Drawing.Bitmap]::FromFile($Path)
  try {
    $colors = [System.Collections.Generic.HashSet[int]]::new()
    $samples = 0
    $stepX = [Math]::Max(1, [int]($bmp.Width / 32))
    $stepY = [Math]::Max(1, [int]($bmp.Height / 32))
    for ($y = 0; $y -lt $bmp.Height; $y += $stepY) {
      for ($x = 0; $x -lt $bmp.Width; $x += $stepX) {
        [void]$colors.Add($bmp.GetPixel($x, $y).ToArgb())
        $samples++
      }
    }
    return [ordered]@{ width = $bmp.Width; height = $bmp.Height; distinctColors = $colors.Count; samples = $samples }
  } finally { $bmp.Dispose() }
}

function Post-Click([IntPtr]$h, [int]$X, [int]$Y) {
  $lp = [IntPtr]([int64]((($Y -band 0xFFFF) -shl 16) -bor ($X -band 0xFFFF)))
  [void][ParityWin]::PostMessage($h, 0x0200, [IntPtr]::Zero, $lp) # WM_MOUSEMOVE (sets native cursor_xy)
  Start-Sleep -Milliseconds 60
  [void][ParityWin]::PostMessage($h, 0x0201, [IntPtr]1, $lp)      # WM_LBUTTONDOWN
  Start-Sleep -Milliseconds 50
  [void][ParityWin]::PostMessage($h, 0x0202, [IntPtr]::Zero, $lp) # WM_LBUTTONUP
  Start-Sleep -Milliseconds 60
}

function Post-KeyDownUp([IntPtr]$h, [int]$Vk, [int]$Scan) {
  $down = [IntPtr]([int64](1 -bor ($Scan -shl 16)))
  $up = [IntPtr]([int64](1 -bor ($Scan -shl 16) -bor 0xC0000000))
  [void][ParityWin]::PostMessage($h, 0x0100, [IntPtr]$Vk, $down)
  Start-Sleep -Milliseconds 25
  [void][ParityWin]::PostMessage($h, 0x0101, [IntPtr]$Vk, $up)
  Start-Sleep -Milliseconds 25
}

function Post-CtrlL([IntPtr]$h) {
  $ctrlScan = [int][ParityWin]::MapVirtualKey(0x11, 0)
  $lScan = [int][ParityWin]::MapVirtualKey(0x4C, 0)
  [void][ParityWin]::PostMessage($h, 0x0100, [IntPtr]0x11, [IntPtr]([int64](1 -bor ($ctrlScan -shl 16))))
  Start-Sleep -Milliseconds 25
  Post-KeyDownUp $h 0x4C $lScan
  Start-Sleep -Milliseconds 25
  [void][ParityWin]::PostMessage($h, 0x0101, [IntPtr]0x11, [IntPtr]([int64](1 -bor ($ctrlScan -shl 16) -bor 0xC0000000)))
  Start-Sleep -Milliseconds 60
}

function Post-TypeText([IntPtr]$h, [string]$Text) {
  foreach ($ch in $Text.ToCharArray()) {
    $code = [int]$ch
    # Queue the exact WM_CHAR first, then deliver WM_KEYDOWN (VK 0, no layout translation)
    # synchronously so winit's PeekMessage pairs the char with a pending key event before
    # the event loop can dispatch the char. No focus or global input state is touched.
    $down = [IntPtr]1
    $up = [IntPtr]([int64]0xC0000001)
    [void][ParityWin]::PostMessage($h, 0x0102, [IntPtr]$code, $down)
    $res = [IntPtr]::Zero
    [void][ParityWin]::SendMessageTimeoutW($h, 0x0100, [IntPtr]0, $down, 2, 2000, [ref]$res)
    Start-Sleep -Milliseconds 15
    [void][ParityWin]::PostMessage($h, 0x0101, [IntPtr]0, $up)
    Start-Sleep -Milliseconds 15
  }
}

function Post-Enter([IntPtr]$h) {
  $scan = [int][ParityWin]::MapVirtualKey(0x0D, 0)
  Post-KeyDownUp $h 0x0D $scan
}

# ---------- main ----------
$Out = [IO.Path]::GetFullPath($Out)
$Scratch = [IO.Path]::GetFullPath($Scratch)
$exe = Resolve-GodriExe
$realAppData = [Environment]::GetEnvironmentVariable('APPDATA')
$realLocalAppData = [Environment]::GetEnvironmentVariable('LOCALAPPDATA')

if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null

$profileRoot = Join-Path $Scratch 'profile'
$appData = Join-Path $profileRoot 'appdata'
$localAppData = Join-Path $profileRoot 'localappdata'
$wv2 = Join-Path $profileRoot 'wv2'
New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localAppData, $wv2 | Out-Null
$settingsPath = Join-Path $appData 'Godri\settings.json'
Set-Content -Path $settingsPath -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}' -Encoding utf8
$appLog = Join-Path $Scratch 'app.log'
$navProfile = Join-Path $Scratch 'nav-profile'
$navAppData = Join-Path $navProfile 'appdata'
$navLocalAppData = Join-Path $navProfile 'localappdata'
$navWv2 = Join-Path $navProfile 'wv2'
New-Item -ItemType Directory -Force (Join-Path $navAppData 'Godri'), $navLocalAppData, $navWv2 | Out-Null
Set-Content -Path (Join-Path $navAppData 'Godri\settings.json') -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}' -Encoding utf8
$navAppLog = Join-Path $Scratch 'nav-app.log'

# Compile the tiny C# Win32 capture helper (PrintWindow + System.Drawing.Bitmap) with Framework csc.
$capCsPath = Join-Path $Scratch 'parity-helper.cs'
$helperExe = Join-Path $Scratch 'parity-helper.exe'
Set-Content -Path $capCsPath -Value $capCs -Encoding utf8
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path $csc)) { $csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319\csc.exe' }
if (-not (Test-Path $csc)) { throw 'csc.exe not found (needed for the capture helper)' }
$cscOut = Join-Path $Scratch 'csc.out.log'
$cscErr = Join-Path $Scratch 'csc.err.log'
$cscArgs = '/nologo /optimize+ /r:System.Drawing.dll /out:' + (Quote-Arg $helperExe) + ' ' + (Quote-Arg $capCsPath)
$cscProc = Start-Process -FilePath $csc -ArgumentList $cscArgs -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput $cscOut -RedirectStandardError $cscErr
if ($cscProc.ExitCode -ne 0 -or -not (Test-Path $helperExe)) {
  throw "failed to build capture helper: $(Get-Content $cscErr -Raw -ErrorAction SilentlyContinue)"
}

$selfIds = Get-SelfChainIds
$port = Get-FreePort
$url = "http://127.0.0.1:$port/"
$bookmarksJson = "[{`"id`":1,`"url`":`"$url`",`"title`":`"Godri Parity Site`",`"folder`":`"Favoritos`"}]"
Set-Content -Path (Join-Path $appData 'Godri\bookmarks.json') -Value $bookmarksJson -Encoding utf8
$html = @'
<!doctype html>
<html><head><meta charset="utf-8"><title>Godri Parity Site</title>
<style>
  html,body{margin:0;height:100%;font-family:Segoe UI,Arial,sans-serif;background:#0f172a;color:#f8fafc;}
  header{background:#2563eb;padding:28px 36px;}
  header h1{margin:0 0 6px 0;font-size:34px;}
  header p{margin:0;color:#dbeafe;}
  main{padding:28px 36px;display:flex;gap:18px;flex-wrap:wrap;}
  .card{width:200px;padding:20px;border-radius:12px;color:#0b1020;font-weight:700;}
  .a{background:#ef4444;} .b{background:#22c55e;} .c{background:#eab308;} .d{background:#a855f7;}
</style></head>
<body>
  <header><h1>Godri Parity Site</h1><p>Local parity page served on 127.0.0.1</p></header>
  <main>
    <div class="card a">Vermelho</div>
    <div class="card b">Verde</div>
    <div class="card c">Amarelo</div>
    <div class="card d">Roxo</div>
  </main>
</body></html>
'@

$fatal = $null
$timedOut = $false
$rootPid = 0
$hwnd = [IntPtr]::Zero
$serverStarted = $false
$startedAt = Get-Date
$deadline = $startedAt.AddSeconds($TimeoutSec)
$leak = $null
$fgBefore = [ParityWin]::GetForegroundWindow()
$fgAfterLaunch = $fgBefore
$fgAfter = $fgBefore
$launchMs = 0
$launchEvt = @()
$screenshots = [ordered]@{}
$interactions = [ordered]@{}
$cleanup = $null
$appLogText = ''
$privateMB = 0
$procIds = @()
$hitCount = 0
$isolation = $null
$navPid = 0
$navHwnd = [IntPtr]::Zero
$navCleanup = $null
$navPrivateMB = 0
$navProcIds = @()
$navTraceLines = @()
$navLogText = ''
$navLaunchMs = 0
$navStopped = $false

$beforeLaunchMs = 0
$beforePrivateMB = 0
$beforeProcs = 0
$beforeLog = Join-Path $Scratch 'before-app.log'
$beforeProfile = Join-Path $Scratch 'before-profile'
New-Item -ItemType Directory -Force (Join-Path $beforeProfile 'appdata\Godri'), (Join-Path $beforeProfile 'localappdata'), (Join-Path $beforeProfile 'wv2') | Out-Null
Set-Content -Path (Join-Path $beforeProfile 'appdata\Godri\settings.json') -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}' -Encoding utf8

try {
  [void][ParityWin]::SetProcessDPIAware()

  # --- 00 BEFORE: capture legacy WebView2 UI baseline via GODRI_WEBVIEW_UI=1 ---
  $beforePid = 0
  $beforeHwnd = [IntPtr]::Zero
  $beforeOut = Join-Path $Out 'before-01-startpage.png'
  if (Test-Path $beforeOut) { Remove-Item $beforeOut -Force -ErrorAction SilentlyContinue }
  $savedB = @{}
  $ovB = @{
    APPDATA = (Join-Path $beforeProfile 'appdata')
    LOCALAPPDATA = (Join-Path $beforeProfile 'localappdata')
    WEBVIEW2_USER_DATA_FOLDER = (Join-Path $beforeProfile 'wv2')
    GODRI_TRACE_STARTUP = '1'
    GODRI_NATIVE_UI = $null
    GODRI_WEBVIEW_UI = '1'
  }
  foreach ($k in $ovB.Keys) {
    $savedB[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $ovB[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $ovB[$k] }
  }
  try {
    $tB0 = Get-Date
    $fsB = [IO.File]::Open($beforeLog, 'Append', 'Write', 'ReadWrite')
    try {
      $hb = $fsB.SafeFileHandle.DangerousGetHandle()
      [void][ParityWin]::SetHandleInformation($hb, 1, 1)
      $siB = New-Object ParityWin+SI
      $siB.cb = [Runtime.InteropServices.Marshal]::SizeOf($siB)
      $siB.flags = 0x1 -bor 0x100
      $siB.show = 4
      $siB.hout = $hb; $siB.herr = $hb
      $piB = New-Object ParityWin+PI
      if (-not [ParityWin]::CreateProcess($exe, "`"$exe`"", [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exe), [ref]$siB, [ref]$piB)) {
        throw "Before CreateProcess failed"
      }
      $beforePid = [int]$piB.pid
    } finally { $fsB.Close() }
    $dlB = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $dlB) {
      $pB = Get-Process -Id $beforePid -ErrorAction SilentlyContinue
      if (-not $pB) { break }
      try { $pB.Refresh() } catch {}
      if ($pB.MainWindowHandle -ne [IntPtr]::Zero) { $beforeHwnd = [IntPtr]$pB.MainWindowHandle; break }
      Start-Sleep -Milliseconds 150
    }
    $beforeLaunchMs = [math]::Round(((Get-Date) - $tB0).TotalMilliseconds, 0)
    if ($beforeHwnd -ne [IntPtr]::Zero) {
      [void][ParityWin]::SetWindowPos($beforeHwnd, [IntPtr]1, 0, 0, 0, 0, 0x0013)
      Start-Sleep -Milliseconds 3500
      $bIds = @(Get-RunProcessIdsFast $beforePid)
      $beforeProcs = $bIds.Count
      $beforePrivateMB = [int](Get-PrivateMBIds $bIds)
      $null = Start-Process -FilePath $helperExe -ArgumentList ("capture $($beforeHwnd.ToInt64()) " + (Quote-Arg $beforeOut)) -WindowStyle Hidden -PassThru -Wait
      Write-Host "captured before-01-startpage.png (WebView2 procs=$beforeProcs RAM=${beforePrivateMB}MB)"
    }
  } finally {
    if ($beforePid -gt 0) { Stop-Run $beforePid $beforeProfile }
    foreach ($k in $savedB.Keys) {
      if ($null -eq $savedB[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $savedB[$k] }
    }
  }

  Start-ParityHttp $port $html
  $serverStarted = $true

  $savedEnv = @{}
  $overrides = @{
    APPDATA = $appData
    LOCALAPPDATA = $localAppData
    WEBVIEW2_USER_DATA_FOLDER = $wv2
    GODRI_NATIVE_UI = $null
    GODRI_WEBVIEW_UI = $null
    GODRI_TRACE_STARTUP = '1'
  }
  foreach ($k in $overrides.Keys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $overrides[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $overrides[$k] }
  }
  try {
    $launchStart = Get-Date
    $fs = [IO.File]::Open($appLog, 'Append', 'Write', 'ReadWrite')
    try {
      $hfile = $fs.SafeFileHandle.DangerousGetHandle()
      [void][ParityWin]::SetHandleInformation($hfile, 1, 1)
      $si = New-Object ParityWin+SI
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.flags = 0x1 -bor 0x100 # STARTF_USESHOWWINDOW | STARTF_USESTDHANDLES
      $si.show = 4               # SW_SHOWNOACTIVATE
      $si.hout = $hfile; $si.herr = $hfile
      $pi = New-Object ParityWin+PI
      $ok = [ParityWin]::CreateProcess($exe, "`"$exe`"", [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exe), [ref]$si, [ref]$pi)
      if (-not $ok) { throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
      $rootPid = [int]$pi.pid
    } finally { $fs.Close() }
  } finally {
    foreach ($k in $savedEnv.Keys) {
      if ($null -eq $savedEnv[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $savedEnv[$k] }
    }
  }
  Write-Host "launching: $exe (hidden, isolated profile under $profileRoot, server $url)"

  # Wait for the main window handle (MainWindowHandle != 0) and startup trace.
  while ((Get-Date) -lt $deadline) {
    $proc = Get-Process -Id $rootPid -ErrorAction SilentlyContinue
    if (-not $proc) { break }
    try { $proc.Refresh() } catch {}
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) { $hwnd = [IntPtr]$proc.MainWindowHandle; break }
    Start-Sleep -Milliseconds 150
  }
  if ($hwnd -eq [IntPtr]::Zero) {
    if ((Get-Date) -ge $deadline) { $timedOut = $true }
    throw "Godri main window not found (pid $rootPid)"
  }
  $launchMs = [math]::Round(((Get-Date) - $launchStart).TotalMilliseconds, 0)
  [void][ParityWin]::SetWindowPos($hwnd, [IntPtr]1, 0, 0, 0, 0, 0x0013)
  $fgAfterLaunch = [ParityWin]::GetForegroundWindow()

  # Wait until first paint (or a short settle) so the trace has startup marks.
  $traceDeadline = (Get-Date).AddSeconds(6)
  while ((Get-Date) -lt $traceDeadline) {
    try { $t = Get-Content $appLog -Raw -ErrorAction SilentlyContinue } catch { $t = '' }
    if ($t -and $t -match 'first paint done') { break }
    Start-Sleep -Milliseconds 150
  }
  Start-Sleep -Milliseconds 900
  $appLogText = ''
  try { $appLogText = (Get-Content $appLog -Raw -ErrorAction SilentlyContinue) } catch {}
  $launchEvt = @($appLogText -split "`r?`n" | Where-Object { $_ -match '^\s*\[startup\]' })

  # Private RAM + process list for this run.
  $procIds = @(Get-RunProcessIdsFast $rootPid)
  $privateMB = [int](Get-PrivateMBIds $procIds)

  # Geometry (logical px like native_ui: tabbar 42, toolbar 40, rail 40, DPI scaled).
  $cr = New-Object ParityWin+RECT
  [void][ParityWin]::GetClientRect($hwnd, [ref]$cr)
  $scale = 1.0
  try { $dpi = [int][ParityWin]::GetDpiForWindow($hwnd); if ($dpi -gt 0) { $scale = $dpi / 96.0 } } catch {}
  $wlog = ($cr.Right - $cr.Left) / $scale
  $hlog = ($cr.Bottom - $cr.Top) / $scale
  $logoX = [int][Math]::Round(23.0 * $scale)
  $logoY = [int][Math]::Round(21.0 * $scale)
  $railX = [int][Math]::Round(20.0 * $scale)
  $railY = [int][Math]::Round(102.0 * $scale)
  # New-tab '+' center with one normal tab: normal_start=132, share=clamp(wlog-302,72,180).
  $share = [Math]::Min(180.0, [Math]::Max(72.0, $wlog - 302.0))
  $plusXlog = 132.0 + $share + 4.0 + 14.0
  $plusX = [int][Math]::Round($plusXlog * $scale)
  $plusY = $logoY
  # Omnibox pill center: x=110..(wlog-150), y=62.
  $omniXlog = 110.0 + (($wlog - 150.0) - 110.0) / 2.0
  $omniX = [int][Math]::Round($omniXlog * $scale)
  $omniY = [int][Math]::Round(62.0 * $scale)

  $shots = [ordered]@{
    '01-startpage.png' = Join-Path $Out '01-startpage.png'
    '02-menu.png' = Join-Path $Out '02-menu.png'
    '03-sidebar.png' = Join-Path $Out '03-sidebar.png'
    '04-new-tab.png' = Join-Path $Out '04-new-tab.png'
    '05-navigated.png' = Join-Path $Out '05-navigated.png'
    '06-settings.png' = Join-Path $Out '06-settings.png'
  }
  $captureMs = [ordered]@{}

  function Save-Shot([string]$Name, [IntPtr]$TargetHwnd = [IntPtr]::Zero) {
    $path = $shots[$Name]
    if (Test-Path $path) { Remove-Item $path -Force -ErrorAction SilentlyContinue }
    $t0 = Get-Date
    $capOut = Join-Path $Scratch 'cap.out.log'
    $capErr = Join-Path $Scratch 'cap.err.log'
    $shotHwnd = if ($TargetHwnd -ne [IntPtr]::Zero) { $TargetHwnd } else { $hwnd }
    $argLine = "capture $($shotHwnd.ToInt64()) " + (Quote-Arg $path)
    $p = Start-Process -FilePath $helperExe -ArgumentList $argLine -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput $capOut -RedirectStandardError $capErr
    $res = ''
    try { $res = (Get-Content $capOut -Raw -ErrorAction SilentlyContinue).Trim() } catch {}
    if ($p.ExitCode -ne 0 -or -not $res.StartsWith('OK')) {
      $errText = ''
      try { $errText = (Get-Content $capErr -Raw -ErrorAction SilentlyContinue) } catch {}
      $res = "ERR exit=$($p.ExitCode) $errText"
    }
    $captureMs[$Name] = [math]::Round(((Get-Date) - $t0).TotalMilliseconds, 0)
    if (-not $res.StartsWith('OK')) { throw "capture failed for ${Name}: $res" }
    Write-Host "captured $Name ($res)"
  }

  # 01 startpage
  Save-Shot '01-startpage.png'

  # 02 logo menu: click logo, capture open menu, click logo again to close.
  Post-Click $hwnd $logoX $logoY
  Start-Sleep -Milliseconds 450
  Save-Shot '02-menu.png'
  Post-Click $hwnd $logoX $logoY
  Start-Sleep -Milliseconds 300
  $interactions['logoMenuClick'] = @{ x = $logoX; y = $logoY }

  # 03 sidebar: click first rail button (Favoritos), capture, close again.
  Post-Click $hwnd $railX $railY
  Start-Sleep -Milliseconds 450
  Save-Shot '03-sidebar.png'
  Post-Click $hwnd $railX $railY
  Start-Sleep -Milliseconds 300
  $interactions['sidebarRailClick'] = @{ x = $railX; y = $railY }

  # 04 new tab: click '+' button on tab strip.
  Post-Click $hwnd $plusX $plusY
  Start-Sleep -Milliseconds 900
  Save-Shot '04-new-tab.png'
  $interactions['newTabClick'] = @{ x = $plusX; y = $plusY }

  # 05 navigate: open Favoritos sidebar and click the seeded local bookmark (`http://127.0.0.1:<port>/`).
  Post-Click $hwnd $railX $railY
  Start-Sleep -Milliseconds 350
  $bmX = [int][Math]::Round((40.0 + 140.0) * $scale)
  $bmY = [int][Math]::Round((42.0 + 40.0 + 38.0 + 6.0 + 20.0) * $scale)
  Post-Click $hwnd $bmX $bmY
  $navDeadline = (Get-Date).AddSeconds([Math]::Min(15, [Math]::Max(3, $TimeoutSec)))
  $lastHitAt = $null
  while ((Get-Date) -lt $navDeadline) {
    [void](Pump-ParityHttp 120 4)
    if ($script:httpHits -gt 0 -and -not $lastHitAt) { $lastHitAt = Get-Date }
    if ($script:httpHits -gt 0 -and ((Get-Date) - $lastHitAt).TotalSeconds -gt 0.5) { break }
  }
  [void](Pump-ParityHttp 150 4)
  $hitCount = [int]$script:httpHits
  Start-Sleep -Milliseconds 1600
  Save-Shot '05-navigated.png'
  $hitCount = [int]$script:httpHits

  # 06 secondary panels + settings: exercise History, Downloads, Notes, Reading, then open Settings/Mods.
  $panelClicks = @()
  foreach ($slot in 1..4) {
    $py = [int][Math]::Round((102.0 + $slot * 36.0) * $scale)
    Post-Click $hwnd $railX $py
    Start-Sleep -Milliseconds 180
    $panelClicks += @{ slot = $slot; x = $railX; y = $py }
  }
  $settingsY = [int][Math]::Round(($hlog - 44.0) * $scale)
  Post-Click $hwnd $railX $settingsY
  Start-Sleep -Milliseconds 450
  Save-Shot '06-settings.png'

  $interactions['panelSwitchClicks'] = $panelClicks
  $interactions['settingsClick'] = @{ x = $railX; y = $settingsY }
  $interactions['bookmarkNavClick'] = @{ x = $bmX; y = $bmY }
  $interactions['url'] = $url
  $interactions['serverHits'] = $hitCount
  $interactions['window'] = @{ hwnd = $hwnd.ToInt64(); clientW = ($cr.Right - $cr.Left); clientH = ($cr.Bottom - $cr.Top); scale = $scale; logicalW = $wlog; logicalH = $hlog }
} catch {
  $fatal = $_.Exception.Message
} finally {
  # Graceful close of our window, then clean only this run's process tree / scratch-marked processes.
  if ($hwnd -ne [IntPtr]::Zero) {
    try { [void][ParityWin]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) } catch {}
  }
  $graceDeadline = (Get-Date).AddSeconds(5)
  while ((Get-Date) -lt $graceDeadline) {
    $left = @()
    try { if ($rootPid -gt 0) { $left = @(Get-RunProcessIdsFast $rootPid) } } catch {}
    if ($left.Count -eq 0) { break }
    Start-Sleep -Milliseconds 300
  }
  $afterGrace = @()
  try { if ($rootPid -gt 0) { $afterGrace = @(Get-RunProcesses $rootPid $Scratch) } } catch {}
  try { if ($rootPid -gt 0) { Stop-Run $rootPid $Scratch } } catch {}
  $remaining = @()
  try { if ($rootPid -gt 0) { $remaining = @(Get-RunProcesses $rootPid $Scratch) } } catch {}
  $rootAlive = $false
  try { if ($rootPid -gt 0) { $rootAlive = [bool](Get-Process -Id $rootPid -ErrorAction SilentlyContinue) } } catch {}
  $cleanup = [ordered]@{
    remainingAfterGrace = $afterGrace.Count
    forcedStops = $afterGrace.Count
    remaining = $remaining.Count
    rootExited = (-not $rootAlive)
    clean = (($remaining.Count -eq 0) -and (-not $rootAlive))
  }
  $fgAfter = [ParityWin]::GetForegroundWindow()
  if ($serverStarted) { try { Stop-ParityHttp } catch {} }
}

# Isolation evidence before scratch removal.
$wv2Files = 0
try { if (Test-Path $wv2) { $wv2Files = @(Get-ChildItem $wv2 -Recurse -File -ErrorAction SilentlyContinue).Count } } catch {}
$isolation = [ordered]@{
  profileRoot = $profileRoot
  appData = $appData
  localAppData = $localAppData
  webview2Data = $wv2
  appDataDiffersFromUserProfile = ("$appData" -ne "$realAppData")
  localAppDataDiffersFromUserProfile = ("$localAppData" -ne "$realLocalAppData")
  settingsInScratch = (Test-Path $settingsPath)
  webview2Files = $wv2Files
  webview2Populated = ($wv2Files -gt 0)
  foregroundBefore = $fgBefore.ToInt64()
  foregroundAfterLaunch = $fgAfterLaunch.ToInt64()
  foregroundAfter = $fgAfter.ToInt64()
  foregroundUnchanged = (($fgBefore -eq $fgAfterLaunch) -and ($fgBefore -eq $fgAfter))
  appWindowNotForeground = ($hwnd -ne [IntPtr]::Zero -and $fgAfterLaunch -ne $hwnd)
  launch = 'CreateProcess(SW_SHOWMINNOACTIVE | CREATE_NO_WINDOW)'
  env = @{ GODRI_NATIVE_UI = 'default'; GODRI_TRACE_STARTUP = '1'; APPDATA = $appData; LOCALAPPDATA = $localAppData; WEBVIEW2_USER_DATA_FOLDER = $wv2 }
}

# Validate screenshots.
$allShotsValid = $true
foreach ($name in @('before-01-startpage.png', '01-startpage.png', '02-menu.png', '03-sidebar.png', '04-new-tab.png', '05-navigated.png', '06-settings.png')) {
  $path = Join-Path $Out $name
  $info = [ordered]@{ file = $path; exists = (Test-Path $path); bytes = 0; width = 0; height = 0; distinctColors = 0; samples = 0; nonBlank = $false; valid = $false }
  if ($info.exists) {
    try {
      $info.bytes = (Get-Item $path).Length
      $stats = Get-PixelStats $path
      $info.width = $stats.width
      $info.height = $stats.height
      $info.distinctColors = $stats.distinctColors
      $info.samples = $stats.samples
      $info.nonBlank = ($stats.distinctColors -ge 4)
      $info.valid = ($info.bytes -gt 2048) -and $info.nonBlank
    } catch { $info.error = $_.Exception.Message }
  }
  if (-not $info.valid) { $allShotsValid = $false }
  $screenshots[$name] = $info
}

$result = [ordered]@{
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  exe = $exe
  out = $Out
  scratch = $Scratch
  config = [ordered]@{
    timeoutSec = $TimeoutSec
    nativeUi = 'default (native Rust UI, fallback GODRI_WEBVIEW_UI=1)'
    startupTrace = 'GODRI_TRACE_STARTUP=1'
    localUrl = $url
    keepScratch = [bool]$KeepScratch
    capture = 'PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT=2) + System.Drawing.Bitmap'
    input = 'PostMessageW (WM_MOUSEMOVE/WM_LBUTTONDOWN/WM_LBUTTONUP, WM_KEYDOWN/WM_CHAR/WM_KEYUP)'
    isolation = 'throw-away APPDATA, LOCALAPPDATA, WEBVIEW2_USER_DATA_FOLDER under -Scratch'
  }
  launch = [ordered]@{
    createProcessFlags = 'SW_SHOWMINNOACTIVE | CREATE_NO_WINDOW'
    mainWindowFound = ($hwnd -ne [IntPtr]::Zero)
    hwnd = $hwnd.ToInt64()
    launchMs = $launchMs
    timedOut = $timedOut
  }
  isolation = $isolation
  startupTrace = [ordered]@{
    lines = @($launchEvt)
    count = @($launchEvt).Count
    log = $appLogText
  }
  resources = [ordered]@{
    beforePrivateMB = $beforePrivateMB
    beforeProcesses = $beforeProcs
    beforeLaunchMs = $beforeLaunchMs
    privateMB = $privateMB
    processes = @($procIds).Count
    processIds = @($procIds)
  }
  interactions = $interactions
  captureMs = $captureMs
  screenshots = $screenshots
  allScreenshotsValid = [bool]$allShotsValid
  cleanup = $cleanup
  durationSec = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 1)
  error = $fatal
  exitCode = 0
}

$cleanOk = ($cleanup -ne $null) -and [bool]$cleanup.clean
if ($fatal) { $result.exitCode = 2 }
elseif (-not $allShotsValid) { $result.exitCode = 1 }
elseif (-not $cleanOk) { $result.exitCode = 1 }

$resultPath = Join-Path $Out 'results.json'
$result | ConvertTo-Json -Depth 14 | Set-Content -Path $resultPath -Encoding utf8

Write-Host ("screenshots valid={0} ({1}) | launch={2} ms | privateRAM={3} MB | url={4} hits={5}" -f $allShotsValid, (($screenshots.Keys | ForEach-Object { "$_=" + $screenshots[$_].valid }) -join ','), $launchMs, $privateMB, $url, $hitCount)
Write-Host ("cleanup clean={0} remaining={1} | traceLines={2} | isolated={3} | duration={4}s" -f $cleanOk, $(if ($cleanup) { $cleanup.remaining } else { -1 }), @($launchEvt).Count, ($isolation.appDataDiffersFromUserProfile -and $isolation.localAppDataDiffersFromUserProfile -and $isolation.webview2Populated), $result.durationSec)
Write-Host "results: $resultPath"
if ($fatal) { Write-Host "ERROR $fatal" }

if (-not $KeepScratch) {
  try { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue } catch {}
}
exit ([int]$result.exitCode)

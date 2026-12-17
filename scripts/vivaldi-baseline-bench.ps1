<#
  Measures the user's live Vivaldi baseline (processes, windows, WorkingSetPrivate MB)
  and compares Godri (1 window vs 2 simultaneous windows) opening the same open Vivaldi tabs
  under a completely isolated scratch profile without touching the user's running Vivaldi or Godri.
#>
param(
  [string]$OutJson = (Join-Path $PSScriptRoot '..\bench-out\vivaldi-baseline\results.json'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-viv-bench'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [int]$SettleSec = 8
)

$ErrorActionPreference = 'Stop'

$winCs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class VivBenchWin {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct PE {
    public uint dwSize, cntUsage, th32ProcessID;
    public IntPtr th32DefaultHeapID;
    public uint th32ModuleID, cntThreads, th32ParentProcessID;
    public int pcPriClassBase;
    public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
  }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)] public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32First(IntPtr h, ref PE e);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32Next(IntPtr h, ref PE e);
  [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);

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
    var q = new Queue<int>();
    q.Enqueue(root);
    while (q.Count > 0) {
      int p = q.Dequeue();
      if (!seen.Add(p)) continue;
      foreach (var kv in parent) {
        if (kv.Value == p && kv.Key != p && !seen.Contains(kv.Key)) q.Enqueue(kv.Key);
      }
    }
    return new List<int>(seen).ToArray();
  }
}
'@
if (-not ('VivBenchWin' -as [type])) { Add-Type -TypeDefinition $winCs }

$exe = (Resolve-Path $GodriExe).Path
$OutJson = [IO.Path]::GetFullPath($OutJson)
$Scratch = [IO.Path]::GetFullPath($Scratch)
New-Item -ItemType Directory -Force (Split-Path $OutJson) | Out-Null
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Scratch | Out-Null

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
$selfIds = Get-SelfChainIds

function Get-PrivateMB([int[]]$ids) {
  if (-not $ids -or $ids.Count -eq 0) { return 0 }
  $set = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($i in $ids) { [void]$set.Add([int]$i) }
  try {
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $set.Contains([int]$_.IDProcess) }
    return [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 1)
  } catch { return 0 }
}

function Stop-Run([int[]]$roots, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    foreach ($r in $roots) {
      if ($r -gt 0) {
        foreach ($d in [VivBenchWin]::Descendants($r)) {
          if (-not $selfIds.Contains($d)) { [void]$ids.Add($d) }
        }
      }
    }
    if ($ids.Count -eq 0) { break }
    foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
  }
  $left = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.CommandLine -and $marker -and $_.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$_.ProcessId)
  })
  foreach ($p in $left) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
}

# 1. Measure live Vivaldi baseline (never touches or restarts Vivaldi).
$vp = @(Get-Process -Name vivaldi -ErrorAction SilentlyContinue)
$vIds = @($vp | ForEach-Object { $_.Id })
$vWins = @($vp | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero }).Count
$vRam = Get-PrivateMB $vIds
$vivaldiStats = [ordered]@{
  running = ($vp.Count -gt 0)
  processes = $vp.Count
  windows = $vWins
  privateMB = $vRam
}

# 2. Extract open tabs from Vivaldi's latest readable SNSS session (or fallback to Speed Dials).
$urls = @()
$sessionSource = 'speed-dial-fallback'
$sessDir = Join-Path $env:LOCALAPPDATA 'Vivaldi\User Data\Default\Sessions'
if (Test-Path $sessDir) {
  $pyScript = Join-Path $Scratch 'extract_viv.py'
  @'
import os, struct, sys
sess_dir = sys.argv[1]
files = sorted(
    [os.path.join(sess_dir, f) for f in os.listdir(sess_dir) if f.startswith(('Session_', 'Tabs_'))],
    key=os.path.getmtime, reverse=True,
)
for f in files:
    try:
        data = open(f, 'rb').read()
    except PermissionError:
        continue
    if len(data) < 12 or data[:4] != b'SNSS':
        continue
    pos, tabs, closed, active_idx = 8, {}, set(), {}
    while pos + 3 <= len(data):
        sz, = struct.unpack_from('<H', data, pos)
        if sz == 0 or pos + 2 + sz > len(data): break
        cmd = data[pos + 2]
        pay = data[pos + 3 : pos + 2 + sz]
        pos += 2 + sz
        if cmd in (1, 6) and len(pay) >= 16:
            _, tid, idx, ulen = struct.unpack_from('<4I', pay, 0)
            if 0 < ulen <= len(pay) - 16:
                u = pay[16:16+ulen].decode('utf-8', 'ignore')
                if u.startswith(('http://', 'https://', 'chrome', 'vivaldi')):
                    tabs.setdefault(tid, {})[idx] = u
        elif cmd == 7 and len(pay) >= 8:
            tid, idx = struct.unpack_from('<II', pay, 0)
            active_idx[tid] = idx
        elif cmd in (4, 16) and len(pay) >= 4:
            tid, = struct.unpack_from('<I', pay, 0)
            closed.add(tid)
    out, seen = [], set()
    for tid, navs in tabs.items():
        if tid in closed: continue
        u = navs.get(active_idx.get(tid, max(navs.keys()))) or navs[max(navs.keys())]
        if u.startswith(('http://', 'https://')):
            c = u.split('?')[0].split('#')[0]
            if c not in seen:
                seen.add(c); out.append(c)
    if out:
        print(os.path.basename(f))
        for u in out: print(u)
        break
'@ | Set-Content -Path $pyScript -Encoding utf8
  $lines = @(python -I $pyScript $sessDir 2>$null)
  if ($lines.Count -gt 1) {
    $sessionSource = $lines[0]
    $urls = @($lines | Select-Object -Skip 1)
  }
}
if ($urls.Count -eq 0) {
  $urls = @(
    'https://www.chess.com/',
    'https://docs.google.com/',
    'https://www.youtube.com/',
    'https://chatgpt.com/',
    'https://www.walmart.com/',
    'https://radio.garden/'
  )
}

function Start-GodriWin([string]$LogPath, [string[]]$ArgsList, [string]$AppData, [string]$LocalData, [string]$Wv2) {
  $saved = @{}
  $ov = @{
    APPDATA = $AppData
    LOCALAPPDATA = $LocalData
    WEBVIEW2_USER_DATA_FOLDER = $Wv2
    GODRI_TRACE_STARTUP = '1'
    GODRI_NATIVE_UI = $null
    GODRI_WEBVIEW_UI = $null
  }
  foreach ($k in $ov.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $ov[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $ov[$k] }
  }
  try {
    $fs = [IO.File]::Open($LogPath, 'Append', 'Write', 'ReadWrite')
    try {
      $hf = $fs.SafeFileHandle.DangerousGetHandle()
      [void][VivBenchWin]::SetHandleInformation($hf, 1, 1)
      $si = New-Object VivBenchWin+SI
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.flags = 0x1 -bor 0x100
      $si.show = 4
      $si.hout = $hf; $si.herr = $hf
      $pi = New-Object VivBenchWin+PI
      $cmdArgs = ($ArgsList | ForEach-Object { "`"$_`"" }) -join ' '
      $cmdLine = if ($cmdArgs) { "`"$exe`" $cmdArgs" } else { "`"$exe`"" }
      if (-not [VivBenchWin]::CreateProcess($exe, $cmdLine, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exe), [ref]$si, [ref]$pi)) {
        throw "CreateProcess failed"
      }
      return [int]$pi.pid
    } finally { $fs.Close() }
  } finally {
    foreach ($k in $saved.Keys) {
      if ($null -eq $saved[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $saved[$k] }
    }
  }
}

function Run-GodriCase([string]$Name, [int]$WinCount) {
  $runDir = Join-Path $Scratch $Name
  $ad = Join-Path $runDir 'appdata'
  $ld = Join-Path $runDir 'local'
  $wv = Join-Path $runDir 'wv2'
  New-Item -ItemType Directory -Force (Join-Path $ad 'Godri'), $ld, $wv | Out-Null
  Set-Content -Path (Join-Path $ad 'Godri\settings.json') -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":10}' -Encoding utf8

  $pids = @()
  $hwnds = @()
  $t0 = [DateTime]::UtcNow
  try {
    if ($WinCount -eq 1) {
      $pids += Start-GodriWin (Join-Path $runDir 'win1.log') $urls $ad $ld $wv
    } else {
      $mid = [int][Math]::Ceiling($urls.Count / 2.0)
      $w1 = @($urls | Select-Object -First $mid)
      $w2 = @('--new-window') + @($urls | Select-Object -Skip $mid)
      $pids += Start-GodriWin (Join-Path $runDir 'win1.log') $w1 $ad $ld $wv
      $pids += Start-GodriWin (Join-Path $runDir 'win2.log') $w2 $ad $ld $wv
    }
    $dl = $t0.AddSeconds(20)
    while ([DateTime]::UtcNow -lt $dl) {
      $ready = 0
      $hwnds = @()
      foreach ($rp in $pids) {
        $p = Get-Process -Id $rp -ErrorAction SilentlyContinue
        if ($p) {
          try { $p.Refresh() } catch {}
          if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
            $ready++
            $hwnds += [IntPtr]$p.MainWindowHandle
            [void][VivBenchWin]::SetWindowPos([IntPtr]$p.MainWindowHandle, [IntPtr]1, 0, 0, 0, 0, 0x0013)
          }
        }
      }
      if ($ready -eq $pids.Count) { break }
      Start-Sleep -Milliseconds 50
    }
    $launchMs = [math]::Round(([DateTime]::UtcNow - $t0).TotalMilliseconds, 0)
    Start-Sleep -Seconds $SettleSec
    $allIds = [System.Collections.Generic.HashSet[int]]::new()
    foreach ($rp in $pids) {
      foreach ($d in [VivBenchWin]::Descendants($rp)) {
        if (-not $selfIds.Contains($d)) { [void]$allIds.Add($d) }
      }
    }
    $idArr = [int[]]$allIds
    $ram = Get-PrivateMB $idArr
    return [ordered]@{
      scenario = $Name
      windows = $WinCount
      tabsTotal = $urls.Count
      launchMs = $launchMs
      processes = $idArr.Count
      privateMB = $ram
    }
  } finally {
    foreach ($h in $hwnds) { try { [void][VivBenchWin]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) } catch {} }
    Start-Sleep -Milliseconds 350
    Stop-Run $pids $runDir
  }
}

$g1 = Run-GodriCase 'godri-1win' 1
$g2 = Run-GodriCase 'godri-2wins' 2

$out = [ordered]@{
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  sessionSource = $sessionSource
  tabCount = $urls.Count
  sampleUrls = @($urls | Select-Object -First 8)
  vivaldi = $vivaldiStats
  godri1Window = $g1
  godri2Windows = $g2
}
$out | ConvertTo-Json -Depth 6 | Set-Content -Path $OutJson -Encoding utf8
Write-Host ("Vivaldi ({0} tabs) : procs={1,2} | wins={2} | RAM={3,6} MB" -f $urls.Count, $vivaldiStats.processes, $vivaldiStats.windows, $vivaldiStats.privateMB)
Write-Host ("Godri 1 janela   ({0} tabs): procs={1,2} | wins={2} | RAM={3,6} MB | launch={4} ms" -f $urls.Count, $g1.processes, $g1.windows, $g1.privateMB, $g1.launchMs)
Write-Host ("Godri 2 janelas  ({0} tabs): procs={1,2} | wins={2} | RAM={3,6} MB | launch={4} ms" -f $urls.Count, $g2.processes, $g2.windows, $g2.privateMB, $g2.launchMs)
Write-Host "SAVED=$OutJson"
Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue

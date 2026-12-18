<#
  Isolated BEFORE/AFTER engine performance & memory benchmark for Godri (Servo vs Chromium).
  Measures hidden/non-focus-stealing runs against a local HTTP server:
    - 1-tab & 3-tab cold launch: launchMs, firstPaintMs (GODRI_TRACE_STARTUP=1), firstHitMs, allHitsMs, privateMB, processes
    - Warm tab open via Favoritos sidebar click: warmNavMs, privateMB, processes
  Saves structured JSON to -OutJson (default bench-out/engine-perf/latest.json).
#>
param(
  [string]$OutJson = (Join-Path $PSScriptRoot '..\bench-out\engine-perf\latest.json'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-engine-perf'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [int]$TimeoutSec = 15
)

$ErrorActionPreference = 'Stop'

$winCs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class PerfWin {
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
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hWnd);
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
    var list = new List<int>(seen);
    return list.ToArray();
  }
}
'@
if (-not ('PerfWin' -as [type])) { Add-Type -TypeDefinition $winCs }
[void][PerfWin]::SetProcessDPIAware()

$exe = (Resolve-Path $GodriExe).Path
$OutJson = [IO.Path]::GetFullPath($OutJson)
$Scratch = [IO.Path]::GetFullPath($Scratch)
New-Item -ItemType Directory -Force (Split-Path $OutJson) | Out-Null
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Scratch | Out-Null

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  $p = $l.LocalEndpoint.Port
  $l.Stop()
  $p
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

function Stop-Tree([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $ids = @([PerfWin]::Descendants($root) | Where-Object { -not $selfIds.Contains($_) })
    if ($ids.Count -eq 0) { break }
    foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
  }
  $left = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.CommandLine -and $marker -and $_.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$_.ProcessId)
  })
  foreach ($p in $left) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
}

function Post-Click([IntPtr]$h, [int]$X, [int]$Y) {
  $lp = [IntPtr]([int64]((($Y -band 0xFFFF) -shl 16) -bor ($X -band 0xFFFF)))
  [void][PerfWin]::PostMessage($h, 0x0200, [IntPtr]::Zero, $lp)
  Start-Sleep -Milliseconds 50
  [void][PerfWin]::PostMessage($h, 0x0201, [IntPtr]1, $lp)
  Start-Sleep -Milliseconds 40
  [void][PerfWin]::PostMessage($h, 0x0202, [IntPtr]::Zero, $lp)
  Start-Sleep -Milliseconds 50
}

function Start-PerfHttp([string]$BaseUrl, [byte[]]$Bytes) {
  $l = [System.Net.HttpListener]::new()
  $l.Prefixes.Add("$BaseUrl/")
  $l.Start()
  $script:perfListener = $l
  $script:perfBytes = $Bytes
  $script:perfHitTimes = @{}
  $script:perfPending = $null
}

function Pump-PerfHttp([int]$WaitMs = 40, [int]$MaxRequests = 8) {
  if (-not $script:perfListener) { return }
  if (-not $script:perfPending) { $script:perfPending = $script:perfListener.GetContextAsync() }
  for ($k = 0; $k -lt $MaxRequests; $k++) {
    try {
      if (-not $script:perfPending.Wait($WaitMs)) { break }
    } catch { break }
    $ctx = $script:perfPending.Result
    $script:perfPending = $null
    try {
      $rp = $ctx.Request.Url.AbsolutePath
      if ($rp -ne '/favicon.ico') {
        if (-not $script:perfHitTimes.ContainsKey($rp)) { $script:perfHitTimes[$rp] = [DateTime]::UtcNow }
        $ctx.Response.StatusCode = 200
        $ctx.Response.ContentType = 'text/html; charset=utf-8'
        $ctx.Response.ContentLength64 = $script:perfBytes.Length
        $ctx.Response.OutputStream.Write($script:perfBytes, 0, $script:perfBytes.Length)
      } else {
        $ctx.Response.StatusCode = 204
      }
      $ctx.Response.OutputStream.Close()
    } catch {}
    try { $script:perfPending = $script:perfListener.GetContextAsync() } catch { break }
  }
}

function Stop-PerfHttp {
  try { if ($script:perfListener) { $script:perfListener.Abort() } } catch {}
  try { if ($script:perfListener) { $script:perfListener.Close() } } catch {}
  $script:perfListener = $null
  $script:perfPending = $null
}

function Run-Scenario([string]$Name, [string]$Policy, [string[]]$Paths, [bool]$WarmBookmarkTest) {
  $port = Get-FreePort
  $base = "http://127.0.0.1:$port"
  $urls = @($Paths | ForEach-Object { "$base$_" })
  $runDir = Join-Path $Scratch $Name
  $appData = Join-Path $runDir 'appdata'
  $localData = Join-Path $runDir 'local'
  $wv2 = Join-Path $runDir 'wv2'
  $logPath = Join-Path $runDir 'app.log'
  New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localData, $wv2 | Out-Null

  Set-Content -Path (Join-Path $appData 'Godri\settings.json') -Value (
    '{"enginePolicy":"' + $Policy + '","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}'
  ) -Encoding utf8
  if ($WarmBookmarkTest) {
    Set-Content -Path (Join-Path $appData 'Godri\bookmarks.json') -Value (
      "[{`"id`":1,`"url`":`"$base/warm`",`"title`":`"Perf Warm`",`"folder`":`"Favoritos`"}]"
    ) -Encoding utf8
  }

  $htmlTpl = '<!doctype html><html><head><meta charset="utf-8"><title>Godri Perf</title><style>body{margin:0;background:#111827;color:#f8fafc;font-family:Segoe UI}main{padding:24px}</style></head><body><main><h1>OK</h1><p>Bench payload</p><script>window.__bench = Array.from({length:200}, (_,i)=>i*i).reduce((a,b)=>a+b,0);</script></main></body></html>'
  $bytes = [Text.Encoding]::UTF8.GetBytes($htmlTpl)
  Start-PerfHttp $base $bytes

  $saved = @{}
  $ov = @{
    APPDATA = $appData
    LOCALAPPDATA = $localData
    WEBVIEW2_USER_DATA_FOLDER = $wv2
    GODRI_TRACE_STARTUP = '1'
    GODRI_NATIVE_UI = $null
    GODRI_WEBVIEW_UI = $null
  }
  foreach ($k in $ov.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $ov[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $ov[$k] }
  }

  $rootPid = 0
  $hwnd = [IntPtr]::Zero
  $launchMs = 0
  $warmNavMs = $null
  try {
    $t0 = [DateTime]::UtcNow
    $fs = [IO.File]::Open($logPath, 'Append', 'Write', 'ReadWrite')
    try {
      $hf = $fs.SafeFileHandle.DangerousGetHandle()
      [void][PerfWin]::SetHandleInformation($hf, 1, 1)
      $si = New-Object PerfWin+SI
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.flags = 0x1 -bor 0x100
      $si.show = 4
      $si.hout = $hf; $si.herr = $hf
      $pi = New-Object PerfWin+PI
      $cmdArgs = ($urls | ForEach-Object { "`"$_`"" }) -join ' '
      $cmdLine = if ($cmdArgs) { "`"$exe`" $cmdArgs" } else { "`"$exe`"" }
      if (-not [PerfWin]::CreateProcess($exe, $cmdLine, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exe), [ref]$si, [ref]$pi)) {
        throw "CreateProcess failed for $Name"
      }
      $rootPid = [int]$pi.pid
    } finally { $fs.Close() }

    foreach ($k in $saved.Keys) {
      if ($null -eq $saved[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $saved[$k] }
    }

    $dl = $t0.AddSeconds($TimeoutSec)
    while ([DateTime]::UtcNow -lt $dl) {
      Pump-PerfHttp 40 8
      if ($hwnd -eq [IntPtr]::Zero) {
        $p = Get-Process -Id $rootPid -ErrorAction SilentlyContinue
        if ($p) {
          try { $p.Refresh() } catch {}
          if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
            $hwnd = [IntPtr]$p.MainWindowHandle
            $launchMs = [math]::Round(([DateTime]::UtcNow - $t0).TotalMilliseconds, 0)
            [void][PerfWin]::SetWindowPos($hwnd, [IntPtr]1, 0, 0, 0, 0, 0x0013)
          }
        }
      }
      $allDone = ($Paths.Count -eq 0) -or (($Paths | Where-Object { -not $script:perfHitTimes.ContainsKey($_) }).Count -eq 0)
      if ($hwnd -ne [IntPtr]::Zero -and $allDone) { break }
      Start-Sleep -Milliseconds 15
    }

    if ($WarmBookmarkTest -and $hwnd -ne [IntPtr]::Zero) {
      # Allow browser + prewarm to finish settling before testing a warm 2nd-tab navigation.
      $settleUntil = [DateTime]::UtcNow.AddMilliseconds(1800)
      while ([DateTime]::UtcNow -lt $settleUntil) { Pump-PerfHttp 30 8 }
      $scale = 1.0
      try { $dpi = [int][PerfWin]::GetDpiForWindow($hwnd); if ($dpi -gt 0) { $scale = $dpi / 96.0 } } catch {}
      Post-Click $hwnd ([int][Math]::Round(20.0 * $scale)) ([int][Math]::Round(102.0 * $scale))
      Start-Sleep -Milliseconds 250
      $tw0 = [DateTime]::UtcNow
      Post-Click $hwnd ([int][Math]::Round(180.0 * $scale)) ([int][Math]::Round(146.0 * $scale))
      $wdl = $tw0.AddSeconds(10)
      while ([DateTime]::UtcNow -lt $wdl -and -not $script:perfHitTimes.ContainsKey('/warm')) {
        Pump-PerfHttp 20 8
      }
      if ($script:perfHitTimes.ContainsKey('/warm')) {
        $warmNavMs = [math]::Round(($script:perfHitTimes['/warm'] - $tw0).TotalMilliseconds, 0)
      }
    }

    $postSettle = [DateTime]::UtcNow.AddMilliseconds(2000)
    while ([DateTime]::UtcNow -lt $postSettle) { Pump-PerfHttp 40 8 }

    $firstPaintMs = $null
    if (Test-Path $logPath) {
      $trace = @(Get-Content -Path $logPath -ErrorAction SilentlyContinue)
      $t0Ms = ([DateTimeOffset]$t0).ToUnixTimeMilliseconds()
      for ($ti = $trace.Count - 1; $ti -ge 0; $ti--) {
        if ($trace[$ti] -match 'wall=(\d+)\s+first paint done') {
          $firstPaintMs = [math]::Round([int64]$matches[1] - $t0Ms, 0)
          break
        }
      }
    }

    $ids = @([PerfWin]::Descendants($rootPid) | Where-Object { -not $selfIds.Contains($_) })
    $ram = Get-PrivateMB $ids
    $firstMs = if ($Paths.Count -gt 0 -and $script:perfHitTimes.ContainsKey($Paths[0])) {
      [math]::Round(($script:perfHitTimes[$Paths[0]] - $t0).TotalMilliseconds, 0)
    } else { $null }
    $lastMs = if ($Paths.Count -gt 0) {
      $vals = @($Paths | ForEach-Object { if ($script:perfHitTimes.ContainsKey($_)) { ($script:perfHitTimes[$_] - $t0).TotalMilliseconds } })
      if ($vals.Count -eq $Paths.Count) { [math]::Round(($vals | Measure-Object -Maximum).Maximum, 0) } else { $null }
    } else { $null }

    return [ordered]@{
      scenario = $Name
      policy = $Policy
      launchMs = $launchMs
      firstPaintMs = $firstPaintMs
      firstHitMs = $firstMs
      allHitsMs = $lastMs
      warmNavMs = $warmNavMs
      processes = $ids.Count
      privateMB = $ram
      hits = @($script:perfHitTimes.Keys)
    }
  } finally {
    if ($hwnd -ne [IntPtr]::Zero) { try { [void][PerfWin]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) } catch {} }
    Start-Sleep -Milliseconds 350
    if ($rootPid -gt 0) { Stop-Tree $rootPid $runDir }
    Stop-PerfHttp
  }
}

$results = [ordered]@{
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  exe = $exe
  scenarios = @(
    (Run-Scenario 'servo-1tab-warm' 'servo' @('/p1') $true),
    (Run-Scenario 'servo-3tabs' 'servo' @('/p1', '/p2', '/p3') $false),
    (Run-Scenario 'chromium-1tab-warm' 'chromium' @('/p1') $true),
    (Run-Scenario 'chromium-3tabs' 'chromium' @('/p1', '/p2', '/p3') $false)
  )
}

$results | ConvertTo-Json -Depth 8 | Set-Content -Path $OutJson -Encoding utf8
foreach ($s in $results.scenarios) {
  Write-Host ("{0,-20} | launch={1,4}ms | paint={2,5}ms | firstHit={3,5}ms | allHits={4,5}ms | warmNav={5,5}ms | procs={6,2} | RAM={7,5} MB" -f $s.scenario, $s.launchMs, $(if ($null -ne $s.firstPaintMs) { $s.firstPaintMs } else { '-' }), $s.firstHitMs, $s.allHitsMs, $(if ($null -ne $s.warmNavMs) { $s.warmNavMs } else { '-' }), $s.processes, $s.privateMB)
}
Write-Host "SAVED=$OutJson"
Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue

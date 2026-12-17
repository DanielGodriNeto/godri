<#
  Valid load/network baseline for top sites on both Godri engines (#181).
  Chromium: CDP Network.enable/Performance.enable on the page target -> FCP/LCP/TTFB/DNS/
  connect/TLS/load, requests/bytes by type/third-party, blockedReason.
  Servo: no DevTools -> local logging proxy (CONNECT tunnel timestamps/bytes) + GODRI_SNAPSHOT
  frame capture as paint evidence (unmeasurable fields are null and listed in limitations).
  Every launch uses a throw-away profile under -Scratch (real profiles are never touched) and
  runs hidden/off-screen. p50/p95 are computed per engine/site/case over -Repetitions runs.
  Invalid measurements (processes=0, missing snapshot, no requests/bytes/timing) fail loudly.
  Output: -OutJson (default bench-out/top100-stress/results.json), schema 1.
#>
param(
  [string]$OutJson = (Join-Path $PSScriptRoot '..\bench-out\top100-stress\results.json'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-net-bench'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [string[]]$Engines = @('chromium', 'servo'),
  [int]$Repetitions = 5,
  [int]$Warmup = 1,
  [int]$Limit = 0,
  [string]$Only = '',
  [ValidateSet('cold', 'warm', 'both')] [string]$Case = 'both',
  [int]$TimeoutSec = 45,
  [int]$SettleMs = 1500,
  [switch]$KeepScratch,
  [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
$OutJson = [IO.Path]::GetFullPath($OutJson)
$Scratch = [IO.Path]::GetFullPath($Scratch)
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

function Get-Percentile($values, [double]$q) {
  $arr = @($values | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ } | Sort-Object)
  if ($arr.Count -eq 0) { return $null }
  $idx = [int][math]::Min($arr.Count - 1, [math]::Max(0, [math]::Ceiling($q * $arr.Count) - 1))
  return [double]$arr[$idx]
}
function Get-Stats($values) {
  $arr = @($values | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ })
  if ($arr.Count -eq 0) { return [ordered]@{ n = 0; p50 = $null; p95 = $null; mean = $null; sd = $null; variance = $null; cvPct = $null; min = $null; max = $null } }
  $sorted = @($arr | Sort-Object)
  $n = $sorted.Count
  $mean = ($sorted | Measure-Object -Average).Average
  $var = 0.0
  if ($n -gt 1) { $var = (($sorted | ForEach-Object { ($_ - $mean) * ($_ - $mean) } | Measure-Object -Sum).Sum) / ($n - 1) }
  $sd = [math]::Sqrt($var)
  $cv = if ($mean -ne 0) { [math]::Round(100 * $sd / $mean, 1) } else { $null }
  [ordered]@{
    n = $n; p50 = [math]::Round((Get-Percentile $sorted 0.50), 2); p95 = [math]::Round((Get-Percentile $sorted 0.95), 2)
    mean = [math]::Round($mean, 2); sd = [math]::Round($sd, 2); variance = [math]::Round($var, 2)
    cvPct = $cv; min = [math]::Round($sorted[0], 2); max = [math]::Round($sorted[$n - 1], 2)
  }
}
function Get-Sha256Text([string]$text) {
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try { ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($text)) | ForEach-Object { $_.ToString('x2') }) -join '' } finally { $sha.Dispose() }
}
function Get-UrlHost([string]$u) {
  try { ([uri]$u).Host.ToLowerInvariant() } catch { '' }
}
function Get-RuleHost([string]$h) { ($h.ToLowerInvariant() -replace '^www\.', '') }
function ConvertTo-HostKey([string]$h) { ($h.ToLowerInvariant() -replace '[^a-z0-9.-]', '-') }
function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}
function Test-SameSite([string]$a, [string]$b) {
  $x = $a.ToLowerInvariant() -replace '^www\.', ''
  $y = $b.ToLowerInvariant() -replace '^www\.', ''
  return ($x -eq $y -or $x.EndsWith(".$y") -or $y.EndsWith(".$x"))
}

# Validation used for every measured run (and covered by -SelfTest).
function Test-SampleValid([string]$Engine, $Sample) {
  if ($null -eq $Sample) { return @{ ok = $false; reason = 'missing sample' } }
  if ([int]$Sample.processes -le 0) { return @{ ok = $false; reason = 'processes=0' } }
  if ($Engine -eq 'chromium') {
    if ([int]$Sample.metrics.requests -le 0) { return @{ ok = $false; reason = 'requests=0' } }
    if ([int]$Sample.metrics.bytes -le 0 -and [int]$Sample.metrics.cacheRequests -le 0) { return @{ ok = $false; reason = 'bytes=0 and no cached requests' } }
    if ($null -eq $Sample.metrics.loadMs -and $null -eq $Sample.metrics.fcpMs) { return @{ ok = $false; reason = 'no navigation timing' } }
  } elseif ($Engine -eq 'servo') {
    if ([int]$Sample.snapshotBytes -le 0) { return @{ ok = $false; reason = 'servo snapshot missing/empty' } }
    if ([int]$Sample.metrics.requests -le 0) { return @{ ok = $false; reason = 'no proxy requests' } }
    if ([int]$Sample.metrics.bytes -le 0) { return @{ ok = $false; reason = 'proxy bytes=0' } }
  } else {
    return @{ ok = $false; reason = "unknown engine $Engine" }
  }
  return @{ ok = $true; reason = '' }
}

if ($SelfTest) {
  $fails = 0
  $check = { param([string]$name, [bool]$pass) if ($pass) { Write-Host "ok   $name" } else { Write-Host "FAIL $name"; $script:stFails++ } }
  $script:stFails = 0
  $s = Get-Stats @(10, 20, 30, 40, 200)
  & $check 'stats p50' ([double]$s.p50 -eq 30)
  & $check 'stats p95' ([double]$s.p95 -eq 200)
  & $check 'sha256 known vector' ((Get-Sha256Text 'abc') -eq 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad')
  $goodChrome = @{ processes = 3; metrics = @{ requests = 5; bytes = 1000; cacheRequests = 0; loadMs = 120; fcpMs = 90 } }
  & $check 'valid chromium sample' ((Test-SampleValid 'chromium' $goodChrome).ok)
  & $check 'invalid chromium processes=0' (-not ((Test-SampleValid 'chromium' @{ processes = 0; metrics = $goodChrome.metrics }).ok))
  & $check 'invalid chromium requests=0' (-not ((Test-SampleValid 'chromium' @{ processes = 2; metrics = @{ requests = 0; bytes = 100; cacheRequests = 0; loadMs = 12; fcpMs = 9 } }).ok))
  $goodServo = @{ processes = 2; snapshotBytes = 4096; metrics = @{ requests = 2; bytes = 5000 } }
  & $check 'valid servo sample' ((Test-SampleValid 'servo' $goodServo).ok)
  & $check 'invalid servo snapshot' (-not ((Test-SampleValid 'servo' @{ processes = 2; snapshotBytes = 0; metrics = $goodServo.metrics }).ok))
  & $check 'invalid servo no proxy bytes' (-not ((Test-SampleValid 'servo' @{ processes = 2; snapshotBytes = 10; metrics = @{ requests = 1; bytes = 0 } }).ok))
  $sites = @(Get-Content -Raw (Join-Path $PSScriptRoot 'top100-sites.json') | ConvertFrom-Json)
  & $check 'sites list has 100 urls' ($sites.Count -eq 100)
  & $check 'same-site helper' ((Test-SameSite 'www.example.com' 'example.com') -and -not (Test-SameSite 'cdn.example.net' 'example.com'))
  exit ([int]($script:stFails -gt 0))
}

$exe = (Resolve-Path $GodriExe).Path
$nodePath = (Get-Command node -ErrorAction Stop).Source
$measureScript = Join-Path $PSScriptRoot 'net-measure.mjs'
$proxyScript = Join-Path $PSScriptRoot 'logging-proxy.mjs'
$sites = @(Get-Content -Raw (Join-Path $PSScriptRoot 'top100-sites.json') | ConvertFrom-Json)
if ($Only) { $sites = @($sites | Where-Object { $_ -match [regex]::Escape($Only) }) }
if ($Limit -gt 0) { $sites = @($sites | Select-Object -First $Limit) }
if ($sites.Count -eq 0) { throw "no sites selected (Only='$Only' Limit=$Limit)" }

$winCs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class NetWin {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)] public struct PI { public IntPtr hp, ht; public int pid, tid; }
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
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit, int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)] public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32First(IntPtr h, ref PE e);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32Next(IntPtr h, ref PE e);
  [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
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
if (-not ('NetWin' -as [type])) { Add-Type -TypeDefinition $winCs }
[void][NetWin]::SetProcessDPIAware()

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

function Get-TreeStats([int]$root, [string]$marker) {
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  if ($root -gt 0) {
    foreach ($d in [NetWin]::Descendants($root)) { if (-not $selfIds.Contains($d)) { [void]$ids.Add($d) } }
  }
  if ($marker) {
    foreach ($p in @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)) {
      if ($p.CommandLine -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$p.ProcessId)) {
        [void]$ids.Add([int]$p.ProcessId)
      }
    }
  }
  if ($ids.Count -eq 0) { return @{ count = 0; mb = 0; top5 = @() } }
  $perf = @(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -ErrorAction SilentlyContinue | Where-Object { $ids.Contains([int]$_.IDProcess) })
  $mb = [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 1)
  $top5 = @($perf | Sort-Object WorkingSetPrivate -Descending | Select-Object -First 5 | ForEach-Object {
    [ordered]@{ name = $_.Name; pid = [int]$_.IDProcess; privateMB = [math]::Round($_.WorkingSetPrivate / 1MB, 1) }
  })
  return @{ count = $ids.Count; mb = $mb; top5 = $top5 }
}

function Stop-Run([int]$rootPid, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    if ($rootPid -gt 0) {
      foreach ($d in [NetWin]::Descendants($rootPid)) { if (-not $selfIds.Contains($d)) { [void]$ids.Add($d) } }
      if (-not $selfIds.Contains($rootPid)) { [void]$ids.Add($rootPid) }
    }
    if ($marker) {
      foreach ($p in @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)) {
        if ($p.CommandLine -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$p.ProcessId)) {
          [void]$ids.Add([int]$p.ProcessId)
        }
      }
    }
    if ($ids.Count -eq 0) { break }
    foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 300
  }
}

function Invoke-WithEnv([hashtable]$overrides, [scriptblock]$body) {
  $saved = @{}
  foreach ($k in $overrides.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $overrides[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $overrides[$k] }
  }
  try { return (& $body) }
  finally {
    foreach ($k in $saved.Keys) {
      if ($null -eq $saved[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $saved[$k] }
    }
  }
}

function Start-GodriProcess([string]$bin, [string]$url, [string]$logPath) {
  $fs = [IO.File]::Open($logPath, 'Append', 'Write', 'ReadWrite')
  try {
    $hf = $fs.SafeFileHandle.DangerousGetHandle()
    [void][NetWin]::SetHandleInformation($hf, 1, 1)
    $si = New-Object NetWin+SI
    $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
    $si.flags = 0x1 -bor 0x100
    $si.show = 4
    $si.hout = $hf; $si.herr = $hf
    $pi = New-Object NetWin+PI
    $cmd = "`"$bin`" `"$url`""
    if (-not [NetWin]::CreateProcess($bin, $cmd, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $bin), [ref]$si, [ref]$pi)) {
      throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
    }
    return [int]$pi.pid
  } finally { $fs.Close() }
}

function Wait-Window([int]$rootPid, [int]$timeoutSec = 25) {
  $dl = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $dl) {
    $p = Get-Process -Id $rootPid -ErrorAction SilentlyContinue
    if ($p) {
      try { $p.Refresh() } catch {}
      if ($p.MainWindowHandle -ne [IntPtr]::Zero) { return [IntPtr]$p.MainWindowHandle }
    }
    Start-Sleep -Milliseconds 50
  }
  return [IntPtr]::Zero
}
function Show-OffScreen([IntPtr]$h) {
  if ($h -ne [IntPtr]::Zero) {
    [void][NetWin]::SetWindowPos($h, [IntPtr]::Zero, -3000, 0, 1600, 1000, 0x14)
    [void][NetWin]::ShowWindow($h, 4)
  }
}
function Invoke-Nudge([IntPtr]$h, [int]$n) {
  if ($h -ne [IntPtr]::Zero) { [void][NetWin]::SetWindowPos($h, [IntPtr]::Zero, -3000, 0, 1600 + ($n % 2) * 2, 1000, 0x14) }
}

function Write-Profile([string]$dir, [string]$engine, [string]$ruleHost, [int]$proxyPort) {
  $ad = Join-Path $dir 'appdata'
  $wv = Join-Path $dir 'wv2'
  $appDir = Join-Path $ad 'Godri'
  New-Item -ItemType Directory -Force $appDir, $wv | Out-Null
  $policy = 'auto'
  if ($engine -eq 'chromium') { $policy = 'chromium' }
  $proxyMode = 'none'
  $proxyServer = ''
  if ($engine -eq 'servo') {
    $proxyMode = 'manual'
    $proxyServer = "127.0.0.1:$proxyPort"
  }
  $settings = [ordered]@{
    enginePolicy = $policy
    restoreSession = $false
    hibernateMinutes = 10
    proxyMode = $proxyMode
    proxyServer = $proxyServer
  }
  $settings | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $appDir 'settings.json') -Encoding utf8
  if ($engine -eq 'servo') {
    $rules = @{}
    $rules[$ruleHost] = 'servo'
    $rules | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $appDir 'engine-rules.json') -Encoding utf8
  }
  return @{ appdata = $ad; wv = $wv; marker = $wv }
}

function Wait-ProxyPort([int]$port, $proc, [int]$timeoutSec = 8) {
  $dl = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $dl) {
    if ($proc.HasExited) { return $false }
    $client = $null
    try {
      $client = [System.Net.Sockets.TcpClient]::new()
      $ar = $client.BeginConnect('127.0.0.1', $port, $null, $null)
      if ($ar.AsyncWaitHandle.WaitOne(150) -and $client.Connected) { $client.EndConnect($ar); return $true }
    } catch {} finally { if ($client) { try { $client.Close() } catch {} } }
    Start-Sleep -Milliseconds 100
  }
  return $false
}

function Invoke-MeasureRun {
  param([string]$Engine, [string]$Url, [string]$CaseName, [string]$RunDir, [string]$ProbeOut, [string]$SnapshotPath, [string]$ProxyLog, [string]$RuleHost, [string]$SiteHost)
  $runTag = "r$($script:runCounter)"
  $logPath = Join-Path $RunDir "$runTag-godri.log"
  Remove-Item $logPath, $ProbeOut, $SnapshotPath, $ProxyLog -ErrorAction SilentlyContinue
  $proxyProc = $null
  $rootPid = 0
  $marker = ''
  $stats = @{ count = 0; mb = 0; top5 = @() }
  $snapshotBytes = 0
  $snapshotSha = $null
  $snapshotAtMs = $null
  try {
    $proxyPort = 0
    if ($Engine -eq 'servo') {
      $proxyPort = Get-FreePort
      $proxyOut = Join-Path $RunDir "$runTag-proxy.out.log"
      $proxyErr = Join-Path $RunDir "$runTag-proxy.err.log"
      Remove-Item $proxyOut, $proxyErr -ErrorAction SilentlyContinue
      $proxyProc = Start-Process -FilePath $nodePath -ArgumentList @("`"$proxyScript`"", "$proxyPort", "`"$ProxyLog`"") -WindowStyle Hidden -PassThru -RedirectStandardOutput $proxyOut -RedirectStandardError $proxyErr
      if (-not (Wait-ProxyPort $proxyPort $proxyProc 8)) {
        throw "logging proxy did not start: $(Get-Content $proxyErr -Raw -ErrorAction SilentlyContinue)"
      }
    }
    $prof = Write-Profile $RunDir $Engine $RuleHost $proxyPort
    $marker = $prof.marker
    $devtoolsPort = 0
    if ($Engine -eq 'chromium') { $devtoolsPort = Get-FreePort }
    $devtoolsEnv = $null
    if ($Engine -eq 'chromium') { $devtoolsEnv = "$devtoolsPort" }
    $snapshotEnv = $null
    if ($Engine -eq 'servo') { $snapshotEnv = $SnapshotPath }
    $envMap = @{
      APPDATA = $prof.appdata
      LOCALAPPDATA = $prof.appdata
      WEBVIEW2_USER_DATA_FOLDER = $prof.wv
      GODRI_DEVTOOLS_PORT = $devtoolsEnv
      GODRI_SNAPSHOT = $snapshotEnv
      GODRI_TRACE_STARTUP = $null
      GODRI_NATIVE_UI = $null
      GODRI_WEBVIEW_UI = $null
    }
    $launchEpochMs = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $rootPid = Invoke-WithEnv $envMap { Start-GodriProcess $exe $Url $logPath }
    $hwnd = Wait-Window $rootPid 25
    if ($hwnd -eq [IntPtr]::Zero) { throw 'main window was not created (process exited?)' }
    Show-OffScreen $hwnd
    $metrics = $null
    if ($Engine -eq 'chromium') {
      $probeStdout = & $nodePath $measureScript "$devtoolsPort" $SiteHost $ProbeOut "$($TimeoutSec * 1000)" "$SettleMs" 2>&1 | Out-String
      $code = $LASTEXITCODE
      if ($code -ne 0 -or -not (Test-Path $ProbeOut)) { throw "chromium probe failed (exit $code): $($probeStdout.Trim())" }
      $probe = Get-Content -Raw $ProbeOut | ConvertFrom-Json
      if (-not $probe.ok) { throw "chromium probe invalid: $($probe.error)" }
      $pm = $probe.metrics
      $metrics = [ordered]@{
        fcpMs = $pm.fcpMs; lcpMs = $pm.lcpMs; ttfbMs = $pm.ttfbMs; dnsMs = $pm.dnsMs
        connectMs = $pm.connectMs; tlsMs = $pm.tlsMs; loadMs = $pm.loadMs
        domContentLoadedMs = $pm.domContentLoadedMs; firstFrameMs = $null
        requests = $pm.requests; bytes = $pm.bytes
        thirdPartyRequests = $pm.thirdPartyRequests; thirdPartyBytes = $pm.thirdPartyBytes
        blockedCount = $pm.blockedCount; blockedReasons = $pm.blockedReasons
        failedCount = $pm.failedCount; cacheRequests = $pm.cacheRequests
        byType = $pm.byType; statuses = $pm.statuses; hosts = $pm.hosts
        protocol = $pm.protocol; redirectMs = $pm.redirectMs
        targetOrigin = $probe.target.url
      }
      Start-Sleep -Milliseconds 100
      $stats = Get-TreeStats $rootPid $prof.marker
    } else {
      $dl = (Get-Date).AddSeconds($TimeoutSec)
      $nudge = 0
      while ((Get-Date) -lt $dl) {
        if (Test-Path $SnapshotPath) {
          $fi = Get-Item $SnapshotPath -ErrorAction SilentlyContinue
          if ($fi -and $fi.Length -gt 16) {
            $snapshotBytes = $fi.Length
            $snapshotAtMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 0)
            $snapshotSha = (Get-FileHash -Algorithm SHA256 -Path $SnapshotPath).Hash.ToLowerInvariant()
            break
          }
        }
        if (-not (Get-Process -Id $rootPid -ErrorAction SilentlyContinue)) { break }
        Invoke-Nudge $hwnd (++$nudge)
        Start-Sleep -Milliseconds 250
      }
      if ($snapshotBytes -le 0) { throw "servo frame snapshot not written within ${TimeoutSec}s" }
      Start-Sleep -Milliseconds 250
      $stats = Get-TreeStats $rootPid $prof.marker
      Stop-Run $rootPid $prof.marker
      $rootPid = 0
      Start-Sleep -Milliseconds 400
      $entries = @()
      if (Test-Path $ProxyLog) {
        foreach ($line in @(Get-Content $ProxyLog -ErrorAction SilentlyContinue)) {
          if ($line -notmatch '^\{') { continue }
          try { $e = $line | ConvertFrom-Json } catch { continue }
          if ($e.event -eq 'request' -and [double]$e.start -ge ($launchEpochMs - 50)) { $entries += $e }
        }
      }
      $totalDown = 0; $totalUp = 0; $thirdReq = 0; $thirdBytes = 0; $firstConnect = $null; $failed = 0
      $byHost = @{}
      foreach ($e in $entries) {
        $bDown = [int64]$e.bytesDown; $bUp = [int64]$e.bytesUp
        $totalDown += $bDown; $totalUp += $bUp
        if ($e.error) { $failed++ }
        if ($null -eq $firstConnect -and $e.kind -eq 'connect' -and $null -ne $e.connectedMs) { $firstConnect = [double]$e.connectedMs }
        $eh = [string]$e.host
        $third = -not (Test-SameSite $eh $SiteHost)
        if ($third) { $thirdReq++; $thirdBytes += $bDown }
        if (-not $byHost.ContainsKey($eh)) { $byHost[$eh] = @{ host = $eh; requests = 0; bytes = 0; thirdParty = $third; blocked = 0 } }
        $byHost[$eh].requests++
        $byHost[$eh].bytes += $bDown
      }
      $hosts = @($byHost.Values | Sort-Object { $_.bytes } -Descending | Select-Object -First 30 | ForEach-Object {
        [ordered]@{ host = $_.host; requests = $_.requests; bytes = $_.bytes; thirdParty = $_.thirdParty; blocked = $_.blocked }
      })
      $statuses = @{}
      foreach ($e in $entries) { $k = if ($e.error) { 'failed' } else { [string]$e.kind }; $statuses[$k] = 1 + [int]($statuses[$k]) }
      $metrics = [ordered]@{
        fcpMs = $null; lcpMs = $null; ttfbMs = $null; dnsMs = $null
        connectMs = $firstConnect; tlsMs = $null; loadMs = $null
        domContentLoadedMs = $null; firstFrameMs = $snapshotAtMs
        requests = $entries.Count; bytes = $totalDown
        thirdPartyRequests = $thirdReq; thirdPartyBytes = $thirdBytes
        blockedCount = $null; blockedReasons = $null
        failedCount = $failed; cacheRequests = $null
        byType = @{ 'connect-tunnel' = @{ requests = $entries.Count; bytes = $totalDown } }
        statuses = $statuses; hosts = $hosts
        protocol = 'connect-tunnel'; redirectMs = $null
        bytesUp = $totalUp
        limitations = @(
          'Servo has no DevTools port: fcp/lcp/ttfb/dns/tls/load/blockedReason/cache are not measurable',
          'connectMs is the proxy TCP connect to the origin for the first tunnel; TLS/wait happen inside CONNECT',
          'firstFrameMs is the time until GODRI_SNAPSHOT (frame 20) is written and is paint evidence, not network timing'
        )
      }
    }
    if ($Engine -eq 'chromium') {
      if ($null -eq $stats -or [int]$stats.count -le 0) { $stats = Get-TreeStats $rootPid $prof.marker }
    }
    $routing = [ordered]@{
      requestedEngine = $Engine
      engineChosen = $Engine
      policy = if ($Engine -eq 'chromium') { 'chromium' } else { 'auto' }
      ruleHost = if ($Engine -eq 'servo') { $RuleHost } else { $null }
      verifiedBy = if ($Engine -eq 'chromium') { 'devtools page target + CDP probe' } else { 'engine rule + servo frame snapshot' }
    }
    $sample = [ordered]@{
      engine = $Engine; case = $CaseName; url = $Url; host = $SiteHost; engineChosen = $Engine
      routing = $routing
      capturedAt = (Get-Date).ToString('o')
      processes = [int]$stats.count; privateMB = [double]$stats.mb; top5Processes = @($stats.top5)
      snapshotBytes = $snapshotBytes; snapshotSha256 = $snapshotSha
      metrics = $metrics
    }
    $sample.sampleSha256 = Get-Sha256Text ($sample | ConvertTo-Json -Depth 12 -Compress)
    return $sample
  } finally {
    if ($rootPid -gt 0) { Stop-Run $rootPid $marker }
    if ($proxyProc -and -not $proxyProc.HasExited) { Stop-Process -Id $proxyProc.Id -Force -ErrorAction SilentlyContinue }
  }
}

$commit = (git -C $repoRoot rev-parse HEAD 2>$null | Select-Object -First 1)
$dirty = @(git -C $repoRoot status --porcelain 2>$null).Count -gt 0
$exeInfo = Get-Item $exe
$startedAt = Get-Date
$script:runCounter = 0
$rows = @()
$invalid = @()
$routingByHost = @{}
$fatal = $null
foreach ($engine in $Engines) { if ($engine -notin @('chromium', 'servo')) { throw "unknown engine '$engine' (use chromium,servo)" } }

try {
  New-Item -ItemType Directory -Force (Split-Path $OutJson), $Scratch | Out-Null
  if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
  New-Item -ItemType Directory -Force $Scratch | Out-Null
  foreach ($engine in $Engines) {
    foreach ($url in $sites) {
      $siteHost = Get-UrlHost $url
      if (-not $siteHost) { throw "bad url: $url" }
      $ruleHost = Get-RuleHost $siteHost
      if (-not $routingByHost.ContainsKey($siteHost)) { $routingByHost[$siteHost] = @{ host = $siteHost; chosenBy = @{} } }
      $routePolicy = 'auto'
      if ($engine -eq 'chromium') { $routePolicy = 'chromium' }
      $routeRule = $null
      if ($engine -eq 'servo') { $routeRule = $ruleHost }
      $routingByHost[$siteHost].chosenBy[$engine] = [ordered]@{
        engineChosen = $engine; policy = $routePolicy; ruleHost = $routeRule
      }
      $cases = if ($Case -eq 'both') { @('cold', 'warm') } else { @($Case) }
      foreach ($caseName in $cases) {
        $warmProfile = Join-Path $Scratch ("warm-{0}-{1}" -f $engine, (ConvertTo-HostKey $siteHost))
        if ($caseName -eq 'warm') { Remove-Item $warmProfile -Recurse -Force -ErrorAction SilentlyContinue }
        $plan = @()
        for ($i = 1; $i -le $Warmup; $i++) { $plan += @{ phase = 'warmup'; index = $i } }
        for ($i = 1; $i -le $Repetitions; $i++) { $plan += @{ phase = 'measure'; index = $i } }
        $runs = @()
        foreach ($step in $plan) {
          $script:runCounter++
          $runDir = if ($caseName -eq 'warm') { $warmProfile } else { Join-Path $Scratch ("run-{0:D4}" -f $script:runCounter) }
          if ($caseName -eq 'cold') { Remove-Item $runDir -Recurse -Force -ErrorAction SilentlyContinue }
          New-Item -ItemType Directory -Force $runDir | Out-Null
          $tag = "r$($script:runCounter)"
          $probeOut = Join-Path $runDir "$tag-probe.json"
          $snapshotPath = Join-Path $runDir "$tag-snapshot.ppm"
          $proxyLog = Join-Path $runDir "$tag-proxy.jsonl"
          $sample = Invoke-MeasureRun -Engine $engine -Url $url -CaseName $caseName -RunDir $runDir -ProbeOut $probeOut -SnapshotPath $snapshotPath -ProxyLog $proxyLog -RuleHost $ruleHost -SiteHost $siteHost
          $valid = Test-SampleValid $engine $sample
          if (-not $valid.ok) {
            $invalid += [ordered]@{ engine = $engine; url = $url; host = $siteHost; case = $caseName; phase = $step.phase; index = $step.index; reason = $valid.reason; sample = $sample }
            throw "invalid measurement ($engine/$siteHost/$caseName step $($step.index)): $($valid.reason)"
          }
          if ($step.phase -eq 'measure') { $runs += $sample }
        }
        $metricKeys = @('fcpMs', 'lcpMs', 'ttfbMs', 'dnsMs', 'connectMs', 'tlsMs', 'loadMs', 'domContentLoadedMs', 'firstFrameMs', 'requests', 'bytes', 'thirdPartyRequests', 'thirdPartyBytes', 'blockedCount', 'failedCount', 'processes', 'privateMB')
        $statsMap = [ordered]@{}
        foreach ($k in $metricKeys) {
          if ($k -in @('processes', 'privateMB')) { $vals = @($runs | ForEach-Object { $_.$k }) }
          else { $vals = @($runs | ForEach-Object { $_.metrics.$k }) }
          $statsMap[$k] = Get-Stats $vals
        }
        $rowChecksum = Get-Sha256Text (($runs | ForEach-Object { $_.sampleSha256 }) -join '|')
        $row = [ordered]@{
          engine = $engine; engineChosen = $engine; url = $url; host = $siteHost; case = $caseName
          accepted = $runs.Count; rejected = 0
          routing = $routingByHost[$siteHost]
          stats = $statsMap
          runs = $runs
          checksum = $rowChecksum
        }
        $rows += $row
        $s = $statsMap
        Write-Host ("{0,-8} {1,-5} {2,-28} n={3} fcp={4}/{5} load={6}/{7} req={8}/{9} bytes={10}/{11} ram={12}/{13} procs={14}/{15}" -f `
          $engine, $caseName, $siteHost, $runs.Count, $s.fcpMs.p50, $s.fcpMs.p95, $s.loadMs.p50, $s.loadMs.p95, $s.requests.p50, $s.requests.p95, $s.bytes.p50, $s.bytes.p95, $s.privateMB.p50, $s.privateMB.p95, $s.processes.p50, $s.processes.p95)
      }
    }
  }
} catch {
  $fatal = $_.Exception.Message
} finally {
  if (-not $KeepScratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
}

$validationOk = ($null -eq $fatal) -and ($invalid.Count -eq 0) -and ($rows.Count -gt 0)
$checksum = Get-Sha256Text (($rows | ForEach-Object { $_.checksum }) -join '|')
$out = [ordered]@{
  schema = 1
  timestamp = (Get-Date).ToString('o')
  durationSec = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 1)
  commit = $commit
  gitDirty = $dirty
  settings = [ordered]@{
    engines = @($Engines)
    case = $Case
    repetitions = $Repetitions
    warmup = $Warmup
    siteCount = $sites.Count
    only = $Only
    limit = $Limit
    timeoutSec = $TimeoutSec
    settleMs = $SettleMs
    disposableProfile = $true
    exe = $exeInfo.FullName
    exeSha256 = (Get-FileHash -Algorithm SHA256 -Path $exe).Hash.ToLowerInvariant()
    exeLastWrite = $exeInfo.LastWriteTime.ToString('o')
    hiddenWindow = 'CreateProcess SW_SHOWNOACTIVATE + off-screen ShowWindow'
    warmProfile = 'one isolated profile per engine/site reused after warmup'
  }
  validation = [ordered]@{
    ok = $validationOk
    error = $fatal
    invalid = @($invalid)
    rules = @('processes>0', 'chromium: requests>0 and (bytes>0 or cache>0) and navigation timing', 'servo: snapshot>0 and proxy requests>0 and bytes>0')
  }
  routingByHost = $routingByHost
  rows = $rows
  checksum = $checksum
}
$out | ConvertTo-Json -Depth 16 | Set-Content -Path $OutJson -Encoding utf8
if ($fatal -or -not $validationOk) {
  Write-Host "ERROR $fatal"
  Write-Host "SAVED=$OutJson"
  exit 1
}
Write-Host "SAVED=$OutJson"
exit 0

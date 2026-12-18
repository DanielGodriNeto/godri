<#
  Per-action measurement harness for Godri releases (Windows, PowerShell 7, Node stdlib only).

  Launches an isolated copy of an exe with the WebView2 UI (--webview-ui) on a hidden
  Win32 desktop, drives a catalog of inventory actions one at a time through a
  persistent CDP driver (bench/action-suite.mjs), and samples the whole process tree
  around every action: wall time (driver + external), CPU cycles (QueryProcessCycleTime),
  CPU seconds, private RAM (peak and delta), GPU (PDH GPU Engine), disk bytes and
  process count. Two binaries are run A/B interleaved across repetitions.

  Usage:
    pwsh -NoProfile -File bench\measure-actions.ps1 -IntegExe <path> -MainExe <path> -Repeat 3 -Out <dir>
  Options: -Suite all|chromium|servo, -SkipServo, -ActionTimeoutSec 25, -KeepScratch, -SelfTest.
  Exit codes: 0 ok, 1 self-test failure, 2 could not measure.
#>
param(
  [string]$IntegExe = '',
  [string]$MainExe = '',
  [string]$IntegName = 'integ',
  [string]$MainName = 'main',
  [ValidateSet('all', 'chromium', 'auto', 'servo', 'close')] [string]$Suite = 'all',
  [switch]$SkipServo,
  [int]$Repeat = 3,
  [string]$Out = '',
  [int]$ActionTimeoutSec = 30,
  [string]$Only = '',
  [int]$StartupTimeoutSec = 75,
  [string]$Scratch = '',
  [switch]$KeepScratch,
  [switch]$IntegOnly,
  [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }

if ($SelfTest) {
  $fail = 0
  $check = { param([string]$n, [bool]$ok) if ($ok) { Write-Host "ok     $n" } else { Write-Host "FAIL   $n"; $script:stFail++ } }
  $script:stFail = 0
  $s = [BenchNative]::Snapshot($PID, @())
  & $check 'snapshot has cycles' ($s.Cycles -gt 0)
  & $check 'snapshot has private MB' ($s.PrivateMB -gt 0)
  & $check 'snapshot tracks self' ($s.Count -ge 1)
  & $check 'fixture server exposes action routes' ((Select-String -Path (Join-Path $PSScriptRoot 'fixture-server.mjs') -Pattern "'/page/a'" -Quiet) -eq $true)
  & $check 'action suite has inventory ids' ((Select-String -Path (Join-Path $PSScriptRoot 'action-suite.mjs') -Pattern "add\('TB-01'" -Quiet) -eq $true)
  & $check 'action suite has servo suite' ((Select-String -Path (Join-Path $PSScriptRoot 'action-suite.mjs') -Pattern "S\['PG-04'\]" -Quiet) -eq $true)
  & $check 'fixture server exposes lote9 routes' ((Select-String -Path (Join-Path $PSScriptRoot 'fixture-server.mjs') -Pattern "'/dl.exe'" -Quiet) -eq $true)
  & $check 'native helper present' ((Test-Path (Join-Path $PSScriptRoot 'NativeDesktop.cs')) -and (Test-Path (Join-Path $PSScriptRoot 'native-op.ps1')))
  & $check 'action suite has lote9 hooks' ((Select-String -Path (Join-Path $PSScriptRoot 'action-suite.mjs') -Pattern "add\('PG-36'" -Quiet) -eq $true)
  & $check 'fixture server exposes pip/pwa/mcp routes' ((Select-String -Path (Join-Path $PSScriptRoot 'fixture-server.mjs') -Pattern "'/video'" -Quiet) -eq $true)
  & $check 'action suite has remaining 4 hooks' ((Select-String -Path (Join-Path $PSScriptRoot 'action-suite.mjs') -Pattern "add\('AI-12'" -Quiet) -eq $true)
  exit ([int]($script:stFail -gt 0))
}

if (-not $IntegExe -or -not $MainExe) { Write-Host 'ERROR -IntegExe and -MainExe are required'; exit 2 }
foreach ($p in @($IntegExe, $MainExe)) { if (-not (Test-Path $p)) { Write-Host "ERROR exe not found: $p"; exit 2 } }
$IntegExe = (Resolve-Path $IntegExe).Path
$MainExe = (Resolve-Path $MainExe).Path
$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
if (-not $Out) { $Out = Join-Path $env:TEMP ("godri-actions-" + $stamp) }
$Out = [IO.Path]::GetFullPath($Out)
if (-not $Scratch) { $Scratch = Join-Path $Out 'scratch' }
$Scratch = [IO.Path]::GetFullPath($Scratch)
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null

$selfSet = [System.Collections.Generic.HashSet[int]]::new()
try {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
  $map = @{}; foreach ($p in $all) { $map[[int]$p.ProcessId] = [int]$p.ParentProcessId }
  $cur = $PID
  while ($cur -and $selfSet.Add($cur)) { if (-not $map.ContainsKey($cur)) { break }; $par = $map[$cur]; if (-not $par -or $par -eq $cur) { break }; $cur = $par }
} catch { [void]$selfSet.Add($PID) }
$selfIds = [int[]]@($selfSet | ForEach-Object { [int]$_ })

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0); $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}
function Get-Sha256([string]$p) { (Get-FileHash -Path $p -Algorithm SHA256).Hash }
function Wait-Http([string]$url, [int]$timeoutSec) {
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $deadline) {
    try { $r = Invoke-RestMethod -Uri $url -TimeoutSec 2; if ($null -ne $r) { return $r } } catch {}
    Start-Sleep -Milliseconds 100
  }
  return $null
}
function Stop-OwnTree([int]$root, [int[]]$tracked, [string]$marker, [int]$wrapperPid = 0) {
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($i in $tracked) { if ($i -gt 0) { [void]$ids.Add([int]$i) } }
  if ($root -gt 0) { [void]$ids.Add($root) }
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine)
    $parent = @{}; foreach ($p in $all) { $parent[[int]$p.ProcessId] = [int]$p.ParentProcessId }
    $q = [System.Collections.Generic.Queue[int]]::new(); if ($root -gt 0) { $q.Enqueue($root) }
    while ($q.Count -gt 0) {
      $cur = $q.Dequeue()
      foreach ($p in $all) { if ([int]$p.ParentProcessId -eq $cur -and -not $ids.Contains([int]$p.ProcessId)) { [void]$ids.Add([int]$p.ProcessId); $q.Enqueue([int]$p.ProcessId) } }
    }
    if ($marker) { foreach ($p in $all) { if ($p.CommandLine -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$p.ProcessId) } } }
  } catch {}
  for ($round = 0; $round -lt 4; $round++) {
    $live = @($ids | Where-Object { -not $selfSet.Contains($_) -and [BenchNative]::IsAlive($_) })
    if ($live.Count -eq 0) { break }
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 120
  }
  if ($wrapperPid -gt 0) { $w = Get-Process -Id $wrapperPid -ErrorAction SilentlyContinue; if ($w -and -not $w.HasExited) { try { Stop-Process -Id $wrapperPid -Force -ErrorAction SilentlyContinue } catch {} } }
  $remaining = @($ids | Where-Object { -not $selfSet.Contains($_) -and [BenchNative]::IsAlive($_) }).Count
  return $remaining
}

# --- fixture server (single, hidden, low priority) ---
function Backup-GodriRegistry {
  $clientPath = 'HKCU:\Software\Clients\StartMenuInternet\Godri'
  $hadClient = Test-Path $clientPath
  $exportFile = $null
  if ($hadClient) {
    $exportFile = Join-Path $Scratch ("godri-client-" + [guid]::NewGuid().ToString('N') + '.reg')
    try { & reg.exe export 'HKCU\Software\Clients\StartMenuInternet\Godri' $exportFile /y | Out-Null } catch {}
  }
  $raPath = 'HKCU:\Software\RegisteredApplications'
  $hadValue = $null; $hadValuePresent = $false
  if (Test-Path $raPath) {
    try { $v = (Get-ItemProperty -Path $raPath -Name 'Godri' -ErrorAction Stop).'Godri'; $hadValue = $v; $hadValuePresent = $true } catch {}
  }
  return [pscustomobject]@{ HadClient = $hadClient; ExportFile = $exportFile; HadValuePresent = $hadValuePresent; HadValue = $hadValue }
}
function Restore-GodriRegistry($snap) {
  $clientPath = 'HKCU:\Software\Clients\StartMenuInternet\Godri'
  $raPath = 'HKCU:\Software\RegisteredApplications'
  $restored = $true
  try {
    if (-not $snap.HadClient) {
      if (Test-Path $clientPath) { Remove-Item -Path $clientPath -Recurse -Force -ErrorAction Stop }
    } elseif ($snap.ExportFile -and (Test-Path $snap.ExportFile)) {
      & reg.exe import $snap.ExportFile 2>$null | Out-Null
      Remove-Item -Path $snap.ExportFile -Force -ErrorAction SilentlyContinue
    }
    if ($snap.HadValuePresent) {
      if (-not (Test-Path $raPath)) { New-Item -Path $raPath -Force | Out-Null }
      Set-ItemProperty -Path $raPath -Name 'Godri' -Value $snap.HadValue -ErrorAction Stop
    } elseif (Test-Path $raPath) {
      $has = $false
      try { $null = Get-ItemProperty -Path $raPath -Name 'Godri' -ErrorAction Stop; $has = $true } catch {}
      if ($has) { Remove-ItemProperty -Path $raPath -Name 'Godri' -ErrorAction Stop }
    }
  } catch { $restored = $false }
  $valuePresent = $false
  if (Test-Path $raPath) { try { $null = Get-ItemProperty -Path $raPath -Name 'Godri' -ErrorAction Stop; $valuePresent = $true } catch {} }
  return [pscustomobject]@{ restored = $restored; clientExists = (Test-Path $clientPath); registeredValuePresent = $valuePresent }
}

$fixtureProc = $null
$fixturePort = Get-FreePort
$fixtureOut = Join-Path $Scratch 'fixture.out.log'
$fixtureErr = Join-Path $Scratch 'fixture.err.log'
try {
  $nodeCmd = (Get-Command node -ErrorAction Stop).Source
  $fixtureProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'fixture-server.mjs'), "$fixturePort", (Join-Path $PSScriptRoot 'fixture')) -WindowStyle Hidden -PassThru -RedirectStandardOutput $fixtureOut -RedirectStandardError $fixtureErr
  try { $fixtureProc.PriorityClass = 'BelowNormal' } catch {}
  $h = Wait-Http "http://127.0.0.1:$fixturePort/health" 10
  if ($null -eq $h) { throw 'fixture server did not start' }
} catch { Write-Host "ERROR $($_.Exception.Message)"; exit 2 }

$binaries = @(
  [ordered]@{ name = $IntegName; path = $IntegExe; sha = (Get-Sha256 $IntegExe); size = (Get-Item $IntegExe).Length }
)
if (-not $IntegOnly) {
  $binaries += [ordered]@{ name = $MainName; path = $MainExe; sha = (Get-Sha256 $MainExe); size = (Get-Item $MainExe).Length }
}

function Start-SuiteRun {
  param([string]$Name, [string]$ExePath, [string]$SuiteName, [int]$Rep, [int]$RunIndex, [string]$Only = '')
  $runId = "r$Rep-$Name-$SuiteName-$RunIndex"
  $prof = Join-Path $Scratch $runId
  if (Test-Path $prof) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  $app = Join-Path $prof 'appdata'; $local = Join-Path $prof 'localappdata'; $wv2 = Join-Path $prof 'wv2'; $dl = Join-Path $prof 'downloads'; $up = Join-Path $prof 'userprofile'
  $capDir = Join-Path $prof 'captures'; $pickDir = Join-Path $prof 'picksrc'; $revealLog = Join-Path $prof 'reveal.log'
  New-Item -ItemType Directory -Force (Join-Path $app 'Godri'), $local, $wv2, $dl, (Join-Path $up 'Pictures\Godri'), $capDir, $pickDir | Out-Null
  $policy = if ($SuiteName -eq 'servo' -or $SuiteName -eq 'auto') { 'auto' } else { 'chromium' }
  $settings = [ordered]@{
    enginePolicy = $policy; restoreSession = $false; adblock = 'off'; hibernateMinutes = 0; downloadDir = $dl; showStatusBar = $true; theme = 'dark'; density = 'comfortable'; defaultZoom = 1; searchSuggest = $false
    proxyMode = 'manual'; proxyServer = "127.0.0.1:$fixturePort"
  }
  $settings | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $app 'Godri\settings.json') -Encoding utf8
  # Local cached filter lists for the blocker actions (ads mode needs ads/privacy/ubo/quick;
  # each list must pass is_valid: header + >= 200 rules). No network download is needed.
  $filtersDir = Join-Path $app 'Godri\filters'
  New-Item -ItemType Directory -Force $filtersDir | Out-Null
  $dummy = (1..220 | ForEach-Object { "||bench-dummy-$_.invalid^" }) -join "`n"
  $adsList = "[Adblock Plus 2.0]`n! Title: Bench ads list`n/ad.png`n##.ad-banner`n$dummy`n"
  $privacyList = "[Adblock Plus 2.0]`n! Title: Bench privacy list`n/ad.png`n$dummy`n"
  $uboList = "[Adblock Plus 2.0]`n! Title: Bench ubo list`n$dummy`n"
  foreach ($pair in @(@('easylist.txt', $adsList), @('easyprivacy.txt', $privacyList), @('ublock-filters.txt', $uboList), @('ublock-quick-fixes.txt', $uboList))) {
    [IO.File]::WriteAllText((Join-Path $filtersDir $pair[0]), $pair[1], [Text.UTF8Encoding]::new($false))
  }
  $devPort = Get-FreePort; $ctlPort = Get-FreePort
  $overrides = @{
    APPDATA = $app; LOCALAPPDATA = $local; WEBVIEW2_USER_DATA_FOLDER = $wv2
    GODRI_DEVTOOLS_PORT = "$devPort"; GODRI_WEBVIEW_UI = '1'
    GODRI_TRACE_STARTUP = $null; GODRI_METRICS = $null; GODRI_METRICS_OUT = $null; GODRI_NATIVE_UI = $null
    GODRI_CAPTURE_DIR = $capDir; GODRI_BENCH_PICK_DIR = $pickDir; GODRI_BENCH_REVEAL_LOG = $revealLog
    GODRI_BENCH_HTTP_BASE = "127.0.0.1:$fixturePort"; GODRI_BENCH_FEED_SECS = '2'
  }
  $savedEnv = @{}
  foreach ($k in $overrides.Keys) { $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k); if ($null -eq $overrides[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $overrides[$k] } }
  $hp = $null; $root = 0; $nodeProc = $null
  $regSnapshot = Backup-GodriRegistry
  $run = [ordered]@{ runId = $runId; binary = $Name; exe = $ExePath; suite = $SuiteName; repetition = $Rep; profile = $prof; actions = @(); crash = $null; nodeError = $null; startedAt = (Get-Date).ToString('o'); registry = $null }
  try {
    $appLog = Join-Path $Out "$runId-app.log"
    try {
      $hp = [HiddenProcess]::Start($ExePath, '', $true, 0, $appLog)
      $root = [int]$hp.Pid
    } finally {
      foreach ($k in $savedEnv.Keys) { if ($null -eq $savedEnv[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $savedEnv[$k] } }
    }
    try { (Get-Process -Id $root -ErrorAction Stop).PriorityClass = 'BelowNormal' } catch {}
    $nodeLog = Join-Path $Out "$runId-node.log"; $nodeErr = Join-Path $Out "$runId-node.err.log"
    $deskName = if ($hp -and $hp.DesktopName) { $hp.DesktopName } else { '' }
    $nodeProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'action-suite.mjs'), "$devPort", "$ctlPort", "$fixturePort", $dl, (Join-Path $app 'Godri'), $up, $SuiteName, $Only, $ExePath, $deskName, "$root", $capDir, $pickDir, $revealLog, $app) -WindowStyle Hidden -PassThru -RedirectStandardOutput $nodeLog -RedirectStandardError $nodeErr
    try { $nodeProc.PriorityClass = 'BelowNormal' } catch {}
    $health = $null
    $hDeadline = (Get-Date).AddSeconds($StartupTimeoutSec)
    while ((Get-Date) -lt $hDeadline) {
      try { $hr = Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/health" -TimeoutSec 2; if ($hr.ready -eq $true) { $health = $hr; break } } catch {}
      if (-not [BenchNative]::IsAlive($root)) { break }
      Start-Sleep -Milliseconds 150
    }
    if ($null -eq $health) {
      $run.nodeError = 'driver did not become ready'
      $errText = if (Test-Path $nodeErr) { Get-Content $nodeErr -Raw -ErrorAction SilentlyContinue } else { '' }
      if ($errText) { $run.nodeError += ': ' + $errText.Substring(0, [Math]::Min(400, $errText.Length)) }
      return $run
    }
    $ids = @((Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/actions" -TimeoutSec 5).ids)
    if ($Only) {
      $wanted = @($Only -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
      $ids = @($ids | Where-Object { $_.StartsWith('_') -or ($wanted -contains $_) })
    }
    $sampler = [GpuSampler]::new()
    $tracked = [System.Collections.Generic.HashSet[int]]::new()
    $selfArr = $selfIds
    try {
      foreach ($id in $ids) {
        if (-not [BenchNative]::IsAlive($root)) { $run.crash = "root exited before action $id"; break }
        $isPrep = $id.StartsWith('_')
        try { Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/cleanup" -Method Post -Body '{}' -ContentType 'application/json' -TimeoutSec 3 | Out-Null } catch {}
        if (-not $isPrep) { Start-Sleep -Milliseconds 15 }
        $trArr = [int[]]@($tracked)
        $before = [BenchNative]::SnapshotTracked($root, $trArr, $selfArr)
        if ($before.Count -gt 0) { foreach ($procId in $before.Ids) { [void]$tracked.Add([int]$procId) } }
        $beforeCycles = $before.Cycles; $beforeCpu = $before.CpuSec; $beforeRam = $before.PrivateMB; $beforeRead = $before.ReadMB; $beforeWrite = $before.WriteMB
        $beforeWs = $before.WorkingSetMB; $beforeFaults = $before.PageFaults
        $gpuSumMax = $null; $gpuEngMax = $null; $gpuSamples = 0
        if ($sampler -and -not $isPrep) { [void]$sampler.Collect() }
        try {
          $resp = Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/begin" -Method Post -Body (@{ id = $id } | ConvertTo-Json -Compress) -ContentType 'application/json' -TimeoutSec 5
        } catch {
          try { Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/reset" -Method Post -Body '{}' -ContentType 'application/json' -TimeoutSec 3 | Out-Null } catch {}
          Start-Sleep -Milliseconds 60
          try { $resp = Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/begin" -Method Post -Body (@{ id = $id } | ConvertTo-Json -Compress) -ContentType 'application/json' -TimeoutSec 5 } catch { $run.crash = "begin $id failed: $($_.Exception.Message)"; break }
        }
        $sw = [Diagnostics.Stopwatch]::StartNew()
        $done = $false; $result = $null
        $peakRam = $beforeRam; $peakCpu = $beforeCpu; $peakRead = $beforeRead; $peakWrite = $beforeWrite; $peakProcs = $before.Count
        $lastGpu = -1000
        $extraTimeouts = @{ 'BG-02' = 125; 'BG-03' = 55; 'BG-08' = 25; 'BG-10' = 35; 'TB-14' = 45; 'PG-36' = 40; 'AI-11' = 40; 'PG-32' = 40; 'PG-23' = 25; 'PG-24' = 25; 'WI-01' = 20; 'WI-05' = 20; 'WI-03' = 20; 'PG-21' = 25; 'BG-14' = 45; 'PG-34' = 25; 'PG-16' = 20; 'PG-08' = 25; 'PG-38' = 30; 'PG-39' = 20; 'CF-17' = 20; 'AI-12' = 60 }
        $effectiveTimeout = if ($extraTimeouts.ContainsKey($id)) { [Math]::Max($ActionTimeoutSec, $extraTimeouts[$id]) } else { $ActionTimeoutSec }
        while ($sw.Elapsed.TotalSeconds -lt $effectiveTimeout) {
          if ($sw.ElapsedMilliseconds - $lastGpu -ge 85 -and $sampler -and -not $isPrep) {
            [void]$sampler.Collect()
            $trNow = [int[]]@($tracked)
            $g = $sampler.Sample(($trNow + @($before.Ids) | Select-Object -Unique), $selfArr)
            if (-not [double]::IsNaN($g[0])) { $gpuSamples++; $v0 = [double]$g[0]; $v1 = [double]$g[1]; if ($null -eq $gpuSumMax -or $v0 -gt $gpuSumMax) { $gpuSumMax = $v0 }; if ($null -eq $gpuEngMax -or $v1 -gt $gpuEngMax) { $gpuEngMax = $v1 } }
            $lastGpu = $sw.ElapsedMilliseconds
          }
          $trArr2 = [int[]]@($tracked)
          $snap = [BenchNative]::SnapshotTracked($root, $trArr2, $selfArr)
          if ($snap.Count -gt 0) {
            foreach ($procId in $snap.Ids) { [void]$tracked.Add([int]$procId) }
            if ($snap.PrivateMB -gt $peakRam) { $peakRam = $snap.PrivateMB }
            if ($snap.CpuSec -gt $peakCpu) { $peakCpu = $snap.CpuSec }
            if ($snap.ReadMB -gt $peakRead) { $peakRead = $snap.ReadMB }
            if ($snap.WriteMB -gt $peakWrite) { $peakWrite = $snap.WriteMB }
            if ($snap.Count -gt $peakProcs) { $peakProcs = $snap.Count }
          }
          try { $st = Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/status" -TimeoutSec 2 } catch { $st = $null }
          if ($st -and $st.done) { $done = $true; $result = $st.result; break }
          if (-not [BenchNative]::IsAlive($root)) {
            # allow one last status poll; if the action was ST-13 (close) the driver returned already
            try { $st = Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/status" -TimeoutSec 2; if ($st.done) { $done = $true; $result = $st.result; break } } catch {}
            if ($id -eq 'ST-13' -or $id -eq 'ST-14') { $done = $true; $result = [pscustomobject]@{ id = $id; ok = $true; ms = $sw.Elapsed.TotalMilliseconds; detail = @{ closed = $true } }; break }
            $run.crash = "root exited during action $id"; break
          }
          Start-Sleep -Milliseconds 15
        }
        $elapsed = $sw.Elapsed.TotalMilliseconds
        if (($id -eq 'ST-13' -or $id -eq 'ST-14') -and $done) {
          $closeMax = if ($id -eq 'ST-14') { 9 } else { 6 }
          $closeSw = [Diagnostics.Stopwatch]::StartNew()
          while ($closeSw.Elapsed.TotalSeconds -lt $closeMax) {
            $trArrC = [int[]]@($tracked)
            $snapC = [BenchNative]::SnapshotTracked($root, $trArrC, $selfArr)
            if ($snapC.Count -eq 0 -and -not [BenchNative]::IsAlive($root)) { break }
            if ($snapC.Count -gt 0) { foreach ($procId in $snapC.Ids) { [void]$tracked.Add([int]$procId) } }
            Start-Sleep -Milliseconds 20
          }
          $elapsed = $sw.Elapsed.TotalMilliseconds
          if ($id -eq 'ST-14') {
            $dataDir = Join-Path $app 'Godri'
            $result.detail = [pscustomobject]@{
              closing = $true; exited = (-not [BenchNative]::IsAlive($root))
              historyPresent = (Test-Path (Join-Path $dataDir 'history.json'))
              permissionsPresent = (Test-Path (Join-Path $dataDir 'permissions.json'))
              markerPresent = (Test-Path (Join-Path $dataDir 'pending-clear.json'))
              closeWaitMs = [math]::Round($closeSw.Elapsed.TotalMilliseconds, 2)
            }
          }
        }
        if ($sampler -and -not $isPrep) {
          [void]$sampler.Collect()
          $trNow = [int[]]@($tracked)
          $g = $sampler.Sample((@($trNow) + @($before.Ids) | Select-Object -Unique), $selfArr)
          if (-not [double]::IsNaN($g[0])) { $gpuSamples++; if ($null -eq $gpuSumMax -or [double]$g[0] -gt $gpuSumMax) { $gpuSumMax = [double]$g[0] }; if ($null -eq $gpuEngMax -or [double]$g[1] -gt $gpuEngMax) { $gpuEngMax = [double]$g[1] } }
        }
        $trArrF = [int[]]@($tracked)
        $after = [BenchNative]::SnapshotTracked($root, $trArrF, $selfArr)
        if ($after.Count -gt 0) { foreach ($procId in $after.Ids) { [void]$tracked.Add([int]$procId) } }
        if (-not $done -and -not $run.crash) {
          $result = [pscustomobject]@{ id = $id; ok = $false; ms = $elapsed; error = "timeout after $effectiveTimeout s" }
          try { Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/reset" -Method Post -Body '{}' -ContentType 'application/json' -TimeoutSec 3 | Out-Null } catch {}
        }
        if (-not $result) { $result = [pscustomobject]@{ id = $id; ok = $false; ms = $elapsed; error = 'no driver result' } }
        $cyclesDelta = [double]$after.Cycles - [double]$beforeCycles; if ($cyclesDelta -lt 0) { $cyclesDelta = 0 }
        if (-not $isPrep) {
          $row = [ordered]@{
            id = $id; ok = [bool]$result.ok; driverMs = $result.ms; wallMs = [math]::Round($elapsed, 2)
            cycles = [int64]$cyclesDelta; cyclesPerMs = if ($elapsed -gt 0) { [math]::Round($cyclesDelta / $elapsed, 1) } else { $null }
            cpuSecDelta = [math]::Round([double]$after.CpuSec - [double]$beforeCpu, 4)
            ramPeakMB = [math]::Round($peakRam, 2); ramBeforeMB = [math]::Round($beforeRam, 2); ramAfterMB = [math]::Round($after.PrivateMB, 2); ramDeltaMB = [math]::Round($after.PrivateMB - $beforeRam, 2)
            workingSetBeforeMB = [math]::Round($beforeWs, 2); workingSetAfterMB = [math]::Round($after.WorkingSetMB, 2); pageFaultsDelta = [int64]($after.PageFaults - $beforeFaults)
            gpuSumPct = if ($null -ne $gpuSumMax) { [math]::Round($gpuSumMax, 2) } else { $null }
            gpuMaxEnginePct = if ($null -ne $gpuEngMax) { [math]::Round($gpuEngMax, 2) } else { $null }
            gpuSamples = $gpuSamples
            processes = $peakProcs
            diskReadMB = [math]::Round($peakRead, 3); diskWriteMB = [math]::Round($peakWrite, 3)
            detail = $result.detail; error = if ($result.PSObject.Properties['error']) { $result.error } else { $null }
            rootAlive = [BenchNative]::IsAlive($root)
          }
          $run.actions += $row
        }
        if ($run.crash) { break }
      }
    } finally {
      if ($sampler) { $sampler.Dispose() }
    }
  } catch {
    $run.nodeError = $_.Exception.Message
  } finally {
    foreach ($k in $savedEnv.Keys) { if ($null -eq $savedEnv[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $savedEnv[$k] } }
    if ($nodeProc) { try { Invoke-RestMethod -Uri "http://127.0.0.1:$ctlPort/shutdown" -TimeoutSec 2 | Out-Null } catch {}; Start-Sleep -Milliseconds 80; try { if (-not $nodeProc.HasExited) { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } } catch {} }
    $trackedArr = @()
    try { $trackedArr = [int[]]@($tracked) } catch {}
    $remaining = Stop-OwnTree -root $root -tracked $trackedArr -marker $prof -wrapperPid 0
    $run.cleanup = [ordered]@{ remaining = $remaining; clean = ($remaining -eq 0) }
    try {
      $rr = Restore-GodriRegistry $regSnapshot
      $run.registry = [ordered]@{
        preexistingClient = $regSnapshot.HadClient; preexistingValue = $regSnapshot.HadValuePresent
        restored = $rr.restored; clientAbsentAfter = (-not $rr.clientExists); valueAbsentAfter = (-not $rr.registeredValuePresent)
      }
    } catch { $run.registry = [ordered]@{ restored = $false; error = $_.Exception.Message } }
    if ($hp) { try { $hp.Dispose() } catch {} }
    if (-not $KeepScratch) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  }
  return $run
}

$suites = if ($Suite -eq 'all') { if ($SkipServo) { @('chromium', 'auto') } else { @('chromium', 'auto', 'servo') } } else { @($Suite) }
$runs = @()
$t0 = Get-Date
try {
  for ($rep = 1; $rep -le $Repeat; $rep++) {
    foreach ($suiteName in $suites) {
      $order = if ($rep % 2 -eq 1) { @($binaries[0], $binaries[1]) } else { @($binaries[1], $binaries[0]) }
      $order = @($order | Where-Object { $null -ne $_ })
      $idx = 0
      foreach ($bin in $order) {
        $idx++
        Write-Host ("rep {0} suite {1} {2} ({3})..." -f $rep, $suiteName, $bin.name, $bin.sha.Substring(0, 12))
        $r = Start-SuiteRun -Name $bin.name -ExePath $bin.path -SuiteName $suiteName -Rep $rep -RunIndex $idx -Only $Only
        $runs += $r
        $okc = @($r.actions | Where-Object { $_.ok }).Count
        $badc = @($r.actions | Where-Object { -not $_.ok }).Count
        Write-Host ("  actions ok={0} fail={1} crash={2} cleanup={3}" -f $okc, $badc, $r.crash, $r.cleanup.remaining)
        $incremental = [ordered]@{ timestamp = (Get-Date).ToString('o'); binaries = $binaries; runs = $runs }
        $incremental | ConvertTo-Json -Depth 12 | Set-Content -Path (Join-Path $Out 'results.incremental.json') -Encoding utf8
      }
      # stop fixture between runs? keep single fixture; reset requests only
      try { Invoke-WebRequest -Uri "http://127.0.0.1:$fixturePort/__reset" -UseBasicParsing -TimeoutSec 2 | Out-Null } catch {}
    }
  }
} finally {
  if ($fixtureProc -and -not $fixtureProc.HasExited) { try { Stop-Process -Id $fixtureProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
}

function Median($values) {
  $arr = @($values | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ } | Sort-Object)
  if ($arr.Count -eq 0) { return $null }
  $n = $arr.Count
  if ($n % 2 -eq 1) { return [math]::Round($arr[[int][math]::Floor($n / 2)], 3) }
  return [math]::Round(($arr[$n / 2 - 1] + $arr[$n / 2]) / 2, 3)
}

# aggregate per suite+action+binary
$summary = @()
foreach ($suiteName in $suites) {
  $actionIds = @($runs | Where-Object { $_.suite -eq $suiteName } | ForEach-Object { $_.actions } | ForEach-Object { $_.id } | Sort-Object -Unique)
  foreach ($id in $actionIds) {
    $entry = [ordered]@{ suite = $suiteName; id = $id }
    foreach ($bin in $binaries) {
      $rows = @($runs | Where-Object { $_.suite -eq $suiteName -and $_.binary -eq $bin.name } | ForEach-Object { $_.actions } | Where-Object { $_.id -eq $id })
      $entry[$bin.name] = [ordered]@{
        n = $rows.Count
        ok = @($rows | Where-Object { $_.ok }).Count
        wallMs = Median ($rows | ForEach-Object { $_.wallMs })
        driverMs = Median ($rows | ForEach-Object { $_.driverMs })
        cycles = Median ($rows | ForEach-Object { $_.cycles })
        cpuSecDelta = Median ($rows | ForEach-Object { $_.cpuSecDelta })
        ramPeakMB = Median ($rows | ForEach-Object { $_.ramPeakMB })
        ramDeltaMB = Median ($rows | ForEach-Object { $_.ramDeltaMB })
        gpuSumPct = Median ($rows | ForEach-Object { $_.gpuSumPct })
        processes = Median ($rows | ForEach-Object { $_.processes })
        diskReadMB = Median ($rows | ForEach-Object { $_.diskReadMB })
        diskWriteMB = Median ($rows | ForEach-Object { $_.diskWriteMB })
        errors = @($rows | Where-Object { $_.error } | ForEach-Object { $_.error } | Select-Object -Unique -First 3)
        details = @($rows | ForEach-Object { $_.detail } | Select-Object -First 1)
      }
    }
    $a = $entry[$IntegName]; $b = $entry[$MainName]
    $ratio = $null
    if ($a -and $b -and $null -ne $a.cycles -and $null -ne $b.cycles -and $a.cycles -gt 0) { $ratio = [math]::Round([double]$b.cycles / [double]$a.cycles, 2) }
    $entry.cyclesRatioMainOverInteg = $ratio
    $summary += $entry
  }
}
$binInfo = @($binaries | ForEach-Object { [ordered]@{ name = $_.name; path = $_.path; sha256 = $_.sha; sizeBytes = $_.size } })
$output = [ordered]@{
  schema = 1
  timestamp = (Get-Date).ToString('o')
  durationSec = [math]::Round(((Get-Date) - $t0).TotalSeconds, 1)
  repetitions = $Repeat
  suites = @($suites)
  binaries = $binInfo
  machine = [ordered]@{
    os = (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) build $($_.BuildNumber)" })
    cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 | ForEach-Object { "$($_.Name.Trim()) logical=$($_.NumberOfLogicalProcessors)" })
    ramGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
    powershell = $PSVersionTable.PSVersion.ToString(); node = (& node --version 2>$null | Select-Object -First 1)
  }
  method = [ordered]@{
    ui = 'WebView2 UI (--webview-ui) on hidden Win32 desktop, isolated profile; native UI measured by bench/measure-scenarios.ps1'
    triggers = 'actions call the same UI handlers/IPC/actions registry on the UI target; scroll/hover/context menu use CDP page input; not physical clicks'
    cycles = 'sum of QueryProcessCycleTime over live process tree sampled before and after each action (includes WebView2 children)'
    ram = 'private usage summed over live process tree, peak sampled ~15-20 ms during action'
    gpu = 'PDH GPU Engine(*) Utilization Percentage sampled ~85 ms during action; single sample per action is noisy, useful for long/heavy actions only'
    wall = 'driver action wall ms + external wall from HTTP begin to status done; preps/cleanup outside reported rows'
  }
  runs = $runs
  summary = $summary
}
$output | ConvertTo-Json -Depth 14 | Set-Content -Path (Join-Path $Out 'results.json') -Encoding utf8
Write-Host ("RESULT " + (Join-Path $Out 'results.json') + " duration=" + $output.durationSec + "s")

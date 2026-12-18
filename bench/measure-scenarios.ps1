<#
  Launch-level scenario measurements for Godri releases (Windows, PowerShell 7, Node stdlib only).

  Covers startup, CLI URL batches (1/10/100 tabs), lazy tab behavior and idle cost on the
  native UI (default) on a hidden Win32 desktop with an isolated profile. Measures wall to
  first paint, CPU cycles (QueryProcessCycleTime), CPU seconds, private RAM, GPU (PDH),
  disk bytes and how many fixture URLs the engine actually requested.

  Usage:
    pwsh -NoProfile -File bench\measure-scenarios.ps1 -IntegExe <path> -MainExe <path> -Repeat 2 -Out <dir>
  Exit codes: 0 ok, 1 self-test failure, 2 could not measure.
#>
param(
  [string]$IntegExe = '',
  [string]$MainExe = '',
  [string]$IntegName = 'integ',
  [string]$MainName = 'main',
  [int]$Repeat = 2,
  [string]$Out = '',
  [string]$Scratch = '',
  [string]$Scenarios = 'startup,cli10,cli100,idle1,idle10,idle100',
  [switch]$KeepScratch,
  [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }

if ($SelfTest) {
  $script:stFail = 0
  $check = { param([string]$n, [bool]$ok) if ($ok) { Write-Host "ok     $n" } else { Write-Host "FAIL   $n"; $script:stFail++ } }
  $s = [BenchNative]::Snapshot($PID, @())
  & $check 'snapshot has cycles' ($s.Cycles -gt 0)
  & $check 'fixture routes present' ((Select-String -Path (Join-Path $PSScriptRoot 'fixture-server.mjs') -Pattern "'/lazy/'" -Quiet) -eq $true)
  & $check 'action suite untouched' ((Test-Path (Join-Path $PSScriptRoot 'action-suite.mjs')))
  exit ([int]($script:stFail -gt 0))
}

if (-not $IntegExe -or -not $MainExe) { Write-Host 'ERROR -IntegExe and -MainExe are required'; exit 2 }
foreach ($p in @($IntegExe, $MainExe)) { if (-not (Test-Path $p)) { Write-Host "ERROR exe not found: $p"; exit 2 } }
$IntegExe = (Resolve-Path $IntegExe).Path
$MainExe = (Resolve-Path $MainExe).Path
$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
if (-not $Out) { $Out = Join-Path $env:TEMP ("godri-scenarios-" + $stamp) }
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
  while ((Get-Date) -lt $deadline) { try { $r = Invoke-RestMethod -Uri $url -TimeoutSec 2; if ($null -ne $r) { return $r } } catch {}; Start-Sleep -Milliseconds 100 }
  return $null
}
function Stop-OwnTree([int]$root, [int[]]$tracked, [string]$marker) {
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($i in $tracked) { if ($i -gt 0) { [void]$ids.Add([int]$i) } }
  if ($root -gt 0) { [void]$ids.Add($root) }
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine)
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
    foreach ($procId in $live) { Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 120
  }
  return @($ids | Where-Object { -not $selfSet.Contains($_) -and [BenchNative]::IsAlive($_) }).Count
}
function Read-TraceMarks([string]$logPath) {
  if (-not (Test-Path $logPath)) { return @() }
  $marks = @()
  try {
    foreach ($line in (Get-Content -Path $logPath -ErrorAction SilentlyContinue)) {
      if ($line -match '^\[startup\]\s+(\d+) ms\s+wall=(\d+)\s+(.+)$') { $marks += [pscustomobject]@{ ms = [int]$Matches[1]; wall = [long]$Matches[2]; label = $Matches[3].Trim() } }
    }
  } catch {}
  return $marks
}
function Read-TraceSpans([string]$logPath) {
  if (-not (Test-Path $logPath)) { return @() }
  $spans = @()
  try {
    foreach ($line in (Get-Content -Path $logPath -ErrorAction SilentlyContinue)) {
      if ($line -match '^\[startup\]\s+(\d+) ms\s+span (.+?) = (\d+) us$') { $spans += [pscustomobject]@{ ms = [int]$Matches[1]; label = $Matches[2].Trim(); us = [long]$Matches[3] } }
    }
  } catch {}
  return $spans
}

$fixtureProc = $null
$fixturePort = Get-FreePort
$fixtureOut = Join-Path $Scratch 'fixture.out.log'; $fixtureErr = Join-Path $Scratch 'fixture.err.log'
try {
  $nodeCmd = (Get-Command node -ErrorAction Stop).Source
  $fixtureProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'fixture-server.mjs'), "$fixturePort", (Join-Path $PSScriptRoot 'fixture')) -WindowStyle Hidden -PassThru -RedirectStandardOutput $fixtureOut -RedirectStandardError $fixtureErr
  try { $fixtureProc.PriorityClass = 'BelowNormal' } catch {}
  if ($null -eq (Wait-Http "http://127.0.0.1:$fixturePort/health" 10)) { throw 'fixture server did not start' }
} catch { Write-Host "ERROR $($_.Exception.Message)"; exit 2 }

$binaries = @(
  [ordered]@{ name = $IntegName; path = $IntegExe; sha = (Get-Sha256 $IntegExe); size = (Get-Item $IntegExe).Length },
  [ordered]@{ name = $MainName; path = $MainExe; sha = (Get-Sha256 $MainExe); size = (Get-Item $MainExe).Length }
)

function Invoke-Scenario {
  param([string]$Name, [string]$ExePath, [string]$Binary, [int]$Rep, [string]$Kind, [int]$TabCount, [string]$Policy, [int]$SampleSec, [int]$FirstPaintTimeoutSec, [int]$SettleMs = 1200)
  $runId = "s$Rep-$Binary-$Kind"
  $prof = Join-Path $Scratch $runId
  if (Test-Path $prof) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  $app = Join-Path $prof 'appdata'; $local = Join-Path $prof 'localappdata'; $wv2 = Join-Path $prof 'wv2'; $dl = Join-Path $prof 'downloads'
  $migrate = ($Kind -eq 'migrate')
  $webviewUi = ($Kind -eq 'webviewUi')
  $agentIdle = ($Kind -eq 'agentIdle')
  $hiber = ($Kind -eq 'cli100hiber')
  New-Item -ItemType Directory -Force $local, $wv2, $dl | Out-Null
  if ($migrate) { New-Item -ItemType Directory -Force (Join-Path $app 'Tandem') | Out-Null } else { New-Item -ItemType Directory -Force (Join-Path $app 'Godri') | Out-Null }
  $restore = ($Kind -eq 'restore10')
  $proxyMode = if ($Kind -like 'proxy*') { 'manual' } elseif ($webviewUi) { 'system' } else { 'manual' }
  $proxyServer = if ($Kind -like 'proxy*' -or -not $webviewUi) { "127.0.0.1:$fixturePort" } else { '' }
  $settings = [ordered]@{ enginePolicy = $Policy; restoreSession = $restore; adblock = 'off'; hibernateMinutes = $(if ($hiber) { 1 } else { 0 }); memoryCeilingMb = $(if ($hiber) { 120 } else { 2048 }); downloadDir = $dl; showStatusBar = $true; searchSuggest = $false; proxyMode = $proxyMode; proxyServer = $proxyServer; agentMode = $agentIdle }
  $settingsDir = if ($migrate) { Join-Path $app 'Tandem' } else { Join-Path $app 'Godri' }
  $settings | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $settingsDir 'settings.json') -Encoding utf8
  if ($migrate) {
    [IO.File]::WriteAllText((Join-Path $app 'Tandem\bookmarks.json'), '[{"id":1,"url":"https://example.com/","title":"Legacy bookmark","folder":null,"time":1700000000}]', [Text.UTF8Encoding]::new($false))
  }
  if ($restore) {
    $sessTabs = @(1..10 | ForEach-Object { [ordered]@{ url = "http://127.0.0.1:$fixturePort/lazy/$_"; title = "QA Lazy $_"; pinned = $false; group = $null; workspace = 'Geral' } })
    $sess = [ordered]@{ tabs = $sessTabs; active = 0; workspaces = @('Geral') }
    $sess | ConvertTo-Json -Depth 6 | Set-Content -Path (Join-Path $app 'Godri\session.json') -Encoding utf8
  }
  $urlArgs = ''
  if ($TabCount -gt 0) { $urlArgs = (@(1..$TabCount | ForEach-Object { "http://127.0.0.1:$fixturePort/lazy/$_" }) -join ' ') }
  $overrides = @{
    APPDATA = $app; LOCALAPPDATA = $local; WEBVIEW2_USER_DATA_FOLDER = $wv2; GODRI_TRACE_STARTUP = '1'
    GODRI_DEVTOOLS_PORT = $null; GODRI_WEBVIEW_UI = $(if ($webviewUi) { '1' } else { $null }); GODRI_NATIVE_UI = $null; GODRI_METRICS = $null; GODRI_METRICS_OUT = $null
    GODRI_BENCH_HTTP_BASE = "127.0.0.1:$fixturePort"; GODRI_BENCH_FEED_SECS = '2'
  }
  $savedEnv = @{}
  foreach ($k in $overrides.Keys) { $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k); if ($null -eq $overrides[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $overrides[$k] } }
  $hp = $null; $root = 0
  $logPath = Join-Path $Out "$runId.log"
  if (Test-Path $logPath) { Remove-Item $logPath -Force -ErrorAction SilentlyContinue }
  $run = [ordered]@{ runId = $runId; scenario = $Kind; binary = $Binary; scenarioName = $Name; repetition = $Rep; tabs = $TabCount; policy = $Policy; trace = @(); firstPaintMs = $null; firstPaintWallMs = $null; firstPaintReached = $false; earlyExit = $false; sampleSec = $SampleSec; actions = @() }
  try { try { Invoke-WebRequest -Uri "http://127.0.0.1:$fixturePort/__reset" -UseBasicParsing -TimeoutSec 2 | Out-Null } catch {} } catch {}
  try {
    try {
      $hp = [HiddenProcess]::Start($ExePath, $urlArgs, $true, 0, $logPath)
      $root = [int]$hp.Pid
    } finally {
      foreach ($k in $savedEnv.Keys) { if ($null -eq $savedEnv[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $savedEnv[$k] } }
    }
    try { (Get-Process -Id $root -ErrorAction Stop).PriorityClass = 'BelowNormal' } catch {}
    $startUnix = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    try { $startUnix = ([DateTimeOffset](Get-Process -Id $root -ErrorAction Stop).StartTime).ToUnixTimeMilliseconds() } catch {}
    $sampler = [GpuSampler]::new()
    $tracked = [System.Collections.Generic.HashSet[int]]::new(); [void]$tracked.Add($root)
    $gpuSumMax = $null; $gpuEngMax = $null; $lastGpu = -1000
    $switch = [Diagnostics.Stopwatch]::StartNew()
    $peakRam = 0.0; $peakProcs = 0; $firstCycles = [uint64]0; $firstRam = 0.0; $lastSnap = $null
    $trace = @(); $reached = $false; $deadline = (Get-Date).AddSeconds($FirstPaintTimeoutSec)
    $snapshot = {
      param([bool]$doGpu)
      if ($doGpu -and $sampler -and ($switch.ElapsedMilliseconds - $lastGpu) -ge 85) {
        [void]$sampler.Collect()
        $tr = [int[]]@($tracked)
        $g = $sampler.Sample($tr, $selfIds)
        if (-not [double]::IsNaN($g[0])) { $script:tmpGpuSum = [double]$g[0]; $script:tmpGpuEng = [double]$g[1] }
        $lastGpu = $switch.ElapsedMilliseconds
      }
      $tr2 = [int[]]@($tracked)
      $snap = [BenchNative]::SnapshotTracked($root, $tr2, $selfIds)
      if ($snap.Count -gt 0) { foreach ($procId in $snap.Ids) { [void]$tracked.Add([int]$procId) } }
      return $snap
    }
    while ((Get-Date) -lt $deadline) {
      $tr = [int[]]@($tracked)
      $snap = [BenchNative]::SnapshotTracked($root, $tr, $selfIds)
      if ($snap.Count -gt 0) {
        foreach ($procId in $snap.Ids) { [void]$tracked.Add([int]$procId) }
        $lastSnap = $snap
        if ($snap.PrivateMB -gt $peakRam) { $peakRam = $snap.PrivateMB }
        if ($snap.Count -gt $peakProcs) { $peakProcs = $snap.Count }
      }
      if ($sampler -and ($switch.ElapsedMilliseconds - $lastGpu) -ge 85) {
        [void]$sampler.Collect()
        $trA = [int[]]@($tracked)
        $g = $sampler.Sample($trA, $selfIds)
        if (-not [double]::IsNaN($g[0])) { if ($null -eq $gpuSumMax -or [double]$g[0] -gt $gpuSumMax) { $gpuSumMax = [double]$g[0] }; if ($null -eq $gpuEngMax -or [double]$g[1] -gt $gpuEngMax) { $gpuEngMax = [double]$g[1] } }
        $lastGpu = $switch.ElapsedMilliseconds
      }
      $records = @(Read-TraceMarks $logPath)
      if ($records | Where-Object { $_.label -eq 'first paint done' }) { $trace = $records; $reached = $true; break }
      if (-not [BenchNative]::IsAlive($root) -and $snap.Count -eq 0) { $run.earlyExit = $true; break }
      Start-Sleep -Milliseconds 15
    }
    if ($reached) {
      $records = @(Read-TraceMarks $logPath)
      $trace = $records
      $fp = @($records | Where-Object { $_.label -eq 'first paint done' } | Select-Object -Last 1)[0]
      $run.firstPaintMs = $fp.ms
      $run.firstPaintWallMs = [math]::Round([double]($fp.wall - $startUnix), 2)
      if ($run.firstPaintWallMs -lt 0) { $run.firstPaintWallMs = [double]$fp.ms }
      $trFp = [int[]]@($tracked)
      $snapFp = [BenchNative]::SnapshotTracked($root, $trFp, $selfIds)
      if ($snapFp.Count -gt 0) { foreach ($procId in $snapFp.Ids) { [void]$tracked.Add([int]$procId) } }
      $firstCycles = $snapFp.Cycles; $firstRam = $snapFp.PrivateMB
      $run.firstFlip = $null
      # settle after first paint for measure/idle scenarios
      if ($SettleMs -le 0 -or ($Kind -notlike 'idle*' -and $Kind -notlike 'prewarm*' -and $Kind -notlike 'agent*' -and $Kind -ne 'cli100hiber' -and $Kind -ne 'migrate' -and $Kind -ne 'webviewUi')) {
        $settleMs = if ($Kind -eq 'cli100' -or $Kind -eq 'cli100hiber') { 8000 } elseif ($Kind -eq 'cli10' -or $Kind -eq 'cli10chrom') { 1800 } else { $SettleMs }
      } else { $settleMs = $SettleMs }
      $settleSw = [Diagnostics.Stopwatch]::StartNew()
      while ($settleSw.ElapsedMilliseconds -lt $settleMs) {
        $trS = [int[]]@($tracked)
        $snapS = [BenchNative]::SnapshotTracked($root, $trS, $selfIds)
        if ($snapS.Count -gt 0) { foreach ($procId in $snapS.Ids) { [void]$tracked.Add([int]$procId) }; $lastSnap = $snapS; if ($snapS.PrivateMB -gt $peakRam) { $peakRam = $snapS.PrivateMB }; if ($snapS.Count -gt $peakProcs) { $peakProcs = $snapS.Count } }
        if ($sampler -and ($switch.ElapsedMilliseconds - $lastGpu) -ge 85) {
          [void]$sampler.Collect(); $trG = [int[]]@($tracked); $g = $sampler.Sample($trG, $selfIds)
          if (-not [double]::IsNaN($g[0])) { if ($null -eq $gpuSumMax -or [double]$g[0] -gt $gpuSumMax) { $gpuSumMax = [double]$g[0] }; if ($null -eq $gpuEngMax -or [double]$g[1] -gt $gpuEngMax) { $gpuEngMax = [double]$g[1] } }
          $lastGpu = $switch.ElapsedMilliseconds
        }
        Start-Sleep -Milliseconds 20
      }
      $trA = [int[]]@($tracked); $a = [BenchNative]::SnapshotTracked($root, $trA, $selfIds)
      if ($a.Count -gt 0) { foreach ($procId in $a.Ids) { [void]$tracked.Add([int]$procId) } }
      $sampleSecActual = $SampleSec
      if ($SampleSec -gt 0) {
        $sSw = [Diagnostics.Stopwatch]::StartNew()
        while ($sSw.Elapsed.TotalSeconds -lt $SampleSec) {
          if (-not [BenchNative]::IsAlive($root) -and $lastSnap.Count -eq 0) { $run.earlyExit = $true; break }
          $trS = [int[]]@($tracked)
          $snapS = [BenchNative]::SnapshotTracked($root, $trS, $selfIds)
          if ($snapS.Count -gt 0) { foreach ($procId in $snapS.Ids) { [void]$tracked.Add([int]$procId) }; $lastSnap = $snapS; if ($snapS.PrivateMB -gt $peakRam) { $peakRam = $snapS.PrivateMB }; if ($snapS.Count -gt $peakProcs) { $peakProcs = $snapS.Count } }
          if ($sampler -and ($switch.ElapsedMilliseconds - $lastGpu) -ge 85) {
            [void]$sampler.Collect(); $trG = [int[]]@($tracked); $g = $sampler.Sample($trG, $selfIds)
            if (-not [double]::IsNaN($g[0])) { if ($null -eq $gpuSumMax -or [double]$g[0] -gt $gpuSumMax) { $gpuSumMax = [double]$g[0] }; if ($null -eq $gpuEngMax -or [double]$g[1] -gt $gpuEngMax) { $gpuEngMax = [double]$g[1] } }
            $lastGpu = $switch.ElapsedMilliseconds
          }
          Start-Sleep -Milliseconds 100
        }
        $sampleSecActual = $sSw.Elapsed.TotalSeconds
      }
      $trB = [int[]]@($tracked); $b = [BenchNative]::SnapshotTracked($root, $trB, $selfIds)
      if ($b.Count -gt 0) { foreach ($procId in $b.Ids) { [void]$tracked.Add([int]$procId) } }
      $run.actions += [ordered]@{
        firstPaintMes = $run.firstPaintWallMs; firstPaintTraceMs = $run.firstPaintMs
        firstPaintCycles = [int64]$firstCycles; firstPaintRamMB = [math]::Round($firstRam, 2)
        cyclesTotal = [int64]$b.Cycles; cyclesDeltaSample = [int64]($b.Cycles - $a.Cycles)
        cyclesPerSec = if ($sampleSecActual -gt 0) { [math]::Round(([double]$b.Cycles - [double]$a.Cycles) / $sampleSecActual, 1) } else { $null }
        cpuSecDelta = [math]::Round([double]$b.CpuSec - [double]$a.CpuSec, 4)
        cpuSecTotal = [math]::Round([double]$b.CpuSec, 3)
        ramPeakMB = [math]::Round($peakRam, 2); ramFinalMB = [math]::Round($b.PrivateMB, 2)
        gpuSumPct = if ($null -ne $gpuSumMax) { [math]::Round($gpuSumMax, 2) } else { $null }
        gpuMaxEnginePct = if ($null -ne $gpuEngMax) { [math]::Round($gpuEngMax, 2) } else { $null }
        processes = $peakProcs; finalProcesses = $b.Count
        diskReadMB = [math]::Round($b.ReadMB, 3); diskWriteMB = [math]::Round($b.WriteMB, 3)
        sampleSec = [math]::Round($sampleSecActual, 2)
        rootAlive = [BenchNative]::IsAlive($root)
      }
    } else {
      $trB = [int[]]@($tracked); $b = [BenchNative]::SnapshotTracked($root, $trB, $selfIds)
      if ($b.Count -gt 0) { foreach ($procId in $b.Ids) { [void]$tracked.Add([int]$procId) } }
      $run.actions += [ordered]@{
        firstPaintReached = $false; earlyExit = $run.earlyExit
        cyclesTotal = [int64]$b.Cycles; ramPeakMB = [math]::Round($peakRam, 2); ramFinalMB = [math]::Round($b.PrivateMB, 2)
        processes = $peakProcs; finalProcesses = $b.Count
        gpuSumPct = if ($null -ne $gpuSumMax) { [math]::Round($gpuSumMax, 2) } else { $null }
        waitSec = [math]::Round($switch.Elapsed.TotalSeconds, 2)
      }
    }
    $allMarks = @(Read-TraceMarks $logPath)
    if ($allMarks.Count -gt 0) { $trace = $allMarks }
    $spans = @(Read-TraceSpans $logPath)
    $run.trace = @($trace | ForEach-Object { [ordered]@{ ms = $_.ms; label = $_.label } })
    $run.spans = @($spans | ForEach-Object { [ordered]@{ ms = $_.ms; label = $_.label; us = $_.us; msSpan = [math]::Round($_.us / 1000, 2) } })
    if ($migrate) {
      $run.migration = [ordered]@{
        legacyPresent = (Test-Path (Join-Path $app 'Tandem'))
        newDirPresent = (Test-Path (Join-Path $app 'Godri'))
        settingsPresent = (Test-Path (Join-Path $app 'Godri\settings.json'))
        bookmarksPresent = (Test-Path (Join-Path $app 'Godri\bookmarks.json'))
      }
    }
    try {
      $reqs = Invoke-RestMethod -Uri "http://127.0.0.1:$fixturePort/__requests" -TimeoutSec 3
      $run.requests = @($reqs | ForEach-Object { $_ } | Where-Object { $_ -like '/lazy/*' } | Select-Object -Unique)
    } catch { $run.requests = @() }
  } catch {
    $run.error = $_.Exception.Message
  } finally {
    foreach ($k in $savedEnv.Keys) { if ($null -eq $savedEnv[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $savedEnv[$k] } }
    if ($sampler) { try { $sampler.Dispose() } catch {} }
    $trArr = @(); try { $trArr = [int[]]@($tracked) } catch {}
    $remaining = Stop-OwnTree -root $root -tracked $trArr -marker $prof
    $run.cleanup = [ordered]@{ remaining = $remaining; clean = ($remaining -eq 0) }
    if ($hp) { try { $hp.Dispose() } catch {} }
    if (-not $KeepScratch) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  }
  return $run
}

$want = @($Scenarios -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$defs = [ordered]@{
  startup = @{ tabs = 0; policy = 'auto'; sample = 0; fpTimeout = 25; label = 'startup native no URL' }
  cli10 = @{ tabs = 10; policy = 'auto'; sample = 0; fpTimeout = 45; label = 'CLI 10 URLs auto (Servo on loopback)' }
  cli100 = @{ tabs = 100; policy = 'auto'; sample = 0; fpTimeout = 75; label = 'CLI 100 URLs auto (Servo on loopback)' }
  idle1 = @{ tabs = 1; policy = 'auto'; sample = 32; fpTimeout = 25; label = 'idle 1 tab (32 s sample)' }
  idle10 = @{ tabs = 10; policy = 'auto'; sample = 12; fpTimeout = 45; label = 'idle 10 tabs (12 s sample)' }
  idle100 = @{ tabs = 100; policy = 'auto'; sample = 8; fpTimeout = 75; label = 'idle 100 tabs (8 s sample)' }
  cli10chrom = @{ tabs = 10; policy = 'chromium'; sample = 0; fpTimeout = 35; label = 'CLI 10 URLs chromium policy' }
  restore10 = @{ tabs = 0; policy = 'auto'; sample = 0; fpTimeout = 45; label = 'restore session.json with 10 tabs (active loads)' }
  proxyStartup = @{ tabs = 0; policy = 'auto'; sample = 0; fpTimeout = 25; label = 'startup with manual local proxy' }
  proxy10 = @{ tabs = 10; policy = 'auto'; sample = 0; fpTimeout = 45; label = 'CLI 10 URLs with manual local proxy' }
  migrate = @{ tabs = 0; policy = 'auto'; sample = 0; fpTimeout = 25; settle = 1200; label = 'Tandem data migration on startup' }
  webviewUi = @{ tabs = 0; policy = 'auto'; sample = 0; fpTimeout = 35; settle = 1200; label = 'WebView2 UI startup trace' }
  prewarmChromium = @{ tabs = 0; policy = 'chromium'; sample = 0; fpTimeout = 25; settle = 2500; label = 'idle prewarm Chromium after first paint' }
  prewarmServo = @{ tabs = 0; policy = 'servo'; sample = 0; fpTimeout = 25; settle = 2500; label = 'idle prewarm Servo after first paint' }
  agentIdle = @{ tabs = 1; policy = 'auto'; sample = 8; fpTimeout = 25; settle = 1200; label = 'agent mode enabled, 1 tab idle sample' }
  cli100hiber = @{ tabs = 100; policy = 'auto'; sample = 25; fpTimeout = 75; settle = 8000; label = 'CLI 100 URLs with hibernateMinutes=1 and ceiling=120 MB, idle sample' }
}
$runs = @(); $t0 = Get-Date
try {
  foreach ($name in $want) {
    if (-not $defs.Contains($name)) { continue }
    $d = $defs[$name]
    for ($rep = 1; $rep -le $Repeat; $rep++) {
      $order = if ($rep % 2 -eq 1) { @($binaries[0], $binaries[1]) } else { @($binaries[1], $binaries[0]) }
      foreach ($bin in $order) {
        Write-Host ("scenario {0} rep {1} {2}..." -f $name, $rep, $bin.name)
        $settle = if ($d.ContainsKey('settle')) { [int]$d.settle } else { 1200 }
        $r = Invoke-Scenario -Name $name -ExePath $bin.path -Binary $bin.name -Rep $rep -Kind $name -TabCount $d.tabs -Policy $d.policy -SampleSec $d.sample -FirstPaintTimeoutSec $d.fpTimeout -SettleMs $settle
        $runs += $r
        if ($r.actions.Count -gt 0) {
          $a = $r.actions[0]
          Write-Host ("  fp={0} ms cycles={1} ramPeak={2} procs={3} reqs={4} earlyExit={5} cleanup={6}" -f $a.firstPaintMes, $a.cyclesTotal, $a.ramPeakMB, $a.processes, @($r.requests).Count, $r.earlyExit, $r.cleanup.remaining)
        }
        $inc = [ordered]@{ timestamp = (Get-Date).ToString('o'); binaries = $binaries; runs = $runs }
        $inc | ConvertTo-Json -Depth 12 | Set-Content -Path (Join-Path $Out 'results.incremental.json') -Encoding utf8
      }
    }
  }
} finally {
  if ($fixtureProc -and -not $fixtureProc.HasExited) { try { Stop-Process -Id $fixtureProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
}

function Med($v) { $a = @($v | Where-Object { $null -ne $_ } | ForEach-Object { [double]$_ } | Sort-Object); if ($a.Count -eq 0) { return $null }; $n = $a.Count; if ($n % 2 -eq 1) { return [math]::Round($a[[int][math]::Floor($n/2)], 3) }; return [math]::Round(($a[$n/2-1]+$a[$n/2])/2, 3) }
$summary = @()
foreach ($name in $want) {
  if (-not $defs.Contains($name)) { continue }
  $entry = [ordered]@{ scenario = $name; label = $defs[$name].label; tabs = $defs[$name].tabs; policy = $defs[$name].policy }
  foreach ($bin in $binaries) {
    $rs = @($runs | Where-Object { $_.scenario -eq $name -and $_.binary -eq $bin.name })
    $acts = @($rs | ForEach-Object { $_.actions } | Where-Object { $_ })
    $entry[$bin.name] = [ordered]@{
      n = $rs.Count
      firstPaint = @($rs | Where-Object { $_.firstPaintReached }).Count
      earlyExit = @($rs | Where-Object { $_.earlyExit }).Count
      firstPaintWallMs = Med ($rs | ForEach-Object { $_.firstPaintWallMs })
      firstPaintMs = Med ($rs | ForEach-Object { $_.firstPaintMs })
      firstPaintCycles = Med ($acts | ForEach-Object { $_.firstPaintCycles })
      firstPaintRamMB = Med ($acts | ForEach-Object { $_.firstPaintRamMB })
      sessionRestoredMs = Med ($rs | ForEach-Object { @($_.trace | Where-Object { $_.label -eq 'session restored' } | ForEach-Object { $_.ms }) | Select-Object -Last 1 })
      uiWebviewBuiltMs = Med ($rs | ForEach-Object { @($_.trace | Where-Object { $_.label -eq 'ui webview built' } | ForEach-Object { $_.ms }) | Select-Object -Last 1 })
      modelBuildMs = Med ($rs | ForEach-Object { $m1 = @($_.trace | Where-Object { $_.label -eq 'build_model: start' } | ForEach-Object { $_.ms }) | Select-Object -Last 1; $m2 = @($_.trace | Where-Object { $_.label -eq 'model built' } | ForEach-Object { $_.ms }) | Select-Object -Last 1; if ($null -ne $m1 -and $null -ne $m2) { $m2 - $m1 } })
      tabsCreatedMs = Med ($rs | ForEach-Object { $m1 = @($_.trace | Where-Object { $_.label -eq 'build_model: start' } | ForEach-Object { $_.ms }) | Select-Object -Last 1; $m2 = @($_.trace | Where-Object { $_.label -eq 'tabs created' } | ForEach-Object { $_.ms }) | Select-Object -Last 1; if ($null -ne $m1 -and $null -ne $m2) { $m2 - $m1 } })
      prewarmChromiumMs = Med ($rs | ForEach-Object { @($_.spans | Where-Object { $_.label -eq 'ChromiumEngine::prewarm' } | ForEach-Object { $_.us / 1000 }) | Select-Object -Last 1 })
      prewarmServoMs = Med ($rs | ForEach-Object { @($_.spans | Where-Object { $_.label -eq 'ServoSlot::ensure(new)' } | ForEach-Object { $_.us / 1000 }) | Select-Object -Last 1 })
      jumplistMs = Med ($rs | ForEach-Object { @($_.spans | Where-Object { $_.label -eq 'jumplist::install_sync' } | ForEach-Object { $_.us / 1000 }) | Select-Object -Last 1 })
      sessionWriterMs = Med ($rs | ForEach-Object { @($_.spans | Where-Object { $_.label -eq 'session_writer::save' } | ForEach-Object { $_.us / 1000 }) | Select-Object -Last 1 })
      migrated = @($rs | Where-Object { $_.migration -and $_.migration.newDirPresent -and -not $_.migration.legacyPresent -and $_.migration.settingsPresent }).Count
      cyclesTotal = Med ($acts | ForEach-Object { $_.cyclesTotal })
      cyclesPerSec = Med ($acts | ForEach-Object { $_.cyclesPerSec })
      cpuSecDelta = Med ($acts | ForEach-Object { $_.cpuSecDelta })
      ramPeakMB = Med ($acts | ForEach-Object { $_.ramPeakMB })
      ramFinalMB = Med ($acts | ForEach-Object { $_.ramFinalMB })
      gpuSumPct = Med ($acts | ForEach-Object { $_.gpuSumPct })
      processes = Med ($acts | ForEach-Object { $_.processes })
      requests = Med ($rs | ForEach-Object { @($_.requests).Count })
      errors = @($rs | Where-Object { $_.error } | ForEach-Object { $_.error } | Select-Object -Unique -First 3)
    }
  }
  $summary += $entry
}
$output = [ordered]@{
  schema = 1; timestamp = (Get-Date).ToString('o'); durationSec = [math]::Round(((Get-Date) - $t0).TotalSeconds, 1); repetitions = $Repeat
  binaries = @($binaries | ForEach-Object { [ordered]@{ name = $_.name; path = $_.path; sha256 = $_.sha; sizeBytes = $_.size } })
  machine = [ordered]@{
    os = (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) build $($_.BuildNumber)" })
    cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 | ForEach-Object { "$($_.Name.Trim()) logical=$($_.NumberOfLogicalProcessors)" })
    ramGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
    powershell = $PSVersionTable.PSVersion.ToString(); node = (& node --version 2>$null | Select-Object -First 1)
  }
  method = [ordered]@{
    ui = 'native UI (default) on hidden Win32 desktop, isolated profile (APPDATA/LOCALAPPDATA/WEBVIEW2_USER_DATA_FOLDER)'
    firstPaint = 'startup trace mark first paint done wall ms; cycles/RAM snapshot at that mark and peak during settle'
    tabs = 'launch with N fixture URLs; fixture /__requests counts which /lazy/N pages actually loaded'
    idle = 'after first paint and 1.2 s settle, sample cycles/CPU for SampleSec'
  }
  runs = $runs; summary = $summary
}
$output | ConvertTo-Json -Depth 14 | Set-Content -Path (Join-Path $Out 'results.json') -Encoding utf8
Write-Host ("RESULT " + (Join-Path $Out 'results.json') + " duration=" + $output.durationSec + "s")

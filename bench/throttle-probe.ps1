<#
  Hidden-desktop throttling check for bench/harness.ps1.
  Launches an isolated Chrome (throw-away profile) on a hidden Win32 desktop and, as a
  control, minimized with SW_SHOWMINNOACTIVE on the current desktop (both invisible, no
  focus theft; same CreateDesktop mechanism as stealth-run.ps1 -Desktop), loads the local fixture page and
  measures requestAnimationFrame rate through CDP plus PDH GPU Engine utilization.
  Never touches the user's browsers or profiles; only stops the launched tree.
  Usage: pwsh -NoProfile -File bench\throttle-probe.ps1 [-Runs 2] [-Out bench-out\throttle-probe]
#>
param(
  [int]$Runs = 2,
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out\throttle-probe'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-throttle-probe')
)
$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }
$stealth = Join-Path $env:USERPROFILE '.claude\scripts\stealth-run.ps1'
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$chrome = @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
  "$env:LOCALAPPDATA\Vivaldi\Application\vivaldi.exe", "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $chrome) { Write-Host 'ERROR no Chromium browser found'; exit 2 }
$nodeCmd = (Get-Command node -ErrorAction Stop).Source
$Out = [IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force $Out | Out-Null
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Scratch | Out-Null

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0); $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}
function Get-SelfIds {
  $set = [System.Collections.Generic.HashSet[int]]::new()
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
    $map = @{}; foreach ($p in $all) { $map[[int]$p.ProcessId] = [int]$p.ParentProcessId }
    $cur = $PID
    while ($cur -and $set.Add($cur)) { if (-not $map.ContainsKey($cur)) { break }; $par = $map[$cur]; if (-not $par -or $par -eq $cur) { break }; $cur = $par }
  } catch { [void]$set.Add($PID) }
  return $set
}
$selfSet = Get-SelfIds
$selfArr = [int[]]@($selfSet | ForEach-Object { [int]$_ })

$port = Get-FreePort
$srvOut = Join-Path $Scratch 'fixture.out.log'; $srvErr = Join-Path $Scratch 'fixture.err.log'
$fixtureDir = Join-Path $PSScriptRoot 'fixture'
$srv = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'fixture-server.mjs'), "$port", $fixtureDir) -WindowStyle Hidden -PassThru -RedirectStandardOutput $srvOut -RedirectStandardError $srvErr
$fixtureUrl = "http://127.0.0.1:$port/"
for ($i = 0; $i -lt 50; $i++) {
  try { if ((Invoke-WebRequest -Uri ($fixtureUrl + 'health') -TimeoutSec 1 -UseBasicParsing).StatusCode -eq 200) { break } } catch {}
  Start-Sleep -Milliseconds 100
}

function Stop-Tree([int]$root, [int]$wrapperPid, [int[]]$tracked) {
  $all = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($id in $tracked) { [void]$all.Add([int]$id) }
  if ($root -gt 0) { [void]$all.Add($root) }
  for ($round = 0; $round -lt 4; $round++) {
    if ($root -gt 0 -and [BenchNative]::IsAlive($root)) { foreach ($d in [BenchNative]::Descendants($root, $selfArr)) { if (-not $selfSet.Contains($d)) { [void]$all.Add([int]$d) } } }
    $live = @(); foreach ($id in $all) { if (-not $selfSet.Contains($id) -and [BenchNative]::IsAlive($id)) { $live += $id } }
    if ($live.Count -eq 0) { break }
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 150
  }
  if ($wrapperPid -gt 0) {
    $w = Get-Process -Id $wrapperPid -ErrorAction SilentlyContinue
    if ($w) { try { $w.WaitForExit(1500) | Out-Null } catch {}; if (-not $w.HasExited) { Stop-Process -Id $wrapperPid -Force -ErrorAction SilentlyContinue } }
  }
}

function Invoke-Probe([string]$mode, [int]$index) {
  $dir = Join-Path $Scratch ("{0}-{1}" -f $mode, $index)
  $profile = Join-Path $dir 'profile'
  New-Item -ItemType Directory -Force $profile | Out-Null
  $log = Join-Path $dir 'run.log'
  $devPort = Get-FreePort
  $chromeArgs = "--user-data-dir=`"$profile`" --no-first-run --no-default-browser-check --disable-sync --remote-debugging-port=$devPort --remote-debugging-address=127.0.0.1 --remote-allow-origins=* --new-window $fixtureUrl"
  $hiddenProc = $null; $root = 0; $tracked = [int[]]@(); $sampler = $null; $nodeProc = $null
  try {
    $sampler = [GpuSampler]::new()
    # hidden: separate Win32 desktop (same mechanism as stealth-run -Desktop);
    # minimized control: SW_SHOWMINNOACTIVE (7) on the current desktop, no focus theft.
    $hiddenProc = [HiddenProcess]::Start($chrome, $chromeArgs, ($mode -eq 'hidden'), $(if ($mode -eq 'hidden') { 0 } else { 7 }), $log)
    $root = [int]$hiddenProc.Pid
    if ($root -le 0) { throw "browser root did not start ($mode)" }
    $targetDeadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $targetDeadline) {
      try {
        $list = Invoke-RestMethod "http://127.0.0.1:$devPort/json/list" -TimeoutSec 1 -ErrorAction Stop
        if (@($list | Where-Object { $_.type -eq 'page' -and $_.url -like "$fixtureUrl*" }).Count -gt 0) { break }
      } catch {}
      if (-not [BenchNative]::IsAlive($root)) { throw "browser exited before fixture target ($mode)" }
      Start-Sleep -Milliseconds 100
    }
    $probeOut = Join-Path $dir 'raf.json'; $probeErr = Join-Path $dir 'raf.err.log'
    $nodeProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'raf-probe.mjs'), "$devPort", '15') -WindowStyle Hidden -PassThru -RedirectStandardOutput $probeOut -RedirectStandardError $probeErr
    Start-Sleep -Milliseconds 200
    [void]$sampler.Collect()
    Start-Sleep -Milliseconds 500
    [void]$sampler.Collect()
    if (-not $nodeProc.WaitForExit(20000)) { try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
    $raf = $null
    if (Test-Path $probeOut) { try { $raf = Get-Content $probeOut -Raw | ConvertFrom-Json } catch {} }
    $snap = [BenchNative]::Snapshot($root, $selfArr)
    $tracked = [int[]]$snap.Ids
    $gpu = $sampler.Sample($snap.Ids, $null)
    return [ordered]@{
      mode = $mode; run = $index
      fps = if ($raf) { [math]::Round([double]$raf.fps, 2) } else { $null }
      frames = if ($raf) { $raf.frames } else { $null }
      maxGapMs = if ($raf) { [math]::Round([double]$raf.maxGapMs, 2) } else { $null }
      visibility = if ($raf) { $raf.visibility } else { $null }
      gpuSumPct = if ([double]::IsNaN($gpu[0])) { $null } else { [math]::Round([double]$gpu[0], 2) }
      gpuMaxEnginePct = if ([double]::IsNaN($gpu[1])) { $null } else { [math]::Round([double]$gpu[1], 2) }
      privateMB = [math]::Round($snap.PrivateMB, 1)
      processes = $snap.Count
      error = if (Test-Path $probeErr) { ((Get-Content $probeErr -Raw -ErrorAction SilentlyContinue) -join ' ').Trim() } else { '' }
    }
  } finally {
    if ($sampler) { $sampler.Dispose() }
    if ($nodeProc -and -not $nodeProc.HasExited) { try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
    Stop-Tree $root 0 $tracked
    if ($hiddenProc) { $hiddenProc.Dispose() }
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
  }
}

$samples = @()
try {
  for ($i = 1; $i -le $Runs; $i++) {
    foreach ($mode in 'hidden', 'minimized') {
      $r = Invoke-Probe $mode $i
      $samples += $r
      Write-Host ("{0,-9} run {1}: fps={2} frames={3} visibility={4} gpu={5}% ram={6}MB" -f $r.mode, $r.run, $r.fps, $r.frames, $r.visibility, $r.gpuSumPct, $r.privateMB)
    }
  }
} finally {
  if ($srv -and -not $srv.HasExited) { try { Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue } catch {} }
  Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue
}
$hidden = @($samples | Where-Object { $_['mode'] -eq 'hidden' -and $null -ne $_['fps'] })
$min = @($samples | Where-Object { $_['mode'] -eq 'minimized' -and $null -ne $_['fps'] })
$hFps = if ($hidden.Count) { ($hidden | ForEach-Object { [double]$_['fps'] } | Measure-Object -Average).Average } else { $null }
$mFps = if ($min.Count) { ($min | ForEach-Object { [double]$_['fps'] } | Measure-Object -Average).Average } else { $null }
$hGpu = if ($hidden.Count) { ($hidden | ForEach-Object { [double]$_['gpuSumPct'] } | Measure-Object -Average).Average } else { $null }
$mGpu = if ($min.Count) { ($min | ForEach-Object { [double]$_['gpuSumPct'] } | Measure-Object -Average).Average } else { $null }
$result = [ordered]@{
  timestamp = (Get-Date).ToString('o'); browser = $chrome; fixture = $fixtureUrl
  commit = (git -C $repoRoot rev-parse HEAD 2>$null | Select-Object -First 1)
  samples = $samples
  summary = [ordered]@{
    hiddenAvgFps = if ($null -ne $hFps) { [math]::Round($hFps, 2) } else { $null }
    minimizedAvgFps = if ($null -ne $mFps) { [math]::Round($mFps, 2) } else { $null }
    hiddenGpuAvgPct = if ($null -ne $hGpu) { [math]::Round($hGpu, 2) } else { $null }
    minimizedGpuAvgPct = if ($null -ne $mGpu) { [math]::Round($mGpu, 2) } else { $null }
  }
}
$result | ConvertTo-Json -Depth 8 | Set-Content (Join-Path $Out 'results.json') -Encoding utf8
$verdict = if ($null -eq $hFps) { 'unavailable' } elseif ($hFps -ge 50) { 'no rendering throttle' } elseif ($hFps -ge 20) { 'partial rendering slowdown' } else { 'rendering throttled' }
Write-Host ("hidden avg fps={0} gpu={1}% | minimized avg fps={2} gpu={3}% | verdict={4}" -f $result.summary.hiddenAvgFps, $result.summary.hiddenGpuAvgPct, $result.summary.minimizedAvgFps, $result.summary.minimizedGpuAvgPct, $verdict)
Write-Host "saved: $(Join-Path $Out 'results.json')"

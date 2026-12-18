<#
  Headless discard/suspend probe for WebView2 background tabs.
  Launches Godri on a hidden Win32 desktop with an isolated temp profile and
  WebView2 UI + loopback DevTools, opens N scrollable tabs, discards them via
  the UI IPC (`hibernate`), measures the whole process tree before and after,
  restores a sample and checks URL, title snapshot, scroll offset and clicking.
  Only processes descended from this run's own root PID are measured/stopped.
  Usage: pwsh -NoProfile -File bench\discard-probe.ps1 -Tabs 10 -Out bench-out\discard-10
#>
param(
  [int]$Tabs = 10,
  [string]$Out = (Join-Path $PSScriptRoot "..\bench-out\discard-$Tabs"),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [int]$TimeoutSec = 420,
  [string]$Scratch = (Join-Path $env:TEMP "godri-discard-probe-$Tabs")
)

$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }
$script:selfIds = @()
$script:selfIdsArr = [int[]]@()
function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}
function Quote-Arg([string]$s) { '"' + ($s -replace '"', '\"') + '"' }

$exe = (Resolve-Path $GodriExe).Path
$nodeCmd = (Get-Command node -ErrorAction SilentlyContinue).Source
if (-not $nodeCmd) { Write-Host 'ERROR node not found'; exit 2 }
$Out = [IO.Path]::GetFullPath($Out)
$Scratch = [IO.Path]::GetFullPath($Scratch)
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null
$profileRoot = Join-Path $Scratch 'profile'
$appData = Join-Path $profileRoot 'appdata'
$localAppData = Join-Path $profileRoot 'localappdata'
$wv2 = Join-Path $profileRoot 'wv2'
New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localAppData, $wv2 | Out-Null
Set-Content -Path (Join-Path $appData 'Godri\settings.json') -Value '{"enginePolicy":"chromium","restoreSession":false,"hibernateMinutes":0,"autoGroup":false,"adblock":"off"}' -Encoding utf8

$stageFile = Join-Path $Scratch 'stage.txt'
$driverOut = Join-Path $Scratch 'driver.json'
$appLog = Join-Path $Scratch 'app.log'
$nodeLog = Join-Path $Scratch 'node.log'
$nodeErr = Join-Path $Scratch 'node.err.log'
$devPort = Get-FreePort
$rootPid = 0
$hiddenProc = $null
$nodeProc = $null
$fatal = $null
$timedOut = $false
$byPhase = [ordered]@{}
$tracked = [System.Collections.Generic.HashSet[int]]::new()
$startedAt = Get-Date

function Sample-Phase([string]$phase) {
  $snap = [BenchNative]::Snapshot($rootPid, $script:selfIdsArr)
  if ($snap.Count -gt 0) { foreach ($id in $snap.Ids) { [void]$tracked.Add([int]$id) } }
  if (-not $byPhase.Contains($phase)) {
    $byPhase[$phase] = [ordered]@{ samples = 0; lastMB = 0.0; lastProcs = 0; maxMB = 0.0; maxProcs = 0; firstMB = $snap.PrivateMB }
  }
  $e = $byPhase[$phase]
  $e.samples++
  $e.lastMB = [math]::Round($snap.PrivateMB, 1)
  $e.lastProcs = $snap.Count
  if ($e.samples -eq 1) { $e.firstMB = $e.lastMB }
  if ($snap.PrivateMB -gt $e.maxMB) { $e.maxMB = [math]::Round($snap.PrivateMB, 1) }
  if ($snap.Count -gt $e.maxProcs) { $e.maxProcs = $snap.Count }
}

try {
  $overrides = @{ APPDATA = $appData; LOCALAPPDATA = $localAppData; WEBVIEW2_USER_DATA_FOLDER = $wv2; GODRI_DEVTOOLS_PORT = "$devPort"; GODRI_WEBVIEW_UI = '1' }
  $saved = @{}
  foreach ($k in $overrides.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $overrides[$k]) }
  try {
    $hiddenProc = [HiddenProcess]::Start($exe, '', $true, 0, $appLog)
    $rootPid = [int]$hiddenProc.Pid
  } finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
  }
  # Wait for the UI DevTools target.
  $ready = $false
  $deadline = (Get-Date).AddSeconds(90)
  while ((Get-Date) -lt $deadline) {
    try {
      $targets = Invoke-RestMethod "http://127.0.0.1:$devPort/json/list" -TimeoutSec 2
      if ($targets | Where-Object { $_.type -eq 'page' -and $_.url -match 'tandem\.localhost' }) { $ready = $true; break }
    } catch {}
    if (-not [BenchNative]::IsAlive($rootPid)) { break }
    Start-Sleep -Milliseconds 250
  }
  if (-not $ready) { throw "UI target did not appear on port $devPort" }

  $driver = Join-Path $PSScriptRoot 'discard-probe.mjs'
  $nodeArgLine = @((Quote-Arg $driver), (Quote-Arg $Scratch), (Quote-Arg "$devPort"), (Quote-Arg $driverOut), (Quote-Arg "$Tabs")) -join ' '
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
    try { Sample-Phase $phase } catch {}
    Start-Sleep -Milliseconds 80
  }
  try { Sample-Phase 'final' } catch {}
} catch {
  $fatal = $_.Exception.Message
} finally {
  # Stop only this run's tree (root, its descendants and tracked pids).
  $all = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($id in $tracked) { [void]$all.Add($id) }
  if ($rootPid -gt 0) { [void]$all.Add($rootPid) }
  for ($round = 0; $round -lt 4; $round++) {
    if ($rootPid -gt 0 -and [BenchNative]::IsAlive($rootPid)) {
      foreach ($d in [BenchNative]::Descendants($rootPid, $script:selfIdsArr)) { [void]$all.Add([int]$d) }
    }
    $live = @($all | Where-Object { [BenchNative]::IsAlive($_) })
    if ($live.Count -eq 0) { break }
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 150
  }
  if ($hiddenProc) { try { $hiddenProc.Dispose() } catch {} }
  if ($nodeProc -and -not $nodeProc.HasExited) { try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
}

$driver = $null
if (Test-Path $driverOut) { try { $driver = Get-Content $driverOut -Raw | ConvertFrom-Json } catch {} }
$live = if ($byPhase.Contains('live')) { $byPhase['live'] } else { $null }
$disc = if ($byPhase.Contains('discarded')) { $byPhase['discarded'] } else { $null }
$reduction = if ($live -and $disc -and $live.lastMB -gt 0) { [math]::Round((1 - ($disc.lastMB / $live.lastMB)) * 100, 1) } else { $null }
$result = [ordered]@{
  schema = 1; timestamp = (Get-Date).ToString('o'); tabsRequested = $Tabs
  durationSec = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 1)
  godriExe = $exe; port = $devPort; timedOut = $timedOut; fatal = $fatal
  phases = $byPhase
  liveMB = if ($live) { $live.lastMB } else { $null }
  liveProcs = if ($live) { $live.lastProcs } else { $null }
  discardedMB = if ($disc) { $disc.lastMB } else { $null }
  discardedProcs = if ($disc) { $disc.lastProcs } else { $null }
  reductionPct = $reduction
  driver = $driver
}
$resultPath = Join-Path $Out 'result.json'
$result | ConvertTo-Json -Depth 12 | Set-Content -Path $resultPath -Encoding utf8
if ($fatal) { Write-Host "ERROR $fatal" }
Write-Host ("tabs={0} live={1}MB/{2}proc discarded={3}MB/{4}proc reduction={5}% ok={6} path={7}" -f $Tabs, $result.liveMB, $result.liveProcs, $result.discardedMB, $result.discardedProcs, $result.reductionPct, ($driver -and $driver.ok), $resultPath)
if ($fatal -or -not $driver -or -not $driver.ok) { exit 1 }
exit 0

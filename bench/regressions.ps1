<#
  Automated regression suite for playtest/measurement bugs (hidden, isolated profile, local fixture).

  Covers the end-to-end checks that need a running Godri exe:
    - B1 hidden launch survival (crash 0xC0000374 from the jumplist PROPVARIANT double free)
    - B2 IPC burst/navigate/zoom after Chromium prewarm
    - B3 history for a page opened by CLI
    - B4 Servo attachment download fallback (auto policy)
    - B5 YouTube-like page loading clears / Salvar nota panel creates a note
    - PG-35 window.open/target=_blank opens a Godri tab
    - PG-22 page context menu probe / PG-24 open link in new tab by the menu
    - TB-02 main menu Arquivo submenu -> Nova aba
    - PG-12 cosmetic filter (pending batch 6 by default, -IncludePending to run)
    - Ctrl+F on Servo tabs (pending batch 6)
    - Servo RefCell panic with adblock=ads (pending batch 6)
    - lazy 10 CLI tabs: only active loaded, selecting another loads on demand
    - hidden minimized launch does not steal foreground focus (startup repaint fix)
    - history.json written on graceful close

  Rust unit regressions run with:
    cargo test --release -p godri --locked
  (jumplist title_propvariant, history retitle fallback, Servo attachment fallback,
   popup target, page-menu probe, wants_ai_key_hints, resize no-op, and the
   #[ignore] batch-6 markers in src/regressions.rs).

  Usage:
    pwsh -NoProfile -File bench\regressions.ps1 -Exe <godri.exe> [-Suite all|chromium|auto|lazy|launch]
                                                   [-Out <dir>] [-IncludePending] [-KeepScratch]
  Exit codes: 0 all executed tests pass, 1 failure, 2 setup error.
#>
param(
  [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [string]$Out = (Join-Path $env:TEMP 'opencode\godri-regressions'),
  [ValidateSet('all', 'chromium', 'auto', 'lazy', 'launch')] [string]$Suite = 'all',
  [switch]$IncludePending,
  [switch]$KeepScratch
)

$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }
if (-not ('FocusWin' -as [type])) {
  Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FocusWin {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
'@
}
if (-not (Test-Path $Exe)) { Write-Host "ERROR exe not found: $Exe"; exit 2 }
$Exe = (Resolve-Path $Exe).Path
$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
$Out = [IO.Path]::GetFullPath($Out)
$Scratch = Join-Path $Out ("scratch-" + $stamp)
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null
$fixturePort = 0
$fixtureProc = $null
$nodeCmd = (Get-Command node -ErrorAction Stop).Source
$allResults = [System.Collections.Generic.List[object]]::new()

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0); $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}
function Wait-Http([string]$url, [int]$timeoutSec) {
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $deadline) {
    try { $r = Invoke-RestMethod -Uri $url -TimeoutSec 2; if ($null -ne $r) { return $r } } catch {}
    Start-Sleep -Milliseconds 100
  }
  return $null
}
function Stop-OwnTree([int]$root, [string]$marker) {
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  if ($root -gt 0) { [void]$ids.Add($root) }
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CommandLine)
    $q = [System.Collections.Generic.Queue[int]]::new(); if ($root -gt 0) { $q.Enqueue($root) }
    while ($q.Count -gt 0) {
      $cur = $q.Dequeue()
      foreach ($p in $all) {
        $pid2 = [int]$p.ProcessId
        if ([int]$p.ParentProcessId -eq $cur -and -not $ids.Contains($pid2)) { [void]$ids.Add($pid2); $q.Enqueue($pid2) }
      }
    }
    if ($marker) {
      foreach ($p in $all) {
        if ($p.CommandLine -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$p.ProcessId) }
      }
    }
  } catch {}
  for ($round = 0; $round -lt 4; $round++) {
    $live = @($ids | Where-Object { $_ -ne $PID -and [BenchNative]::IsAlive($_) })
    if ($live.Count -eq 0) { break }
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 120
  }
}
function New-Profile([string]$name, [string]$policy) {
  $prof = Join-Path $Scratch $name
  if (Test-Path $prof) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  $app = Join-Path $prof 'appdata'; $local = Join-Path $prof 'localappdata'; $wv2 = Join-Path $prof 'wv2'; $dl = Join-Path $prof 'downloads'; $up = Join-Path $prof 'userprofile'
  New-Item -ItemType Directory -Force (Join-Path $app 'Godri'), $local, $wv2, $dl, (Join-Path $up 'Pictures\Godri') | Out-Null
  $settings = [ordered]@{
    enginePolicy = $policy; restoreSession = $false; adblock = 'off'; hibernateMinutes = 0; downloadDir = $dl
    showStatusBar = $true; theme = 'dark'; density = 'comfortable'; defaultZoom = 1; searchSuggest = $false
  }
  $settings | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $app 'Godri\settings.json') -Encoding utf8
  # Local cached filter lists so the pending PG-12 ads tests never hit the network.
  $filtersDir = Join-Path $app 'Godri\filters'
  New-Item -ItemType Directory -Force $filtersDir | Out-Null
  $dummy = (1..220 | ForEach-Object { "||reg-dummy-$_.invalid^" }) -join "`n"
  $adsList = "[Adblock Plus 2.0]`n! Title: Regression ads list`n/ad.png`n##.ad-banner`n$dummy`n"
  $uboList = "[Adblock Plus 2.0]`n! Title: Regression ubo list`n$dummy`n"
  foreach ($pair in @(@('easylist.txt', $adsList), @('easyprivacy.txt', $adsList), @('ublock-filters.txt', $uboList), @('ublock-quick-fixes.txt', $uboList))) {
    [IO.File]::WriteAllText((Join-Path $filtersDir $pair[0]), $pair[1], [Text.UTF8Encoding]::new($false))
  }
  [pscustomobject]@{ Root = $prof; App = $app; Local = $local; Wv2 = $wv2; Dl = $dl; UserProfile = $up; Godri = (Join-Path $app 'Godri') }
}
function Start-Isolated([string]$exe, [string]$argsLine, [object]$profile, [hashtable]$extra, [bool]$hiddenDesktop, [short]$show, [string]$logPath) {
  $overrides = @{
    APPDATA = $profile.App; LOCALAPPDATA = $profile.Local; WEBVIEW2_USER_DATA_FOLDER = $profile.Wv2
    GODRI_WEBVIEW_UI = $null; GODRI_DEVTOOLS_PORT = $null; GODRI_NATIVE_UI = $null
    GODRI_TRACE_STARTUP = $null; GODRI_METRICS = $null; GODRI_METRICS_OUT = $null
  }
  if ($extra) { foreach ($k in $extra.Keys) { $overrides[$k] = $extra[$k] } }
  $saved = @{}
  foreach ($k in $overrides.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $overrides[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $overrides[$k] }
  }
  $hp = $null
  try { $hp = [HiddenProcess]::Start($exe, $argsLine, $hiddenDesktop, $show, $logPath) }
  finally {
    foreach ($k in $saved.Keys) {
      if ($null -eq $saved[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $saved[$k] }
    }
  }
  try { (Get-Process -Id $hp.Pid -ErrorAction Stop).PriorityClass = 'BelowNormal' } catch {}
  return $hp
}
function Add-Results([object[]]$items) {
  foreach ($it in $items) { $allResults.Add($it) }
}

if ($Suite -in @('all', 'chromium', 'auto', 'lazy')) {
  $fixturePort = Get-FreePort
  $fixtureOut = Join-Path $Out 'fixture.out.log'; $fixtureErr = Join-Path $Out 'fixture.err.log'
  try {
    $fixtureProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'fixture-server.mjs'), "$fixturePort", (Join-Path $PSScriptRoot 'fixture')) -WindowStyle Hidden -PassThru -RedirectStandardOutput $fixtureOut -RedirectStandardError $fixtureErr
    try { $fixtureProc.PriorityClass = 'BelowNormal' } catch {}
    if ($null -eq (Wait-Http "http://127.0.0.1:$fixturePort/health" 10)) { throw 'fixture server did not start' }
  } catch { Write-Host "ERROR $($_.Exception.Message)"; exit 2 }
}

function Invoke-NodeSuite([string]$name, [object]$profile, [string]$argsLine, [string]$policy, [string]$suiteName, [hashtable]$extraEnv, [switch]$CheckHistoryClose) {
  $devPort = Get-FreePort
  $profile = New-Profile $name $policy
  $envMap = @{ GODRI_WEBVIEW_UI = '1'; GODRI_DEVTOOLS_PORT = "$devPort" }
  if ($extraEnv) { foreach ($k in $extraEnv.Keys) { $envMap[$k] = $extraEnv[$k] } }
  $appLog = Join-Path $Out "$name-app.log"
  $hp = Start-Isolated $Exe $argsLine $profile $envMap $true 0 $appLog
  $root = [int]$hp.Pid
  $resultsFile = Join-Path $Out "$name-results.json"
  $nodeLog = Join-Path $Out "$name-node.log"; $nodeErr = Join-Path $Out "$name-node.err.log"
  $nodeProc = $null
  try {
    $nodeProc = Start-Process -FilePath $nodeCmd -ArgumentList @((Join-Path $PSScriptRoot 'regression-suite.mjs'), "$devPort", "$fixturePort", $profile.Dl, $suiteName, $resultsFile, $(if ($IncludePending) { 'true' } else { 'false' })) -WindowStyle Hidden -PassThru -RedirectStandardOutput $nodeLog -RedirectStandardError $nodeErr
    try { $nodeProc.PriorityClass = 'BelowNormal' } catch {}
    $nodeExit = $nodeProc.WaitForExit(300000)
    if (-not $nodeExit) { try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
    if (Test-Path $resultsFile) {
      $parsed = Get-Content $resultsFile -Raw | ConvertFrom-Json
      foreach ($r in $parsed.results) {
        Add-Results @([ordered]@{ id = "$name/$($r.id)"; status = $r.status; ms = $r.ms; detail = $r.detail; error = $r.error; reason = $r.reason })
      }
      if (-not $nodeExit) { Add-Results @([ordered]@{ id = "$name/suite"; status = 'fail'; error = 'node driver timed out after 300s' }) }
    } else {
      $errText = ''
      if (Test-Path $nodeErr) { $errText = [string](Get-Content $nodeErr -Raw -ErrorAction SilentlyContinue) }
      if (-not $errText) { $errText = 'no node stderr' }
      Add-Results @([ordered]@{ id = "$name/suite"; status = 'fail'; error = "no results file; node exit=$nodeExit; $($errText.Substring(0, [Math]::Min(400, $errText.Length)))" })
    }
    if ($CheckHistoryClose) {
      $deadline = (Get-Date).AddSeconds(8)
      while ((Get-Date) -lt $deadline -and [BenchNative]::IsAlive($root)) { Start-Sleep -Milliseconds 150 }
      $exited = -not [BenchNative]::IsAlive($root)
      $histPath = Join-Path $profile.Godri 'history.json'
      $hasHistory = $false; $histDetail = ''
      if (Test-Path $histPath) {
        $raw = Get-Content $histPath -Raw -ErrorAction SilentlyContinue
        $hasHistory = ($raw -match '/page/b\?q=hist') -and ($raw -match 'QA Beta')
        $histDetail = "bytes=$($raw.Length)"
      }
      $ok = $exited -and $hasHistory
      Add-Results @([ordered]@{ id = "$name/history-file-after-close"; status = $(if ($ok) { 'pass' } else { 'fail' }); detail = "exited=$exited history=$hasHistory $histDetail"; error = $(if ($ok) { $null } else { "gracefulClose=$exited; historyFile=$hasHistory; path=$histPath" }) })
    }
  } finally {
    if ($nodeProc -and -not $nodeProc.HasExited) { try { Stop-Process -Id $nodeProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
    Stop-OwnTree $root $profile.Root
    Stop-OwnTree 0 $profile.Root
    if ($null -ne $hp) { try { $hp.Dispose() } catch {} }
  }
}

function Invoke-LaunchChecks {
  # B1: hidden desktop launches must stay alive (old jumplist double free dies ~1 s with trace).
  $aliveRuns = 0
  $details = @()
  for ($i = 1; $i -le 2; $i++) {
    $profile = New-Profile "launch-$i" 'auto'
    $log = Join-Path $Out "launch-$i.log"
    $hp = Start-Isolated $Exe '' $profile @{ GODRI_TRACE_STARTUP = '1' } $true 0 $log
    $root = [int]$hp.Pid
    try {
      Start-Sleep -Milliseconds 3000
      $alive = [BenchNative]::IsAlive($root)
      if ($alive) { $aliveRuns++ }
      $details += "run${i}:alive=$alive"
      if (-not $alive) {
        $tail = if (Test-Path $log) { (Get-Content $log -Tail 5 -ErrorAction SilentlyContinue) -join ' | ' } else { '' }
        $details[-1] += " log=$tail"
      }
    } finally {
      Stop-OwnTree $root $profile.Root
      Stop-OwnTree 0 $profile.Root
      try { $hp.Dispose() } catch {}
      Remove-Item -Recurse -Force $profile.Root -ErrorAction SilentlyContinue
    }
  }
  $ok = $aliveRuns -eq 2
  Add-Results @([ordered]@{ id = 'launch/hidden-alive-after-3s'; status = $(if ($ok) { 'pass' } else { 'fail' }); detail = ($details -join '; '); error = $(if ($ok) { $null } else { 'process exited early (B1 crash)' }) })

  # Focus: minimized launch must not become the foreground window (startup paint fix).
  $profileF = New-Profile 'focus' 'auto'
  $fgBefore = [FocusWin]::GetForegroundWindow()
  $logF = Join-Path $Out 'focus.log'
  $hpF = Start-Isolated $Exe '' $profileF @{} $false 7 $logF
  $rootF = [int]$hpF.Pid
  try {
    Start-Sleep -Milliseconds 1800
    $alive = [BenchNative]::IsAlive($rootF)
    $fgAfter = [FocusWin]::GetForegroundWindow()
    $unchanged = ($fgBefore -eq $fgAfter)
    $okF = $alive -and $unchanged
    Add-Results @([ordered]@{ id = 'launch/minimized-does-not-steal-focus'; status = $(if ($okF) { 'pass' } else { 'fail' }); detail = "alive=$alive fgBefore=$fgBefore fgAfter=$fgAfter unchanged=$unchanged"; error = $(if ($okF) { $null } else { "alive=$alive foregroundChanged=$($unchanged -eq $false)" }) })
  } finally {
    Stop-OwnTree $rootF $profileF.Root
    Stop-OwnTree 0 $profileF.Root
    try { $hpF.Dispose() } catch {}
  }
}

try {
  if ($Suite -in @('all', 'launch')) { Invoke-LaunchChecks }
  if ($Suite -in @('all', 'chromium')) { Invoke-NodeSuite 'chromium' $null '' 'chromium' 'chromium' @{} -CheckHistoryClose }
  if ($Suite -in @('all', 'auto')) { Invoke-NodeSuite 'auto' $null "http://127.0.0.1:$fixturePort/page/a" 'auto' 'auto' @{} }
  if ($Suite -in @('all', 'lazy')) {
    $urls = (1..10 | ForEach-Object { "http://127.0.0.1:$fixturePort/lazy/$_" }) -join ' '
    # Ensure every lazy URL is requested once initially (only /lazy/10 is active).
    try { Invoke-RestMethod -Uri "http://127.0.0.1:$fixturePort/__reset" -TimeoutSec 3 | Out-Null } catch {}
    Invoke-NodeSuite 'lazy' $null $urls 'chromium' 'lazy' @{}
  }
} finally {
  if ($fixtureProc -and -not $fixtureProc.HasExited) { try { Stop-Process -Id $fixtureProc.Id -Force -ErrorAction SilentlyContinue } catch {} }
}

$failCount = @($allResults | Where-Object { $_.status -eq 'fail' }).Count
$summary = [ordered]@{
  exe = $Exe; exeSha256 = (Get-FileHash -Path $Exe -Algorithm SHA256).Hash; started = $stamp
  includePending = [bool]$IncludePending; suite = $Suite
  passed = @($allResults | Where-Object { $_.status -eq 'pass' }).Count
  failed = $failCount
  skipped = @($allResults | Where-Object { $_.status -eq 'skip' }).Count
  results = $allResults
}
$summary | ConvertTo-Json -Depth 8 | Set-Content -Path (Join-Path $Out 'results.json') -Encoding utf8
foreach ($r in $allResults) {
  $extra = if ($r.status -eq 'fail') { " :: $($r.error)" } elseif ($r.status -eq 'skip') { " :: $($r.reason)" } elseif ($r.detail) { " :: $($r.detail)" } else { '' }
  Write-Host ("{0,-6} {1}{2}" -f $r.status.ToUpper(), $r.id, $extra)
}
Write-Host ("SUMMARY passed={0} failed={1} skipped={2} out={3}" -f $summary.passed, $summary.failed, $summary.skipped, $Out)
if (-not $KeepScratch) { Remove-Item -Recurse -Force $Scratch -ErrorAction SilentlyContinue }
if ($failCount -gt 0) { exit 1 } else { exit 0 }

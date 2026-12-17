<#
  Reproducible performance harness for Godri (Windows, PowerShell 7, stdlib only).
  Reuses app/src/startup_trace.rs marks and the existing Vivaldi/top-100 scripts.
  Every app launch goes through stealth-run.ps1 -Desktop from a hidden helper pwsh
  (-Wait keeps the hidden desktop alive); never opens a visible window or steals focus,
  and only stops processes from the launched tree.

  Clean data rules: release build under target\release, throw-away profile under %TEMP%,
  1 warmup + >=10 repetitions, background CPU/GPU gate before every launch (rejected runs
  logged and retried), strictly sequential actions, cold/warm cases separate, local and
  network actions in separate tables, variance reported (SD, variance, CV).

  Usage:
    pwsh -NoProfile -File bench\harness.ps1 [-Action startup] [-Case cold|warm|both]
      [-Warmup 1] [-Repeat 10] [-Out bench-out\harness] [-Smoke] [-SelfTest]
      [-SkipLoadGate] [-KeepScratch]
  Output: results.json and results.md under -Out.
#>
param(
  [ValidateSet('startup','fixture','tabs','network','vivaldi','top100')]
  [string[]]$Action = @('startup'),
  [ValidateSet('cold','warm','both')] [string]$Case = 'cold',
  [int]$Warmup = 1,
  [int]$Repeat = 10,
  [double]$CpuLoadThresholdPct = 50,
  [double]$GpuLoadThresholdPct = 10,
  [int]$MaxRejects = 10,
  [int]$SettleMs = 1200,
  [int]$ReadyTimeoutSec = 60,
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [string]$Url = 'https://example.com/',
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out\harness'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-perf-harness'),
  [switch]$Smoke,
  [switch]$SelfTest,
  [switch]$SkipLoadGate,
  [switch]$KeepScratch
)

$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }
$stealth = Join-Path $env:USERPROFILE '.claude\scripts\stealth-run.ps1'
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$selectedActions = if ($Smoke) { @('startup') } else { @($Action) }
if ($Smoke) { $Case = 'cold'; $Warmup = 1; $Repeat = 10 }


. (Join-Path $PSScriptRoot 'bench-lib.ps1')
. (Join-Path $PSScriptRoot 'bench-actions.ps1')

if ($SelfTest) { Invoke-SelfTest }

$exeFull = if (Test-Path $GodriExe) { (Resolve-Path $GodriExe).Path } else { '' }
if (-not $exeFull) { Write-Host "ERROR godri.exe not found: $GodriExe (build release: cargo build --release -p godri)"; exit 2 }
if (-not (Test-ReleasePath $exeFull)) { Write-Host "ERROR bench requires a release build under target\release: $exeFull"; exit 2 }
if (-not (Test-Path $stealth)) { Write-Host "ERROR stealth-run.ps1 not found: $stealth"; exit 2 }
$script:exe = $exeFull
$script:scratch = [IO.Path]::GetFullPath($Scratch)
$Out = [IO.Path]::GetFullPath($Out)
New-Item -ItemType Directory -Force $Out | Out-Null
$script:legacyDir = Join-Path $Out 'legacy'
New-Item -ItemType Directory -Force $script:legacyDir | Out-Null
$script:runCounter = 0
$script:legacyCounter = 0
$script:rejections = [System.Collections.Generic.List[object]]::new()
$selfSet = Get-SelfTreeIds
$script:selfIds = $selfSet
$script:selfIdsArr = [int[]]@($selfSet | ForEach-Object { [int]$_ })

$needFixture = (@($selectedActions) -contains 'fixture') -or (@($selectedActions) -contains 'tabs')
$fixtureServer = $null
$results = @()
$fatal = $null
$startedAt = Get-Date
$commit = (git -C $repoRoot rev-parse HEAD 2>$null | Select-Object -First 1)
$dirty = @(git -C $repoRoot status --porcelain 2>$null).Count -gt 0
try {
  if (Test-Path $script:scratch) { Remove-Item $script:scratch -Recurse -Force -ErrorAction SilentlyContinue }
  New-Item -ItemType Directory -Force $script:scratch | Out-Null
  if ($needFixture) {
    $fixtureServer = Start-FixtureServer
    $script:fixtureUrl = $fixtureServer.url
  }
  foreach ($actionName in $selectedActions) {
    $cases = switch ($Case) { 'both' { @('cold', 'warm') } default { @($Case) } }
    foreach ($caseName in $cases) {
      Write-Host "running action=$actionName case=$caseName warmup=$Warmup repeat=$Repeat ..."
      try {
        $res = Invoke-ActionCase $actionName $caseName
      } catch {
        $res = [ordered]@{
          action = $actionName; case = $caseName; kind = (Get-ActionKind $actionName)
          error = $_.Exception.Message; accepted = 0; rejected = 0; stats = $null; runs = @()
        }
        Write-Host "  ERROR $actionName/$caseName : $($_.Exception.Message)"
      }
      $results += $res
      $incremental = [ordered]@{ timestamp = (Get-Date).ToString('o'); commit = $commit; results = @($results); rejections = @($script:rejections) }
      $incremental | ConvertTo-Json -Depth 12 | Set-Content -Path (Join-Path $Out 'results.incremental.json') -Encoding utf8
      if ($res.stats) {
        $w = $res.stats.wallMs
        Write-Host ("  {0}/{1}: n={2} wall p50={3}ms p95={4}ms sd={5} ({6}%) cpu={7}s ram={8}MB gpu={9}% rejected={10}" -f `
          $actionName, $caseName, $res.accepted, $w.p50, $w.p95, $w.sd, $w.cvPct, $res.stats.cpuSec.p50, $res.stats.privateMB.p50, $res.stats.gpuSumPct.p50, $res.rejected)
      }
    }
  }
} catch {
  $fatal = $_.Exception.Message
} finally {
  if ($fixtureServer -and $fixtureServer.proc) {
    if (-not $fixtureServer.proc.HasExited) { try { Stop-Process -Id $fixtureServer.proc.Id -Force -ErrorAction SilentlyContinue } catch {} }
  }
  if (-not $KeepScratch) { Remove-Item $script:scratch -Recurse -Force -ErrorAction SilentlyContinue }
}
if ($fatal) { Write-Host "ERROR $fatal"; exit 2 }

$earlyExits = @()
foreach ($r in $results) { if ($r.runs) { $earlyExits += @($r.runs | Where-Object { $_.exitedBeforeSettle }).Count } }
$machine = [ordered]@{
  os = (Get-CimInstance Win32_OperatingSystem | ForEach-Object { "$($_.Caption) build $($_.BuildNumber)" })
  cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 | ForEach-Object { "$($_.Name.Trim()) cores=$($_.NumberOfCores) logical=$($_.NumberOfLogicalProcessors)" })
  ramGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
  gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) driver=$($_.DriverVersion)" })
  powershell = $PSVersionTable.PSVersion.ToString()
  node = (& node --version 2>$null | Select-Object -First 1)
}
$exeInfo = Get-Item $exeFull
$output = [ordered]@{
  schema = 1
  timestamp = (Get-Date).ToString('o')
  durationSec = [math]::Round(((Get-Date) - $startedAt).TotalSeconds, 1)
  smoke = [bool]$Smoke
  commit = $commit
  gitDirty = $dirty
  machine = $machine
  settings = [ordered]@{
    actions = @($selectedActions); case = $Case; warmup = $Warmup; repetitions = $Repeat; settleMs = $SettleMs
    cpuLoadThresholdPct = $CpuLoadThresholdPct; gpuLoadThresholdPct = $GpuLoadThresholdPct; maxRejects = $MaxRejects
    skipLoadGate = [bool]$SkipLoadGate; releaseBuild = $true
    exe = $exeFull; exeSha256 = Get-FileSha256 $exeFull; exeSizeBytes = $exeInfo.Length; exeLastWrite = $exeInfo.LastWriteTime.ToString('o')
    hiddenDesktop = 'startup: stealth-run.ps1 -Desktop via hidden helper pwsh -Wait; URL actions: Win32 hidden desktop; isolated temp profile'
    earlyExitsDuringSettle = [int]($earlyExits | Measure-Object -Sum).Sum
  }
  results = @($results)
  rejections = @($script:rejections)
}
$output | ConvertTo-Json -Depth 12 | Set-Content -Path (Join-Path $Out 'results.json') -Encoding utf8

$md = [System.Collections.Generic.List[string]]::new()
$md.Add('# Godri performance harness')
$md.Add('')
$md.Add("- Commit: ``$commit`` (dirty: $dirty)")
$md.Add("- Timestamp: $($output.timestamp) (duration $($output.durationSec) s, smoke: $($output.smoke))")
$md.Add("- Machine: $($machine.os); $($machine.cpu); RAM $($machine.ramGB) GB; GPU: $($machine.gpus -join '; '); PowerShell $($machine.powershell); Node $($machine.node)")
$md.Add("- Build: release ``$($exeInfo.Name)`` size $($exeInfo.Length) bytes, sha256 ``$($output.settings.exeSha256.Substring(0, 16))...``, mtime $($exeInfo.LastWriteTime.ToString('s'))")
$md.Add("- Rules: 1 warmup + $Repeat repetitions, warmup discarded; cold/warm separate; isolated temp profile under TEMP; background gate CPU <= $CpuLoadThresholdPct% and GPU <= $GpuLoadThresholdPct% (reject and retry); strictly sequential actions.")
$md.Add("- Hidden desktop: launched with ``stealth-run.ps1 -Desktop`` (no visible window, no focus theft).")
if ($output.settings.earlyExitsDuringSettle -gt 0) {
  $md.Add("- App stability note: $($output.settings.earlyExitsDuringSettle) launch(es) exited before settle ended; metrics are the last live snapshot at/after first paint (current release exits with 0xC0000374 heap corruption shortly after first paint).")
}
$md.Add('')
$errorRows = @($results | Where-Object { $_.error })
if ($errorRows.Count -gt 0) {
  $md.Add('## Failed action cases')
  $md.Add('')
  $md.Add('| Action | Case | Error |')
  $md.Add('|---|---|---|')
  foreach ($row in $errorRows) { $md.Add("| $($row.action) | $($row.case) | $($row.error) |") }
  $md.Add('')
}
$localRows = @($results | Where-Object { $_.stats -and $_.kind -eq 'local' })
$networkRows = @($results | Where-Object { $_.stats -and $_.kind -eq 'network' -and $_.action -notin @('vivaldi','top100') })
$legacyRows = @($results | Where-Object { $_.stats -and $_.action -in @('vivaldi','top100') })
function Add-ActionTable([System.Collections.Generic.List[string]]$lines, [string]$title, $rows) {
  $lines.Add("## $title")
  $lines.Add('')
  if ($rows.Count -eq 0) { $lines.Add('_none_'); $lines.Add(''); return }
  $lines.Add('| Action | Case | Kind | n | Wall p50 ms | Wall p95 ms | Wall SD (CV%) | CPU s p50 | GPU sum p50% | GPU max engine p50% | RAM MB p50 | Disk R/W MB p50 | Early exits | Rejected |')
  $lines.Add('|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|')
  foreach ($row in $rows) {
    $s = $row.stats
    $disk = "$($s.diskReadMB.p50) / $($s.diskWriteMB.p50)"
    $early = @($row.runs | Where-Object { $_.exitedBeforeSettle }).Count
    $lines.Add("| $($row.action) | $($row.case) | $($row.kind) | $($row.accepted) | $($s.wallMs.p50) | $($s.wallMs.p95) | $($s.wallMs.sd) ($($s.wallMs.cvPct)%) | $($s.cpuSec.p50) | $($s.gpuSumPct.p50) | $($s.gpuMaxEnginePct.p50) | $($s.privateMB.p50) | $disk | $early | $($row.rejected) |")
  }
  $lines.Add('')
}
Add-ActionTable $md 'Local actions (no external network)' $localRows
Add-ActionTable $md 'Network actions (separate; external variability)' $networkRows
if ($legacyRows.Count -gt 0) {
  $md.Add('## Reused existing benchmarks (delegated scripts)')
  $md.Add('')
  $md.Add('| Action | Case | Kind | n | Launch p50 ms | Launch p95 ms | Launch SD (CV%) | RAM MB p50 | Processes p50 | Rejected | Note |')
  $md.Add('|---|---|---|---:|---:|---:|---:|---:|---:|---:|---|')
  foreach ($row in $legacyRows) {
    $s = $row.stats
    $proc = Get-Stats ($row.runs | ForEach-Object { $_.processes })
    $md.Add("| $($row.action) | $($row.case) | $($row.kind) | $($row.accepted) | $($s.wallMs.p50) | $($s.wallMs.p95) | $($s.wallMs.sd) ($($s.wallMs.cvPct)%) | $($s.privateMB.p50) | $($proc.p50) | $($row.rejected) | $($row.note) |")
  }
  $md.Add('')
}
if ($script:rejections.Count -gt 0) {
  $md.Add("## Rejected launches ($($script:rejections.Count))")
  $md.Add('')
  $md.Add('| Action | Case | Phase | CPU % | GPU % | Thresholds |')
  $md.Add('|---|---|---|---:|---:|---|')
  foreach ($r in $script:rejections) {
    $md.Add("| $($r.action) | $($r.case) | $($r.phase) $($r.index) | $($r.cpuPct) | $($r.gpuPct) | CPU <= $($r.cpuThresholdPct)%, GPU <= $($r.gpuThresholdPct)% |")
  }
  $md.Add('')
}
$md.Add('Raw JSON: `results.json`. Wall is process creation to startup_trace `first paint done`; CPU/disk/RAM are tracked across the whole live process tree (root + remembered/orphaned WebView2 children, sampled until the tree is gone or settle ends, peak values); GPU is `GPU Engine(*)\Utilization Percentage` (PDH, English path) for every tree PID, with peak sum, max engine and max single-process usage; `tabs` action opens 10 distinct fixture URLs and verifies 10/10 were requested. Variance is sample SD/variance over repetitions (see JSON).')
$md | Set-Content -Path (Join-Path $Out 'results.md') -Encoding utf8
Write-Host "saved: $(Join-Path $Out 'results.json')"
Write-Host "saved: $(Join-Path $Out 'results.md')"
if ($Smoke) {
  $first = @($results | Where-Object { $_.action -eq 'startup' } | Select-Object -First 1)
  if ($first) {
    $s = $first.stats
    Write-Host ("SMOKE startup/cold: n={0} wall p50={1}ms p95={2}ms sd={3}ms (cv {4}%) cpu p50={5}s gpu sum p50={6}% maxEngine p50={7}% ram p50={8}MB disk r/w p50={9}/{10}MB earlyExits={11} rejected={12} commit={13}" -f `
      $first.accepted, $s.wallMs.p50, $s.wallMs.p95, $s.wallMs.sd, $s.wallMs.cvPct, $s.cpuSec.p50, $s.gpuSumPct.p50, $s.gpuMaxEnginePct.p50, $s.privateMB.p50, $s.diskReadMB.p50, $s.diskWriteMB.p50, @($first.runs | Where-Object { $_.exitedBeforeSettle }).Count, $first.rejected, $commit)
  }
}
exit 0

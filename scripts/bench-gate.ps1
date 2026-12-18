<#
  Short regression gate for the bench (about 2 minutes; scripts/bench.ps1 takes ~25 min).
  Launches godri.exe on 2 pages, 3 runs each, and measures: exe size, start to first window
  (MainWindowHandle), first paint done (GODRI_TRACE_STARTUP=1 trace from CreateProcess)
  and private memory. Fails (exit 1) if any value is more than -TolerancePct worse than
  bench-baseline.json (start and first paint also get -StartSlackMs of absolute slack: they
  are noisy).
  Re-baseline with -Update on an exe that already ran once: the first launch of a freshly
  linked exe is slower (antivirus scan) and would make the baseline too lax.

  Usage:
    scripts/bench-gate.ps1                 compare against bench-baseline.json
    scripts/bench-gate.ps1 -Update         measure and rewrite bench-baseline.json
    scripts/bench-gate.ps1 -SelfTest       check the comparison logic only (no launch)
  Exit codes: 0 ok, 1 regression, 2 could not measure.

  Safety: same as bench.ps1. Throw-away profile under -Scratch, window minimized without focus
  (stealth-run.ps1), only the run's own processes are measured and killed.
#>
param(
  [switch]$Update,
  [switch]$SelfTest,
  [int]$Runs = 3,
  [int]$Settle = 15,
  [double]$TolerancePct = 10,
  [double]$StartSlackMs = 75,
  [string]$Baseline = (Join-Path $PSScriptRoot '..\bench-baseline.json'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-gate'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe')
)

$ErrorActionPreference = 'Stop'
$stealth = Join-Path $env:USERPROFILE '.claude\scripts\stealth-run.ps1'
$pages = [ordered]@{ example = 'https://example.com/'; wikipedia = 'https://en.wikipedia.org/wiki/Web_browser' }

# Could not measure: throw, caught at the top level, which exits 2 (Write-Error under 'Stop' would end with exit 1 = regression).
function Stop-Measure([string]$msg) { throw "MEASURE: $msg" }

# Metrics where a bigger number is worse. name -> value, for the flat view of a measurement.
function ConvertTo-FlatMetrics($m) {
  $flat = [ordered]@{ exeMB = $m.exeMB }
  foreach ($p in $m.pages.Keys) {
    $flat["$p.startMs"] = $m.pages[$p].startMs
    $flat["$p.firstPaintMs"] = $m.pages[$p].firstPaintMs
    $flat["$p.privateMB"] = $m.pages[$p].privateMB
  }
  $flat
}

# Returns the list of metrics that got more than $tol percent worse than the baseline.
# Start and first-paint times vary by tens of ms between identical runs, so they also get an absolute slack.
function Compare-Metrics($current, $base, [double]$tol, [double]$startSlack = 0) {
  $failures = @()
  foreach ($k in $base.Keys) {
    if (-not $current.Contains($k)) { $failures += "${k}: missing in the current measurement"; continue }
    $limit = $base[$k] * (1 + $tol / 100)
    if ($k -like '*.startMs' -or $k -like '*.firstPaintMs') { $limit += $startSlack }
    if ($current[$k] -gt $limit) {
      $pct = [math]::Round(100 * ($current[$k] - $base[$k]) / $base[$k], 1)
      $failures += "${k}: $($current[$k]) vs baseline $($base[$k]) (+$pct%, limit $tol%)"
    }
  }
  $failures
}

function Get-Median([double[]]$v) {
  $s = @($v | Sort-Object)
  $s[[int][math]::Floor(($s.Count - 1) / 2)]
}

function Invoke-SelfTest {
  $base = [ordered]@{ exeMB = 100; 'a.startMs' = 1000; 'a.firstPaintMs' = 400; 'a.privateMB' = 300 }
  $ok = [ordered]@{ exeMB = 109.9; 'a.startMs' = 900; 'a.firstPaintMs' = 500; 'a.privateMB' = 330 }
  $bad = [ordered]@{ exeMB = 100; 'a.startMs' = 1200; 'a.firstPaintMs' = 450; 'a.privateMB' = 300 }
  $badPaint = [ordered]@{ exeMB = 100; 'a.startMs' = 1000; 'a.firstPaintMs' = 600; 'a.privateMB' = 300 }
  $gone = [ordered]@{ exeMB = 100; 'a.startMs' = 1000; 'a.firstPaintMs' = 400 }
  $checks = @(
    @{ Name = 'within tolerance passes'; Got = @(Compare-Metrics $ok $base 10 75).Count; Want = 0 },
    @{ Name = 'start beyond tolerance and slack fails'; Got = @(Compare-Metrics $bad $base 10 75).Count; Want = 1 },
    @{ Name = 'first paint beyond tolerance and slack fails'; Got = @(Compare-Metrics $badPaint $base 10 75).Count; Want = 1 },
    @{ Name = 'missing metric fails'; Got = @(Compare-Metrics $gone $base 10 75).Count; Want = 1 }
  )
  $failed = 0
  foreach ($c in $checks) {
    $pass = $c.Got -eq $c.Want
    if (-not $pass) { $failed++ }
    Write-Host ("{0,-6} {1}" -f $(if ($pass) { 'ok' } else { 'FAIL' }), $c.Name)
  }
  exit ([int]($failed -gt 0))
}

# Processes of this run: the launched root's descendants, plus anything whose command line has the scratch folder.
function Get-RunProcesses([int]$root, [string]$marker) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine)
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  $queue = [System.Collections.Generic.Queue[int]]::new()
  $queue.Enqueue($root)
  while ($queue.Count -gt 0) {
    $p = $queue.Dequeue()
    if (-not $ids.Add($p)) { continue }
    foreach ($c in $all) { if ($c.ParentProcessId -eq $p -and $c.ProcessId -ne $p) { $queue.Enqueue([int]$c.ProcessId) } }
  }
  foreach ($c in $all) { if ($c.CommandLine -and $c.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$c.ProcessId) } }
  $all | Where-Object { $ids.Contains([int]$_.ProcessId) }
}

function Get-PrivateMB([int]$root, [string]$marker) {
  $set = @(Get-RunProcesses $root $marker | ForEach-Object { [int]$_.ProcessId })
  $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $set -contains [int]$_.IDProcess }
  [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 0)
}

function Wait-FirstWindow([int]$root, [string]$marker, [datetime]$t0) {
  while (([DateTime]::UtcNow - $t0).TotalSeconds -lt 60) {
    $ids = @(Get-RunProcesses $root $marker | ForEach-Object { [int]$_.ProcessId })
    $win = Get-Process -Id $ids -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($win) { return [math]::Round(([DateTime]::UtcNow - $t0).TotalMilliseconds) }
    Start-Sleep -Milliseconds 40
  }
  $null
}

function Stop-Run([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $procs = @(Get-RunProcesses $root $marker)
    if ($procs.Count -eq 0) { return }
    foreach ($p in $procs) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 800
  }
}

# One launch on one page. Returns @{ startMs; firstPaintMs; privateMB } or $null if no window opened.
function Invoke-Run([string]$exe, [string]$name, [string]$url, [int]$n) {
  $dir = Join-Path $Scratch "$name-$n"
  if (Test-Path $dir) { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
  $data = Join-Path $dir 'appdata'
  New-Item -ItemType Directory -Force (Join-Path $data 'Godri') | Out-Null
  Set-Content -Path (Join-Path $data 'Godri\settings.json') -Value '{"enginePolicy":"auto","restoreSession":false}'
  $env = @{ APPDATA = $data; LOCALAPPDATA = $data; WEBVIEW2_USER_DATA_FOLDER = (Join-Path $dir 'wv2'); GODRI_TRACE_STARTUP = '1' }
  $saved = @{}
  foreach ($k in $env.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $env[$k]) }
  $t0 = [DateTime]::UtcNow
  try { $line = & $stealth -Path $exe -Args $url -Log (Join-Path $dir 'run.log') }
  finally { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }
  $root = [int](($line | Select-Object -Last 1) -replace '^pid=(\d+).*', '$1')
  try {
    $start = Wait-FirstWindow $root $dir $t0
    if ($null -eq $start) { return $null }
    Start-Sleep -Seconds $Settle
    $firstPaint = $null
    $log = Join-Path $dir 'run.log'
    if (Test-Path $log) {
      # Measure from CreateProcess (process start time), not from before `stealth-run.ps1`.
      $createdMs = ([DateTimeOffset]$t0).ToUnixTimeMilliseconds()
      try {
        $proc = Get-Process -Id $root -ErrorAction Stop
        if ($proc.StartTime) { $createdMs = ([DateTimeOffset]$proc.StartTime).ToUnixTimeMilliseconds() }
      } catch {}
      foreach ($traceLine in (Get-Content -Path $log -ErrorAction SilentlyContinue)) {
        if ($traceLine -match 'wall=(\d+)\s+first paint done') {
          $firstPaint = [math]::Round([int64]$matches[1] - $createdMs, 0)
          break
        }
      }
    }
    @{ startMs = $start; firstPaintMs = $firstPaint; privateMB = (Get-PrivateMB $root $dir) }
  } finally {
    Stop-Run $root $dir
    Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
  }
}

function Measure-Godri {
  if (-not (Test-Path $GodriExe)) { Stop-Measure "godri.exe not found: $GodriExe" }
  if (-not (Test-Path $stealth)) { Stop-Measure "stealth-run.ps1 not found: $stealth (needed to start the app minimized without focus)" }
  $exe = (Resolve-Path $GodriExe).Path
  New-Item -ItemType Directory -Force $Scratch | Out-Null
  $m = [ordered]@{ exeMB = [math]::Round((Get-Item $exe).Length / 1MB, 1); pages = [ordered]@{} }
  foreach ($page in $pages.Keys) {
    $rows = @(1..$Runs | ForEach-Object { Invoke-Run $exe $page $pages[$page] $_ })
    if ($rows | Where-Object { $null -eq $_ }) { Stop-Measure "no window within 60 s on '$page'" }
    if ($rows | Where-Object { $null -eq $_.firstPaintMs }) { Stop-Measure "no 'first paint done' trace on '$page' (GODRI_TRACE_STARTUP=1)" }
    $m.pages[$page] = [ordered]@{
      startMs      = Get-Median ($rows | ForEach-Object { $_.startMs })
      firstPaintMs = Get-Median ($rows | ForEach-Object { $_.firstPaintMs })
      privateMB    = Get-Median ($rows | ForEach-Object { $_.privateMB })
    }
    Write-Host ("   {0,-10} start={1}ms paint={2}ms private={3}MB (median of {4})" -f $page, $m.pages[$page].startMs, $m.pages[$page].firstPaintMs, $m.pages[$page].privateMB, $Runs)
  }
  $m
}

if ($SelfTest) { Invoke-SelfTest }

$measureError = $null
try { $measured = Measure-Godri }
catch { $measureError = $_.Exception.Message -replace '^MEASURE: ', '' }
finally { try { [IO.Directory]::Delete($Scratch) } catch { } }  # only removes the folder if it is empty
if ($measureError) { Write-Host "ERROR $measureError"; exit 2 }
$flat = ConvertTo-FlatMetrics $measured
Write-Host ("   exe={0}MB" -f $measured.exeMB)

if ($Update) {
  [ordered]@{
    measuredAt = (Get-Date -Format 'yyyy-MM-dd')
    runs       = $Runs
    settleSecs = $Settle
    metrics    = $flat
  } | ConvertTo-Json -Depth 4 | Set-Content $Baseline
  Write-Host "baseline written: $Baseline"
  exit 0
}

if (-not (Test-Path $Baseline)) { Write-Host "ERROR no baseline at $Baseline (run with -Update)"; exit 2 }
$baseJson = Get-Content $Baseline -Raw | ConvertFrom-Json
$base = [ordered]@{}
foreach ($p in $baseJson.metrics.PSObject.Properties) { $base[$p.Name] = [double]$p.Value }
$failures = @(Compare-Metrics $flat $base $TolerancePct $StartSlackMs)
if ($failures.Count -gt 0) {
  $failures | ForEach-Object { Write-Host "REGRESSION $_" }
  exit 1
}
Write-Host "gate ok (tolerance $TolerancePct%)"
exit 0

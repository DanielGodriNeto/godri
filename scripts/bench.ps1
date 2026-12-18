<#
  Benchmarks Godri against the browsers installed on this PC (nothing is downloaded).
  Per browser and page set it measures: cold start to first window, total private working
  set of all the browser's processes (1 tab per page, then 5 tabs at once), and CPU while idle.

  Safety:
   - Every browser gets a throw-away profile under -Scratch. Your real profiles are never used.
   - Windows start minimized without taking focus (stealth-run.ps1).
   - Only processes of the run's own process tree, or whose command line holds the run's scratch
     folder, are measured and killed. Your own browsers are never touched.
  Usage:  scripts/bench.ps1 [-Only godri-auto,chrome] [-Settle 20] [-IdleSecs 30] [-Out dir]
  Output: results.json, results.md and processes.csv (per-process breakdown of the 5-tab runs).
#>
param(
  [string[]]$Only = @(),
  [int]$Settle = 20,
  [int]$IdleSecs = 30,
  [string]$Out = (Join-Path $PSScriptRoot '..\bench-out'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-bench'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe')
)

$ErrorActionPreference = 'Stop'
$stealth = Join-Path $PSScriptRoot 'stealth-run.ps1'
$pages = [ordered]@{
  'example'   = 'https://example.com/'
  'wikipedia' = 'https://en.wikipedia.org/wiki/Web_browser'
  'github'    = 'https://github.com/servo/servo'
  'news'      = 'https://www.bbc.com/news'
}
$fifth = 'https://news.ycombinator.com/'
$fiveTabs = @($pages.Values) + $fifth

# ---------- browser definitions ----------
function Find-First([string[]]$paths) { $paths | Where-Object { Test-Path $_ } | Select-Object -First 1 }

function New-Browsers {
  $vivaldi = Find-First @("$env:LOCALAPPDATA\Vivaldi\Application\vivaldi.exe", "$env:ProgramFiles\Vivaldi\Application\vivaldi.exe")
  $chrome  = Find-First @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe")
  $edge    = Find-First @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")
  $firefox = Find-First @("$env:ProgramFiles\Mozilla Firefox\firefox.exe", "${env:ProgramFiles(x86)}\Mozilla Firefox\firefox.exe")
  $godri  = if (Test-Path $GodriExe) { (Resolve-Path $GodriExe).Path }
  $list = @(
    @{ Name = 'godri-auto';     Exe = $godri;  Kind = 'godri'; Policy = 'auto' },
    @{ Name = 'godri-chromium'; Exe = $godri;  Kind = 'godri'; Policy = 'chromium' },
    @{ Name = 'vivaldi';         Exe = $vivaldi; Kind = 'chromium' },
    @{ Name = 'chrome';          Exe = $chrome;  Kind = 'chromium' },
    @{ Name = 'edge';            Exe = $edge;    Kind = 'chromium' },
    @{ Name = 'firefox';         Exe = $firefox; Kind = 'firefox' }
  )
  $list | Where-Object { $_.Exe -and ($Only.Count -eq 0 -or $Only -contains $_.Name) }
}

# Prepares the profile folder and returns @{ Args; Env } for one launch.
function Initialize-Launch($b, [string[]]$urls, [string]$dir, [int]$port) {
  New-Item -ItemType Directory -Force $dir | Out-Null
  $q = '"' + $dir + '"'
  switch ($b.Kind) {
    'chromium' {
      $a = "--user-data-dir=$q --no-first-run --no-default-browser-check --disable-sync --remote-debugging-port=$port --remote-debugging-address=127.0.0.1 --new-window " + ($urls -join ' ')
      return @{ Args = $a; Env = @{} }
    }
    'firefox' {
      $prefs = @(
        'user_pref("browser.aboutwelcome.enabled", false);',
        'user_pref("browser.shell.checkDefaultBrowser", false);',
        'user_pref("browser.startup.homepage_override.mstone", "ignore");',
        'user_pref("browser.startup.page", 0);',
        'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
        'user_pref("browser.newtabpage.enabled", false);',
        'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);'
      )
      Set-Content -Path (Join-Path $dir 'user.js') -Value $prefs
      return @{ Args = "-no-remote -profile $q " + ($urls -join ' '); Env = @{} }
    }
    'godri' {
      $data = Join-Path $dir 'appdata'
      New-Item -ItemType Directory -Force (Join-Path $data 'Godri') | Out-Null
      Set-Content -Path (Join-Path $data 'Godri\settings.json') -Value ('{"enginePolicy":"' + $b.Policy + '","restoreSession":false}')
      $env = @{ APPDATA = $data; LOCALAPPDATA = $data; WEBVIEW2_USER_DATA_FOLDER = (Join-Path $dir 'wv2'); GODRI_DEVTOOLS_PORT = "$port" }
      return @{ Args = ($urls -join ' '); Env = $env }
    }
  }
}

# ---------- process tree and measuring ----------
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

function Get-PrivateMB($procs) {
  $set = @($procs | ForEach-Object { [int]$_.ProcessId })
  $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $set -contains [int]$_.IDProcess }
  $perf | ForEach-Object {
    [pscustomobject]@{ Pid = [int]$_.IDProcess; Name = $_.Name -replace '#\d+$', ''; PrivateMB = [math]::Round($_.WorkingSetPrivate / 1MB, 1) }
  }
}

function Get-ProcessType($proc) {
  if ($proc.CommandLine -match '--type=([\w-]+)') { return $Matches[1] }
  if ($proc.Name -match 'webview2') { return 'browser' }
  'main'
}

function Get-CpuSeconds([int[]]$ids) {
  $t = Get-Process -Id $ids -ErrorAction SilentlyContinue | ForEach-Object { $_.TotalProcessorTime.TotalSeconds }
  ($t | Measure-Object -Sum).Sum
}

function Wait-FirstWindow([int]$root, [string]$marker, [datetime]$t0) {
  while (((Get-Date) - $t0).TotalSeconds -lt 60) {
    $procs = Get-RunProcesses $root $marker
    $ids = @($procs | ForEach-Object { [int]$_.ProcessId })
    $win = Get-Process -Id $ids -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($win) { return [math]::Round(((Get-Date) - $t0).TotalMilliseconds) }
    Start-Sleep -Milliseconds 40
  }
  $null
}

# Page targets the run reports over its local debug port (not for Firefox): how many tabs really opened.
function Get-OpenPages([int]$port) {
  try {
    $t = Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 3
    @($t | Where-Object { $_.type -eq 'page' -and $_.url -notmatch '^(devtools|chrome|vivaldi|edge|chrome-extension)://' })
  } catch { @() }
}

function Stop-Run([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $procs = @(Get-RunProcesses $root $marker)
    if ($procs.Count -eq 0) { return }
    $procs | ForEach-Object { "$($_.ProcessId) $($_.Name)" } | Add-Content (Join-Path $Scratch 'kill.log')
    foreach ($p in $procs) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 800
  }
}

# ---------- one measured run ----------
function Invoke-Run($b, [string]$label, [string[]]$urls, [bool]$idle, [int]$port) {
  $dir = Join-Path $Scratch "$($b.Name)-$label"
  if (Test-Path $dir) { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
  $launch = Initialize-Launch $b $urls $dir $port
  $saved = @{}
  foreach ($k in $launch.Env.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $launch.Env[$k]) }
  $t0 = Get-Date
  try { $line = & $stealth -Path $b.Exe -Args $launch.Args -Log (Join-Path $dir 'run.log') }
  finally { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }
  $root = [int](($line | Select-Object -Last 1) -replace '^pid=(\d+).*', '$1')
  $res = [ordered]@{ browser = $b.Name; run = $label; tabsRequested = $urls.Count }
  try {
    $res.startMs = Wait-FirstWindow $root $dir $t0
    if ($null -eq $res.startMs) { $res.error = 'no window within 60 s'; return [pscustomobject]$res }
    Start-Sleep -Seconds $Settle
    $procs = @(Get-RunProcesses $root $dir)
    $mem = @(Get-PrivateMB $procs)
    $res.privateMB = [math]::Round(($mem | Measure-Object PrivateMB -Sum).Sum, 0)
    $res.processes = $procs.Count
    if ($b.Kind -ne 'firefox') {
      # Godri's own UI is one WebView2 page; Servo tabs are invisible to the debug port.
      $ui = if ($b.Kind -eq 'godri') { 1 } else { 0 }
      $res.tabsOpen = (Get-OpenPages $port).Count - $ui
    }
    if ($idle) { Add-IdleCpu $res $root $dir }
    $res.breakdown = @($mem | ForEach-Object { $m = $_; $p = $procs | Where-Object { [int]$_.ProcessId -eq $m.Pid }; [pscustomobject]@{ pid = $m.Pid; name = $m.Name; type = (Get-ProcessType $p); privateMB = $m.PrivateMB } })
  } finally { Stop-Run $root $dir }
  [pscustomobject]$res
}

function Add-IdleCpu($res, [int]$root, [string]$dir) {
  $ids = @(Get-RunProcesses $root $dir | ForEach-Object { [int]$_.ProcessId })
  $c0 = Get-CpuSeconds $ids; $w0 = Get-Date
  Start-Sleep -Seconds $IdleSecs
  $c1 = Get-CpuSeconds $ids
  $res.idleCpuPct = [math]::Round(100 * ($c1 - $c0) / ((Get-Date) - $w0).TotalSeconds, 1)
  $res.privateMBAfterIdle = [math]::Round((@(Get-PrivateMB (Get-RunProcesses $root $dir)) | Measure-Object PrivateMB -Sum).Sum, 0)
}

# ---------- main ----------
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
$port = 9400
foreach ($b in (New-Browsers)) {
  Write-Host "== $($b.Name)"
  $plan = @(
    @{ Label = 'example'; Urls = @($pages['example']); Idle = $true },
    @{ Label = 'wikipedia'; Urls = @($pages['wikipedia']); Idle = $false },
    @{ Label = 'github'; Urls = @($pages['github']); Idle = $false },
    @{ Label = 'news'; Urls = @($pages['news']); Idle = $false },
    @{ Label = '5tabs'; Urls = $fiveTabs; Idle = $true }
  )
  if ($b.Kind -eq 'godri' -and $b.Policy -eq 'auto') { $plan += @{ Label = 'blank'; Urls = @(); Idle = $true } }
  foreach ($r in $plan) {
    $port++
    $row = Invoke-Run $b $r.Label $r.Urls $r.Idle $port
    $results.Add($row)
    Write-Host ("   {0,-10} start={1}ms private={2}MB cpu={3}% tabs={4}" -f $r.Label, $row.startMs, $row.privateMB, $row.idleCpuPct, $row.tabsOpen)
  }
}

$results | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Out 'results.json')
$results | Where-Object { $_.run -eq '5tabs' } | ForEach-Object { $n = $_.browser; $_.breakdown | ForEach-Object { [pscustomobject]@{ browser = $n; pid = $_.pid; name = $_.name; type = $_.type; privateMB = $_.privateMB } } } |
  Export-Csv (Join-Path $Out 'processes.csv')

$md = @('| browser | run | start ms | private MB | procs | tabs open | idle CPU % |', '|---|---|---|---|---|---|---|')
foreach ($r in $results) { $md += "| $($r.browser) | $($r.run) | $($r.startMs) | $($r.privateMB) | $($r.processes) | $($r.tabsOpen) | $($r.idleCpuPct) |" }
$md += ''
$md += '| browser | start ms median | min | max |'
$md += '|---|---|---|---|'
foreach ($g in ($results | Where-Object { $_.startMs } | Group-Object browser)) {
  $v = @($g.Group.startMs | Sort-Object)
  $md += "| $($g.Name) | $($v[[int][math]::Floor(($v.Count - 1) / 2)]) | $($v[0]) | $($v[-1]) |"
}
$md | Set-Content (Join-Path $Out 'results.md')
Write-Host "done: $Out"

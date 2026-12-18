<#
  BG-17: burst launch/close cleanup. Launches N Godri instances (hidden desktop, isolated
  profile each), closes each gracefully through a native WM_CLOSE (window close path) after
  the first paint trace, counts leftover processes belonging to the profile and wall time.
  Usage: pwsh -NoProfile -File bench\measure-burst.ps1 -Exe <godri.exe> [-Count 8] [-Repeat 2] [-Out <dir>]
  Exit codes: 0 ok, 1 self-test failure, 2 could not measure.
#>
param(
  [string]$Exe = '',
  [int]$Count = 8,
  [int]$Repeat = 2,
  [string]$Name = 'integ',
  [string]$Out = '',
  [string]$Scratch = '',
  [switch]$SelfTest
)
$ErrorActionPreference = 'Stop'
if (-not ('BenchNative' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'BenchNative.cs') }
if (-not ('NativeDesktop' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'NativeDesktop.cs') }
if ($SelfTest) {
  $s = [BenchNative]::Snapshot($PID, @())
  $fail = 0
  if (-not ($s.Cycles -gt 0)) { Write-Host 'FAIL snapshot cycles'; $fail++ } else { Write-Host 'ok     snapshot cycles' }
  if (-not (Test-Path (Join-Path $PSScriptRoot 'measure-burst.ps1'))) { $fail++ } else { Write-Host 'ok     burst script' }
  exit ([int]($fail -gt 0))
}
if (-not $Exe -or -not (Test-Path $Exe)) { Write-Host 'ERROR exe not found'; exit 2 }
$Exe = (Resolve-Path $Exe).Path
$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
if (-not $Out) { $Out = Join-Path $env:TEMP ("godri-burst-" + $stamp) }
$Out = [IO.Path]::GetFullPath($Out)
if (-not $Scratch) { $Scratch = Join-Path $Out 'scratch' }
New-Item -ItemType Directory -Force $Out, $Scratch | Out-Null

$selfSet = [System.Collections.Generic.HashSet[int]]::new()
try {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
  $map = @{}; foreach ($p in $all) { $map[[int]$p.ProcessId] = [int]$p.ParentProcessId }
  $cur = $PID
  while ($cur -and $selfSet.Add($cur)) { if (-not $map.ContainsKey($cur)) { break }; $par = $map[$cur]; if (-not $par -or $par -eq $cur) { break }; $cur = $par }
} catch { [void]$selfSet.Add($PID) }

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
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 120
  }
  return @($ids | Where-Object { -not $selfSet.Contains($_) -and [BenchNative]::IsAlive($_) }).Count
}

$runs = @()
$t0 = Get-Date
for ($rep = 1; $rep -le $Repeat; $rep++) {
  $prof = Join-Path $Scratch "burst-$rep"
  if (Test-Path $prof) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  $app = Join-Path $prof 'appdata'; $local = Join-Path $prof 'localappdata'; $wv2 = Join-Path $prof 'wv2'; $dl = Join-Path $prof 'downloads'
  New-Item -ItemType Directory -Force (Join-Path $app 'Godri'), $local, $wv2, $dl | Out-Null
  $settings = [ordered]@{ enginePolicy = 'auto'; restoreSession = $false; adblock = 'off'; hibernateMinutes = 0; downloadDir = $dl; showStatusBar = $true; theme = 'dark'; density = 'comfortable'; defaultZoom = 1; searchSuggest = $false }
  $settings | ConvertTo-Json -Compress | Set-Content -Path (Join-Path $app 'Godri\settings.json') -Encoding utf8
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $entries = @()
  for ($i = 1; $i -le $Count; $i++) {
    $p = Join-Path $prof "inst-$i"
    New-Item -ItemType Directory -Force $p | Out-Null
    $eApp = Join-Path $p 'appdata'; $eLocal = Join-Path $p 'localappdata'; $eWv2 = Join-Path $p 'wv2'
    New-Item -ItemType Directory -Force (Join-Path $eApp 'Godri'), $eLocal, $eWv2 | Out-Null
    [IO.File]::WriteAllText((Join-Path $eApp 'Godri\settings.json'), ($settings | ConvertTo-Json -Compress), [Text.UTF8Encoding]::new($false))
    $saved = @{}
    $ov = @{ APPDATA = $eApp; LOCALAPPDATA = $eLocal; WEBVIEW2_USER_DATA_FOLDER = $eWv2; GODRI_TRACE_STARTUP = '1'; GODRI_WEBVIEW_UI = $null; GODRI_DEVTOOLS_PORT = $null; GODRI_NATIVE_UI = $null; GODRI_METRICS = $null; GODRI_METRICS_OUT = $null }
    foreach ($k in $ov.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); if ($null -eq $ov[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $ov[$k] } }
    $log = Join-Path $Out "rep$rep-inst$i.log"
    $hp = $null; $root = 0
    try {
      $hp = [HiddenProcess]::Start($Exe, '', $true, 0, $log)
      $root = [int]$hp.Pid
    } finally {
      foreach ($k in $saved.Keys) { if ($null -eq $saved[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue } else { Set-Item "Env:$k" $saved[$k] } }
    }
    try { (Get-Process -Id $root -ErrorAction Stop).PriorityClass = 'BelowNormal' } catch {}
    $entries += [pscustomobject]@{ hp = $hp; root = $root; desktop = $hp.DesktopName; profile = $eApp; started = (Get-Date); closed = $false; exitedMs = $null }
  }
  # Wait until every instance has painted (trace line) or 20 s, then close all at once.
  $wait = [Diagnostics.Stopwatch]::StartNew()
  while ($wait.Elapsed.TotalSeconds -lt 20) {
    $ready = 0
    for ($i = 1; $i -le $entries.Count; $i++) {
      $log = Join-Path $Out "rep$rep-inst$i.log"
      if ((Test-Path $log) -and (Select-String -Path $log -Pattern 'first paint done' -Quiet)) { $ready++ }
    }
    if ($ready -eq $entries.Count) { break }
    Start-Sleep -Milliseconds 80
  }
  $launchMs = $sw.Elapsed.TotalMilliseconds
  $closeSw = [Diagnostics.Stopwatch]::StartNew()
  foreach ($e in $entries) {
    [void][NativeDesktop]::Op([string[]]@('post_close', $e.desktop, [string]$e.root, '', '', '', '', '', ''))
  }
  $deadline = (Get-Date).AddSeconds(10)
  while ((Get-Date) -lt $deadline) {
    $alive = @($entries | Where-Object { [BenchNative]::IsAlive($_.root) })
    if ($alive.Count -eq 0) { break }
    Start-Sleep -Milliseconds 40
  }
  $exitedMs = $closeSw.Elapsed.TotalMilliseconds
  foreach ($e in $entries) { $e.closed = -not [BenchNative]::IsAlive($e.root) }
  Start-Sleep -Milliseconds 400
  $leftover = 0
  foreach ($e in $entries) {
    $remaining = Stop-OwnTree $e.root @() $e.profile
    $leftover += $remaining
    try { $e.hp.Dispose() } catch {}
  }
  $runs += [ordered]@{
    repetition = $rep
    count = $Count
    launchedReadyMs = [math]::Round($launchMs, 1)
    closeAllMs = [math]::Round($exitedMs, 1)
    gracefulExited = @($entries | Where-Object { $_.closed }).Count
    leftoverAfterClose = $leftover
    totalMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
  }
  Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue
}
$output = [ordered]@{
  schema = 1; timestamp = (Get-Date).ToString('o'); durationSec = [math]::Round(((Get-Date) - $t0).TotalSeconds, 1)
  binary = [ordered]@{ name = $Name; path = $Exe; sha256 = (Get-FileHash $Exe -Algorithm SHA256).Hash; sizeBytes = (Get-Item $Exe).Length }
  count = $Count; repetitions = $Repeat
  summary = [ordered]@{
    n = $Repeat
    launchedReadyMs = (($runs | ForEach-Object { $_.launchedReadyMs } | Sort-Object)[[int]($Repeat / 2)])
    closeAllMs = (($runs | ForEach-Object { $_.closeAllMs } | Sort-Object)[[int]($Repeat / 2)])
    gracefulExited = (($runs | ForEach-Object { $_.gracefulExited } | Sort-Object)[[int]($Repeat / 2)])
    leftoverAfterClose = (($runs | ForEach-Object { $_.leftoverAfterClose } | Sort-Object)[[int]($Repeat / 2)])
  }
  runs = $runs
}
$output | ConvertTo-Json -Depth 10 | Set-Content -Path (Join-Path $Out 'results.json') -Encoding utf8
Write-Host ("RESULT " + (Join-Path $Out 'results.json'))

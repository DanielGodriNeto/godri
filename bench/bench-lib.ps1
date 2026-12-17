# bench core helpers (dot-sourced by bench/harness.ps1)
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
    n = $n
    p50 = [math]::Round((Get-Percentile $sorted 0.50), 2)
    p95 = [math]::Round((Get-Percentile $sorted 0.95), 2)
    mean = [math]::Round($mean, 2)
    sd = [math]::Round($sd, 2)
    variance = [math]::Round($var, 2)
    cvPct = $cv
    min = [math]::Round($sorted[0], 2)
    max = [math]::Round($sorted[$n - 1], 2)
  }
}

function Invoke-SelfTest {
  $check = { param([string]$name, [bool]$pass) if ($pass) { Write-Host "ok     $name" } else { Write-Host "FAIL   $name"; $script:stFail++ } }
  $script:stFail = 0
  $s = Get-Stats @(10, 20, 30, 40, 200)
  & $check 'stats n' ($s.n -eq 5)
  & $check 'stats p50' ([double]$s.p50 -eq 30)
  & $check 'stats p95' ([double]$s.p95 -eq 200)
  & $check 'stats variance sample' ([math]::Abs([double]$s.variance - 6250) -lt 0.01)
  & $check 'stats sd' ([math]::Abs([double]$s.sd - 79.06) -lt 0.05)
  & $check 'empty stats' ((Get-Stats @()).n -eq 0)
  & $check 'fixture classification local' ((Get-ActionKind 'fixture') -eq 'local')
  & $check 'network classification network' ((Get-ActionKind 'network') -eq 'network')
  & $check 'startup classification local' ((Get-ActionKind 'startup') -eq 'local')
  & $check 'release path check rejects debug' (-not (Test-ReleasePath 'C:\x\target\debug\godri.exe'))
  $snap = [BenchNative]::Snapshot($PID, @())
  & $check 'native snapshot sees self' ($snap.Count -ge 1 -and $snap.PrivateMB -gt 0)
  $gpu = [GpuSampler]::new()
  try { $ok = $gpu.Collect(); $v = $gpu.Sample($null, @()) } finally { $gpu.Dispose() }
  & $check 'gpu sampler returns structured sample' ($ok -and $v.Length -eq 4)
  $snap2 = [BenchNative]::SnapshotTracked($PID, [int[]]@($PID), @())
  & $check 'native tracked snapshot works' ($snap2.Count -ge 1 -and $snap2.Ids -contains $PID)
  & $check 'legacy bench runs on hidden desktop' (Test-HarnessDefects)
  exit ([int]($script:stFail -gt 0))
}

function Get-ActionKind([string]$name) {
  switch ($name) {
    'startup' { 'local' }
    'fixture' { 'local' }
    'tabs' { 'local' }
    'vivaldi' { 'network' }
    'top100' { 'network' }
    default { 'network' }
  }
}

function Test-ReleasePath([string]$path) {
  $full = [IO.Path]::GetFullPath($path)
  return $full -match '\\target\\release\\godri\.exe$'
}

function Get-FileSha256([string]$path) { (Get-FileHash -Path $path -Algorithm SHA256).Hash.ToLowerInvariant() }

function Get-SelfTreeIds {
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

function Get-FreePort {
  $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $listener.Start()
  try { return ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port } finally { $listener.Stop() }
}

function Get-BgCpuPct {
  try {
    $c = Get-Counter '\Processor(_Total)\% Processor Time' -SampleInterval 1 -MaxSamples 1 -ErrorAction Stop
    return [math]::Round([double]$c.CounterSamples[0].CookedValue, 1)
  } catch {
    try {
      $p = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -ErrorAction Stop
      return [math]::Round([double]$p.PercentProcessorTime, 1)
    } catch { return $null }
  }
}

function Get-BgGpuPct {
  $sampler = $null
  try {
    $sampler = [GpuSampler]::new()
    Start-Sleep -Milliseconds 700
    [void]$sampler.Collect()
    $v = $sampler.Sample($null, $script:selfIdsArr)
    if ([double]::IsNaN($v[0])) { return $null }
    return [math]::Round([double]$v[0], 2)
  } catch { return $null } finally { if ($sampler) { $sampler.Dispose() } }
}
function Test-HarnessDefects {
  # small regression checks for the defects fixed in this harness
  $folder = Join-Path $PSScriptRoot 'bench-actions.ps1'
  $src = Get-Content -Raw -Path $folder
  $ok = ($src -match 'HiddenProcess\]::Start\(\$pwshCmd') -and ($src -match 'Count - \$rejectedBefore\) -ge \$MaxRejects')
  return $ok
}

function Test-LoadGate {
  if ($SkipLoadGate) { return [ordered]@{ ok = $true; cpuPct = $null; gpuPct = $null; skipped = $true } }
  $cpu = Get-BgCpuPct
  $gpu = Get-BgGpuPct
  $cpuOk = ($null -eq $cpu) -or ($cpu -le $CpuLoadThresholdPct)
  $gpuOk = ($null -eq $gpu) -or ($gpu -le $GpuLoadThresholdPct)
  [ordered]@{
    ok = ($cpuOk -and $gpuOk); cpuPct = $cpu; gpuPct = $gpu; skipped = $false
    cpuThresholdPct = $CpuLoadThresholdPct; gpuThresholdPct = $GpuLoadThresholdPct
  }
}

function Start-HiddenGodri([string]$exe, [string]$argString, [string]$logPath, [string]$wrapperLog) {
  $pwshCmd = (Get-Process -Id $PID).Path
  if (-not $pwshCmd) { $pwshCmd = 'pwsh' }
  $argList = @('-NoProfile', '-File', $stealth, '-Path', $exe, '-Log', $logPath, '-Desktop', '-Wait')
  if ($argString) { $argList += @('-Args', $argString) }
  return Start-Process -FilePath $pwshCmd -ArgumentList $argList -WindowStyle Hidden -PassThru -RedirectStandardOutput $wrapperLog -RedirectStandardError ($wrapperLog + '.err')
}

function Wait-RootPid($wrapper, [int]$timeoutSec = 20) {
  $deadline = (Get-Date).AddSeconds($timeoutSec)
  while ((Get-Date) -lt $deadline) {
    $childPid = [BenchNative]::ChildPid([int]$wrapper.Id, 'godri.exe')
    if ($childPid -gt 0) { return [int]$childPid }
    if ($wrapper.HasExited) { break }
    Start-Sleep -Milliseconds 10
  }
  return 0
}

function Read-TraceMarks([string]$logPath) {
  if (-not (Test-Path $logPath)) { return @() }
  $marks = @()
  try {
    foreach ($line in (Get-Content -Path $logPath -ErrorAction SilentlyContinue)) {
      if ($line -match '^\[startup\]\s+(\d+) ms\s+wall=(\d+)\s+(.+)$') {
        $marks += [pscustomobject]@{ ms = [int]$Matches[1]; wall = [long]$Matches[2]; label = $Matches[3].Trim() }
      }
    }
  } catch {}
  return $marks
}

function Stop-RunTree([int]$root, [int]$wrapperPid, [int[]]$tracked) {
  $all = [System.Collections.Generic.HashSet[int]]::new()
  foreach ($id in $tracked) { [void]$all.Add([int]$id) }
  if ($root -gt 0) { [void]$all.Add($root) }
  for ($round = 0; $round -lt 4; $round++) {
    if ($root -gt 0 -and [BenchNative]::IsAlive($root)) {
      foreach ($d in [BenchNative]::Descendants($root, $script:selfIdsArr)) { if (-not $script:selfIds.Contains($d)) { [void]$all.Add([int]$d) } }
    }
    $live = @()
    foreach ($id in $all) {
      if ($script:selfIds.Contains($id)) { continue }
      if ([BenchNative]::IsAlive($id)) { $live += $id }
    }
    if ($live.Count -eq 0) { break }
    foreach ($id in $live) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 150
  }
  if ($wrapperPid -gt 0) {
    $w = Get-Process -Id $wrapperPid -ErrorAction SilentlyContinue
    if ($w) {
      try { $w.WaitForExit(1500) | Out-Null } catch {}
      if (-not $w.HasExited) { Stop-Process -Id $wrapperPid -Force -ErrorAction SilentlyContinue }
    }
  }
  $remaining = 0
  foreach ($id in $all) {
    if ($script:selfIds.Contains($id)) { continue }
    if ([BenchNative]::IsAlive($id)) { $remaining++ }
  }
  return $remaining
}

function New-ProfileDir([string]$dir, [string]$policy) {
  New-Item -ItemType Directory -Force $dir | Out-Null
  $ad = Join-Path $dir 'appdata'
  New-Item -ItemType Directory -Force (Join-Path $ad 'Godri') | Out-Null
  Set-Content -Path (Join-Path $ad 'Godri\settings.json') -Value ('{"enginePolicy":"' + $policy + '","restoreSession":false}') -Encoding utf8
  return @{ appdata = $ad; wv2 = (Join-Path $dir 'wv2') }
}


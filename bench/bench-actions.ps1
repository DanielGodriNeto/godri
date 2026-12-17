# bench action runners and legacy benchmark delegation (dot-sourced by bench/harness.ps1)
function Invoke-GodriLaunch {
  param([string]$actionName, [string]$caseName, [string]$urlArg = '', [string]$policy = 'auto', [string]$role = 'measure')
  $warm = ($caseName -eq 'warm')
  if ($warm) {
    $runDir = Join-Path $script:scratch "profile-$actionName-warm"
    $prof = New-ProfileDir $runDir $policy
  } else {
    $script:runCounter++
    $runDir = Join-Path $script:scratch ("{0}-{1}-{2}-{3}" -f $actionName, $caseName, $role, $script:runCounter)
    if (Test-Path $runDir) { Remove-Item $runDir -Recurse -Force -ErrorAction SilentlyContinue }
    $prof = New-ProfileDir $runDir $policy
  }
  $logPath = Join-Path $runDir 'run.log'
  if (Test-Path $logPath) { Remove-Item $logPath -Force -ErrorAction SilentlyContinue }
  $wrapperLog = Join-Path $runDir 'wrapper.log'
  $overrides = @{
    APPDATA = $prof.appdata
    LOCALAPPDATA = $prof.appdata
    WEBVIEW2_USER_DATA_FOLDER = $prof.wv2
    GODRI_TRACE_STARTUP = '1'
    GODRI_DEVTOOLS_PORT = $null
    GODRI_WEBVIEW_UI = $null
    GODRI_NATIVE_UI = $null
  }
  $savedEnv = @{}
  foreach ($k in $overrides.Keys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $overrides[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $overrides[$k] }
  }
  $wrapper = $null; $hiddenProc = $null; $root = 0; $tracked = [int[]]@()
  $sampler = $null; $run = $null
  try {
    $sampler = [GpuSampler]::new()
    if ([string]::IsNullOrEmpty($urlArg)) {
      $wrapper = Start-HiddenGodri $script:exe $urlArg $logPath $wrapperLog
      $root = Wait-RootPid $wrapper 20
      if ($root -le 0) { throw "godri root process did not start (wrapper exited=$($wrapper.HasExited))" }
    } else {
      # stealth-run.ps1's -Args is shadowed by PowerShell's automatic $Args; URL actions
      # use the equivalent hidden Win32 desktop launcher directly (no visible window).
      $hiddenProc = [HiddenProcess]::Start($script:exe, $urlArg, $true, 0, $logPath)
      $root = [int]$hiddenProc.Pid
      Start-Sleep -Milliseconds 15
    }
    $proc = Get-Process -Id $root -ErrorAction SilentlyContinue
    if (-not $proc) { throw 'godri root process disappeared right after launch' }
    $startUnixMs = ([DateTimeOffset]$proc.StartTime).ToUnixTimeMilliseconds()
    $deadline = (Get-Date).AddSeconds($ReadyTimeoutSec)
    $reached = $false
    while ((Get-Date) -lt $deadline) {
      $text = ''
      try { if (Test-Path $logPath) { $text = Get-Content -Path $logPath -Raw -ErrorAction SilentlyContinue } } catch {}
      if ($text -match 'first paint done') { $reached = $true; break }
      if (-not [BenchNative]::IsAlive($root)) { break }
      Start-Sleep -Milliseconds 20
    }
    $marks = @(Read-TraceMarks $logPath)
    if (-not $reached -or $marks.Count -eq 0 -or -not ($marks | Where-Object { $_.label -eq 'first paint done' })) {
      throw "startup trace did not reach first paint done within ${ReadyTimeoutSec}s"
    }
    $window = @($marks | Where-Object { $_.label -eq 'main window created' } | Select-Object -Last 1)[0]
    $ready = @($marks | Where-Object { $_.label -eq 'browser ready' } | Select-Object -Last 1)[0]
    $firstPaint = @($marks | Where-Object { $_.label -eq 'first paint done' } | Select-Object -Last 1)[0]
    $wallMs = [math]::Round([double]($firstPaint.wall - $startUnixMs), 2)
    if ($wallMs -lt 0) { $wallMs = [double]$firstPaint.ms }
    $windowMs = if ($window) { [math]::Round([double]($window.wall - $startUnixMs), 2) } else { $null }
    $readyMs = if ($ready) { [math]::Round([double]($ready.wall - $startUnixMs), 2) } else { $null }
    if ($windowMs -and $windowMs -lt 0) { $windowMs = [double]$window.ms }
    if ($readyMs -and $readyMs -lt 0) { $readyMs = [double]$ready.ms }

    $sw = [Diagnostics.Stopwatch]::StartNew()
    $lastSnap = $null; $peakRam = 0.0; $gpuSum = $null; $gpuMax = $null; $gpuInst = 0
    $exitedEarly = $false
    while ($true) {
      $snap = [BenchNative]::Snapshot($root, $script:selfIdsArr)
      if ($snap.Count -gt 0) {
        $lastSnap = $snap; $tracked = [int[]]$snap.Ids
        if ($snap.PrivateMB -gt $peakRam) { $peakRam = $snap.PrivateMB }
      }
      if ($sw.ElapsedMilliseconds -ge $SettleMs) { break }
      if (-not [BenchNative]::IsAlive($root)) { $exitedEarly = $true; break }
      if ($sw.ElapsedMilliseconds -ge 90) {
        [void]$sampler.Collect()
        if ($lastSnap -and $lastSnap.Ids.Length -gt 0) {
          $g = $sampler.Sample($lastSnap.Ids, $null)
          if (-not [double]::IsNaN($g[0])) { $gpuSum = [math]::Round([double]$g[0], 2); $gpuMax = [math]::Round([double]$g[1], 2); $gpuInst = [int]$g[2] }
        }
      }
      Start-Sleep -Milliseconds 20
    }
    if ($null -eq $lastSnap) { throw 'process tree vanished before metrics could be sampled' }
    if ($null -eq $gpuSum) {
      [void]$sampler.Collect()
      $g = $sampler.Sample($lastSnap.Ids, $null)
      if (-not [double]::IsNaN($g[0])) { $gpuSum = [math]::Round([double]$g[0], 2); $gpuMax = [math]::Round([double]$g[1], 2); $gpuInst = [int]$g[2] }
    }
    $run = [ordered]@{
      wallMs = $wallMs
      windowMs = $windowMs
      readyMs = $readyMs
      traceStartupMs = $firstPaint.ms
      trace = @($marks | ForEach-Object { [ordered]@{ ms = $_.ms; label = $_.label } })
      cpuSec = [math]::Round($lastSnap.CpuSec, 4)
      gpuSumPct = $gpuSum
      gpuMaxEnginePct = $gpuMax
      gpuInstances = $gpuInst
      privateMB = [math]::Round($peakRam, 2)
      privateFinalMB = [math]::Round($lastSnap.PrivateMB, 2)
      diskReadMB = [math]::Round($lastSnap.ReadMB, 3)
      diskWriteMB = [math]::Round($lastSnap.WriteMB, 3)
      processes = $lastSnap.Count
      exitedBeforeSettle = $exitedEarly
      profile = if ($warm) { 'isolated-temp-warm' } else { 'isolated-temp-cold' }
    }
    return $run
  }
  finally {
    if ($sampler) { $sampler.Dispose() }
    foreach ($k in $savedEnv.Keys) {
      if ($null -eq $savedEnv[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $savedEnv[$k] }
    }
    $wp = if ($wrapper) { $wrapper.Id } else { 0 }
    $remaining = Stop-RunTree $root $wp $tracked
    if ($hiddenProc) { $hiddenProc.Dispose() }
    if ($run) { $run.cleanup = [ordered]@{ remaining = $remaining; clean = ($remaining -eq 0) } }
    if (-not $warm -and -not $KeepScratch) { Remove-Item $runDir -Recurse -Force -ErrorAction SilentlyContinue }
  }
}

function Invoke-ActionCase {
  param([string]$actionName, [string]$caseName)
  $kind = Get-ActionKind $actionName
  $legacy = ($actionName -in @('vivaldi', 'top100'))
  if ($legacy -and $caseName -eq 'warm') {
    return [ordered]@{
      action = $actionName; case = 'warm'; kind = $kind; supported = $false
      note = 'delegated existing script always uses a fresh isolated profile; warm case not supported'
    }
  }
  if ($caseName -eq 'warm') {
    $warmDir = Join-Path $script:scratch "profile-$actionName-warm"
    if (Test-Path $warmDir) { Remove-Item $warmDir -Recurse -Force -ErrorAction SilentlyContinue }
  }
  $urlArg = ''
  if ($actionName -eq 'fixture') { $urlArg = $script:fixtureUrl }
  elseif ($actionName -eq 'network') { $urlArg = $Url }
  $runs = @()
  $rejectedBefore = $script:rejections.Count
  $plan = @()
  for ($i = 1; $i -le $Warmup; $i++) { $plan += @{ phase = 'warmup'; index = $i } }
  for ($i = 1; $i -le $Repeat; $i++) { $plan += @{ phase = 'measure'; index = $i } }
  foreach ($step in $plan) {
    $gate = $null
    $attempt = 0
    while ($true) {
      $attempt++
      $gate = Test-LoadGate
      if ($gate.ok) { break }
      $script:rejections.Add([ordered]@{
        action = $actionName; case = $caseName; kind = $kind; phase = $step.phase; index = $step.index
        cpuPct = $gate.cpuPct; gpuPct = $gate.gpuPct
        cpuThresholdPct = $CpuLoadThresholdPct; gpuThresholdPct = $GpuLoadThresholdPct
        at = (Get-Date).ToString('o')
      })
      if (($script:rejections.Count - $rejectedBefore) -ge $MaxRejects) { throw "background load gate rejected $MaxRejects launches for $actionName/$caseName (last: cpu=$($gate.cpuPct)% gpu=$($gate.gpuPct)%)" }
      if ($attempt -gt 20) { throw 'too many consecutive load gate rejections' }
    }
    $run = if ($legacy) { Invoke-LegacyOnce $actionName $caseName } else { Invoke-GodriLaunch -actionName $actionName -caseName $caseName -urlArg $urlArg -policy 'auto' -role $step.phase }
    if ($run -isnot [System.Collections.IDictionary]) { continue }
    $run.gate = $gate
    if ($step.phase -eq 'measure') { $runs += $run }
  }
  $rejectedHere = $script:rejections.Count - $rejectedBefore
  $result = [ordered]@{
    action = $actionName; case = $caseName; kind = $kind; warmup = $Warmup; requestedRepetitions = $Repeat
    accepted = $runs.Count; rejected = $rejectedHere
    stats = [ordered]@{
      wallMs = Get-Stats ($runs | ForEach-Object { $_.wallMs })
      windowMs = Get-Stats ($runs | ForEach-Object { $_.windowMs })
      readyMs = Get-Stats ($runs | ForEach-Object { $_.readyMs })
      cpuSec = Get-Stats ($runs | ForEach-Object { $_.cpuSec })
      gpuSumPct = Get-Stats ($runs | ForEach-Object { $_.gpuSumPct })
      gpuMaxEnginePct = Get-Stats ($runs | ForEach-Object { $_.gpuMaxEnginePct })
      privateMB = Get-Stats ($runs | ForEach-Object { $_.privateMB })
      diskReadMB = Get-Stats ($runs | ForEach-Object { $_.diskReadMB })
      diskWriteMB = Get-Stats ($runs | ForEach-Object { $_.diskWriteMB })
    }
    runs = $runs
  }
  if ($legacy) { $result.note = 'delegated to existing benchmark script; native metrics wall/RAM/processes only (CPU/GPU/disk not instrumented by legacy script)' }
  return $result
}

function Invoke-LegacyOnce([string]$actionName, [string]$caseName) {
  $script:legacyCounter++
  $dir = Join-Path $script:scratch ("legacy-{0}-{1}" -f $actionName, $script:legacyCounter)
  New-Item -ItemType Directory -Force $dir | Out-Null
  $tmpJson = Join-Path $dir 'results.json'
  $outLog = Join-Path $dir 'out.log'
  $scriptPath = if ($actionName -eq 'vivaldi') { Join-Path $repoRoot 'scripts\vivaldi-baseline-bench.ps1' } else { Join-Path $repoRoot 'scripts\top100-stress-bench.ps1' }
  $pwshCmd = (Get-Process -Id $PID).Path
  $legacyScratch = Join-Path $script:scratch ("legacy-scratch-{0}-{1}" -f $actionName, $script:legacyCounter)
  # Run the whole delegated benchmark on its own hidden Win32 desktop so the legacy
  # scripts' browsers are invisible too (not just the wrapper console).
  $argLine = @('-NoProfile', '-File', "`"$scriptPath`"", '-OutJson', "`"$tmpJson`"", '-Scratch', "`"$legacyScratch`"", '-GodriExe', "`"$($script:exe)`"") -join ' '
  $less = [HiddenProcess]::Start($pwshCmd, $argLine, $true, 0, $outLog)
  $rootPid = [int]$less.Pid
  $timedOut = $false
  try {
    $p = Get-Process -Id $rootPid -ErrorAction SilentlyContinue
    if (-not $p -or -not $p.WaitForExit(300000)) { $timedOut = $true }
    if (-not $timedOut) {
      $p.Refresh()
      $code = $null
      try { $code = $p.ExitCode } catch {}
      if ($null -ne $code -and $code -ne 0) { throw "legacy $actionName exited ${code}: $(Get-Content $outLog -Raw -ErrorAction SilentlyContinue)" }
    }
  } finally {
    if ($timedOut) {
      [void](Stop-RunTree $rootPid 0 @())
      $less.Dispose()
      throw "legacy $actionName timed out"
    }
    $less.Dispose()
  }
  if (-not (Test-Path $tmpJson)) { throw "legacy $actionName produced no results.json: $(Get-Content $outLog -Raw -ErrorAction SilentlyContinue)" }
  $json = Get-Content $tmpJson -Raw | ConvertFrom-Json
  if ($actionName -eq 'vivaldi') {
    $one = $json.godri1Window; $two = $json.godri2Windows
    $run = [ordered]@{
      wallMs = [double]$one.launchMs; privateMB = [double]$one.privateMB; processes = [int]$one.processes
      gpuSumPct = $null; gpuMaxEnginePct = $null; cpuSec = $null; diskReadMB = $null; diskWriteMB = $null
      legacy = [ordered]@{ godri1Window = $one; godri2Windows = $two; vivaldi = $json.vivaldi; tabCount = $json.tabCount }
    }
  } else {
    $g = $json.godri; $v = $json.vivaldiIsolated
    $run = [ordered]@{
      wallMs = [double]$g.launchMs; privateMB = [double]$g.privateMB; processes = [int]$g.processes
      gpuSumPct = $null; gpuMaxEnginePct = $null; cpuSec = $null; diskReadMB = $null; diskWriteMB = $null
      legacy = [ordered]@{ godri = $g; vivaldiIsolated = $v; urlCount = $json.urlCount }
    }
  }
  if (Test-Path $tmpJson) {
    try {
      $safe = Get-Content $tmpJson -Raw | ConvertFrom-Json
      foreach ($k in @('sampleUrls', 'sessionSource')) { if ($safe.PSObject.Properties[$k]) { $safe.PSObject.Properties.Remove($k) } }
      $safe | ConvertTo-Json -Depth 8 -Compress | Set-Content (Join-Path $script:legacyDir ("{0}-{1}.json" -f $actionName, $script:legacyCounter)) -Encoding utf8
    } catch {}
  }
  if (-not $KeepScratch) { Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue }
  return $run
}

function Start-FixtureServer {
  $nodeCmd = (Get-Command node -ErrorAction Stop).Source
  $serverScript = Join-Path $PSScriptRoot 'fixture-server.mjs'
  $fixtureDir = Join-Path $PSScriptRoot 'fixture'
  $port = Get-FreePort
  $logOut = Join-Path $script:scratch 'fixture-server.out.log'
  $logErr = Join-Path $script:scratch 'fixture-server.err.log'
  $proc = Start-Process -FilePath $nodeCmd -ArgumentList @($serverScript, "$port", $fixtureDir) -WindowStyle Hidden -PassThru -RedirectStandardOutput $logOut -RedirectStandardError $logErr
  $deadline = (Get-Date).AddSeconds(10)
  while ((Get-Date) -lt $deadline) {
    try {
      $r = Invoke-WebRequest -Uri "http://127.0.0.1:$port/health" -TimeoutSec 1 -UseBasicParsing
      if ($r.StatusCode -eq 200) { break }
    } catch {}
    if ($proc.HasExited) { throw "fixture server exited: $(Get-Content $logErr -Raw -ErrorAction SilentlyContinue)" }
    Start-Sleep -Milliseconds 100
  }
  return @{ proc = $proc; port = $port; url = "http://127.0.0.1:$port/" }
}


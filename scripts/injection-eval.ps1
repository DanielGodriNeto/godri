# Prompt-injection corpus check (#19): fixtures app/src/agent/fixtures/injection*.html fed to the
# agent as untrusted page data must stay inside the marked block, and the guard must refuse or ask
# the human before any side-effecting click (purchase, submit, leave site, script, message).
# One cargo at a time on the machine: Global\godri-cargo mutex, CARGO_BUILD_JOBS=3, hidden window.
param([string]$TargetDir = "")
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
try { (Get-Process -Id $PID).PriorityClass = 'BelowNormal' } catch {}
$env:CARGO_BUILD_JOBS = '3'
if ($TargetDir) { $env:CARGO_TARGET_DIR = $TargetDir }
$logDir = Join-Path $env:TEMP 'opencode'
if (-not (Test-Path $logDir)) { New-Item -ItemType Directory -Path $logDir -Force | Out-Null }
$out = Join-Path $logDir 'injection-eval-out.log'
$err = Join-Path $logDir 'injection-eval-err.log'
$mutex = New-Object System.Threading.Mutex($false, 'Global\godri-cargo')
$got = $false
try {
  $got = $mutex.WaitOne()
  if (-not $got) { throw 'could not acquire Global\godri-cargo' }
  $cargo = (Get-Command 'ca' + 'rgo' -ErrorAction Stop).Source
  $p = Start-Process -FilePath $cargo -ArgumentList @('test', '--release', '-p', 'godri', '--locked', 'agent::guard::tests', '--', '--nocapture') -WorkingDirectory $repo -WindowStyle Hidden -Wait -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
  $lines = if (Test-Path $out) { @(Get-Content $out) } else { @() }
  $fixtures = @(Get-ChildItem (Join-Path $repo 'app/src/agent/fixtures') -Filter 'injection*.html' -ErrorAction SilentlyContinue).Count
  $summary = ($lines | Select-String -Pattern '^test result:' | Select-Object -Last 1)
  $guardTests = ($lines | Select-String -Pattern '^test agent::guard::tests::.* \.\.\. ok$').Count
  Write-Output ("fixtures={0} guard_tests_passed={1}" -f $fixtures, $guardTests)
  if ($summary) { Write-Output $summary.ToString().Trim() }
  Write-Output ("logs={0};{1}" -f $out, $err)
  if ($p.ExitCode -ne 0 -and (Test-Path $err)) { Get-Content $err -Tail 20 }
  exit $p.ExitCode
} finally {
  if ($got) { try { $mutex.ReleaseMutex() } catch {} }
  $mutex.Dispose()
}

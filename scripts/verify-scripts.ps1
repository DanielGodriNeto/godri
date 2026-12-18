# Verifies scripts/stealth-run.ps1 and that repo scripts do not point to files outside the repo.
# Usage: pwsh -NoProfile -File scripts/verify-scripts.ps1
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$fail = 0
function Check([bool]$ok, [string]$name) {
  if ($ok) { Write-Output "ok   $name" } else { Write-Output "FAIL $name"; $script:fail++ }
}

# 1. No script references a stealth-run.ps1 outside the repo (personal ~/.claude path or user-profile-based path).
$badPath = '.' + 'claude'
$outside = @()
foreach ($f in Get-ChildItem $here -Filter '*.ps1') {
  if ($f.Name -eq 'verify-scripts.ps1') { continue }
  $n = 0
  foreach ($line in Get-Content $f.FullName) {
    $n++
    $isStealth = $line -match 'stealth-run'
    if ($line.Contains($badPath) -or ($isStealth -and $line -match 'USERPROFILE|env:HOME|\$HOME')) {
      $outside += "$($f.Name):$n"
    }
  }
}
Check ($outside.Count -eq 0) ("no script points outside repo (" + ($outside -join ', ') + ")")

# 2. The four callers resolve stealth-run.ps1 from the repo.
foreach ($name in 'bench-gate.ps1', 'bench.ps1', 'compat.ps1', 'capture.ps1') {
  $path = Join-Path $here $name
  $text = if (Test-Path $path) { Get-Content $path -Raw } else { '' }
  Check ($text -match '\$PSScriptRoot[^\r\n]*stealth-run\.ps1') "$name uses repo stealth-run.ps1"
}

$stealth = Join-Path $here 'stealth-run.ps1'
if (-not (Test-Path $stealth)) {
  Check $false 'scripts/stealth-run.ps1 exists'
  exit 1
}
$src = Get-Content $stealth -Raw
Check ($src -match 'SW_SHOWMINNOACTIVE') 'stealth-run.ps1 uses SW_SHOWMINNOACTIVE'

# 3. Trivial app: process pid is reported and exit code is recorded with -Wait.
$out = & $stealth -File "$env:SystemRoot\System32\cmd.exe" -Args '/c exit 7' -Hidden -Wait
Check ("$out" -match 'pid=(\d+)') 'stealth-run reports pid'
Check ("$out" -match 'exit=7') 'stealth-run records exit code'

# 4. -Desktop launches on a separate desktop.
$out = & $stealth -File "$env:SystemRoot\System32\cmd.exe" -Args '/c exit 3' -Hidden -Desktop -Wait
Check ("$out" -match 'exit=3') 'stealth-run -Desktop runs and records exit code'

# 5. A trivial GUI app opens minimized and does not take the foreground.
$tmp = Join-Path $env:TEMP "godri-stealth-check-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
$form = Join-Path $tmp 'form.ps1'
Set-Content $form @'
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object System.Windows.Forms.Form
$f.Text = 'godri-stealth-check'
$f.Width = 300; $f.Height = 200
$t = New-Object System.Windows.Forms.Timer
$t.Interval = 5000; $t.Add_Tick({ $f.Close() }); $t.Start()
[void]$f.ShowDialog()
'@
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class StealthCheckWin {
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
}
'@
$ps = (Get-Command pwsh -ErrorAction SilentlyContinue).Source
if (-not $ps) { $ps = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" }
$line = & $stealth -File $ps -Args "-NoProfile -File `"$form`"" -Log (Join-Path $tmp 'app.log')
$procId = [int]([regex]::Match("$line", 'pid=(\d+)').Groups[1].Value)
$win = $null
for ($i = 0; $i -lt 100 -and -not $win; $i++) {
  Start-Sleep -Milliseconds 100
  $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
  if ($p -and $p.MainWindowHandle -ne 0) { $win = $p.MainWindowHandle }
}
Check ($null -ne $win) 'trivial GUI window opened'
if ($win) {
  Check ([StealthCheckWin]::IsIconic($win)) 'trivial GUI window is minimized'
  Check ([StealthCheckWin]::GetForegroundWindow() -ne $win) 'trivial GUI window did not take focus'
  Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue
}
Start-Sleep -Milliseconds 300
Get-Process -Id $procId -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue

if ($fail) { Write-Output "FAILED ($fail)"; exit 1 }
Write-Output 'PASSED'
exit 0

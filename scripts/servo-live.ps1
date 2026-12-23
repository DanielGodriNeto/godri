#Requires -Version 7.0
<#
Live regression check for the Servo engine: launches a built godri.exe with the
Servo engine forced, loads each URL in a fresh isolated profile, and fails if the
process dies or if the Servo engine is not proven to have drawn the page.

Proof of the engine: the app writes a framebuffer snapshot (GODRI_SNAPSHOT) from
the Servo view only. The check passes a run only when that snapshot exists and
shows more than one colour.

Usage:
  pwsh -NoProfile -File scripts/servo-live.ps1 -Exe <godri.exe> -Urls <url>[,<url>...] [-WaitSec 60]
      [-LauncherScript <stealth-run.ps1>] [-OutDir <dir>]

Without -LauncherScript the app starts in a hidden window on the current desktop.
With -LauncherScript the app is started through that script (for example a
hidden-desktop launcher); its arguments are: -Path <exe> -Args <url> -Log <file>.

Exit code: 0 when every URL passes, 1 when any run fails, 2 on a usage error.
Only the process started by this script is stopped.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string[]]$Urls,
    [int]$WaitSec = 60,
    [string]$LauncherScript = '',
    [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
if ($Urls.Count -eq 1 -and $Urls[0].Contains(',')) { $Urls = $Urls[0].Split(',') }
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { [Console]::Error.WriteLine("servo-live: exe not found: $Exe"); exit 2 }
if ($LauncherScript -and -not (Test-Path -LiteralPath $LauncherScript -PathType Leaf)) { [Console]::Error.WriteLine("servo-live: launcher not found: $LauncherScript"); exit 2 }
$exeFull = (Resolve-Path -LiteralPath $Exe).Path

if (-not $OutDir) { $OutDir = Join-Path ([IO.Path]::GetTempPath()) ('godri-servo-live-' + [guid]::NewGuid().ToString('N').Substring(0, 8)) }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Get-SnapshotColours([string]$path) {
    # Counts distinct colours in a binary PPM (P6) by sampling pixels.
    $bytes = [IO.File]::ReadAllBytes($path)
    $head = [Text.Encoding]::ASCII.GetString($bytes, 0, [Math]::Min(64, $bytes.Length))
    $m = [regex]::Match($head, '^P6\s+(\d+)\s+(\d+)\s+(\d+)\s')
    if (-not $m.Success) { return 0 }
    $w = [int]$m.Groups[1].Value; $h = [int]$m.Groups[2].Value
    $start = $m.Length
    $pixels = $w * $h
    $step = [Math]::Max(1, [int]($pixels / 20000))
    $set = [Collections.Generic.HashSet[int]]::new()
    for ($i = 0; $i -lt $pixels; $i += $step) {
        $o = $start + $i * 3
        if ($o + 2 -ge $bytes.Length) { break }
        [void]$set.Add(($bytes[$o] -shl 16) -bor ($bytes[$o + 1] -shl 8) -bor $bytes[$o + 2])
    }
    return $set.Count
}

function Invoke-ServoRun([string]$url, [int]$index) {
    $run = Join-Path $OutDir ("run{0:D2}" -f $index)
    if (Test-Path $run) { Remove-Item -Recurse -Force $run }
    New-Item -ItemType Directory -Force -Path "$run\appdata\Godri", "$run\local", "$run\webview2" | Out-Null
    Set-Content -LiteralPath "$run\appdata\Godri\settings.json" -Value '{"enginePolicy":"servo"}' -Encoding utf8
    $snap = Join-Path $run 'snap.ppm'
    $log = Join-Path $run 'app.log'

    if (Get-Process -Name godri -ErrorAction SilentlyContinue) { return [pscustomobject]@{ Url = $url; Pass = $false; Reason = 'another godri process is running' } }

    $saved = @{}
    foreach ($n in 'APPDATA', 'LOCALAPPDATA', 'WEBVIEW2_USER_DATA_FOLDER', 'GODRI_SNAPSHOT') { $saved[$n] = [Environment]::GetEnvironmentVariable($n) }
    $env:APPDATA = "$run\appdata"
    $env:LOCALAPPDATA = "$run\local"
    $env:WEBVIEW2_USER_DATA_FOLDER = "$run\webview2"
    $env:GODRI_SNAPSHOT = $snap
    $maxWs = 0L
    $alive = $true
    try {
        $start = Get-Date
        if ($LauncherScript) {
            $out = & $LauncherScript -Path $exeFull -Args $url -Log $log
            $pid0 = [int](($out -split ' ')[0] -replace 'pid=', '')
        }
        else {
            $p = Start-Process -FilePath $exeFull -ArgumentList $url -WindowStyle Hidden -PassThru -RedirectStandardError (Join-Path $run 'stderr.log')
            $pid0 = $p.Id
        }

        # The environment must stay set while the app starts: it reads the
        # profile and the snapshot path during startup. Restore it after the wait.
        $t0 = Get-Date
        while (((Get-Date) - $t0).TotalSeconds -lt $WaitSec) {
            Start-Sleep -Seconds 2
            $proc = Get-Process -Id $pid0 -ErrorAction SilentlyContinue
            if (-not $proc) { $alive = $false; break }
            if ($proc.WorkingSet64 -gt $maxWs) { $maxWs = $proc.WorkingSet64 }
        }
    }
    finally {
        foreach ($n in $saved.Keys) { [Environment]::SetEnvironmentVariable($n, $saved[$n]) }
    }
    $elapsed = [int]((Get-Date) - $t0).TotalSeconds

    $exc = 'none'
    $ev = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Id = 1000; StartTime = $start.AddSeconds(-1) } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match 'godri' } | Select-Object -First 1
    if ($ev) {
        $line = ($ev.Message -split "`r?`n" | Where-Object { $_ -match 'Exception code|Código de exceção' } | Select-Object -First 1)
        if ($line) { $exc = $line.Trim() }
    }

    # Stop only the process this run started, and only if it is still the same godri.exe.
    $still = Get-Process -Id $pid0 -ErrorAction SilentlyContinue
    if ($still -and $still.ProcessName -eq 'godri' -and $still.StartTime -ge $start.AddSeconds(-5)) {
        Stop-Process -Id $pid0 -Force
    }
    $gone = Get-Date
    while ((Get-Process -Name godri -ErrorAction SilentlyContinue) -and ((Get-Date) - $gone).TotalSeconds -lt 15) { Start-Sleep -Milliseconds 500 }

    $reasons = @()
    if (-not $alive) { $reasons += "process exited after ${elapsed}s" }
    $colours = 0
    if (Test-Path $snap) { $colours = Get-SnapshotColours $snap }
    if (-not (Test-Path $snap)) { $reasons += 'Servo snapshot missing (engine not proven)' }
    elseif ($colours -le 1) { $reasons += "snapshot blank ($colours colour)" }

    [pscustomobject]@{
        Url       = $url
        Pass      = ($reasons.Count -eq 0)
        Reason    = ($reasons -join '; ')
        Elapsed   = $elapsed
        Colours   = $colours
        MaxWSMB   = [int]($maxWs / 1MB)
        Exception = $exc
        Pid       = $pid0
    }
}

$results = @()
$index = 0
foreach ($u in $Urls) {
    $index++
    $results += Invoke-ServoRun -url $u -index $index
}

$results | Format-Table Url, Pass, Elapsed, Colours, MaxWSMB, Exception, Reason -AutoSize | Out-String | Write-Host
$failed = @($results | Where-Object { -not $_.Pass })
if ($failed.Count -gt 0) {
    [Console]::Error.WriteLine("servo-live: FAIL ($($failed.Count) of $($results.Count))")
    exit 1
}
Write-Host "servo-live: PASS ($($results.Count) of $($results.Count))"
exit 0

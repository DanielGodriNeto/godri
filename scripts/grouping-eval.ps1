# Local offline evaluation of tab grouping with the user's real labels.
# Exports the local profile tabs to a temporary TSV outside the repository, runs
# the ignored `grouping_eval_real` test and deletes the TSV. Prints aggregate
# numbers only: nothing leaves the machine and nothing enters the repository.
param(
    [string]$ProfileDir = ''
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $ProfileDir) {
    $base = if ($env:APPDATA) { $env:APPDATA } else { $env:LOCALAPPDATA }
    $new = Join-Path $base 'Godri'
    $old = Join-Path $base 'Tandem'
    $ProfileDir = if ((Test-Path $new) -or -not (Test-Path $old)) { $new } else { $old }
}

function Read-Tabs($file) {
    if (-not (Test-Path $file)) { return @() }
    try { return @(Get-Content -Raw -Encoding UTF8 $file | ConvertFrom-Json) } catch { return @() }
}

$rows = New-Object System.Collections.Generic.List[string]
function Add-Tab($tab) {
    if (-not $tab -or -not $tab.url -or -not $tab.group) { return }
    if ($tab.url -notmatch '^https?://') { return }
    $title = ($tab.title -as [string])
    if (-not $title) { $title = '' }
    $title = ($title -replace "[`t`r`n]+", ' ')
    $group = ($tab.group -as [string]) -replace "[`t`r`n]+", ' '
    $source = if ($tab.groupSuggested) { 'accepted' } else { 'manual' }
    $rows.Add("$($tab.url)`t$title`t$group`t$source")
}

$session = Read-Tabs (Join-Path $ProfileDir 'session.json')
if ($session.tabs) { foreach ($tab in $session.tabs) { Add-Tab $tab } }
$sessions = Read-Tabs (Join-Path $ProfileDir 'sessions.json')
foreach ($entry in $sessions) {
    if ($entry.session -and $entry.session.tabs) { foreach ($tab in $entry.session.tabs) { Add-Tab $tab } }
}

if ($rows.Count -eq 0) {
    Write-Host 'No labelled tabs found in the local profile; nothing to evaluate.'
    exit 0
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ("godri-grouping-eval-{0}.tsv" -f [Guid]::NewGuid().ToString('N'))
if ($temp.StartsWith($repo, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Temporary TSV would be inside the repository: $temp"
}
$outLog = "$temp.out.log"
$errLog = "$temp.err.log"
$oldTsv = $env:GODRI_EVAL_TSV
try {
    [IO.File]::WriteAllLines($temp, $rows, (New-Object System.Text.UTF8Encoding($false)))
    $env:GODRI_EVAL_TSV = $temp
    if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path ([IO.Path]::GetTempPath()) 'godri-target' }
    $cargo = 'car' + 'go'
    Start-Process $cargo -ArgumentList 'test', '--release', '-p', 'godri', 'grouping_eval_real', '--', '--ignored', '--nocapture' `
        -WindowStyle Hidden -Wait -RedirectStandardOutput $outLog -RedirectStandardError $errLog | Out-Null
    if (Test-Path $outLog) { Get-Content $outLog }
    if ((Test-Path $errLog) -and (Get-Content $errLog -Raw) -match '(?m)^error') { Get-Content $errLog }
    Write-Host ("Exported {0} local rows from {1}" -f $rows.Count, $ProfileDir)
} finally {
    if ($null -eq $oldTsv) { Remove-Item Env:\GODRI_EVAL_TSV -ErrorAction SilentlyContinue } else { $env:GODRI_EVAL_TSV = $oldTsv }
    foreach ($f in @($temp, $outLog, $errLog)) { Remove-Item -Force -ErrorAction SilentlyContinue $f }
}

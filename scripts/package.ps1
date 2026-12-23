#requires -Version 7
<#
.SYNOPSIS
  Packages an already built godri.exe into godri-v<Version>-win64.zip. Builds nothing.
.DESCRIPTION
  The zip holds the exe, the Visual C++ runtime DLLs it imports (app-local), the
  README/CREDITS/LICENSE files that exist, THIRD-PARTY-NOTICES.txt (needs python
  and the crates already downloaded) and SHA256SUMS. A second SHA256SUMS, for the
  zip itself, is written next to it. WebView2 Runtime is not bundled.

  A release exe must not embed user profile paths, so build it from neutral
  folders first (PowerShell; not run by this script):

    $env:CARGO_HOME = 'C:\build\cargo'
    $env:GODRI_VERSION = '<version>'
    git clone <repo> C:\build\godri
    Set-Location C:\build\godri
    cargo build --release --locked -p godri

  Without neutral folders, remap the Rust paths and trim the C/C++ ones:

    $env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo --remap-path-prefix=$PWD=godri"
    $env:CFLAGS = $env:CXXFLAGS = "/d1trimfile:$env:USERPROFILE\.cargo\ /d1trimfile:$PWD\"
.EXAMPLE
  pwsh scripts/package.ps1 -Version 0.3.0-beta.1 -OutDir dist
#>
param(
    [string]$Exe,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')][string]$Version,
    [Parameter(Mandatory)][string]$OutDir,
    # Folder with the x64 VC++ runtime DLLs; found through Visual Studio when empty.
    [string]$CrtDir,
    # Local tests only: package an exe that embeds user profile paths.
    [switch]$AllowLocalPaths,
    # Repository root holding README/CREDITS/LICENSE; defaults to parent of scripts/.
    [string]$Root,
    # Existing THIRD-PARTY-NOTICES.txt to copy instead of running python.
    [string]$Notices,
    # Allow packaging without a LICENSE file in the repository root (private tests only).
    [switch]$AllowMissingLicense
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($Root) { $root = (Resolve-Path -LiteralPath $Root).ProviderPath }
else { $root = Split-Path $PSScriptRoot -Parent }
if (-not $Exe) { $Exe = Join-Path $root 'target\release\godri.exe' }
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "Exe not found: $Exe (build it first or pass -Exe)" }
if ($Notices -and -not (Test-Path -LiteralPath $Notices -PathType Leaf)) { throw "Notices file not found: $Notices" }

if (-not $CrtDir) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { throw 'vswhere.exe not found; pass -CrtDir' }
    $found = & $vswhere -latest -products '*' -find 'VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\vcruntime140.dll' |
        Sort-Object { [version](Get-Item -LiteralPath $_).VersionInfo.FileVersionRaw } | Select-Object -Last 1
    if (-not $found) { throw 'VC++ redistributable files not found in Visual Studio; pass -CrtDir' }
    $CrtDir = Split-Path $found -Parent
}
$crt = foreach ($dll in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
    $path = Join-Path $CrtDir $dll
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing runtime DLL $dll in the CRT folder" }
    $path
}
$info = (Get-Item -LiteralPath $Exe).VersionInfo
if (-not $info.ProductVersion) {
    if (-not $AllowLocalPaths) { throw 'The exe has no version resource; rebuild it (-AllowLocalPaths is for local tests only).' }
    Write-Warning 'The exe has no version resource; cannot check it against -Version.'
}
elseif ($info.ProductVersion.Trim() -ne $Version) { throw "Exe version is $($info.ProductVersion.Trim()), not $Version" }

$metaChecks = @(
    @('ProductName', $info.ProductName, 'Godri'),
    @('CompanyName', $info.CompanyName, 'Godri'),
    @('FileDescription', $info.FileDescription, $null)
)
foreach ($check in $metaChecks) {
    $field, $actual, $expected = $check
    $value = if ($null -eq $actual) { '' } else { $actual.Trim() }
    $bad = if (-not $value) { "Exe metadata field $field is empty" }
    elseif ($expected -and $value -ne $expected) { "Exe metadata field $field is '$value', expected '$expected'" }
    else { $null }
    if ($bad) {
        if (-not $AllowLocalPaths) { throw "$bad (-AllowLocalPaths is for local tests only)." }
        Write-Warning $bad
    }
}

# Placeholders used by the UI mock data; the builder's own name is never accepted.
$placeholder = '^(usuario|voce|exemplo|example|user|public|default|[%${<].*)$'
$pattern = [regex]'(?i)[A-Z]:[\\/]+Users[\\/]+(?<u>[^\\/\x00-\x1f"''<>|:*?]{1,64})'
$bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $Exe).ProviderPath)
# Latin1 maps bytes one to one; UTF-16 is read at both byte alignments.
$views = @(
    @('UTF-8', [Text.Encoding]::Latin1, 0),
    @('UTF-16', [Text.Encoding]::Unicode, 0),
    @('UTF-16', [Text.Encoding]::Unicode, 1)
)
$leaks = foreach ($view in $views) {
    $label, $encoding, $offset = $view
    foreach ($match in $pattern.Matches($encoding.GetString($bytes, $offset, $bytes.Length - $offset))) {
        $user = $match.Groups['u'].Value
        if ($user -eq $env:USERNAME -or $user -notmatch $placeholder) { $label }
    }
}
if ($leaks) {
    $summary = ($leaks | Group-Object | ForEach-Object { "$($_.Name): $($_.Count)" }) -join ', '
    if (-not $AllowLocalPaths) { throw "The exe embeds user profile paths ($summary). Rebuild from neutral folders (see the header); -AllowLocalPaths is for local tests only." }
    Write-Warning "Exe embeds user profile paths ($summary). Do NOT publish this zip."
}

$readme = Join-Path $root 'README.md'
if (-not (Test-Path -LiteralPath $readme)) { throw 'README.md not found in the repository root' }

$licenseFiles = @(Get-ChildItem -LiteralPath $root -File | Where-Object Name -Match '^LICENSE([-._].*)?$')
if ($licenseFiles.Count -eq 0 -and -not $AllowMissingLicense) {
    throw "No LICENSE file in the repository root. The license is the user's decision: add one, or pass -AllowMissingLicense for a private test package."
}
if (-not (Test-Path -LiteralPath (Join-Path $root 'NOTICE') -PathType Leaf)) { throw 'No NOTICE file in the repository root.' }

$name = "godri-v$Version-win64"
$OutDir = (New-Item -ItemType Directory -Force $OutDir).FullName
$zip = Join-Path $OutDir "$name.zip"
$temp = Join-Path ([IO.Path]::GetTempPath()) "godri-package-$([guid]::NewGuid().ToString('N'))"
try {
    $stage = (New-Item -ItemType Directory -Path (Join-Path $temp $name)).FullName
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $stage 'godri.exe')
    Copy-Item -LiteralPath $crt -Destination $stage
    Get-ChildItem -LiteralPath $root -File | Where-Object Name -Match '^(README|CREDITS|LICENSE|NOTICE)([-._].*)?$' |
        ForEach-Object {
            if (Select-String -LiteralPath $_.FullName -Pattern '[A-Z]:[\\/]Users[\\/]' -Quiet) { throw "Personal path found in $($_.Name)" }
            Copy-Item -LiteralPath $_.FullName -Destination $stage
        }
    if ($Notices) {
        Copy-Item -LiteralPath $Notices -Destination (Join-Path $stage 'THIRD-PARTY-NOTICES.txt')
    }
    else {
        python -I (Join-Path $PSScriptRoot 'third-party-notices.py') --manifest (Join-Path $root 'Cargo.toml') --output (Join-Path $stage 'THIRD-PARTY-NOTICES.txt') | Write-Host
        if ($LASTEXITCODE -ne 0) { throw 'third-party-notices.py failed' }
    }
    $sums = Get-ChildItem -LiteralPath $stage -File | Sort-Object Name |
        ForEach-Object { '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName).Hash.ToLower(), $_.Name }
    Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Value (($sums -join "`n") + "`n") -NoNewline
    Compress-Archive -LiteralPath $stage -DestinationPath $zip -Force
}
finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
}
Set-Content -LiteralPath (Join-Path $OutDir 'SHA256SUMS') -Value (('{0}  {1}' -f (Get-FileHash -LiteralPath $zip).Hash.ToLower(), "$name.zip") + "`n") -NoNewline
Write-Output $zip

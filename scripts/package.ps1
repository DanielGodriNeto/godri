#requires -Version 7
<#
.SYNOPSIS
  Packages an already built godri.exe into godri-v<Version>-win64.zip. Builds nothing.
.DESCRIPTION
  The zip holds the exe, the Visual C++ runtime DLLs it imports (app-local), the
  README/CREDITS/LICENSE files that exist and SHA256SUMS. A second SHA256SUMS,
  for the zip itself, is written next to it. WebView2 Runtime is not bundled.
.EXAMPLE
  pwsh scripts/package.ps1 -Version 0.3.0-beta.1 -OutDir dist
#>
param(
    [string]$Exe,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')][string]$Version,
    [Parameter(Mandatory)][string]$OutDir,
    # Folder with the x64 VC++ runtime DLLs; found through Visual Studio when empty.
    [string]$CrtDir
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path $PSScriptRoot -Parent
if (-not $Exe) { $Exe = Join-Path $root 'target\release\godri.exe' }
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "Exe not found: $Exe (build it first or pass -Exe)" }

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
$readme = Join-Path $root 'README.md'
if (-not (Test-Path -LiteralPath $readme)) { throw 'README.md not found in the repository root' }

$name = "godri-v$Version-win64"
$OutDir = (New-Item -ItemType Directory -Force $OutDir).FullName
$zip = Join-Path $OutDir "$name.zip"
$temp = Join-Path ([IO.Path]::GetTempPath()) "godri-package-$([guid]::NewGuid().ToString('N'))"
try {
    $stage = (New-Item -ItemType Directory -Path (Join-Path $temp $name)).FullName
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $stage 'godri.exe')
    Copy-Item -LiteralPath $crt -Destination $stage
    Get-ChildItem -LiteralPath $root -File | Where-Object Name -Match '^(README|CREDITS|LICENSE)(\.(md|txt))?$' |
        ForEach-Object {
            if (Select-String -LiteralPath $_.FullName -Pattern '[A-Z]:[\\/]Users[\\/]' -Quiet) { throw "Personal path found in $($_.Name)" }
            Copy-Item -LiteralPath $_.FullName -Destination $stage
        }
    $sums = Get-ChildItem -LiteralPath $stage -File | Sort-Object Name |
        ForEach-Object { '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName).Hash.ToLower(), $_.Name }
    Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS') -Value $sums
    Compress-Archive -LiteralPath $stage -DestinationPath $zip -Force
}
finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Recurse -Force }
}
Set-Content -LiteralPath (Join-Path $OutDir 'SHA256SUMS') -Value ('{0}  {1}' -f (Get-FileHash -LiteralPath $zip).Hash.ToLower(), "$name.zip")
Write-Output $zip

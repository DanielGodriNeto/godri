#requires -Version 7
param(
    [string]$Work
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

Add-Type -AssemblyName System.IO.Compression.FileSystem

$pkg = Join-Path $PSScriptRoot 'package.ps1'
$ver = '0.3.0-beta.1'
$pkgName = "godri-v$ver-win64"

if (-not $Work) {
    $Work = Join-Path ([IO.Path]::GetTempPath()) "godri-pkg-test-$([guid]::NewGuid().ToString('N'))"
}
$run = Join-Path $Work "run-$([guid]::NewGuid().ToString('N'))"
$null = New-Item -ItemType Directory -Force -Path $run

function New-Fixture([string]$CaseName, [byte[]]$ExeBytes) {
    $dir = Join-Path $run $CaseName
    $exeDir = (New-Item -ItemType Directory -Path (Join-Path $dir 'bin')).FullName
    $crtDir = (New-Item -ItemType Directory -Path (Join-Path $dir 'crt')).FullName
    $rootDir = (New-Item -ItemType Directory -Path (Join-Path $dir 'repo')).FullName
    $outDir = (New-Item -ItemType Directory -Path (Join-Path $dir 'out')).FullName
    $null = New-Item -ItemType Directory -Path (Join-Path $exeDir 'profile')
    $null = New-Item -ItemType Directory -Path (Join-Path $rootDir 'guia')

    $exe = Join-Path $exeDir 'godri.exe'
    [IO.File]::WriteAllBytes($exe, $ExeBytes)
    Set-Content -LiteralPath (Join-Path $exeDir 'godri.pdb') -Value 'pdb'
    Set-Content -LiteralPath (Join-Path $exeDir 'profile\state.json') -Value '{}'
    Set-Content -LiteralPath (Join-Path $exeDir 'logs') -Value 'log'

    foreach ($dll in 'msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        Set-Content -LiteralPath (Join-Path $crtDir $dll) -Value "fake-$dll"
    }
    $notices = Join-Path $dir 'THIRD-PARTY-NOTICES.txt'
    Set-Content -LiteralPath $notices -Value 'fake notices'

    Set-Content -LiteralPath (Join-Path $rootDir 'README.md') -Value "# Fake Godri`nNo local paths."
    Set-Content -LiteralPath (Join-Path $rootDir 'CREDITS.md') -Value '# Credits'
    Set-Content -LiteralPath (Join-Path $rootDir 'LICENSE') -Value 'fake license'
    Set-Content -LiteralPath (Join-Path $rootDir 'NOTICE') -Value 'fake notice'
    Set-Content -LiteralPath (Join-Path $rootDir '.env') -Value 'KEY=value'
    Set-Content -LiteralPath (Join-Path $rootDir 'guia\index.md') -Value '# Guia'

    [pscustomobject]@{
        Dir     = $dir
        Exe     = $exe
        CrtDir  = $crtDir
        Root    = $rootDir
        OutDir  = $outDir
        Notices = $notices
    }
}

function Invoke-Package([object]$Fx, [switch]$AllowLocalPaths, [switch]$AllowMissingLicense) {
    $argsList = @(
        '-NoProfile', '-File', $pkg,
        '-Exe', $Fx.Exe,
        '-Version', $ver,
        '-OutDir', $Fx.OutDir,
        '-CrtDir', $Fx.CrtDir,
        '-Notices', $Fx.Notices,
        '-Root', $Fx.Root
    )
    if ($AllowLocalPaths) { $argsList += '-AllowLocalPaths' }
    if ($AllowMissingLicense) { $argsList += '-AllowMissingLicense' }
    $null = & pwsh @argsList 2>&1
    return $LASTEXITCODE
}

$results = [System.Collections.Generic.List[bool]]::new()
function Record([string]$Name, [bool]$Ok, [string]$Detail = '') {
    $results.Add($Ok)
    if ($Ok) { Write-Output "ok $Name" }
    else { Write-Output "FAIL ${Name}: $Detail" }
}

$plainExe = [Text.Encoding]::ASCII.GetBytes('fake-exe')
try {
    # 1. Success: zip contents and inner SHA256SUMS match extracted files.
    $fx = New-Fixture 'success' $plainExe
    $code = Invoke-Package $fx -AllowLocalPaths -AllowMissingLicense
    $zipPath = Join-Path $fx.OutDir "$pkgName.zip"
    if ($code -ne 0 -or -not (Test-Path -LiteralPath $zipPath)) {
        Record 'success' $false "exit=$code zipExists=$(Test-Path -LiteralPath $zipPath)"
    }
    else {
        $archive = [IO.Compression.ZipFile]::OpenRead($zipPath)
        try {
            $entries = @($archive.Entries | ForEach-Object { $_.FullName -replace '\\', '/' } | Sort-Object)
        }
        finally { $archive.Dispose() }
        $expected = @(
            "$pkgName/CREDITS.md",
            "$pkgName/godri.exe",
            "$pkgName/LICENSE",
            "$pkgName/msvcp140.dll",
            "$pkgName/NOTICE",
            "$pkgName/README.md",
            "$pkgName/SHA256SUMS",
            "$pkgName/THIRD-PARTY-NOTICES.txt",
            "$pkgName/vcruntime140.dll",
            "$pkgName/vcruntime140_1.dll"
        ) | Sort-Object
        $forbidden = @($entries | Where-Object { $_ -match '(\.env|\.pdb|/profile|/logs|/guia/)' })
        $mismatch = Compare-Object $expected $entries
        if ($forbidden.Count -gt 0) {
            Record 'success' $false "forbidden entries: $($forbidden -join ', ')"
        }
        elseif ($mismatch) {
            Record 'success' $false "entries mismatch: $($entries -join ', ')"
        }
        else {
            $extractDir = Join-Path $fx.Dir 'extracted'
            Expand-Archive -LiteralPath $zipPath -DestinationPath $extractDir -Force
            $innerDir = Join-Path $extractDir $pkgName
            $sumsLines = Get-Content -LiteralPath (Join-Path $innerDir 'SHA256SUMS')
            $badHash = @()
            foreach ($line in $sumsLines) {
                $hash, $file = $line -split '  ', 2
                $actual = (Get-FileHash -LiteralPath (Join-Path $innerDir $file)).Hash.ToLower()
                if ($actual -ne $hash) { $badHash += $file }
            }
            if ($badHash.Count -gt 0) { Record 'success' $false "hash mismatch: $($badHash -join ', ')" }
            else { Record 'success' $true }
        }
    }

    # 2. Outer SHA256SUMS matches the zip's own Get-FileHash.
    $outerPath = Join-Path $fx.OutDir 'SHA256SUMS'
    if ((Test-Path -LiteralPath $zipPath) -and (Test-Path -LiteralPath $outerPath)) {
        $line = (Get-Content -LiteralPath $outerPath -Raw).Trim()
        $zipHash = (Get-FileHash -LiteralPath $zipPath).Hash.ToLower()
        $expectedLine = "$zipHash  $pkgName.zip"
        Record 'outer-sha256sums' ($line -eq $expectedLine) "got '$line'"
    }
    else {
        Record 'outer-sha256sums' $false 'zip or outer SHA256SUMS missing'
    }

    # 3. Missing CRT DLL exits non-zero.
    $fx3 = New-Fixture 'missing-crt' $plainExe
    Remove-Item -LiteralPath (Join-Path $fx3.CrtDir 'vcruntime140_1.dll')
    $code3 = Invoke-Package $fx3 -AllowLocalPaths -AllowMissingLicense
    Record 'missing-crt-dll' ($code3 -ne 0) "exit=$code3"

    # 4. Missing LICENSE without -AllowMissingLicense exits non-zero.
    $fx4 = New-Fixture 'missing-license' $plainExe
    Remove-Item -LiteralPath (Join-Path $fx4.Root 'LICENSE')
    $code4 = Invoke-Package $fx4 -AllowLocalPaths
    Record 'missing-license' ($code4 -ne 0) "exit=$code4"

    # 4b. Missing NOTICE exits non-zero, even with -AllowMissingLicense.
    $fx4b = New-Fixture 'missing-notice' $plainExe
    Remove-Item -LiteralPath (Join-Path $fx4b.Root 'NOTICE')
    $code4b = Invoke-Package $fx4b -AllowLocalPaths -AllowMissingLicense
    Record 'missing-notice' ($code4b -ne 0) "exit=$code4b"

    # 5. Personal path in README exits non-zero.
    $fx5 = New-Fixture 'readme-leak' $plainExe
    Add-Content -LiteralPath (Join-Path $fx5.Root 'README.md') -Value 'C:\Users\tester\AppData\Local\x'
    $code5 = Invoke-Package $fx5 -AllowLocalPaths -AllowMissingLicense
    Record 'readme-personal-path' ($code5 -ne 0) "exit=$code5"

    # 6. Exe embeds a user path without -AllowLocalPaths exits non-zero.
    $fx6 = New-Fixture 'exe-user-path' ([Text.Encoding]::ASCII.GetBytes('C:\Users\tester\'))
    $code6 = Invoke-Package $fx6 -AllowMissingLicense
    Record 'exe-user-path' ($code6 -ne 0) "exit=$code6"

    # 7. Bare single-letter user name is NOT a placeholder.
    $fx7 = New-Fixture 'exe-single-letter' ([Text.Encoding]::ASCII.GetBytes('C:\Users\a\'))
    $code7 = Invoke-Package $fx7 -AllowMissingLicense
    Record 'exe-single-letter-user' ($code7 -ne 0) "exit=$code7"
}
finally {
    if (Test-Path -LiteralPath $run) { Remove-Item -LiteralPath $run -Recurse -Force }
}

if ($results.Contains($false)) { exit 1 }
exit 0

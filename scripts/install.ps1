# Installs Godri for the current user: copies the release build to
# %LOCALAPPDATA%\Programs\Godri and adds Start menu and desktop shortcuts.
# Build first: cargo build --release -p godri
param([switch]$NoDesktop, [switch]$Uninstall)
$ErrorActionPreference = 'Stop'

$dest = Join-Path $env:LOCALAPPDATA 'Programs\Godri'
$startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Godri.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Godri.lnk'

if ($Uninstall) {
    Get-Process Godri -ErrorAction SilentlyContinue | Stop-Process -Force
    Remove-Item $startMenu, $desktop -ErrorAction SilentlyContinue
    Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
    # Default-browser registration (same per-user keys the Configurações button writes).
    Remove-Item 'HKCU:\Software\Clients\StartMenuInternet\Godri' -Recurse -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path 'HKCU:\Software\RegisteredApplications' -Name 'Godri' -ErrorAction SilentlyContinue
    Write-Output 'Godri removed (your data in %APPDATA%\Godri stays).'
    return
}

$root = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $root 'target\release\godri.exe'
if (-not (Test-Path $exe)) { throw "Build missing: $exe. Run the release build first." }

$running = Get-Process Godri -ErrorAction SilentlyContinue
$running | Stop-Process -Force
$running | ForEach-Object { $_.WaitForExit(10000) | Out-Null }  # Windows frees the exe only after exit
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item $exe (Join-Path $dest 'Godri.exe') -Force
Copy-Item (Join-Path $root 'app\assets\godri.ico') (Join-Path $dest 'godri.ico') -Force

function New-Shortcut([string]$Path) {
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Path)
    $link.TargetPath = Join-Path $dest 'Godri.exe'
    $link.WorkingDirectory = $dest
    $link.IconLocation = (Join-Path $dest 'godri.ico') + ',0'
    $link.Description = 'Godri: navegador Servo + Chromium'
    $link.Save()
}

New-Shortcut $startMenu
if (-not $NoDesktop) { New-Shortcut $desktop }
Write-Output "Godri installed in $dest"

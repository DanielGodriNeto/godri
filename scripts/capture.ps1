# Starts godri.exe off-screen (no focus stolen) and saves a PNG of its window.
param([string]$Out, [string[]]$Urls = @(), [int]$Wait = 15)

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public class Cap {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
}
'@

# Without this, Windows scales the sizes below and the bitmap crops the window.
[Cap]::SetProcessDPIAware() | Out-Null
$exe = Join-Path $PSScriptRoot '..\target\release\godri.exe'
Stop-Process -Name godri -Force -ErrorAction SilentlyContinue
& (Join-Path $PSScriptRoot 'stealth-run.ps1') -Path (Resolve-Path $exe) -Args ($Urls -join ' ') | Out-Null
Start-Sleep $Wait
$p = Get-Process godri -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $p) { Write-Output "EXITED"; exit 1 }
$h = $p.MainWindowHandle
[Cap]::SetWindowPos($h, [IntPtr]::Zero, -3000, 0, 1600, 1000, 0x14) | Out-Null
[Cap]::ShowWindow($h, 4) | Out-Null
Start-Sleep 5
$bmp = New-Object System.Drawing.Bitmap 1600, 1000
$g = [System.Drawing.Graphics]::FromImage($bmp)
$dc = $g.GetHdc(); [Cap]::PrintWindow($h, $dc, 2) | Out-Null; $g.ReleaseHdc($dc)
$bmp.Save($Out)
Write-Output "privMB=$([math]::Round((Get-Process -Id $p.Id).PrivateMemorySize64/1MB))"

# Runs one NativeDesktop operation against a hidden Win32 desktop and prints JSON.
# Usage: pwsh -NoProfile -File bench\native-op.ps1 <op> <desktop> <pid> [a] [b] [c] [d] [e] [f]
param([Parameter(Position = 0)][string]$Op = 'noop', [Parameter(Position = 1)][string]$Desktop = '', [Parameter(Position = 2)][string]$TargetPid = '0',
  [Parameter(Position = 3)][string]$A = '', [Parameter(Position = 4)][string]$B = '', [Parameter(Position = 5)][string]$C = '', [Parameter(Position = 6)][string]$D = '',
  [Parameter(Position = 7)][string]$E = '', [Parameter(Position = 8)][string]$F = '')
$ErrorActionPreference = 'Stop'
if (-not ('NativeDesktop' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'NativeDesktop.cs') }
try {
  [NativeDesktop]::Op([string[]]@($Op, $Desktop, $TargetPid, $A, $B, $C, $D, $E, $F))
} catch {
  [Console]::Out.WriteLine((@{ ok = $false; error = $_.Exception.Message } | ConvertTo-Json -Compress))
}

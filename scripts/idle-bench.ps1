<#
  Measures own idle CPU of a Godri build (no network, no user profile touched).
  Launches minimized without focus in a throw-away APPDATA/LOCALAPPDATA/WEBVIEW2_USER_DATA_FOLDER,
  waits -SettleSec, then sums QueryProcessCycleTime and TotalProcessorTime over the whole
  process tree for -SampleSec and kills the tree. Prints one JSON line.
  Usage: scripts/idle-bench.ps1 [-GodriExe path] [-SettleSec 15] [-SampleSec 30]
#>
param(
  [string]$GodriExe = '',
  [int]$SettleSec = 15,
  [int]$SampleSec = 30
)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class IdleCycles {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI { public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2; public IntPtr r3, hin, hout, herr; }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
  [DllImport("kernel32")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32")] static extern bool QueryProcessCycleTime(IntPtr h, out ulong cycles);
  public static ulong Cycles(int pid) {
    IntPtr h = OpenProcess(0x1000, false, pid);
    if (h == IntPtr.Zero) return 0;
    ulong c; bool ok = QueryProcessCycleTime(h, out c); CloseHandle(h);
    return ok ? c : 0;
  }
  public static int Start(string exe, string args) {
    var si = new SI(); si.cb = Marshal.SizeOf(typeof(SI));
    si.flags = 0x1; si.show = 7;
    var pi = new PI();
    if (!CreateProcess(exe, "\"" + exe + "\" " + args, IntPtr.Zero, IntPtr.Zero, false, 0x08000000, IntPtr.Zero, System.IO.Path.GetDirectoryName(exe), ref si, out pi))
      throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    return pi.pid;
  }
}
"@
if (-not $GodriExe) {
  $candidates = @((Join-Path $PSScriptRoot '..\target\release\godri.exe'), (Join-Path $PSScriptRoot '..\..\..\godri\target\release\godri.exe'))
  $GodriExe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $GodriExe -or -not (Test-Path $GodriExe)) { throw 'godri.exe not found; build release or pass -GodriExe' }
$exe = (Resolve-Path $GodriExe).Path
$scratch = Join-Path $env:TEMP ('godri-idle-bench-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$data = Join-Path $scratch 'appdata'
New-Item -ItemType Directory -Force (Join-Path $data 'Godri') | Out-Null
Set-Content -Path (Join-Path $data 'Godri\settings.json') -Value '{"restoreSession":false,"enginePolicy":"auto"}'
$env:APPDATA = $data
$env:LOCALAPPDATA = $data
$env:WEBVIEW2_USER_DATA_FOLDER = (Join-Path $scratch 'wv2')

function Get-RunProcesses([int]$root, [string]$marker) {
  $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine)
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  $queue = [System.Collections.Generic.Queue[int]]::new()
  $queue.Enqueue($root)
  while ($queue.Count -gt 0) {
    $p = $queue.Dequeue()
    if (-not $ids.Add($p)) { continue }
    foreach ($c in $all) { if ($c.ParentProcessId -eq $p -and $c.ProcessId -ne $p) { $queue.Enqueue([int]$c.ProcessId) } }
  }
  foreach ($c in $all) {
    if ($c.CommandLine -and $c.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0) { [void]$ids.Add([int]$c.ProcessId) }
  }
  @($all | Where-Object { $ids.Contains([int]$_.ProcessId) } | ForEach-Object { [int]$_.ProcessId })
}
function Get-Sample([int[]]$ids) {
  $cycles = [double]0; $sec = [double]0; $names = @()
  foreach ($id in $ids) {
    $cycles += [IdleCycles]::Cycles($id)
    $p = Get-Process -Id $id -ErrorAction SilentlyContinue
    if ($p) { $sec += $p.TotalProcessorTime.TotalSeconds; $names += $p.ProcessName }
  }
  @{ cycles = $cycles; sec = $sec; names = $names }
}
$root = [IdleCycles]::Start($exe, '')
try {
  Start-Sleep -Seconds $SettleSec
  $ids = Get-RunProcesses $root $scratch
  $a = Get-Sample $ids
  Start-Sleep -Seconds $SampleSec
  $ids = Get-RunProcesses $root $scratch
  $b = Get-Sample $ids
  $dc = $b.cycles - $a.cycles
  [pscustomobject]@{
    exe = $exe; processes = $ids.Count; names = ($b.names -join ',')
    settle_s = $SettleSec; sample_s = $SampleSec
    cycles = $dc; cycles_per_sec = [math]::Round($dc / $SampleSec, 1)
    cpu_sec = [math]::Round($b.sec - $a.sec, 4)
    cpu_pct_of_one_core = [math]::Round(100 * ($b.sec - $a.sec) / $SampleSec, 4)
  } | ConvertTo-Json
} finally {
  foreach ($i in 1..5) {
    $ids = Get-RunProcesses $root $scratch
    if ($ids.Count -eq 0) { break }
    foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 500
  }
  $left = (Get-RunProcesses $root $scratch).Count
  if ($left -gt 0) {
    Start-Sleep -Milliseconds 500
    foreach ($id in (Get-RunProcesses $root $scratch)) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    $left = (Get-RunProcesses $root $scratch).Count
  }
  if (Test-Path $scratch) { Remove-Item -Recurse -Force $scratch -ErrorAction SilentlyContinue }
  Write-Host "leftover_processes=$left"
}

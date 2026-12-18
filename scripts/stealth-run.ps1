<#
  Starts a program without stealing focus: minimized and inactive (SW_SHOWMINNOACTIVE),
  hidden (-Hidden), or on a separate Win32 desktop (-Desktop, invisible to the user).
  stdout/stderr go to -Log. Prints the process record (pid/log/desktop) and, with -Wait,
  the exit code.
  Usage: scripts/stealth-run.ps1 -File C:\x\app.exe [-Args "a b"] [-Log C:\x\app.log] [-Hidden] [-Desktop] [-Wait]
#>
param(
  [Parameter(Mandatory)][Alias('Path')][string]$File,
  [string]$Args = "",
  [string]$Log = (Join-Path $env:TEMP 'godri-stealth.log'),
  [switch]$Hidden,
  [switch]$Desktop,
  [switch]$Wait
)

if (-not ('GodriStealth' -as [type])) {
  Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class GodriStealth {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI { public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2; public IntPtr r3, hin, hout, herr; }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)]
  public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("kernel32")] public static extern int WaitForSingleObject(IntPtr h, int ms);
  [DllImport("kernel32")] public static extern bool GetExitCodeProcess(IntPtr h, out int code);
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern IntPtr CreateDesktop(string name, IntPtr d, IntPtr dm, int f, int access, IntPtr sa);
}
"@
}

$exe = (Resolve-Path -LiteralPath $File).Path
$logDir = Split-Path -Parent $Log
if ($logDir -and -not (Test-Path -LiteralPath $logDir)) { New-Item -ItemType Directory -Force $logDir | Out-Null }
$fs = [IO.File]::Open($Log, 'Append', 'Write', 'ReadWrite')
try {
  $h = $fs.SafeFileHandle.DangerousGetHandle()
  [void][GodriStealth]::SetHandleInformation($h, 1, 1)   # HANDLE_FLAG_INHERIT

  $si = New-Object GodriStealth+SI
  $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
  $si.flags = 0x1 -bor 0x100                            # STARTF_USESHOWWINDOW | STARTF_USESTDHANDLES
  $si.show = if ($Hidden) { 0 } else { 7 }              # SW_HIDE | SW_SHOWMINNOACTIVE
  $si.hout = $h; $si.herr = $h
  if ($Desktop) {
    $name = "godri-stealth-$PID"
    if ([GodriStealth]::CreateDesktop($name, 0, 0, 0, 0x10000000, 0) -eq 0) { throw "CreateDesktop failed" }
    $si.desk = $name                                    # GENERIC_ALL; area disappears when its last process exits
  }

  $pi = New-Object GodriStealth+PI
  $cmd = "`"$exe`" $Args"
  # 0x08000000 = CREATE_NO_WINDOW (windowless console); explicit lpApplicationName avoids error 3.
  $ok = [GodriStealth]::CreateProcess($exe, $cmd, 0, 0, $true, 0x08000000, 0, (Split-Path -Parent $exe), [ref]$si, [ref]$pi)
  if (-not $ok) { throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
  $record = "pid=$($pi.pid) log=$Log desktop=$([bool]$Desktop)"
  if ($Wait) {
    [void][GodriStealth]::WaitForSingleObject($pi.hp, -1)
    $code = 0
    [void][GodriStealth]::GetExitCodeProcess($pi.hp, [ref]$code)
    $record += " exit=$code"
    Write-Output $record
    exit $code
  }
  Write-Output $record
} finally {
  $fs.Close()
}

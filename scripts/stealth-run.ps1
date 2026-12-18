<#
  Inicia um programa sem roubar foco: minimizado e sem ativar (SW_SHOWMINNOACTIVE),
  ou numa area de trabalho Win32 separada (-Desktop), invisivel para o usuario.
  stdout/stderr vao para -Log. Uso:
    stealth-run.ps1 -Path C:\x\app.exe [-Args "a b"] [-Log C:\x\app.log] [-Desktop] [-Wait]
#>
param(
  [Parameter(Mandatory)][string]$Path,
  [string]$Args = "",
  [string]$Log = "$env:TEMP\stealth-run.log",
  [switch]$Desktop,
  [switch]$Wait
)

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class Stealth {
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
  [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern IntPtr CreateDesktop(string name, IntPtr d, IntPtr dm, int f, int access, IntPtr sa);
}
"@

$exe = (Resolve-Path $Path).Path
$fs = [IO.File]::Open($Log, 'Append', 'Write', 'ReadWrite')
$h = $fs.SafeFileHandle.DangerousGetHandle()
[void][Stealth]::SetHandleInformation($h, 1, 1)   # HANDLE_FLAG_INHERIT

$si = New-Object Stealth+SI
$si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
$si.flags = 0x1 -bor 0x100                        # STARTF_USESHOWWINDOW | STARTF_USESTDHANDLES
$si.show = 7                                      # SW_SHOWMINNOACTIVE
$si.hout = $h; $si.herr = $h
if ($Desktop) {
  $name = "godri-stealth"
  if ([Stealth]::CreateDesktop($name, 0, 0, 0, 0x10000000, 0) -eq 0) { throw "CreateDesktop falhou" }
  $si.desk = $name                                # GENERIC_ALL; a area some quando o ultimo processo sair
}

$pi = New-Object Stealth+PI
$cmd = "`"$exe`" $Args"
# 0x08000000 = CREATE_NO_WINDOW (console sem janela); lpApplicationName explicito evita o erro 3.
$ok = [Stealth]::CreateProcess($exe, $cmd, 0, 0, $true, 0x08000000, 0, (Split-Path $exe), [ref]$si, [ref]$pi)
if (-not $ok) { throw "CreateProcess falhou: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
"pid=$($pi.pid) log=$Log desktop=$([bool]$Desktop)"
if ($Wait) { [void][Stealth]::WaitForSingleObject($pi.hp, -1) }
$fs.Close()

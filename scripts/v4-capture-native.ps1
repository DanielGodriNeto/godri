<#
  Captures the client area of the native UI at an exact logical size, on a separate Win32
  desktop (never visible, never takes focus) with a throw-away profile.
  Prints one line: CAPTURE width=<px> height=<px> scale=<factor>
  usage: v4-capture-native.ps1 -Exe <app> -Width 1280 -Height 800 -Out x.png -Scratch <dir> [-Wait 8] [-AppArgs 'godri://settings']
         v4-capture-native.ps1 -Stop -Scratch <dir>
  The started process is recorded in <Scratch>/proc.json; -Stop (used by the caller after a
  timeout) ends it only if the PID still has the same path and start time.
#>
param(
  [string]$Exe,
  [int]$Width,
  [int]$Height,
  [string]$Out,
  [Parameter(Mandatory)][string]$Scratch,
  [int]$Wait = 8,
  [string]$AppArgs = '',
  [switch]$Stop
)
$ErrorActionPreference = 'Stop'
$state = Join-Path $Scratch 'proc.json'

# The PID alone is not enough: Windows reuses it, possibly for the app the user has open.
function Stop-Started {
  if (-not (Test-Path -LiteralPath $state)) { return }
  $own = Get-Content -LiteralPath $state -Raw | ConvertFrom-Json
  $now = Get-Process -Id $own.pid -ErrorAction SilentlyContinue
  if ($now -and $now.Path -eq $own.path -and "$($now.StartTime.ToFileTimeUtc())" -eq $own.started) {
    & taskkill.exe /PID $own.pid /T /F 2>&1 | Out-Null
    Start-Sleep 1  # child processes release the profile after the parent is gone
  }
}

if ($Stop) { Stop-Started; return }
if (-not ($Exe -and $Out -and $Width -gt 0 -and $Height -gt 0)) { throw 'need -Exe, -Width, -Height and -Out' }
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class V4Cap {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] struct BMI { public int size, width, height; public short planes, bits; public int compression, imageSize, x, y, used, important; }
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
  [DllImport("user32")] static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32")] static extern bool SetThreadDesktop(IntPtr h);
  [DllImport("user32")] static extern bool EnumDesktopWindows(IntPtr h, EnumProc cb, IntPtr l);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32")] static extern bool SetProcessDpiAwarenessContext(IntPtr ctx);
  [DllImport("user32")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("gdi32")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32")] static extern IntPtr CreateCompatibleBitmap(IntPtr dc, int w, int h);
  [DllImport("gdi32")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32")] static extern bool DeleteObject(IntPtr o);
  [DllImport("gdi32")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32")] static extern int GetDIBits(IntPtr dc, IntPtr bmp, uint start, uint lines, byte[] bits, ref BMI info, uint usage);

  public static int Width, Height; public static double Scale; public static string Error;

  static IntPtr Find(IntPtr desk, int pid) {
    IntPtr best = IntPtr.Zero;
    EnumDesktopWindows(desk, (h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      var title = new System.Text.StringBuilder(256); GetWindowTextW(h, title, 256);
      if (p == pid && title.ToString().StartsWith("Godri")) { best = h; return false; }
      return true;
    }, IntPtr.Zero);
    return best;
  }

  // Top-down BGRA of the client area, or null with Error set. Runs on its own thread
  // because a thread can only join another desktop before it owns any window.
  public static byte[] Grab(string desktop, int pid, int width, int height, int timeoutMs) {
    byte[] bits = null; Error = null;
    var t = new Thread(() => {
      SetProcessDpiAwarenessContext((IntPtr)(-4));
      var desk = OpenDesktopW(desktop, 0, false, 0x10000000);
      if (desk == IntPtr.Zero || !SetThreadDesktop(desk)) { Error = "cannot open desktop " + desktop; return; }
      var h = IntPtr.Zero;
      for (int waited = 0; h == IntPtr.Zero && waited < timeoutMs; waited += 250) { h = Find(desk, pid); if (h == IntPtr.Zero) Thread.Sleep(250); }
      if (h == IntPtr.Zero) { Error = "no Godri window for pid " + pid; return; }
      ShowWindow(h, 4);
      Scale = GetDpiForWindow(h) / 96.0;
      int cw = (int)Math.Round(width * Scale), ch = (int)Math.Round(height * Scale);
      RECT w, c = new RECT();
      // Twice: the first pass measures the frame (window size minus client size).
      for (int i = 0; i < 2; i++) {
        GetWindowRect(h, out w); GetClientRect(h, out c);
        SetWindowPos(h, IntPtr.Zero, 0, 0, cw + (w.R - w.L) - c.R, ch + (w.B - w.T) - c.B, 0x4 | 0x10);
        Thread.Sleep(1500);
      }
      GetClientRect(h, out c);
      if (c.R != cw || c.B != ch) { Error = "client is " + c.R + "x" + c.B + ", wanted " + cw + "x" + ch; return; }
      Width = cw; Height = ch;
      var screen = GetDC(IntPtr.Zero); var dc = CreateCompatibleDC(screen);
      var bmp = CreateCompatibleBitmap(screen, cw, ch); var old = SelectObject(dc, bmp);
      bool printed = PrintWindow(h, dc, 1 | 2);
      SelectObject(dc, old);
      var info = new BMI { size = 40, width = cw, height = -ch, planes = 1, bits = 32 };
      var data = new byte[cw * ch * 4];
      if (printed && GetDIBits(dc, bmp, 0, (uint)ch, data, ref info, 0) == ch) bits = data; else Error = "PrintWindow failed";
      DeleteObject(bmp); DeleteDC(dc); ReleaseDC(IntPtr.Zero, screen);
    });
    t.Start(); t.Join();
    return bits;
  }
}
'@

$exePath = (Resolve-Path -LiteralPath $Exe).Path
$isolated = @{
  APPDATA = "$Scratch\appdata"; LOCALAPPDATA = "$Scratch\local"; WEBVIEW2_USER_DATA_FOLDER = "$Scratch\webview2"
  GODRI_NATIVE_UI = '1'; GODRI_AGENT_TEST_PIPE = "\\.\pipe\godri-agent-v4cap-$PID"
}
$saved = @{}
try {
  foreach ($k in $isolated.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    [Environment]::SetEnvironmentVariable($k, $isolated[$k])
    if ($isolated[$k] -like "$Scratch*") { New-Item -ItemType Directory -Force $isolated[$k] | Out-Null }
  }
  $record = & (Join-Path $PSScriptRoot 'stealth-run.ps1') -File $exePath -Args $AppArgs -Log "$Scratch\app.log" -Desktop
  if ("$record" -notmatch 'pid=(\d+)') { throw "launch failed: $record" }
  $godri = [int]$Matches[1]
  $started = Get-Process -Id $godri
  @{ pid = $godri; path = $started.Path; started = "$($started.StartTime.ToFileTimeUtc())" } |
    ConvertTo-Json | Set-Content -LiteralPath $state
  Start-Sleep $Wait
  $bits = [V4Cap]::Grab("godri-stealth-$PID", $godri, $Width, $Height, 30000)
  if (-not $bits) { throw [V4Cap]::Error }
  $bmp = [Drawing.Bitmap]::new([V4Cap]::Width, [V4Cap]::Height, [Drawing.Imaging.PixelFormat]::Format32bppRgb)
  $lock = $bmp.LockBits([Drawing.Rectangle]::new(0, 0, $bmp.Width, $bmp.Height), 'WriteOnly', $bmp.PixelFormat)
  [Runtime.InteropServices.Marshal]::Copy($bits, 0, $lock.Scan0, $bits.Length)
  $bmp.UnlockBits($lock)
  # 24bpp so the PNG is plain RGB.
  $rgb = $bmp.Clone([Drawing.Rectangle]::new(0, 0, $bmp.Width, $bmp.Height), [Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $rgb.Save([IO.Path]::GetFullPath($Out, (Get-Location).Path), [Drawing.Imaging.ImageFormat]::Png)
  $rgb.Dispose(); $bmp.Dispose()
  "CAPTURE width=$([V4Cap]::Width) height=$([V4Cap]::Height) scale=$([V4Cap]::Scale.ToString([Globalization.CultureInfo]::InvariantCulture))"
} finally {
  # Only the process tree started here; never other instances. The caller removes $Scratch.
  Stop-Started
  foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
}

<#
  Isolated 100-common-sites stress benchmark: Godri vs Vivaldi (isolated scratch profiles).
  Measures launch time, process count, total WorkingSetPrivate MB, and top-5 heaviest processes
  after settling, without touching the user's running Vivaldi or Godri profiles.
#>
param(
  [string]$OutJson = (Join-Path $PSScriptRoot '..\bench-out\top100-stress\results.json'),
  [string]$Scratch = (Join-Path $env:TEMP 'godri-top100'),
  [string]$GodriExe = (Join-Path $PSScriptRoot '..\target\release\godri.exe'),
  [int]$SettleSec = 12
)

$ErrorActionPreference = 'Stop'

$winCs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Top100Win {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct PE {
    public uint dwSize, cntUsage, th32ProcessID;
    public IntPtr th32DefaultHeapID;
    public uint th32ModuleID, cntThreads, th32ParentProcessID;
    public int pcPriClassBase;
    public uint dwFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string szExeFile;
  }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)] public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
  [DllImport("kernel32", SetLastError = true)] static extern IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32First(IntPtr h, ref PE e);
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool Process32Next(IntPtr h, ref PE e);
  [DllImport("kernel32", SetLastError = true)] static extern bool CloseHandle(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);

  public static int[] Descendants(int root) {
    var parent = new Dictionary<int, int>();
    IntPtr snap = CreateToolhelp32Snapshot(2, 0);
    if (snap == new IntPtr(-1)) return new int[0];
    try {
      var e = new PE(); e.dwSize = (uint)Marshal.SizeOf(typeof(PE));
      if (Process32First(snap, ref e)) {
        do { parent[(int)e.th32ProcessID] = (int)e.th32ParentProcessID; } while (Process32Next(snap, ref e));
      }
    } finally { CloseHandle(snap); }
    var seen = new HashSet<int>();
    var q = new Queue<int>();
    q.Enqueue(root);
    while (q.Count > 0) {
      int p = q.Dequeue();
      if (!seen.Add(p)) continue;
      foreach (var kv in parent) {
        if (kv.Value == p && kv.Key != p && !seen.Contains(kv.Key)) q.Enqueue(kv.Key);
      }
    }
    return new List<int>(seen).ToArray();
  }
}
'@
if (-not ('Top100Win' -as [type])) { Add-Type -TypeDefinition $winCs }

$urls = @(
  'https://www.google.com/', 'https://www.youtube.com/', 'https://en.wikipedia.org/', 'https://github.com/',
  'https://www.reddit.com/', 'https://stackoverflow.com/', 'https://www.amazon.com/', 'https://www.linkedin.com/',
  'https://www.microsoft.com/', 'https://www.apple.com/', 'https://www.cloudflare.com/', 'https://www.netflix.com/',
  'https://www.twitch.tv/', 'https://open.spotify.com/', 'https://www.instagram.com/', 'https://x.com/',
  'https://www.facebook.com/', 'https://www.whatsapp.com/', 'https://www.tiktok.com/', 'https://www.pinterest.com/',
  'https://chatgpt.com/', 'https://claude.ai/', 'https://gemini.google.com/', 'https://www.perplexity.ai/',
  'https://www.notion.so/', 'https://www.figma.com/', 'https://www.canva.com/', 'https://trello.com/',
  'https://slack.com/', 'https://discord.com/', 'https://zoom.us/', 'https://www.dropbox.com/',
  'https://drive.google.com/', 'https://docs.google.com/', 'https://mail.google.com/', 'https://calendar.google.com/',
  'https://news.ycombinator.com/', 'https://lobste.rs/', 'https://dev.to/', 'https://medium.com/',
  'https://substack.com/', 'https://huggingface.co/', 'https://crates.io/', 'https://docs.rs/',
  'https://www.rust-lang.org/', 'https://developer.mozilla.org/', 'https://nodejs.org/', 'https://www.python.org/',
  'https://www.typescriptlang.org/', 'https://react.dev/', 'https://vuejs.org/', 'https://svelte.dev/',
  'https://www.docker.com/', 'https://kubernetes.io/', 'https://vercel.com/', 'https://supabase.com/',
  'https://www.bbc.com/', 'https://www.cnn.com/', 'https://www.reuters.com/', 'https://www.nytimes.com/',
  'https://www.theverge.com/', 'https://arstechnica.com/', 'https://techcrunch.com/', 'https://www.wired.com/',
  'https://www.globo.com/', 'https://g1.globo.com/', 'https://www.uol.com.br/', 'https://www.folha.uol.com.br/',
  'https://www.estadao.com.br/', 'https://www.mercadolivre.com.br/', 'https://www.amazon.com.br/', 'https://www.magazineluiza.com.br/',
  'https://pt.aliexpress.com/', 'https://shopee.com.br/', 'https://www.walmart.com/', 'https://www.ebay.com/',
  'https://www.booking.com/', 'https://www.airbnb.com/', 'https://www.tripadvisor.com/', 'https://www.uber.com/',
  'https://www.imdb.com/', 'https://www.rottentomatoes.com/', 'https://store.steampowered.com/', 'https://www.roblox.com/',
  'https://www.chess.com/', 'https://lichess.org/', 'https://www.duolingo.com/', 'https://www.coursera.org/',
  'https://www.khanacademy.org/', 'https://www.udemy.com/', 'https://www.paypal.com/', 'https://stripe.com/',
  'https://wise.com/', 'https://www.coinbase.com/', 'https://www.binance.com/', 'https://www.tradingview.com/',
  'https://archive.org/', 'https://www.wolframalpha.com/', 'https://www.weather.com/', 'https://example.com/'
)

$exe = (Resolve-Path $GodriExe).Path
$vivaldiExe = @("$env:LOCALAPPDATA\Vivaldi\Application\vivaldi.exe", "$env:ProgramFiles\Vivaldi\Application\vivaldi.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
$OutJson = [IO.Path]::GetFullPath($OutJson)
$Scratch = [IO.Path]::GetFullPath($Scratch)
New-Item -ItemType Directory -Force (Split-Path $OutJson) | Out-Null
if (Test-Path $Scratch) { Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $Scratch | Out-Null

function Get-SelfChainIds {
  $set = [System.Collections.Generic.HashSet[int]]::new()
  try {
    $all = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
    $map = @{}
    foreach ($p in $all) { $map[[int]$p.ProcessId] = [int]$p.ParentProcessId }
    $cur = $PID
    while ($cur -and $set.Add($cur)) {
      if (-not $map.ContainsKey($cur)) { break }
      $par = $map[$cur]
      if (-not $par -or $par -eq $cur) { break }
      $cur = $par
    }
  } catch { [void]$set.Add($PID) }
  return $set
}
$selfIds = Get-SelfChainIds

function Get-TreeStats([int]$root, [string]$marker) {
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  if ($root -gt 0) {
    foreach ($d in [Top100Win]::Descendants($root)) {
      if (-not $selfIds.Contains($d)) { [void]$ids.Add($d) }
    }
  }
  foreach ($p in @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)) {
    if ($p.CommandLine -and $marker -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$p.ProcessId)) {
      [void]$ids.Add([int]$p.ProcessId)
    }
  }
  if ($ids.Count -eq 0) { return @{ count = 0; mb = 0; top5 = @() } }
  $perf = @(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids.Contains([int]$_.IDProcess) })
  $mb = [math]::Round((($perf | Measure-Object WorkingSetPrivate -Sum).Sum) / 1MB, 1)
  $top5 = @($perf | Sort-Object WorkingSetPrivate -Descending | Select-Object -First 5 | ForEach-Object {
    [ordered]@{ name = $_.Name; pid = [int]$_.IDProcess; privateMB = [math]::Round($_.WorkingSetPrivate / 1MB, 1) }
  })
  return @{ count = $ids.Count; mb = $mb; top5 = $top5 }
}

function Stop-Run([int]$root, [string]$marker) {
  for ($i = 0; $i -lt 5; $i++) {
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    if ($root -gt 0) {
      foreach ($d in [Top100Win]::Descendants($root)) {
        if (-not $selfIds.Contains($d)) { [void]$ids.Add($d) }
      }
    }
    foreach ($p in @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)) {
      if ($p.CommandLine -and $marker -and $p.CommandLine.IndexOf($marker, [StringComparison]::OrdinalIgnoreCase) -ge 0 -and -not $selfIds.Contains([int]$p.ProcessId)) {
        [void]$ids.Add([int]$p.ProcessId)
      }
    }
    if ($ids.Count -eq 0) { break }
    foreach ($id in $ids) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Milliseconds 350
  }
}

function Measure-Browser([string]$Name, [string]$Bin, [string]$CmdLine, [hashtable]$EnvOverrides, [string]$Marker) {
  $saved = @{}
  foreach ($k in $EnvOverrides.Keys) {
    $saved[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $EnvOverrides[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item -Path "Env:$k" -Value $EnvOverrides[$k] }
  }
  $logPath = Join-Path $Scratch "$Name.log"
  $rootPid = 0
  $hwnd = [IntPtr]::Zero
  $launchMs = 0
  try {
    $t0 = [DateTime]::UtcNow
    $fs = [IO.File]::Open($logPath, 'Append', 'Write', 'ReadWrite')
    try {
      $hf = $fs.SafeFileHandle.DangerousGetHandle()
      [void][Top100Win]::SetHandleInformation($hf, 1, 1)
      $si = New-Object Top100Win+SI
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.flags = 0x1 -bor 0x100
      $si.show = 4
      $si.hout = $hf; $si.herr = $hf
      $pi = New-Object Top100Win+PI
      if (-not [Top100Win]::CreateProcess($Bin, $CmdLine, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $Bin), [ref]$si, [ref]$pi)) {
        throw "CreateProcess failed for $Name"
      }
      $rootPid = [int]$pi.pid
    } finally { $fs.Close() }

    foreach ($k in $saved.Keys) {
      if ($null -eq $saved[$k]) { Remove-Item -Path "Env:$k" -ErrorAction SilentlyContinue }
      else { Set-Item -Path "Env:$k" -Value $saved[$k] }
    }

    $dl = $t0.AddSeconds(25)
    while ([DateTime]::UtcNow -lt $dl) {
      $p = Get-Process -Id $rootPid -ErrorAction SilentlyContinue
      if ($p) {
        try { $p.Refresh() } catch {}
        if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
          $hwnd = [IntPtr]$p.MainWindowHandle
          $launchMs = [math]::Round(([DateTime]::UtcNow - $t0).TotalMilliseconds, 0)
          [void][Top100Win]::SetWindowPos($hwnd, [IntPtr]1, 0, 0, 0, 0, 0x0013)
          break
        }
      }
      Start-Sleep -Milliseconds 50
    }
    Start-Sleep -Seconds $SettleSec
    $stats = Get-TreeStats $rootPid $Marker
    return [ordered]@{
      browser = $Name
      tabs = $urls.Count
      launchMs = $launchMs
      processes = $stats.count
      privateMB = $stats.mb
      top5Processes = $stats.top5
    }
  } finally {
    if ($hwnd -ne [IntPtr]::Zero) { try { [void][Top100Win]::PostMessage($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) } catch {} }
    Start-Sleep -Milliseconds 400
    Stop-Run $rootPid $Marker
  }
}

$urlArgs = ($urls | ForEach-Object { "`"$_`"" }) -join ' '

$gDir = Join-Path $Scratch 'godri100'
$ad = Join-Path $gDir 'appdata'; $ld = Join-Path $gDir 'local'; $wv = Join-Path $gDir 'wv2'
New-Item -ItemType Directory -Force (Join-Path $ad 'Godri'), $ld, $wv | Out-Null
Set-Content -Path (Join-Path $ad 'Godri\settings.json') -Value '{"enginePolicy":"auto","restoreSession":false,"hibernateMinutes":10}' -Encoding utf8
$godriRes = Measure-Browser 'godri-100tabs' $exe "`"$exe`" $urlArgs" @{
  APPDATA = $ad; LOCALAPPDATA = $ld; WEBVIEW2_USER_DATA_FOLDER = $wv; GODRI_NATIVE_UI = $null; GODRI_WEBVIEW_UI = $null
} $gDir

$vivaldiRes = $null
if ($vivaldiExe) {
  $vDir = Join-Path $Scratch 'viv100'
  New-Item -ItemType Directory -Force $vDir | Out-Null
  $vCmd = "`"$vivaldiExe`" --user-data-dir=`"$vDir`" --no-first-run --no-default-browser-check --disable-sync --new-window $urlArgs"
  $vivaldiRes = Measure-Browser 'vivaldi-100tabs-isolated' $vivaldiExe $vCmd @{} $vDir
}

$out = [ordered]@{
  timestamp = (Get-Date).ToString('yyyy-MM-ddTHH:mm:ssK')
  urlCount = $urls.Count
  godri = $godriRes
  vivaldiIsolated = $vivaldiRes
}
$out | ConvertTo-Json -Depth 6 | Set-Content -Path $OutJson -Encoding utf8
Write-Host ("Godri   (100 tabs): procs={0,3} | RAM={1,7} MB | launch={2} ms" -f $godriRes.processes, $godriRes.privateMB, $godriRes.launchMs)
if ($vivaldiRes) {
  Write-Host ("Vivaldi (100 tabs): procs={0,3} | RAM={1,7} MB | launch={2} ms" -f $vivaldiRes.processes, $vivaldiRes.privateMB, $vivaldiRes.launchMs)
}
Write-Host "SAVED=$OutJson"
Remove-Item $Scratch -Recurse -Force -ErrorAction SilentlyContinue

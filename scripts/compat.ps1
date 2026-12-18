#Requires -Version 7
# Compatibility matrix Servo x Chromium (P4.1). Opens each test URL once per engine,
# with hidden windows and an isolated data folder, and grades what Servo draws against Chromium.
#   scripts\compat.ps1 -Out C:\tmp\compat [-Only github] [-Wait 25]
#   scripts\compat.ps1 -SelfTest        (grading logic only, no app)
# Servo has no DevTools port: it is judged by pixels (GODRI_SNAPSHOT framebuffer), not by DOM.
# A green row means "draws as much as Chromium does", not "works". Interaction is not tested.
param(
  [string]$Out = (Join-Path $env:TEMP 'godri-compat'),
  [string]$Exe = (Join-Path ($(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot '..\target' })) 'release\godri.exe'),
  [string]$Only = '',
  [int]$Wait = 25,       # seconds each page gets to produce its capture
  [int]$Settle = 20,     # seconds Servo gets to load before the snapshot window is shown
  [int]$Port = 9440,
  [switch]$SelfTest
)

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.IO; using System.Text;
public static class Px {
  // Reads a binary PPM (P6) into a BGRA buffer.
  public static byte[] PpmToBgra(string path, out int w, out int h) {
    byte[] d = File.ReadAllBytes(path); int p = 0; var t = new List<string>();
    while (t.Count < 4) {
      while (d[p] == 32 || d[p] == 10 || d[p] == 13 || d[p] == 9) p++;
      int s = p; while (!(d[p] == 32 || d[p] == 10 || d[p] == 13 || d[p] == 9)) p++;
      t.Add(Encoding.ASCII.GetString(d, s, p - s));
    }
    p++; w = int.Parse(t[1]); h = int.Parse(t[2]);
    byte[] o = new byte[w * h * 4];
    for (int i = 0; i < w * h; i++) { o[i*4] = d[p+i*3+2]; o[i*4+1] = d[p+i*3+1]; o[i*4+2] = d[p+i*3]; o[i*4+3] = 255; }
    return o;
  }
  // [0] = share of pixels that differ from the dominant color, [1] = distinct colors (4 bits per channel).
  public static double[] Stats(byte[] bgra, int w, int h) {
    var hist = new Dictionary<int, int>(); int n = w * h;
    for (int i = 0; i < n; i++) {
      int k = ((bgra[i*4] >> 4) << 8) | ((bgra[i*4+1] >> 4) << 4) | (bgra[i*4+2] >> 4);
      int c; hist.TryGetValue(k, out c); hist[k] = c + 1;
    }
    int top = 0; foreach (var v in hist.Values) if (v > top) top = v;
    return new double[] { n == 0 ? 0 : 1.0 - (double)top / n, hist.Count };
  }
}
'@

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
}
'@

# A minimized window never asks Servo to redraw, so no snapshot would be written.
# Same trick as capture.ps1: park the window off-screen and show it without activating.
function Show-OffScreen([int]$id) {
  $h = (Get-Process -Id $id -ErrorAction SilentlyContinue).MainWindowHandle
  if (-not $h -or $h -eq [IntPtr]::Zero) { return }
  [Win]::SetProcessDPIAware() | Out-Null
  [Win]::SetWindowPos($h, [IntPtr]::Zero, -3000, 0, 1600, 1000, 0x14) | Out-Null
  [Win]::ShowWindow($h, 4) | Out-Null
}

# The snapshot is taken at the 20th paint and a static page paints few times, so nudge the size to force redraws.
function Invoke-Nudge([int]$id, [int]$n) {
  $h = (Get-Process -Id $id -ErrorAction SilentlyContinue).MainWindowHandle
  if (-not $h -or $h -eq [IntPtr]::Zero) { return }
  [Win]::SetWindowPos($h, [IntPtr]::Zero, -3000, 0, 1600 + ($n % 2) * 2, 1000, 0x14) | Out-Null
}

function Get-Verdict([bool]$ServoDrew, [double]$ServoRatio, [double]$ServoColors, [double]$ChromRatio) {
  if (-not $ServoDrew) { return @('red', 'Servo não produziu imagem') }
  if ($ServoRatio -lt 0.02 -or $ServoColors -lt 4) { return @('red', 'tela em branco no Servo') }
  if ($ChromRatio -lt 0.02) { return @('yellow', 'Chromium também ficou em branco: sem referência') }
  $rel = $ServoRatio / $ChromRatio
  if ($rel -ge 0.7) { return @('green', ('Servo desenha {0:P0} do que o Chromium desenha' -f $rel)) }
  if ($rel -ge 0.35) { return @('yellow', ('Servo desenha só {0:P0} do que o Chromium desenha' -f $rel)) }
  return @('red', ('Servo desenha só {0:P0} do que o Chromium desenha' -f $rel))
}

function Test-Equal($got, $want, $name) {
  if ("$got" -ne "$want") { Write-Output "FAIL $name : got '$got' want '$want'"; $script:fails++ } else { Write-Output "ok   $name" }
}

if ($SelfTest) {
  $script:fails = 0
  Test-Equal (Get-Verdict $false 0 0 0.3)[0] 'red' 'no image is red'
  Test-Equal (Get-Verdict $true 0.0 1 0.3)[0] 'red' 'blank servo is red'
  Test-Equal (Get-Verdict $true 0.3 2 0.3)[0] 'red' 'two colors is red'
  Test-Equal (Get-Verdict $true 0.3 50 0.0)[0] 'yellow' 'blank chromium is yellow'
  Test-Equal (Get-Verdict $true 0.28 50 0.3)[0] 'green' '93% is green'
  Test-Equal (Get-Verdict $true 0.15 50 0.3)[0] 'yellow' '50% is yellow'
  Test-Equal (Get-Verdict $true 0.05 50 0.3)[0] 'red' '17% is red'
  $buf = New-Object byte[] (4 * 100 * 100)
  for ($i = 0; $i -lt 10000; $i++) { $buf[$i*4+3] = 255 }
  Test-Equal ([Px]::Stats($buf, 100, 100))[0] '0' 'flat image has ratio 0'
  for ($i = 0; $i -lt 2500; $i++) { $buf[$i*4+2] = 255 }
  $s = [Px]::Stats($buf, 100, 100)
  Test-Equal $s[0] '0.25' 'quarter painted has ratio 0.25'
  Test-Equal $s[1] '2' 'two colors counted'
  exit ($(if ($script:fails) { 1 } else { 0 }))
}

# --- test list ---
$pages = @(
  @{ site = 'controle';  name = 'example.com';          url = 'https://example.com/' },
  @{ site = 'controle';  name = 'about:blank (quebrada de propósito)'; url = 'about:blank' },
  @{ site = 'YouTube';   name = 'início';               url = 'https://www.youtube.com/' },
  @{ site = 'YouTube';   name = 'busca';                url = 'https://www.youtube.com/results?search_query=servo+browser' },
  @{ site = 'YouTube';   name = 'vídeo (/watch)';       url = 'https://www.youtube.com/watch?v=jNQXAC9IVRw' },
  @{ site = 'WhatsApp';  name = 'tela do QR';           url = 'https://web.whatsapp.com/' },
  @{ site = 'GitHub';    name = 'início';               url = 'https://github.com/' },
  @{ site = 'GitHub';    name = 'repositório';          url = 'https://github.com/servo/servo' },
  @{ site = 'GitHub';    name = 'arquivo';              url = 'https://github.com/servo/servo/blob/main/README.md' },
  @{ site = 'GitHub';    name = 'issue';                url = 'https://github.com/servo/servo/issues/1' },
  @{ site = 'GitHub';    name = 'pull request';         url = 'https://github.com/servo/servo/pull/50697' },
  @{ site = 'GitHub';    name = 'login';                url = 'https://github.com/login' }
)
if ($Only) { $pages = $pages | Where-Object { "$($_.site) $($_.name) $($_.url)" -match [regex]::Escape($Only) } }

# --- run helpers ---
New-Item -ItemType Directory -Force $Out | Out-Null
$work = Join-Path $Out 'run'
New-Item -ItemType Directory -Force $work | Out-Null
# Own copy of the exe (refreshed when the source changes): its WebView2 data folder sits beside it,
# so we never share state with another instance.
$exeCopy = Join-Path $work 'godri.exe'
$src = Get-Item (Resolve-Path $Exe)
if (-not (Test-Path $exeCopy) -or (Get-Item $exeCopy).Length -ne $src.Length -or (Get-Item $exeCopy).LastWriteTimeUtc -ne $src.LastWriteTimeUtc) {
  Copy-Item $src.FullName $exeCopy -Force -ErrorAction Stop
}
$oldAppData = $env:APPDATA
$script:live = [System.Collections.Generic.List[int]]::new()
$stealth = Join-Path $PSScriptRoot 'stealth-run.ps1'
if (-not $SelfTest -and -not (Test-Path $stealth)) { throw "stealth-run.ps1 not found at $stealth (needed to keep windows hidden)" }
$drive = Join-Path $PSScriptRoot 'ui-drive.mjs'

# Servo runs use the "auto" policy plus a learned rule for the page's host. Rules come before the built-in
# CHROMIUM_HOSTS list, so Servo opens even YouTube and WhatsApp without touching router.rs.
function Start-Run([string]$engine, [string]$url, [string]$tag) {
  $data = Join-Path $work "appdata-$tag"
  Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
  $dir = Join-Path $data 'Godri'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $policy = if ($engine -eq 'servo') { 'auto' } else { 'chromium' }
  '{"enginePolicy":"' + $policy + '"}' | Set-Content (Join-Path $dir 'settings.json') -Encoding ascii
  if ($engine -eq 'servo' -and $url -like 'http*') {
    $h = ([uri]$url).Host.ToLowerInvariant() -replace '^www\.', ''
    ('{"' + $h + '":"servo"}') | Set-Content (Join-Path $dir 'engine-rules.json') -Encoding ascii
  }
  Remove-Item "$exeCopy.WebView2" -Recurse -Force -ErrorAction SilentlyContinue
  $env:APPDATA = $data
  $log = Join-Path $Out "$tag.log"
  $line = & $stealth -Path $exeCopy -Args $url -Log $log
  if ("$line" -match 'pid=(\d+)') { $script:live.Add([int]$Matches[1]); return [int]$Matches[1] }
  return 0
}
function Stop-Run([int]$id) { if ($id) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue; $script:live.Remove($id) | Out-Null }; Start-Sleep 2 }
# Runs on every exit path (error, Ctrl+C, success): kills leftover processes, restores the environment, drops temp profiles.
function Clear-Run {
  foreach ($id in @($script:live)) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
  $script:live.Clear()
  $env:APPDATA = $oldAppData
  $env:GODRI_DEVTOOLS_PORT = $null; $env:GODRI_SNAPSHOT = $null; $env:PORT = $null; $env:TARGET = $null
  Start-Sleep 1
  Get-ChildItem $work -Directory -Filter 'appdata-*' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
  Remove-Item "$exeCopy.WebView2" -Recurse -Force -ErrorAction SilentlyContinue
}

function Read-Png([string]$path) {
  $bmp = New-Object System.Drawing.Bitmap $path
  $rect = New-Object System.Drawing.Rectangle 0, 0, $bmp.Width, $bmp.Height
  $data = $bmp.LockBits($rect, 'ReadOnly', 'Format32bppArgb')
  $buf = New-Object byte[] ($data.Stride * $bmp.Height)
  [Runtime.InteropServices.Marshal]::Copy($data.Scan0, $buf, 0, $buf.Length)
  $bmp.UnlockBits($data)
  $r = @{ buf = $buf; w = $bmp.Width; h = $bmp.Height; bmp = $bmp }
  return $r
}
function ConvertTo-Bitmap([byte[]]$bgra, [int]$w, [int]$h) {
  $bmp = New-Object System.Drawing.Bitmap $w, $h, 'Format32bppArgb'
  $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
  $data = $bmp.LockBits($rect, 'WriteOnly', 'Format32bppArgb')
  [Runtime.InteropServices.Marshal]::Copy($bgra, 0, $data.Scan0, $bgra.Length)
  $bmp.UnlockBits($data)
  return $bmp
}
function Save-SideBySide($servoBmp, $chromBmp, [string]$path) {
  $w = 0; $h = 0
  foreach ($b in @($servoBmp, $chromBmp)) { if ($b) { $w += $b.Width; $h = [Math]::Max($h, $b.Height) } }
  if ($w -eq 0) { return }
  $img = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($img)
  $g.Clear([System.Drawing.Color]::Gray)
  $x = 0
  foreach ($b in @($servoBmp, $chromBmp)) { if ($b) { $g.DrawImage($b, $x, 0, $b.Width, $b.Height); $x += $b.Width } }
  $g.Dispose(); $img.Save($path); $img.Dispose()
}

$probe = "(()=>({text:(document.body&&document.body.innerText||'').length,elements:document.getElementsByTagName('*').length,images:document.images.length,fcp:Math.round((performance.getEntriesByType('paint').find(p=>p.name==='first-contentful-paint')||{}).startTime||0)}))()"
$results = @()
$i = 0
try {
foreach ($p in $pages) {
  $i++; $tag = "{0:D2}" -f $i
  Write-Output "[$tag] $($p.site) / $($p.name)"
  $row = [ordered]@{ site = $p.site; page = $p.name; url = $p.url; servo = ''; chromium = ''; verdict = ''; reason = ''; servoRatio = 0; chromRatio = 0; chromProbe = ''; consoleErrors = ''; servoSeconds = '' }

  # Chromium: DevTools port gives the DOM probe, console errors and a screenshot.
  $chromBmp = $null; $chromRatio = 0.0
  $env:GODRI_DEVTOOLS_PORT = "$Port"; $env:GODRI_SNAPSHOT = $null
  $id = Start-Run 'chromium' $p.url "c$tag"
  Start-Sleep $Wait
  $png = Join-Path $Out "$tag-chromium.png"
  $hostPart = if ($p.url -like 'http*') { ([uri]$p.url).Host } else { 'about:blank' }
  $steps = '[["errors"],["js",' + (ConvertTo-Json $probe) + '],["shot","' + "$tag-chromium" + '"]]'
  $env:PORT = "$Port"; $env:TARGET = $hostPart
  $outTxt = & node $drive $Out $steps 2>&1
  Stop-Run $id
  $env:GODRI_DEVTOOLS_PORT = $null
  $row.consoleErrors = ($outTxt | Where-Object { $_ -match '^ERRORS ' } | Select-Object -First 1) -replace '^ERRORS ', ''
  $row.chromProbe = ($outTxt | Where-Object { $_ -match '^\{.*\}$' } | Select-Object -First 1)
  if (Test-Path $png) {
    $c = Read-Png $png; $chromBmp = $c.bmp
    $st = [Px]::Stats($c.buf, $c.w, $c.h); $chromRatio = $st[0]
    $row.chromium = if ($chromRatio -ge 0.02) { 'desenhou' } else { 'em branco' }
  } else { $row.chromium = 'sem captura' }
  $row.chromRatio = [Math]::Round($chromRatio, 3)

  # Servo: no DevTools port; the framebuffer snapshot is the only evidence.
  $servoBmp = $null; $drew = $false; $sr = 0.0; $sc = 0.0
  $ppm = Join-Path $Out "$tag-servo.ppm"
  Remove-Item $ppm -ErrorAction SilentlyContinue
  $env:GODRI_SNAPSHOT = $ppm
  $t0 = Get-Date
  $id = Start-Run 'servo' $p.url "s$tag"
  Start-Sleep $Settle
  Show-OffScreen $id
  $n = 0
  while (((Get-Date) - $t0).TotalSeconds -lt ($Settle + $Wait) -and -not (Test-Path $ppm)) { Invoke-Nudge $id (++$n); Start-Sleep -Milliseconds 400 }
  $row.servoSeconds = [Math]::Round(((Get-Date) - $t0).TotalSeconds, 1)
  Start-Sleep 1
  Stop-Run $id
  $env:GODRI_SNAPSHOT = $null
  if (Test-Path $ppm) {
    $w = 0; $h = 0
    $buf = [Px]::PpmToBgra($ppm, [ref]$w, [ref]$h)
    $st = [Px]::Stats($buf, $w, $h); $sr = $st[0]; $sc = $st[1]; $drew = $true
    $servoBmp = ConvertTo-Bitmap $buf $w $h
    $servoBmp.Save((Join-Path $Out "$tag-servo.png"))
    Remove-Item $ppm
  }
  $row.servo = if (-not $drew) { 'sem imagem' } elseif ($sr -ge 0.02) { 'desenhou' } else { 'em branco' }
  $row.servoRatio = [Math]::Round($sr, 3)
  $v = Get-Verdict $drew $sr $sc $chromRatio
  $row.verdict = $v[0]; $row.reason = $v[1]
  Save-SideBySide $servoBmp $chromBmp (Join-Path $Out "$tag-lado-a-lado.png")
  if ($servoBmp) { $servoBmp.Dispose() }; if ($chromBmp) { $chromBmp.Dispose() }
  $results += [pscustomobject]$row
  $results | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $Out 'results.json') -Encoding utf8
}
} finally { Clear-Run }

$mark = @{ green = 'verde'; yellow = 'amarelo'; red = 'vermelho' }
$md = @('| Site | Página | Servo | Chromium | Veredito | Motivo | Erros de console (Chromium) |', '|---|---|---|---|---|---|---|')
foreach ($r in $results) { $md += "| $($r.site) | $($r.page) | $($r.servo) | $($r.chromium) | $($mark[$r.verdict]) | $($r.reason) | $($r.consoleErrors) |" }
$md | Set-Content (Join-Path $Out 'report.md') -Encoding utf8
Write-Output "pronto: $Out\report.md"

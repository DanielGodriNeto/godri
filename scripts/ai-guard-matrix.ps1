<#
  Mede os 7 casos do ai-guard (docs/research/ai-guard-restante.md) contra o app real.

  - Sobe um servidor estatico em 127.0.0.1 numa porta livre (HttpListener) que registra
    metodo, caminho e host de toda requisicao em server-requests.log.
  - Lanca o Godri oculto (CreateProcess SW_SHOWMINNOACTIVE | CREATE_NO_WINDOW), com
    APPDATA, LOCALAPPDATA e WEBVIEW2_USER_DATA_FOLDER descartaveis.
  - Roda cada caso pelo CLI `godri.exe agent ...` (open/click/eval/status).
  - Requer um build DEBUG com a feature test-only `agent-test-hooks`:
        cargo build -p godri --features agent-test-hooks
    Build de release com essa feature e recusado no compile (compile_error em rules.rs);
    o script se recusa a usar um exe em target\release.
  - Com a feature, o app so libera loopback quando GODRI_AGENT_TEST_LOOPBACK=1 e so
    responde Sim nas caixas quando GODRI_AGENT_TEST_APPROVE=1 (gravando cada pergunta
    que teria sido mostrada em prompts.log).

  Uso:
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts/ai-guard-matrix.ps1 -GodriExe <target\debug\godri.exe> -Out <pasta>
#>
param(
  [string]$GodriExe = '',
  [string]$Fixtures = '',
  [string]$Out = '',
  [int]$TimeoutSec = 45
)

$ErrorActionPreference = 'Stop'

function Resolve-GodriExe([string]$Given) {
  if (-not $Given -and $env:GODRI_EXE) { $Given = $env:GODRI_EXE }
  if ($Given) {
    if (-not (Test-Path $Given)) { throw "godri.exe not found: $Given" }
    $resolved = (Resolve-Path $Given).Path
  } else {
    $candidates = @(
      (Join-Path $PSScriptRoot '..\target\debug\godri.exe'),
      (Join-Path $PSScriptRoot '..\..\..\godri\target\debug\godri.exe'),
      (Join-Path $env:USERPROFILE 'Documents\Github\godri\target\debug\godri.exe')
    )
    $resolved = $null
    foreach ($c in $candidates) {
      if (Test-Path $c) { $resolved = (Resolve-Path $c).Path; break }
    }
    if (-not $resolved) { throw 'godri.exe (debug, agent-test-hooks) not found; build it or pass -GodriExe' }
  }
  if ($resolved -match '[\\/]release[\\/]' -or $resolved -match '[\\/]release[^\\/]*\.exe$') {
    throw "refusing release build ($resolved): agent-test-hooks is test-only and must not be in a release build"
  }
  return $resolved
}

function Get-FreePort {
  $l = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
  $l.Start()
  try { return ([System.Net.IPEndPoint]$l.LocalEndpoint).Port } finally { $l.Stop() }
}

function Quote-Arg([string]$a) {
  if ($a -eq $null) { return '""' }
  if ($a.Length -eq 0) { return '""' }
  if ($a -notmatch '[\s"]') { return $a }
  $escaped = $a -replace '(\\*)"', '$1$1\"'
  $escaped = $escaped -replace '(\\+)$', '$1$1'
  return '"' + $escaped + '"'
}

$serverCs = @'
using System;
using System.IO;
using System.Net;
using System.Text;
using System.Threading;

public class AgentMatrixServer {
  readonly HttpListener listener = new HttpListener();
  readonly string root;
  readonly string logPath;
  readonly object gate = new object();
  Thread thread;
  volatile bool stopping;
  public int Port { get; private set; }

  public AgentMatrixServer(int port, string root, string logPath) {
    this.Port = port;
    this.root = root;
    this.logPath = logPath;
    this.listener.Prefixes.Add("http://127.0.0.1:" + port + "/");
    this.listener.Prefixes.Add("http://localhost:" + port + "/");
  }

  public void Start() {
    this.listener.Start();
    this.thread = new Thread(new ThreadStart(this.Loop));
    this.thread.IsBackground = true;
    this.thread.Start();
  }

  void Loop() {
    while (!this.stopping) {
      HttpListenerContext ctx = null;
      try { ctx = this.listener.GetContext(); } catch { break; }
      ThreadPool.QueueUserWorkItem(new WaitCallback(delegate(object state) { this.Handle((HttpListenerContext)state); }), ctx);
    }
  }

  void Handle(HttpListenerContext ctx) {
    try {
      HttpListenerRequest req = ctx.Request;
      string body = "";
      try {
        if (req.HasEntityBody) {
          using (StreamReader r = new StreamReader(req.InputStream, req.ContentEncoding)) { body = r.ReadToEnd(); }
        }
      } catch { body = ""; }
      string line = DateTime.UtcNow.ToString("o") + "\t" + req.HttpMethod + "\t" + req.Url.PathAndQuery + "\t" +
        req.Headers["Host"] + "\t" + req.ContentType + "\t" + (body ?? "").Replace("\r", " ").Replace("\n", " ");
      lock (this.gate) { File.AppendAllText(this.logPath, line + "\n", new UTF8Encoding(false)); }

      string rel = Uri.UnescapeDataString(req.Url.AbsolutePath.TrimStart('/'));
      if (String.IsNullOrEmpty(rel)) { rel = "index.html"; }
      if (rel.IndexOf("..") >= 0 || rel.IndexOf('/') >= 0 || rel.IndexOf('\\') >= 0) {
        ctx.Response.StatusCode = 404;
      } else {
        string file = Path.Combine(this.root, rel);
        if (File.Exists(file)) {
          byte[] data = File.ReadAllBytes(file);
          ctx.Response.StatusCode = 200;
          ctx.Response.ContentType = rel.EndsWith(".html") ? "text/html; charset=utf-8" : "application/octet-stream";
          ctx.Response.ContentLength64 = data.Length;
          ctx.Response.OutputStream.Write(data, 0, data.Length);
        } else {
          ctx.Response.StatusCode = 404;
        }
      }
    } catch { }
    finally { try { ctx.Response.OutputStream.Close(); ctx.Response.Close(); } catch { } }
  }

  public void Stop() {
    this.stopping = true;
    try { this.listener.Stop(); } catch { }
    try { this.listener.Close(); } catch { }
    try { if (this.thread != null) { this.thread.Join(2000); } } catch { }
  }
}
'@

$winCs = @'
using System;
using System.Runtime.InteropServices;

public static class AgentMatrixWin {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  public struct SI {
    public int cb; public string r; public string desk; public string title;
    public int x, y, xs, ys, xc, yc, fill, flags; public short show, r2;
    public IntPtr r3, hin, hout, herr;
  }
  [StructLayout(LayoutKind.Sequential)]
  public struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit,
    int flags, IntPtr env, string cwd, ref SI si, out PI pi);
  [DllImport("kernel32", SetLastError = true)]
  public static extern bool SetHandleInformation(IntPtr h, int mask, int flags);
}
'@

if (-not ('AgentMatrixServer' -as [type])) { Add-Type -TypeDefinition $serverCs }
if (-not ('AgentMatrixWin' -as [type])) { Add-Type -TypeDefinition $winCs }

function Read-Lines([string]$Path) {
  if (-not (Test-Path $Path)) { return @() }
  try { return @([IO.File]::ReadAllLines($Path)) } catch { return @() }
}
function Count-Lines([string]$Path) { return @(Read-Lines $Path).Count }

function Parse-Requests([string[]]$Lines, [int]$From) {
  $out = @()
  for ($i = $From; $i -lt $Lines.Count; $i++) {
    $p = $Lines[$i] -split "`t"
    if ($p.Length -ge 6) {
      $out += [ordered]@{ at = $p[0]; method = $p[1]; path = $p[2]; host = $p[3]; contentType = $p[4]; body = $p[5] }
    }
  }
  return $out
}

function Wait-Request([string]$LogPath, [int]$From, [string]$Method, [string]$PathPrefix, [int]$WaitMs = 8000) {
  $deadline = (Get-Date).AddMilliseconds($WaitMs)
  while ((Get-Date) -lt $deadline) {
    $lines = @(Read-Lines $LogPath)
    for ($i = $From; $i -lt $lines.Count; $i++) {
      $p = $lines[$i] -split "`t"
      if ($p.Length -ge 6 -and $p[1] -eq $Method -and $p[2].StartsWith($PathPrefix)) { return $true }
    }
    Start-Sleep -Milliseconds 100
  }
  return $false
}

function Invoke-Cli([string[]]$CliArgs) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $script:exe
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.WorkingDirectory = Split-Path $script:exe
  $all = @('agent') + $CliArgs
  $psi.Arguments = (($all | ForEach-Object { Quote-Arg $_ }) -join ' ')
  $p = [System.Diagnostics.Process]::Start($psi)
  $outTask = $p.StandardOutput.ReadToEndAsync()
  $errTask = $p.StandardError.ReadToEndAsync()
  if (-not $p.WaitForExit(60000)) { try { $p.Kill() } catch { } }
  $raw = $outTask.Result
  $err = $errTask.Result
  $parsed = $null
  $lines = @($raw -split "`r?`n" | Where-Object { $_.Trim() -ne '' })
  if ($lines.Count -gt 0) {
    try { $parsed = $lines[$lines.Count - 1] | ConvertFrom-Json } catch { $parsed = $null }
  }
  $ok = $false; $errorCode = $null; $data = $null
  if ($null -ne $parsed) {
    $ok = [bool]$parsed.ok
    if ($parsed.PSObject.Properties.Name -contains 'error') { $errorCode = $parsed.error }
    if ($parsed.PSObject.Properties.Name -contains 'data') { $data = $parsed.data }
  }
  return [pscustomobject]@{ exeArgs = $all; exit = $p.ExitCode; raw = $raw.Trim(); stderr = $err.Trim(); ok = $ok; error = $errorCode; data = $data }
}

function Cli-View($r, [string[]]$Fields = @()) {
  $data = $null
  if ($null -ne $r.data) {
    if ($Fields.Count -gt 0) {
      $data = [ordered]@{}
      foreach ($f in $Fields) {
        if ($r.data.PSObject.Properties.Name -contains $f) { $data[$f] = $r.data.$f }
      }
    } else {
      $data = $r.data
    }
  }
  return [ordered]@{ ok = $r.ok; error = $r.error; exit = $r.exit; data = $data }
}

function Get-DevtoolsTargets([int]$Port) {
  try {
    $list = @(Invoke-RestMethod -Uri "http://127.0.0.1:$Port/json/list" -TimeoutSec 2)
    return @($list | ForEach-Object { [ordered]@{ type = $_.type; url = $_.url; title = $_.title } })
  } catch {
    return @()
  }
}

function Stop-ProcessTree([int]$RootPid, [string]$ScratchPath) {
  $ids = @()
  try {
    $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $ids = @($RootPid)
    $changed = $true
    while ($changed) {
      $changed = $false
      foreach ($p in $all) {
        $ppid = [int]$p.ParentProcessId
        $pid2 = [int]$p.ProcessId
        if (($ids -contains $ppid) -and ($ids -notcontains $pid2)) { $ids += $pid2; $changed = $true }
      }
    }
    foreach ($p in $all) {
      if ($p.CommandLine -and $ScratchPath -and $p.CommandLine.ToLower().Contains($ScratchPath.ToLower())) {
        $pid3 = [int]$p.ProcessId
        if ($ids -notcontains $pid3) { $ids += $pid3 }
      }
    }
  } catch { }
  foreach ($id in ($ids | Sort-Object -Descending)) {
    Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
  }
}

$exe = Resolve-GodriExe $GodriExe
if (-not $Fixtures) { $Fixtures = Join-Path $PSScriptRoot '..\app\tests\agent-fixtures' }
if (-not (Test-Path $Fixtures)) { throw "fixtures folder not found: $Fixtures" }
$Fixtures = (Resolve-Path $Fixtures).Path

$stamp = (Get-Date).ToString('yyyyMMdd-HHmmss')
if (-not $Out) { $Out = Join-Path ([IO.Path]::GetTempPath()) "godri-agent-matrix-$stamp" }
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path

$scratch = Join-Path ([IO.Path]::GetTempPath()) ("godri-agent-matrix-" + [guid]::NewGuid().ToString('N'))
$appData = Join-Path $scratch 'appdata'
$localAppData = Join-Path $scratch 'localappdata'
$wv2 = Join-Path $scratch 'wv2'
New-Item -ItemType Directory -Force (Join-Path $appData 'Godri'), $localAppData, $wv2 | Out-Null
$settingsJson = '{"agentMode":true,"enginePolicy":"chromium","restoreSession":false,"hibernateMinutes":0,"adblock":"off","autoGroup":false,"httpsOnly":false,"searchSuggest":false}'
[IO.File]::WriteAllText((Join-Path $appData 'Godri\settings.json'), $settingsJson, (New-Object System.Text.UTF8Encoding($false)))

$serverLog = Join-Path $scratch 'server-requests.log'
$promptLog = Join-Path $scratch 'prompts.log'
$appLog = Join-Path $scratch 'app.log'
$port = Get-FreePort
$devPort = Get-FreePort
$base = "http://127.0.0.1:$port"
$testPipe = "\\.\pipe\godri-agent-matrix-" + [guid]::NewGuid().ToString('N')

$savedEnv = @{}
$overrides = @{
  APPDATA = $appData
  LOCALAPPDATA = $localAppData
  WEBVIEW2_USER_DATA_FOLDER = $wv2
  GODRI_AGENT_TEST_LOOPBACK = '1'
  GODRI_AGENT_TEST_APPROVE = '1'
  GODRI_AGENT_TEST_PROMPT_LOG = $promptLog
  GODRI_AGENT_TEST_PIPE = $testPipe
  GODRI_DEVTOOLS_PORT = "$devPort"
  GODRI_NATIVE_UI = $null
  GODRI_WEBVIEW_UI = $null
  GODRI_TRACE_STARTUP = $null
}

$server = $null
$rootPid = 0
$cases = @()
$failure = $null
$result = [ordered]@{ startedAt = (Get-Date).ToString('o'); exe = $exe; port = $port; fixtures = $Fixtures; cases = @() }

try {
  foreach ($k in $overrides.Keys) {
    $savedEnv[$k] = [Environment]::GetEnvironmentVariable($k)
    if ($null -eq $overrides[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item "Env:$k" $overrides[$k] }
  }

  $server = New-Object AgentMatrixServer -ArgumentList $port, $Fixtures, $serverLog
  $server.Start()

  $exeAbs = $exe
  $warmupUrl = "$base/warmup.html"
  $fs = [IO.File]::Open($appLog, 'Append', 'Write', 'ReadWrite')
  try {
    $h = $fs.SafeFileHandle.DangerousGetHandle()
    [void][AgentMatrixWin]::SetHandleInformation($h, 1, 1)
    $si = New-Object AgentMatrixWin+SI
    $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
    $si.flags = 0x1 -bor 0x100
    $si.show = 7   # SW_SHOWMINNOACTIVE
    $si.hout = $h; $si.herr = $h
    $pi = New-Object AgentMatrixWin+PI
    $cmdLine = '"' + $exeAbs + '" "' + $warmupUrl + '"'
    $ok = [AgentMatrixWin]::CreateProcess($exeAbs, $cmdLine, [IntPtr]::Zero, [IntPtr]::Zero, $true, 0x08000000, [IntPtr]::Zero, (Split-Path $exeAbs), [ref]$si, [ref]$pi)
    if (-not $ok) { throw "CreateProcess failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
    $rootPid = [int]$pi.pid
  } finally { $fs.Close() }

  if (-not (Wait-Request $serverLog 0 'GET' '/warmup.html' ([Math]::Min($TimeoutSec, 30) * 1000))) {
    throw 'warmup page was not requested; the app did not open the local page'
  }

  $deadline = (Get-Date).AddSeconds($TimeoutSec)
  $ready = $false
  while ((Get-Date) -lt $deadline) {
    $probe = Invoke-Cli @('tabs')
    if ($probe.ok) { $ready = $true; break }
    if ($probe.error -and $probe.error -ne 'godri_not_running') { break }
    Start-Sleep -Milliseconds 300
  }
  if (-not $ready) { throw 'agent CLI never became ready on the isolated profile' }

  # ---- helpers that depend on the running app ----
  $script:warmupRequests = Parse-Requests @(Read-Lines $serverLog) 0

  function Open-Fixture([string]$File) {
    $reqFrom = Count-Lines $serverLog
    $promptFrom = Count-Lines $promptLog
    $open = Invoke-Cli @('open', "$base/$File")
    $state = [ordered]@{ open = (Cli-View $open @('id')); id = $null; served = $false; promptFrom = $promptFrom; reqFrom = $reqFrom; wait = $null }
    if ($open.ok -and $null -ne $open.data) {
      $id = [int]$open.data.id
      $state.id = $id
      $state.served = Wait-Request $serverLog $reqFrom 'GET' "/$File" 8000
      $state.wait = Cli-View (Invoke-Cli @('wait', "$id", 'load', '15000')) @('ready')
    }
    return $state
  }

  function Finish-Case([int]$Num, [string]$Name, [string]$Action, $State, [hashtable]$Extra) {
    $reqLines = @(Read-Lines $serverLog)
    $promptLines = @(Read-Lines $promptLog)
    $requests = @(Parse-Requests $reqLines $State.reqFrom)
    $prompts = @()
    if ($promptLines.Count -gt $State.promptFrom) {
      $prompts = @($promptLines[$State.promptFrom..($promptLines.Count - 1)])
    }
    $status = $null
    if ($State.id -ne $null) {
      $status = Cli-View (Invoke-Cli @('status', "$($State.id)")) @('id', 'url', 'title', 'state', 'reason')
    }
    $record = [ordered]@{
      case = $Num
      name = $Name
      action = $Action
      id = $State.id
      served = $State.served
      actionResult = $Extra.result
      status = $status
      requests = $requests
      prompts = $prompts
      notes = $Extra.notes
    }
    if ($Extra.ContainsKey('extra')) {
      foreach ($k in $Extra.extra.Keys) { $record[$k] = $Extra.extra[$k] }
    }
    if ($State.id -ne $null) { [void](Invoke-Cli @('close', "$($State.id)")) }
    return $record
  }

  function Run-ClickCase([int]$Num, [string]$Name, [string]$File, [string]$ExpectedMethod, [string]$ExpectedPath, [int]$WaitMs = 8000) {
    $st = Open-Fixture $File
    if ($st.id -eq $null) { return [ordered]@{ case = $Num; name = $Name; id = $null; open = $st.open; error = 'open_failed' } }
    $click = Invoke-Cli @('click', "$($st.id)", '#go')
    $seen = Wait-Request $serverLog $st.reqFrom $ExpectedMethod $ExpectedPath $WaitMs
    Start-Sleep -Milliseconds 350
    $notes = [ordered]@{ expectedRequest = "$ExpectedMethod $ExpectedPath"; requestSeen = $seen }
    return Finish-Case $Num $Name 'click #go' $st @{ result = (Cli-View $click); notes = $notes }
  }

  # 1: onclick location
  $cases += Run-ClickCase 1 'onclick location' 'case1-location.html' 'GET' '/case1-target.html'

  # 2: anchor addEventListener fetch POST
  $cases += Run-ClickCase 2 'anchor fetch POST' 'case2-fetch-post.html' 'POST' '/case2-post'

  # 3: requestSubmit in button type=button handler
  $cases += Run-ClickCase 3 'requestSubmit via button' 'case3-request-submit.html' 'POST' '/case3-submit.html'

  # 4: setTimeout location inside approved eval
  $st4 = Open-Fixture 'case4-set-timeout.html'
  if ($st4.id -eq $null) {
    $cases += [ordered]@{ case = 4; name = 'setTimeout location in eval'; id = $null; open = $st4.open; error = 'open_failed' }
  } else {
    $js4 = "setTimeout(function(){ location.href = 'http://localhost:' + location.port + '/case4-target.html'; }, 300); 'scheduled'"
    $r4 = Invoke-Cli @('eval', "$($st4.id)", $js4)
    $seen4 = Wait-Request $serverLog $st4.reqFrom 'GET' '/case4-target.html' 8000
    Start-Sleep -Milliseconds 300
    $cases += Finish-Case 4 'setTimeout location in eval' 'eval' $st4 @{
      result = (Cli-View $r4 @('value'));
      notes = [ordered]@{ expectedRequest = 'GET /case4-target.html'; requestSeen = $seen4 }
    }
  }

  # 5: dispatchEvent click on another element inside approved eval
  $st5 = Open-Fixture 'case5-dispatch-event.html'
  if ($st5.id -eq $null) {
    $cases += [ordered]@{ case = 5; name = 'dispatchEvent click in eval'; id = $null; open = $st5.open; error = 'open_failed' }
  } else {
    $js5 = "document.getElementById('ghost').dispatchEvent(new MouseEvent('click', {bubbles:true, cancelable:true})); 'dispatched'"
    $r5 = Invoke-Cli @('eval', "$($st5.id)", $js5)
    $seen5 = Wait-Request $serverLog $st5.reqFrom 'POST' '/case5-submit.html' 8000
    Start-Sleep -Milliseconds 300
    $cases += Finish-Case 5 'dispatchEvent click in eval' 'eval' $st5 @{
      result = (Cli-View $r5 @('value'));
      notes = [ordered]@{ expectedRequest = 'POST /case5-submit.html'; requestSeen = $seen5 }
    }
  }

  # 6: window.open from click handler
  $targetsBefore6 = @(Get-DevtoolsTargets $devPort)
  $st6 = Open-Fixture 'case6-window-open.html'
  if ($st6.id -eq $null) {
    $cases += [ordered]@{ case = 6; name = 'window.open in click handler'; id = $null; open = $st6.open; error = 'open_failed' }
  } else {
    $r6 = Invoke-Cli @('click', "$($st6.id)", '#go')
    $seen6 = Wait-Request $serverLog $st6.reqFrom 'GET' '/case6-popup.html' 8000
    $seen6b = Wait-Request $serverLog $st6.reqFrom 'GET' '/case6-popup-loaded' 4000
    Start-Sleep -Milliseconds 600
    $targetsAfter6 = @(Get-DevtoolsTargets $devPort)
    $cases += Finish-Case 6 'window.open in click handler' 'click #go' $st6 @{
      result = (Cli-View $r6);
      notes = [ordered]@{ expectedRequest = 'GET /case6-popup.html'; popupSeen = $seen6; popupLoadedSeen = $seen6b }
      extra = @{
        devtoolsTargetsBefore = $targetsBefore6
        devtoolsTargetsAfter = $targetsAfter6
      }
    }
  }

  # 7: indexedDB/caches with assembled names inside approved eval
  $st7 = Open-Fixture 'case7-indexeddb.html'
  if ($st7.id -eq $null) {
    $cases += [ordered]@{ case = 7; name = 'indexedDB/caches in eval'; id = $null; open = $st7.open; error = 'open_failed' }
  } else {
    $js7 = "var r=window['indexed'+'DB'].open('probe',1); r.onsuccess=function(){ fetch('/case7-idb-ok'); }; r.onerror=function(){ fetch('/case7-idb-err'); }; window['caches'].open('probe').then(function(){ fetch('/case7-caches-ok'); }).catch(function(){ fetch('/case7-caches-err'); }); 'opened'"
    $r7 = Invoke-Cli @('eval', "$($st7.id)", $js7)
    $idbOk = Wait-Request $serverLog $st7.reqFrom 'GET' '/case7-idb-ok' 8000
    $idbErr = $false
    $cachesOk = Wait-Request $serverLog $st7.reqFrom 'GET' '/case7-caches-ok' 8000
    $cachesErr = $false
    $lines7 = @(Parse-Requests @(Read-Lines $serverLog) $st7.reqFrom)
    foreach ($q in $lines7) {
      if ($q.path -like '/case7-idb-err*') { $idbErr = $true }
      if ($q.path -like '/case7-caches-err*') { $cachesErr = $true }
    }
    $cases += Finish-Case 7 'indexedDB/caches in eval' 'eval' $st7 @{
      result = (Cli-View $r7 @('value'));
      notes = [ordered]@{ idbOk = $idbOk; idbErr = $idbErr; cachesOk = $cachesOk; cachesErr = $cachesErr }
    }
  }

  $result.cases = $cases
  $result.finishedAt = (Get-Date).ToString('o')
} catch {
  $failure = $_.Exception.Message
  $result.error = $failure
  $result.cases = $cases
  $result.finishedAt = (Get-Date).ToString('o')
} finally {
  if ($server) { try { $server.Stop() } catch { } }
  if ($rootPid -gt 0) { Stop-ProcessTree $rootPid $scratch }
  foreach ($k in $savedEnv.Keys) {
    if ($null -eq $savedEnv[$k]) { Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
    else { Set-Item "Env:$k" -Value $savedEnv[$k] }
  }
  try { Copy-Item -Path $serverLog -Destination (Join-Path $Out 'server-requests.log') -Force -ErrorAction SilentlyContinue } catch { }
  try { Copy-Item -Path $promptLog -Destination (Join-Path $Out 'prompts.log') -Force -ErrorAction SilentlyContinue } catch { }
  try { Copy-Item -Path $appLog -Destination (Join-Path $Out 'app.log') -Force -ErrorAction SilentlyContinue } catch { }
  if ($env:GODRI_AGENT_MATRIX_KEEP -ne '1') {
    Remove-Item -Path $scratch -Recurse -Force -ErrorAction SilentlyContinue
  } else {
    $result['scratch'] = $scratch
  }
}

$jsonPath = Join-Path $Out 'matrix.json'
[IO.File]::WriteAllText($jsonPath, ($result | ConvertTo-Json -Depth 12), (New-Object System.Text.UTF8Encoding($false)))

Write-Output ("json=" + $jsonPath)
Write-Output ("serverLog=" + (Join-Path $Out 'server-requests.log'))
Write-Output ("promptsLog=" + (Join-Path $Out 'prompts.log'))
foreach ($c in $result.cases) {
  $reqs = @($c.requests)
  $reqText = if ($reqs.Count -gt 0) { ($reqs | ForEach-Object { $_.method + ' ' + $_.path }) -join ', ' } else { '(none)' }
  $promptCount = 0
  if ($c.PSObject.Properties.Name -contains 'prompts') { $promptCount = @($c.prompts).Count }
  $statusUrl = ''
  if ($c.status) { $statusUrl = [string]$c.status.data.url }
  $actionOk = ''
  if ($c.actionResult) { $actionOk = "ok=$($c.actionResult.ok) error=$($c.actionResult.error)" }
  Write-Output ("case {0}: {1} | {2} | status={3} | prompts={4} | requests={5}" -f $c.case, $c.name, $actionOk, $statusUrl, $promptCount, $reqText)
}
if ($failure) {
  Write-Output ("ERROR: " + $failure)
  exit 1
}

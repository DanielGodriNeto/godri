// Captures the native UI and the v4 mockup at the same sizes and writes a pixel diff.
// usage: node scripts/v4-compare.mjs --exe <app> --max <0-100> [--out dir] [--sizes 1280x800,640x800]
//        [--screen t2-inicio] [--vars motion:still] [--tol 0-254] [--mockup path]
// Exit code: 0 ok, 1 a size is above --max, 2 bad arguments or no comparable capture.
import { spawn, execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { decode, diffFiles } from './png-diff.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
// In a worktree, guia/ (out of git) lives in the main checkout.
const mainRoot = dirname(execFileSync('git', ['-C', root, 'rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8', windowsHide: true }).trim());
const find = (path) => [join(root, path), join(mainRoot, path)].find(existsSync) ?? join(root, path);
const CHROME = process.env.CHROME || 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

function number(name, text, max) {
  const n = Number(text);
  if (!text?.trim() || !(n >= 0 && n <= max)) throw new Error(`--${name} must be a number from 0 to ${max}`);
  return n;
}

// Screens the native app draws from launch args. godri://settings opens a tab but draws the start
// page (native_ui/mod.rs:1194-1196); the settings panel opens only by click (mod.rs:444-446), so it is not listed.
export const SCREEN_ARGS = { 't2-inicio': [] };

export function parseOptions(argv) {
  const { values: opt } = parseArgs({ args: argv, options: {
    exe: { type: 'string' },
    out: { type: 'string', default: join(root, 'bench-out/v4-compare') },
    sizes: { type: 'string', default: '1280x800,640x800' },
    screen: { type: 'string', default: 't2-inicio' },
    vars: { type: 'string', default: 'motion:still' },
    mockup: { type: 'string' },
    tol: { type: 'string', default: '4' },
    max: { type: 'string' },
  } });
  if (!opt.exe) throw new Error('--exe is required (path of the build to measure)');
  if (!Object.hasOwn(SCREEN_ARGS, opt.screen)) {
    throw new Error(`--screen ${opt.screen} is not reachable in the native app; use one of ${Object.keys(SCREEN_ARGS).join(', ')}`);
  }
  const sizes = opt.sizes.split(',').map((s) => s.split('x').map(Number));
  if (sizes.some((s) => s.length !== 2 || !s.every((n) => Number.isInteger(n) && n > 0))) throw new Error(`bad --sizes: ${opt.sizes}`);
  return { ...opt, appArgs: SCREEN_ARGS[opt.screen].join(' '), sizes, max: number('max', opt.max, 100), tol: number('tol', opt.tol, 254) };
}

export function captureNative({ exe, width, height, out, appArgs = '', timeout = 120000 }) {
  const script = join(here, 'v4-capture-native.ps1');
  const scratch = mkdtempSync(join(tmpdir(), 'godri-v4cap-'));
  const pwsh = (args, ms) => execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', script,
    ...args, '-Scratch', scratch], { encoding: 'utf8', windowsHide: true, timeout: ms });
  try {
    const text = pwsh(['-Exe', resolve(exe), '-Width', String(width), '-Height', String(height), '-Out', out, '-AppArgs', appArgs], timeout);
    const m = text.match(/CAPTURE width=\d+ height=\d+ scale=([\d.]+)/);
    if (!m) throw new Error(`native capture gave no result: ${text}`);
    return Number(m[1]);
  } finally {
    // A timeout kills only pwsh: end the app it started, if that PID is still the same process.
    try { pwsh(['-Stop'], 30000); } catch (e) { console.error(`v4-compare: could not check for a leftover process: ${e.message}`); }
    try { rmSync(scratch, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch (e) { console.error(`v4-compare: left ${scratch}: ${e.code}`); }
  }
}

// DevTools protocol requests over an open socket. A closed or silent socket rejects, never hangs.
export function cdpClient(ws, timeoutMs = 30000) {
  const pending = new Map();
  let id = 0, closed = false;
  ws.onmessage = (e) => { const m = JSON.parse(e.data); pending.get(m.id)?.ok(m); };
  ws.onclose = () => {
    closed = true;
    for (const p of [...pending.values()]) p.fail(new Error('browser socket closed'));
  };
  return async (method, params = {}) => {
    if (closed) throw new Error('browser socket closed');
    const n = ++id;
    let timer;
    try {
      const reply = await new Promise((ok, fail) => {
        pending.set(n, { ok, fail });
        timer = setTimeout(() => fail(new Error(`${method}: no reply from the browser`)), timeoutMs);
        ws.send(JSON.stringify({ id: n, method, params }));
      });
      if (reply.error) throw new Error(`${method}: ${reply.error.message}`);
      return reply.result;
    } finally {
      clearTimeout(timer);
      pending.delete(n);
    }
  };
}

async function withChrome(run) {
  const profile = mkdtempSync(join(tmpdir(), 'godri-v4chrome-'));
  const chrome = spawn(CHROME, ['--headless=new', '--no-first-run', '--no-default-browser-check', '--hide-scrollbars',
    '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank'], { windowsHide: true, stdio: 'ignore' });
  let ws;
  chrome.on('error', () => {}); // a missing browser surfaces below, as exit 2
  try {
    const portFile = join(profile, 'DevToolsActivePort');
    for (let i = 0; i < 80 && !existsSync(portFile); i++) await sleep(250);
    const port = readFileSync(portFile, 'utf8').split('\n')[0];
    const page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
    ws = new WebSocket(page.webSocketDebuggerUrl);
    await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
    const send = cdpClient(ws);
    // Same mockup on every run: no remembered variants, seeded koi positions, and no system
    // "reduced motion" overriding the variants asked for in the hash.
    await send('Page.enable');
    await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
    await send('Page.addScriptToEvaluateOnNewDocument', { source:
      'localStorage.clear(); let seed = 1; Math.random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;' });
    await run(send);
  } finally {
    ws?.close();
    // Only the tree of the browser started here.
    try { execFileSync('taskkill', ['/PID', String(chrome.pid), '/T', '/F'], { stdio: 'ignore', windowsHide: true }); } catch { /* already gone */ }
    await sleep(500);
    try { rmSync(profile, { recursive: true, force: true }); } catch { /* Chrome still releasing files */ }
  }
}

// The mockup's variant bar, page frame and timed toasts are not part of the browser window.
const FRAME_CSS = '#varbar,.skip,#toasts{display:none!important}#desk{padding:0!important}#win{border:0!important;border-radius:0!important}';

async function captureMockup(send, { mockup, vars, screen, pause }, width, height, scale, out) {
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false });
  await send('Page.navigate', { url: 'about:blank' });
  await send('Page.navigate', { url: `${pathToFileURL(resolve(mockup))}#v=${vars}&s=${screen}` });
  await sleep(pause);
  const evaluate = async (expression) => (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result.value;
  await evaluate(`(async () => { const s = document.createElement('style'); s.textContent = ${JSON.stringify(FRAME_CSS)};
    document.head.append(s); await document.fonts.ready; window.dispatchEvent(new Event('resize')); })()`);
  await sleep(pause);
  const size = await evaluate(`(() => { const r = document.getElementById('win').getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })()`);
  if (size[0] !== width || size[1] !== height) throw new Error(`mockup window is ${size.join('x')}, wanted ${width}x${height}`);
  const shot = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(out, Buffer.from(shot.data, 'base64'));
}

// A blank or wrong-sized image would give a percentage that means nothing.
function checkPair(mockup, native) {
  const images = [['mockup', mockup], ['native', native]].map(([name, path]) => {
    const img = decode(readFileSync(path));
    const first = img.px.subarray(0, 3);
    let i = 0;
    while (i < img.px.length && img.px.subarray(i, i + 3).equals(first)) i += img.channels;
    if (i >= img.px.length) throw new Error(`${name} capture is a single colour: ${path}`);
    return img;
  });
  const [a, b] = images.map((i) => `${i.width}x${i.height}`);
  if (a !== b) throw new Error(`sizes differ: mockup ${a}, native ${b}`);
}

export async function main(argv, { capture = captureNative, browser = withChrome, pause = 1500 } = {}) {
  // Anything that does not reach the end, including a promise that never settles, is a failure.
  process.exitCode = 2;
  const opt = parseOptions(argv);
  const mockupPage = opt.mockup ?? find('guia/mockup/v4/mockup.html');
  if (!existsSync(opt.exe)) throw new Error(`exe not found: ${opt.exe}`);
  if (!existsSync(mockupPage)) throw new Error(`mockup not found: ${mockupPage} (pass --mockup)`);
  const out = resolve(opt.out);
  mkdirSync(out, { recursive: true });
  // A stale build gives a meaningless result, so say which one was measured.
  console.log(`exe=${resolve(opt.exe)} built=${statSync(opt.exe).mtime.toISOString()}`);
  let above = false;
  await browser(async (send) => {
    for (const [width, height] of opt.sizes) {
      const name = `${opt.screen}-${width}x${height}`;
      const native = join(out, `${name}-native.png`), mockup = join(out, `${name}-mockup.png`), diffPath = join(out, `${name}-diff.png`);
      // Never compare against an image left by an earlier run.
      for (const file of [native, mockup, diffPath]) rmSync(file, { force: true });
      const scale = capture({ exe: opt.exe, width, height, out: native, appArgs: opt.appArgs });
      await captureMockup(send, { mockup: mockupPage, vars: opt.vars, screen: opt.screen, pause }, width, height, scale, mockup);
      checkPair(mockup, native);
      const { percent } = diffFiles(mockup, native, diffPath, opt.tol);
      if (percent > opt.max) above = true;
      console.log(`${name} scale=${scale} diff=${percent.toFixed(2)}% -> ${diffPath}`);
    }
  });
  process.exitCode = above ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((e) => { console.error(`v4-compare: ${e.message}`); process.exitCode = 2; });
}

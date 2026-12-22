// Captures the native UI and the v4 mockup at the same sizes and writes a pixel diff.
// usage: node scripts/v4-compare.mjs [--exe path] [--out dir] [--sizes 1280x800,640x800]
//        [--screen t2-inicio] [--vars motion:still] [--tol 4] [--max <percent>]
// Exit code: 0 ok, 1 a size is above --max, 2 could not capture.
import { spawn, execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';
import { diffFiles } from './png-diff.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
// In a worktree, guia/ (out of git) and the built app live in the main checkout.
const mainRoot = dirname(execFileSync('git', ['-C', root, 'rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8', windowsHide: true }).trim());
const find = (path) => [join(root, path), join(mainRoot, path)].find(existsSync) ?? join(root, path);
const CHROME = process.env.CHROME || 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

const { values: opt } = parseArgs({ options: {
  exe: { type: 'string', default: find('target/release/godri.exe') },
  out: { type: 'string', default: join(root, 'bench-out/v4-compare') },
  sizes: { type: 'string', default: '1280x800,640x800' },
  screen: { type: 'string', default: 't2-inicio' },
  vars: { type: 'string', default: 'motion:still' },
  mockup: { type: 'string', default: find('guia/mockup/v4/mockup.html') },
  url: { type: 'string', default: '' },
  tol: { type: 'string', default: '4' },
  max: { type: 'string' },
} });

function captureNative(width, height, out) {
  const args = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', join(here, 'v4-capture-native.ps1'),
    '-Exe', resolve(opt.exe), '-Width', String(width), '-Height', String(height), '-Out', out];
  if (opt.url) args.push('-Url', opt.url);
  const text = execFileSync('pwsh', args, { encoding: 'utf8', windowsHide: true, timeout: 120000 });
  const m = text.match(/CAPTURE width=\d+ height=\d+ scale=([\d.]+)/);
  if (!m) throw new Error(`native capture gave no result: ${text}`);
  return Number(m[1]);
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
    const pending = new Map();
    let id = 0;
    ws.onmessage = (e) => { const m = JSON.parse(e.data); pending.get(m.id)?.(m); pending.delete(m.id); };
    const send = async (method, params = {}) => {
      const reply = await new Promise((ok) => { pending.set(++id, ok); ws.send(JSON.stringify({ id, method, params })); });
      if (reply.error) throw new Error(`${method}: ${reply.error.message}`);
      return reply.result;
    };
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

async function captureMockup(send, width, height, scale, out) {
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false });
  await send('Page.navigate', { url: 'about:blank' });
  await send('Page.navigate', { url: `${pathToFileURL(resolve(opt.mockup))}#v=${opt.vars}&s=${opt.screen}` });
  await sleep(1500);
  const evaluate = async (expression) => (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result.value;
  await evaluate(`(async () => { const s = document.createElement('style'); s.textContent = ${JSON.stringify(FRAME_CSS)};
    document.head.append(s); await document.fonts.ready; window.dispatchEvent(new Event('resize')); })()`);
  await sleep(1500);
  const size = await evaluate(`(() => { const r = document.getElementById('win').getBoundingClientRect(); return [Math.round(r.width), Math.round(r.height)]; })()`);
  if (size[0] !== width || size[1] !== height) throw new Error(`mockup window is ${size.join('x')}, wanted ${width}x${height}`);
  const shot = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(out, Buffer.from(shot.data, 'base64'));
}

async function main() {
  // A NaN would make every image "equal" or every --max pass.
  for (const k of ['tol', 'max']) {
    if (opt[k] !== undefined && !(opt[k].trim() && Number(opt[k]) >= 0)) throw new Error(`bad --${k}: ${opt[k]}`);
  }
  if (!existsSync(opt.exe)) throw new Error(`exe not found: ${opt.exe} (pass --exe)`);
  if (!existsSync(opt.mockup)) throw new Error(`mockup not found: ${opt.mockup} (pass --mockup)`);
  const sizes = opt.sizes.split(',').map((s) => s.split('x').map(Number));
  if (sizes.some((s) => s.length !== 2 || !s.every((n) => n > 0))) throw new Error(`bad --sizes: ${opt.sizes}`);
  const out = resolve(opt.out);
  mkdirSync(out, { recursive: true });
  // A stale build gives a meaningless result, so say which one was measured.
  console.log(`exe=${resolve(opt.exe)} built=${statSync(opt.exe).mtime.toISOString()}`);
  let above = false;
  await withChrome(async (send) => {
    for (const [width, height] of sizes) {
      const name = `${opt.screen}-${width}x${height}`;
      const native = join(out, `${name}-native.png`), mockup = join(out, `${name}-mockup.png`), diffPath = join(out, `${name}-diff.png`);
      const scale = captureNative(width, height, native);
      await captureMockup(send, width, height, scale, mockup);
      const { percent } = diffFiles(mockup, native, diffPath, Number(opt.tol));
      if (opt.max !== undefined && percent > Number(opt.max)) above = true;
      console.log(`${name} scale=${scale} diff=${percent.toFixed(2)}% -> ${diffPath}`);
    }
  });
  process.exit(above ? 1 : 0);
}

main().catch((e) => { console.error(`v4-compare: ${e.message}`); process.exit(2); });

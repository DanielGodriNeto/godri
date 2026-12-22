// node --test scripts/v4-compare.test.mjs
// Uses fake sockets, fake captures and node.exe as a stand-in: never touches a running app.
import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { encodeRgb } from './png-diff.mjs';
import { captureNative, cdpClient, main, parseOptions, SCREEN_ARGS } from './v4-compare.mjs';

const PS1 = join(dirname(fileURLToPath(import.meta.url)), 'v4-capture-native.ps1');
const tmp = () => mkdtempSync(join(tmpdir(), 'godri-v4test-'));
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
const pwsh = (...args) => execFileSync('pwsh', ['-NoProfile', '-NonInteractive', ...args], { encoding: 'utf8', windowsHide: true });
const ok = ['--exe', 'app', '--max', '5'];

test('--exe and --max are required', () => {
  assert.throws(() => parseOptions(['--max', '5']), /--exe/);
  assert.throws(() => parseOptions(['--exe', 'app']), /--max/);
});

test('every screen reachable in the native app is accepted with its launch args', () => {
  for (const [id, args] of Object.entries(SCREEN_ARGS)) {
    const opt = parseOptions([...ok, '--screen', id]);
    assert.equal(opt.screen, id);
    assert.equal(opt.appArgs, args.join(' '));
  }
  assert.equal(parseOptions(ok).appArgs, '');
  assert.equal(parseOptions([...ok, '--screen', 't7-config']).appArgs, 'godri://settings');
  for (const id of ['t1-nav', 't3-koi', 't4-paleta', 't9-privada']) {
    assert.throws(() => parseOptions([...ok, '--screen', id]), /not reachable/, id);
  }
});

test('limits of --max, --tol, --sizes, --screen and unknown arguments', () => {
  for (const bad of [['--max', '101'], ['--max', '-1'], ['--max', '0,5'], ['--max', 'Infinity'], ['--max', ''],
    ['--tol', '255'], ['--tol', 'x'], ['--sizes', '1280.5x800'], ['--sizes', '0x800'], ['--sizes', '1280'],
    ['--screen', 't3'], ['--url', 'godri://settings'], ['--nope']]) {
    assert.throws(() => parseOptions([...ok, ...bad]), undefined, bad.join(' '));
  }
  assert.deepEqual(parseOptions([...ok, '--tol', '254', '--sizes', '640x800']).sizes, [[640, 800]]);
});

test('a dropped socket rejects pending and later requests', async () => {
  const ws = { send() {} };
  const send = cdpClient(ws);
  const pending = send('Page.enable');
  ws.onclose();
  await assert.rejects(pending, /socket closed/);
  await assert.rejects(send('Page.navigate'), /socket closed/);
});

test('a silent browser times out', async () => {
  await assert.rejects(cdpClient({ send() {} }, 50)('Page.enable'), /no reply/);
});

const png = (width, pixels) => encodeRgb(width, pixels.length / width, Buffer.from(pixels.flat()));
const two = png(2, [[0, 0, 0], [9, 9, 9]]);

// Runs main() with fake native and mockup images; returns the exit code it left.
async function run(native, mockup, extra = [], captured = []) {
  const dir = tmp();
  try {
    const exe = join(dir, 'app');
    writeFileSync(exe, '');
    writeFileSync(join(dir, 'mockup.html'), '');
    const capture = ({ out, appArgs }) => { captured.push(appArgs); writeFileSync(out, native); return 1; };
    const browser = async (use) => use(async (method, params) => {
      if (method === 'Page.captureScreenshot') return { data: mockup.toString('base64') };
      if (method !== 'Runtime.evaluate') return {};
      return { result: { value: params.expression.includes('getBoundingClientRect') ? [2, 1] : null } };
    });
    await main(['--exe', exe, '--mockup', join(dir, 'mockup.html'), '--out', join(dir, 'out'), '--sizes', '2x1', '--max', '0', ...extra],
      { capture, browser, pause: 0 }).catch(() => {});
    return process.exitCode;
  } finally {
    process.exitCode = 0;
    rmSync(dir, { recursive: true, force: true });
  }
}

test('exit 0 only when the pair is comparable and within --max', async () => {
  assert.equal(await run(two, two), 0);
  assert.equal(await run(two, png(2, [[0, 0, 0], [200, 9, 9]])), 1);
});

test('the launch args of the chosen screen reach the native capture', async () => {
  const seen = [];
  assert.equal(await run(two, two, ['--screen', 't7-config'], seen), 0);
  assert.deepEqual(seen, ['godri://settings']);
});

test('exit 2 on a single colour capture or different sizes', async () => {
  const solid = png(2, [[7, 7, 7], [7, 7, 7]]);
  assert.equal(await run(solid, two), 2);
  assert.equal(await run(two, solid), 2);
  assert.equal(await run(png(1, [[0, 0, 0], [9, 9, 9]]), two), 2);
});

test('exit 2 when the browser socket drops', async () => {
  process.exitCode = 0;
  const ws = { send() { queueMicrotask(() => ws.onclose()); } };
  const dir = tmp();
  writeFileSync(join(dir, 'app'), '');
  writeFileSync(join(dir, 'm.html'), '');
  await assert.rejects(main(['--exe', join(dir, 'app'), '--mockup', join(dir, 'm.html'), '--out', dir, '--max', '0'],
    { capture: () => 1, browser: async (use) => use(cdpClient(ws)), pause: 0 }), /socket closed/);
  assert.equal(process.exitCode, 2);
  process.exitCode = 0;
  rmSync(dir, { recursive: true, force: true });
});

test('stop leaves a reused PID alone', async () => {
  const dir = tmp();
  const dummy = spawn(process.execPath, ['-e', 'setInterval(() => {}, 1000)'], { windowsHide: true, stdio: 'ignore' });
  try {
    const started = pwsh('-Command', `(Get-Process -Id ${dummy.pid}).StartTime.ToFileTimeUtc()`).trim();
    const stop = (state) => {
      writeFileSync(join(dir, 'proc.json'), JSON.stringify({ pid: dummy.pid, path: process.execPath, started, ...state }));
      pwsh('-File', PS1, '-Stop', '-Scratch', dir);
    };
    stop({ started: '1' });
    stop({ path: 'C:\\other\\app.bin' });
    assert.ok(alive(dummy.pid), 'killed a process that is not ours');
    stop({});
    await sleep(500);
    assert.ok(!alive(dummy.pid));
  } finally {
    dummy.kill();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a capture timeout leaves no process behind', async () => {
  const dir = tmp();
  const pidFile = join(dir, 'pid');
  const keep = join(dir, 'keep.cjs').replaceAll('\\', '/');
  writeFileSync(keep, `require('fs').writeFileSync(${JSON.stringify(pidFile)}, String(process.pid)); setInterval(() => {}, 1000);`);
  const before = process.env.NODE_OPTIONS;
  process.env.NODE_OPTIONS = `--require "${keep}"`; // makes the stand-in app (node.exe) stay alive
  try {
    assert.throws(() => captureNative({ exe: process.execPath, width: 640, height: 480, out: join(dir, 'x.png'), timeout: 20000 }), /ETIMEDOUT/);
    assert.ok(existsSync(pidFile), 'the stand-in never started');
    await sleep(500);
    assert.ok(!alive(Number(readFileSync(pidFile, 'utf8'))), 'orphan left behind');
  } finally {
    if (before === undefined) delete process.env.NODE_OPTIONS; else process.env.NODE_OPTIONS = before;
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
});

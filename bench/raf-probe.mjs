// Measures requestAnimationFrame rate of the page target on a Godri DevTools port.
// Usage: node bench/raf-probe.mjs <port> [timeoutSec]
const port = Number(process.argv[2]);
const timeoutMs = Number(process.argv[3] || 30) * 1000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function findTarget() {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(1500) })).json();
      const page = list.find((t) => t.type === 'page' && /^http:\/\/127\.0\.0\.1:/.test(t.url || ''));
      if (page) return page;
    } catch {}
    await sleep(200);
  }
  throw new Error('fixture page target not found on DevTools port');
}

const target = await findTarget();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = () => reject(new Error('CDP websocket failed'));
});
let id = 0;
const pending = new Map();
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  if (msg.id && pending.has(msg.id)) {
    const done = pending.get(msg.id);
    pending.delete(msg.id);
    done(msg);
  }
};
const send = (method, params = {}) => new Promise((resolve) => {
  const callId = ++id;
  pending.set(callId, resolve);
  ws.send(JSON.stringify({ id: callId, method, params }));
});
const expression = `new Promise((resolve) => {
  let n = 0, t0 = performance.now(), last = t0, maxGap = 0;
  const finish = (extra) => resolve(JSON.stringify({
    frames: n, ms: performance.now() - t0, fps: performance.now() - t0 > 0 ? n * 1000 / (performance.now() - t0) : 0,
    maxGapMs: maxGap, visibility: document.visibilityState, hidden: document.hidden,
    dpr: devicePixelRatio, innerW: innerWidth, innerH: innerHeight, url: location.href, ...extra
  }));
  function tick(t) {
    n++;
    if (t - last > maxGap) maxGap = t - last;
    last = t;
    if (t - t0 >= 1000) finish({});
    else requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
  setTimeout(() => finish({ timedOut: true }), 3000);
})`;
const response = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
if (response.result && response.result.exceptionDetails) throw new Error(response.result.exceptionDetails.text || 'evaluate failed');
console.log(response.result.result.value);
ws.close();

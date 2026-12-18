// Headless probe for discarding/suspending background Chromium tabs.
// Drives the WebView2 UI through CDP (GODRI_WEBVIEW_UI=1 + GODRI_DEVTOOLS_PORT),
// opens N scrollable fixture tabs, discards all but the active one, restores a
// sample and checks URL, title snapshot, scroll offset and page interaction.
// Usage: node discard-probe.mjs <scratchDir> <devPort> <outJson> <tabs>
import http from 'node:http';
import fs from 'node:fs';
const [scratchDir, devPortStr, driverOut, tabsStr] = process.argv.slice(2);
const devPort = Number(devPortStr);
const TABS = Number(tabsStr) || 10;
const stageFile = `${scratchDir}/stage.txt`;
const logFile = `${scratchDir}/driver.log`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (m) => { try { fs.appendFileSync(logFile, `${new Date().toISOString()} ${m}\n`); } catch {} };
const stage = (s) => { log(`stage=${s}`); try { fs.writeFileSync(stageFile, s); } catch {} };
log(`start tabs=${TABS} devPort=${devPort}`);
const page = `<!doctype html><html><head><meta charset="utf-8"><title>Godri scroll fixture</title>
<style>body{margin:0;font:16px sans-serif;height:6000px;background:#eef}#bar{position:fixed;top:0;left:0;right:0;padding:8px;background:#223;color:#fff}</style></head>
<body><div id="bar"><button id="btn">click</button> <span id="counter">0</span></div>
<h1 style="margin-top:60px">Scroll fixture</h1><script>
let n=0;document.getElementById('btn').addEventListener('click',()=>{n++;document.getElementById('counter').textContent=String(n);});
</script></body></html>`;
const server = http.createServer((req, res) => {
  const path = (req.url || '/').split('?')[0];
  if (path !== '/scroll') { res.writeHead(404, { 'content-type': 'text/plain' }); res.end('not found'); return; }
  const body = Buffer.from(page, 'utf8');
  res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-length': body.length, 'cache-control': 'no-store' });
  res.end(body);
});
// Bind all loopback addresses so each tab gets its own 127.0.0.x site (distinct renderer
// sites), like real browsing instead of 10 tabs of one origin.
await new Promise((resolve) => server.listen(0, '0.0.0.0', resolve));
const serverPort = server.address().port;
const httpBase = `http://127.0.0.1:${serverPort}`;
async function targets() {
  try { return await (await fetch(`http://127.0.0.1:${devPort}/json/list`, { signal: AbortSignal.timeout(2000) })).json(); } catch { return []; }
}
async function findUiTarget() {
  for (let i = 0; i < 240; i++) {
    const ui = (await targets()).find((t) => t.type === 'page' && /tandem\.localhost/i.test(t.url || ''));
    if (ui) return ui;
    await sleep(250);
  }
  throw new Error('UI DevTools target not found');
}
async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = () => reject(new Error('CDP websocket failed')); });
  let msgId = 0;
  const pending = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); p(m); }
  };
  const send = (method, params = {}) => new Promise((resolve) => {
    const id = ++msgId; pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
  const ev = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.error) throw new Error(r.error.message || 'CDP error');
    if (r.result && r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text || 'evaluate exception');
    return r.result?.result?.value;
  };
  return { ev, close: () => { try { ws.close(); } catch {} } };
}
const ui = await findUiTarget();
log(`ui target ${ui.url}`);
const uiCdp = await connect(ui.webSocketDebuggerUrl);
log('ui cdp connected');
const evJson = async (expression) => {
  const v = await uiCdp.ev(expression);
  if (typeof v !== 'string') throw new Error(`expected JSON string, got ${typeof v}`);
  return JSON.parse(v);
};
const readyExpr = `JSON.stringify((()=>{ if(!window.T||!T.store||!T.ipc||T.ipc.isMock||!window.godri) return null;
  const s=T.store.get(); return {tabs:s.tabs.length, workspaces:(s.workspaces||[]).length, ready:document.readyState}; })())`;
let initial = null;
for (let i = 0; i < 300; i++) {
  try {
    const r = await uiCdp.ev(readyExpr);
    if (r) { const v = JSON.parse(r); if (v && (v.tabs > 0 || v.workspaces > 0)) { initial = v; break; } }
  } catch {}
  await sleep(200);
}
if (!initial) throw new Error('UI did not become ready');

const setupExpr = `JSON.stringify((()=>{
  if (window.__dp) return true;
  const S = T.store, waiters = [];
  S.subscribe((s) => {
    for (let i = waiters.length - 1; i >= 0; i--) {
      let hit = null;
      try { hit = waiters[i].pred(s); } catch (e) {}
      if (hit) { const w = waiters.splice(i, 1)[0]; clearTimeout(w.timer); w.resolve(hit); }
    }
  });
  function wait(pred, timeoutMs) {
    return new Promise((resolve) => {
      const w = { pred, resolve, timer: null };
      w.timer = setTimeout(() => { const i = waiters.indexOf(w); if (i >= 0) { waiters.splice(i, 1); resolve(null); } }, timeoutMs);
      waiters.push(w);
    });
  }
  async function timed(pred, fire, timeoutMs) {
    const p = wait(pred, timeoutMs), t0 = performance.now(); fire(); const r = await p;
    return { ok: !!r, ms: performance.now() - t0, r };
  }
  window.__dp = {
    tabs() { return S.get().tabs.map((t) => ({ id: t.id, url: t.url, title: t.title, active: t.active, hibernated: t.hibernated, loading: t.loading, engine: t.engine })); },
    async open(url) {
      const before = new Set(S.get().tabs.map((t) => t.id));
      return await timed((s) => { const t = s.tabs.find((x) => !before.has(x.id)); return t ? { id: t.id, url: t.url } : null; }, () => T.ipc.send('new_tab', { url }), 30000);
    },
    async select(id) {
      return await timed((s) => { const t = s.tabs.find((x) => x.id === id); return t && t.active && !t.hibernated ? { id: t.id } : null; }, () => T.ipc.send('select', { id }), 30000);
    },
    async hibernateAll(ids) {
      const set = new Set(ids);
      const p = wait((s) => ids.every((id) => { const t = s.tabs.find((x) => x.id === id); return t && t.hibernated; }) ? { hibernated: ids.length } : null, 60000);
      const t0 = performance.now();
      for (const id of ids) T.ipc.send('hibernate', { id });
      const r = await p;
      return { ok: !!r, ms: performance.now() - t0 };
    }
  };
  return true;
})())`;
await evJson(setupExpr);
log('ui helpers ready');

const metrics = {
  ok: true, tabsRequested: TABS, httpBase, open: { samples: [], failures: [] },
  scrolled: [], discard: null, restored: [],
  snapshot: { titleOk: 0, titleBad: 0, urlOk: 0, urlBad: 0, thumbBefore: false, thumbAfter: false }, scroll: { ok: 0, bad: 0, errors: [] },
  function: { ok: 0, bad: 0, errors: [] }, phases: {}
};

async function pageEval(url, expression, timeoutMs = 8000) {
  const deadline = Date.now() + timeoutMs;
  let lastErr = 'target not found';
  while (Date.now() < deadline) {
    const t = (await targets()).find((x) => x.type === 'page' && x.url === url);
    if (t) {
      let c = null;
      try {
        c = await connect(t.webSocketDebuggerUrl);
        const v = await c.ev(expression);
        if (v === undefined) throw new Error('undefined result');
        return v;
      } catch (e) { lastErr = String(e && e.message || e); }
      finally { if (c) c.close(); }
    }
    await sleep(150);
  }
  throw new Error(`page eval failed for ${url}: ${lastErr}`);
}

try {
  const opened = [];
  for (let i = 0; i < TABS; i++) {
    const host = `127.0.0.${(i % 250) + 1}`;
    const url = `http://${host}:${serverPort}/scroll?i=${i}`;
    log(`open ${i} ${url}`);
    const r = await evJson(`(async()=>JSON.stringify(await window.__dp.open(${JSON.stringify(url)})))()`);
    log(`open ${i} result ok=${r.ok} id=${r.r && r.r.id} ms=${Math.round(r.ms)}`);
    if (!r.ok || !r.r || !r.r.id) { metrics.open.failures.push({ i, ms: r.ms }); throw new Error(`open failed at tab ${i}`); }
    const id = r.r.id;
    const y = 700 + i * 10;
    const got = await pageEval(url, `new Promise((resolve)=>{ const t0=Date.now(); const wait=()=>{ if(document.readyState!=='complete'){ setTimeout(wait,30); return; } window.scrollTo(0,${y}); const cur=Math.round(window.scrollY); if(cur===${y} || Date.now()-t0>6000) { setTimeout(()=>resolve(JSON.stringify([Math.round(window.scrollX), Math.round(window.scrollY)])), 280); } else setTimeout(wait,100); }; wait(); })`, 12000);
    log(`scroll ${i} got=${got}`);
    await sleep(80);
    metrics.open.samples.push({ ms: r.ms, id });
    metrics.scrolled.push({ id, url, wantY: y, gotY: JSON.parse(got)[1] });
    opened.push({ id, url, y });
    if (i === 0) {
      await sleep(2200);
      metrics.snapshot.thumbBefore = await uiCdp.ev(`(()=>{ const t=T.store.get().tabs.find(x=>x.id===${id}); return !!(t && T.thumbs.get(t)); })()`);
    }
  }
  await sleep(400);
  const tabsNow = await evJson('JSON.stringify(window.__dp.tabs())');
  const active = tabsNow.find((t) => t.active);
  const toDiscard = opened.filter((t) => t.id !== (active && active.id)).map((t) => t.id);

  stage('live');
  await sleep(2500);

  stage('discarding');
  const disc = await evJson(`(async()=>JSON.stringify(await window.__dp.hibernateAll(${JSON.stringify(toDiscard)})))()`);
  metrics.discard = { ...disc, count: toDiscard.length };

  stage('discarded');
  await sleep(3000);
  // Restore a sample: first, middle and second-to-last of the discarded tabs.
  const sample = [opened[0], opened[Math.floor(opened.length / 2)], opened[opened.length - 2]].filter((v, i, a) => v && a.findIndex((x) => x && x.id === v.id) === i);
  stage('restoring');
  for (const target of sample) {
    const sel = await evJson(`(async()=>JSON.stringify(await window.__dp.select(${target.id})))()`);
    let scrollOk = false, scrollGot = null, funcOk = false, funcGot = null, title = null, url = null;
    try {
      scrollGot = await pageEval(target.url, `new Promise((resolve)=>{ const t0=Date.now(); const wait=()=>{ const y=Math.round(window.scrollY); if(y===${target.y} || Date.now()-t0>6000) resolve(y); else setTimeout(wait,100); }; wait(); })`, 10000);
      scrollOk = Math.abs(scrollGot - target.y) <= 2;
      funcGot = await pageEval(target.url, `new Promise((resolve)=>{ const wait=()=>{ const b=document.getElementById('btn'); if(!b){setTimeout(wait,50);return;} b.click(); setTimeout(()=>resolve(document.getElementById('counter').textContent),100); }; wait(); })`, 8000);
      funcOk = String(funcGot) === '1';
      const st = await evJson('JSON.stringify(window.__dp.tabs())');
      const row = st.find((t) => t.url === target.url);
      title = row && row.title; url = row && row.url;
      if (target.id === opened[0].id) {
        metrics.snapshot.thumbAfter = await uiCdp.ev(`(()=>{ const t=T.store.get().tabs.find(x=>x.id===${target.id}); return !!(t && T.thumbs.get(t)); })()`);
      }
    } catch (e) {
      metrics.scroll.errors.push({ id: target.id, error: String(e && e.message || e) });
    }
    if (title === 'Godri scroll fixture') metrics.snapshot.titleOk++; else metrics.snapshot.titleBad++;
    if (url === target.url) metrics.snapshot.urlOk++; else metrics.snapshot.urlBad++;
    if (scrollOk) metrics.scroll.ok++; else metrics.scroll.bad++;
    if (funcOk) metrics.function.ok++; else metrics.function.bad++;
    metrics.restored.push({ id: target.id, selectMs: sel.ms, wantY: target.y, gotY: scrollGot, scrollOk, functionOk: funcOk, functionGot: funcGot, title, url, urlOk: url === target.url });
  }
  stage('restored');
  await sleep(1000);

  metrics.ok = metrics.open.failures.length === 0 && metrics.discard.ok && metrics.scroll.bad === 0 && metrics.function.bad === 0
    && metrics.snapshot.titleBad === 0 && metrics.snapshot.urlBad === 0;
  metrics.tabsAfter = (await evJson('JSON.stringify(window.__dp.tabs())')).length;
  metrics.completedAt = new Date().toISOString();
  fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2));
  stage('done');
} catch (err) {
  metrics.ok = false;
  metrics.error = String(err && err.stack || err);
  try { fs.writeFileSync(driverOut, JSON.stringify(metrics, null, 2)); } catch {}
  stage('error');
}

try { await uiCdp.ev(`T.ipc.send('window_close'); true`); } catch {}
await sleep(1500);
try { uiCdp.close(); } catch {}
await new Promise((resolve) => server.close(resolve));
process.exit(metrics.ok ? 0 : 1);

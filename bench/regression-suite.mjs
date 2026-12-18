// End-to-end regression checks for Godri bugs found in playtests/measurements.
// Run by bench/regressions.ps1 against a release exe on a hidden desktop with an
// isolated profile and the local fixture server (no external network).
// Args: <devPort> <fixturePort> <downloadDir> <suite> <outJson> [includePending]
import fs from 'node:fs';
import path from 'node:path';

const [devPortArg, fixturePortArg, dlDir, suite, outJson, includePendingArg] = process.argv.slice(2);
const devPort = Number(devPortArg);
const fixturePort = Number(fixturePortArg);
const FI = `http://127.0.0.1:${fixturePort}`;
const includePending = includePendingArg === 'true';
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function targets() {
  try { return await (await fetch(`http://127.0.0.1:${devPort}/json/list`, { signal: AbortSignal.timeout(2000) })).json(); } catch { return []; }
}
async function findUiTarget() {
  for (let i = 0; i < 450; i++) {
    const ui = (await targets()).find((t) => t.type === 'page' && /tandem\.localhost/i.test(t.url || ''));
    if (ui) return ui;
    await sleep(100);
  }
  throw new Error('UI target not found');
}
async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = () => reject(new Error('CDP websocket failed')); });
  let msgId = 0; const pending = new Map();
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); p(m); }
  };
  const send = (method, params = {}) => new Promise((resolve) => { const id = ++msgId; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
  const ev = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.error) throw new Error(r.error.message || 'CDP error');
    if (r.result && r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text || 'evaluate exception');
    return r.result?.result?.value;
  };
  const evJson = async (expr) => JSON.parse(await ev(expr));
  return { send, ev, evJson, close: () => { try { ws.close(); } catch {} } };
}
let cdp, ev, evJson, send, pageCdp = null;
async function waitFor(fn, timeoutMs, label, interval = 20) {
  const t0 = Date.now(); let last;
  while (Date.now() - t0 < timeoutMs) {
    try { last = await fn(); if (last) return last; } catch (e) { last = String(e && e.message || e); }
    await sleep(interval);
  }
  throw new Error(`timeout waiting for ${label} (last=${JSON.stringify(last)})`);
}
async function connectPage(substr, timeoutMs = 8000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const ts = await targets();
    const t = ts.find((x) => x.type === 'page' && (x.url || '').includes(substr) && !/tandem\.localhost/i.test(x.url || ''));
    if (t) {
      if (pageCdp && pageCdp.url === t.url && pageCdp.devPort === devPort) return pageCdp;
      if (pageCdp) { try { pageCdp.close(); } catch {} }
      const c = await connect(t.webSocketDebuggerUrl);
      c.url = t.url; c.devPort = devPort; pageCdp = c;
      return c;
    }
    await sleep(100);
  }
  throw new Error('page target not found: ' + substr);
}
const tabs = () => evJson(`JSON.stringify(T.store.get().tabs)`);
const active = async () => (await tabs()).find((t) => t.active);
const state = () => evJson(`JSON.stringify((()=>{const s=T.store.get(); return {tabs:s.tabs, history:s.history, downloads:s.downloads, notes:s.notes, settings:s.settings, blocker:s.blocker};})())`);
const sendIpc = (cmd, fields = {}) => ev(`(()=>{ T.ipc.send(${JSON.stringify(cmd)}, ${JSON.stringify(fields)}); return true; })()`);
const clearEv = (name) => ev(`(()=>{ ${name ? `window.__regEv[${JSON.stringify(name)}].length=0;` : 'Object.keys(window.__regEv).forEach(k=>window.__regEv[k].length=0);'} return true; })()`);
const evArr = async (name) => await evJson(`JSON.stringify(window.__regEv[${JSON.stringify(name)}] || [])`);
const panelOn = () => ev(`document.getElementById('panel').classList.contains('on')`);
const clickSel = (sel) => ev(`(()=>{const e=document.querySelector(${JSON.stringify(sel)}); if(!e) return false; e.click(); return true;})()`);
async function setSettings(patch) {
  const cur = (await state()).settings || {};
  const next = Object.assign({}, cur, patch);
  await sendIpc('settings_set', { settings: next });
  return next;
}
async function waitTitle(title, timeout = 12000) {
  return waitFor(async () => { const t = await active(); return t && t.title === title && !t.loading && !t.hibernated ? t : null; }, timeout, `active title ${title}`);
}
async function navigateTo(url, title, timeout = 12000) {
  await sendIpc('navigate', { text: url });
  return waitTitle(title, timeout);
}
async function ensureTab(url, title, makeActive = true) {
  let list = await tabs();
  let t = list.find((x) => x.url === url && !x.hibernated && x.title === title);
  if (!t) {
    await sendIpc('new_tab', { url });
    t = await waitFor(async () => (await tabs()).find((x) => x.url === url && !x.loading && x.title === title), 12000, `tab ${title}`);
  }
  if (makeActive) {
    await sendIpc('select', { id: t.id });
    await waitFor(async () => { const a = await active(); return a && a.id === t.id; }, 5000, `select ${title}`);
  }
  return t;
}
async function installHooks() {
  await ev(`(()=>{
    if (window.__regHooks) return true;
    window.__regEv={find:[],pageMenu:[],pageMenuProbe:[]};
    const map={onFind:'find',onPageMenu:'pageMenu',onPageMenuProbe:'pageMenuProbe'};
    Object.keys(map).forEach(k=>{ const g=window.godri; if(!g) return; const orig=g[k]; if(typeof orig!=='function') return; g[k]=function(...a){ try{ window.__regEv[map[k]].push(a); }catch(e){} return orig.apply(g,a); }; });
    window.__regHooks=true; return true;
  })()`);
}
async function linkRect(pc, selector) {
  const deadline = Date.now() + 6000;
  let last = null;
  while (Date.now() < deadline) {
    const rect = await pc.ev(`(()=>{ const e=document.querySelector(${JSON.stringify(selector)}); if(!e) return null; e.scrollIntoView({block:'center'}); const r=e.getBoundingClientRect(); return JSON.stringify([r.x+r.width/2, r.y+r.height/2]); })()`);
    if (rect) return JSON.parse(rect);
    last = rect;
    await sleep(100);
  }
  throw new Error('link missing: ' + selector + ' last=' + JSON.stringify(last));
}
async function rightClick(pc, selector) {
  const [x, y] = await linkRect(pc, selector);
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'right', buttons: 2, clickCount: 1 });
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'right', buttons: 0, clickCount: 1 });
}
async function closeNativeMenu(pc) {
  try {
    await pc.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await pc.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: 4, y: 4 });
    await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: 4, y: 4, button: 'left', clickCount: 1 });
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: 4, y: 4, button: 'left', clickCount: 1 });
  } catch {}
  await sleep(180);
}
async function fixtureRequests() {
  return await (await fetch(FI + '/__requests')).json();
}

const results = [];
function saveResults() {
  try { fs.writeFileSync(outJson, JSON.stringify({ suite, includePending, results }, null, 2)); } catch {}
}
async function test(id, fn, pendingReason = null) {
  if (pendingReason && !includePending) {
    results.push({ id, status: 'skip', reason: pendingReason });
    saveResults();
    return;
  }
  const t0 = Date.now();
  try {
    let timer;
    const detail = await Promise.race([
      fn(),
      new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('test timeout')), 30000); }),
    ]);
    clearTimeout(timer);
    results.push({ id, status: 'pass', ms: Date.now() - t0, detail: detail ?? null });
  } catch (e) {
    results.push({ id, status: 'fail', ms: Date.now() - t0, error: String(e && e.message || e).slice(0, 700) });
  }
  saveResults();
}

async function runChromium() {
  await test('B2-ipc-burst-navigate-zoom', async () => {
    await sleep(1200); // let the idle Chromium prewarm produce the warm view
    const n0 = (await tabs()).length;
    for (let i = 0; i < 4; i++) { await sendIpc('new_tab', {}); await sleep(150); }
    await waitFor(async () => (await tabs()).length === n0 + 4, 6000, '4 new tabs');
    await sendIpc('navigate', { text: FI + '/page/a' });
    const t = await waitTitle('QA Alpha', 10000);
    if (t.url !== FI + '/page/a') throw new Error('unexpected url ' + t.url);
    await sendIpc('zoom', { level: 1.1 });
    await waitFor(async () => Math.abs(((await active()).zoom || 1) - 1.1) < 0.02, 3000, 'zoom 1.1');
    await sendIpc('zoom', { level: 1.0 });
    await waitFor(async () => Math.abs(((await active()).zoom || 1) - 1.0) < 0.02, 3000, 'zoom reset');
    return { tabs: n0 + 4 };
  });

  await test('B5-youtube-like-loading-clears', async () => {
    await sendIpc('navigate', { text: FI + '/page/a?q=load' });
    const t = await waitFor(async () => {
      const a = await active();
      return a && a.url === FI + '/page/a?q=load' && a.title === 'QA Alpha' && !a.loading ? a : null;
    }, 10000, 'page loaded with loading=false');
    return { loading: t.loading };
  });

  await test('B5-save-note-panel-creates-note', async () => {
    await ev(`(()=>{ if(T.store.ui.panel!=='notes') T.actions.togglePanel('notes'); return true; })()`);
    await waitFor(panelOn, 3000, 'notes panel');
    const n0 = (await state()).notes.length;
    const text = 'regression note ' + Date.now();
    const ok = await ev(`(()=>{ const ta=document.querySelector('#panel textarea[aria-label="Nova nota"]') || document.querySelector('#panel textarea'); if(!ta) return false; ta.value=${JSON.stringify(text)}; ta.dispatchEvent(new Event('input',{bubbles:true})); const b=Array.from(document.querySelectorAll('#panel button')).find(x=>(x.textContent||'').includes('Salvar nota')); if(!b) return false; b.click(); return true; })()`);
    if (!ok) throw new Error('notes composer missing');
    await waitFor(async () => { const s = await state(); return s.notes.length === n0 + 1 && s.notes.some((n) => n.text === text); }, 5000, 'note created');
    return { notes: n0 + 1 };
  });

  await test('PG-35-popup-opens-tab', async () => {
    await ensureTab(FI + '/page/a?probe=popup', 'QA Alpha', true);
    await sendIpc('navigate', { text: FI + '/page/a?probe=popup' });
    await waitTitle('QA Alpha');
    const pc = await connectPage('/page/a?probe=popup', 8000);
    const [x, y] = await linkRect(pc, '#blank');
    const n0 = (await tabs()).length;
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', clickCount: 1 });
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y, button: 'left', clickCount: 1 });
    const nt = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts[ts.length - 1] : null; }, 6000, 'popup tab');
    const loaded = await waitFor(async () => { const t = (await tabs()).find((z) => z.id === nt.id); return t && t.url === FI + '/page/b' && t.title === 'QA Beta' && !t.loading ? t : null; }, 10000, 'popup tab loaded');
    return { tabs: n0 + 1, url: loaded.url };
  });

  await test('PG-22-context-menu-probe', async () => {
    await ensureTab(FI + '/page/a?probe=menu', 'QA Alpha', true);
    await sendIpc('navigate', { text: FI + '/page/a?probe=menu' });
    await waitTitle('QA Alpha');
    const pc = await connectPage('/page/a?probe=menu', 8000);
    await clearEv('pageMenuProbe');
    await rightClick(pc, '#to-b');
    const probe = await waitFor(async () => { const a = await evArr('pageMenuProbe'); return a.length ? a[0][0] : null; }, 2500, 'page context menu probe');
    const labels = (probe.customs || []).map((c) => c.label);
    if (!probe.link || !String(probe.link).includes('/page/b')) throw new Error('wrong target link: ' + JSON.stringify(probe.link));
    if (!labels.some((l) => l.includes('Abrir link em nova aba'))) throw new Error('missing open-link entry: ' + JSON.stringify(labels));
    if (!(probe.slots || []).length || !(probe.native || []).length) throw new Error('missing slots/native: ' + JSON.stringify(probe));
    await closeNativeMenu(pc);
    return { customs: labels.length, slots: probe.slots.length, native: probe.native.length };
  });

  await test('TB-02-menu-file-new-tab', async () => {
    await ev(`(()=>{ try{ T.menus.close(); }catch(e){} T.palette.close(); T.findbar.close(); return true; })()`);
    const ok = await clickSel('.logo-btn');
    if (!ok) throw new Error('logo missing');
    await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'main menu');
    const opened = await ev(`(()=>{ const el=Array.from(document.querySelectorAll('.menu .mi[data-sub]')).find(x=>(x.textContent||'').includes('Arquivo')); if(!el) return false; el.dispatchEvent(new PointerEvent('pointerenter',{bubbles:true})); el.click(); return true; })()`);
    if (!opened) throw new Error('Arquivo submenu missing');
    await waitFor(() => ev(`document.querySelectorAll('.menu').length >= 2`), 1500, 'file submenu');
    const n0 = (await tabs()).length;
    const clicked = await ev(`(()=>{ const b=Array.from(document.querySelectorAll('.menu .mi')).find(x=>(x.textContent||'').includes('Nova aba')); if(!b) return false; b.click(); return true; })()`);
    if (!clicked) throw new Error('Nova aba item missing');
    await waitFor(async () => (await tabs()).length === n0 + 1, 4000, 'menu new tab');
    return { tabs: n0 + 1 };
  });

  await test('PG-12-cosmetic-chromium', async () => {
    const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`);
    if (!b || b.mode !== 'ads' || !b.ready) {
      await setSettings({ adblock: 'ads' });
      await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().blocker || {})`); return x && x.mode === 'ads' && x.ready; }, 12000, 'blocker ads ready');
    }
    try {
      await sendIpc('navigate', { text: FI + '/page/ads?probe=cosmetic' });
      await waitTitle('QA Ads');
      const pc = await connectPage('/page/ads?probe=cosmetic', 8000);
      const hidden = await waitFor(async () => {
        const r = await pc.ev(`JSON.stringify({ display: getComputedStyle(document.querySelector('.ad-banner') || document.body).display })`);
        const o = JSON.parse(r);
        return o.display === 'none' ? o : null;
      }, 4000, 'cosmetic rule');
      return { display: hidden.display };
    } finally {
      await setSettings({ adblock: 'off' }).catch(() => null);
    }
  }, 'fix in batch 6 (ses_godri_mgr_integ6): cosmetic.rs inject_script closing brace');

  await test('history-recorded-in-state', async () => {
    await ev(`(()=>{ try{ T.menus.close(); }catch(e){} return true; })()`);
    await ensureTab(FI + '/page/a', 'QA Alpha', true);
    const url = FI + '/page/b?q=hist';
    await sendIpc('navigate', { text: url });
    await waitFor(async () => {
      const a = await active();
      return a && a.url === url && a.title === 'QA Beta' && !a.loading ? a : null;
    }, 10000, 'history page loaded');
    await waitFor(async () => (await state()).history.some((h) => String(h.url || '').includes('/page/b?q=hist')), 5000, 'history recorded');
    return { history: (await state()).history.length };
  });

  await test('close-window-gracefully', async () => {
    await sendIpc('window_close');
    await sleep(250);
    return { sent: true };
  });
}

async function runAuto() {
  await test('B3-history-cli-page', async () => {
    const t = await waitFor(async () => {
      const ts = await tabs();
      const a = ts.find((x) => x.active);
      return a && a.url === FI + '/page/a' && a.title === 'QA Alpha' && !a.loading ? a : null;
    }, 12000, 'CLI page loaded');
    await waitFor(async () => (await state()).history.some((h) => h.url === FI + '/page/a'), 5000, 'history recorded for CLI page');
    return { url: t.url, title: t.title, engine: t.engine };
  });

  await test('B5-find-servo-findbar', async () => {
    await setSettings({ enginePolicy: 'servo' });
    await waitFor(async () => (await state()).settings.enginePolicy === 'servo', 4000, 'servo policy');
    const url = FI + '/page/a?q=findservo';
    try {
      await sendIpc('new_tab', { url });
      const t = await waitFor(async () => {
        const a = await active();
        return a && a.url === url && a.title === 'QA Alpha' && !a.loading && !a.hibernated ? a : null;
      }, 12000, 'servo page for find');
      if (t.engine !== 'servo') throw new Error('expected servo engine, got ' + t.engine);
      await clearEv('find');
      await ev(`(()=>{ T.findbar.open(); return true; })()`);
      await sleep(50);
      const ok = await ev(`(()=>{ const i=document.querySelector('.fb-input'); if(!i) return false; i.value='PLAYTESTNEEDLE'; i.dispatchEvent(new Event('input',{bubbles:true})); i.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true})); return true; })()`);
      if (!ok) throw new Error('findbar input missing');
      const hit = await waitFor(async () => { const a = await evArr('find'); return a.find((r) => r[0] && typeof r[0].n === 'number' && r[0].n > 0) || null; }, 5000, 'servo find result from UI');
      await ev(`(()=>{ T.findbar.close(); return true; })()`);
      return { n: hit[0].n };
    } finally {
      await setSettings({ enginePolicy: 'auto' }).catch(() => null);
    }
  }, 'fix in batch 6 (ses_godri_mgr_integ6): findbar.js allows Servo');

  await test('PG-12-servo-adblock-ads-panic', async () => {
    await setSettings({ enginePolicy: 'servo' });
    await waitFor(async () => (await state()).settings.enginePolicy === 'servo', 4000, 'servo policy');
    const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`);
    if (!b || b.mode !== 'ads' || !b.ready) {
      await setSettings({ adblock: 'ads' });
      await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().blocker || {})`); return x && x.mode === 'ads' && x.ready; }, 12000, 'blocker ads ready');
    }
    try {
      const url = FI + '/page/ads?probe=servo-ads';
      await sendIpc('new_tab', { url });
      const t = await waitFor(async () => {
        const a = await active();
        return a && a.url === url && a.title === 'QA Ads' && !a.loading && !a.hibernated ? a : null;
      }, 10000, 'servo ads page');
      if (t.engine !== 'servo') throw new Error('expected servo engine, got ' + t.engine);
      await sleep(1200);
      if (!(await ev(`!!window.T`))) throw new Error('UI died');
      return { alive: true };
    } finally {
      await setSettings({ adblock: 'off', enginePolicy: 'auto' }).catch(() => null);
    }
  }, 'fix in batch 6 (ses_godri_mgr_integ6): servo_engine.rs:1244 RefCell panic with adblock=ads');

  // Last: the attachment fallback teaches Chromium for this host, so run it after
  // the Servo-only checks above.
  await test('B4-servo-download-fallback', async () => {
    await sendIpc('navigate', { text: FI + '/dl' });
    const st = await waitFor(async () => {
      const s = await state();
      const d = s.downloads.find((x) => x.file && x.file.toLowerCase().endsWith('qa-download.txt'));
      return d && d.state === 'done' ? d : null;
    }, 15000, 'servo attachment download');
    const file = path.join(dlDir, 'qa-download.txt');
    if (!fs.existsSync(file)) throw new Error('download file missing: ' + file);
    const body = fs.readFileSync(file, 'utf8');
    if (!body.includes('godri playtest download')) throw new Error('unexpected download content: ' + JSON.stringify(body));
    return { state: st.state, bytes: body.length };
  });
}

async function runLazy() {
  await test('lazy-active-loaded-rest-hibernated', async () => {
    const ts = await waitFor(async () => { const l = await tabs(); return l.length === 10 ? l : null; }, 15000, '10 CLI lazy tabs');
    const activeTab = ts.find((t) => t.active);
    if (!activeTab || !activeTab.url.endsWith('/lazy/10')) throw new Error('active lazy tab wrong: ' + JSON.stringify(activeTab));
    const loaded = await waitFor(async () => {
      const l = await tabs();
      const a = l.find((t) => t.active);
      return a && a.title === 'QA Lazy 10' && !a.loading && !a.hibernated ? l : null;
    }, 12000, 'active lazy tab loaded');
    const hib = loaded.filter((t) => t.hibernated).length;
    if (hib !== 9) throw new Error('expected 9 hibernated tabs, got ' + hib + ': ' + JSON.stringify(loaded.map((t) => [t.id, t.hibernated, t.url, t.title])));
    const reqs = (await fixtureRequests()).filter((r) => String(r).startsWith('/lazy/'));
    if (reqs.length !== 1 || !reqs[0].includes('/lazy/10')) throw new Error('lazy requests expected only /lazy/10: ' + JSON.stringify(reqs));
    return { tabs: 10, hibernated: 9, requests: reqs };
  });

  await test('lazy-select-loads-on-demand', async () => {
    const t = (await tabs()).find((x) => x.url.endsWith('/lazy/5'));
    if (!t) throw new Error('lazy 5 tab missing');
    await sendIpc('select', { id: t.id });
    const loaded = await waitFor(async () => {
      const l = await tabs();
      const a = l.find((x) => x.id === t.id);
      return a && a.active && a.title === 'QA Lazy 5' && !a.loading && !a.hibernated ? l : null;
    }, 12000, 'lazy 5 loaded on select');
    const hib = loaded.filter((x) => x.hibernated).length;
    if (hib !== 8) throw new Error('expected 8 hibernated after select, got ' + hib);
    const reqs = await fixtureRequests();
    if (!reqs.some((r) => String(r).includes('/lazy/5'))) throw new Error('lazy 5 was not requested');
    return { hibernated: 8 };
  });
}

async function main() {
  try {
    const ui = await findUiTarget();
    cdp = await connect(ui.webSocketDebuggerUrl);
    ({ ev, evJson, send } = cdp);
    await send('Runtime.enable');
    await waitFor(() => ev(`!!(window.T && T.store && T.ipc && T.store.get)`), 20000, 'UI ready');
    await installHooks();
    if (suite === 'chromium') await runChromium();
    else if (suite === 'auto') await runAuto();
    else if (suite === 'lazy') await runLazy();
    else throw new Error('unknown suite ' + suite);
  } catch (e) {
    results.push({ id: 'suite-' + suite, status: 'fail', error: String(e && e.message || e).slice(0, 700) });
  } finally {
    try { if (cdp) cdp.close(); } catch {}
    saveResults();
  }
  process.exit(results.some((r) => r.status === 'fail') ? 1 : 0);
}
main();

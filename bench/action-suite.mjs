// Persistent CDP action driver for bench/measure-actions.ps1.
// Connects to a running Godri WebView2 UI (--webview-ui + GODRI_DEVTOOLS_PORT),
// executes one inventory action at a time on HTTP request, and reports the
// in-page/action wall time plus a compact verification detail. External CPU
// cycles, private RAM, disk and GPU are sampled by the PowerShell orchestrator.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const [devPortArg, ctlPortArg, fixturePortArg, dlDirArg, godriDirArg, userProfileArg, suiteArg, onlyArg] = process.argv.slice(2);
const devPort = Number(devPortArg);
const ctlPort = Number(ctlPortArg);
const fixturePort = Number(fixturePortArg);
const dlDir = dlDirArg;
const godriDir = godriDirArg;
const userProfile = userProfileArg;
const suite = suiteArg || 'chromium';
const isAuto = suite === 'auto';
const FI = `http://127.0.0.1:${fixturePort}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const round = (v) => Math.round(v * 1000) / 1000;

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
  const consoleErrors = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id && pending.has(m.id)) { const p = pending.get(m.id); pending.delete(m.id); p(m); }
    else if (m.method === 'Runtime.exceptionThrown' || (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error')) consoleErrors.push(m.method);
  };
  const send = (method, params = {}) => new Promise((resolve) => { const id = ++msgId; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
  const ev = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.error) throw new Error(r.error.message || 'CDP error');
    if (r.result && r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text || 'evaluate exception');
    return r.result?.result?.value;
  };
  const evJson = async (expr) => JSON.parse(await ev(expr));
  return { send, ev, evJson, consoleErrors, close: () => { try { ws.close(); } catch {} } };
}
async function waitFor(fn, timeoutMs, label, interval = 15) {
  const t0 = Date.now(); let last;
  while (Date.now() - t0 < timeoutMs) {
    try { last = await fn(); if (last) return last; } catch (e) { last = String(e && e.message || e); }
    await sleep(interval);
  }
  throw new Error(`timeout waiting for ${label} (last=${JSON.stringify(last)})`);
}
const readJson = (p) => { try { return JSON.parse(fs.readFileSync(p, 'utf8')); } catch { return null; } };

let cdp, ev, evJson, send, pageCdp = null;
const MOD = { alt: 1, ctrl: 2, meta: 4, shift: 8 };
async function key({ key: keyName, code, vk, ctrl, shift, alt }) {
  const modifiers = (ctrl ? MOD.ctrl : 0) + (shift ? MOD.shift : 0) + (alt ? MOD.alt : 0);
  const base = { key: keyName, code: code || keyName, windowsVirtualKeyCode: vk || 0, nativeVirtualKeyCode: vk || 0, modifiers };
  await send('Input.dispatchKeyEvent', { type: keyName.length === 1 ? 'keyDown' : 'rawKeyDown', ...base, text: keyName.length === 1 && !ctrl && !alt ? keyName : undefined });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
}
async function pressEscape() { await key({ key: 'Escape', code: 'Escape', vk: 27 }); }
async function pressEnter() {
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
  await send('Input.dispatchKeyEvent', { type: 'char', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, text: '\r' });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
}
async function connectPage(substr, timeoutMs = 6000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const ts = await targets();
    const t = ts.find((x) => x.type === 'page' && (x.url || '').includes(substr) && !/tandem\.localhost/i.test(x.url || ''));
    if (t) {
      if (pageCdp && pageCdp.url === t.url && pageCdp.devPort === devPort) return pageCdp;
      if (pageCdp) { try { pageCdp.close(); } catch {} }
      const c = await connect(t.webSocketDebuggerUrl);
      c.url = t.url; c.devPort = devPort; pageCdp = c;
      await c.send('Runtime.enable');
      return c;
    }
    await sleep(100);
  }
  throw new Error('page target not found: ' + substr);
}
const tabs = () => evJson(`JSON.stringify(T.store.get().tabs)`);
const active = async () => (await tabs()).find((t) => t.active);
const state = () => evJson(`JSON.stringify((()=>{const s=T.store.get(); return {tabs:s.tabs, history:s.history, bookmarks:s.bookmarks, downloads:s.downloads, notes:s.notes, reading:s.reading, sessions:s.sessions, groups:s.groups, workspaces:s.workspaces, closedCount:s.closedCount, tileLayouts:s.tileLayouts, webPanels:s.webPanels, settings:s.settings, memory:s.memory, ai:s.ai, obscura:s.obscura};})())`);
const sendIpc = (cmd, fields = {}) => ev(`(()=>{ T.ipc.send(${JSON.stringify(cmd)}, ${JSON.stringify(fields)}); return true; })()`);
// The core replaces the whole settings object on settings_set; merge the patch into the current
// settings so unrelated keys (enginePolicy, adblock, restoreSession...) are preserved.
async function setSettings(patch) {
  const cur = (await state()).settings || {};
  const next = Object.assign({}, cur, patch);
  await sendIpc('settings_set', { settings: next });
  return next;
}
const clearEv = (name) => ev(`(()=>{ ${name ? `window.__ev[${JSON.stringify(name)}].length=0;` : 'Object.keys(window.__ev).forEach(k=>window.__ev[k].length=0);'} return true; })()`);
const evArr = async (name) => await evJson(`JSON.stringify(window.__ev[${JSON.stringify(name)}] || [])`);
const panelOn = () => ev(`document.getElementById('panel').classList.contains('on')`);
const clickSel = (sel) => ev(`(()=>{const e=document.querySelector(${JSON.stringify(sel)}); if(!e) return false; e.click(); return true;})()`);
const clickText = (text) => ev(`(()=>{const b=Array.from(document.querySelectorAll('button')).find(x=>(x.textContent||'').includes(${JSON.stringify(text)})); if(!b) return false; b.click(); return true;})()`);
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
async function selectTabById(id) {
  await sendIpc('select', { id });
  await waitFor(async () => { const a = await active(); return a && a.id === id; }, 5000, `select tab ${id}`);
}
async function filesIn(dir, ext) {
  try { return fs.readdirSync(dir).filter((f) => !ext || f.toLowerCase().endsWith(ext)); } catch { return []; }
}

async function installHooks() {
  await ev(`(()=>{
    if (window.__benchHooks) return true;
    window.__ev={toasts:[],find:[],aiTest:[],assistant:[],translate:[],capture:[],obscura:[],feeds:[],suggest:[],reader:[],thumbs:[],pageMenu:[],pageMenuProbe:[],windowState:[],omnibox:[]};
    const map={onToast:'toasts',onFind:'find',onAiTest:'aiTest',onAssistant:'assistant',onTranslate:'translate',onCapture:'capture',onObscura:'obscura',onFeeds:'feeds',onSuggest:'suggest',onReader:'reader',onThumb:'thumbs',onPageMenu:'pageMenu',onPageMenuProbe:'pageMenuProbe',onWindowState:'windowState',onOmnibox:'omnibox'};
    Object.keys(map).forEach(k=>{ const g=window.godri; if(!g) return; const orig=g[k]; if(typeof orig!=='function') return; g[k]=function(...a){ try{ window.__ev[map[k]].push(a); }catch(e){} return orig.apply(g,a); }; });
    window.__benchHooks=true; return true;
  })()`);
}

const A = {};
const add = (id, fn) => { A[id] = fn; };

// ---------- prep actions (run without reporting) ----------
add('_close', async () => {
  await ev(`(()=>{ try{ T.menus.close(); }catch(e){} try{ T.palette.close(); }catch(e){} try{ T.dialog.cancelCurrent(); }catch(e){} try{ T.addressbar.closeSuggestions(); }catch(e){} try{ T.themeEditor.close(); }catch(e){} try{ T.capture.close(); }catch(e){} try{ T.findbar.close(); }catch(e){} if(document.activeElement && document.activeElement.blur) document.activeElement.blur(); return true; })()`);
  await sleep(30);
  return { closed: true };
});
add('_prep_alpha', async () => {
  const t = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  return { id: t.id };
});
add('_prep_beta', async () => {
  const t = await ensureTab(FI + '/page/b', 'QA Beta', true);
  return { id: t.id };
});
add('_prep_tall', async () => {
  const t = await ensureTab(FI + '/tall', 'QA Tall', true);
  return { id: t.id };
});
add('_prep_panel_closed', async () => { await ev(`(()=>{ if(T.store.ui.panel) T.actions.togglePanel(T.store.ui.panel); return true; })()`); await sleep(40); return {}; });
add('_prep_two_pages', async () => {
  const beta = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  return { alpha: alpha.id, beta: beta.id };
});
add('_prep_web', async () => {
  const t = await ensureTab(FI + '/page/b', 'QA Beta', false);
  return { web: t.id };
});
add('_prep_back', async () => {
  await navigateTo(FI + '/page/a', 'QA Alpha', 8000);
  await navigateTo(FI + '/page/c', 'QA Gamma', 8000);
  return { ready: true };
});
add('_prep_hover', async () => { await ensureTab(FI + '/page/a?probe=hover', 'QA Alpha', true); await navigateTo(FI + '/page/a?probe=hover', 'QA Alpha'); return { url: FI + '/page/a?probe=hover' }; });
add('_prep_menu', async () => { await ensureTab(FI + '/page/a?probe=menu', 'QA Alpha', true); await navigateTo(FI + '/page/a?probe=menu', 'QA Alpha'); return { url: FI + '/page/a?probe=menu' }; });
add('_prep_popup', async () => { await ensureTab(FI + '/page/a?probe=popup', 'QA Alpha', true); await navigateTo(FI + '/page/a?probe=popup', 'QA Alpha'); return { url: FI + '/page/a?probe=popup' }; });
add('_prep_tile', async () => {
  const liveWeb = (t) => (isAuto ? t.engine !== 'internal' : t.engine === 'chromium') && !t.hibernated && !t.pinned && t.url.startsWith('http');
  let list = (await tabs()).filter(liveWeb);
  if (list.length < 1) { await ensureTab(FI + '/page/a', 'QA Alpha', false); list = (await tabs()).filter(liveWeb); }
  let guard = 0;
  while (list.length < 2 && guard++ < 3) {
    const n0 = (await tabs()).length;
    await sendIpc('new_tab', { url: FI + (guard === 1 ? '/page/c' : '/page/b') });
    await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 && ts.some((x) => x.url === FI + (guard === 1 ? '/page/c' : '/page/b') && !x.loading && !x.hibernated); }, 12000, 'tile tab load');
    list = (await tabs()).filter(liveWeb);
  }
  if (list.length < 2) throw new Error('could not prepare 2 live web tabs');
  await selectTabById(list[0].id);
  return { ids: [list[0].id, list[1].id] };
});

// ---------- Section 2: window ----------
add('WI-08', async () => {
  await ev(`(()=>{ T.toast.show('bench toast'); return true; })()`);
  await waitFor(() => ev(`(document.getElementById('toast')?.textContent||'').includes('bench toast')`), 1500, 'toast');
  return { shown: true };
});
add('WI-04', async () => {
  await clearEv('windowState');
  await sendIpc('window_toggle_maximize');
  await sleep(80);
  await sendIpc('window_toggle_maximize');
  return { toggled: true };
});

// ---------- Section 3: tabs ----------
add('TB-01', async () => {
  const n0 = (await tabs()).length;
  await ev(`(()=>{ T.actions.run('new-tab'); return true; })()`);
  await waitFor(async () => (await tabs()).length === n0 + 1, 5000, 'new tab');
  return { tabs: n0 + 1 };
});
add('TB-04', async () => {
  const list = await tabs();
  const target = list.find((t) => !t.active) || list[0];
  const before = (await active()).id;
  await sendIpc('select', { id: target.id });
  await waitFor(async () => { const a = await active(); return a && a.id === target.id; }, 5000, 'select tab');
  return { from: before, to: target.id };
});
add('TB-05', async () => {
  const list = await tabs();
  const second = list[1] || list[0];
  if (list.length > 1 && list[0].active) { await sendIpc('select', { id: list[0].id }); await waitFor(async () => (await active()).id === list[0].id, 3000, 'select first'); }
  await key({ key: '2', code: 'Digit2', vk: 50, ctrl: true });
  await waitFor(async () => { const a = await active(); return a && a.id === second.id; }, 4000, 'ctrl+2');
  return { active: second.id };
});
add('TB-06', async () => {
  const before = (await active()).id;
  await ev(`(()=>{ T.actions.cycle(1); return true; })()`);
  await waitFor(async () => (await active()).id !== before, 5000, 'cycle tabs');
  return { active: (await active()).id };
});
add('TB-07', async () => {
  const list = await tabs();
  const target = list.find((t) => t.url.startsWith('http')) || list.find((t) => !t.active) || list[list.length - 1];
  const n0 = list.length;
  const c0 = (await state()).closedCount;
  await ev(`(()=>{ T.actions.closeTab(${JSON.stringify(target.id)}); return true; })()`);
  await waitFor(async () => (await tabs()).length <= n0 - 1 && (await state()).closedCount > c0, 5000, 'close tab');
  return { closed: target.id, web: target.url.startsWith('http'), tabs: (await tabs()).length };
});
add('TB-08', async () => {
  const n0 = (await tabs()).length;
  await ev(`(()=>{ T.actions.run('reopen'); return true; })()`);
  await waitFor(async () => (await tabs()).length === n0 + 1, 5000, 'reopen closed');
  return { tabs: n0 + 1 };
});
add('TB-09', async () => {
  const list = await tabs();
  const target = list[list.length - 1];
  const idx0 = list.findIndex((t) => t.id === target.id);
  await sendIpc('move_tab', { id: target.id, index: 0 });
  await waitFor(async () => (await tabs())[0].id === target.id, 4000, 'move tab');
  return { id: target.id, from: idx0, to: 0 };
});
add('TB-03', async () => {
  const n0 = (await tabs()).length;
  await sendIpc('new_private_tab', {});
  await waitFor(async () => (await tabs()).length === n0 + 1, 5000, 'new private tab');
  return { tabs: n0 + 1 };
});
add('TB-10', async () => {
  const t = await active();
  await sendIpc('pin', { id: t.id, pinned: true });
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.pinned === true; }, 4000, 'pin');
  return { id: t.id, pinned: true };
});
add('TB-11', async () => {
  let list = await tabs(); let t = list.find((x) => !x.active && (isAuto ? x.engine !== 'internal' : x.engine === 'chromium') && !x.hibernated && x.url === FI + '/page/b');
  if (!t) t = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('mute', { id: t.id, muted: true });
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.muted === true; }, 4000, 'mute');
  return { id: t.id, active: alpha.id };
});
add('TB-12', async () => {
  const list = await tabs(); const t = list.find((x) => !x.pinned) || list[0];
  await sendIpc('set_group', { id: t.id, group: 'Bench' });
  await waitFor(async () => (await state()).groups.some((g) => g.name === 'Bench'), 4000, 'set_group');
  return { id: t.id, group: 'Bench' };
});
add('TB-13', async () => {
  await ev(`(()=>{ T.store.toggleCollapsed('Bench'); return true; })()`);
  const collapsed = await ev(`T.store.ui.collapsed.has('Bench')`);
  return { collapsed };
});
add('TB-18', async () => {
  await sendIpc('new_tab', { url: FI + '/page/b' });
  const t = await waitFor(async () => (await tabs()).find((x) => x.url === FI + '/page/b' && !x.loading && x.title === 'QA Beta'), 12000, 'beta tab');
  const alpha = (await tabs()).find((x) => x.url === FI + '/page/a');
  if (alpha) await selectTabById(alpha.id);
  await sendIpc('hibernate', { id: t.id });
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.hibernated === true; }, 5000, 'hibernate');
  return { id: t.id };
});
add('TB-19', async () => {
  await sendIpc('free_memory');
  await sleep(150);
  return { sent: true, memory: (await state()).memory };
});
add('TB-20', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const t = await active();
  const e0 = t.engine;
  await sendIpc('swap');
  await waitFor(async () => { const x = (await active()); return x && x.engine !== e0 && !x.loading; }, 12000, 'swap engine');
  return { from: e0, to: (await active()).engine };
});
add('TB-22', async () => {
  await clearEv('thumbs');
  const rect = await evJson(`JSON.stringify((()=>{ const el=document.querySelector('.tab[role=tab]:not(.stack-head)') || document.querySelector('.tab'); if(!el) return null; const r=el.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`);
  if (!rect) throw new Error('no tab to hover');
  await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
  let hit = null;
  try { hit = await waitFor(async () => { const th = await evArr('thumbs'); const hc = await ev(`!!document.querySelector('.hovercard, .hc')`); return (th.length || hc) ? { thumbs: th.length, hovercard: hc } : null; }, 1200, 'hovercard'); } catch { hit = { thumbs: 0, hovercard: false }; }
  return hit;
});
add('TB-23', async () => {
  const ok = await clickSel('[aria-label="Todas as abas"]');
  if (!ok) throw new Error('all-tabs button missing');
  await waitFor(() => ev(`T.palette.isOpen()`), 2500, 'all tabs palette');
  return { open: true };
});
add('TB-24', async () => {
  const list = (await tabs()).filter((t) => (isAuto ? t.engine !== 'internal' : t.engine === 'chromium') && !t.hibernated && t.url.startsWith('http'));
  if (list.length < 2) throw new Error('need 2 live web tabs for tile');
  await sendIpc('tile', { ids: [list[0].id, list[1].id] });
  await sleep(120);
  return { ids: [list[0].id, list[1].id] };
});
add('TB-25', async () => {
  const n0 = (await state()).tileLayouts.length;
  await sendIpc('tile_save', { name: 'bench' });
  await waitFor(async () => (await state()).tileLayouts.length === n0 + 1, 4000, 'tile save');
  return { layouts: n0 + 1 };
});
add('TB-17', async () => {
  const t = await active();
  const n0 = (await tabs()).length;
  await ev(`(()=>{ T.actions.duplicateTab(${JSON.stringify(t.id)}); return true; })()`);
  await waitFor(async () => (await tabs()).length === n0 + 1, 8000, 'duplicate tab');
  return { tabs: n0 + 1 };
});

// ---------- Section 4: address bar ----------
add('AB-01', async () => {
  await ev(`(()=>{ T.actions.run('focus-address'); return true; })()`);
  await waitFor(() => ev(`T.addressbar.isFocused()`), 2000, 'omnibox focus');
  return { focused: true };
});
add('AB-04', async () => {
  await sendIpc('navigate', { text: FI + '/page/a' });
  const t = await waitTitle('QA Alpha');
  return { tab: t.id, url: t.url, engine: t.engine };
});
add('AB-11', async () => {
  const t = await active();
  if (!t || t.url !== FI + '/page/a') await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const n0 = (await state()).bookmarks.length;
  await ev(`(()=>{ T.actions.toggleBookmark(); return true; })()`);
  await waitFor(async () => (await state()).bookmarks.length === n0 + 1, 4000, 'bookmark add');
  return { bookmarks: n0 + 1 };
});
add('PG-03', async () => {
  const n0 = (await tabs()).length;
  await sendIpc('new_tab', { url: FI + '/page/b' });
  const t = await waitFor(async () => (await tabs()).find((x) => x.url === FI + '/page/b' && !x.loading && x.title === 'QA Beta'), 12000, 'chromium page load');
  return { tabs: n0 + 1, engine: t.engine };
});
add('PG-04', async () => {
  await sendIpc('navigate', { text: FI + '/page/a' });
  const t = await waitTitle('QA Alpha');
  return { engine: t.engine, url: t.url };
});
add('PG-01', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('navigate', { text: FI + '/page/c' });
  const t = await waitTitle('QA Gamma');
  return { url: t.url };
});
add('AB-07', async () => {
  await sendIpc('back');
  try {
    const t = await waitFor(async () => { const a = await active(); return a && a.url === FI + '/page/a' && !a.loading ? a : null; }, 6000, 'back');
    return { url: t.url };
  } catch (e) {
    const a = await active();
    throw new Error('back timeout active=' + JSON.stringify({ url: a && a.url, title: a && a.title, canBack: a && a.canBack, loading: a && a.loading }));
  }
});
add('AB-08', async () => {
  await sendIpc('forward');
  const t = await waitFor(async () => { const a = await active(); return a && a.url === FI + '/page/c' && !a.loading ? a : null; }, 10000, 'forward');
  return { url: t.url };
});
add('AB-09', async () => {
  await sendIpc('reload');
  await sleep(120);
  const t = await waitFor(async () => { const a = await active(); return a && !a.loading && a.url === FI + '/page/c' ? a : null; }, 10000, 'reload');
  return { url: t.url };
});
add('AB-10', async () => {
  await ev(`(()=>{ T.actions.run('start'); return true; })()`);
  const t = await waitFor(async () => { const a = await active(); return a && a.url === 'godri://start' ? a : null; }, 5000, 'home');
  return { url: t.url };
});
add('AB-02', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await ev(`(()=>{ T.addressbar.focus(); return true; })()`);
  await sleep(40);
  await ev(`(()=>{ const i=document.querySelector('input[aria-label="Endereco ou pesquisa"], input[aria-label="Endere\\u00e7o ou pesquisa"]'); if(!i) return false; i.value='127.0.0.1'; i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
  await waitFor(() => ev(`T.addressbar.isOpen()`), 3000, 'suggestions');
  return { open: true };
});
add('AB-06', async () => {
  await ev(`(()=>{ T.addressbar.focus(); const i=document.querySelector('input[aria-label="Endereco ou pesquisa"], input[aria-label="Endere\\u00e7o ou pesquisa"]'); if(i){ i.value='2+2'; i.dispatchEvent(new Event('input',{bubbles:true})); } return true; })()`);
  await waitFor(() => ev(`(document.querySelector('.sugg.on')?.textContent||'').includes('= 4')`), 2500, 'calc result');
  return { result: 4 };
});
add('AB-12', async () => {
  const ok = await clickSel('[aria-label^="Bloqueador"]');
  if (!ok) throw new Error('blocker button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'blocker menu');
  return { open: true };
});
add('AB-13', async () => {
  const ok = await clickSel('.site-btn');
  if (!ok) throw new Error('site button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'site menu');
  return { open: true };
});
add('AB-15', async () => {
  const ok = await clickSel('#toolbar [title^="Capturar"], .omni [title^="Capturar"]');
  if (!ok) throw new Error('capture button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'capture menu');
  return { open: true };
});
add('PG-18', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await clearEv('reader'); await clearEv('toasts');
  await sendIpc('reader', { on: true });
  if (isAuto) {
    await sleep(150);
    const a = await active();
    return { reader: !!(a && a.reader), toasts: (await evArr('toasts')).length, engine: a && a.engine };
  }
  const t = await waitFor(async () => { const a = await active(); const r = await evArr('reader'); return (a && a.reader) || r.length ? a : null; }, 6000, 'reader on');
  return { reader: !!t.reader, engine: t.engine };
});
add('AB-16', async () => {
  const ok = await clickSel('.omni [title^="Sair do modo leitura"], .omni [title^="Modo leitura"]');
  if (!ok) throw new Error('reader button missing');
  await waitFor(async () => { const a = await active(); return a && a.reader === false; }, 5000, 'reader off');
  return { reader: false };
});
add('PG-19', async () => {
  if (isAuto) {
    await clearEv('find');
    await sendIpc('find', { text: 'PLAYTESTNEEDLE' });
    const hit = await waitFor(async () => { const a = await evArr('find'); return a.find((r) => r[0] && typeof r[0].n === 'number' && r[0].n > 0) || null; }, 5000, 'find result');
    return { n: hit[0].n, via: 'ipc' };
  }
  await ev(`(()=>{ T.findbar.open(); return true; })()`);
  await sleep(30);
  await ev(`(()=>{ const i=document.querySelector('.fb-input'); if(!i) return false; i.value='PLAYTESTNEEDLE'; i.dispatchEvent(new Event('input',{bubbles:true})); i.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true})); return true; })()`);
  const hit = await waitFor(async () => { const a = await evArr('find'); return a.find((r) => r[0] && typeof r[0].n === 'number' && r[0].n > 0) || null; }, 5000, 'find result');
  return { n: hit[0].n };
});
add('PG-14', async () => {
  await sendIpc('site_pref', { images: false, scripts: false });
  await sleep(80);
  await sendIpc('site_pref', { reset: true });
  return { sent: true };
});
add('PG-10', async () => {
  const pc = await connectPage('/page/a?probe=hover', 8000);
  const rect = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const e=document.getElementById('to-b'); if(!e) return null; const r=e.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`));
  if (!rect) throw new Error('link missing');
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
  await waitFor(() => ev(`(document.querySelector('.st-hover')?.textContent||'').includes('/page/b')`), 2500, 'hover status');
  return { hover: true };
});
add('PG-22', async () => {
  const pc = await connectPage('/page/a?probe=menu', 8000);
  const rect = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const e=document.getElementById('to-b'); if(!e) return null; const r=e.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`));
  if (!rect) throw new Error('link missing');
  await clearEv('pageMenuProbe');
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
  await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rect[0], y: rect[1], button: 'right', buttons: 2, clickCount: 1 });
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rect[0], y: rect[1], button: 'right', buttons: 0, clickCount: 1 });
  let probe;
  try {
    probe = await waitFor(async () => { const a = await evArr('pageMenuProbe'); return a.length ? a[0][0] : null; }, 2500, 'page context menu probe');
  } catch (e) {
    const pm = await evArr('pageMenu');
    throw new Error('no menu probe; pageMenu events=' + pm.length + ' rect=' + JSON.stringify(rect));
  }
  // Close the native WebView2 menu so it does not linger over the following actions.
  try {
    await pc.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
    await pc.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  } catch {}
  const labels = (probe.customs || []).map((c) => c.label);
  if (!probe.link || !probe.link.includes('/page/b')) throw new Error('wrong target link: ' + JSON.stringify(probe.link));
  if (!labels.some((l) => l.includes('Abrir link em nova aba'))) throw new Error('missing open-link entry; labels=' + JSON.stringify(labels));
  return { open: true, customs: labels.length, slots: (probe.slots || []).length, native: (probe.native || []).length };
});
add('PG-07', async () => {
  const pc = await connectPage('/tall');
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 300, y: 300, deltaX: 0, deltaY: 600 });
  await waitFor(async () => (await pc.ev('window.scrollY')) > 0, 2500, 'page scroll');
  return { scrollY: await pc.ev('window.scrollY') };
});
add('PG-09', async () => {
  const scrolled = await ev(`(()=>{ const el=document.getElementById('internal') || document.getElementById('content'); if(!el) return 0; el.scrollTop = 200; return el.scrollTop; })()`);
  return { scrollTop: scrolled };
});
add('PG-35', async () => {
  const pc = await connectPage('/page/a?probe=popup', 8000);
  const n0 = (await tabs()).length;
  const rect = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const e=document.getElementById('blank'); if(!e) return null; e.scrollIntoView({block:'center'}); const r=e.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`));
  if (!rect) throw new Error('blank link missing');
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
  await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rect[0], y: rect[1], button: 'left', clickCount: 1 });
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rect[0], y: rect[1], button: 'left', clickCount: 1 });
  await waitFor(async () => (await tabs()).length === n0 + 1, 5000, 'popup tab');
  return { tabs: n0 + 1 };
});

// ---------- Section 6: menus and shortcuts ----------
add('MN-01', async () => {
  const ok = await clickSel('.logo-btn');
  if (!ok) throw new Error('logo button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'main menu');
  return { open: true };
});
add('MN-02', async () => {
  const ok = await clickSel('.logo-btn');
  if (!ok) throw new Error('logo button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'main menu');
  const sub = await ev(`(()=>{ const el=document.querySelector('.menu .mi[data-sub]'); if(!el) return false; el.dispatchEvent(new PointerEvent('pointerenter',{bubbles:true})); el.click(); return true; })()`);
  if (!sub) throw new Error('no submenu item');
  await waitFor(() => ev(`document.querySelectorAll('.menu').length >= 2`), 2000, 'submenu');
  return { menus: await ev(`document.querySelectorAll('.menu').length`) };
});
add('MN-03', async () => {
  await ev(`(()=>{ const el=document.querySelector('.tab[role=tab]'); if(!el) return false; el.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:120,clientY:20,button:2})); return true; })()`);
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'tab context menu');
  return { open: true };
});
add('MN-05', async () => {
  const ok = await clickSel('.ws-btn');
  if (!ok) throw new Error('workspace button missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2000, 'workspace menu');
  return { open: true };
});
add('MN-06', async () => {
  const ok = await clickSel('[aria-label="Todas as abas"]');
  if (!ok) throw new Error('all-tabs button missing');
  await waitFor(() => ev(`T.palette.isOpen()`), 2000, 'all tabs');
  return { open: true };
});
add('MN-07', async () => {
  await ev(`(()=>{ T.palette.open(); return true; })()`);
  await waitFor(() => ev(`T.palette.isOpen()`), 2000, 'palette');
  return { open: true };
});
add('MN-09', async () => {
  await pressEscape();
  await waitFor(() => ev(`!T.palette.isOpen() && !T.menus.isOpen() && !T.dialog.isOpen()`), 2000, 'esc close');
  return { closed: true };
});
add('MN-10', async () => {
  await ev(`(()=>{ window.__benchDlg = T.dialog.ask({title:'Bench', fields:[{key:'name',label:'Nome'}]}); return true; })()`);
  await waitFor(() => ev(`!!document.querySelector('[role=dialog]')`), 2000, 'dialog open');
  return { open: true };
});
add('MN-08', async () => {
  await ev(`(()=>{ if(document.activeElement && document.activeElement.blur) document.activeElement.blur(); return true; })()`);
  const n0 = (await tabs()).length;
  await key({ key: 't', code: 'KeyT', vk: 84, ctrl: true });
  await waitFor(async () => (await tabs()).length === n0 + 1, 4000, 'Ctrl+T');
  return { tabs: n0 + 1 };
});
add('TB-02', async () => {
  const ok = await clickSel('.logo-btn');
  if (!ok) throw new Error('logo missing');
  try { await waitFor(() => ev(`T.menus.isOpen()`), 1500, 'main menu'); } catch { await ev(`(()=>{ const b=document.querySelector('.logo-btn'); if(b && T.mainmenu) T.mainmenu.open(b); return true; })()`); await waitFor(() => ev(`T.menus.isOpen()`), 1500, 'main menu fallback'); }
  const opened = await ev(`(()=>{ const el=Array.from(document.querySelectorAll('.menu .mi[data-sub]')).find(x=>(x.textContent||'').includes('Arquivo')); if(!el) return false; el.dispatchEvent(new PointerEvent('pointerenter',{bubbles:true})); el.click(); return true; })()`);
  if (!opened) throw new Error('Arquivo submenu missing');
  await waitFor(() => ev(`document.querySelectorAll('.menu').length >= 2`), 1500, 'file submenu');
  const n0 = (await tabs()).length;
  const clicked = await ev(`(()=>{ const b=Array.from(document.querySelectorAll('.menu .mi')).find(x=>(x.textContent||'').includes('Nova aba')); if(!b) return false; b.click(); return true; })()`);
  if (!clicked) throw new Error('Nova aba item missing');
  await waitFor(async () => (await tabs()).length === n0 + 1, 4000, 'menu new tab');
  return { tabs: n0 + 1 };
});

// ---------- Section 5: page actions ----------
add('PG-31', async () => {
  const n0 = (await tabs()).length;
  await sendIpc('new_tab', { url: FI + '/dl' });
  const st = await waitFor(async () => { const s = await state(); const d = s.downloads.find((x) => x.file && x.file.toLowerCase().endsWith('qa-download.txt')); const file = path.join(dlDir, 'qa-download.txt'); return d && d.state === 'done' && fs.existsSync(file) ? d : null; }, 12000, 'download');
  return { state: st.state, tabs: n0 + 1 };
});
add('PG-26', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const before = await filesIn(dlDir, '.pdf');
  await sendIpc('save_pdf');
  const got = await waitFor(async () => { const now = await filesIn(dlDir, '.pdf'); return now.length > before.length ? now.find((f) => !before.includes(f)) : null; }, 10000, 'pdf file');
  return { file: got };
});
add('PG-28', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await clearEv('capture');
  await sendIpc('capture', { area: true });
  const hit = await waitFor(async () => { const open = await ev(`T.capture.isOpen()`); const calls = await evArr('capture'); return open || calls.length ? { open, calls: calls.length } : null; }, 8000, 'area overlay');
  return hit;
});
// ---------- Section 7: panels ----------
add('AB-20', async () => {
  const ok = await clickSel('#toolbar [title^="Painel lateral"], .omni [title^="Painel lateral"]');
  if (!ok) throw new Error('panel button missing');
  await waitFor(panelOn, 2500, 'panel open');
  return { open: true };
});
add('PN-01', async () => {
  await ev(`(()=>{ T.actions.togglePanel('history'); return true; })()`);
  await waitFor(panelOn, 2500, 'panel open');
  return { panel: await ev(`T.store.ui.panel`) };
});
add('PN-04', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='history') T.actions.togglePanel('history'); return true; })()`);
  await waitFor(panelOn, 2500, 'history panel');
  await ev(`(()=>{ const i=document.querySelector('#panel input[type=search]'); if(!i) return false; i.value='QA'; i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
  await sleep(60);
  return { rows: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-05', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='bookmarks') T.actions.togglePanel('bookmarks'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'bookmarks' && (await panelOn()), 2500, 'bookmarks panel');
  return { items: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-06', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='history') T.actions.togglePanel('history'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'history' && (await panelOn()), 2500, 'history panel');
  return { items: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-08', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='downloads') T.actions.togglePanel('downloads'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'downloads' && (await panelOn()), 2500, 'downloads panel');
  return { items: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-07', async () => {
  await sendIpc('history_clear');
  await waitFor(async () => (await state()).history.length === 0, 4000, 'history clear');
  return { history: 0 };
});
add('PN-09', async () => {
  const n0 = (await state()).notes.length;
  await sendIpc('note_save', { text: 'bench note', url: null });
  await waitFor(async () => (await state()).notes.length === n0 + 1, 4000, 'note save');
  return { notes: n0 + 1 };
});
add('PN-10', async () => {
  const n0 = (await state()).reading.length;
  await sendIpc('reading_add', { url: FI + '/page/a', title: 'QA Alpha' });
  await waitFor(async () => (await state()).reading.length === n0 + 1, 4000, 'reading add');
  return { reading: n0 + 1 };
});
add('PN-11', async () => {
  const n0 = (await state()).sessions.length;
  await sendIpc('session_save', { name: 'bench' });
  await waitFor(async () => (await state()).sessions.length === n0 + 1, 4000, 'session save');
  return { sessions: n0 + 1 };
});
add('PN-12', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='window') T.actions.togglePanel('window'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'window' && (await panelOn()), 2500, 'window panel');
  return { items: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-13', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='memory') T.actions.togglePanel('memory'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'memory' && (await panelOn()), 2500, 'memory panel');
  return { items: await ev(`document.querySelectorAll('#panel .p-body > *').length`) };
});
add('PN-14', async () => {
  const n0 = (await state()).webPanels.length;
  await sendIpc('webpanel_add', { url: FI + '/page/a', title: 'QA Alpha' });
  await waitFor(async () => (await state()).webPanels.length === n0 + 1, 6000, 'webpanel add');
  return { webPanels: n0 + 1 };
});
add('PN-15', async () => {
  await clearEv('feeds');
  await sendIpc('feed_add', { url: FI + '/feed.xml' });
  await waitFor(async () => (await evArr('feeds')).length > 0, 6000, 'feed add');
  return { feeds: (await evArr('feeds')).length };
});
add('PN-16', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='research') T.actions.togglePanel('research'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'research' && (await panelOn()), 2500, 'research panel');
  return { ok: true };
});
add('PN-17', async () => {
  await ev(`(()=>{ if(T.store.ui.panel!=='assistant') T.actions.togglePanel('assistant'); return true; })()`);
  await waitFor(async () => (await ev(`T.store.ui.panel`)) === 'assistant' && (await panelOn()), 2500, 'assistant panel');
  return { ok: true };
});
add('PN-02', async () => {
  const ok = await clickSel('[aria-label="Personalizar a barra lateral"]');
  if (!ok) throw new Error('customize rail button missing');
  await waitFor(() => ev(`!!document.querySelector('[role=dialog]')`), 2000, 'customize dialog');
  return { open: true };
});
add('PN-03', async () => {
  await ev(`(()=>{ if(!T.store.ui.panel) T.actions.togglePanel('history'); return true; })()`);
  await waitFor(panelOn, 2500, 'panel open');
  const rect = await evJson(`JSON.stringify((()=>{ const g=document.querySelector('#panel .p-resize'); if(!g) return null; const r=g.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`);
  if (!rect) throw new Error('panel grip missing');
  const w0 = await ev(`document.getElementById('panel').offsetWidth`);
  await send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rect[0], y: rect[1], button: 'left', clickCount: 1 });
  await send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0] + 40, y: rect[1], button: 'left' });
  await send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rect[0] + 40, y: rect[1], button: 'left', clickCount: 1 });
  await sleep(60);
  const w1 = await ev(`document.getElementById('panel').offsetWidth`);
  return { w0, w1 };
});
add('PN-18', async () => {
  const before = await ev(`T.store.get().settings.showStatusBar`);
  await ev(`(()=>{ T.actions.toggleStatus(); return true; })()`);
  await waitFor(async () => (await ev(`T.store.get().settings.showStatusBar`)) !== before, 2500, 'status bar toggle');
  return { showStatusBar: !before };
});
add('PN-19', async () => {
  await ev(`(()=>{ if(!T.store.ui.panel) T.actions.togglePanel('history'); return true; })()`);
  await waitFor(panelOn, 2500, 'panel open');
  const ok = await clickSel('[aria-label="Fechar painel"]');
  if (!ok) throw new Error('panel close button missing');
  await waitFor(async () => !(await panelOn()), 2500, 'panel close');
  return { closed: true };
});

// ---------- Section 9: settings ----------
add('CF-01', async () => {
  await ev(`(()=>{ T.actions.openInternal('godri://settings', 'geral'); return true; })()`);
  await waitFor(() => ev(`!!document.querySelector('.set') && (T.store.activeTab()?.url==='godri://settings')`), 6000, 'settings page');
  return { open: true };
});
add('CF-02', async () => {
  await ev(`(()=>{ const i=document.querySelector('input[aria-label="Buscar configura\\u00e7\\u00f5es"]'); if(!i) return false; i.value='zoom'; i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
  await waitFor(() => ev(`(document.querySelector('.set-main')?.textContent||'').toLowerCase().includes('zoom')`), 2500, 'settings search');
  await ev(`(()=>{ const i=document.querySelector('input[aria-label="Buscar configura\\u00e7\\u00f5es"]'); if(i){ i.value=''; i.dispatchEvent(new Event('input',{bubbles:true})); } return true; })()`);
  return { results: true };
});
add('CF-03', async () => {
  const before = await ev(`T.store.get().settings.showStatusBar`);
  await setSettings({ showStatusBar: !before });
  await waitFor(async () => (await ev(`T.store.get().settings.showStatusBar`)) === !before, 4000, 'settings set');
  return { showStatusBar: !before };
});
add('CF-04', async () => {
  await ev(`(()=>{ T.settingsPage.goto('desempenho'); return true; })()`);
  await sleep(50);
  const ok = await clickSel('[data-reset="desempenho"]');
  if (!ok) throw new Error('reset button missing');
  await sleep(30);
  await clickSel('[data-reset="desempenho"]');
  await sleep(80);
  return { reset: true };
});
add('CF-05', async () => {
  await setSettings({ theme: 'light' });
  await waitFor(async () => (await ev(`T.store.get().settings.theme`)) === 'light', 4000, 'theme change');
  return { theme: 'light' };
});
add('CF-06', async () => {
  await ev(`(()=>{ T.settingsPage.goto('aparencia'); return true; })()`);
  await sleep(60);
  const ok = await clickText('Abrir editor');
  if (!ok) throw new Error('theme editor button missing');
  await waitFor(() => ev(`!!document.querySelector('[role=dialog]')`), 2500, 'theme editor');
  return { open: true };
});
add('CF-07', async () => {
  await ev(`(()=>{ T.settingsPage.goto('mods'); return true; })()`);
  await waitFor(() => ev(`(document.querySelector('.set-main')?.textContent||'').includes('Mods')`), 2500, 'mods page');
  return { ok: true };
});
add('CF-09', async () => {
  await ev(`(()=>{ T.presets.apply('compact'); return true; })()`);
  await sleep(100);
  return { density: await ev(`T.store.get().settings.density`) };
});
add('CF-10', async () => {
  await ev(`(()=>{ T.chains.add({name:'bench',steps:['panel-history','panel-history']}); return true; })()`);
  await ev(`(async()=>{ const c=T.chains.list().find(x=>x.name==='bench'); if(c) await T.chains.run(c); return true; })()`);
  return { ran: true };
});
add('CF-14', async () => {
  await setSettings({ hibernateMinutes: 5 });
  await waitFor(async () => (await ev(`T.store.get().settings.hibernateMinutes`)) === 5, 4000, 'hibernateMinutes');
  return { hibernateMinutes: 5 };
});
add('CF-15', async () => {
  const n0 = (await tabs()).length;
  await ev(`(()=>{ T.actions.newTab('godri://start'); return true; })()`);
  await waitFor(async () => { const a = await active(); return a && a.url === 'godri://start' && (await tabs()).length === n0 + 1; }, 5000, 'start page');
  return { tabs: n0 + 1 };
});
add('CF-16', async () => {
  await ev(`(()=>{ T.settingsPage.goto('extensoes'); return true; })()`);
  await sleep(80);
  return { ok: true };
});

// ---------- Section 8: AI/no-provider paths ----------
add('AI-01', async () => {
  await ev(`(()=>{ T.actions.openInternal('godri://settings', 'modelo-ia'); return true; })()`);
  await waitFor(() => ev(`!!document.querySelector('.ai-form')`), 5000, 'ai form');
  return { open: true };
});
add('AI-02', async () => {
  await clearEv('aiTest');
  await sendIpc('ai_test');
  const res = await waitFor(async () => { const a = await evArr('aiTest'); return a.length ? a[0][0] : null; }, 6000, 'ai test result');
  return { status: res && res.status };
});
add('AI-03', async () => {
  await sendIpc('ai_provider_clear');
  await sleep(80);
  return { configured: (await state()).ai.configured };
});
add('AI-04', async () => {
  const alpha = (await tabs()).find((x) => x.url === FI + '/page/a' && !x.hibernated) || await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await selectTabById(alpha.id);
  await clearEv('assistant');
  await sendIpc('assistant_ask', { req: 9101, mode: 'summary', ids: [alpha.id] });
  const res = await waitFor(async () => { const a = await evArr('assistant'); return a.find((x) => x[0] && x[0].req === 9101) || null; }, 8000, 'assistant result');
  return { status: res[0].status };
});
add('AI-05', async () => {
  await ev(`(()=>{ T.actions.run('summarize-tabs'); return true; })()`);
  await waitFor(panelOn, 2500, 'assistant panel');
  return { open: true };
});
add('AI-06', async () => {
  const alpha = (await tabs()).find((x) => x.url === FI + '/page/a' && !x.hibernated);
  if (alpha) await selectTabById(alpha.id);
  await clearEv('translate');
  await ev(`(()=>{ T.translate.start(); return true; })()`);
  const res = await waitFor(async () => { const a = await evArr('translate'); return a.length ? a[0][0] : null; }, 6000, 'translate result');
  return { status: res && res.status };
});
add('AI-07', async () => {
  await clearEv('obscura');
  await sendIpc('obscura_run', { req: 9102, task: 'bench task' });
  const res = await waitFor(async () => { const a = await evArr('obscura'); return a.find((x) => x[0] && x[0].req === 9102) || null; }, 6000, 'obscura result');
  return { status: res[0].status || 'error' };
});
add('AI-10', async () => {
  await sendIpc('agent_stop');
  await sleep(80);
  return { sent: true };
});

// ---------- Remaining inventory coverage (fifth pass) ----------
add('WI-02', async () => {
  await clearEv('windowState');
  await ev(`(()=>{ const el=document.getElementById('tabbar') || document.querySelector('.tabs-wrap') || document.body; el.dispatchEvent(new MouseEvent('dblclick',{bubbles:true,button:0})); return true; })()`);
  await sleep(80);
  await ev(`(()=>{ const el=document.getElementById('tabbar') || document.querySelector('.tabs-wrap') || document.body; el.dispatchEvent(new MouseEvent('dblclick',{bubbles:true,button:0})); return true; })()`);
  return { doubleClick: true, states: (await evArr('windowState')).length };
});
add('WI-06', async () => {
  const w0 = await ev(`window.innerWidth`), h0 = await ev(`window.innerHeight`);
  await sendIpc('layout', { x: 0, y: 74, width: Math.max(400, w0 - 120), height: Math.max(300, h0 - 160) });
  await sleep(60);
  await sendIpc('layout', { x: 0, y: 74, width: w0, height: Math.max(1, h0 - 74) });
  await sleep(40);
  return { w0, h0 };
});
add('WI-07', async () => {
  await sendIpc('overlay', { open: true, popups: [[10, 10, 240, 120]] });
  await sleep(60);
  await sendIpc('overlay', { open: false, popups: [] });
  await sleep(40);
  return { overlay: true };
});
add('TB-15', async () => {
  const def = await ev(`(()=>{ try { return T.store.defaultWs(); } catch(e){ return T.store.get().workspaces[0] || 'Pessoal'; } })()`);
  await ev(`(()=>{ T.actions.newWorkspace(); return true; })()`);
  await waitFor(() => ev(`!!document.querySelector('[role=dialog] input.field')`), 2500, 'workspace dialog');
  await ev(`(()=>{ const i=document.querySelector('[role=dialog] input.field'); i.value='BenchWS'; i.dispatchEvent(new Event('input',{bubbles:true})); const b=Array.from(document.querySelectorAll('[role=dialog] button')).find(x=>(x.textContent||'').includes('Criar')); if(b) b.click(); return !!b; })()`);
  await waitFor(async () => (await ev(`T.store.ui.workspace`)) === 'BenchWS', 5000, 'workspace created');
  await ev(`(()=>{ T.actions.switchWorkspace(${JSON.stringify(def)}); return true; })()`);
  await sleep(80);
  return { created: 'BenchWS', back: def };
});
add('TB-16', async () => {
  let t = await active();
  if (!t || !t.url.startsWith('http')) { await ensureTab(FI + '/page/a', 'QA Alpha', true); t = await active(); }
  await sendIpc('set_workspace', { id: t.id, workspace: 'BenchWS' });
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.workspace === 'BenchWS'; }, 4000, 'move to workspace');
  return { id: t.id, workspace: 'BenchWS' };
});
add('TB-21', async () => {
  let over = await ev(`(()=>{ const s=document.querySelector('#tabbar .tabs-scroll'); return s ? s.scrollWidth - s.clientWidth : 0; })()`);
  let guard = 0;
  while (over < 40 && guard++ < 8) {
    const n0 = (await tabs()).length;
    for (let i = 0; i < 5; i++) await sendIpc('new_tab', {});
    await waitFor(async () => (await tabs()).length === n0 + 5, 5000, 'extra tabs for scroll');
    await sleep(60);
    over = await ev(`(()=>{ const s=document.querySelector('#tabbar .tabs-scroll'); return s ? s.scrollWidth - s.clientWidth : 0; })()`);
  }
  if (over < 10) throw new Error('tab strip has no overflow');
  const moved = await ev(`(()=>{ const s=document.querySelector('#tabbar .tabs-scroll'); if(!s) return -1; s.scrollLeft=0; s.dispatchEvent(new WheelEvent('wheel',{deltaY:140,bubbles:true,cancelable:true})); return Math.round(s.scrollLeft); })()`);
  await ev(`(()=>{ const s=document.querySelector('#tabbar .tabs-scroll'); if(s) s.scrollLeft=0; return true; })()`);
  if (!(moved > 0)) throw new Error('tab strip did not scroll: ' + moved);
  return { scrollLeft: moved };
});
add('TB-26', async () => {
  let list = await tabs();
  if (list.length < 2) {
    await sendIpc('new_tab', {});
    await waitFor(async () => (await tabs()).length >= 2, 4000, 'second tab');
  }
  const domOrder = () => evJson(`JSON.stringify(Array.from(document.querySelectorAll('#tabbar .tabs-scroll .tab[role=tab]')).filter((e)=>!e.classList.contains('pinned') && !e.closest('.stack')).map((e)=>Number(e.dataset.id)))`);
  let before = await domOrder();
  if (before.length < 2) {
    const n0 = (await tabs()).length;
    await sendIpc('new_tab', {});
    await waitFor(async () => (await tabs()).length === n0 + 1, 4000, 'second loose tab');
    await sleep(80);
    before = await domOrder();
  }
  if (before.length < 2) throw new Error('need 2 loose tabs');
  const srcId = before[before.length - 1];
  const res = await ev(`(()=>{
    const id = ${JSON.stringify(srcId)};
    const els = Array.from(document.querySelectorAll('#tabbar .tabs-scroll .tab[role=tab]')).filter((e)=>!e.classList.contains('pinned') && !e.closest('.stack'));
    const src = els.find((e)=>Number(e.dataset.id) === id), dst = els[0];
    if (!src || !dst || src === dst) return { ok:false, reason:'loose tabs missing' };
    const dr = new DataTransfer();
    const fire = (el, type, x, y) => el.dispatchEvent(new DragEvent(type,{bubbles:true,cancelable:true,dataTransfer:dr,clientX:x,clientY:y,button:0}));
    const sr = src.getBoundingClientRect(), dbr = dst.getBoundingClientRect();
    fire(src, 'dragstart', sr.x + sr.width/2, sr.y + sr.height/2);
    fire(dst, 'dragover', dbr.x + 2, dbr.y + dbr.height/2);
    fire(dst, 'drop', dbr.x + 2, dbr.y + dbr.height/2);
    fire(src, 'dragend', sr.x + sr.width/2, sr.y + sr.height/2);
    return { ok:true };
  })()`);
  if (!res.ok) throw new Error(res.reason);
  let after = before;
  try { after = await waitFor(async () => { const now = await domOrder(); return now.indexOf(srcId) !== before.indexOf(srcId) ? now : null; }, 2500, 'drag reorder'); } catch {}
  if (after.indexOf(srcId) === before.indexOf(srcId)) throw new Error('drag did not reorder tabs');
  return { srcId, from: before.indexOf(srcId), to: after.indexOf(srcId) };
});
add('AB-05', async () => {
  const custom = [{ name: 'Local Bench', nick: 'lb', url: FI + '/page/a?q=%s' }];
  await setSettings({ customEngines: custom, searchEngine: 'custom:lb' });
  await waitFor(async () => { const s = (await state()).settings; return Array.isArray(s.customEngines) && s.customEngines.length === 1 && s.searchEngine === 'custom:lb'; }, 4000, 'custom engine setting');
  await ev(`(()=>{ T.addressbar.focus(); return true; })()`);
  await sleep(40);
  await ev(`(()=>{ const i=document.querySelector('input[aria-label="Endereco ou pesquisa"], input[aria-label="Endere\\u00e7o ou pesquisa"]'); if(!i) return false; i.value='lb bench query'; i.dispatchEvent(new Event('input',{bubbles:true})); return true; })()`);
  await waitFor(() => ev(`T.addressbar.isOpen()`), 2500, 'suggestions for nickname').catch(() => null);
  await pressEnter();
  const t = await waitFor(async () => { const a = await active(); return a && a.url.includes('/page/a?q=bench%20query') && a.title === 'QA Alpha' && !a.loading ? a : null; }, 10000, 'custom search navigation');
  await setSettings({ customEngines: [], searchEngine: 'duckduckgo' });
  return { url: t.url };
});
add('AB-17', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await clearEv('translate');
  const ok = await clickSel('[title^="Traduzir"]');
  if (!ok) throw new Error('translate button missing');
  const res = await waitFor(async () => { const a = await evArr('translate'); return a.length ? a[0][0] : null; }, 6000, 'translate result');
  return { status: res && res.status };
});
add('AB-18', async () => {
  const t0 = await active();
  await ev(`(()=>{ T.actions.run('zoom-in'); return true; })()`);
  const zin = await waitFor(async () => { const a = await active(); return a && a.zoom > (t0.zoom || 1) + 0.05 ? a : null; }, 3000, 'zoom in');
  await ev(`(()=>{ T.actions.run('zoom-out'); T.actions.run('zoom-reset'); return true; })()`);
  const back = await waitFor(async () => { const a = await active(); return a && Math.abs((a.zoom || 1) - ((await state()).settings.defaultZoom || 1)) < 0.01 ? a : null; }, 3000, 'zoom reset');
  return { zoomIn: zin.zoom, reset: back.zoom };
});
add('AB-19', async () => {
  let st = await state();
  if (!st.history.some((h) => h.id != null)) {
    await ensureTab(FI + '/page/a', 'QA Alpha', true);
    await sendIpc('navigate', { text: FI + '/page/a?q=hist-' + Date.now() });
    await waitTitle('QA Alpha');
    try { await waitFor(async () => (await state()).history.some((h) => h.id != null), 4000, 'history recorded'); } catch {}
    st = await state();
  }
  const item = st.history.find((h) => h.id != null);
  if (!item) throw new Error('history entry with id missing: ' + JSON.stringify(st.history.slice(0, 2)));
  const n0 = st.history.length;
  await sendIpc('history_remove', { id: item.id });
  await waitFor(async () => (await state()).history.length < n0, 4000, 'history remove');
  return { removed: item.id };
});
add('PG-02', async () => {
  const prior = (await state()).settings.enginePolicy || 'auto';
  await setSettings({ enginePolicy: 'servo' });
  await waitFor(async () => (await state()).settings.enginePolicy === 'servo', 4000, 'engine policy servo');
  await sendIpc('navigate', { text: FI + '/page/c' });
  const t = await waitTitle('QA Gamma');
  await setSettings({ enginePolicy: prior });
  if (!isAuto) {
    const n0 = (await tabs()).length;
    if (n0 > 1) { await sendIpc('close', { id: t.id }); await waitFor(async () => (await tabs()).length < n0, 4000, 'close servo probe tab'); }
  }
  return { engine: t.engine, url: t.url, prior };
});
add('MN-04', async () => {
  const curWs = await ev(`T.store.ui.workspace`);
  let list = await tabs();
  let t = list.find((x) => x.workspace === curWs && !x.pinned);
  if (!t) {
    const n0 = list.length;
    await ev(`(()=>{ T.actions.newTab(); return true; })()`);
    await waitFor(async () => (await tabs()).length === n0 + 1, 4000, 'tab for group menu');
    t = (await tabs())[n0];
  }
  await sendIpc('set_group', { id: t.id, group: 'Bench' });
  await waitFor(async () => ((await state()).groups || []).some((g) => g.name === 'Bench') && (await tabs()).some((x) => x.id === t.id && x.group === 'Bench'), 4000, 'group Bench');
  await ev(`(()=>{ if (T.store.ui.collapsed.has('Bench')) T.store.toggleCollapsed('Bench'); return true; })()`);
  await waitFor(() => ev(`!!document.querySelector('.tab.stack-head[data-group="Bench"], .stack[data-group="Bench"], .gchip')`), 2500, 'group stack box').catch(() => null);
  const ok = await ev(`(()=>{ const b=document.querySelector('.tab.stack-head[data-group="Bench"]') || document.querySelector('.stack[data-group="Bench"]') || document.querySelector('.stack') || document.querySelector('.gchip'); if(!b) return false; b.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:160,clientY:30,button:2})); return true; })()`);
  if (!ok) throw new Error('group stack element missing');
  await waitFor(() => ev(`T.menus.isOpen()`), 2500, 'group menu');
  return { open: true };
});
add('CF-08', async () => {
  await ev(`(()=>{ T.actions.setShortcut('new-tab', 'Ctrl+Alt+F10'); return true; })()`);
  await waitFor(async () => ((await state()).settings.shortcuts || {})['new-tab'] === 'Ctrl+Alt+F10', 4000, 'shortcut assign');
  const assigned = ((await state()).settings.shortcuts || {})['new-tab'];
  await ev(`(()=>{ T.actions.setShortcut('new-tab', null); return true; })()`);
  await waitFor(async () => !(('new-tab') in ((await state()).settings.shortcuts || {})), 4000, 'shortcut clear');
  return { assigned, cleared: true };
});
add('CF-11', async () => {
  const res = await evJson(`JSON.stringify((()=>{ const text=T.settingsIO.exportText(T.store.settings()); const parsed=T.settingsIO.parse(text); return { len: text.length, count: parsed.count || 0, error: parsed.error || null }; })())`);
  if (res.count < 1) throw new Error('export/import failed: ' + (res.error || 'no keys'));
  return res;
});
add('CF-12', async () => {
  await setSettings({ clearOnClose: { enabled: true, cookies: true, cache: false, history: false, siteData: false, permissions: false } });
  await waitFor(async () => { const c = (await state()).settings.clearOnClose; return c && c.enabled === true; }, 4000, 'clear-on-close on');
  await setSettings({ clearOnClose: { enabled: false, cookies: false, cache: false, history: false, siteData: false, permissions: false } });
  await waitFor(async () => { const c = (await state()).settings.clearOnClose; return c && c.enabled === false; }, 4000, 'clear-on-close off');
  return { toggled: true };
});
add('CF-13', async () => {
  await setSettings({ proxyMode: 'manual', proxyServer: '127.0.0.1:9' });
  await waitFor(async () => { const s = (await state()).settings; return s.proxyMode === 'manual' && s.proxyServer === '127.0.0.1:9'; }, 4000, 'proxy manual');
  await setSettings({ proxyMode: 'system', proxyServer: '' });
  await waitFor(async () => (await state()).settings.proxyMode === 'system', 4000, 'proxy system');
  return { applied: true };
});
add('PG-13', async () => {
  await setSettings({ adblock: 'trackers' });
  const ready = await waitFor(async () => {
    const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`);
    return b && b.mode === 'trackers' && b.ready ? b : null;
  }, 12000, 'blocker trackers ready');
  return { mode: ready.mode, ready: ready.ready };
});
add('PG-11', async () => {
  const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`);
  if (!b || b.mode !== 'trackers' || !b.ready) {
    await setSettings({ adblock: 'trackers' });
    await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().blocker || {})`); return x && x.mode === 'trackers' && x.ready; }, 12000, 'blocker trackers ready for PG-11');
  }
  await sendIpc('new_tab', { url: FI + '/page/ads?probe=block' });
  const t = await waitFor(async () => (await tabs()).find((x) => x.url.includes('/page/ads') && !x.loading && x.title === 'QA Ads'), 12000, 'ads page');
  await sleep(150);
  const reqs = await (await fetch(FI + '/__requests')).json();
  const adReq = reqs.some((r) => String(r).includes('/ad.png'));
  if (adReq) throw new Error('blocked image reached fixture: ' + JSON.stringify(reqs.slice(-5)));
  return { title: t.title, adBlocked: true, requests: reqs.length };
});
add('PG-12', async () => {
  if (!isAuto) {
    const list = await tabs();
    for (const t of list) {
      if (t.engine && t.engine !== 'chromium' && t.engine !== 'internal') {
        const n0 = (await tabs()).length;
        await sendIpc('close', { id: t.id });
        await waitFor(async () => (await tabs()).length < n0, 4000, 'close servo tab before ads').catch(() => null);
      }
    }
  }
  const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`);
  if (!b || b.mode !== 'ads' || !b.ready) {
    await setSettings({ adblock: 'ads' });
    await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().blocker || {})`); return x && x.mode === 'ads' && x.ready; }, 12000, 'blocker ads ready for PG-12');
  }
  await sendIpc('navigate', { text: FI + '/page/ads?probe=cosmetic' });
  await waitTitle('QA Ads');
  const pc = await connectPage('/page/ads?probe=cosmetic', 8000);
  const hidden = await waitFor(async () => {
    const r = await pc.ev(`JSON.stringify({ display: getComputedStyle(document.querySelector('.ad-banner') || document.body).display, styles: Array.from(document.querySelectorAll('style')).filter(s=>(s.textContent||'').includes('ad-banner')).length })`);
    const o = JSON.parse(r);
    return o.display === 'none' ? o : null;
  }, 4000, 'cosmetic rule');
  await setSettings({ adblock: 'off' });
  await waitFor(async () => (await state()).settings.adblock === 'off', 4000, 'adblock off after PG-12').catch(() => null);
  return { display: hidden.display, imgPresent: hidden.imgComplete };
});
add('PG-15', async () => {
  await sendIpc('new_tab', { url: FI + '/perm' });
  const p = await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().permissionPrompt || null)`); return x && x.id != null ? x : null; }, 6000, 'permission prompt');
  await sendIpc('permission_answer', { id: p.id, allow: false, remember: false });
  await waitFor(async () => (await evJson(`JSON.stringify(T.store.get().permissionPrompt || null)`)) === null, 4000, 'permission answered');
  return { kind: p.kind, origin: p.origin };
});
add('PG-24', async () => {
  const probe = '/page/a?probe=menu24';
  await ev(`(()=>{ try{ T.menus.close(); }catch(e){} try{ T.findbar.close(); }catch(e){} return true; })()`);
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('navigate', { text: FI + probe });
  await waitFor(async () => {
    const a = await active();
    return a && a.url === FI + probe && a.title === 'QA Alpha' && !a.loading ? a : null;
  }, 10000, 'PG-24 probe page loaded');
  await sleep(120);
  const n0 = (await tabs()).length;
  const pc = await connectPage(probe, 8000);
  const rect = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const e=document.getElementById('to-b'); if(!e) return null; e.scrollIntoView({block:'center'}); const r=e.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`));
  if (!rect) throw new Error('link missing');
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
  await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rect[0], y: rect[1], button: 'right', buttons: 2, clickCount: 1 });
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rect[0], y: rect[1], button: 'right', buttons: 0, clickCount: 1 });
  await waitFor(() => ev(`T.menus.isOpen()`), 3000, 'page menu for PG-24');
  const clicked = await ev(`(()=>{ const b=Array.from(document.querySelectorAll('.menu .mi')).find(x=>(x.textContent||'').includes('Abrir link em nova aba')); if(!b) return false; b.click(); return true; })()`);
  if (!clicked) throw new Error('menu item Abrir link em nova aba missing');
  const t = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts[ts.length - 1] : null; }, 8000, 'link opened in new tab');
  return { tabs: n0 + 1, url: t.url };
});
add('PG-05', async () => {
  const url = FI + '/heavy';
  const t0 = Date.now();
  await sendIpc('new_tab', { url });
  const t = await waitFor(async () => {
    const ts = await tabs();
    return ts.find((x) => x.url === url && x.title === 'QA Heavy' && !x.loading && !x.hibernated) || null;
  }, 20000, 'heavy page loaded');
  const reqs = await (await fetch(FI + '/__requests')).json();
  return { msUi: Date.now() - t0, engine: t.engine, requests: reqs.filter((r) => String(r).startsWith('/heavy')).length };
});
add('BG-16', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('overlay', { open: true, popups: [[12, 12, 260, 140]] });
  await sleep(120);
  await sendIpc('overlay', { open: false, popups: [] });
  await sleep(60);
  return { overlay: true };
});
add('PG-20', async () => {
  const url = FI + '/page/a?probe=gesture';
  await ensureTab(url, 'QA Alpha', true);
  const pc = await connectPage(url, 8000);
  const n0 = (await tabs()).length;
  const [x, y] = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const r=document.body.getBoundingClientRect(); return [Math.round(r.width/2), Math.round(r.height/2)]; })())`));
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'right', buttons: 2, clickCount: 1 });
  for (let i = 1; i <= 4; i++) await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y: y - i * 40, button: 'right', buttons: 2 });
  await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x, y: y - 160, button: 'right', buttons: 0, clickCount: 1 });
  const t = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts[ts.length - 1] : null; }, 5000, 'gesture up new tab');
  return { tabs: n0 + 1, id: t.id };
});
add('PG-21', async () => {
  const url = FI + '/page/b?probe=keys';
  await ensureTab(url, 'QA Beta', true);
  await sendIpc('navigate', { text: url });
  await waitFor(async () => { const a = await active(); return a && a.url === url && a.title === 'QA Beta' && !a.loading ? a : null; }, 10000, 'page for page shortcut');
  const pc = await connectPage(url, 8000);
  const n0 = (await tabs()).length;
  await pc.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 't', code: 'KeyT', windowsVirtualKeyCode: 84, nativeVirtualKeyCode: 84, modifiers: 2 });
  await pc.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 't', code: 'KeyT', windowsVirtualKeyCode: 84, nativeVirtualKeyCode: 84, modifiers: 2 });
  const t = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts[ts.length - 1] : null; }, 5000, 'Ctrl+T from page focus');
  return { tabs: n0 + 1, id: t.id };
});
add('AB-14', async () => {
  const live = (await tabs()).find((t) => t.active && t.url.startsWith('http') && t.engine && t.engine !== 'internal');
  if (!live) { await ensureTab(FI + '/page/a', 'QA Alpha', true); }
  const t0 = await active();
  const e0 = t0.engine;
  const ok = await clickSel('.eng-badge');
  if (!ok) throw new Error('engine badge missing');
  const t = await waitFor(async () => { const a = await active(); return a && a.engine !== e0 && !a.loading ? a : null; }, 12000, 'badge engine swap');
  return { from: e0, to: t.engine };
});
add('BG-04', async () => {
  const beta = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const field = await ev(`T.store.get().tabs.some((t)=>t.id===${beta.id} && 'suspended' in t)`);
  if (field) {
    const x = await waitFor(async () => { const b = (await tabs()).find((t) => t.id === beta.id); return b && b.suspended === true ? b : null; }, 2000, 'hidden renderer suspended');
    return { hiddenId: beta.id, active: alpha.id, suspended: x.suspended, direct: true };
  }
  // Hook/proxy: TabView still does not expose TrySuspend state (fix/field belongs to the
  // chromium engine batch). Wait the suspend window so RAM/CPU around hide are sampled.
  await sleep(2200);
  const still = (await tabs()).find((t) => t.id === beta.id);
  return { hiddenId: beta.id, active: alpha.id, suspended: null, direct: false, waitedMs: 2200, hiddenAlive: !!still };
});

add('PG-25', async () => {
  if (isAuto) {
    await ensureTab(FI + '/page/a', 'QA Alpha', true);
  }
  let t = await active();
  if (!t || t.engine === 'chromium') {
    const n0 = (await tabs()).length;
    await sendIpc('new_tab', { url: 'godri://start' });
    await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 && ts.some((x) => x.active && x.url === 'godri://start'); }, 5000, 'print probe internal tab');
    t = await active();
  }
  await clearEv('toasts');
  await sendIpc('print');
  const toast = await waitFor(async () => { const a = await evArr('toasts'); return a.length ? String(a[a.length - 1][0]) : null; }, 4000, 'print refusal toast');
  return { engine: t.engine, toast: toast.slice(0, 90) };
});
add('BG-02', async () => {
  const prev = (await state()).settings.hibernateMinutes ?? 0;
  await setSettings({ hibernateMinutes: 1 });
  await waitFor(async () => (await state()).settings.hibernateMinutes === 1, 4000, 'hibernateMinutes 1');
  const beta = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const t0 = Date.now();
  let tab = null;
  try {
    tab = await waitFor(async () => { const b = (await tabs()).find((x) => x.id === beta.id); return b && b.hibernated === true ? b : null; }, 100000, 'idle auto hibernate (hibernateMinutes=1)');
  } finally {
    await setSettings({ hibernateMinutes: prev }).catch(() => {});
  }
  return { id: beta.id, active: alpha.id, hibernatedMs: Date.now() - t0, hibernated: !!(tab && tab.hibernated) };
});
add('TB-27', async () => {
  if (isAuto) throw new Error('TB-27 needs Chromium audio state; auto suite serves Servo');
  const n0 = (await tabs()).length;
  await sendIpc('new_tab', { url: FI + '/audio' });
  const t = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts.find((x) => x.url.includes('/audio')) : null; }, 8000, 'audio tab');
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && !x.loading && x.title === 'QA Audio' ? x : null; }, 12000, 'audio page load');
  let audioState = null;
  try {
    const pc = await connectPage('/audio', 4000);
    const rect = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const b=document.getElementById('play'); const r=b.getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2]; })())`));
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: rect[0], y: rect[1] });
    await pc.send('Input.dispatchMouseEvent', { type: 'mousePressed', x: rect[0], y: rect[1], button: 'left', buttons: 1, clickCount: 1 });
    await pc.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: rect[0], y: rect[1], button: 'left', buttons: 0, clickCount: 1 });
    await sleep(250);
    audioState = JSON.parse(await pc.ev(`JSON.stringify((()=>{ const a=document.getElementById('a'); return { paused:a.paused, t:Math.round(a.currentTime*100)/100, ready:a.readyState, err:a.error?a.error.code:null }; })())`));
  } catch {}
  let audible;
  try {
    audible = await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.audible ? x : null; }, 10000, 'tab audible');
  } catch (e) {
    throw new Error('tab audible timeout; page=' + JSON.stringify(audioState));
  }
  await clearEv('toasts');
  await sendIpc('mute', { id: t.id, muted: true });
  const muted = await waitFor(async () => { const x = (await tabs()).find((y) => y.id === t.id); return x && x.muted === true ? x : null; }, 6000, 'tab muted');
  const after = (await tabs()).find((y) => y.id === t.id);
  await sendIpc('close', { id: t.id });
  try { await waitFor(async () => !(await tabs()).some((y) => y.id === t.id), 4000, 'close audio tab'); } catch {}
  return { audible: audible.audible, muted: muted.muted, stillAudible: !!(after && after.audible), toasts: (await evArr('toasts')).length };
});
// ---------- Section 1: close app ----------
add('ST-13', async () => {
  await sendIpc('window_close');
  return { closing: true };
});

// Servo-specific mini catalog (enginePolicy auto; local fixture routes go to Servo).
const S = {};
S['PG-04'] = async () => {
  await sendIpc('navigate', { text: FI + '/page/a' });
  const t = await waitTitle('QA Alpha');
  return { engine: t.engine, url: t.url };
};
S['PG-18'] = async () => {
  await clearEv('toasts');
  await sendIpc('reader');
  await sleep(120);
  return { reader: !!(await active()).reader, toasts: (await evArr('toasts')).length };
};
S['PG-19'] = async () => {
  await clearEv('find');
  await sendIpc('find', { text: 'PLAYTESTNEEDLE' });
  const hit = await waitFor(async () => { const a = await evArr('find'); return a.find((r) => r[0] && typeof r[0].n === 'number' && r[0].n > 0) || null; }, 5000, 'servo find');
  return { n: hit[0].n };
};
S['PG-06'] = async () => {
  const before = await active();
  await sendIpc('navigate', { text: FI + '/dl' });
  const st = await waitFor(async () => { const s = await state(); const d = s.downloads.find((x) => x.file && x.file.toLowerCase().endsWith('qa-download.txt')); return d && d.state === 'done' ? d : null; }, 15000, 'servo dl fallback');
  return { state: st.state, engineAfter: (await active()).engine, sameTab: (await active()).id === before.id };
};
S['ST-13'] = A['ST-13'];

// Close-with-clear suite (runs alone; the action closes the app).
const C = {};
C['ST-14'] = async () => {
  await setSettings({ clearOnClose: { enabled: true, cookies: false, cache: false, history: true, siteData: false, permissions: true } });
  await waitFor(async () => { const c = (await state()).settings.clearOnClose; return c && c.enabled === true && c.history === true && c.permissions === true; }, 4000, 'clearOnClose on');
  fs.mkdirSync(godriDir, { recursive: true });
  fs.writeFileSync(path.join(godriDir, 'history.json'), JSON.stringify([{ url: 'http://127.0.0.1/page/a', title: 'bench', time: 1700000000, typed_count: 0 }]));
  fs.writeFileSync(path.join(godriDir, 'permissions.json'), JSON.stringify({}));
  await sleep(60);
  await sendIpc('window_close');
  return { closing: true, seeded: ['history.json', 'permissions.json'] };
};

const CATALOG = suite === 'servo' ? S : suite === 'close' ? C : A;
let ORDER;
const AUTO_SKIP = new Set(['PG-03', 'PG-04', 'TB-20', 'TB-11', 'TB-24', 'TB-25', 'PG-10', 'PG-22', 'PG-07', 'PG-35', 'PG-31', 'PG-26', 'PG-28', 'PG-30', 'PG-12', 'PG-15', 'PG-24', 'AB-14', 'BG-04', 'TB-27']);
if (onlyArg) {
  ORDER = onlyArg.split(',').map((s) => s.trim()).filter((id) => CATALOG[id]);
} else if (suite === 'servo') {
  ORDER = Object.keys(S);
} else if (suite === 'close') {
  ORDER = Object.keys(C);
} else {
  ORDER = [];
  for (const id of Object.keys(A)) {
    if (id.startsWith('_')) continue;
    if (id === 'PG-04') continue;
    if (id === 'BG-02') continue; // ~60 s idle wait; run explicitly with -Only BG-02
    if (isAuto && AUTO_SKIP.has(id)) continue;
    if (id === 'PG-07' && !isAuto) ORDER.push('_prep_tall');
    if (id === 'PG-10' && !isAuto) ORDER.push('_prep_hover');
    if (id === 'PG-22' && !isAuto) ORDER.push('_prep_menu');
    if (id === 'PG-35' && !isAuto) ORDER.push('_prep_popup');
    if (id === 'AB-07') ORDER.push('_prep_back');
    if (id === 'PN-01') ORDER.push('_prep_panel_closed');
    if (id === 'TB-07') ORDER.push('_prep_web');
    if (id === 'TB-11') ORDER.push('_prep_two_pages');
    if (id === 'TB-24') ORDER.push('_prep_tile');
    ORDER.push(id);
  }
  if (!isAuto && suite !== 'servo') {
    const i = ORDER.indexOf('PG-12');
    const j = ORDER.indexOf('TB-20');
    if (i >= 0 && j >= 0 && i > j) { ORDER.splice(i, 1); ORDER.splice(j, 0, 'PG-12'); }
  }
}
let current = { done: true, result: null };
let generation = 0;

async function runAction(id) {
  const fn = CATALOG[id];
  if (!fn) return { id, ok: false, ms: 0, error: 'unknown action' };
  const t0 = performance.now();
  try {
    const detail = await fn();
    return { id, ok: true, ms: round(performance.now() - t0), detail: detail ?? null };
  } catch (e) {
    return { id, ok: false, ms: round(performance.now() - t0), error: String(e && e.message || e).slice(0, 500) };
  }
}

function body(req) {
  return new Promise((resolve) => { let b = ''; req.on('data', (c) => { b += c; }); req.on('end', () => { try { resolve(JSON.parse(b || '{}')); } catch { resolve({}); } }); });
}

const server = http.createServer(async (req, res) => {
  const sendJson = (code, obj) => { res.writeHead(code, { 'content-type': 'application/json' }); res.end(JSON.stringify(obj)); };
  try {
    if (req.url === '/health') { const ready = !!ev; const tab = ready ? await active().catch(() => null) : null; return sendJson(200, { ok: true, ready, suite, tab: tab?.title || null }); }
    if (req.url === '/actions') return sendJson(200, { ids: ORDER });
    if (req.url === '/console') return sendJson(200, { errors: cdp ? cdp.consoleErrors.slice(0, 20) : [] });
    if (req.url === '/cleanup' && req.method === 'POST') {
      if (ev) await ev(`(()=>{ try{ T.menus.close(); }catch(e){} try{ T.palette.close(); }catch(e){} try{ T.dialog.cancelCurrent(); }catch(e){} try{ T.themeEditor.close(); }catch(e){} try{ T.capture.close(); }catch(e){} try{ T.findbar.close(); }catch(e){} return true; })()`).catch(() => {});
      return sendJson(200, { ok: true });
    }
    if (req.url === '/begin' && req.method === 'POST') {
      const { id } = await body(req);
      if (!ev) return sendJson(503, { error: 'not ready' });
      if (!current.done) return sendJson(409, { error: 'busy' });
      const gen = ++generation;
      current = { done: false, id, started: Date.now(), result: null };
      runAction(id).then((result) => { if (gen === generation) current = { done: true, id, result }; }).catch((e) => { if (gen === generation) current = { done: true, id, result: { id, ok: false, ms: 0, error: String(e) } }; });
      return sendJson(200, { started: true });
    }
    if (req.url === '/reset' && req.method === 'POST') { generation++; current = { done: true, id: null, result: null }; return sendJson(200, { ok: true }); }
    if (req.url === '/status') return sendJson(200, { done: current.done, id: current.id || null, result: current.result });
    if (req.url === '/shutdown') { sendJson(200, { ok: true }); setTimeout(() => process.exit(0), 50); return; }
    sendJson(404, { error: 'not found' });
  } catch (e) {
    sendJson(500, { error: String(e && e.message || e) });
  }
});

try {
  const ui = await findUiTarget();
  cdp = await connect(ui.webSocketDebuggerUrl);
  ev = cdp.ev; evJson = cdp.evJson; send = cdp.send;
  await send('Runtime.enable'); await send('Log.enable');
  await waitFor(async () => await ev(`!!(window.T && T.store && T.ipc && !T.ipc.isMock && window.godri && T.store.get && T.store.get().tabs) && Array.isArray(T.store.get().tabs) && T.store.get().tabs.length > 0`), 45000, 'UI ready', 100);
  await installHooks();
  server.listen(ctlPort, '127.0.0.1', () => console.log('action-suite ready suite=' + suite + ' devPort=' + devPort + ' ctlPort=' + ctlPort));
} catch (e) {
  console.error('action-suite fatal: ' + (e && e.stack || e));
  server.listen(ctlPort, '127.0.0.1', () => console.log('action-suite failed'));
  setTimeout(() => process.exit(1), 500);
}

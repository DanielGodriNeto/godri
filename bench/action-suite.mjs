// Persistent CDP action driver for bench/measure-actions.ps1.
// Connects to a running Godri WebView2 UI (--webview-ui + GODRI_DEVTOOLS_PORT),
// executes one inventory action at a time on HTTP request, and reports the
// in-page/action wall time plus a compact verification detail. External CPU
// cycles, private RAM, disk and GPU are sampled by the PowerShell orchestrator.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const [devPortArg, ctlPortArg, fixturePortArg, dlDirArg, godriDirArg, userProfileArg, suiteArg, onlyArg, exeArg, desktopArg, rootPidArg, capDirArg, pickDirArg, revealLogArg, appDataArg] = process.argv.slice(2);
const devPort = Number(devPortArg);
const ctlPort = Number(ctlPortArg);
const fixturePort = Number(fixturePortArg);
const dlDir = dlDirArg;
const godriDir = godriDirArg;
const userProfile = userProfileArg;
const exePath = exeArg || '';
const desktopName = desktopArg || '';
const rootPid = Number(rootPidArg || 0);
const capturesDir = capDirArg || '';
const pickedDir = pickDirArg || '';
const revealLog = revealLogArg || '';
const appDataDir = appDataArg || path.dirname(godriDir);
const HERE = path.dirname(fileURLToPath(import.meta.url));
const NATIVE_SCRIPT = path.join(HERE, 'native-op.ps1');
function nativeOp(op, ...rest) {
  try {
    const out = execFileSync('pwsh', ['-NoProfile', '-File', NATIVE_SCRIPT, op, desktopName, String(rootPid), ...rest.map((v) => String(v))], { encoding: 'utf8', timeout: 20000, windowsHide: true });
    const lines = String(out).trim().split(/\r?\n/).filter(Boolean);
    return JSON.parse(lines[lines.length - 1] || '{}');
  } catch (e) {
    return { ok: false, error: String(e && e.message || e).slice(0, 300) };
  }
}
function mainWin() {
  const info = nativeOp('info');
  if (!info.ok) return { error: info.error || 'info failed' };
  const all = info.windows || [];
  let ws = all.filter((w) => w.title === 'Godri' || w.class === 'Window Class');
  if (!ws.length) ws = all.filter((w) => w.visible && w.rect[2] > 300 && w.rect[3] > 200);
  ws = ws.sort((a, b) => b.rect[2] * b.rect[3] - a.rect[2] * a.rect[3]);
  const w = ws[0];
  return w ? { x: w.rect[0], y: w.rect[1], w: w.rect[2], h: w.rect[3], iconic: w.iconic, hwnd: w.hwnd } : { error: 'no main window' };
}
const pngOk = (f) => { try { const b = fs.readFileSync(f); return b.length > 8 && b[0] === 0x89 && b[1] === 0x50 && b[2] === 0x4e && b[3] === 0x47; } catch { return false; } };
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
const state = () => evJson(`JSON.stringify((()=>{const s=T.store.get(); return {tabs:s.tabs, history:s.history, bookmarks:s.bookmarks, downloads:s.downloads, notes:s.notes, reading:s.reading, sessions:s.sessions, groups:s.groups, workspaces:s.workspaces, closedCount:s.closedCount, tileLayouts:s.tileLayouts, webPanels:s.webPanels, settings:s.settings, memory:s.memory, ai:s.ai, obscura:s.obscura, agent:s.agent, permissions:s.permissions, permissionPrompt:s.permissionPrompt, blocker:s.blocker};})())`);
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
    window.__ev={toasts:[],find:[],aiTest:[],assistant:[],translate:[],capture:[],obscura:[],feeds:[],suggest:[],reader:[],thumbs:[],pageMenu:[],pageMenuProbe:[],windowState:[],omnibox:[],extensions:[],pip:[],pwa:[],defaultBrowser:[],nl:[],mcp:[]};
    const map={onToast:'toasts',onFind:'find',onAiTest:'aiTest',onAssistant:'assistant',onTranslate:'translate',onCapture:'capture',onObscura:'obscura',onFeeds:'feeds',onSuggest:'suggest',onReader:'reader',onThumb:'thumbs',onPageMenu:'pageMenu',onPageMenuProbe:'pageMenuProbe',onWindowState:'windowState',onOmnibox:'omnibox',onExtensions:'extensions',onPictureInPicture:'pip',onPwa:'pwa',onDefaultBrowser:'defaultBrowser',onNlCommand:'nl',onMcpTest:'mcp'};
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
// ---------- Lote 9 measurement hooks ----------
async function contentCenterNative() {
  const c = await evJson(`JSON.stringify((()=>{const r=document.getElementById('content').getBoundingClientRect(); return [r.x+r.width/2, r.y+r.height/2];})())`);
  const w = mainWin();
  if (w.error) throw new Error('main window not found: ' + JSON.stringify(w));
  return [Math.round(w.x + c[0]), Math.round(w.y + c[1])];
}
function agentCli(args, timeout = 15000) {
  return new Promise((resolve) => {
    const env = Object.assign({}, process.env, { APPDATA: appDataDir });
    const t0 = Date.now();
    const p = spawn(exePath, ['agent', ...args], { env, windowsHide: true });
    let out = '';
    const timer = setTimeout(() => { try { p.kill(); } catch {} }, timeout);
    p.stdout.on('data', (d) => { out += d; });
    p.stderr.on('data', (d) => { out += d; });
    p.on('close', (code) => {
      clearTimeout(timer);
      const line = out.trim().split(/\r?\n/).filter(Boolean).pop() || '';
      let json = null; try { json = JSON.parse(line); } catch {}
      resolve({ ms: Date.now() - t0, ok: !!(json && json.ok), json, raw: line.slice(0, 400), code });
    });
    p.on('error', (e) => { clearTimeout(timer); resolve({ ms: Date.now() - t0, ok: false, error: String(e), code: -1 }); });
  });
}
async function runAgent(args, clicks = [], timeout = 15000) {
  const pending = agentCli(args, timeout);
  let done = false; pending.then(() => { done = true; });
  const end = Date.now() + timeout;
  let clicked = 0;
  while (!done && Date.now() < end) {
    if (clicked < clicks.length) {
      const r = nativeOp('click_dialog', String(clicks[clicked]), '220');
      if (r && r.found) { clicked++; await sleep(80); continue; }
    }
    await sleep(90);
  }
  const res = await pending;
  res.dialogsClicked = clicked;
  return res;
}
add('_prep_agent', async () => {
  await setSettings({ agentMode: true });
  await waitFor(async () => { const s = await state(); return s.settings.agentMode === true && s.agent && s.agent.enabled === true; }, 5000, 'agent enabled');
  return { enabled: true };
});
add('ST-12', async () => {
  const tok = String(Date.now());
  const n0 = (await tabs()).length;
  const t0 = Date.now();
  await sendIpc('new_tab', { url: FI + '/page/b?st12=' + tok });
  await waitFor(async () => (await tabs()).length === n0 + 1, 6000, 'new tab for session save');
  const stateMs = Date.now() - t0;
  const file = path.join(godriDir, 'session.json');
  const fileMs = await waitFor(() => { try { return fs.readFileSync(file, 'utf8').includes('st12=' + tok) ? Date.now() - t0 : null; } catch { return null; } }, 5000, 'session.json written');
  const l0 = Date.now();
  const cur = await active();
  await sendIpc('select', { id: cur.id });
  await waitFor(async () => (await active()).id === cur.id, 2000, 'post-save select');
  const loopMs = Date.now() - l0;
  return { stateMs, sessionFileMs: fileMs, loopMs, bytes: fs.statSync(file).size, background: true };
});
add('BG-07', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const tok = String(Date.now());
  const t0 = Date.now();
  await sendIpc('navigate', { text: FI + '/page/c?bg07=' + tok });
  await waitTitle('QA Gamma');
  const stateMs = Date.now() - t0;
  const hfile = path.join(godriDir, 'history.json');
  const sfile = path.join(godriDir, 'session.json');
  const pollFile = (file, needle, timeout = 3000) => new Promise((resolve) => {
    const end = Date.now() + timeout;
    const tick = () => {
      try { if (fs.readFileSync(file, 'utf8').includes(needle)) return resolve(Date.now() - t0); } catch {}
      if (Date.now() > end) return resolve(null);
      setTimeout(tick, 25);
    };
    tick();
  });
  const [histMs, sessMs] = await Promise.all([pollFile(hfile, 'bg07=' + tok), pollFile(sfile, 'bg07=' + tok)]);
  const l0 = Date.now();
  await sendIpc('reload');
  await sleep(30);
  const loopMs = Date.now() - l0;
  return { stateMs, historyWriteMs: histMs, sessionWriteMs: sessMs, loopMs, historyPresent: fs.existsSync(hfile), sessionPresent: fs.existsSync(sfile) };
});
add('BG-05', async () => {
  const beta = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sleep(150);
  const mem0 = await evJson(`JSON.stringify(T.store.get().memory || {})`);
  await sendIpc('free_memory');
  await sleep(300);
  const mem1 = await evJson(`JSON.stringify(T.store.get().memory || {})`);
  const after = (await tabs()).find((t) => t.id === beta.id);
  return { hiddenId: beta.id, active: alpha.id, hibernated: !!(after && after.hibernated), memoryBefore: mem0, memoryAfter: mem1 };
});
add('BG-03', async () => {
  const beta = await ensureTab(FI + '/page/b', 'QA Beta', false);
  const alpha = await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const prev = (await state()).settings.memoryCeilingMb;
  await setSettings({ memoryCeilingMb: 60 });
  await waitFor(async () => (await state()).settings.memoryCeilingMb === 60, 4000, 'ceiling set');
  const t0 = Date.now();
  let tab = null;
  try {
    tab = await waitFor(async () => { const b = (await tabs()).find((x) => x.id === beta.id); return b && b.hibernated ? b : null; }, 45000, 'memory ceiling hibernate');
  } finally {
    await setSettings({ memoryCeilingMb: prev ?? 2048 }).catch(() => {});
  }
  return { ceilingMb: 60, hiddenId: beta.id, activeId: alpha.id, hibernatedMs: Date.now() - t0, hibernated: !!(tab && tab.hibernated) };
});
add('TB-14', async () => {
  const urls = [
    ['/topic/dev1', 'github gitlab stackoverflow rust docs crates npm python api'],
    ['/topic/dev2', 'github rust docs crates npm python api code developer'],
    ['/topic/news1', 'g1 uol folha estadao news bbc cnn noticia noticias jornal reuters globo'],
    ['/topic/news2', 'g1 uol folha noticia noticias jornal reportagem politica economia'],
  ];
  for (const [p] of urls) await sendIpc('new_tab', { url: FI + p });
  await waitFor(async () => { const ts = await tabs(); return urls.every(([p, t]) => ts.some((x) => x.url === FI + p && x.title === t && !x.loading)); }, 20000, 'topic tabs loaded');
  await waitFor(async () => { const ts = await tabs(); return ts.filter((x) => x.groupSuggested).length >= 4; }, 5000, 'group suggestions');
  const ts = await tabs();
  const devTabs = ts.filter((x) => x.url.includes('/topic/dev') && x.groupSuggested);
  const newsTabs = ts.filter((x) => x.url.includes('/topic/news') && x.groupSuggested);
  if (!devTabs.length || !newsTabs.length) throw new Error('suggestions missing: ' + JSON.stringify(ts.map((t) => [t.url, t.group, t.groupSuggested])));
  const devGroup = devTabs[0].group, newsGroup = newsTabs[0].group;
  const clickNote = async (allOf) => {
    const res = await evJson(`JSON.stringify((()=>{ const btn=document.querySelector('.grp-note'); if(!btn) return {ok:false,err:'grp-note missing'}; btn.click(); const wants=${JSON.stringify(allOf)}; const els=Array.from(document.querySelectorAll('.menu .mi')); const labels=els.map(x=>(x.textContent||'').trim()); let idx=-1; labels.forEach((t,i)=>{ if(idx<0 && wants.every(w=>t.indexOf(w)>=0)) idx=i; }); if(idx<0) return {ok:false,labels}; els[idx].click(); return {ok:true,labels,clicked:labels[idx]}; })())`);
    if (!res.ok) throw new Error('menu item missing: ' + JSON.stringify(allOf) + ' labels=' + JSON.stringify(res.labels) + ' err=' + (res.err || ''));
    return res;
  };
  const note1 = await clickNote(['Agrupar em', devGroup]);
  const labels1 = note1.labels;
  await waitFor(async () => { const now = await tabs(); return devTabs.every((d) => { const x = now.find((y) => y.id === d.id); return x && x.group === devGroup && x.groupSuggested === false; }); }, 5000, 'accept group suggestion');
  await sleep(150);
  const note2 = await evJson(`JSON.stringify((()=>{ const btn=document.querySelector('.grp-note'); if(!btn) return {ok:false,err:'grp-note missing'}; btn.click(); const els=Array.from(document.querySelectorAll('.menu .mi')); const labels=els.map(x=>(x.textContent||'').trim()); let idx=labels.findIndex(t=>t.toLowerCase().indexOf('nao')>=0); if(idx<0 && labels.length>=2 && labels[0].indexOf('Agrupar')>=0) idx=1; if(idx<0) return {ok:false,labels}; els[idx].click(); return {ok:true,labels,clicked:labels[idx]}; })())`);
  if (!note2.ok) throw new Error('deny menu item missing: ' + JSON.stringify(note2));
  const labels2 = note2.labels;
  await waitFor(async () => { const now = await tabs(); return newsTabs.every((d) => { const x = now.find((y) => y.id === d.id); return x && !x.group && x.groupSuggested === false; }); }, 5000, 'decline group suggestion');
  return { devGroup, newsGroup, accepted: devTabs.length, declined: newsTabs.length, labels1, labels2 };
});
add('AB-03', async () => {
  await setSettings({ searchSuggest: true, searchEngine: 'duckduckgo' });
  await waitFor(async () => { const s = (await state()).settings; return s.searchSuggest === true && s.searchEngine === 'duckduckgo'; }, 4000, 'suggest settings');
  await clearEv('suggest');
  const seq = 7703;
  await sendIpc('suggest_query', { text: 'rust', seq });
  const hit = await waitFor(async () => { const a = await evArr('suggest'); const m = a.find((x) => x[0] === seq && Array.isArray(x[1]) && x[1].includes('rust alpha')); return m || null; }, 6000, 'external suggestions');
  await setSettings({ searchSuggest: false }).catch(() => {});
  return { phrases: hit[1], seq: hit[0], trigger: 'suggest_query ipc (same command the address bar sends)' };
});
add('PG-17', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('new_tab', { url: FI + '/perm?p=1' });
  let p = await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().permissionPrompt || null)`); return x && x.id != null ? x : null; }, 6000, 'perm prompt 1');
  await sendIpc('permission_answer', { id: p.id, allow: true, remember: true });
  await waitFor(async () => (await evJson(`JSON.stringify(T.store.get().permissionPrompt || null)`)) === null, 4000, 'perm answered 1');
  let perms = await evJson(`JSON.stringify(T.store.get().permissions || [])`);
  if (!perms.length) throw new Error('permission not remembered');
  const origin = perms[0].origin, kind = perms[0].kind;
  await sendIpc('permission_revoke', { origin, kind });
  await waitFor(async () => (await evJson(`JSON.stringify(T.store.get().permissions || [])`)).length === 0, 4000, 'permission revoked');
  await sendIpc('new_tab', { url: FI + '/perm?p=2' });
  p = await waitFor(async () => { const x = await evJson(`JSON.stringify(T.store.get().permissionPrompt || null)`); return x && x.id != null ? x : null; }, 6000, 'perm prompt 2');
  await sendIpc('permission_answer', { id: p.id, allow: true, remember: true });
  await waitFor(async () => (await evJson(`JSON.stringify(T.store.get().permissions || [])`)).length > 0, 4000, 'perm remembered 2');
  await sendIpc('permission_revoke_all');
  await waitFor(async () => (await evJson(`JSON.stringify(T.store.get().permissions || [])`)).length === 0, 4000, 'permissions revoked all');
  return { origin, kind, revoked: true, revokedAll: true };
});
add('PG-16', async () => {
  const prev = (await state()).settings;
  await setSettings({ httpsOnly: true, proxyMode: 'manual', proxyServer: '127.0.0.1:' + fixturePort });
  await waitFor(async () => { const s = (await state()).settings; return s.httpsOnly === true && s.proxyMode === 'manual'; }, 4000, 'httpsOnly on');
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await clearEv('toasts');
  await sendIpc('navigate', { text: 'http://example.com/httpsprobe' });
  const hit = await waitFor(async () => { const toasts = await evArr('toasts'); const t = toasts.map((x) => String(x[0])).find((x) => x.includes('Aberto com HTTPS')); if (!t) return null; const a = await active(); return { toast: t, url: a && a.url, engine: a && a.engine }; }, 6000, 'https upgrade toast');
  await setSettings({ httpsOnly: prev.httpsOnly || false, proxyMode: prev.proxyMode || 'manual', proxyServer: prev.proxyServer || ('127.0.0.1:' + fixturePort) }).catch(() => {});
  return { ...hit, bounce: 'not-reproducible-locally (needs https->http redirect)' };
});
add('PG-23', async () => {
  const url = FI + '/page/link';
  await ensureTab(url, 'QA Link', true);
  await sleep(250);
  await clearEv('pageMenu');
  const [x, y] = await contentCenterNative();
  const r = nativeOp('rightclick', x, y);
  if (!r.ok) throw new Error('native rightclick failed: ' + JSON.stringify(r));
  const menu = await waitFor(async () => { const a = await evArr('pageMenu'); return a.length ? a[0][0] : null; }, 5000, 'servo page menu');
  const labels = (menu.items || []).map((i) => i.label || '---');
  await ev(`(()=>{ try{ T.menus.close(); }catch(e){} return true; })()`).catch(() => {});
  await sendIpc('page_menu_close');
  return { items: labels, count: labels.length, x, y, engine: (await active()).engine };
});
add('PG-24', async () => {
  const url = FI + '/page/link';
  await ensureTab(url, 'QA Link', true);
  await sleep(250);
  await clearEv('pageMenu');
  // Keep the UI menu closed: focusing it hides Servo's embedder menu and clears the pending
  // choices; the action picks the entry directly through page_menu_pick.
  await ev(`(()=>{ window.__origPageMenu = window.godri.onPageMenu; window.godri.onPageMenu = (m) => { window.__ev.pageMenu.push([m]); }; return true; })()`);
  const n0 = (await tabs()).length;
  const [x, y] = await contentCenterNative();
  const r = nativeOp('rightclick', x, y);
  if (!r.ok) throw new Error('native rightclick failed: ' + JSON.stringify(r));
  const menu = await waitFor(async () => { const a = await evArr('pageMenu'); return a.length ? a[0][0] : null; }, 5000, 'menu for PG-24');
  const items = menu.items || [];
  const idx = items.findIndex((it) => (it.label || '').includes('Abrir link em nova aba'));
  if (idx < 0) throw new Error('menu missing open-link entry: ' + JSON.stringify(items.map((i) => i.label)));
  await sendIpc('page_menu_pick', { index: idx });
  let t;
  try {
    t = await waitFor(async () => { const ts = await tabs(); return ts.length >= n0 + 1 && ts.some((x) => x.url.includes('/page/b')) ? ts[ts.length - 1] : null; }, 6000, 'link opened new tab');
  } catch (e) {
    const now = await tabs();
    throw new Error('PG-24 pick failed: index=' + idx + ' n0=' + n0 + ' tabs=' + JSON.stringify(now.map((x) => [x.id, x.url, x.active])));
  }
  await ev(`(()=>{ if(window.__origPageMenu){ window.godri.onPageMenu = window.__origPageMenu; } return true; })()`).catch(() => {});
  return { index: idx, tabs: (await tabs()).length, url: t.url, mode: 'page_menu_pick', items: items.length };
});
add('PG-21', async () => {
  const url = FI + '/page/link';
  await ensureTab(url, 'QA Link', true);
  await sleep(250);
  const n0 = (await tabs()).length;
  const [x, y] = await contentCenterNative();
  const click = nativeOp('mouse', x, y, 'left');
  if (!click.ok) throw new Error('native click failed: ' + JSON.stringify(click));
  await sleep(200);
  let k = nativeOp('key_at', 'ctrl+t', x, y);
  if (!k.ok) k = nativeOp('key', 'ctrl+t');
  if (!k.ok) throw new Error('native key failed: ' + JSON.stringify(k));
  const t = await waitFor(async () => { const ts = await tabs(); return ts.length === n0 + 1 ? ts[ts.length - 1] : null; }, 5000, 'Ctrl+T from page focus');
  return { tabs: n0 + 1, id: t.id, x, y };
});
add('WI-01', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const w0 = mainWin();
  if (w0.error) throw new Error('main window: ' + JSON.stringify(w0));
  const pt = await evJson(`JSON.stringify((()=>{ const bar=document.getElementById('tabbar'); if(!bar) return null; const b=bar.getBoundingClientRect(); for(let x=b.x+b.width*0.12; x<b.x+b.width*0.82; x+=8){ const el=document.elementFromPoint(x, b.y+b.height/2); if(!el) continue; if(el.closest('.tab,.winbtn,button,[role=tab],.gchip')) continue; const id=el.id||''; const cls=String(el.className||''); if(id==='tabbar' || cls.includes('tabs-spacer') || cls.includes('tabs-scroll') || cls.includes('tabs-wrap')) return [Math.round(x), Math.round(b.y+b.height/2)]; } return null; })())`);
  if (!pt) throw new Error('no empty drag point on tabbar');
  await ev(`(()=>{ window.__pd=0; if(!window.__pdBound){ window.__pdBound=true; document.addEventListener('pointerdown',()=>{window.__pd++;},true); } return true; })()`);
  const x = w0.x + pt[0], y = w0.y + pt[1];
  const r = nativeOp('drag', x, y, x + 120, y + 70, '120', '14');
  await sleep(300);
  const w1 = mainWin();
  const pd = await ev(`window.__pd||0`);
  if (!r.ok) throw new Error('native drag failed: ' + JSON.stringify(r));
  if (w1.error) throw new Error('main window after drag: ' + JSON.stringify(w1));
  const moved = Math.abs(w1.x - w0.x) + Math.abs(w1.y - w0.y);
  if (moved < 20) throw new Error(`window did not move: before=${JSON.stringify(w0)} after=${JSON.stringify(w1)} pointerdowns=${pd} dragPoint=${JSON.stringify([x, y])}`);
  return { before: [w0.x, w0.y, w0.w, w0.h], after: [w1.x, w1.y, w1.w, w1.h], moved, dragPoint: [x, y], pointerdowns: pd };
});
add('WI-03', async () => {
  await sendIpc('window_minimize');
  await sleep(250);
  const mid = mainWin();
  if (mid.error) throw new Error('main window: ' + JSON.stringify(mid));
  if (!mid.iconic) throw new Error('window_minimize did not make window iconic: ' + JSON.stringify(mid));
  const r = nativeOp('restore');
  await sleep(200);
  const end = mainWin();
  if (!r.ok) throw new Error('native restore failed: ' + JSON.stringify(r));
  return { iconicAfterMinimize: mid.iconic, iconicAfterRestore: end.iconic, hwnd: mid.hwnd };
});
add('WI-05', async () => {
  const w0 = mainWin();
  if (w0.error) throw new Error('main window: ' + JSON.stringify(w0));
  await ev(`(()=>{ window.__pd=0; if(!window.__pdBound){ window.__pdBound=true; document.addEventListener('pointerdown',()=>{window.__pd++;},true); } return true; })()`);
  const x = w0.x + w0.w - 3, y = w0.y + w0.h - 3;
  const r = nativeOp('drag', x, y, x + 110, y + 70, '120', '14');
  await sleep(300);
  const w1 = mainWin();
  const pd = await ev(`window.__pd||0`);
  if (!r.ok) throw new Error('native drag failed: ' + JSON.stringify(r));
  if (w1.error) throw new Error('main window after resize: ' + JSON.stringify(w1));
  const dw = w1.w - w0.w, dh = w1.h - w0.h;
  if (Math.abs(dw) + Math.abs(dh) < 20) throw new Error(`window did not resize: before=${JSON.stringify(w0)} after=${JSON.stringify(w1)} pointerdowns=${pd}`);
  return { before: [w0.w, w0.h], after: [w1.w, w1.h], dw, dh, pointerdowns: pd };
});
add('PG-08', async () => {
  await ensureTab(FI + '/tall', 'QA Tall', true);
  await sleep(300);
  const snap = async () => {
    const before = new Set(await filesIn(capturesDir, '.png'));
    await sendIpc('capture', { area: false });
    const got = await waitFor(async () => { const now = await filesIn(capturesDir, '.png'); const f = now.find((x) => !before.has(x)); return f && pngOk(path.join(capturesDir, f)) ? f : null; }, 8000, 'frame capture');
    return fs.readFileSync(path.join(capturesDir, got));
  };
  const p0 = await snap();
  const [x, y] = await contentCenterNative();
  const w = nativeOp('wheel', x, y);
  if (!w.ok) throw new Error('native wheel failed: ' + JSON.stringify(w));
  await sleep(450);
  const p1 = await snap();
  if (p0.equals(p1)) throw new Error('page pixels unchanged after wheel');
  const a = await active();
  return { scrolledPixelsChanged: true, beforeBytes: p0.length, afterBytes: p1.length, engine: a.engine, url: a.url, note: 'pixel diff via two captures; wall includes capture cost' };
});
add('PG-27', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  const before = new Set(await filesIn(capturesDir, '.png'));
  await sendIpc('capture', { area: false });
  const got = await waitFor(async () => { const now = await filesIn(capturesDir, '.png'); const f = now.find((x) => !before.has(x)); return f && pngOk(path.join(capturesDir, f)) ? f : null; }, 8000, 'visible capture png');
  return { file: got, bytes: fs.statSync(path.join(capturesDir, got)).size, png: true, engine: (await active()).engine };
});
add('PG-29', async () => {
  await ensureTab(FI + '/tall', 'QA Tall', true);
  const before = new Set(await filesIn(capturesDir, '.png'));
  await sendIpc('capture', { full: true });
  const got = await waitFor(async () => { const now = await filesIn(capturesDir, '.png'); const f = now.find((x) => !before.has(x)); return f && pngOk(path.join(capturesDir, f)) ? f : null; }, 10000, 'full page capture png');
  return { file: got, bytes: fs.statSync(path.join(capturesDir, got)).size, png: true, engine: (await active()).engine };
});
add('PG-30', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await clearEv('capture');
  await clearEv('toasts');
  await sendIpc('capture', { copy: true });
  const call = await waitFor(async () => { const a = await evArr('capture'); return a.length ? a[0] : null; }, 8000, 'capture copy event');
  const url = String(call[0] || '');
  const isPng = url.startsWith('data:image/png;base64,') && url.length > 100;
  if (call[1] !== 'copy' || !isPng) throw new Error('copy delivery invalid: mode=' + call[1] + ' urlLen=' + url.length);
  let toast = null;
  try { toast = await waitFor(async () => { const a = await evArr('toasts'); const t = a.map((x) => String(x[0])).find((x) => x.includes('Captura copiada') || x.includes('copiar')); return t || null; }, 1800, 'capture copy toast'); } catch {}
  return { mode: call[1], pngDataUrl: true, pngBase64Bytes: Math.round((url.length - 'data:image/png;base64,'.length) * 0.75), toast: toast, clipboardConfirmed: !!(toast && toast.includes('Captura copiada')), note: 'navigator.clipboard.write never settled on the hidden desktop; core delivery of PNG data URL verified' };
});
add('PG-32', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  await sendIpc('new_tab', { url: FI + '/dl.exe?deny=' + Date.now() });
  const r1 = nativeOp('click_dialog', '7', '10000');
  if (!r1.found) throw new Error('confirm dialog (deny) not found: ' + JSON.stringify(r1));
  if (!r1.closed) throw new Error('deny dialog did not close: ' + JSON.stringify(r1));
  await sleep(350);
  const denied = !(await state()).downloads.some((x) => x.file && x.file.toLowerCase().endsWith('qa-tool.exe'));
  await sendIpc('new_tab', { url: FI + '/dl.exe?allow=' + Date.now() });
  const r2 = nativeOp('click_dialog', '6', '10000');
  if (!r2.found) throw new Error('confirm dialog (allow) not found: ' + JSON.stringify(r2));
  if (!r2.closed) throw new Error('allow dialog did not close: ' + JSON.stringify(r2));
  const started = await waitFor(async () => { const s = await state(); const x = s.downloads.find((y) => y.file && y.file.toLowerCase().endsWith('qa-tool.exe')); return x ? x : null; }, 8000, 'executable download started');
  await sleep(600);
  const doneNow = (await state()).downloads.find((y) => y.file && y.file.toLowerCase().endsWith('qa-tool.exe'));
  const fileExists = fs.existsSync(path.join(dlDir, 'qa-tool.exe'));
  if (!denied) throw new Error('deny path still created a download');
  if (!fileExists) throw new Error('allow path created no file: files=' + JSON.stringify(await filesIn(dlDir)) + ' state=' + JSON.stringify(doneNow));
  return { denied: true, allowed: true, dialogTitle: r1.title, state: doneNow && doneNow.state, startedState: started.state, file: path.basename(doneNow.file), fileExists, r1Closed: r1.closed, r2Closed: r2.closed };
});
add('PG-33', async () => {
  const picked = path.resolve(pickedDir);
  fs.mkdirSync(picked, { recursive: true });
  const before = (await state()).settings.downloadDir;
  await sendIpc('pick_downloads_dir');
  const after = await waitFor(async () => { const x = (await state()).settings.downloadDir; return x && path.resolve(x) === picked ? x : null; }, 6000, 'picked downloads dir applied');
  return { before, after, stubbedPicker: true };
});
add('PG-34', async () => {
  let d = (await state()).downloads.find((x) => x.state === 'done' && x.file);
  if (!d) {
    await ensureTab(FI + '/page/a', 'QA Alpha', true);
    await sendIpc('new_tab', { url: FI + '/dl?reveal=' + Date.now() });
    d = await waitFor(async () => { const s = await state(); const x = s.downloads.find((y) => y.file && y.file.toLowerCase().endsWith('qa-download.txt') && y.state === 'done'); return x || null; }, 12000, 'download for reveal');
  }
  try { fs.rmSync(revealLog, { force: true }); } catch {}
  await sendIpc('download_open', { id: d.id });
  const line = await waitFor(() => { try { const t = fs.readFileSync(revealLog, 'utf8').trim(); return t.includes('/select,') ? t.split(/\r?\n/).pop() : null; } catch { return null; } }, 4000, 'reveal logged');
  return { downloadId: d.id, revealArg: line, explorerSpawned: false };
});
add('PG-36', async () => {
  const extDir = path.resolve(pickedDir);
  fs.mkdirSync(extDir, { recursive: true });
  fs.writeFileSync(path.join(extDir, 'manifest.json'), JSON.stringify({ manifest_version: 3, name: 'Bench Ext', version: '1.0', description: 'bench fixture' }));
  await ev(`(()=>{ T.settingsPage.goto('extensoes'); return true; })()`);
  await sleep(100);
  await clearEv('extensions');
  await ev(`(()=>{ T.ipc.send('ext_install_folder'); return true; })()`);
  const dlg = nativeOp('click_dialog', '6', '12000');
  if (!dlg.found) throw new Error('extension confirm dialog not found: ' + JSON.stringify(dlg));
  const lastExt = async () => { const evs = await evArr('extensions'); const last = evs.length ? evs[evs.length - 1][0] : null; return Array.isArray(last) ? last : null; };
  const list = await waitFor(async () => { const l = await lastExt(); return l && l.some((x) => /bench/i.test(x.name || '')) ? l : null; }, 12000, 'extension installed');
  const ext = list.find((x) => /bench/i.test(x.name || '')) || list[0];
  if (!ext || !ext.id) throw new Error('installed extension missing: ' + JSON.stringify(list));
  await ev(`(()=>{ T.ipc.send('ext_set', { id: ${JSON.stringify(ext.id)}, enabled: false }); return true; })()`);
  await waitFor(async () => { const l = await lastExt(); return l && l.some((x) => x.id === ext.id && x.enabled === false); }, 8000, 'extension disabled');
  await ev(`(()=>{ T.ipc.send('ext_set', { id: ${JSON.stringify(ext.id)}, enabled: true }); return true; })()`);
  await waitFor(async () => { const l = await lastExt(); return l && l.some((x) => x.id === ext.id && x.enabled === true); }, 8000, 'extension enabled');
  await ev(`(()=>{ T.ipc.send('ext_remove', { id: ${JSON.stringify(ext.id)} }); return true; })()`);
  await waitFor(async () => { const l = await lastExt(); return l && !l.some((x) => x.id === ext.id); }, 8000, 'extension removed');
  return { installed: ext.name, id: ext.id, disabled: true, enabled: true, removed: true, confirmTitle: dlg.title };
});
add('AI-08', async () => {
  await setSettings({ agentMode: true });
  await waitFor(async () => { const s = await state(); return s.settings.agentMode === true && s.agent && s.agent.enabled === true; }, 5000, 'agent enabled');
  const tabsR = await runAgent(['tabs'], [6, 6], 10000);
  if (!tabsR.ok) throw new Error('agent tabs failed: ' + JSON.stringify(tabsR));
  const url = 'http://agent.example.com/page/a?agent=1';
  const openR = await runAgent(['open', url], [6, 6], 15000);
  if (!openR.ok) throw new Error('agent open failed: ' + JSON.stringify(openR));
  const tab = await waitFor(async () => (await tabs()).find((x) => x.agent && x.url.includes('agent=1')) || null, 8000, 'agent tab opened');
  return { cliTabsMs: tabsR.ms, cliOpenMs: openR.ms, tabId: tab.id, agent: !!tab.agent, url: tab.url, dialogs: tabsR.dialogsClicked + openR.dialogsClicked };
});
add('AI-09', async () => {
  await setSettings({ agentMode: true });
  await waitFor(async () => { const s = await state(); return s.settings.agentMode === true && s.agent && s.agent.enabled === true; }, 5000, 'agent enabled');
  const url = 'http://agent.example.com/page/a?agent=handoff';
  const openR = await runAgent(['open', url], [6, 6], 15000);
  if (!openR.ok) throw new Error('agent open failed: ' + JSON.stringify(openR));
  const tab = await waitFor(async () => (await tabs()).find((x) => x.agent && x.url.includes('agent=handoff')) || null, 8000, 'agent tab');
  const h = await runAgent(['handoff', String(tab.id), 'need', 'human'], [6, 6], 10000);
  if (!h.ok) throw new Error('handoff failed: ' + JSON.stringify(h));
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === tab.id); return x && x.agentWaiting ? x : null; }, 4000, 'agent waiting');
  const clickBar = (label) => waitFor(async () => await ev(`(()=>{ const b=Array.from(document.querySelectorAll('#agentbar button')).find(x=>(x.textContent||'').includes(${JSON.stringify(label)})); if(!b) return false; b.click(); return true; })()`), 4000, label + ' button');
  let wentToTab = false;
  if (!(await ev(`(T.store.get().tabs.find(t=>t.id===${tab.id})||{}).active === true`))) {
    wentToTab = await clickBar('Ir para a aba');
    await waitFor(async () => { const x = (await tabs()).find((y) => y.id === tab.id); return x && x.active ? x : null; }, 4000, 'agent tab active');
  }
  let clicked;
  try {
    clicked = await clickBar('Devolver para a IA');
  } catch {
    const bar = await ev(`(()=>{ const el=document.getElementById('agentbar'); return JSON.stringify({hidden:!!el.hidden, text:(el.textContent||'').trim().slice(0,200)}); })()`);
    throw new Error('Devolver para a IA button missing bar=' + bar);
  }
  await waitFor(async () => { const x = (await tabs()).find((y) => y.id === tab.id); return x && !x.agentWaiting ? x : null; }, 5000, 'agent resumed');
  return { tabId: tab.id, handoff: true, resumed: true, openMs: openR.ms, handoffMs: h.ms, wentToTab, viaButton: clicked };
});
add('AI-11', async () => {
  await setSettings({ agentMode: true });
  await waitFor(async () => { const s = await state(); return s.settings.agentMode === true && s.agent && s.agent.enabled === true; }, 5000, 'agent enabled');
  const url = 'http://agent.example.com/page/a?agent=eval';
  const openR = await runAgent(['open', url], [6, 6], 15000);
  if (!openR.ok) throw new Error('agent open failed: ' + JSON.stringify(openR));
  const tab = await waitFor(async () => (await tabs()).find((x) => x.agent && x.url.includes('agent=eval')) || null, 8000, 'agent tab');
  const evR = await runAgent(['eval', String(tab.id), '1+1'], [6], 12000);
  if (!evR.ok) throw new Error('agent eval failed: ' + JSON.stringify(evR));
  const dlR = await runAgent(['goto', String(tab.id), 'http://agent.example.com/dl-agent.exe'], [6, 6, 6], 15000);
  let dlSaved = false;
  try { dlSaved = fs.existsSync(path.join(dlDir, 'qa-agent-tool.exe')); } catch {}
  return { tabId: tab.id, evalMs: evR.ms, evalResult: evR.json && evR.json.data, evalDialogs: evR.dialogsClicked, gotoOk: dlR.ok, gotoMs: dlR.ms, gotoDialogs: dlR.dialogsClicked, downloadSaved: dlSaved };
});
add('BG-08', async () => {
  const feedUrl = 'https://feed.example.com/feed.xml';
  const feedCount = async () => { const reqs = await (await fetch(FI + '/__requests')).json(); return reqs.filter((r) => String(r).includes('/feed.xml')).length; };
  const c0 = await feedCount();
  await clearEv('feeds');
  await sendIpc('feed_add', { url: feedUrl });
  await waitFor(async () => (await feedCount()) >= c0 + 1, 8000, 'initial feed fetch');
  const t0 = Date.now();
  await waitFor(async () => (await feedCount()) >= c0 + 2, 12000, 'periodic feed refresh');
  const periodicMs = Date.now() - t0;
  const evs = await evArr('feeds');
  const last = evs.length ? evs[evs.length - 1][0] : null;
  return { feedUrl, fetches: (await feedCount()) - c0, periodicMs, envShortenedSecs: 2, feeds: last && Array.isArray(last.feeds) ? last.feeds.length : null, items: last && Array.isArray(last.items) ? last.items.length : null };
});
add('BG-09', async () => {
  const filtersDir = path.join(godriDir, 'filters');
  const old = new Date(Date.now() - 8 * 24 * 3600 * 1000);
  for (const f of ['easylist.txt', 'easyprivacy.txt', 'ublock-filters.txt', 'ublock-quick-fixes.txt']) {
    const p = path.join(filtersDir, f);
    if (fs.existsSync(p)) fs.utimesSync(p, old, old);
  }
  for (const f of await filesIn(filtersDir, '.dat')) { try { fs.rmSync(path.join(filtersDir, f), { force: true }); } catch {} }
  try { await fetch(FI + '/__reset'); } catch {}
  const t0 = Date.now();
  await setSettings({ adblock: 'ads', proxyMode: 'manual', proxyServer: '127.0.0.1:' + fixturePort });
  const ready = await waitFor(async () => { const b = await evJson(`JSON.stringify(T.store.get().blocker || {})`); return b && b.mode === 'ads' && b.ready ? b : null; }, 15000, 'blocker ready stale');
  await sleep(1200);
  const reqs = await (await fetch(FI + '/__requests')).json();
  const connects = reqs.filter((r) => String(r).startsWith('CONNECT ')).map(String);
  await setSettings({ adblock: 'off' }).catch(() => {});
  return { staleDays: 8, connects, connectCount: connects.length, readyMs: Date.now() - t0, mode: ready.mode };
});
add('BG-10', async () => {
  await ensureTab(FI + '/page/a', 'QA Alpha', true);
  try { await fetch(FI + '/__reset'); } catch {}
  const mem0 = await evJson(`JSON.stringify(T.store.get().memory || {})`);
  const t0 = Date.now();
  await ev(`(()=>{ T.actions.newTab('godri://start'); return true; })()`);
  await waitFor(async () => { const a = await active(); return a && a.url === 'godri://start'; }, 5000, 'startpage active');
  await sleep(21000);
  const reqs = await (await fetch(FI + '/__requests')).json();
  const widgets = await ev(`document.querySelectorAll('.wg').length`);
  const clock = await ev(`(document.querySelector('.wg .big.num')?.textContent||'')`);
  const mem1 = await evJson(`JSON.stringify(T.store.get().memory || {})`);
  return { waitMs: Date.now() - t0, widgetElements: widgets, clock, requests: reqs.length, timer20sPresent: false, memoryBefore: mem0, memoryAfter: mem1 };
});
// ---------- Lote 9 remaining 4 (integ/playtest 411dd1f+) ----------
add('PG-38', async () => {
  await ensureTab(FI + '/video', 'Fixture PiP App', true);
  await sleep(1200);
  await clearEv('pip');
  await sendIpc('picture_in_picture');
  const enter = await waitFor(async () => { const a = await evArr('pip'); return a.length >= 1 ? a[0][0] : null; }, 10000, 'PiP entered reply');
  if (!enter || enter.status !== 'entered') throw new Error('PiP did not enter: ' + JSON.stringify(enter));
  await sleep(300);
  await sendIpc('picture_in_picture');
  const exit = await waitFor(async () => { const a = await evArr('pip'); return a.length >= 2 ? a[1][0] : null; }, 10000, 'PiP exited reply');
  if (!exit || exit.status !== 'exited') throw new Error('PiP did not exit: ' + JSON.stringify(exit));
  const a = await active();
  return { entered: true, exited: true, enterMessage: enter.message, exitMessage: exit.message, engine: a && a.engine, title: a && a.title, url: a && a.url };
});
add('PG-39', async () => {
  await ensureTab(FI + '/video', 'Fixture PiP App', true);
  await sleep(300);
  await clearEv('pwa');
  const webappsJson = path.join(godriDir, 'webapps.json');
  const lnkDir = path.join(godriDir, 'webapps');
  try { fs.rmSync(webappsJson, { force: true }); } catch {}
  try { fs.rmSync(lnkDir, { recursive: true, force: true }); } catch {}
  await sendIpc('pwa_install');
  const reply = await waitFor(async () => { const a = await evArr('pwa'); return a.length >= 1 ? a[0][0] : null; }, 12000, 'pwa install reply');
  if (!reply || reply.status !== 'ok') throw new Error('pwa install failed: ' + JSON.stringify(reply));
  await waitFor(() => { try { return fs.existsSync(webappsJson) && fs.readdirSync(lnkDir).some((f) => f.toLowerCase().endsWith('.lnk')); } catch { return false; } }, 5000, 'pwa profile files');
  const reg = JSON.parse(fs.readFileSync(webappsJson, 'utf8'));
  const lnks = fs.readdirSync(lnkDir).filter((f) => f.toLowerCase().endsWith('.lnk'));
  const entry = Array.isArray(reg) ? (reg.find((x) => x && reply.shortcut && x.shortcut === reply.shortcut) || reg.find((x) => x && /Fixture/i.test(x.name || '')) || reg[0]) : null;
  const lnkPath = path.join(lnkDir, lnks[0]);
  return { status: reply.status, name: reply.name, startUrl: reply.startUrl, shortcut: reply.shortcut, message: reply.message, webappsJson: true, regEntries: Array.isArray(reg) ? reg.length : 0, regName: entry && entry.name, regStart: entry && entry.startUrl, lnk: lnks[0], lnkBytes: fs.statSync(lnkPath).size };
});
add('CF-17', async () => {
  const regQuery = (args) => { try { return execFileSync('reg', ['query', ...args], { encoding: 'utf8', windowsHide: true }); } catch (e) { return String((e && e.stdout) || ''); } };
  await clearEv('defaultBrowser');
  await sendIpc('default_browser_get');
  const before = await waitFor(async () => { const a = await evArr('defaultBrowser'); return a.length >= 1 ? a[0][0] : null; }, 6000, 'default browser get');
  await sendIpc('default_browser_register');
  const registered = await waitFor(async () => { const a = await evArr('defaultBrowser'); return a.length >= 2 ? a[1][0] : null; }, 8000, 'default browser register');
  await sendIpc('default_browser_get');
  const after = await waitFor(async () => { const a = await evArr('defaultBrowser'); return a.length >= 3 ? a[2][0] : null; }, 6000, 'default browser get after');
  if (!registered || registered.registered !== true) throw new Error('register did not report registered: ' + JSON.stringify(registered));
  if (!registered.matchesCurrent) throw new Error('register command does not match exe: ' + JSON.stringify(registered));
  if (!after || after.registered !== true || after.matchesCurrent !== true) throw new Error('status after register invalid: ' + JSON.stringify(after));
  const clientOut = regQuery(['HKCU\\Software\\Clients\\StartMenuInternet\\Godri', '/s']);
  const raOut = regQuery(['HKCU\\Software\\RegisteredApplications', '/v', 'Godri']);
  const regOk = clientOut.includes('StartMenuInternet\\Godri') && /Godri\s+REG_SZ\s+Software\\Clients\\StartMenuInternet\\Godri\\Capabilities/i.test(raOut);
  if (!regOk) throw new Error('registry not populated: client=' + clientOut.slice(0, 220) + ' ra=' + raOut.slice(0, 220));
  return { initialRegistered: before && before.registered, registered: registered.registered, matchesCurrent: registered.matchesCurrent, command: registered.command, message: registered.message, secondGet: { registered: after.registered, matchesCurrent: after.matchesCurrent }, registryClient: true, registryRegisteredApp: 'Software\\Clients\\StartMenuInternet\\Godri\\Capabilities' };
});
add('AI-12', async () => {
  const autos = [{ match: '127.0.0.1', action: 'reader' }, { match: '127.0.0.1', action: 'mute' }];
  await setSettings({ automations: autos, aiSkills: [{ name: 'Teste', prompt: 'Resuma.' }], mcpServers: [], aiBoost: 'Seja breve.' });
  await waitFor(async () => { const s = (await state()).settings; return Array.isArray(s.automations) && s.automations.length === 2 && Array.isArray(s.aiSkills) && s.aiSkills.length === 1 && s.aiBoost === 'Seja breve.'; }, 5000, 'ai12 settings');
  const url = FI + '/page/a12?ai12=' + Date.now();
  await sendIpc('new_tab', { url });
  const tab = await waitFor(async () => (await tabs()).find((x) => x.url === url && x.title === 'QA Alpha' && !x.loading && !x.hibernated) || null, 15000, 'ai12 fixture tab');
  let auto;
  try {
    auto = await waitFor(async () => { const x = (await tabs()).find((y) => y.id === tab.id); return x && x.reader === true && x.muted === true ? x : null; }, 15000, 'automation reader+mute');
  } catch (e) {
    const x = (await tabs()).find((y) => y.id === tab.id);
    const s = (await state()).settings;
    throw new Error('automation not applied: tab=' + JSON.stringify({ reader: x && x.reader, muted: x && x.muted, engine: x && x.engine, url: x && x.url, loading: x && x.loading }) + ' automations=' + JSON.stringify(s.automations) + ' skills=' + JSON.stringify(s.aiSkills) + ' boost=' + JSON.stringify(s.aiBoost));
  }
  await clearEv('nl');
  const n0 = (await tabs()).length;
  await sendIpc('nl_command', { text: 'nova aba' });
  const nl1 = await waitFor(async () => { const a = await evArr('nl'); const r = a.find((x) => x[0] && x[0].action === 'new_tab' && x[0].status === 'ok'); return r ? r[0] : null; }, 8000, 'nl new_tab');
  await waitFor(async () => (await tabs()).length === n0 + 1, 6000, 'nl new tab opened');
  await selectTabById(tab.id);
  await sendIpc('nl_command', { text: 'zoom 150%' });
  const nl2 = await waitFor(async () => { const a = await evArr('nl'); const r = a.find((x) => x[0] && x[0].action === 'zoom_set' && x[0].status === 'ok'); return r ? r[0] : null; }, 8000, 'nl zoom_set');
  const zoomed = await waitFor(async () => { const x = (await tabs()).find((y) => y.id === tab.id); return x && Math.abs((x.zoom || 1) - 1.5) < 0.01 ? x : null; }, 6000, 'zoom 150%');
  try { await fetch(FI + '/__reset'); } catch {}
  await clearEv('mcp');
  await sendIpc('mcp_test', { url: FI + '/mcp' });
  const mcp = await waitFor(async () => { const a = await evArr('mcp'); return a.length ? a[0][0] : null; }, 12000, 'mcp test reply');
  const seen = await (await fetch(FI + '/__mcp_seen')).json();
  const mcpOk = mcp && mcp.status === 'ok' && Array.isArray(seen) && seen.length === 2 && seen[0].method === 'initialize' && seen[1].method === 'notifications/initialized' && seen[1].session === 'sess-ai12' && seen[0].proto === '2024-11-05';
  if (!mcpOk) throw new Error('mcp handshake failed: reply=' + JSON.stringify(mcp) + ' seen=' + JSON.stringify(seen));
  return { automation: { reader: auto.reader, muted: auto.muted, tabId: tab.id, engine: auto.engine }, nl: { newTab: nl1.action, tabs: (await tabs()).length, zoom: zoomed.zoom, zoomAction: nl2.action }, mcp: { status: mcp.status, message: mcp.message, methods: seen.map((x) => x.method), session: seen[1].session, protocol: seen[0].proto }, settings: { automations: autos.length, skills: 1, boost: 'Seja breve.', mcpServers: 0 } };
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
const AUTO_SKIP = new Set(['PG-03', 'PG-04', 'TB-20', 'TB-11', 'TB-24', 'TB-25', 'PG-10', 'PG-22', 'PG-07', 'PG-35', 'PG-31', 'PG-26', 'PG-28', 'PG-30', 'PG-12', 'PG-15', 'PG-24', 'AB-14', 'BG-04', 'TB-27',
  // lote 9 hooks: run explicitly with -Only (native input, long waits, dialogs, env hooks)
  'ST-12', 'PG-08', 'PG-16', 'PG-17', 'PG-21', 'PG-23', 'PG-27', 'PG-29', 'PG-32', 'PG-33', 'PG-34', 'PG-36', 'AB-03', 'TB-14', 'WI-01', 'WI-03', 'WI-05', 'AI-08', 'AI-09', 'AI-11', 'BG-03', 'BG-05', 'BG-07', 'BG-08', 'BG-09', 'BG-10',
  // lote 9 remaining 4: explicit -Only, chromium suite
  'PG-38', 'PG-39', 'CF-17', 'AI-12']);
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

// Local fixture server for bench/harness.ps1 and bench/measure-actions.ps1.
// Node stdlib only, loopback only. Static files come from bench/fixture; action
// routes (/page/*, /lazy/*, /dl*, /feed.xml, /tall, /popup, /favicon.ico) are
// served in memory so the action suite needs no external network.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const [portArg, dirArg] = process.argv.slice(2);
const port = Number(portArg);
const root = path.resolve(dirArg);
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8' };

const requests = [];
const mcpSeen = [];
const pipVideo = `<!DOCTYPE html><html><head><meta charset="utf-8"><title>Fixture PiP App</title>
<link rel="manifest" href="/manifest.webmanifest"></head>
<body style="margin:0;background:#111;color:#eee;font-family:sans-serif">
<h1>Fixture PiP App</h1>
<video id="v" muted autoplay playsinline width="320" height="180" style="background:#000"></video>
<script>
const c = document.createElement('canvas'); c.width = 320; c.height = 180;
const g = c.getContext('2d');
setInterval(() => { g.fillStyle = '#123456'; g.fillRect(0, 0, 320, 180); g.fillStyle = '#fff'; g.fillText(new Date().toISOString(), 10, 20); }, 100);
const v = document.getElementById('v');
try { v.srcObject = c.captureStream(30); } catch (e) { window.__err = String(e); }
v.muted = true;
v.play().catch((e) => { window.__playErr = String(e); });
</script>
</body></html>`;
const pwaManifest = JSON.stringify({
  name: 'Fixture App', short_name: 'Fixture', start_url: '/video', display: 'standalone',
  theme_color: '#123456', icons: [{ src: '/icon.png', sizes: '192x192', type: 'image/png' }],
});
const article = `<article><h2>Reader sample</h2>
<p>This is the first paragraph of the article used to verify reader mode.</p>
<p>Second paragraph with the unique word PLAYTESTNEEDLE for find in page.</p>
<p>Third paragraph with more text so reader mode has enough content to show.</p></article>`;
const page = (title, extra = '') => `<!doctype html><html><head><meta charset="utf-8"><title>${title}</title>
<link rel="alternate" type="application/rss+xml" title="QA Feed" href="/feed.xml">
<style>body{font:16px sans-serif;margin:24px;max-width:720px}article p{line-height:1.6}</style></head>
<body><h1>${title}</h1>
<p id="intro">${title} page for bench navigation, history and find.</p>
<p><a id="to-b" href="/page/b">Go to Beta</a> | <a id="dl" href="/dl">Download sample file</a> | <a id="pop" href="/popup">Popup</a> | <a id="blank" href="/page/b" target="_blank">New tab</a></p>
${extra}${article}</body></html>`;
const tall = (title) => `<!doctype html><html><head><meta charset="utf-8"><title>${title}</title>
<style>body{margin:0;font:16px sans-serif}section{height:900px;border-bottom:1px solid #ccc;padding:16px}</style></head>
<body>${Array.from({ length: 30 }, (_, i) => `<section id="s${i}"><h2>Section ${i}</h2><p>${'Scroll benchmark content. '.repeat(20)}</p></section>`).join('')}</body></html>`;

// 1 s mono 8 kHz 16-bit 440 Hz tone for the audio/mute action.
const toneWav = (() => {
  const rate = 8000, n = rate, data = Buffer.alloc(n * 2);
  for (let i = 0; i < n; i++) data.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 440 * i) / rate) * 6000), i * 2);
  const h = Buffer.alloc(44);
  h.write('RIFF', 0); h.writeUInt32LE(36 + data.length, 4); h.write('WAVE', 8);
  h.write('fmt ', 12); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(1, 22);
  h.writeUInt32LE(rate, 24); h.writeUInt32LE(rate * 2, 28); h.writeUInt16LE(2, 32); h.writeUInt16LE(16, 34);
  h.write('data', 36); h.writeUInt32LE(data.length, 40);
  return Buffer.concat([h, data]);
})();

const server = http.createServer((req, res) => {
  const rawUrl = req.url || '/';
  let urlPath = rawUrl.split('?')[0];
  let requestUrl = rawUrl;
  if (rawUrl.startsWith('http://') || rawUrl.startsWith('https://')) {
    try { const u = new URL(rawUrl); urlPath = u.pathname; requestUrl = u.pathname + u.search; } catch {}
  }
  if (urlPath === '/health') {
    res.writeHead(200, { 'content-type': 'text/plain' });
    res.end('ok');
    return;
  }
  if (urlPath === '/__requests') {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(requests));
    return;
  }
  if (urlPath === '/__reset') {
    requests.length = 0;
    mcpSeen.length = 0;
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end('{"ok":true}');
    return;
  }
  if (urlPath === '/__mcp_seen') {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(mcpSeen));
    return;
  }
  requests.push(requestUrl);
  if (urlPath === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  if (urlPath === '/video' || urlPath === '/app/') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
    res.end(pipVideo);
    return;
  }
  if (urlPath === '/manifest.webmanifest') {
    res.writeHead(200, { 'content-type': 'application/manifest+json', 'cache-control': 'no-store' });
    res.end(pwaManifest);
    return;
  }
  if (urlPath === '/icon.png') {
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
    res.writeHead(200, { 'content-type': 'image/png', 'content-length': png.length, 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : png);
    return;
  }
  if (urlPath === '/mcp' && req.method === 'POST') {
    let raw = '';
    req.on('data', (c) => { raw += c; });
    req.on('end', () => {
      let msg = {};
      try { msg = JSON.parse(raw); } catch {}
      mcpSeen.push({ method: msg.method || '', session: String(req.headers['mcp-session-id'] || ''), ua: String(req.headers['user-agent'] || ''), proto: String(req.headers['mcp-protocol-version'] || '') });
      if (msg.method === 'initialize') {
        const out = JSON.stringify({ jsonrpc: '2.0', id: msg.id, result: { protocolVersion: '2024-11-05', capabilities: {}, serverInfo: { name: 'ai12-fake', version: '1' } } });
        res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(out), 'mcp-session-id': 'sess-ai12', connection: 'close' });
        res.end(out);
      } else if (msg.method === 'notifications/initialized') {
        res.writeHead(202, { 'content-length': 0, connection: 'close' });
        res.end();
      } else {
        res.writeHead(400, { 'content-length': 0, connection: 'close' });
        res.end();
      }
    });
    return;
  }
  if (urlPath === '/tone.wav') {
    res.writeHead(200, { 'content-type': 'audio/wav', 'content-length': toneWav.length, 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : toneWav);
    return;
  }
  if (urlPath === '/ad.png') {
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64');
    res.writeHead(200, { 'content-type': 'image/png', 'content-length': png.length, 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : png);
    return;
  }
  if (urlPath === '/dl' || urlPath === '/dl2') {
    const body = urlPath === '/dl' ? 'godri playtest download\n' : 'godri playtest download 2\n';
    const name = urlPath === '/dl' ? 'qa-download.txt' : 'qa-download2.txt';
    res.writeHead(200, { 'content-type': 'text/plain', 'content-disposition': `attachment; filename="${name}"`, 'content-length': Buffer.byteLength(body), 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : body);
    return;
  }
  if (urlPath === '/dl.exe' || urlPath === '/dl-agent.exe') {
    const body = 'MZ-godri-bench-fixture-not-a-real-executable';
    const name = urlPath === '/dl.exe' ? 'qa-tool.exe' : 'qa-agent-tool.exe';
    res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': `attachment; filename="${name}"`, 'content-length': Buffer.byteLength(body), 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : body);
    return;
  }
  if (urlPath === '/ac/' || urlPath === '/ac') {
    const q = new URL(requestUrl, 'http://x').searchParams.get('q') || '';
    const body = JSON.stringify([{ phrase: q + ' alpha' }, { phrase: q + ' beta' }, { phrase: q + ' bench' }]);
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body), 'cache-control': 'no-store' });
    res.end(body);
    return;
  }
  if (urlPath === '/feed.xml') {
    const body = `<?xml version="1.0" encoding="utf-8"?><rss version="2.0"><channel><title>QA Feed</title><link>http://127.0.0.1:${port}/page/a</link><description>QA</description><item><title>Item One</title><link>http://127.0.0.1:${port}/page/a</link><description>One</description><guid>qa-1</guid></item></channel></rss>`;
    res.writeHead(200, { 'content-type': 'application/rss+xml', 'content-length': Buffer.byteLength(body), 'cache-control': 'no-store' });
    res.end(body);
    return;
  }
  let title = null;
  let body = null;
  if (urlPath === '/page/a') title = 'QA Alpha';
  else if (urlPath === '/page/b') title = 'QA Beta';
  else if (urlPath === '/page/c') title = 'QA Gamma';
  else if (urlPath === '/page/bar') title = 'QA Bar';
  else if (urlPath.startsWith('/lazy/')) title = 'QA Lazy ' + urlPath.slice('/lazy/'.length);
  else if (urlPath === '/tall') { title = 'QA Tall'; body = tall(title); }
  else if (urlPath === '/popup') { title = 'QA Popup'; body = page(title, '<script>window.open("/page/b", "_blank");</script>'); }
  else if (urlPath === '/page/ads') { title = 'QA Ads'; body = page(title, '<img id="ad-img" src="/ad.png" alt="ad"><div class="ad-banner">AD BANNER</div>'); }
  else if (urlPath === '/audio') { title = 'QA Audio'; body = page(title, '<button id="play" onclick="var a=document.getElementById(\'a\'); if(a){a.play();}">play</button><audio id="a" loop src="/tone.wav"></audio><p id="audio-probe">audio probe</p>'); }
  else if (urlPath === '/heavy') {
    title = 'QA Heavy';
    const blocks = Array.from({ length: 1200 }, (_, i) => `<div class="h${i % 17}"><span>block ${i}</span><a href="/page/b?from=${i}">link ${i}</a></div>`).join('');
    body = `<!doctype html><html><head><meta charset="utf-8"><title>${title}</title><style>.h1{color:#123}.h2{color:#234}div{padding:2px}</style></head><body><h1>${title}</h1>${blocks}<script>for(let i=0;i<4000;i++){const e=document.createElement('i');e.textContent='x'+i;document.body.appendChild(e);}</script></body></html>`;
  }
  else if (urlPath === '/perm') { title = 'QA Perm'; body = page(title, '<script>try { navigator.geolocation.getCurrentPosition(function(){}, function(){}); } catch (e) {}</script>'); }
  else if (urlPath === '/page/a12') {
    title = 'QA Alpha';
    const slowBody = `<!doctype html><html><head><meta charset="utf-8"><title>${title}</title><style>body{font:16px sans-serif;margin:24px;max-width:720px}article p{line-height:1.6}</style></head><body><h1>${title}</h1><p>${title} page for AI-12 hidden verification.</p>
<article><h2>Reader sample</h2>
<p>This is the first paragraph of the article used to verify reader mode with enough text to be extracted.</p>
<p>Second paragraph with the unique word PLAYTESTNEEDLE for find in page and natural language find.</p>
<p>Third paragraph with more text so reader mode has enough content to show a real article.</p>
<p>Fourth paragraph adds a bit more body text so the extraction keeps the whole article.</p></article></body></html>`;
    // Slow response so the renderer's Started load transition is observed before Completed
    // on the hidden desktop (otherwise a fast local page can skip the automation hook).
    setTimeout(() => { res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-length': Buffer.byteLength(slowBody), 'cache-control': 'no-store' }); res.end(slowBody); }, 500);
    return;
  }
  else if (urlPath === '/page/link') {
    title = 'QA Link';
    body = `<!doctype html><html><head><meta charset="utf-8"><title>${title}</title><style>html,body{margin:0;height:100%}a{position:fixed;inset:0;display:flex;align-items:center;justify-content:center;font:32px sans-serif;background:#eef;color:#124}</style></head><body><a id="to-b" href="/page/b">GO</a></body></html>`;
  }
  else if (urlPath === '/topic/dev1') title = 'github gitlab stackoverflow rust docs crates npm python api';
  else if (urlPath === '/topic/dev2') title = 'github rust docs crates npm python api code developer';
  else if (urlPath === '/topic/news1') title = 'g1 uol folha estadao news bbc cnn noticia noticias jornal reuters globo';
  else if (urlPath === '/topic/news2') title = 'g1 uol folha noticia noticias jornal reportagem politica economia';
  if (title) {
    if (!body) body = page(title);
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'content-length': Buffer.byteLength(body), 'cache-control': 'no-store' });
    res.end(req.method === 'HEAD' ? undefined : body);
    return;
  }
  const rel = urlPath === '/' ? 'index.html' : urlPath.replace(/^\/+/, '');
  const file = path.resolve(root, rel);
  if (!file.startsWith(root + path.sep) && file !== root) {
    res.writeHead(403);
    res.end('forbidden');
    return;
  }
  fs.readFile(file, (err, data) => {
    if (err) {
      res.writeHead(404, { 'content-type': 'text/plain' });
      res.end('not found');
      return;
    }
    res.writeHead(200, { 'content-type': types[path.extname(file)] || 'application/octet-stream', 'cache-control': 'no-store' });
    res.end(data);
  });
});
// Proxy CONNECT attempts (manual proxy pointing here): record and refuse. Used by the
// stale-list refresh (BG-09) and HTTPS-only (PG-16) probes.
server.on('connect', (req, socket) => {
  requests.push('CONNECT ' + req.url);
  socket.end('HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n');
});
server.listen(port, '127.0.0.1', () => console.log(`fixture listening on http://127.0.0.1:${port}`));

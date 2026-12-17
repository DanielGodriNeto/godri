// CDP page-load/network probe for scripts/top100-network-bench.ps1 (Chromium engine).
// Node stdlib only. Connects to a Godri page target (started with GODRI_DEVTOOLS_PORT),
// enables Network + Performance + Page, reloads once, and writes real navigation/network
// metrics to the output JSON. Request URLs are redacted to host only (no paths/query).
// usage: node net-measure.mjs <port> <targetHostOrUrl> <outJson> [timeoutMs] [settleMs]
import fs from "node:fs";

const [port, targetFilter, outJson, timeoutArg, settleArg] = process.argv.slice(2);
const timeoutMs = Number(timeoutArg) || 45000;
const settleMs = Number(settleArg) || 1500;
const deadline = Date.now() + timeoutMs;

const REDACT = (raw) => {
  try {
    const u = new URL(raw);
    return { host: u.hostname.toLowerCase(), protocol: u.protocol, origin: u.protocol + "//" + u.host };
  } catch {
    return { host: "", protocol: "", origin: "" };
  }
};
const baseHostOf = (value) => {
  try {
    return new URL(value).hostname.toLowerCase().replace(/^www\./, "");
  } catch {
    return String(value || "").toLowerCase().replace(/^www\./, "");
  }
};
const sameSite = (a, b) => {
  const x = a.replace(/^www\./, "");
  const y = b.replace(/^www\./, "");
  return x === y || x.endsWith("." + y) || y.endsWith("." + x);
};
const fail = (error, extra = {}) => {
  try {
    fs.writeFileSync(outJson, JSON.stringify({ ok: false, error, ...extra }, null, 2));
  } catch {}
  console.error(error);
  process.exit(1);
};
const writeOut = (value) => fs.writeFileSync(outJson, JSON.stringify(value, null, 2));

async function findTarget() {
  let lastErr = "no DevTools target";
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json`, { signal: AbortSignal.timeout(2000) });
      const list = await res.json();
      const pages = list.filter((t) => t.type === "page" && t.webSocketDebuggerUrl);
      const wanted = baseHostOf(targetFilter);
      const isUi = (u) => !u || /tandem\.localhost|godri:\/\//i.test(u);
      const matched = pages.find((t) => !isUi(t.url) && (sameSite(baseHostOf(t.url), wanted) || (targetFilter && t.url.includes(targetFilter))));
      if (matched) return matched;
      const anyPage = pages.find((t) => !isUi(t.url) && !/^about:blank/i.test(t.url));
      if (anyPage) return anyPage;
      lastErr = pages.length ? "page target still loading" : "no page target yet";
    } catch (e) {
      lastErr = String(e && e.message ? e.message : e);
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`DevTools page target not found on port ${port}: ${lastErr}`);
}

const target = await findTarget().catch((e) => fail(e.message));
const ws = new WebSocket(target.webSocketDebuggerUrl);
let nextId = 0;
const pending = new Map();
const listeners = [];
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const id = ++nextId;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`CDP timeout: ${method}`));
    }, Math.min(10000, Math.max(1000, deadline - Date.now())));
    pending.set(id, (msg) => {
      clearTimeout(timer);
      if (msg.error) reject(new Error(`${method}: ${msg.error.message || JSON.stringify(msg.error)}`));
      else resolve(msg.result || {});
    });
    try {
      ws.send(JSON.stringify({ id, method, params }));
    } catch (e) {
      clearTimeout(timer);
      pending.delete(id);
      reject(e);
    }
  });
const onEvent = (fn) => listeners.push(fn);
let wsOpenError = null;
await new Promise((resolve) => {
  ws.onopen = resolve;
  ws.onerror = (e) => {
    wsOpenError = (e && e.message) || "websocket error";
    resolve();
  };
});
if (wsOpenError) fail(wsOpenError);
ws.onmessage = (ev) => {
  let msg;
  try {
    msg = JSON.parse(ev.data);
  } catch {
    return;
  }
  if (msg.id && pending.has(msg.id)) {
    const cb = pending.get(msg.id);
    pending.delete(msg.id);
    cb(msg);
  } else if (msg.method) {
    for (const fn of listeners) fn(msg.method, msg.params || {});
  }
};

const requests = new Map();
let loadFired = false;
let loadResolve = null;
const loadPromise = new Promise((resolve) => (loadResolve = resolve));
onEvent((method, params) => {
  if (method === "Page.loadEventFired") {
    loadFired = true;
    if (loadResolve) loadResolve(true);
    return;
  }
  if (method === "Network.requestWillBeSent") {
    const info = REDACT(params.request?.url || "");
    if (!info.host) return;
    requests.set(params.requestId, {
      requestId: params.requestId,
      host: info.host,
      type: params.type || "Other",
      startTime: params.timestamp,
      status: 0,
      bytes: 0,
      failed: false,
      blockedReason: null,
      errorText: null,
      fromCache: false,
      timing: null,
    });
    return;
  }
  if (method === "Network.responseReceived") {
    const rec = requests.get(params.requestId);
    if (!rec) return;
    rec.status = params.response?.status || 0;
    rec.fromCache = !!(params.response?.fromDiskCache || params.response?.fromServiceWorker || params.response?.fromPrefetchCache);
    const t = params.response?.timing;
    if (t && typeof t === "object") {
      rec.timing = {
        dnsMs: t.dnsEnd > 0 && t.dnsStart >= 0 && t.dnsEnd >= t.dnsStart ? Math.max(0, t.dnsEnd - t.dnsStart) : null,
        connectMs: t.connectEnd > 0 && t.connectStart >= 0 && t.connectEnd >= t.connectStart ? Math.max(0, t.connectEnd - t.connectStart) : null,
        tlsMs: t.sslEnd > 0 && t.sslStart >= 0 && t.sslEnd >= t.sslStart ? Math.max(0, t.sslEnd - t.sslStart) : null,
      };
    }
    return;
  }
  if (method === "Network.loadingFinished") {
    const rec = requests.get(params.requestId);
    if (rec) rec.bytes = Math.max(0, Number(params.encodedDataLength) || 0);
    return;
  }
  if (method === "Network.loadingFailed") {
    const rec = requests.get(params.requestId);
    if (!rec) return;
    rec.failed = true;
    rec.errorText = params.errorText || "failed";
    rec.blockedReason = params.blockedReason || null;
    rec.bytes = Math.max(0, Number(params.encodedDataLength) || 0);
  }
});

const close = () => {
  try {
    ws.close();
  } catch {}
};

try {
  await send("Network.enable");
  await send("Performance.enable");
  await send("Page.enable");
  const lcpScript = `(() => {
    window.__godriLcp = { value: 0, element: "" };
    try {
      new PerformanceObserver((list) => {
        const entries = list.getEntries();
        const last = entries[entries.length - 1];
        if (last && last.startTime > window.__godriLcp.value) {
          window.__godriLcp.value = last.startTime;
          window.__godriLcp.element = last.element ? String(last.element.tagName || "") : "";
        }
      }).observe({ type: "largest-contentful-paint", buffered: true });
    } catch (e) {}
  })();`;
  await send("Page.addScriptToEvaluateOnNewDocument", { source: lcpScript });

  requests.clear();
  loadFired = false;
  await send("Page.reload", { ignoreCache: false });
  if (!loadFired) {
    const loaded = await Promise.race([
      loadPromise,
      new Promise((resolve) => setTimeout(() => resolve(false), Math.min(timeoutMs, Math.max(1000, deadline - Date.now())))),
    ]);
    if (!loaded) throw new Error("Page.loadEventFired not received after reload");
  }
  await new Promise((r) => setTimeout(r, Math.min(settleMs, Math.max(0, deadline - Date.now()))));

  const evalExpr = `(() => {
    const nav = performance.getEntriesByType("navigation")[0] || null;
    const paints = performance.getEntriesByType("paint") || [];
    const fcp = paints.find((p) => p.name === "first-contentful-paint") || null;
    const lcp = window.__godriLcp || { value: 0, element: "" };
    const n = nav ? {
      startTime: nav.startTime,
      redirectMs: nav.redirectEnd > nav.redirectStart ? nav.redirectEnd - nav.redirectStart : 0,
      ttfbMs: nav.responseStart > 0 ? Math.max(0, nav.responseStart - nav.startTime) : null,
      dnsMs: nav.domainLookupEnd > 0 && nav.domainLookupStart >= 0 ? Math.max(0, nav.domainLookupEnd - nav.domainLookupStart) : null,
      connectMs: nav.connectEnd > 0 && nav.connectStart >= 0 ? Math.max(0, nav.connectEnd - nav.connectStart) : null,
      tlsMs: nav.secureConnectionStart > 0 && nav.connectEnd > nav.secureConnectionStart ? nav.connectEnd - nav.secureConnectionStart : null,
      loadMs: nav.loadEventEnd > 0 ? Math.max(0, nav.loadEventEnd - nav.startTime) : null,
      domContentLoadedMs: nav.domContentLoadedEventEnd > 0 ? Math.max(0, nav.domContentLoadedEventEnd - nav.startTime) : null,
      protocol: nav.nextHopProtocol || null,
      transferSize: nav.transferSize || 0,
      redirectCount: nav.redirectCount || 0
    } : null;
    return {
      url: location.href,
      title: document.title || "",
      readyState: document.readyState,
      fcpMs: fcp ? fcp.startTime : null,
      lcpMs: lcp && lcp.value > 0 ? lcp.value : null,
      lcpElement: lcp ? lcp.element || "" : "",
      nav: n
    };
  })()`;
  const evalRes = await send("Runtime.evaluate", { expression: evalExpr, returnByValue: true, awaitPromise: true });
  const page = evalRes?.result?.value;
  if (!page || !page.nav) throw new Error("navigation timing unavailable");
  let cdpMetrics = {};
  try {
    const perf = await send("Performance.getMetrics");
    const keep = new Set([
      "Timestamp", "Documents", "Frames", "Nodes", "LayoutCount", "RecalcStyleCount",
      "JSHeapUsedSize", "TaskDuration", "ScriptDuration", "LayoutDuration", "RecalcStyleDuration",
    ]);
    for (const m of perf.metrics || []) if (keep.has(m.name)) cdpMetrics[m.name] = m.value;
  } catch {}

  const siteHost = baseHostOf(page.url);
  const byType = {};
  const byHost = new Map();
  const blockedReasons = {};
  const statuses = {};
  let totalBytes = 0;
  let thirdPartyRequests = 0;
  let thirdPartyBytes = 0;
  let blockedCount = 0;
  let failedCount = 0;
  let cacheRequests = 0;
  let count = 0;
  for (const r of requests.values()) {
    count++;
    const bytes = r.bytes || 0;
    totalBytes += bytes;
    if (r.fromCache) cacheRequests++;
    const type = r.type || "Other";
    if (!byType[type]) byType[type] = { requests: 0, bytes: 0 };
    byType[type].requests++;
    byType[type].bytes += bytes;
    const third = r.host ? !sameSite(r.host, siteHost) : false;
    if (third) {
      thirdPartyRequests++;
      thirdPartyBytes += bytes;
    }
    if (r.blockedReason) {
      blockedCount++;
      blockedReasons[r.blockedReason] = (blockedReasons[r.blockedReason] || 0) + 1;
    }
    if (r.failed) failedCount++;
    const st = r.status ? String(r.status) : r.failed ? (r.blockedReason ? "blocked" : "failed") : "pending";
    statuses[st] = (statuses[st] || 0) + 1;
    if (r.host) {
      const h = byHost.get(r.host) || { host: r.host, requests: 0, bytes: 0, thirdParty: third, blocked: 0 };
      h.requests++;
      h.bytes += bytes;
      if (r.blockedReason) h.blocked++;
      byHost.set(r.host, h);
    }
  }
  const hosts = [...byHost.values()].sort((a, b) => b.bytes - a.bytes).slice(0, 30);
  const result = {
    ok: true,
    target: { url: REDACT(page.url).origin, host: siteHost },
    metrics: {
      fcpMs: page.fcpMs,
      lcpMs: page.lcpMs,
      ttfbMs: page.nav.ttfbMs,
      dnsMs: page.nav.dnsMs,
      connectMs: page.nav.connectMs,
      tlsMs: page.nav.tlsMs,
      loadMs: page.nav.loadMs,
      domContentLoadedMs: page.nav.domContentLoadedMs,
      redirectMs: page.nav.redirectMs,
      requests: count,
      bytes: totalBytes,
      thirdPartyRequests,
      thirdPartyBytes,
      blockedCount,
      blockedReasons,
      failedCount,
      cacheRequests,
      byType,
      statuses,
      hosts,
      protocol: page.nav.protocol,
      lcpElement: page.lcpElement || "",
      redirectCount: page.nav.redirectCount,
      transferSize: page.nav.transferSize,
    },
    cdpMetrics,
    capturedAt: new Date().toISOString(),
  };
  if (result.metrics.requests < 1) throw new Error("no network requests captured after reload");
  if (result.metrics.bytes <= 0 && result.metrics.cacheRequests <= 0) throw new Error("no bytes or cached requests captured");
  writeOut(result);
  close();
  process.exit(0);
} catch (e) {
  close();
  fail(String(e && e.stack ? e.message : e), { target: { url: target.url ? REDACT(target.url).origin : "" } });
}

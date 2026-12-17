// Local logging HTTP proxy for scripts/top100-network-bench.ps1 (Servo engine has no CDP).
// Node stdlib only, loopback listener only. Logs one JSON line per CONNECT tunnel / plain
// HTTP request with timestamps, byte counts and (for plain HTTP) status. Hosts/ports only:
// no paths, query strings, headers or secrets are written.
// usage: node logging-proxy.mjs <port> <logJsonl>
import fs from "node:fs";
import http from "node:http";
import net from "node:net";

const [portArg, logPath] = process.argv.slice(2);
const port = Number(portArg);
if (!port || !logPath) {
  console.error("usage: node logging-proxy.mjs <port> <logJsonl>");
  process.exit(2);
}
const log = (entry) => {
  try {
    fs.appendFileSync(logPath, JSON.stringify(entry) + "\n");
  } catch {}
};

const server = http.createServer((req, res) => {
  if (req.url === "/__health") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  let target;
  try {
    target = new URL(req.url);
  } catch {
    res.writeHead(400);
    res.end("bad proxy request");
    return;
  }
  const start = Date.now();
  const host = target.hostname;
  const tport = Number(target.port) || (target.protocol === "https:" ? 443 : 80);
  let bytesDown = 0;
  let reqBytes = 0;
  let status = 0;
  let logged = false;
  const headers = { ...req.headers };
  delete headers["proxy-connection"];
  headers.connection = "close";
  const finish = (error) => {
    if (logged) return;
    logged = true;
    log({
      event: "request",
      kind: "http",
      host,
      port: tport,
      method: req.method || "GET",
      start,
      connectedMs: null,
      durationMs: Date.now() - start,
      bytesUp: reqBytes,
      bytesDown,
      status,
      ...(error ? { error } : {}),
    });
  };
  const upstream = http.request(
    {
      host,
      port: tport,
      method: req.method,
      path: (target.pathname || "/") + (target.search || ""),
      headers,
    },
    (up) => {
      status = up.statusCode || 0;
      res.writeHead(status, up.headers);
      up.on("data", (chunk) => {
        bytesDown += chunk.length;
      });
      up.pipe(res);
      res.on("finish", () => finish());
      res.on("close", () => finish());
    }
  );
  req.on("data", (chunk) => {
    reqBytes += chunk.length;
  });
  upstream.on("error", (e) => {
    finish(String(e && e.code ? e.code : "error"));
    if (!res.headersSent) res.writeHead(502);
    res.end();
  });
  req.pipe(upstream);
});

server.on("connect", (req, clientSocket, head) => {
  const raw = String(req.url || "");
  const idx = raw.lastIndexOf(":");
  const host = idx > 0 ? raw.slice(0, idx) : raw;
  const tport = idx > 0 ? Number(raw.slice(idx + 1)) || 443 : 443;
  const start = Date.now();
  let logged = false;
  let bytesDown = 0;
  let bytesUp = 0;
  let connectedAt = 0;
  const finish = (error) => {
    if (logged) return;
    logged = true;
    log({
      event: "request",
      kind: "connect",
      host,
      port: tport,
      method: "CONNECT",
      start,
      connectedMs: connectedAt ? connectedAt - start : null,
      durationMs: Date.now() - start,
      bytesUp,
      bytesDown,
      status: connectedAt ? 200 : 0,
      ...(error ? { error } : {}),
    });
  };
  const upstream = net.connect({ host, port: tport }, () => {
    connectedAt = Date.now();
    clientSocket.write("HTTP/1.1 200 Connection Established\r\n\r\n");
    if (head && head.length) {
      bytesUp += head.length;
      upstream.write(head);
    }
    upstream.pipe(clientSocket);
    clientSocket.pipe(upstream);
  });
  clientSocket.on("data", (chunk) => {
    bytesUp += chunk.length;
  });
  upstream.on("data", (chunk) => {
    bytesDown += chunk.length;
  });
  const endBoth = (error) => {
    finish(error);
    try {
      clientSocket.destroy();
    } catch {}
    try {
      upstream.destroy();
    } catch {}
  };
  clientSocket.on("error", (e) => endBoth(String(e && e.code ? e.code : "client")));
  upstream.on("error", (e) => endBoth(String(e && e.code ? e.code : "upstream")));
  clientSocket.on("close", () => {
    finish();
    try { upstream.destroy(); } catch {}
  });
  upstream.on("close", () => {
    finish();
    try { clientSocket.destroy(); } catch {}
  });
});

server.listen(port, "127.0.0.1", () => {
  console.log(JSON.stringify({ event: "listening", port }));
});
const stop = () => {
  try {
    server.close();
  } catch {}
  process.exit(0);
};
process.on("SIGINT", stop);
process.on("SIGTERM", stop);

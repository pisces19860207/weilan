// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 最小 TLS 终止反向代理（仅用于本地验收 MCP 远程部署样例；生产请用 nginx/Caddy）。
// 用法：node tools/mcp_tls_proxy.js --listen 127.0.0.1:9443 --target 127.0.0.1:8787 --cert cert.pem --key key.pem（或 --pfx/--passphrase）
const fs = require("fs");
const http = require("http");
const https = require("https");

function arg(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && process.argv[index + 1] ? process.argv[index + 1] : fallback;
}
const listen = arg("--listen", "127.0.0.1:9443");
const target = arg("--target", "127.0.0.1:8787");
const cert = arg("--cert", "");
const key = arg("--key", "");
const pfx = arg("--pfx", "");
const passphrase = arg("--passphrase", "");
const tlsOptions = cert && key
  ? { cert: fs.readFileSync(cert), key: fs.readFileSync(key), minVersion: "TLSv1.2" }
  : { pfx: fs.readFileSync(pfx), passphrase, minVersion: "TLSv1.2" };
if (!cert && !pfx) {
  console.error("missing --cert/--key or --pfx");
  process.exit(2);
}
const [listenHost, listenPort] = listen.split(":");
const [targetHost, targetPort] = target.split(":");
const server = https.createServer(tlsOptions, (req, res) => {
  const chunks = [];
  req.on("data", (chunk) => chunks.push(chunk));
  req.on("end", () => {
    // 原样转发请求头与完整请求体（Host/Origin/Authorization 均由上游 MCP 自行校验）。
    // 先把 body 收齐，再一次性发往上游，避免上游的逐字节读取在 keep-alive/分片写入时超时。
    const body = Buffer.concat(chunks);
    const headers = {};
    for (const [key, value] of Object.entries(req.headers)) {
      if (key === "connection" || key === "transfer-encoding") continue;
      headers[key] = value;
    }
    headers["content-length"] = String(body.length);
    headers["connection"] = "close";
    if (process.argv.includes("--debug")) {
      console.error("FORWARD", req.method, req.url, JSON.stringify(headers), "bodyLen=" + body.length);
    }
    const upstream = http.request(
      { host: targetHost, port: Number(targetPort), method: req.method, path: req.url, headers },
      (up) => {
        res.writeHead(up.statusCode || 502, up.headers);
        up.pipe(res);
      },
    );
    upstream.on("error", (err) => {
      res.writeHead(502, { "content-type": "application/json" });
      res.end(JSON.stringify({ ok: false, error: { code: "UPSTREAM_UNREACHABLE", message: String(err) } }));
    });
    upstream.end(body);
  });
});
server.listen(Number(listenPort), listenHost, () => {
  console.log(`tls-proxy listening https://${listen} -> http://${target}`);
});
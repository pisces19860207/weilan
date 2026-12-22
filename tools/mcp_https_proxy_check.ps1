# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
# M6-MCP-02：本机自签 TLS 代理验收脚本（启动 weilan-mcp-bin + tools/mcp_tls_proxy.js，核对 200/401/403 与审计 JSONL）。
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $env:TEMP 'weilan-cargo-target\debug\weilan-mcp-bin.exe'
if (-not (Test-Path $bin)) { throw "找不到 $bin，请先在 rust/ 下 cargo build -p weilan-mcp-bin --offline" }
$node = (Get-Command node -ErrorAction Stop).Source
$tmp = Join-Path $env:TEMP ("weilan-mcp-tls-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $tmp | Out-Null
$ws = Join-Path $tmp 'workspace'
New-Item -ItemType Directory -Path $ws | Out-Null
$certPath = Join-Path $tmp 'cert.pem'
$keyPath = Join-Path $tmp 'key.pem'
$openssl = @(
  "D:\Program Files\Git\usr\bin\openssl.exe",
  "C:\Program Files\Git\usr\bin\openssl.exe",
  "D:\Program Files\Git\mingw64\bin\openssl.exe",
  "C:\Program Files\Git\mingw64\bin\openssl.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $openssl) { throw '找不到 openssl.exe（Git for Windows 自带）' }
& $openssl req -x509 -newkey rsa:2048 -nodes -days 2 `
  -keyout $keyPath -out $certPath `
  -subj '/CN=mcp.example.test' `
  -addext 'subjectAltName=DNS:mcp.example.test,IP:127.0.0.1' 2>$null
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $certPath)) { throw 'openssl 生成自签证书失败' }

$backendPort = 18787
$proxyPort = 19443
$token = 'weilan-test-token-123'
$backend = Start-Process -FilePath $bin -PassThru -WindowStyle Hidden -ArgumentList @(
  '--workspace', $ws, '--http', "127.0.0.1:$backendPort", '--token', $token,
  '--allow-origin', 'https://mcp.example.test', '--allow-host', 'mcp.example.test'
)
$proxyScript = Join-Path $repo 'tools\mcp_tls_proxy.js'
$proxy = Start-Process -FilePath $node -PassThru -WindowStyle Hidden -ArgumentList @(
  $proxyScript, '--listen', "127.0.0.1:$proxyPort", '--target', "127.0.0.1:$backendPort",
  '--cert', $certPath, '--key', $keyPath
)
try {
  Start-Sleep -Seconds 2
  if ($backend.HasExited) { throw "weilan-mcp-bin 提前退出：$($backend.ExitCode)" }
  if ($proxy.HasExited) { throw "tls proxy 提前退出：$($proxy.ExitCode)" }
  $script = @'
const https = require("https");
const port = Number(process.argv[2]);
const token = process.argv[3];
const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} });
function call(headers) {
  return new Promise((resolve, reject) => {
    const req = https.request({ host: "127.0.0.1", port, path: "/mcp", method: "POST", rejectUnauthorized: false,
      headers: Object.assign({ "content-type": "application/json", "content-length": Buffer.byteLength(body) }, headers) }, (res) => {
      let data = ""; res.on("data", (c) => data += c); res.on("end", () => resolve({ status: res.statusCode, body: data }));
    });
    req.on("error", reject); req.write(body); req.end();
  });
}
(async () => {
  const okHost = "mcp.example.test";
  const okOrigin = "https://mcp.example.test";
  const cases = {
    valid: await call({ host: okHost, origin: okOrigin, authorization: "Bearer " + token }),
    missing_token: await call({ host: okHost, origin: okOrigin }),
    bad_token: await call({ host: okHost, origin: okOrigin, authorization: "Bearer wrong-token-123" }),
    bad_origin: await call({ host: okHost, origin: "https://evil.example", authorization: "Bearer " + token }),
    bad_host: await call({ host: "evil.example", origin: okOrigin, authorization: "Bearer " + token }),
  };
  const checks = [
    ["valid", 200], ["missing_token", 401], ["bad_token", 401], ["bad_origin", 403], ["bad_host", 403],
  ];
  for (const [name, expect] of checks) {
    const got = cases[name].status;
    console.log(`${name}: ${got} ${cases[name].body.slice(0, 120)}`);
    if (got !== expect) { console.error(`FAIL ${name}: expected ${expect}, got ${got}`); process.exit(1); }
  }
  if (!cases.valid.body.includes("weilan-mcp")) { console.error("valid response missing serverInfo"); process.exit(1); }
  console.log("TLS_PROXY_CHECK_OK");
})().catch((err) => { console.error(err); process.exit(1); });
'@
  $js = Join-Path $tmp 'client.js'
  Set-Content -Path $js -Value $script -Encoding utf8
  & $node $js $proxyPort $token
  if ($LASTEXITCODE -ne 0) { throw "TLS 代理验收失败（exit=$LASTEXITCODE）" }
  $audit = Join-Path $ws 'audit\audit.jsonl'
  if (Test-Path $audit) {
    $lines = Get-Content $audit
    "audit_lines=$($lines.Count)"
    $lines | Select-String -Pattern '"code":"(HTTP_[A-Z_]+|FORBIDDEN_[A-Z_]+|UNAUTHORIZED|MISSING_TOKEN)"' -AllMatches | ForEach-Object { $_.Line.Substring(0, [Math]::Min(160, $_.Line.Length)) } | Select-Object -First 6
  }
} finally {
  if ($proxy -and -not $proxy.HasExited) { Stop-Process -Id $proxy.Id -Force -ErrorAction SilentlyContinue }
  if ($backend -and -not $backend.HasExited) { Stop-Process -Id $backend.Id -Force -ErrorAction SilentlyContinue }
  Start-Sleep -Milliseconds 300
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
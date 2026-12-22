# 微澜 MCP 远程访问部署样例（HTTPS 终止反向代理）

> **weilan-mcp 未内置 TLS**：`--http` 只提供明文 HTTP。远程使用必须由前置反向代理终止 HTTPS，
> 上游只监听回环地址，并保留 token 与 Host/Origin 白名单。

## 1. 上游启动（只监听回环，登记公网域名白名单）

```bash
weilan-mcp-bin \
  --workspace /var/lib/weilan-mcp/workspace \
  --http 127.0.0.1:8787 \
  --token "$(cat /etc/weilan-mcp/token)" \
  --allow-origin https://mcp.example.com \
  --allow-host mcp.example.com \
  --port-file /run/weilan-mcp/port.json
```

- `--token` 至少 8 字符，建议用 `--token-file` 放在权限 `600` 的文件里。
- 不需要 `--allow-lan`：上游只绑定回环，公网入口由反向代理承担。
- `port.json` 只含 host/port/pid，不含 token。

## 2. nginx（HTTPS 终止）

```nginx
server {
    listen 443 ssl http2;
    server_name mcp.example.com;

    ssl_certificate     /etc/letsencrypt/live/mcp.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/mcp.example.com/privkey.pem;
    ssl_protocols TLSv1.2 TLSv1.3;

    # 不要把 /workspace 或 /audit 暴露出去，只反代 MCP HTTP 入口。
    location = /mcp {
        proxy_pass http://127.0.0.1:8787/;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header Origin $http_origin;
        proxy_set_header Authorization $http_authorization;
        proxy_set_header X-Forwarded-For $remote_addr;
        client_max_body_size 16m;
    }

    location / { return 404; }
}
```

- 上游 `--allow-host` 必须包含 `mcp.example.com`（nginx 保留了原始 Host）。
- `Origin` 只在客户端发送时由客户端控制；浏览器场景把 `--allow-origin` 写成实际前端来源。
- 拒绝的非白名单 Host/Origin、缺失/错误 token 由上游返回 401/403，并写入 `audit/audit.jsonl`。

## 3. Caddy（更简写法）

```caddyfile
mcp.example.com {
    handle /mcp* {
        reverse_proxy 127.0.0.1:8787 {
            header_up Host {host}
            header_up Origin {header.Origin}
        }
    }
    respond 404
}
```

## 4. 本机验收代理

`tools/mcp_tls_proxy.js` + `tools/mcp_https_proxy_check.ps1` 用自签证书搭一个 TLS 终止代理，
实测缺失/错误 token、非白名单 Host/Origin 被拒，正常调用成功。验收路径（nginx/Caddy）与其等价，
差异只在证书来源。

## 5. 备选：SSH 隧道 / Tailscale（不暴露公网端口）

```bash
# 本机 8787 只绑回环，远端通过 SSH 转发
ssh -N -L 8787:127.0.0.1:8787 author@server
# 本机客户端连接 http://127.0.0.1:8787，仍需 Bearer token
```

Tailscale 同理：绑定 `100.x.y.z` 时启动上游需加 `--allow-lan --allow-host <tailscale-host>:8787 --allow-origin https://<tailscale-host>:8787`，
并确保 ACL 只放行作者设备；链路加密由 Tailscale 提供，MCP 自身仍是明文 HTTP。
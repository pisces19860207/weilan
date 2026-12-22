// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的三种传输（M6）。
//!
//! 本文件职责：`Transport` 抽象、stdio 传输（stdout 只走协议、日志走 stderr）、本机回环 HTTP 与显式开启的
//! 局域网/远程 HTTP 传输（JSON-RPC over HTTP，token + Host/Origin 校验、无 CORS 通配、拒绝 0.0.0.0）。
//! 口径：三种传输共用同一 `McpServer` / `ToolRouter` / 路径白名单 / patch 校验 / 审计日志；
//! 不引第三方 TLS 库，因此 HTTP 未做 TLS——远程部署必须经反向代理 / Tailscale / SSH 隧道；
//! 局域网/远程 HTTP 默认关闭，必须显式开启并提供来源白名单。
//! 依赖边界：std 网络与 IO + world-core（JSON / 时间 / sha256）+ 本 crate server/audit/workspace。

use crate::McpError;
use crate::audit::{AuditEntry, AuditLog};
use crate::server::{McpServer, jsonrpc_error};
use crate::workspace::Workspace;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;
use world_core::Json;

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;

/// 每次请求的来源上下文，供 `McpServer` 审计记录使用。
#[derive(Debug, Clone)]
pub struct RequestContext {
    pub transport: String,
    pub peer: String,
    pub origin: Option<String>,
}

impl RequestContext {
    pub fn new(transport: &str, peer: &str, origin: Option<String>) -> Self {
        Self {
            transport: transport.to_string(),
            peer: peer.to_string(),
            origin,
        }
    }
}

pub trait Transport {
    fn serve(&mut self, server: &McpServer) -> Result<(), McpError>;
}

// ---------------- stdio ----------------

#[derive(Debug, Default)]
pub struct StdioTransport;

impl StdioTransport {
    pub fn new() -> Self {
        Self
    }

    /// 逐行读取 JSON-RPC 消息并写回响应；日志绝不写 stdout。
    pub fn serve_io<R: BufRead, W: Write>(
        server: &McpServer,
        mut reader: R,
        mut writer: W,
        ctx: &RequestContext,
    ) -> Result<u64, McpError> {
        let mut handled = 0u64;
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line)?;
            if read == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            handled += 1;
            let response = match world_core::json::parse_str(trimmed) {
                Ok(message) => server.handle_message(&message, ctx),
                Err(err) => Some(jsonrpc_error(
                    &Json::Null,
                    -32700,
                    &format!("Parse error: {err}"),
                )),
            };
            if let Some(response) = response {
                writeln!(writer, "{}", response.to_json_string())?;
                writer.flush()?;
            }
        }
        Ok(handled)
    }
}

impl Transport for StdioTransport {
    fn serve(&mut self, server: &McpServer) -> Result<(), McpError> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let ctx = RequestContext::new("stdio", "stdio", None);
        Self::serve_io(server, BufReader::new(stdin.lock()), stdout.lock(), &ctx).map(|_| ())
    }
}

// ---------------- HTTP ----------------

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub host: String,
    pub port: u16,
    pub allow_lan: bool,
    pub token: String,
    pub allowed_hosts: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub port_file: Option<PathBuf>,
}

impl HttpConfig {
    pub fn loopback(host: &str, port: u16, token: String) -> Self {
        Self {
            host: host.to_string(),
            port,
            allow_lan: false,
            token,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            port_file: None,
        }
    }

    pub fn validate(&self) -> Result<(), McpError> {
        let host = self.host.trim();
        if host.is_empty() || host == "*" {
            return Err(McpError::invalid_params("HTTP 绑定地址不能为空或通配"));
        }
        if host == "0.0.0.0" || host == "::" || host == "[::]" {
            return Err(McpError::new(
                "HTTP_BIND_FORBIDDEN",
                "拒绝绑定 0.0.0.0 / ::（必须显式指定本机回环地址；局域网用私有地址 + allow_lan + 来源白名单）",
            ));
        }
        let is_loopback = is_loopback_host(host);
        if !is_loopback && !self.allow_lan {
            return Err(McpError::new(
                "HTTP_LAN_DISABLED",
                format!("绑定非回环地址 {host} 必须显式开启 --allow-lan 并提供来源白名单"),
            ));
        }
        if self.token.trim().len() < 8 {
            return Err(McpError::invalid_params(
                "HTTP 模式必须提供至少 8 字符的本地 token",
            ));
        }
        if self.allow_lan && self.allowed_origins.is_empty() {
            return Err(McpError::invalid_params(
                "局域网/远程 HTTP 必须配置 --allow-origin 来源白名单",
            ));
        }
        Ok(())
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "[::1]" | "localhost")
}

pub struct HttpTransport {
    listener: TcpListener,
    config: HttpConfig,
    local_addr: SocketAddr,
    allowed_hosts: Vec<String>,
    allowed_origins: Vec<String>,
    audit: AuditLog,
}

impl HttpTransport {
    pub fn bind(mut config: HttpConfig, workspace: &Workspace) -> Result<Self, McpError> {
        config.validate()?;
        let host = config.host.trim().to_string();
        let listener = TcpListener::bind((host.as_str(), config.port)).map_err(|err| {
            McpError::new(
                "HTTP_BIND_FAILED",
                format!("绑定 {host}:{} 失败：{err}", config.port),
            )
        })?;
        let local_addr = listener.local_addr()?;
        config.port = local_addr.port();
        listener.set_nonblocking(true)?;

        let mut allowed_hosts: Vec<String> = config.allowed_hosts.clone();
        let port = config.port;
        if is_loopback_host(&host) {
            for name in ["127.0.0.1", "localhost", "::1"] {
                allowed_hosts.push(format!("{name}:{port}"));
                allowed_hosts.push(name.to_string());
                allowed_hosts.push(format!("[{name}]:{port}"));
                allowed_hosts.push(format!("[{name}]"));
            }
        } else {
            allowed_hosts.push(format!("{host}:{port}"));
            allowed_hosts.push(host.clone());
        }
        allowed_hosts.sort();
        allowed_hosts.dedup();

        let mut allowed_origins = config.allowed_origins.clone();
        if is_loopback_host(&host) {
            for name in ["127.0.0.1", "localhost", "[::1]"] {
                allowed_origins.push(format!("http://{name}:{port}"));
            }
        }
        allowed_origins.sort();
        allowed_origins.dedup();
        if config.allow_lan && allowed_origins.is_empty() {
            return Err(McpError::invalid_params(
                "局域网/远程 HTTP 必须配置 --allow-origin 来源白名单",
            ));
        }

        if let Some(port_file) = &config.port_file {
            if let Some(parent) = port_file.parent() {
                fs::create_dir_all(parent)?;
            }
            let info = Json::object(vec![
                ("service", Json::from("weilan-mcp")),
                (
                    "transport",
                    Json::from(if config.allow_lan {
                        "http-lan"
                    } else {
                        "http-loopback"
                    }),
                ),
                ("host", Json::from(host.clone())),
                ("port", Json::from(u64::from(port))),
                ("pid", Json::from(std::process::id() as u64)),
                ("loopback_only", Json::from(!config.allow_lan)),
                ("tls", Json::from(false)),
            ]);
            fs::write(port_file, info.to_json_string())?;
        }

        Ok(Self {
            listener,
            config,
            local_addr,
            allowed_hosts,
            allowed_origins,
            audit: AuditLog::at(workspace),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn config(&self) -> &HttpConfig {
        &self.config
    }

    pub fn token(&self) -> &str {
        &self.config.token
    }

    /// 处理最多 `max_requests` 个连接（None 表示持续服务，直到进程退出）。
    pub fn serve_requests(
        &self,
        server: &McpServer,
        max_requests: Option<usize>,
    ) -> Result<(), McpError> {
        let mut handled = 0usize;
        loop {
            if max_requests.is_some_and(|max| handled >= max) {
                break;
            }
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    handled += 1;
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                    let _ = self.handle_connection(server, stream, peer);
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(err) => {
                    return Err(McpError::new("HTTP_ACCEPT_FAILED", err.to_string()));
                }
            }
        }
        Ok(())
    }

    fn transport_name(&self) -> &'static str {
        if self.config.allow_lan {
            "http-lan"
        } else {
            "http-loopback"
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn reject(
        &self,
        stream: &mut TcpStream,
        peer: SocketAddr,
        status: u16,
        reason: &str,
        code: &str,
        detail: &str,
        origin: Option<&str>,
    ) {
        self.audit.record(&AuditEntry {
            transport: self.transport_name().to_string(),
            peer: peer.to_string(),
            origin: origin.map(str::to_string),
            action: "http:request".to_string(),
            patch_id: None,
            outcome: "error".to_string(),
            code: code.to_string(),
            detail: detail.chars().take(200).collect(),
        });
        let body = Json::object(vec![
            ("ok", Json::from(false)),
            (
                "error",
                Json::object(vec![
                    ("code", Json::from(code)),
                    ("message", Json::from(detail)),
                ]),
            ),
        ])
        .to_json_string();
        let _ = write_http_response(stream, status, reason, &body, &[]);
    }

    fn handle_connection(
        &self,
        server: &McpServer,
        mut stream: TcpStream,
        peer: SocketAddr,
    ) -> Result<(), McpError> {
        // Windows 上从非阻塞 listener accept 的 socket 可能继承非阻塞属性；
        // 反代/分片写入时 headers 与 body 可能分两个 TCP 包到达，必须改回阻塞读，
        // 否则第二次 read 立即 WouldBlock 被误判为 HTTP_BAD_REQUEST。
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let Some(request) = read_http_request(&mut stream) else {
            self.reject(
                &mut stream,
                peer,
                400,
                "Bad Request",
                "HTTP_BAD_REQUEST",
                "无法解析 HTTP 请求",
                None,
            );
            return Ok(());
        };
        let origin = request.headers.get("origin").cloned();
        let origin_ref = origin.as_deref();

        // CORS 预检：仅对白名单 Origin 回应精确 Origin，绝不输出通配。
        if request.method == "OPTIONS" {
            let Some(origin_value) = origin_ref else {
                self.reject(
                    &mut stream,
                    peer,
                    403,
                    "Forbidden",
                    "FORBIDDEN_ORIGIN",
                    "OPTIONS 预检缺少 Origin 或 Origin 不在白名单",
                    None,
                );
                return Ok(());
            };
            if !self
                .allowed_origins
                .iter()
                .any(|allowed| allowed == origin_value)
            {
                self.reject(
                    &mut stream,
                    peer,
                    403,
                    "Forbidden",
                    "FORBIDDEN_ORIGIN",
                    "Origin 不在白名单",
                    Some(origin_value),
                );
                return Ok(());
            }
            let cors = vec![
                ("Access-Control-Allow-Origin", origin_value.to_string()),
                ("Access-Control-Allow-Methods", "POST, OPTIONS".to_string()),
                (
                    "Access-Control-Allow-Headers",
                    "Authorization, Content-Type, X-Weilan-Token".to_string(),
                ),
                ("Access-Control-Max-Age", "600".to_string()),
                ("Vary", "Origin".to_string()),
            ];
            let _ = write_http_response(&mut stream, 204, "No Content", "", &cors);
            return Ok(());
        }

        // Host 校验：默认必须是本机回环 host；局域网模式按白名单 host。
        let host_header = request.headers.get("host").cloned().unwrap_or_default();
        let host_lower = host_header.to_ascii_lowercase();
        let host_ok = self
            .allowed_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host_lower.trim()));
        if !host_ok {
            self.reject(
                &mut stream,
                peer,
                403,
                "Forbidden",
                "FORBIDDEN_HOST",
                "Host 不在白名单（回环模式只接受 127.0.0.1 / localhost / [::1]）",
                origin_ref,
            );
            return Ok(());
        }

        // Origin 校验：浏览器跨源请求携带 Origin 时必须在白名单内；无 Origin（curl 等本机工具）允许。
        if let Some(origin_value) = origin_ref {
            if !self
                .allowed_origins
                .iter()
                .any(|allowed| allowed == origin_value)
            {
                self.reject(
                    &mut stream,
                    peer,
                    403,
                    "Forbidden",
                    "FORBIDDEN_ORIGIN",
                    "Origin 不在白名单",
                    Some(origin_value),
                );
                return Ok(());
            }
        }

        // 鉴权：Authorization: Bearer <token> 或 X-Weilan-Token: <token>。
        let supplied = request
            .headers
            .get("authorization")
            .and_then(|value| {
                value
                    .strip_prefix("Bearer ")
                    .or_else(|| value.strip_prefix("bearer "))
            })
            .map(str::trim)
            .or_else(|| request.headers.get("x-weilan-token").map(|v| v.trim()))
            .unwrap_or("");
        if supplied.is_empty()
            || !constant_time_eq(supplied.as_bytes(), self.config.token.as_bytes())
        {
            self.reject(
                &mut stream,
                peer,
                401,
                "Unauthorized",
                "UNAUTHORIZED",
                "缺少或错误的本地 token",
                origin_ref,
            );
            return Ok(());
        }

        let cors_headers: Vec<(&'static str, String)> = origin_ref
            .map(|value| {
                vec![
                    ("Access-Control-Allow-Origin", value.to_string()),
                    ("Vary", "Origin".to_string()),
                ]
            })
            .unwrap_or_default();

        if request.method == "GET" && request.path == "/healthz" {
            let body = Json::object(vec![
                ("ok", Json::from(true)),
                ("service", Json::from("weilan-mcp")),
                ("transport", Json::from(self.transport_name())),
                ("loopback_only", Json::from(!self.config.allow_lan)),
            ])
            .to_json_string();
            let _ = write_http_response(&mut stream, 200, "OK", &body, &cors_headers);
            return Ok(());
        }
        if request.method != "POST" || request.path != "/mcp" {
            self.reject(
                &mut stream,
                peer,
                404,
                "Not Found",
                "HTTP_NOT_FOUND",
                "仅支持 POST /mcp 与 GET /healthz",
                origin_ref,
            );
            return Ok(());
        }
        if request.body.len() > MAX_HTTP_BODY_BYTES {
            self.reject(
                &mut stream,
                peer,
                413,
                "Payload Too Large",
                "HTTP_TOO_LARGE",
                "请求体超过 2 MiB 上限",
                origin_ref,
            );
            return Ok(());
        }
        let message =
            match world_core::json::parse_str(String::from_utf8_lossy(&request.body).trim()) {
                Ok(value) => value,
                Err(err) => {
                    let response =
                        jsonrpc_error(&Json::Null, -32700, &format!("Parse error: {err}"));
                    let _ = write_http_response(
                        &mut stream,
                        200,
                        "OK",
                        &response.to_json_string(),
                        &cors_headers,
                    );
                    return Ok(());
                }
            };
        let ctx = RequestContext::new(self.transport_name(), &peer.to_string(), origin.clone());
        match server.handle_message(&message, &ctx) {
            Some(response) => {
                let _ = write_http_response(
                    &mut stream,
                    200,
                    "OK",
                    &response.to_json_string(),
                    &cors_headers,
                );
            }
            None => {
                let _ = write_http_response(&mut stream, 202, "Accepted", "", &cors_headers);
            }
        }
        Ok(())
    }
}

impl Transport for HttpTransport {
    fn serve(&mut self, server: &McpServer) -> Result<(), McpError> {
        self.serve_requests(server, None)
    }
}

struct HttpRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    let mut buffer: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_subslice(&buffer, b"\r\n\r\n") {
            break pos + 4;
        }
        if buffer.len() > MAX_HTTP_HEADER_BYTES {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    };
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_target = parts.next()?.to_string();
    let path = raw_target.split('?').next().unwrap_or("/").to_string();
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_HTTP_BODY_BYTES {
        // 交给上层报 413（仍先返回一个超大 body 标记请求）。
        return Some(HttpRequest {
            method,
            path,
            headers,
            body: vec![0u8; MAX_HTTP_BODY_BYTES + 1],
        });
    }
    let mut body = buffer[header_end..].to_vec();
    while body.len() < content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    body.truncate(content_length);
    Some(HttpRequest {
        method,
        path,
        headers,
        body,
    })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &str,
    extra_headers: &[(&str, String)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in extra_headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;

    fn temp_ws(tag: &str) -> (Workspace, PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-transport-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).unwrap();
        (ws, dir)
    }

    #[test]
    fn http_config_rejects_wildcard_and_lan_without_whitelist() {
        let mut cfg = HttpConfig::loopback("0.0.0.0", 0, "token-123456".to_string());
        assert_eq!(cfg.validate().unwrap_err().code, "HTTP_BIND_FORBIDDEN");
        cfg.host = "::".to_string();
        assert_eq!(cfg.validate().unwrap_err().code, "HTTP_BIND_FORBIDDEN");
        let lan = HttpConfig {
            host: "192.168.1.10".to_string(),
            port: 0,
            allow_lan: true,
            token: "token-123456".to_string(),
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            port_file: None,
        };
        assert!(lan.validate().is_err());
        let no_lan = HttpConfig {
            allow_lan: false,
            ..lan.clone()
        };
        assert_eq!(no_lan.validate().unwrap_err().code, "HTTP_LAN_DISABLED");
        let short_token = HttpConfig::loopback("127.0.0.1", 0, "short".to_string());
        assert!(short_token.validate().is_err());
        let good = HttpConfig::loopback("127.0.0.1", 0, "token-123456".to_string());
        assert!(good.validate().is_ok());
    }

    fn raw_http(addr: SocketAddr, request: &str) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[test]
    fn http_rejects_missing_token_bad_host_bad_origin_and_allows_valid() {
        let (ws, dir) = temp_ws("http");
        let server = McpServer::new(ws.clone());
        let cfg = HttpConfig::loopback("127.0.0.1", 0, "secret-token-123".to_string());
        let transport = HttpTransport::bind(cfg, &ws).unwrap();
        let addr = transport.local_addr();
        let token = transport.token().to_string();
        let port = addr.port();
        let server = std::sync::Arc::new(server);
        let transport = std::sync::Arc::new(transport);
        let server_clone = server.clone();
        let transport_clone = transport.clone();
        let handle = std::thread::spawn(move || {
            transport_clone
                .serve_requests(&server_clone, Some(5))
                .unwrap();
        });
        // 等端口就绪（已绑定）
        let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}";
        let make = |host: &str, token_line: &str, origin_line: &str| {
            format!(
                "POST /mcp HTTP/1.1\r\nHost: {host}\r\n{token_line}{origin_line}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        };
        // 1) 缺 token → 401
        let resp = raw_http(addr, &make(&format!("127.0.0.1:{port}"), "", ""));
        assert!(resp.starts_with("HTTP/1.1 401"), "resp={resp}");
        // 2) 错误 Host → 403
        let resp = raw_http(
            addr,
            &make(
                &format!("evil.example:{port}"),
                &format!("Authorization: Bearer {token}\r\n"),
                "",
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
        assert!(resp.contains("FORBIDDEN_HOST"));
        // 3) 草稿 Origin 不在白名单 → 403
        let resp = raw_http(
            addr,
            &make(
                &format!("127.0.0.1:{port}"),
                &format!("Authorization: Bearer {token}\r\n"),
                "Origin: http://evil.example\r\n",
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
        assert!(resp.contains("FORBIDDEN_ORIGIN"));
        // 4) 正常调用 → 200 且无 CORS 通配
        let resp = raw_http(
            addr,
            &make(
                &format!("127.0.0.1:{port}"),
                &format!("Authorization: Bearer {token}\r\n"),
                "",
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
        assert!(resp.contains("\"serverInfo\""));
        let lower = resp.to_ascii_lowercase();
        assert!(!lower.contains("access-control-allow-origin: *"));
        // 5) OPTIONS 白名单 Origin → 204 精确回显
        let resp = raw_http(
            addr,
            &format!(
                "OPTIONS /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nAccess-Control-Request-Method: POST\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
        assert!(resp.starts_with("HTTP/1.1 204"), "resp={resp}");
        assert!(resp.contains(&format!(
            "Access-Control-Allow-Origin: http://127.0.0.1:{port}"
        )));
        handle.join().unwrap();
        // 拒绝记录已写审计
        let audit = AuditLog::at(&ws);
        let entries = audit.read_all();
        assert!(
            entries
                .iter()
                .any(|e| e.get("code").and_then(Json::as_str) == Some("UNAUTHORIZED"))
        );
        assert!(
            entries
                .iter()
                .any(|e| e.get("code").and_then(Json::as_str) == Some("FORBIDDEN_HOST"))
        );
        assert!(
            entries
                .iter()
                .any(|e| e.get("code").and_then(Json::as_str) == Some("FORBIDDEN_ORIGIN"))
        );
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn stdio_io_only_writes_protocol_to_stdout() {
        let (ws, dir) = temp_ws("stdio");
        let server = McpServer::new(ws);
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"resources/list\"}\n";
        let mut output: Vec<u8> = Vec::new();
        let ctx = RequestContext::new("stdio", "stdio", None);
        let handled =
            StdioTransport::serve_io(&server, input.as_bytes(), &mut output, &ctx).unwrap();
        assert_eq!(handled, 3);
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "通知不应产生响应：{text}");
        for line in lines {
            let value = world_core::json::parse_str(line).unwrap();
            assert_eq!(value.get("jsonrpc").and_then(Json::as_str), Some("2.0"));
        }
        crate::util::remove_dir_best_effort(&dir);
    }
}

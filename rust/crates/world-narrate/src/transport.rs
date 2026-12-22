// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! HTTP 传输抽象与 M4 纯 std 实现。
//!
//! - [`HttpTransport`]：可注入 mock（单测直接返回响应/SSE/超时/断网）；
//! - [`StdHttpTransport`]：只支持 `http://`（HTTP/1.1，Content-Length 与最小 chunked 解码），
//!   用于本地回环 / Ollama / LM Studio；
//! - `https://` 明确返回 [`TransportError::UnsupportedScheme`]，不静默降级、不引第三方 TLS；
//!   真实 Android 云端 HTTPS 由平台网络栈或后续 ADR 提供（M4 未验证）。
#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 取消标记（可在任意线程置位；后端每次尝试前与传输循环中检查）。
#[derive(Debug, Clone, Default)]
pub struct CancelFlag {
    flag: Arc<AtomicBool>,
}

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// 一次 HTTP 请求（`Debug` 会脱敏鉴权头，避免密钥进入日志）。
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_seconds: u64,
}

impl HttpRequest {
    pub fn new(method: &str, url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: method.to_string(),
            url: url.into(),
            headers: Vec::new(),
            body,
            timeout_seconds: 30,
        }
    }

    pub fn with_header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_string(), value.into()));
        self
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let redacted: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let lower = k.to_ascii_lowercase();
                let sensitive = lower == "authorization"
                    || lower == "proxy-authorization"
                    || lower == "x-api-key"
                    || lower == "api-key";
                if sensitive {
                    (k.clone(), "<redacted>".to_string())
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &redacted)
            .field("body_len", &self.body.len())
            .field("timeout_seconds", &self.timeout_seconds)
            .finish()
    }
}

/// HTTP 响应。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn json(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![(
                "content-type".to_string(),
                "application/json; charset=utf-8".to_string(),
            )],
            body: body.into().into_bytes(),
        }
    }

    pub fn sse(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![(
                "content-type".to_string(),
                "text/event-stream; charset=utf-8".to_string(),
            )],
            body: body.into().into_bytes(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn content_type(&self) -> String {
        self.header("content-type")
            .unwrap_or("")
            .to_ascii_lowercase()
    }

    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

/// 传输层错误（与 HTTP 状态码分开：状态码是成功收到的响应）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    UnsupportedScheme(String),
    Unreachable(String),
    Timeout,
    Cancelled,
    Protocol(String),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedScheme(_) => write!(f, "不支持的传输协议"),
            Self::Unreachable(_) => write!(f, "无法连接服务"),
            Self::Timeout => write!(f, "连接超时"),
            Self::Cancelled => write!(f, "请求已取消"),
            Self::Protocol(_) => write!(f, "响应协议错误"),
        }
    }
}

impl std::error::Error for TransportError {}

/// 可注入 HTTP 传输接口。
pub trait HttpTransport: Send + Sync {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError>;
}

/// 纯 std HTTP/1.1 传输（仅 `http://`）。
#[derive(Debug, Clone)]
pub struct StdHttpTransport {
    /// 读取轮询间隔（毫秒），用于在等待响应时检查取消标记。
    pub poll_interval_ms: u64,
}

impl Default for StdHttpTransport {
    fn default() -> Self {
        Self {
            poll_interval_ms: 100,
        }
    }
}

struct ParsedUrl {
    host: String,
    port: u16,
    path: String,
}

fn parse_http_url(url: &str) -> Result<ParsedUrl, TransportError> {
    if let Some(rest) = url.strip_prefix("https://") {
        let _ = rest;
        return Err(TransportError::UnsupportedScheme(
            "M4 纯 std 传输仅支持 http://；https 需平台传输层".to_string(),
        ));
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return Err(TransportError::UnsupportedScheme(
            "只支持 http:// 地址".to_string(),
        ));
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || authority.contains(char::is_whitespace) {
        return Err(TransportError::Unreachable("URL 主机为空".to_string()));
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 字面量：[::1]:8080
        let Some(end) = stripped.find(']') else {
            return Err(TransportError::Unreachable("IPv6 主机格式错误".to_string()));
        };
        let host = stripped[..end].to_string();
        let tail = &stripped[end + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| TransportError::Unreachable("端口格式错误".to_string()))?
        } else {
            80
        };
        (host, port)
    } else if let Some((host, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| TransportError::Unreachable("端口格式错误".to_string()))?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };
    Ok(ParsedUrl { host, port, path })
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, TransportError> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    loop {
        let Some(line_end) = find_subslice(&body[cursor..], b"\r\n") else {
            return Err(TransportError::Protocol("chunked 编码缺少行尾".to_string()));
        };
        let size_line = String::from_utf8_lossy(&body[cursor..cursor + line_end]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| TransportError::Protocol("chunk 长度非法".to_string()))?;
        cursor += line_end + 2;
        if size == 0 {
            break;
        }
        if cursor + size > body.len() {
            return Err(TransportError::Protocol("chunk 数据不完整".to_string()));
        }
        out.extend_from_slice(&body[cursor..cursor + size]);
        cursor += size;
        if body.get(cursor..cursor + 2) != Some(&b"\r\n"[..]) {
            return Err(TransportError::Protocol("chunk 结束符缺失".to_string()));
        }
        cursor += 2;
    }
    Ok(out)
}

impl HttpTransport for StdHttpTransport {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let parsed = parse_http_url(&request.url)?;
        let timeout = Duration::from_secs(request.timeout_seconds.max(1));
        let deadline = Instant::now() + timeout;

        let addrs: Vec<_> = (parsed.host.as_str(), parsed.port)
            .to_socket_addrs()
            .map_err(|err| TransportError::Unreachable(format!("DNS 解析失败：{err}")))?
            .collect();
        if addrs.is_empty() {
            return Err(TransportError::Unreachable("没有可用地址".to_string()));
        }
        let mut stream = None;
        let mut last_err = String::new();
        for addr in addrs {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(TransportError::Timeout);
            }
            match TcpStream::connect_timeout(&addr, remaining.min(Duration::from_secs(10))) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(err) => last_err = err.to_string(),
            }
        }
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let Some(mut stream) = stream else {
            return Err(TransportError::Unreachable(format!("连接失败：{last_err}")));
        };
        let _ = stream.set_nodelay(true);

        let host_header = if parsed.port == 80 {
            parsed.host.clone()
        } else {
            format!("{}:{}", parsed.host, parsed.port)
        };
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\n",
            request.method, parsed.path, host_header
        );
        let mut has_connection = false;
        let mut has_content_length = false;
        for (name, value) in &request.headers {
            if name.eq_ignore_ascii_case("host") {
                continue;
            }
            if name.eq_ignore_ascii_case("connection") {
                has_connection = true;
            }
            if name.eq_ignore_ascii_case("content-length") {
                has_content_length = true;
            }
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if !has_connection {
            head.push_str("Connection: close\r\n");
        }
        if !has_content_length {
            head.push_str(&format!("Content-Length: {}\r\n", request.body.len()));
        }
        head.push_str("\r\n");
        let mut payload = head.into_bytes();
        payload.extend_from_slice(&request.body);

        let write_deadline = deadline.saturating_duration_since(Instant::now());
        if write_deadline.is_zero() {
            return Err(TransportError::Timeout);
        }
        let _ = stream.set_write_timeout(Some(write_deadline.max(Duration::from_millis(1))));
        stream
            .write_all(&payload)
            .map_err(|err| TransportError::Unreachable(format!("发送失败：{err}")))?;
        let _ = stream.flush();

        let poll = Duration::from_millis(self.poll_interval_ms.max(1));
        let mut raw = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TransportError::Timeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            let _ =
                stream.set_read_timeout(Some(poll.min(remaining).max(Duration::from_millis(1))));
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => raw.extend_from_slice(&chunk[..n]),
                Err(err)
                    if err.kind() == ErrorKind::WouldBlock || err.kind() == ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => {
                    if cancel.is_cancelled() {
                        return Err(TransportError::Cancelled);
                    }
                    return Err(TransportError::Unreachable(format!("读取失败：{err}")));
                }
            }
        }
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let Some(header_end) = find_subslice(&raw, b"\r\n\r\n") else {
            return Err(TransportError::Protocol("响应头不完整".to_string()));
        };
        let head_text = String::from_utf8_lossy(&raw[..header_end]).to_string();
        let mut lines = head_text.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let mut parts = status_line.split_whitespace();
        let _version = parts.next().unwrap_or("");
        let status = parts
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| TransportError::Protocol("状态行非法".to_string()))?;
        let mut headers = Vec::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_string(), value.trim().to_string()));
            }
        }
        let mut body = raw[header_end + 4..].to_vec();
        let header_value = |name: &str| -> Option<String> {
            headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        };
        let chunked = header_value("transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false);
        if chunked {
            body = decode_chunked(&body)?;
        } else if let Some(len) =
            header_value("content-length").and_then(|v| v.parse::<usize>().ok())
        {
            if body.len() < len {
                return Err(TransportError::Protocol("响应体不完整".to_string()));
            }
            body.truncate(len);
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// mock 传输：单测/离线验收直接注入响应、错误或断网。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockReply {
    Response(HttpResponse),
    Error(TransportError),
}

#[derive(Debug, Default)]
struct MockState {
    replies: VecDeque<MockReply>,
    requests: Vec<HttpRequest>,
}

/// 可观测的 mock 传输（记录每次请求；请求头里可能含内存态测试密钥，不对外打印）。
#[derive(Debug, Default)]
pub struct MockTransport {
    state: Mutex<MockState>,
}

impl MockTransport {
    pub fn new(replies: Vec<MockReply>) -> Self {
        Self {
            state: Mutex::new(MockState {
                replies: replies.into(),
                requests: Vec::new(),
            }),
        }
    }

    pub fn push(&self, reply: MockReply) {
        if let Ok(mut state) = self.state.lock() {
            state.replies.push_back(reply);
        }
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.state
            .lock()
            .map(|state| state.requests.clone())
            .unwrap_or_default()
    }

    pub fn request_count(&self) -> usize {
        self.state
            .lock()
            .map(|state| state.requests.len())
            .unwrap_or(0)
    }
}

impl HttpTransport for MockTransport {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| TransportError::Unreachable("mock 锁损坏".to_string()))?;
        state.requests.push(request.clone());
        match state.replies.pop_front() {
            Some(MockReply::Response(response)) => Ok(response),
            Some(MockReply::Error(err)) => Err(err),
            None => Err(TransportError::Unreachable("mock 没有更多响应".to_string())),
        }
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! LLM 接入：`LlmBackend` 抽象 + OpenAI 兼容 Chat Completions 适配（自研 JSON/SSE 解析）。
//!
//! - 非流式：`POST {api_base}/chat/completions` → JSON；
//! - 流式：`data:` 行、`[DONE]`、增量拼接、错误体解析、SSE 中断判定；
//! - 错误映射稳定语义（Unreachable/Timeout/Cancelled/HttpStatus/Unauthorized/RateLimited/
//!   InvalidResponse/UnsupportedScheme），`Display` 简短中文且不含密钥/完整 URL；
//! - 超时与重试按 profile 的 `timeout_seconds` / `retry_count`；取消后旧响应丢弃。
#![forbid(unsafe_code)]

use crate::error::LlmError;
use crate::transport::{CancelFlag, HttpRequest, HttpTransport, TransportError};
use std::collections::BTreeMap;
use world_core::Json;
use world_core::json::parse_str;
use world_core::records::ConnectionProfile;

/// 密钥解析器：只把 `secret_ref` 解析成内存中的临时凭据，不落库、不进日志。
pub trait SecretResolver: Send + Sync {
    fn resolve(&self, secret_ref: &str) -> Option<String>;
}

/// 内存密钥解析器（测试/本地使用）。
#[derive(Debug, Default, Clone)]
pub struct MemorySecretResolver {
    secrets: BTreeMap<String, String>,
}

impl MemorySecretResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, secret_ref: &str, value: &str) -> Self {
        self.secrets
            .insert(secret_ref.to_string(), value.to_string());
        self
    }

    pub fn insert(&mut self, secret_ref: &str, value: &str) {
        self.secrets
            .insert(secret_ref.to_string(), value.to_string());
    }
}

impl SecretResolver for MemorySecretResolver {
    fn resolve(&self, secret_ref: &str) -> Option<String> {
        self.secrets.get(secret_ref).cloned()
    }
}

/// 环境变量密钥解析器：`env:NAME` → 读取环境变量 `NAME`。
pub struct EnvSecretResolver;

impl SecretResolver for EnvSecretResolver {
    fn resolve(&self, secret_ref: &str) -> Option<String> {
        let name = secret_ref.strip_prefix("env:")?;
        std::env::var(name).ok().filter(|v| !v.is_empty())
    }
}

/// 采样/传输参数（由 ConnectionProfile 映射；未知字段已保留在 profile.extra 并记录映射报告）。
#[derive(Debug, Clone, PartialEq)]
pub struct LlmOptions {
    pub profile_id: Option<String>,
    pub api_base: String,
    pub model: String,
    pub secret_ref: Option<String>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub stop: Vec<String>,
    pub seed: Option<i64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_mode: Option<String>,
    pub timeout_seconds: u64,
    pub retry_count: u64,
    pub stream: bool,
}

impl Default for LlmOptions {
    fn default() -> Self {
        Self {
            profile_id: None,
            api_base: String::new(),
            model: "mock-model".to_string(),
            secret_ref: None,
            temperature: None,
            top_p: None,
            presence_penalty: None,
            frequency_penalty: None,
            stop: Vec::new(),
            seed: None,
            max_output_tokens: None,
            reasoning_mode: None,
            timeout_seconds: 30,
            retry_count: 0,
            stream: false,
        }
    }
}

impl LlmOptions {
    pub fn from_profile(profile: &ConnectionProfile, stream: bool) -> Self {
        Self {
            profile_id: Some(profile.profile_id.clone()),
            api_base: profile.api_base.clone(),
            model: profile.model.clone(),
            secret_ref: profile.secret_ref.clone(),
            temperature: profile.temperature,
            top_p: profile.top_p,
            presence_penalty: profile.presence_penalty,
            frequency_penalty: profile.frequency_penalty,
            stop: profile.stop.clone(),
            seed: profile.seed,
            max_output_tokens: profile.max_output_tokens,
            reasoning_mode: profile.reasoning_mode.clone(),
            timeout_seconds: profile.timeout_seconds.unwrap_or(30),
            retry_count: profile.retry_count.unwrap_or(0),
            stream,
        }
    }
}

/// 一次生成请求。
#[derive(Clone)]
pub struct LlmRequest {
    pub messages: Vec<(String, String)>,
    pub options: LlmOptions,
    pub cancel: CancelFlag,
}

impl std::fmt::Debug for LlmRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmRequest")
            .field("model", &self.options.model)
            .field("messages_count", &self.messages.len())
            .field("stream", &self.options.stream)
            .finish()
    }
}

impl LlmRequest {
    /// 构造带 system 前缀的请求（默认 mock 选项，测试/摘要用）。
    pub fn new(system: String, messages: Vec<(String, String)>) -> Self {
        let mut all = Vec::with_capacity(messages.len() + 1);
        all.push(("system".to_string(), system));
        all.extend(messages);
        Self {
            messages: all,
            options: LlmOptions::default(),
            cancel: CancelFlag::new(),
        }
    }

    pub fn with_options(mut self, options: LlmOptions) -> Self {
        self.options = options;
        self
    }

    pub fn with_cancel(mut self, cancel: CancelFlag) -> Self {
        self.cancel = cancel;
        self
    }
}

/// token 用量（若服务端返回）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LlmUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

/// 生成结果。
#[derive(Debug, Clone, PartialEq)]
pub struct LlmResponse {
    pub text: String,
    pub model: Option<String>,
    pub finish_reason: Option<String>,
    pub usage: Option<LlmUsage>,
    pub streamed: bool,
    pub delta_count: usize,
}

/// LLM 后端接口（mock 与真实 OpenAI 兼容实现共用）。
pub trait LlmBackend: Send + Sync {
    fn generate(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError>;

    /// 流式生成：每个增量调用 `sink`；默认实现退化为非流式一次性回调。
    fn generate_streaming(
        &self,
        request: &LlmRequest,
        sink: &mut dyn FnMut(&str),
    ) -> Result<LlmResponse, LlmError> {
        let response = self.generate(request)?;
        sink(&response.text);
        Ok(response)
    }
}

/// Mock LLM 后端：按队列返回预置文本/错误，便于测试断网/超时/401/429/取消/重试。
#[derive(Debug, Default)]
pub struct MockLlmBackend {
    state: std::sync::Mutex<MockLlmState>,
}

#[derive(Debug, Default)]
struct MockLlmState {
    replies: std::collections::VecDeque<Result<String, LlmError>>,
    requests: Vec<LlmRequest>,
}

impl MockLlmBackend {
    pub fn new(replies: Vec<Result<String, LlmError>>) -> Self {
        Self {
            state: std::sync::Mutex::new(MockLlmState {
                replies: replies.into(),
                requests: Vec::new(),
            }),
        }
    }

    pub fn push(&self, reply: Result<String, LlmError>) {
        if let Ok(mut state) = self.state.lock() {
            state.replies.push_back(reply);
        }
    }

    pub fn requests(&self) -> Vec<LlmRequest> {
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

impl LlmBackend for MockLlmBackend {
    fn generate(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        if request.cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| LlmError::Unreachable("mock 锁损坏".to_string()))?;
        state.requests.push(request.clone());
        match state.replies.pop_front() {
            Some(Ok(text)) => Ok(LlmResponse {
                text,
                model: Some(request.options.model.clone()),
                finish_reason: Some("stop".to_string()),
                usage: None,
                streamed: request.options.stream,
                delta_count: 1,
            }),
            Some(Err(err)) => Err(err),
            None => Err(LlmError::Unreachable("mock 没有更多响应".to_string())),
        }
    }
}

/// OpenAI 兼容 Chat Completions 后端。
pub struct OpenAiCompatibleBackend<T: HttpTransport, R: SecretResolver> {
    transport: T,
    resolver: R,
}

impl<T: HttpTransport, R: SecretResolver> OpenAiCompatibleBackend<T, R> {
    pub fn new(transport: T, resolver: R) -> Self {
        Self {
            transport,
            resolver,
        }
    }

    /// 规范化 chat completions 地址：去尾斜杠；已以 `/chat/completions` 结尾则原样使用。
    pub fn normalize_url(api_base: &str) -> String {
        let trimmed = api_base.trim().trim_end_matches('/');
        if trimmed.ends_with("/chat/completions") {
            trimmed.to_string()
        } else {
            format!("{trimmed}/chat/completions")
        }
    }

    /// 构造请求体（只使用 OpenAI 兼容字段，不发明厂商私有协议）。
    pub fn build_request_body(
        &self,
        options: &LlmOptions,
        messages: &[(String, String)],
        stream: bool,
    ) -> Json {
        let mut fields: Vec<(&str, Json)> = Vec::new();
        fields.push(("model", Json::from(options.model.clone())));
        fields.push((
            "messages",
            Json::Array(
                messages
                    .iter()
                    .map(|(role, content)| {
                        Json::object(vec![
                            ("role", Json::from(role.clone())),
                            ("content", Json::from(content.clone())),
                        ])
                    })
                    .collect(),
            ),
        ));
        fields.push(("stream", Json::from(stream)));
        if let Some(v) = options.temperature {
            if let Some(num) = Json::from_f64(v) {
                fields.push(("temperature", num));
            }
        }
        if let Some(v) = options.top_p {
            if let Some(num) = Json::from_f64(v) {
                fields.push(("top_p", num));
            }
        }
        if let Some(v) = options.presence_penalty {
            if let Some(num) = Json::from_f64(v) {
                fields.push(("presence_penalty", num));
            }
        }
        if let Some(v) = options.frequency_penalty {
            if let Some(num) = Json::from_f64(v) {
                fields.push(("frequency_penalty", num));
            }
        }
        if !options.stop.is_empty() {
            fields.push((
                "stop",
                Json::Array(options.stop.iter().cloned().map(Json::from).collect()),
            ));
        }
        if let Some(seed) = options.seed {
            fields.push(("seed", Json::from(seed)));
        }
        if let Some(max_tokens) = options.max_output_tokens {
            fields.push(("max_tokens", Json::from(max_tokens)));
        }
        if let Some(mode) = &options.reasoning_mode {
            // OpenAI 兼容的推理强度字段；不新增厂商私有协议。
            fields.push(("reasoning_effort", Json::from(mode.clone())));
        }
        Json::object(fields)
    }

    /// 构造 HTTP 请求（含鉴权头；缺密钥时返回 `Unauthorized`，不发请求）。
    pub fn build_http_request(
        &self,
        options: &LlmOptions,
        messages: &[(String, String)],
        stream: bool,
    ) -> Result<HttpRequest, LlmError> {
        let body = self
            .build_request_body(options, messages, stream)
            .to_json_string()
            .into_bytes();
        let url = Self::normalize_url(&options.api_base);
        let mut request = HttpRequest::new("POST", url, body)
            .with_header("Content-Type", "application/json")
            .with_header(
                "Accept",
                if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            );
        request.timeout_seconds = options.timeout_seconds.max(1);
        if let Some(secret_ref) = &options.secret_ref {
            let Some(secret) = self.resolver.resolve(secret_ref) else {
                return Err(LlmError::Unauthorized);
            };
            request = request.with_header("Authorization", format!("Bearer {secret}"));
        }
        Ok(request)
    }

    /// 解析非流式 JSON 响应体。
    pub fn parse_non_stream_response(body: &str) -> Result<LlmResponse, LlmError> {
        let json = parse_str(body)
            .map_err(|err| LlmError::InvalidResponse(format!("JSON 非法：{err}")))?;
        if json.get("error").is_some() {
            return Err(LlmError::InvalidResponse(
                "响应体包含 error 字段".to_string(),
            ));
        }
        let choice = json
            .get("choices")
            .and_then(Json::as_array)
            .and_then(|arr| arr.first())
            .ok_or_else(|| LlmError::InvalidResponse("缺少 choices".to_string()))?;
        let mut text = String::new();
        if let Some(message) = choice.get("message") {
            extract_content(message.get("content"), &mut text)?;
        } else if let Some(content) = choice.get("content") {
            extract_content(Some(content), &mut text)?;
        } else if let Some(legacy) = choice.get("text").and_then(Json::as_str) {
            text.push_str(legacy);
        } else {
            return Err(LlmError::InvalidResponse(
                "choices[0] 缺少 message.content".to_string(),
            ));
        }
        if text.trim().is_empty() {
            return Err(LlmError::InvalidResponse("模型返回空正文".to_string()));
        }
        Ok(LlmResponse {
            text,
            model: json.get("model").and_then(Json::as_str).map(str::to_string),
            finish_reason: choice
                .get("finish_reason")
                .and_then(Json::as_str)
                .map(str::to_string),
            usage: parse_usage(&json),
            streamed: false,
            delta_count: 1,
        })
    }

    /// 解析 SSE 响应体：`data:` 行、`[DONE]`、增量拼接、错误体、中断判定。
    pub fn parse_sse_response(
        body: &str,
        sink: &mut dyn FnMut(&str),
    ) -> Result<LlmResponse, LlmError> {
        let mut text = String::new();
        let mut model: Option<String> = None;
        let mut finish_reason: Option<String> = None;
        let mut usage: Option<LlmUsage> = None;
        let mut done = false;
        let mut data_lines = 0usize;
        let mut delta_count = 0usize;
        for raw_line in body.split('\n') {
            let line = raw_line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let Some(rest) = line.strip_prefix("data:") else {
                continue;
            };
            let payload = rest.trim_start();
            if payload == "[DONE]" {
                done = true;
                break;
            }
            data_lines += 1;
            let chunk = parse_str(payload).map_err(|err| {
                LlmError::InvalidResponse(format!("SSE data 不是合法 JSON：{err}"))
            })?;
            if chunk.get("error").is_some() {
                return Err(LlmError::InvalidResponse(
                    "SSE 中包含 error 对象".to_string(),
                ));
            }
            if let Some(m) = chunk.get("model").and_then(Json::as_str) {
                model = Some(m.to_string());
            }
            if let Some(parsed_usage) = parse_usage(&chunk) {
                usage = Some(parsed_usage);
            }
            let Some(choice) = chunk
                .get("choices")
                .and_then(Json::as_array)
                .and_then(|arr| arr.first())
            else {
                continue;
            };
            if let Some(reason) = choice.get("finish_reason").and_then(Json::as_str) {
                if !reason.is_empty() {
                    finish_reason = Some(reason.to_string());
                }
            }
            let delta_content = choice
                .get("delta")
                .and_then(|d| d.get("content"))
                .or_else(|| choice.get("message").and_then(|m| m.get("content")));
            let mut piece = String::new();
            if delta_content.is_some() {
                extract_content(delta_content, &mut piece)?;
            }
            if !piece.is_empty() {
                text.push_str(&piece);
                delta_count += 1;
                sink(&piece);
            }
        }
        if data_lines == 0 {
            return Err(LlmError::InvalidResponse("SSE 没有 data 行".to_string()));
        }
        if !done && finish_reason.is_none() {
            return Err(LlmError::InvalidResponse(
                "SSE 在 [DONE]/finish_reason 之前中断".to_string(),
            ));
        }
        if text.trim().is_empty() {
            return Err(LlmError::InvalidResponse("流式响应没有正文".to_string()));
        }
        Ok(LlmResponse {
            text,
            model,
            finish_reason,
            usage,
            streamed: true,
            delta_count,
        })
    }

    fn execute(
        &self,
        request: &LlmRequest,
        force_stream: Option<bool>,
        sink: &mut dyn FnMut(&str),
    ) -> Result<LlmResponse, LlmError> {
        let stream = force_stream.unwrap_or(request.options.stream);
        let max_attempts = request.options.retry_count.saturating_add(1).min(11);
        let mut last_error: Option<LlmError> = None;
        for attempt in 0..max_attempts {
            if request.cancel.is_cancelled() {
                return Err(LlmError::Cancelled);
            }
            let http_request =
                self.build_http_request(&request.options, &request.messages, stream)?;
            let mut emitted = false;
            let outcome = self
                .transport
                .send(&http_request, &request.cancel)
                .map_err(TransportError::to_llm_error);
            let result = match outcome {
                Ok(response) => {
                    if request.cancel.is_cancelled() {
                        Err(LlmError::Cancelled)
                    } else if (200..300).contains(&response.status) {
                        if response.content_type().contains("text/event-stream") || stream {
                            let body = response.body_text();
                            Self::parse_sse_response(&body, &mut |piece| {
                                emitted = true;
                                sink(piece);
                            })
                        } else {
                            Self::parse_non_stream_response(&response.body_text())
                        }
                    } else {
                        Err(map_status_error(response.status))
                    }
                }
                Err(mut err) => {
                    if request.cancel.is_cancelled() {
                        err = LlmError::Cancelled;
                    }
                    Err(err)
                }
            };
            match result {
                Ok(response) => {
                    if request.cancel.is_cancelled() {
                        return Err(LlmError::Cancelled);
                    }
                    return Ok(response);
                }
                Err(err) => {
                    let retry = err.retryable()
                        && !emitted
                        && attempt + 1 < max_attempts
                        && !request.cancel.is_cancelled();
                    if !retry {
                        return Err(err);
                    }
                    last_error = Some(err);
                }
            }
        }
        Err(last_error.unwrap_or(LlmError::Unreachable("重试耗尽".to_string())))
    }
}

impl<T: HttpTransport, R: SecretResolver> LlmBackend for OpenAiCompatibleBackend<T, R> {
    fn generate(&self, request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let mut sink = |_: &str| {};
        self.execute(request, None, &mut sink)
    }

    fn generate_streaming(
        &self,
        request: &LlmRequest,
        sink: &mut dyn FnMut(&str),
    ) -> Result<LlmResponse, LlmError> {
        self.execute(request, Some(true), sink)
    }
}

fn map_status_error(status: u16) -> LlmError {
    match status {
        401 | 403 => LlmError::Unauthorized,
        429 => LlmError::RateLimited,
        other => LlmError::HttpStatus(other),
    }
}

impl TransportError {
    fn to_llm_error(err: TransportError) -> LlmError {
        match err {
            TransportError::UnsupportedScheme(detail) => LlmError::UnsupportedScheme(detail),
            TransportError::Unreachable(detail) => LlmError::Unreachable(detail),
            TransportError::Timeout => LlmError::Timeout,
            TransportError::Cancelled => LlmError::Cancelled,
            TransportError::Protocol(detail) => LlmError::Unreachable(detail),
        }
    }
}

/// 支持 content 为字符串或 OpenAI 内容分片数组 `[{"type":"text","text":"..."}]`。
fn extract_content(content: Option<&Json>, out: &mut String) -> Result<(), LlmError> {
    match content {
        Some(Json::String(s)) => {
            out.push_str(s);
            Ok(())
        }
        Some(Json::Array(parts)) => {
            for part in parts {
                if let Some(s) = part.get("text").and_then(Json::as_str) {
                    out.push_str(s);
                }
            }
            Ok(())
        }
        Some(Json::Null) | None => Ok(()),
        Some(_) => Err(LlmError::InvalidResponse(
            "message.content 类型非法".to_string(),
        )),
    }
}

fn parse_usage(json: &Json) -> Option<LlmUsage> {
    let usage = json.get("usage")?;
    let prompt = usage
        .get("prompt_tokens")
        .and_then(Json::as_u64)
        .unwrap_or(0);
    let completion = usage
        .get("completion_tokens")
        .and_then(Json::as_u64)
        .unwrap_or(0);
    let total = usage
        .get("total_tokens")
        .and_then(Json::as_u64)
        .unwrap_or(prompt + completion);
    if prompt == 0 && completion == 0 && total == 0 {
        return None;
    }
    Some(LlmUsage {
        prompt_tokens: prompt,
        completion_tokens: completion,
        total_tokens: total,
    })
}

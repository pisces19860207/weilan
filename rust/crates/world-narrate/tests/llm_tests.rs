// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：world-narrate 的 OpenAI 兼容 HTTP 集成测试——用本地回环服务验证请求/响应与错误路径。
mod common;

use common::{TempDir, fixture_context, fixture_json, setup_save};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use world_core::Json;
use world_core::records::{ConnectionProfile, MemorySummary, PromptProfile};
use world_narrate::LlmError;
use world_narrate::compress::DeterministicCompactor;
use world_narrate::llm::{
    LlmBackend, LlmOptions, LlmRequest, LlmResponse, MemorySecretResolver, MockLlmBackend,
    OpenAiCompatibleBackend,
};
use world_narrate::service::{
    begin_turn, generate_variant, impersonate, list_variants, try_update_summary,
};
use world_narrate::transport::{
    CancelFlag, HttpRequest, HttpResponse, HttpTransport, MockReply, MockTransport,
    StdHttpTransport, TransportError,
};
use world_store::Store;

struct RecordingTransport {
    inner: MockTransport,
    log: Arc<Mutex<Vec<HttpRequest>>>,
}

impl HttpTransport for RecordingTransport {
    fn send(
        &self,
        request: &HttpRequest,
        cancel: &CancelFlag,
    ) -> Result<HttpResponse, TransportError> {
        self.log.lock().unwrap().push(request.clone());
        self.inner.send(request, cancel)
    }
}

fn mock_reply(name: &str) -> MockReply {
    let fixture = fixture_json("mock-llm.json");
    let scenario = fixture
        .get("scenarios")
        .and_then(|s| s.get(name))
        .unwrap_or_else(|| panic!("缺少 mock 场景 {name}"));
    let status = scenario.get("status").and_then(Json::as_u64).unwrap_or(200) as u16;
    let content_type = scenario
        .get("content_type")
        .and_then(Json::as_str)
        .unwrap_or("application/json");
    let body = if let Some(text) = scenario.get("body_text").and_then(Json::as_str) {
        text.to_string()
    } else {
        match scenario.get("body") {
            Some(Json::String(s)) => s.clone(),
            Some(other) => other.to_json_string(),
            None => String::new(),
        }
    };
    let response = if content_type.contains("text/event-stream") {
        HttpResponse::sse(status, body)
    } else {
        HttpResponse::json(status, body)
    };
    MockReply::Response(response)
}

fn fixture_options(stream: bool) -> LlmOptions {
    LlmOptions::from_profile(&fixture_context().connection, stream)
}

fn resolver() -> MemorySecretResolver {
    MemorySecretResolver::new().with("env:WEILAN_TEST_KEY", "sk-test-secret-123")
}

fn sample_request(options: LlmOptions, cancel: CancelFlag) -> LlmRequest {
    LlmRequest {
        messages: vec![
            ("system".to_string(), "你是叙事者。".to_string()),
            ("user".to_string(), "潮汐是不是要涨了？".to_string()),
        ],
        options,
        cancel,
    }
}

fn backend_with(
    replies: Vec<MockReply>,
) -> (
    OpenAiCompatibleBackend<RecordingTransport, MemorySecretResolver>,
    Arc<Mutex<Vec<HttpRequest>>>,
) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let transport = RecordingTransport {
        inner: MockTransport::new(replies),
        log: log.clone(),
    };
    (OpenAiCompatibleBackend::new(transport, resolver()), log)
}

#[test]
fn openai_request_shape_is_openai_compatible_and_redacts_secret() {
    let (backend, log) = backend_with(vec![mock_reply("normal")]);
    let options = fixture_options(false);
    assert_eq!(options.model, "mock-narrator");
    let request = sample_request(options.clone(), CancelFlag::new());
    let response = backend.generate(&request).expect("mock 正常响应");
    assert!(response.text.contains("world_effects"));
    assert!(response.text.contains("初春·入夜"));
    assert_eq!(response.finish_reason.as_deref(), Some("stop"));
    assert_eq!(response.usage.as_ref().map(|u| u.total_tokens), Some(368));
    assert!(!response.streamed);

    let sent = log.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    let http = &sent[0];
    assert_eq!(http.method, "POST");
    assert_eq!(http.url, "http://127.0.0.1:11434/v1/chat/completions");
    assert!(
        http.header("authorization")
            .map(|v| v == "Bearer sk-test-secret-123")
            .unwrap_or(false)
    );
    let body_text = String::from_utf8(http.body.clone()).unwrap();
    let body = world_core::json::parse_str(&body_text).unwrap();
    assert_eq!(
        body.get("model").and_then(Json::as_str),
        Some("mock-narrator")
    );
    assert_eq!(body.get("stream").and_then(Json::as_bool), Some(false));
    assert_eq!(body.get("seed").and_then(Json::as_i64), Some(7));
    assert_eq!(body.get("max_tokens").and_then(Json::as_u64), Some(1024));
    assert_eq!(body.get("temperature").and_then(Json::as_f64), Some(0.8));
    assert_eq!(body.get("top_p").and_then(Json::as_f64), Some(0.9));
    assert!(body.get("stop").and_then(Json::as_array).is_some());
    let messages = body.get("messages").and_then(Json::as_array).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[0].get("role").and_then(Json::as_str),
        Some("system")
    );
    assert_eq!(
        messages[1].get("content").and_then(Json::as_str),
        Some("潮汐是不是要涨了？")
    );
    // 请求 Debug 不泄露密钥
    let debug = format!("{http:?}");
    assert!(
        !debug.contains("sk-test-secret-123"),
        "Debug 必须脱敏：{debug}"
    );
    assert!(debug.contains("<redacted>"), "鉴权头必须脱敏：{debug}");
    // 错误/响应 Debug 也不包含密钥（LlmRequest options 只含 secret_ref）
    let req_debug = format!("{request:?}");
    assert!(!req_debug.contains("sk-test-secret-123"));
}

#[test]
fn openai_parses_sse_stream_and_rejects_truncated_stream() {
    let (backend, log) = backend_with(vec![mock_reply("sse"), mock_reply("sse_truncated")]);
    let request = sample_request(fixture_options(true), CancelFlag::new());
    let mut chunks: Vec<String> = Vec::new();
    let response = backend
        .generate_streaming(&request, &mut |piece| chunks.push(piece.to_string()))
        .expect("SSE 流式响应");
    assert_eq!(chunks, vec!["她合上".to_string(), "气象簿。".to_string()]);
    assert_eq!(response.text, "她合上气象簿。");
    assert!(response.streamed);
    assert_eq!(response.delta_count, 2);
    assert_eq!(response.finish_reason.as_deref(), Some("stop"));
    assert_eq!(log.lock().unwrap().len(), 1);

    let request2 = sample_request(fixture_options(true), CancelFlag::new());
    let mut noop = |_: &str| {};
    let err = backend
        .generate_streaming(&request2, &mut noop)
        .expect_err("中断的 SSE 必须报错");
    assert_eq!(err.code(), "LLM_INVALID_RESPONSE");
}

#[test]
fn openai_maps_errors_and_retries_only_retryable_without_duplicates() {
    // 断网
    let (backend, _) = backend_with(vec![MockReply::Error(TransportError::Unreachable(
        "127.0.0.1:11434 connection refused".to_string(),
    ))]);
    let mut options = fixture_options(false);
    options.retry_count = 0;
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .expect_err("断网应报错");
    assert_eq!(
        err,
        LlmError::Unreachable("127.0.0.1:11434 connection refused".to_string())
    );
    assert_eq!(err.code(), "LLM_UNREACHABLE");
    let display = err.to_string();
    assert!(!display.contains("127.0.0.1"));
    assert!(!display.contains("secret"));

    // 超时
    let (backend, _) = backend_with(vec![MockReply::Error(TransportError::Timeout)]);
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err, LlmError::Timeout);
    assert_eq!(err.code(), "LLM_TIMEOUT");

    // 401
    let (backend, log) = backend_with(vec![mock_reply("unauthorized")]);
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err, LlmError::Unauthorized);
    assert_eq!(err.code(), "LLM_UNAUTHORIZED");
    assert_eq!(log.lock().unwrap().len(), 1, "401 不重试");

    // 429：按 retry_count 重试，最终仍 429
    let (backend, log) = backend_with(vec![mock_reply("rate_limited"), mock_reply("rate_limited")]);
    let mut retry_options = options.clone();
    retry_options.retry_count = 1;
    let err = backend
        .generate(&sample_request(retry_options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err, LlmError::RateLimited);
    assert_eq!(
        log.lock().unwrap().len(),
        2,
        "429 按 retry_count=1 共尝试 2 次"
    );

    // 失败后重试成功
    let (backend, log) = backend_with(vec![
        MockReply::Error(TransportError::Timeout),
        mock_reply("normal"),
    ]);
    let response = backend
        .generate(&sample_request(retry_options.clone(), CancelFlag::new()))
        .expect("重试后成功");
    assert!(response.text.contains("初春·入夜"));
    assert_eq!(log.lock().unwrap().len(), 2);

    // 5xx 可重试；4xx 不重试
    let (backend, _) = backend_with(vec![MockReply::Response(HttpResponse::json(
        500,
        r#"{"error":{"message":"boom"}}"#,
    ))]);
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err, LlmError::HttpStatus(500));

    // 无效 JSON 响应
    let (backend, log) = backend_with(vec![MockReply::Response(HttpResponse::json(
        200, "not-json",
    ))]);
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err.code(), "LLM_INVALID_RESPONSE");
    assert_eq!(log.lock().unwrap().len(), 1, "无效响应不重试");

    // 错误响应体（200 但含 error 字段）
    let (backend, _) = backend_with(vec![MockReply::Response(HttpResponse::json(
        200,
        r#"{"error":{"message":"bad request"}}"#,
    ))]);
    let err = backend
        .generate(&sample_request(options.clone(), CancelFlag::new()))
        .unwrap_err();
    assert_eq!(err.code(), "LLM_INVALID_RESPONSE");
}

#[test]
fn missing_secret_returns_unauthorized_without_sending_request() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let transport = RecordingTransport {
        inner: MockTransport::new(vec![mock_reply("normal")]),
        log: log.clone(),
    };
    let backend = OpenAiCompatibleBackend::new(transport, MemorySecretResolver::new());
    let request = sample_request(fixture_options(false), CancelFlag::new());
    let err = backend.generate(&request).unwrap_err();
    assert_eq!(err, LlmError::Unauthorized);
    assert!(log.lock().unwrap().is_empty(), "缺密钥不得发出请求");
    let debug = format!("{:?}", request);
    assert!(!debug.contains("sk-test-secret-123"));
}

#[test]
fn https_returns_unsupported_scheme_and_never_silently_downgrades() {
    let backend = OpenAiCompatibleBackend::new(StdHttpTransport::default(), resolver());
    let mut options = fixture_options(false);
    options.api_base = "https://api.example.com/v1".to_string();
    options.retry_count = 2;
    let request = sample_request(options, CancelFlag::new());
    let err = backend.generate(&request).expect_err("https 必须明确报错");
    assert!(
        matches!(err, LlmError::UnsupportedScheme(_)),
        "期望 UnsupportedScheme，实际 {err:?}"
    );
    assert_eq!(err.code(), "LLM_UNSUPPORTED_SCHEME");
    let display = err.to_string();
    assert!(!display.contains("api.example.com"));
    assert!(display.contains("https"));
}

#[test]
fn local_loopback_http_transport_round_trip() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("接受连接");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        let mut buf: Vec<u8> = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end;
        loop {
            let n = stream.read(&mut tmp).expect("读请求");
            if n == 0 {
                panic!("连接提前关闭");
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let mut content_length = 0usize;
        for line in head.split("\r\n") {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
            }
        }
        while buf.len() < header_end + content_length {
            let n = stream.read(&mut tmp).expect("读请求体");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let body_bytes = &buf[header_end..header_end + content_length.min(buf.len() - header_end)];
        let request_body = String::from_utf8_lossy(body_bytes).to_string();
        let response_body = fixture_json("mock-llm.json")
            .get("scenarios")
            .and_then(|s| s.get("normal"))
            .and_then(|s| s.get("body"))
            .unwrap()
            .to_json_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        );
        stream.write_all(response.as_bytes()).expect("写响应");
        stream.flush().ok();
        (head, request_body)
    });

    let backend = OpenAiCompatibleBackend::new(
        StdHttpTransport {
            poll_interval_ms: 5,
        },
        resolver(),
    );
    let mut options = fixture_options(false);
    options.api_base = format!("http://{addr}/v1");
    let response = backend
        .generate(&sample_request(options, CancelFlag::new()))
        .expect("本地回环 http 应通过");
    assert!(response.text.contains("她合上气象簿"));
    assert!(response.text.contains("/world/time"));

    let (head, request_body) = handle.join().expect("server thread");
    assert!(
        head.starts_with("POST /v1/chat/completions HTTP/1.1"),
        "{head}"
    );
    assert!(head.contains("Authorization: Bearer sk-test-secret-123"));
    assert!(request_body.contains("\"model\":\"mock-narrator\""));
    assert!(request_body.contains("\"stream\":false"));
}

struct CancelDuringCall {
    flag: CancelFlag,
}

impl LlmBackend for CancelDuringCall {
    fn generate(&self, _request: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.flag.cancel();
        Ok(LlmResponse {
            text: "迟到的回复<world_effects>{}</world_effects>".to_string(),
            model: Some("mock".to_string()),
            finish_reason: Some("stop".to_string()),
            usage: None,
            streamed: false,
            delta_count: 1,
        })
    }
}

#[test]
fn llm_failures_and_cancel_never_create_fake_variants() {
    let temp = TempDir::new("llm-fail");
    let (_store, mut save) = setup_save(&temp, 3, "seed-fail", "world:fail");
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "潮汐要涨了吗？",
        None,
    )
    .unwrap();

    for error in [
        LlmError::Unreachable("offline".to_string()),
        LlmError::Timeout,
        LlmError::Unauthorized,
        LlmError::RateLimited,
        LlmError::InvalidResponse("bad".to_string()),
    ] {
        let backend = MockLlmBackend::new(vec![Err(error.clone())]);
        let err = generate_variant(
            &mut save,
            &backend,
            &ctx,
            &draft.draft_id,
            &CancelFlag::new(),
        )
        .expect_err("LLM 错误必须返回错误");
        assert_eq!(err.code(), error.code());
        assert!(list_variants(&save, &draft.draft_id).unwrap().is_empty());
        assert_eq!(save.load_state().unwrap().unwrap().rev, 3);
        assert!(save.busy_draft().unwrap().is_none(), "失败后不残留 busy");
    }

    // 取消：旧响应丢弃，不落库
    let cancel = CancelFlag::new();
    cancel.cancel();
    let backend = MockLlmBackend::new(vec![Ok(
        "不应落库<world_effects>{}</world_effects>".to_string()
    )]);
    let err = generate_variant(&mut save, &backend, &ctx, &draft.draft_id, &cancel)
        .expect_err("取消必须报错");
    assert_eq!(err.code(), "LLM_CANCELLED");
    assert_eq!(backend.request_count(), 0);
    assert!(list_variants(&save, &draft.draft_id).unwrap().is_empty());

    // 生成途中被取消（收到响应但 cancel 已置位）→ 旧响应不落库
    let flag = CancelFlag::new();
    let cancelling = CancelDuringCall { flag: flag.clone() };
    let err = generate_variant(&mut save, &cancelling, &ctx, &draft.draft_id, &flag)
        .expect_err("调用中被取消必须丢弃响应");
    assert_eq!(err.code(), "LLM_CANCELLED");
    assert!(list_variants(&save, &draft.draft_id).unwrap().is_empty());
    assert!(save.busy_draft().unwrap().is_none());

    // 成功后重试不会重复提交/重复建候选：单次生成 = 1 条候选
    let backend = MockLlmBackend::new(vec![Ok(
        "她合上气象簿。<world_effects>{\"ops\":[]}</world_effects>".to_string(),
    )]);
    let variant = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .expect("成功生成");
    assert_eq!(variant.parse_status, world_core::records::ParseStatus::Ok);
    assert_eq!(variant.attempts, 1);
    assert_eq!(list_variants(&save, &draft.draft_id).unwrap().len(), 1);
    assert_eq!(save.load_state().unwrap().unwrap().rev, 3);
}

#[test]
fn format_retry_limits_attempts_and_partial_or_failed_parsing() {
    let temp = TempDir::new("format-retry");
    let (_store, mut save) = setup_save(&temp, 3, "seed-retry", "world:retry");
    let ctx = fixture_context();
    let draft = begin_turn(
        &mut save,
        &ctx.session_id,
        ctx.epoch,
        "潮汐要涨了吗？",
        None,
    )
    .unwrap();

    // 第一次缺 effects（partial）→ 自动重试一次 → 仍缺 → partial，attempts=2
    let backend = MockLlmBackend::new(vec![
        Ok("只有正文一。".to_string()),
        Ok("只有正文二。".to_string()),
    ]);
    let variant = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(
        variant.parse_status,
        world_core::records::ParseStatus::Partial
    );
    assert_eq!(variant.attempts, 2);
    assert_eq!(variant.world_effects.len(), 0);
    let requests = backend.requests();
    assert_eq!(requests.len(), 2);
    let retry_messages = &requests[1].messages;
    assert!(
        retry_messages.iter().any(|(role, content)| role == "system"
            && content == world_narrate::effects::retry_reminder()),
        "第二次请求应附格式提醒"
    );
    // 提醒不改协议本身：协议仍完整在首条
    assert!(retry_messages[0].1.contains("世界模型协议"));

    // 第一次 effects JSON 非法（failed）→ 重试一次仍非法 → failed，正文仍保留，不伪造 effects
    let backend = MockLlmBackend::new(vec![
        Ok("正文<world_effects>{bad}</world_effects>".to_string()),
        Ok("正文<world_effects>{still-bad}</world_effects>".to_string()),
    ]);
    let variant2 = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(
        variant2.parse_status,
        world_core::records::ParseStatus::Failed
    );
    assert_eq!(variant2.attempts, 2);
    assert!(variant2.world_effects.is_empty());
    assert_eq!(variant2.text_raw, "正文");
    assert!(!variant2.text_raw.contains("world_effects"));

    // 第一次缺 effects、第二次补齐 → ok，attempts=2
    let backend = MockLlmBackend::new(vec![
        Ok("她抬头。".to_string()),
        Ok("她抬头。\n<world_effects>{\"ops\":[{\"op\":\"replace\",\"path\":\"/world/time\",\"value\":\"入夜\"}]}</world_effects>".to_string()),
    ]);
    let variant3 = generate_variant(
        &mut save,
        &backend,
        &ctx,
        &draft.draft_id,
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(variant3.parse_status, world_core::records::ParseStatus::Ok);
    assert_eq!(variant3.attempts, 2);
    assert_eq!(variant3.world_effects.len(), 1);
    assert_eq!(
        save.load_state().unwrap().unwrap().rev,
        3,
        "草稿阶段世界状态不变"
    );
}

#[test]
fn impersonate_returns_suggestion_only_without_touching_state() {
    let temp = TempDir::new("impersonate");
    let (_store, mut save) = setup_save(&temp, 5, "seed-imp", "world:imp");
    let ctx = fixture_context();
    let backend = MockLlmBackend::new(vec![
        Ok("我先去把灯点上。<world_effects>{\"ops\":[{\"op\":\"replace\",\"path\":\"/world/time\",\"value\":\"伪造\"}]}</world_effects>".to_string()),
    ]);
    let text = impersonate(&mut save, &backend, &ctx, &CancelFlag::new()).expect("impersonate");
    assert_eq!(text, "我先去把灯点上。");
    assert!(!text.contains("world_effects"));
    assert_eq!(
        save.load_state().unwrap().unwrap().rev,
        5,
        "impersonate 不改世界状态"
    );
    assert!(
        save.list_drafts(&ctx.session_id).unwrap().is_empty(),
        "不产生草稿"
    );
    assert!(
        save.list_messages(&ctx.session_id).unwrap().is_empty(),
        "不写消息"
    );
    assert!(save.list_variants("draft-000001").unwrap().is_empty());
    assert_eq!(save.committed_message_count().unwrap(), 0);

    // 请求包含玩家口吻指令
    let requests = backend.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0]
            .messages
            .iter()
            .any(|(role, content)| role == "user" && content.contains("玩家口吻"))
    );
}

#[test]
fn storage_rules_reject_plaintext_secrets_and_persist_profiles_across_reopen() {
    let temp = TempDir::new("storage-rules");

    // 明文密钥字段（顶层/嵌套大小写变体）一律拒绝
    for bad in [
        r#"{"profile_id":"c1","name":"x","api_base":"http://127.0.0.1:1/v1","model":"m","context_window":4096,"api_key":"sk-123"}"#,
        r#"{"profile_id":"c1","name":"x","api_base":"http://127.0.0.1:1/v1","model":"m","context_window":4096,"apiKey":"sk-123"}"#,
        r#"{"profile_id":"c1","name":"x","api_base":"http://127.0.0.1:1/v1","model":"m","context_window":4096,"headers":{"Authorization":"Bearer sk-123"},"nested":{"password":"p"}}"#,
    ] {
        let json = world_core::json::parse_str(bad).unwrap();
        let err = ConnectionProfile::from_json(&json).expect_err("明文密钥必须拒绝");
        assert_eq!(err.code, "PLAINTEXT_SECRET_FORBIDDEN");
    }
    // 非法 api_base scheme
    let json = world_core::json::parse_str(
        r#"{"profile_id":"c1","name":"x","api_base":"ftp://127.0.0.1/v1","model":"m","context_window":4096}"#,
    )
    .unwrap();
    assert_eq!(
        ConnectionProfile::from_json(&json).unwrap_err().code,
        "API_BASE_SCHEME"
    );
    // 缺必填字段
    let json = world_core::json::parse_str(
        r#"{"profile_id":"c1","name":"x","api_base":"http://127.0.0.1/v1","context_window":4096}"#,
    )
    .unwrap();
    assert!(ConnectionProfile::from_json(&json).is_err());

    // 未知字段保留并生成映射报告
    let with_extra = world_core::json::parse_str(
        r#"{"profile_id":"c1","name":"x","api_base":"http://127.0.0.1:1/v1","model":"m","context_window":4096,"secret_ref":"env:MY_KEY","custom_flag":true}"#,
    )
    .unwrap();
    let profile = ConnectionProfile::from_json(&with_extra).unwrap();
    assert!(
        profile
            .unknown_fields()
            .contains(&"custom_flag".to_string())
    );
    let stored = profile.to_json().to_json_string();
    assert!(!stored.contains("api_key"));
    assert!(stored.contains("secret_ref"));
    assert!(!stored.contains("sk-"));

    let ctx = fixture_context();
    {
        let store = Store::open(temp.path()).unwrap();
        store
            .content()
            .upsert_connection_profile(&profile)
            .expect("合法连接档案可入库");
        // 通过 JSON 写入含明文密钥 → 存储层同样拒绝
        let bad = world_core::json::parse_str(
            r#"{"profile_id":"c2","name":"x","api_base":"http://127.0.0.1:1/v1","model":"m","context_window":4096,"api_key":"sk-456"}"#,
        )
        .unwrap();
        let store_err = store
            .content()
            .upsert_connection_profile_json(&bad)
            .unwrap_err();
        assert_eq!(store_err.code(), "VALIDATION");
        assert!(
            format!("{store_err:?}").contains("PLAINTEXT_SECRET_FORBIDDEN"),
            "存储层拒绝必须保留稳定原因码：{store_err:?}"
        );
        assert!(
            store
                .content()
                .get_connection_profile("c2")
                .unwrap()
                .is_none(),
            "含明文密钥的档案不得入库"
        );
        let prompt_json = fixture_json("prompt-fixture.json");
        let prompt_profile =
            PromptProfile::from_json(prompt_json.get("prompt_profile").unwrap()).unwrap();
        store
            .content()
            .upsert_prompt_profile(&prompt_profile)
            .expect("提示词档案入库");
        let profile_text = prompt_profile.to_json().to_json_string();
        assert!(!profile_text.contains("sk-"));
    }
    // 重开：内容库档案仍在，且不含明文密钥
    let store = Store::open(temp.path()).unwrap();
    let conn_back = store
        .content()
        .get_connection_profile("c1")
        .unwrap()
        .expect("连接档案仍在");
    assert_eq!(conn_back.secret_ref.as_deref(), Some("env:MY_KEY"));
    assert_eq!(conn_back.unknown_fields(), vec!["custom_flag".to_string()]);
    let prompt_back = store
        .content()
        .get_prompt_profile(&ctx.prompt_profile.profile_id)
        .unwrap()
        .expect("提示词档案仍在");
    assert_eq!(
        prompt_back.slots.main_prompt.as_deref(),
        ctx.prompt_profile.slots.main_prompt.as_deref()
    );
    drop(store);
}

#[test]
fn drafts_variants_and_summaries_persist_across_reopen() {
    let temp = TempDir::new("reopen");
    let ctx = fixture_context();
    let draft_id;
    let variant_id;
    {
        let (_store, mut save) = setup_save(&temp, 7, "seed-reopen", "world:reopen");
        save.set_bound_profile_id(Some("conn-local-mock")).unwrap();
        let draft = begin_turn(
            &mut save,
            &ctx.session_id,
            ctx.epoch,
            "潮汐要涨了吗？",
            None,
        )
        .unwrap();
        draft_id = draft.draft_id.clone();
        let backend = MockLlmBackend::new(vec![Ok(
            "她合上气象簿。\n<world_effects>{\"ops\":[]}</world_effects>".to_string(),
        )]);
        let variant =
            generate_variant(&mut save, &backend, &ctx, &draft_id, &CancelFlag::new()).unwrap();
        variant_id = variant.variant_id.clone();
        // 摘要持久化
        let summary = MemorySummary {
            summary_id: "summary-1".to_string(),
            session_id: ctx.session_id.clone(),
            covers_message_ids: vec!["msg-1".to_string()],
            text: "更早的对话。".to_string(),
            source_rev: Some(4),
            created_at: "2026-12-20T09:00:00Z".to_string(),
            generator: "llm".to_string(),
        };
        save.insert_summary(&summary).unwrap();
    }
    // 重开存档
    let store = Store::open(temp.path()).unwrap();
    let save = store.open_save("save-1").unwrap();
    let draft = save.load_draft(&draft_id).unwrap().expect("草稿仍在");
    assert_eq!(draft.status, world_core::records::DraftStatus::Ready);
    assert_eq!(draft.variants.len(), 1);
    assert_eq!(draft.variants[0].variant_id, variant_id);
    assert_eq!(draft.variants[0].text_raw, "她合上气象簿。");
    assert_eq!(
        save.bound_profile_id().unwrap().as_deref(),
        Some("conn-local-mock")
    );
    let summary = save
        .latest_summary(&ctx.session_id)
        .unwrap()
        .expect("摘要仍在");
    assert_eq!(summary.source_rev, Some(4));
    assert_eq!(summary.covers_message_ids, vec!["msg-1".to_string()]);
    assert_eq!(save.load_state().unwrap().unwrap().rev, 7);
}

#[test]
fn summary_update_after_commit_handles_failure_without_blocking() {
    let temp = TempDir::new("summary");
    let (_store, mut save) = setup_save(&temp, 2, "seed-sum", "world:sum");
    // 插入 16 条已提交且进入上下文的消息
    for i in 0..16 {
        let message = world_core::records::ChatMessage {
            message_id: format!("msg-{i:06}"),
            session_id: "sess-sum".to_string(),
            role: if i % 2 == 0 {
                world_core::records::MessageRole::User
            } else {
                world_core::records::MessageRole::Assistant
            },
            speaker_id: None,
            text: format!("第{i}条消息"),
            raw_text: format!("第{i}条消息"),
            included_in_context: true,
            turn_id: None,
            variant_id: None,
            created_at: "2026-12-20T10:00:00Z".to_string(),
        };
        save.insert_message(&message).unwrap();
    }
    // 确定性摘要：覆盖最近 12 条之外的前 4 条
    let outcome = try_update_summary(
        &mut save,
        &DeterministicCompactor::default(),
        "sess-sum",
        5,
        12,
    );
    match outcome {
        world_narrate::SummaryUpdateOutcome::Updated(summary) => {
            assert_eq!(summary.covers_message_ids.len(), 4);
            assert_eq!(summary.covers_message_ids[0], "msg-000000");
            assert_eq!(summary.source_rev, Some(5));
            assert!(summary.text.contains("玩家：第0条消息"));
        }
        other => panic!("期望 Updated，实际 {other:?}"),
    }
    // 已覆盖 → 跳过，不重复生成
    let skipped = try_update_summary(
        &mut save,
        &DeterministicCompactor::default(),
        "sess-sum",
        5,
        12,
    );
    assert!(matches!(
        skipped,
        world_narrate::SummaryUpdateOutcome::Skipped(_)
    ));

    // 摘要器失败：不返回 Err、不清掉已有摘要、不阻塞回合
    struct FailingCompactor;
    impl world_narrate::SummaryCompactor for FailingCompactor {
        fn summarize(&self, _request: &world_narrate::SummaryRequest) -> Result<String, LlmError> {
            Err(LlmError::Timeout)
        }
    }
    // 再插入 2 条使窗口外出现未覆盖消息
    for i in 16..18 {
        let message = world_core::records::ChatMessage {
            message_id: format!("msg-{i:06}"),
            session_id: "sess-sum".to_string(),
            role: world_core::records::MessageRole::User,
            speaker_id: None,
            text: format!("第{i}条消息"),
            raw_text: format!("第{i}条消息"),
            included_in_context: true,
            turn_id: None,
            variant_id: None,
            created_at: "2026-12-20T10:00:00Z".to_string(),
        };
        save.insert_message(&message).unwrap();
    }
    let failed = try_update_summary(&mut save, &FailingCompactor, "sess-sum", 6, 12);
    assert!(matches!(
        failed,
        world_narrate::SummaryUpdateOutcome::Failed(_)
    ));
    assert!(
        save.latest_summary("sess-sum").unwrap().is_some(),
        "失败不动既有摘要"
    );
    assert_eq!(save.list_messages("sess-sum").unwrap().len(), 18);

    // LLM 摘要器成功：正文里的保留标签被剥离，只保存摘要文本
    let backend = MockLlmBackend::new(vec![Ok(
        "摘要正文：玩家与守夜人讨论了潮汐。<world_effects>{}</world_effects>".to_string(),
    )]);
    let options = fixture_options(false);
    let llm_compactor = world_narrate::LlmSummaryCompactor {
        backend: &backend,
        options,
        system_prompt: "只写对话摘要，不写世界状态。",
    };
    let ok = world_narrate::regenerate_summary(&mut save, &llm_compactor, "sess-sum", 7, 12);
    match ok {
        world_narrate::SummaryUpdateOutcome::Updated(summary) => {
            assert_eq!(summary.text, "摘要正文：玩家与守夜人讨论了潮汐。");
            assert_eq!(summary.source_rev, Some(7));
            assert_eq!(summary.covers_message_ids.len(), 6);
            assert!(!summary.text.contains("world_effects"));
            assert!(!summary.text.contains("world_state"));
        }
        other => panic!("期望 Updated，实际 {other:?}"),
    }
}

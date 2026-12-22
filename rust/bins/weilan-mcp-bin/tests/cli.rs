// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! weilan-mcp-bin 真实子进程验收测试。
//!
//! 本文件职责：通过 `CARGO_BIN_EXE_weilan-mcp-bin` 拉起真实进程，覆盖无头验收链路、stdio 协议纯净性与回环 HTTP 鉴权拒绝。
//! 口径：只使用 std 与 workspace 内 world-core；测试工作区放在 `rust/target/mcp-test-tmp`，不触碰玩家存档。
//! 依赖边界：std + world-core（解析 stdout JSON 行）；不引入任何第三方测试库。

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use world_core::Json;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_weilan-mcp-bin")
}

fn scratch(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::path::absolute(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/mcp-test-tmp")
            .join(format!("mcp-bin-{name}-{}-{nanos}", std::process::id())),
    )
    .unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec/fixtures/import")
        .join(relative)
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

fn raw_http(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(8)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut output = String::new();
    stream.read_to_string(&mut output).unwrap();
    output
}

fn post_request(port: u16, host: &str, origin: Option<&str>, token: Option<&str>) -> String {
    let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}";
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(origin) = origin {
        request.push_str(&format!("Origin: {origin}\r\n"));
    }
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    raw_http(port, &request)
}

#[test]
fn headless_pipeline_runs_from_real_process() {
    let workspace = scratch("headless");
    let report = workspace.join("report.md");
    let output = Command::new(bin())
        .arg("--headless")
        .arg("--workspace")
        .arg(&workspace)
        .arg("--card")
        .arg(fixture("st-card-v3.json"))
        .arg("--png-card")
        .arg(fixture("st-card-v3-dual.png"))
        .arg("--turns")
        .arg("3")
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "headless 退出失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value = world_core::json::parse_str(stdout.trim()).unwrap();
    assert_eq!(value.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(
        value.get("no_llm_called").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        value.get("player_save_touched").and_then(Json::as_bool),
        Some(false)
    );
    assert_eq!(
        value.get("audit_reject_recorded").and_then(Json::as_bool),
        Some(true)
    );
    let report_text = std::fs::read_to_string(&report).unwrap();
    assert!(report_text.contains("微澜 M6 无头验收报告"));
    assert!(workspace.join("exports/headless-export-v3.json").is_file());
}

#[test]
fn stdio_runs_protocol_and_keeps_logs_on_stderr() {
    let workspace = scratch("stdio");
    let mut child = Command::new(bin())
        .arg("--workspace")
        .arg(&workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        let requests = [
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"resources/list\",\"params\":{}}\n",
        ];
        for request in requests {
            stdin.write_all(request.as_bytes()).unwrap();
        }
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stdio 退出失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "通知不应产生响应，且 stdout 只应包含协议行");
    for line in lines {
        let value = world_core::json::parse_str(line).unwrap();
        assert_eq!(value.get("jsonrpc").and_then(Json::as_str), Some("2.0"));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("stdio transport"),
        "stderr 应有启动日志：{stderr}"
    );
    assert!(
        !stdout.contains("weilan-mcp-bin:"),
        "日志不得污染 stdout：{stdout}"
    );
}

#[test]
fn http_loopback_rejects_bad_auth_host_origin_and_accepts_valid_call() {
    let workspace = scratch("http");
    let port = free_port();
    let port_file = workspace.join("port.json");
    let token = "secret-token-123";
    let mut child = Command::new(bin())
        .arg("--workspace")
        .arg(&workspace)
        .arg("--http")
        .arg(format!("127.0.0.1:{port}"))
        .arg("--token")
        .arg(token)
        .arg("--port-file")
        .arg(&port_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut ready = false;
    for _ in 0..100 {
        if port_file.is_file() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "端口文件未生成");
    let port_info = std::fs::read_to_string(&port_file).unwrap();
    assert!(!port_info.contains(token), "端口文件不得泄露 token");

    let host = format!("127.0.0.1:{port}");
    let origin = format!("http://127.0.0.1:{port}");

    // 缺 token → 401
    let missing = post_request(port, &host, Some(&origin), None);
    assert!(missing.starts_with("HTTP/1.1 401"), "{missing}");

    // 非本机 Host → 403
    let bad_host = post_request(port, "evil.example", Some(&origin), Some(token));
    assert!(bad_host.starts_with("HTTP/1.1 403"), "{bad_host}");

    // 不在白名单的 Origin → 403
    let bad_origin = post_request(port, &host, Some("http://evil.example"), Some(token));
    assert!(bad_origin.starts_with("HTTP/1.1 403"), "{bad_origin}");

    // 正常 initialize → 200 且响应含 serverInfo，无 CORS 通配
    let valid = post_request(port, &host, Some(&origin), Some(token));
    assert!(valid.starts_with("HTTP/1.1 200"), "{valid}");
    assert!(valid.contains("serverInfo"), "{valid}");
    assert!(
        !valid
            .to_ascii_lowercase()
            .contains("access-control-allow-origin: *"),
        "不得返回 CORS 通配：{valid}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn http_rejects_wildcard_bind_and_lan_without_opt_in() {
    let workspace = scratch("http-reject");
    let wildcard = Command::new(bin())
        .arg("--workspace")
        .arg(&workspace)
        .arg("--http")
        .arg("0.0.0.0:18080")
        .arg("--token")
        .arg("secret-token-123")
        .output()
        .unwrap();
    assert!(!wildcard.status.success(), "0.0.0.0 必须被拒绝");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&wildcard.stdout),
        String::from_utf8_lossy(&wildcard.stderr)
    );
    assert!(
        text.contains("HTTP_BIND_FORBIDDEN") || text.contains("拒绝绑定"),
        "{text}"
    );

    let lan = Command::new(bin())
        .arg("--workspace")
        .arg(&workspace)
        .arg("--http")
        .arg("192.0.2.1:18080")
        .arg("--token")
        .arg("secret-token-123")
        .output()
        .unwrap();
    assert!(!lan.status.success(), "非回环地址未显式开启时必须被拒绝");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&lan.stdout),
        String::from_utf8_lossy(&lan.stderr)
    );
    assert!(text.contains("HTTP_LAN_DISABLED"), "{text}");
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者侧 MCP 启动器（M6）。
//!
//! 本文件职责：解析 CLI，默认以 stdio 启动 MCP Server；`--http host:port` 启动回环/显式局域网 HTTP；
//! `--headless` 提供外部 harness 等价的无头验收链路（读规格 → 校验卡 → 改世界书 → preview/apply → 推演 → 导出）。
//! 口径：stdio 模式 stdout 只走 MCP 协议、日志一律 stderr；HTTP 默认关闭、拒绝 0.0.0.0、要求 token 与
//! Host/Origin 校验；不引入第三方 TLS 库（远程部署需反向代理 / Tailscale / SSH 隧道）；不内置写卡 AI。
//! 依赖边界：std + weilan-mcp + world-core（JSON 输出）；零第三方依赖。

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};
use weilan_mcp::transport::Transport;
use weilan_mcp::{HttpConfig, HttpTransport, McpServer, RequestContext, StdioTransport, Workspace};
use world_core::Json;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("weilan-mcp-bin: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut workspace_path: Option<PathBuf> = None;
    let mut mode = Mode::Stdio;
    let mut token: Option<String> = None;
    let mut token_file: Option<PathBuf> = None;
    let mut port_file: Option<PathBuf> = None;
    let mut allow_lan = false;
    let mut allow_origins: Vec<String> = Vec::new();
    let mut allow_hosts: Vec<String> = Vec::new();
    let mut headless = HeadlessArgs {
        enabled: false,
        card: None,
        png_card: None,
        report: None,
        pack_id: "headless-demo".to_string(),
        turns: 3,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--version" | "-V" => {
                println!("weilan-mcp-bin {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--workspace" => {
                i += 1;
                workspace_path = Some(PathBuf::from(need_arg(args, i, "--workspace")?));
            }
            "--http" => {
                i += 1;
                let spec = need_arg(args, i, "--http")?;
                mode = Mode::Http(parse_host_port(&spec)?);
            }
            "--token" => {
                i += 1;
                token = Some(need_arg(args, i, "--token")?);
            }
            "--token-file" => {
                i += 1;
                token_file = Some(PathBuf::from(need_arg(args, i, "--token-file")?));
            }
            "--port-file" => {
                i += 1;
                port_file = Some(PathBuf::from(need_arg(args, i, "--port-file")?));
            }
            "--allow-lan" => allow_lan = true,
            "--allow-origin" => {
                i += 1;
                allow_origins.push(need_arg(args, i, "--allow-origin")?);
            }
            "--allow-host" => {
                i += 1;
                allow_hosts.push(need_arg(args, i, "--allow-host")?);
            }
            "--headless" => {
                headless.enabled = true;
            }
            "--card" => {
                i += 1;
                headless.card = Some(PathBuf::from(need_arg(args, i, "--card")?));
            }
            "--png-card" => {
                i += 1;
                headless.png_card = Some(PathBuf::from(need_arg(args, i, "--png-card")?));
            }
            "--report" => {
                i += 1;
                headless.report = Some(PathBuf::from(need_arg(args, i, "--report")?));
            }
            "--pack-id" => {
                i += 1;
                headless.pack_id = need_arg(args, i, "--pack-id")?;
            }
            "--turns" => {
                i += 1;
                let raw = need_arg(args, i, "--turns")?;
                headless.turns = raw
                    .parse::<u64>()
                    .map_err(|_| format!("--turns 必须是正整数：{raw}"))?;
            }
            other => {
                return Err(format!("未知参数：{other}（用 --help 查看用法）"));
            }
        }
        i += 1;
    }
    if let Some(tf) = &token_file {
        if token.is_none() {
            token = Some(read_optional_trimmed(tf));
        }
    }
    let token = token.unwrap_or_else(generate_token);
    if token.len() < 8 {
        return Err("token 至少 8 字符".to_string());
    }
    let workspace_path = workspace_path.unwrap_or_else(|| {
        env::var_os("WEILAN_MCP_WORKSPACE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("weilan-mcp-workspace"))
    });
    let workspace = Workspace::open(&workspace_path).map_err(|err| err.to_string())?;
    let server = McpServer::new(workspace.clone());

    if headless.enabled {
        return run_headless(&server, &workspace, &headless);
    }
    if let Some(tf) = &token_file {
        if let Some(parent) = tf.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
        }
        fs::write(tf, &token).map_err(|err| format!("写 token 文件失败：{err}"))?;
    }

    match mode {
        Mode::Stdio => {
            eprintln!(
                "weilan-mcp-bin: stdio transport (no listening ports; stdout=JSON-RPC only; workspace={})",
                workspace.root().display()
            );
            let mut transport = StdioTransport::new();
            transport.serve(&server).map_err(|err| err.to_string())
        }
        Mode::Http(bind) => {
            let config = HttpConfig {
                host: bind.host,
                port: bind.port,
                allow_lan,
                token: token.clone(),
                allowed_hosts: allow_hosts,
                allowed_origins: allow_origins,
                port_file,
            };
            let mut transport =
                HttpTransport::bind(config, &workspace).map_err(|err| err.to_string())?;
            let addr = transport.local_addr();
            eprintln!(
                "weilan-mcp-bin: http transport listening on {} ({}; token={}; TLS=not-built-in; workspace={})",
                addr,
                if allow_lan {
                    "LAN/remote explicitly enabled"
                } else {
                    "loopback only"
                },
                token,
                workspace.root().display()
            );
            transport.serve(&server).map_err(|err| err.to_string())
        }
    }
}

struct HeadlessArgs {
    enabled: bool,
    card: Option<PathBuf>,
    png_card: Option<PathBuf>,
    report: Option<PathBuf>,
    pack_id: String,
    turns: u64,
}

enum Mode {
    Stdio,
    Http(BindSpec),
}

struct BindSpec {
    host: String,
    port: u16,
}

fn need_arg(args: &[String], index: usize, flag: &str) -> Result<String, String> {
    args.get(index)
        .cloned()
        .ok_or_else(|| format!("参数 {flag} 缺少取值"))
}

fn read_optional_trimmed(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn generate_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!(
        "weilan-mcp|{}|{}|{:?}",
        std::process::id(),
        nanos,
        std::thread::current().id()
    );
    let digest = world_core::sha256_hex(seed.as_bytes());
    digest[..32].to_string()
}

fn parse_host_port(spec: &str) -> Result<BindSpec, String> {
    let spec = spec.trim();
    if spec.starts_with('[') {
        let end = spec
            .find(']')
            .ok_or_else(|| format!("IPv6 绑定地址缺少 ]：{spec}"))?;
        let host = spec[1..end].to_string();
        let rest = &spec[end + 1..];
        let port = rest
            .strip_prefix(':')
            .ok_or_else(|| format!("绑定地址缺少 :port：{spec}"))?
            .parse::<u16>()
            .map_err(|_| format!("端口非法：{spec}"))?;
        return Ok(BindSpec { host, port });
    }
    let (host, port) = spec
        .rsplit_once(':')
        .ok_or_else(|| format!("绑定地址应为 host:port：{spec}"))?;
    if host.is_empty() {
        return Err(format!("绑定地址缺少 host：{spec}"));
    }
    let port = port
        .parse::<u16>()
        .map_err(|_| format!("端口非法：{spec}"))?;
    Ok(BindSpec {
        host: host.to_string(),
        port,
    })
}

fn print_help() {
    println!(
        "weilan-mcp-bin {} — 微澜作者侧独立 MCP 启动器\n\n\
用法：\n  \
weilan-mcp-bin [--workspace DIR]                    默认 stdio（不监听端口，日志走 stderr）\n  \
weilan-mcp-bin --http 127.0.0.1:<port> [选项]       本机回环 HTTP（拒绝 0.0.0.0）\n  \
weilan-mcp-bin --http 192.168.x.x:<port> --allow-lan --allow-origin URL [选项]  显式局域网/远程\n  \
weilan-mcp-bin --headless --card FILE [--png-card FILE] [--report FILE]        无头验收链路\n\n\
HTTP 选项：\n  \
--token TOKEN            指定本地 token（缺省随机生成并打印到 stderr）\n  \
--token-file FILE        读写 token 文件（仅本机；不会写入审计日志）\n  \
--port-file FILE         写入实际监听端口 JSON（不含 token）\n  \
--allow-lan              显式允许绑定非回环地址（必须同时提供 --allow-origin）\n  \
--allow-origin ORIGIN    允许的 Origin（可重复；不会输出 CORS 通配）\n  \
--allow-host HOST        额外允许的 Host 头（含端口）\n\n\
安全边界：\n  \
- 不支持裸 SQL；不直连玩家存档 save_*.db；只操作独立作者工作区。\n  \
- 未集成第三方 TLS 库：HTTP 为明文，远程请经反向代理 / Tailscale / SSH 隧道。\n  \
- 所有内容/主题写入遵循先提议（preview_patch）后应用（apply_patch）。",
        env!("CARGO_PKG_VERSION")
    );
}

// ---------------- headless ----------------

fn call_tool(server: &McpServer, name: &str, args: Json) -> Result<Json, String> {
    let params = Json::object(vec![("name", Json::from(name)), ("arguments", args)]);
    let request = Json::object(vec![
        ("jsonrpc", Json::from("2.0")),
        ("id", Json::from(1u64)),
        ("method", Json::from("tools/call")),
        ("params", params),
    ]);
    let ctx = RequestContext::new("headless", "local", None);
    let response = server
        .handle_message(&request, &ctx)
        .ok_or_else(|| format!("工具 {name} 没有响应"))?;
    let result = response
        .get("result")
        .ok_or_else(|| format!("工具 {name} 返回协议错误：{}", response.to_json_string()))?;
    let is_error = result
        .get("isError")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let structured = result
        .get("structuredContent")
        .cloned()
        .unwrap_or(Json::Null);
    if is_error {
        let code = structured
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_str)
            .unwrap_or("TOOL_ERROR");
        let message = structured
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Json::as_str)
            .unwrap_or("");
        return Err(format!("{code}: {message}"));
    }
    Ok(structured)
}

fn call_tool_expect_error(
    server: &McpServer,
    name: &str,
    args: Json,
) -> Result<(String, String), String> {
    match call_tool(server, name, args) {
        Ok(value) => Err(format!(
            "预期 {name} 失败但成功返回：{}",
            value.to_json_string()
        )),
        Err(err) => {
            let (code, message) = err
                .split_once(": ")
                .map(|(c, m)| (c.to_string(), m.to_string()))
                .unwrap_or_else(|| (err.clone(), String::new()));
            Ok((code, message))
        }
    }
}

fn resolve_fixture(explicit: &Option<PathBuf>, default_rel: &str) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if !path.is_file() {
            return Err(format!("夹具不存在：{}", path.display()));
        }
        return Ok(path.clone());
    }
    let candidates = [
        PathBuf::from(default_rel),
        PathBuf::from("..").join(default_rel),
        PathBuf::from("../..").join(default_rel),
        PathBuf::from("rust").join(default_rel),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "找不到默认夹具 {default_rel}；请用 --card 指定 V2/V3 卡 JSON"
    ))
}

fn run_headless(
    server: &McpServer,
    workspace: &Workspace,
    options: &HeadlessArgs,
) -> Result<(), String> {
    let card_path = resolve_fixture(&options.card, "spec/fixtures/import/st-card-v3.json")?;
    let inbox_dir = workspace.root().join("inbox");
    fs::create_dir_all(&inbox_dir).map_err(|err| err.to_string())?;
    let card_ext = card_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("json")
        .to_ascii_lowercase();
    let inbox_card_rel = format!("inbox/headless-card.{card_ext}");
    let inbox_card_abs = workspace
        .root()
        .join("inbox")
        .join(format!("headless-card.{card_ext}"));
    fs::copy(&card_path, &inbox_card_abs)
        .map_err(|err| format!("复制夹具到工作区 inbox 失败：{err}"))?;

    let mut steps: Vec<Json> = Vec::new();
    let mut push_step = |name: &str, summary: Json| {
        steps.push(Json::object(vec![
            ("step", Json::from(name)),
            ("ok", Json::from(true)),
            ("result", summary),
        ]));
    };

    // 1) 读规格
    let spec_request = Json::object(vec![
        ("jsonrpc", Json::from("2.0")),
        ("id", Json::from("spec")),
        ("method", Json::from("resources/read")),
        (
            "params",
            Json::object(vec![("uri", Json::from("weilan://spec/card-formats"))]),
        ),
    ]);
    let spec_response = server
        .handle_message(
            &spec_request,
            &RequestContext::new("headless", "local", None),
        )
        .ok_or_else(|| "resources/read 无响应".to_string())?;
    let spec_text = spec_response
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Json::as_str)
        .ok_or_else(|| format!("规格读取失败：{}", spec_response.to_json_string()))?;
    let spec_chars = spec_text.chars().count();
    if spec_chars < 100 {
        return Err("规格资源内容异常过短".to_string());
    }
    push_step(
        "read_spec",
        Json::object(vec![
            ("uri", Json::from("weilan://spec/card-formats")),
            ("chars", Json::from(spec_chars as u64)),
        ]),
    );

    // 2) 校验 V2/V3 卡 + PNG（可选）
    let validated = call_tool(
        server,
        "validate_card",
        Json::object(vec![("path", Json::from(inbox_card_rel.clone()))]),
    )?;
    let card_kind = validated
        .get("kind")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let format_version = validated
        .get("format_version")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    push_step(
        "validate_card",
        Json::object(vec![
            ("path", Json::from(inbox_card_rel.clone())),
            ("kind", Json::from(card_kind.clone())),
            ("format_version", Json::from(format_version.clone())),
            (
                "report",
                validated.get("report").cloned().unwrap_or(Json::Null),
            ),
        ]),
    );

    let png_summary = if let Some(png_explicit) = &options.png_card {
        let png_path = resolve_fixture(&Some(png_explicit.clone()), "")?;
        let png_dest = workspace.root().join("inbox").join("headless-card.png");
        fs::copy(&png_path, &png_dest).map_err(|err| format!("复制 PNG 夹具失败：{err}"))?;
        let png_result = call_tool(
            server,
            "extract_png_card",
            Json::object(vec![("path", Json::from("inbox/headless-card.png"))]),
        )?;
        let preferred = png_result
            .get("preferred")
            .and_then(Json::as_str)
            .map(Json::from)
            .unwrap_or(Json::Null);
        let warnings = png_result
            .get("warnings")
            .cloned()
            .unwrap_or(Json::Array(Vec::new()));
        push_step(
            "extract_png_card",
            Json::object(vec![
                ("preferred", preferred.clone()),
                ("warnings", warnings),
            ]),
        );
        preferred
    } else {
        Json::Null
    };

    // 3) 建作者内容包（导入卡世界书进 pack）
    let pack_id = options.pack_id.clone();
    let existing = call_tool(server, "list_packs", Json::object(vec![]))?;
    let exists = existing
        .get("packs")
        .and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .any(|p| p.get("pack_id").and_then(Json::as_str) == Some(pack_id.as_str()))
        })
        .unwrap_or(false);
    if exists {
        return Err(format!(
            "headless 工作区已存在内容包 {pack_id}；请换 --pack-id 或使用新工作区"
        ));
    }
    let created = call_tool(
        server,
        "create_pack",
        Json::object(vec![
            ("pack_id", Json::from(pack_id.clone())),
            ("title", Json::from("M6 无头验收内容包")),
            ("path", Json::from(inbox_card_rel.clone())),
        ]),
    )?;
    let lore_count = created
        .get("validation")
        .and_then(|v| v.get("lorebook_count"))
        .and_then(Json::as_u64)
        .unwrap_or(0);
    push_step(
        "create_pack",
        Json::object(vec![
            ("pack_id", Json::from(pack_id.clone())),
            ("lorebook_count", Json::from(lore_count)),
        ]),
    );

    // 4) lint + query_lore + 改一条世界书条目
    let lint = call_tool(
        server,
        "lint_worldbook",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?;
    let classify = call_tool(
        server,
        "classify_entries",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?;
    if lore_count == 0 {
        return Err("内容包内没有世界书条目（V3 夹具应内嵌 1 条 character_book 条目）".to_string());
    }
    let pack_before = call_tool(
        server,
        "get_pack",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?
    .get("pack")
    .cloned()
    .ok_or_else(|| "get_pack 缺少 pack".to_string())?;
    let original_content = pack_before
        .get("lorebooks")
        .and_then(Json::as_array)
        .and_then(|books| books.first())
        .and_then(|book| book.get("entries"))
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.get("content"))
        .and_then(Json::as_str)
        .ok_or_else(|| "世界书条目缺少 content".to_string())?
        .to_string();
    let entry_id = pack_before
        .get("lorebooks")
        .and_then(Json::as_array)
        .and_then(|books| books.first())
        .and_then(|book| book.get("entries"))
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.get("id"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let updated_content = format!("{original_content}\n（M6 无头验收：作者补注一条）");
    let ops = Json::Array(vec![Json::object(vec![
        ("op", Json::from("replace")),
        ("path", Json::from("/lorebooks/0/entries/0/content")),
        ("value", Json::from(updated_content.clone())),
    ])]);

    // 5) 非法 patch 先被拒且不落库、不产生 pending
    let bad_ops = Json::Array(vec![Json::object(vec![
        ("op", Json::from("replace")),
        ("path", Json::from("/card")),
        ("value", Json::from("not-a-card-object")),
    ])]);
    let (bad_code, bad_message) = call_tool_expect_error(
        server,
        "preview_patch",
        Json::object(vec![
            ("target_type", Json::from("pack")),
            ("target_id", Json::from(pack_id.clone())),
            ("ops", bad_ops),
            ("summary", Json::from("非法 patch 应被拒")),
        ]),
    )?;
    let pack_after_bad = call_tool(
        server,
        "get_pack",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?
    .get("pack")
    .cloned()
    .unwrap_or(Json::Null);
    if pack_after_bad != pack_before {
        return Err("非法 patch 被拒后内容包却发生变化".to_string());
    }
    let diff_after_bad = call_tool(
        server,
        "diff_pack",
        Json::object(vec![
            ("target_type", Json::from("pack")),
            ("target_id", Json::from(pack_id.clone())),
        ]),
    )?;
    let pending_after_bad = diff_after_bad
        .get("pending_count")
        .and_then(Json::as_u64)
        .unwrap_or(1);
    if pending_after_bad != 0 {
        return Err("非法 patch 被拒后仍产生 pending".to_string());
    }
    push_step(
        "reject_invalid_patch",
        Json::object(vec![
            ("code", Json::from(bad_code)),
            ("message", Json::from(bad_message)),
            ("pack_unchanged", Json::from(true)),
            ("pending_count", Json::from(0u64)),
        ]),
    );

    // 6) preview_patch（候选 + diff）→ dry-run → apply_patch
    let preview = call_tool(
        server,
        "preview_patch",
        Json::object(vec![
            ("target_type", Json::from("pack")),
            ("target_id", Json::from(pack_id.clone())),
            ("ops", ops.clone()),
            ("summary", Json::from("M6 无头验收：更新一条世界书条目")),
        ]),
    )?;
    let patch_id = preview
        .get("patch_id")
        .and_then(Json::as_str)
        .ok_or_else(|| "preview_patch 缺少 patch_id".to_string())?
        .to_string();
    let diff_len = preview
        .get("diff")
        .and_then(Json::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    if diff_len == 0 {
        return Err("preview_patch 返回空 diff".to_string());
    }
    let pack_after_preview = call_tool(
        server,
        "get_pack",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?
    .get("pack")
    .cloned()
    .unwrap_or(Json::Null);
    if pack_after_preview != pack_before {
        return Err("preview_patch 阶段不应修改内容包".to_string());
    }
    let dry_run = call_tool(
        server,
        "apply_patch",
        Json::object(vec![
            ("patch_id", Json::from(patch_id.clone())),
            ("dry_run", Json::from(true)),
        ]),
    )?;
    if dry_run.get("applied").and_then(Json::as_bool) != Some(false) {
        return Err("dry_run 不应落库".to_string());
    }
    let applied = call_tool(
        server,
        "apply_patch",
        Json::object(vec![
            ("patch_id", Json::from(patch_id.clone())),
            ("backup", Json::from(true)),
        ]),
    )?;
    if applied.get("applied").and_then(Json::as_bool) != Some(true) {
        return Err("apply_patch 未成功应用".to_string());
    }
    let pack_after_apply = call_tool(
        server,
        "get_pack",
        Json::object(vec![("pack_id", Json::from(pack_id.clone()))]),
    )?
    .get("pack")
    .cloned()
    .unwrap_or(Json::Null);
    let content_after = pack_after_apply
        .get("lorebooks")
        .and_then(Json::as_array)
        .and_then(|books| books.first())
        .and_then(|book| book.get("entries"))
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.get("content"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    if content_after != updated_content {
        return Err("apply_patch 后世界书条目内容未更新".to_string());
    }
    push_step(
        "preview_and_apply_patch",
        Json::object(vec![
            ("patch_id", Json::from(patch_id.clone())),
            ("entry_id", Json::from(entry_id)),
            ("diff_count", Json::from(diff_len as u64)),
            (
                "diff",
                preview
                    .get("diff")
                    .cloned()
                    .unwrap_or(Json::Array(Vec::new())),
            ),
            ("dry_run_not_persisted", Json::from(true)),
            (
                "revision_after",
                applied
                    .get("revision_after")
                    .cloned()
                    .unwrap_or(Json::from(0u64)),
            ),
            (
                "backup_path",
                applied.get("backup_path").cloned().unwrap_or(Json::Null),
            ),
        ]),
    );

    // 7) 无头推演 3 回合
    let ticks = call_tool(
        server,
        "simulate_tick",
        Json::object(vec![
            ("ticks", Json::from(3u64)),
            ("seed", Json::from("weilan-m6-headless")),
            ("world_id", Json::from("weilan-m6-headless")),
        ]),
    )?;
    let scenario = call_tool(
        server,
        "run_scenario",
        Json::object(vec![
            ("pack_id", Json::from(pack_id.clone())),
            ("turns", Json::from(options.turns)),
            ("seed", Json::from("weilan-m6-headless")),
        ]),
    )?;
    let scenario_results = scenario
        .get("results")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    if scenario_results.len() as u64 != options.turns {
        return Err("run_scenario 回合数与请求不一致".to_string());
    }
    push_step(
        "headless_simulation",
        Json::object(vec![
            ("simulate_ticks", Json::from(3u64)),
            (
                "last_state_hash",
                ticks.get("last_state_hash").cloned().unwrap_or(Json::Null),
            ),
            ("scenario_turns", Json::from(options.turns)),
            (
                "scenario_world_hash",
                scenario.get("world_hash").cloned().unwrap_or(Json::Null),
            ),
            (
                "lore_turns",
                scenario
                    .get("lore_turns")
                    .cloned()
                    .unwrap_or(Json::Array(Vec::new())),
            ),
        ]),
    );

    // 8) 导出卡 + 自检再导入
    let exported = call_tool(
        server,
        "export_card",
        Json::object(vec![
            ("pack_id", Json::from(pack_id.clone())),
            ("format", Json::from("v3")),
            ("out", Json::from("exports/headless-export-v3.json")),
        ]),
    )?;
    let export_path = exported
        .get("path")
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let revalidate = call_tool(
        server,
        "validate_card",
        Json::object(vec![("path", Json::from(export_path.clone()))]),
    )?;
    push_step(
        "export_card",
        Json::object(vec![
            ("path", Json::from(export_path.clone())),
            (
                "sha256",
                exported.get("sha256").cloned().unwrap_or(Json::Null),
            ),
            (
                "bytes",
                exported.get("bytes").cloned().unwrap_or(Json::Null),
            ),
            (
                "revalidate_ok",
                Json::from(revalidate.get("ok").and_then(Json::as_bool) == Some(true)),
            ),
        ]),
    );

    // 审计摘要（包含被拒非法 patch）
    let audit = call_tool(
        server,
        "audit_tail",
        Json::object(vec![("limit", Json::from(50u64))]),
    )?;
    let audit_count = audit.get("count").and_then(Json::as_u64).unwrap_or(0);
    let reject_audited = audit
        .get("entries")
        .and_then(Json::as_array)
        .map(|entries| {
            entries.iter().any(|entry| {
                entry.get("action").and_then(Json::as_str) == Some("tool:preview_patch")
                    && entry.get("outcome").and_then(Json::as_str) == Some("error")
            })
        })
        .unwrap_or(false);
    if !reject_audited {
        return Err("审计日志未记录被拒的非法 patch".to_string());
    }

    let summary = Json::object(vec![
        ("ok", Json::from(true)),
        ("mode", Json::from("headless")),
        ("pack_id", Json::from(pack_id.clone())),
        ("card_kind", Json::from(card_kind)),
        ("format_version", Json::from(format_version)),
        ("png_preferred", png_summary),
        ("steps", Json::Array(steps)),
        ("audit_count", Json::from(audit_count)),
        ("audit_reject_recorded", Json::from(reject_audited)),
        ("player_save_touched", Json::from(false)),
        ("no_llm_called", Json::from(true)),
        (
            "lint",
            Json::object(vec![
                ("ok", lint.get("ok").cloned().unwrap_or(Json::Null)),
                (
                    "issue_count",
                    lint.get("issue_count").cloned().unwrap_or(Json::from(0u64)),
                ),
            ]),
        ),
        (
            "classify_summary",
            classify.get("summary").cloned().unwrap_or(Json::Null),
        ),
        (
            "workspace",
            Json::from(workspace.root().to_string_lossy().to_string()),
        ),
    ]);
    if let Some(report_path) = &options.report {
        if let Some(parent) = report_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
        }
        write_markdown_report(report_path, &summary).map_err(|err| err.to_string())?;
        eprintln!(
            "weilan-mcp-bin: headless report written to {}",
            report_path.display()
        );
    }
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    writeln!(lock, "{}", summary.to_json_string()).map_err(|err| err.to_string())?;
    Ok(())
}

fn write_markdown_report(path: &Path, summary: &Json) -> std::io::Result<()> {
    let mut text = String::from("# 微澜 M6 无头验收报告\n\n");
    text.push_str(&format!(
        "- 结果：**{}**\n- 内容包：`{}`\n- 卡片：{} / {}\n- 审计条数：{}\n- 审计记录被拒非法 patch：{}\n- 玩家存档：未触碰（独立作者工作区）\n\n",
        if summary.get("ok").and_then(Json::as_bool) == Some(true) { "通过" } else { "失败" },
        summary.get("pack_id").and_then(Json::as_str).unwrap_or(""),
        summary.get("card_kind").and_then(Json::as_str).unwrap_or(""),
        summary.get("format_version").and_then(Json::as_str).unwrap_or(""),
        summary.get("audit_count").and_then(Json::as_u64).unwrap_or(0),
        summary.get("audit_reject_recorded").and_then(Json::as_bool).unwrap_or(false),
    ));
    text.push_str("## 步骤\n\n");
    if let Some(steps) = summary.get("steps").and_then(Json::as_array) {
        for step in steps {
            let name = step.get("step").and_then(Json::as_str).unwrap_or("");
            let result = step
                .get("result")
                .map(Json::to_json_string)
                .unwrap_or_default();
            text.push_str(&format!("- `{name}`：`{result}`\n"));
        }
    }
    text.push_str("\n## 原始读数\n\n```json\n");
    text.push_str(&pretty_json(summary));
    text.push_str("\n```\n");
    fs::write(path, text)
}

fn pretty_json(value: &Json) -> String {
    fn indent(value: &Json, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        let pad_inner = "  ".repeat(depth + 1);
        match value {
            Json::Object(map) => {
                if map.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                let len = map.len();
                for (index, (key, item)) in map.iter().enumerate() {
                    out.push_str(&pad_inner);
                    out.push_str(&Json::from(key.clone()).to_json_string());
                    out.push_str(": ");
                    indent(item, depth + 1, out);
                    if index + 1 < len {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&pad);
                out.push('}');
            }
            Json::Array(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push_str("[\n");
                let len = items.len();
                for (index, item) in items.iter().enumerate() {
                    out.push_str(&pad_inner);
                    indent(item, depth + 1, out);
                    if index + 1 < len {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&pad);
                out.push(']');
            }
            other => out.push_str(&other.to_json_string()),
        }
    }
    let mut out = String::new();
    indent(value, 0, &mut out);
    out
}

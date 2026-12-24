// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的 JSON-RPC 2.0 协议面。
//!
//! 本文件职责：`McpServer::handle_message` 处理 JSON-RPC 2.0 单条/批量消息，支持 initialize、ping、
//! tools/list、tools/call、resources/list、resources/read、resources/templates/list、prompts/list。
//! 口径：同一套 ToolRouter 服务三种传输；协议错误返回标准 JSON-RPC error；工具执行错误按 MCP 约定
//! 返回 `isError:true` 的工具结果并已写审计；不记录工具日志到 stdout（stdout 只走协议）。
//! 依赖边界：std + world-core + 本 crate tools/resources/transport。

use crate::McpError;
use crate::resources;
use crate::tools::ToolRouter;
use crate::transport::RequestContext;
use crate::util::error_result;
use crate::workspace::Workspace;
use world_core::Json;

#[derive(Debug, Clone)]
pub struct McpServer {
    router: ToolRouter,
    protocol_version: String,
}

impl McpServer {
    pub fn new(workspace: Workspace) -> Self {
        Self {
            router: ToolRouter::new(workspace),
            protocol_version: "2025-06-18".to_string(),
        }
    }

    pub fn router(&self) -> &ToolRouter {
        &self.router
    }

    /// 处理一条 JSON-RPC 消息（对象或批量数组）；通知返回 None。
    pub fn handle_message(&self, message: &Json, ctx: &RequestContext) -> Option<Json> {
        match message {
            Json::Array(items) => {
                if items.is_empty() {
                    return Some(jsonrpc_error(
                        &Json::Null,
                        -32600,
                        "Invalid Request: empty batch",
                    ));
                }
                let responses: Vec<Json> = items
                    .iter()
                    .filter_map(|item| self.handle_single(item, ctx))
                    .collect();
                if responses.is_empty() {
                    None
                } else {
                    Some(Json::Array(responses))
                }
            }
            _ => self.handle_single(message, ctx),
        }
    }

    fn handle_single(&self, message: &Json, ctx: &RequestContext) -> Option<Json> {
        let Some(obj) = message.as_object() else {
            return Some(jsonrpc_error(&Json::Null, -32600, "Invalid Request"));
        };
        let id = obj.get("id").cloned();
        let is_notification = id.is_none();
        let reply_id = id.unwrap_or(Json::Null);
        if obj.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
            return if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    &reply_id,
                    -32600,
                    "Invalid Request: jsonrpc 必须为 2.0",
                ))
            };
        }
        let Some(method) = obj.get("method").and_then(Json::as_str) else {
            return if is_notification {
                None
            } else {
                Some(jsonrpc_error(
                    &reply_id,
                    -32600,
                    "Invalid Request: 缺少 method",
                ))
            };
        };
        let params = obj.get("params").cloned().unwrap_or(Json::Null);
        if is_notification {
            // notifications/initialized、notifications/cancelled 等：不需要响应。
            return None;
        }
        let response = match self.dispatch(method, &params, ctx) {
            Ok(result) => jsonrpc_result(&reply_id, result),
            Err(RpcError::MethodNotFound(method)) => {
                jsonrpc_error(&reply_id, -32601, &format!("Method not found: {method}"))
            }
            Err(RpcError::InvalidParams(message)) => {
                jsonrpc_error(&reply_id, -32602, &format!("Invalid params: {message}"))
            }
            Err(RpcError::ResourceNotFound(uri)) => {
                jsonrpc_error(&reply_id, -32002, &format!("Resource not found: {uri}"))
            }
            Err(RpcError::Internal(message)) => jsonrpc_error(&reply_id, -32603, &message),
        };
        Some(response)
    }

    fn dispatch(
        &self,
        method: &str,
        params: &Json,
        ctx: &RequestContext,
    ) -> Result<Json, RpcError> {
        match method {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Json::as_str)
                    .unwrap_or(&self.protocol_version)
                    .to_string();
                let version = if requested.is_empty() {
                    self.protocol_version.clone()
                } else {
                    requested
                };
                Ok(Json::object(vec![
                    ("protocolVersion", Json::from(version)),
                    (
                        "capabilities",
                        Json::object(vec![
                            (
                                "tools",
                                Json::object(vec![("listChanged", Json::from(false))]),
                            ),
                            (
                                "resources",
                                Json::object(vec![
                                    ("subscribe", Json::from(false)),
                                    ("listChanged", Json::from(false)),
                                ]),
                            ),
                            (
                                "prompts",
                                Json::object(vec![("listChanged", Json::from(false))]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::object(vec![
                            ("name", Json::from("weilan-mcp")),
                            ("version", Json::from(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                    (
                        "instructions",
                        Json::from(
                            "微澜作者侧独立 MCP：只读规格在 resources；所有内容写入先 preview_patch 再 apply_patch；不直连玩家存档，不执行外部 CSS/JS/SillyTavern 脚本。",
                        ),
                    ),
                ]))
            }
            "ping" => Ok(Json::object(Vec::new())),
            "tools/list" => Ok(Json::object(vec![("tools", self.router.list_tools())])),
            "tools/call" => {
                let Some(_) = params.as_object() else {
                    return Err(RpcError::InvalidParams("params 必须是对象".to_string()));
                };
                let Some(name) = params.get("name").and_then(Json::as_str) else {
                    return Err(RpcError::InvalidParams("tools/call 缺少 name".to_string()));
                };
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| Json::object(Vec::new()));
                match self.router.call(name, &arguments, ctx) {
                    Ok(value) => Ok(tool_result(&value, false)),
                    Err(err) => Ok(tool_error_result(&err)),
                }
            }
            "resources/list" => Ok(Json::object(vec![(
                "resources",
                resources::list_resources(),
            )])),
            "resources/templates/list" => Ok(Json::object(vec![(
                "resourceTemplates",
                Json::Array(Vec::new()),
            )])),
            "resources/read" => {
                let Some(uri) = params.get("uri").and_then(Json::as_str) else {
                    return Err(RpcError::InvalidParams(
                        "resources/read 缺少 uri".to_string(),
                    ));
                };
                match resources::read_resource(uri) {
                    Ok(value) => Ok(value),
                    Err(err) if err.code == "RESOURCE_NOT_FOUND" => {
                        Err(RpcError::ResourceNotFound(uri.to_string()))
                    }
                    Err(err) => Err(RpcError::Internal(err.message)),
                }
            }
            "prompts/list" => Ok(Json::object(vec![("prompts", Json::Array(Vec::new()))])),
            other => Err(RpcError::MethodNotFound(other.to_string())),
        }
    }
}

enum RpcError {
    MethodNotFound(String),
    InvalidParams(String),
    ResourceNotFound(String),
    Internal(String),
}

fn tool_result(value: &Json, is_error: bool) -> Json {
    Json::object(vec![
        (
            "content",
            Json::Array(vec![Json::object(vec![
                ("type", Json::from("text")),
                ("text", Json::from(value.to_json_string())),
            ])]),
        ),
        ("structuredContent", value.clone()),
        ("isError", Json::from(is_error)),
    ])
}

fn tool_error_result(err: &McpError) -> Json {
    let payload = error_result(err);
    tool_result(&payload, true)
}

fn jsonrpc_result(id: &Json, result: Json) -> Json {
    Json::object(vec![
        ("jsonrpc", Json::from("2.0")),
        ("id", id.clone()),
        ("result", result),
    ])
}

pub fn jsonrpc_error(id: &Json, code: i64, message: &str) -> Json {
    Json::object(vec![
        ("jsonrpc", Json::from("2.0")),
        ("id", id.clone()),
        (
            "error",
            Json::object(vec![
                ("code", Json::from(code)),
                ("message", Json::from(message)),
            ]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;

    fn test_server(tag: &str) -> (McpServer, std::path::PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-server-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).unwrap();
        (McpServer::new(ws), dir)
    }

    fn ctx() -> RequestContext {
        RequestContext::new("test", "127.0.0.1", None)
    }

    #[test]
    fn initialize_tools_list_and_resources_work() {
        let (server, dir) = test_server("init");
        let init = world_core::json::parse_str("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}").unwrap();
        let resp = server.handle_message(&init, &ctx()).unwrap();
        assert_eq!(resp.get("id").and_then(Json::as_i64), Some(1));
        assert!(
            resp.get("result")
                .and_then(|r| r.get("serverInfo"))
                .and_then(|s| s.get("name"))
                .and_then(Json::as_str)
                == Some("weilan-mcp")
        );

        let list = world_core::json::parse_str(
            "{\"jsonrpc\":\"2.0\",\"id\":\"abc\",\"method\":\"tools/list\"}",
        )
        .unwrap();
        let resp = server.handle_message(&list, &ctx()).unwrap();
        let tools = resp
            .get("result")
            .and_then(|r| r.get("tools"))
            .and_then(Json::as_array)
            .unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(Json::as_str))
            .collect();
        for required in [
            "validate_card",
            "parse_card",
            "extract_png_card",
            "normalize_card",
            "export_card",
            "lint_worldbook",
            "classify_entries",
            "query_lore",
            "export_web_book",
            "check_web_vars",
            "import_web_configurator",
            "parse_dot",
            "validate_graph",
            "export_dot",
            "upsert_node",
            "upsert_edge",
            "propose_condition",
            "preview_patch",
            "apply_patch",
            "diff_pack",
            "run_scenario",
            "simulate_tick",
            "import_report",
            "validate_theme",
            "read_theme",
            "upsert_theme_tokens",
            "preview_theme",
            "convert_silly_theme",
            "diff_theme",
            "bundle_theme",
            "export_theme",
            "attach_theme_to_pack",
        ] {
            assert!(names.contains(&required), "缺少工具 {required}");
        }
        let preview = tools
            .iter()
            .find(|t| t.get("name").and_then(Json::as_str) == Some("preview_patch"))
            .unwrap();
        let ops = preview
            .get("inputSchema")
            .and_then(|s| s.get("properties"))
            .and_then(|p| p.get("ops"))
            .unwrap();
        assert_eq!(ops.get("type").and_then(Json::as_str), Some("array"));
        assert_eq!(
            ops.get("items")
                .and_then(|i| i.get("type"))
                .and_then(Json::as_str),
            Some("object")
        );

        let read = world_core::json::parse_str("{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"resources/read\",\"params\":{\"uri\":\"weilan://spec/theme\"}}").unwrap();
        let resp = server.handle_message(&read, &ctx()).unwrap();
        let text = resp
            .get("result")
            .and_then(|r| r.get("contents"))
            .and_then(Json::as_array)
            .unwrap()[0]
            .get("text")
            .and_then(Json::as_str)
            .unwrap();
        assert!(text.contains("主题包规范"));
        let web_spec = world_core::json::parse_str(
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"resources/read\",\"params\":{\"uri\":\"weilan://spec/web-platform\"}}",
        )
        .unwrap();
        let resp = server.handle_message(&web_spec, &ctx()).unwrap();
        let web_spec_text = resp
            .get("result")
            .and_then(|r| r.get("contents"))
            .and_then(Json::as_array)
            .unwrap()[0]
            .get("text")
            .and_then(Json::as_str)
            .unwrap();
        assert!(web_spec_text.contains("group"));
        assert!(web_spec_text.contains("inclusion_group"));
        assert!(web_spec_text.contains("ai_variable_json"));

        let configurator_spec = world_core::json::parse_str(
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"resources/read\",\"params\":{\"uri\":\"weilan://spec/web-configurator\"}}",
        )
        .unwrap();
        let resp = server.handle_message(&configurator_spec, &ctx()).unwrap();
        let configurator_spec_text = resp
            .get("result")
            .and_then(|r| r.get("contents"))
            .and_then(Json::as_array)
            .unwrap()[0]
            .get("text")
            .and_then(Json::as_str)
            .unwrap();
        assert!(configurator_spec_text.contains("import_web_configurator"));
        assert!(configurator_spec_text.contains("draft_persona"));
        assert!(configurator_spec_text.contains("preview_template"));

        let missing = world_core::json::parse_str("{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"nope\",\"arguments\":{}}}").unwrap();
        let resp = server.handle_message(&missing, &ctx()).unwrap();
        assert_eq!(
            resp.get("result")
                .and_then(|r| r.get("isError"))
                .and_then(Json::as_bool),
            Some(true)
        );
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn invalid_requests_and_notifications() {
        let (server, dir) = test_server("proto");
        let note = world_core::json::parse_str(
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
        )
        .unwrap();
        assert!(server.handle_message(&note, &ctx()).is_none());
        let bad = world_core::json::parse_str("{\"id\":7,\"method\":\"ping\"}").unwrap();
        let resp = server.handle_message(&bad, &ctx()).unwrap();
        assert_eq!(
            resp.get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32600)
        );
        let unknown =
            world_core::json::parse_str("{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"foo/bar\"}")
                .unwrap();
        let resp = server.handle_message(&unknown, &ctx()).unwrap();
        assert_eq!(
            resp.get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_i64),
            Some(-32601)
        );
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn lint_worldbook_warns_on_hot_key() {
        let (server, dir) = test_server("lint-hot");
        let mut entries = Vec::new();
        for idx in 0..10 {
            let mut keys = vec![format!("词条{idx}")];
            if idx < 2 {
                keys.push("潮汐".to_string());
            }
            entries.push(world_core::Json::object(vec![
                ("id", Json::from(format!("e-{idx}"))),
                (
                    "keys",
                    world_core::Json::Array(keys.into_iter().map(Json::from).collect()),
                ),
                ("content", Json::from(format!("条目正文 {idx}"))),
            ]));
        }
        let book = world_core::Json::object(vec![
            ("schema_version", Json::from(1u32)),
            ("lore_id", Json::from("lore-hot")),
            ("scope", Json::from("world")),
            ("entries", world_core::Json::Array(entries)),
        ]);
        let args = world_core::Json::object(vec![("lorebook", book)]);
        let result = server
            .router
            .call("lint_worldbook", &args, &ctx())
            .expect("lint 应返回结果");
        let issues = result
            .get("issues")
            .and_then(Json::as_array)
            .expect("issues");
        let hot = issues.iter().find(|issue| {
            issue.get("code").and_then(Json::as_str) == Some("HOT_KEY")
                && issue.get("severity").and_then(Json::as_str) == Some("warning")
        });
        assert!(hot.is_some(), "应提示宽关键词：{issues:?}");
        let message = hot
            .and_then(|issue| issue.get("message"))
            .and_then(Json::as_str)
            .unwrap();
        assert!(message.contains("潮汐"));
        assert!(message.contains("2/10"));
        crate::util::remove_dir_best_effort(&dir);
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的工具路由与实现。
//!
//! 本文件职责：`ToolRouter` 暴露 tools/list 与 tools/call，实现卡、世界书、关系图、补丁、验证、导入报告工具；
//! 主题工具委托 `theme_tools`；每次调用记录审计日志。
//! 口径：校验复用 world-card / world-lore / world-sim / 本地 patch 校验（不另写假校验）；
//! 内容包 / 主题 JSON 写入走「先提议后应用」patch；不提供裸 SQL、不直连玩家存档、不执行外部 CSS/JS/SillyTavern 脚本。
//! 依赖边界：std + world-core + world-card + world-lore + world-sim + 本 crate 其他模块。

use crate::McpError;
use crate::audit::{AuditEntry, AuditLog};
use crate::graph;
use crate::patch::{self, apply_patch, propose_patch};
use crate::theme_tools;
use crate::transport::RequestContext;
use crate::util::{
    error_result, json_f64, json_sha256, obj_insert, opt_bool, opt_str, opt_u64, parse_json_arg,
    req_str, write_json_atomic,
};
use crate::workspace::{ALLOWED_READ_PREFIXES, ALLOWED_WRITE_PREFIXES, Workspace};
use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, sha256_hex};
use world_lore::{LoreBook, LoreQuery, LoreScope, LoreSource};

#[derive(Debug, Clone)]
pub struct ToolRouter {
    workspace: Workspace,
    audit: AuditLog,
}

impl ToolRouter {
    pub fn new(workspace: Workspace) -> Self {
        let audit = AuditLog::at(&workspace);
        Self { workspace, audit }
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn audit_log(&self) -> &AuditLog {
        &self.audit
    }

    pub fn call(&self, name: &str, args: &Json, ctx: &RequestContext) -> Result<Json, McpError> {
        if !args.is_object() && !args.is_null() {
            let err = McpError::invalid_params("工具 arguments 必须是对象");
            self.record(ctx, name, &Err(err.clone()));
            return Err(err);
        }
        let empty = Json::object(Vec::new());
        let effective = if args.is_null() { &empty } else { args };
        let result = match name {
            // 内容包与卡
            "create_pack" => self.create_pack(effective),
            "list_packs" => self.list_packs(),
            "get_pack" => self.get_pack(effective),
            "validate_card" => self.validate_card(effective),
            "parse_card" => self.parse_card(effective),
            "extract_png_card" => self.extract_png_card(effective),
            "normalize_card" => self.normalize_card(effective),
            "export_card" => self.export_card(effective),
            // 世界书
            "lint_worldbook" => self.lint_worldbook(effective),
            "classify_entries" => self.classify_entries(effective),
            "query_lore" => self.query_lore(effective),
            "export_web_book" => self.export_web_book(effective),
            "check_web_vars" => self.check_web_vars(effective),
            "import_web_configurator" => self.import_web_configurator(effective),
            // 关系图
            "parse_dot" => self.tool_parse_dot(effective),
            "validate_graph" => self.tool_validate_graph(effective),
            "export_dot" => self.tool_export_dot(effective),
            "upsert_node" => self.tool_upsert_node(effective),
            "upsert_edge" => self.tool_upsert_edge(effective),
            "propose_condition" => self.tool_propose_condition(effective),
            // 补丁
            "preview_patch" => self.tool_preview_patch(effective),
            "apply_patch" => self.tool_apply_patch(effective),
            "diff_pack" => self.tool_diff_pack(effective),
            // 验证
            "run_scenario" => self.run_scenario(effective),
            "simulate_tick" => self.simulate_tick(effective),
            "import_report" => self.import_report(effective),
            // 主题（委托 theme_tools）
            "create_theme"
            | "validate_theme"
            | "read_theme"
            | "upsert_theme_tokens"
            | "set_theme_asset"
            | "remove_theme_asset"
            | "preview_theme"
            | "convert_silly_theme"
            | "diff_theme"
            | "bundle_theme"
            | "export_theme"
            | "attach_theme_to_pack"
            | "detach_theme_from_pack"
            | "delete_theme" => theme_tools::call(&self.workspace, name, effective),
            // 审计查询
            "audit_tail" => self.audit_tail(effective),
            _ => Err(McpError::new("UNKNOWN_TOOL", format!("未知工具：{name}"))),
        };
        self.record(ctx, name, &result);
        result
    }

    fn record(&self, ctx: &RequestContext, name: &str, result: &Result<Json, McpError>) {
        let mut patch_id = None;
        let mut detail = String::new();
        let (outcome, code) = match result {
            Ok(value) => {
                patch_id = value
                    .get("patch_id")
                    .and_then(Json::as_str)
                    .map(str::to_string);
                if let Some(ok) = value.get("ok").and_then(Json::as_bool) {
                    if !ok {
                        detail = "tool returned ok=false".to_string();
                    }
                }
                ("ok", "OK")
            }
            Err(err) => {
                detail = err.message.chars().take(240).collect();
                ("error", err.code.as_str())
            }
        };
        self.audit.record(&AuditEntry {
            transport: ctx.transport.clone(),
            peer: ctx.peer.clone(),
            origin: ctx.origin.clone(),
            action: format!("tool:{name}"),
            patch_id,
            outcome: outcome.to_string(),
            code: code.to_string(),
            detail,
        });
    }

    pub fn list_tools(&self) -> Json {
        let t = |name: &str, description: &str, props: Vec<(&str, &str)>, required: Vec<&str>| {
            Json::object(vec![
                ("name", Json::from(name)),
                ("description", Json::from(description)),
                ("inputSchema", schema_object(&props, &required)),
            ])
        };
        let mut tools = vec![
            t(
                "create_pack",
                "从 V2/V3 角色卡（JSON 对象/字符串或工作区 inbox 下的 JSON/PNG 路径）创建作者内容包；本地校验后落 packs/<id>/pack.json。",
                vec![
                    ("pack_id", "string"),
                    ("title", "string"),
                    ("card", "json"),
                    ("path", "string"),
                    ("lorebooks", "json"),
                    ("themes", "array"),
                ],
                vec!["pack_id"],
            ),
            t("list_packs", "列出工作区内内容包摘要。", vec![], vec![]),
            t(
                "get_pack",
                "读取指定内容包（含修订号与校验预览）。",
                vec![("pack_id", "string")],
                vec!["pack_id"],
            ),
            t(
                "validate_card",
                "用 world-card 校验 V2/V3 角色卡（JSON 或 inbox 内 JSON/PNG 路径），返回导入报告与归一化卡。",
                vec![("card", "json"), ("path", "string")],
                vec![],
            ),
            t(
                "parse_card",
                "解析角色卡为微澜归一化中间表示（identity / psychology / static_layer / lorebooks）。",
                vec![("card", "json"), ("path", "string")],
                vec![],
            ),
            t(
                "extract_png_card",
                "读取 inbox 内 PNG 角色卡的 chara / ccv3 文本块；两者同时存在时优先 ccv3 并给 warning，返回原图资产信息。",
                vec![("path", "string")],
                vec!["path"],
            ),
            t(
                "normalize_card",
                "把 V2/V3 卡归一化为标准微澜中间格式（不写库）。",
                vec![("card", "json"), ("path", "string")],
                vec![],
            ),
            t(
                "export_card",
                "从内容包（或 inline card）导出 V2/V3 角色卡到 exports/，可指定格式与输出相对路径。",
                vec![
                    ("pack_id", "string"),
                    ("card", "json"),
                    ("format", "string"),
                    ("out", "string"),
                    ("name", "string"),
                ],
                vec![],
            ),
            t(
                "lint_worldbook",
                "对世界书（inline 或 pack_id）运行 world_lore 解析与作者侧 lint，返回稳定 code 列表。",
                vec![("lorebook", "json"), ("pack_id", "string")],
                vec![],
            ),
            t(
                "classify_entries",
                "按世界书分类规范为条目给出确定性分类（静态设定 / 实体档案 / 规则约束 / 特殊节点 / 氛围描写）。",
                vec![("lorebook", "json"), ("pack_id", "string")],
                vec![],
            ),
            t(
                "query_lore",
                "用 world-lore 引擎执行确定性关键词检索（复用递归、概率、预算、包含组与时间窗口）。",
                vec![
                    ("lorebook", "json"),
                    ("pack_id", "string"),
                    ("text", "string"),
                    ("seed", "string"),
                    ("turn_id", "string"),
                    ("max_hops", "number"),
                    ("budget_chars", "number"),
                    ("scan_messages", "number"),
                    ("case_sensitive", "boolean"),
                    ("message_index", "number"),
                ],
                vec!["text"],
            ),
            t(
                "parse_dot",
                "复用 world-card preview_dot 解析 DOT 关系图文本（或 inbox 下 .dot 文件），返回预览与未提交图对象。",
                vec![("dot", "string"), ("path", "string")],
                vec![],
            ),
            t(
                "validate_graph",
                "校验图对象（或 pack_id 当前图）：节点唯一、边端点存在、无条件边不成环，条件边可成环。",
                vec![("graph", "json"), ("pack_id", "string")],
                vec![],
            ),
            t(
                "export_dot",
                "把已校验的图导出为 DOT 文本（可写到 exports/ 文件）。",
                vec![("graph", "json"), ("pack_id", "string"), ("out", "string")],
                vec![],
            ),
            t(
                "upsert_node",
                "新增或更新图节点；inline 返回新图，带 pack_id 时生成 /graph 的 pending patch（不直接落库）。",
                vec![
                    ("graph", "json"),
                    ("pack_id", "string"),
                    ("node", "json"),
                    ("id", "string"),
                    ("label", "string"),
                    ("summary", "string"),
                ],
                vec![],
            ),
            t(
                "upsert_edge",
                "新增或更新图边（支持 condition）；inline 返回新图，带 pack_id 时生成 pending patch。",
                vec![
                    ("graph", "json"),
                    ("pack_id", "string"),
                    ("edge", "json"),
                    ("from", "string"),
                    ("to", "string"),
                    ("label", "string"),
                    ("condition", "string"),
                ],
                vec![],
            ),
            t(
                "propose_condition",
                "为已有边提议条件（不改写无条件边为默认）；inline 返回建议图，带 pack_id 时生成 pending patch。",
                vec![
                    ("graph", "json"),
                    ("pack_id", "string"),
                    ("from", "string"),
                    ("to", "string"),
                    ("edge_id", "string"),
                    ("condition", "string"),
                ],
                vec!["condition"],
            ),
            t(
                "preview_patch",
                "先提议后应用：对内容包/主题包应用 JSON 补丁 op 得候选，复用本地校验并输出逐路径 diff 与 patch_id（不落库）。",
                vec![
                    ("target_type", "string"),
                    ("target_id", "string"),
                    ("pack_id", "string"),
                    ("theme_id", "string"),
                    ("ops", "array"),
                    ("summary", "string"),
                ],
                vec!["ops"],
            ),
            t(
                "apply_patch",
                "凭 patch_id 应用已提议补丁：校验基线 sha 与本地校验、支持 dry_run 与备份；非法/过期补丁拒绝且不落库并写审计。",
                vec![
                    ("patch_id", "string"),
                    ("dry_run", "boolean"),
                    ("backup", "boolean"),
                ],
                vec!["patch_id"],
            ),
            t(
                "diff_pack",
                "对比内容包/主题包当前状态与 pending patch（不指定 patch_id 时列出全部 pending diff）。",
                vec![
                    ("target_type", "string"),
                    ("target_id", "string"),
                    ("pack_id", "string"),
                    ("theme_id", "string"),
                    ("patch_id", "string"),
                ],
                vec![],
            ),
            t(
                "run_scenario",
                "无头推演场景：在内存沙盒初始化世界，按回合执行 apply_input + sim_tick，返回确定性 outcome 列表（不写存档）。",
                vec![
                    ("pack_id", "string"),
                    ("seed", "string"),
                    ("turns", "number"),
                    ("input", "string"),
                ],
                vec![],
            ),
            t(
                "simulate_tick",
                "无头推演 N 个 tick（默认 1，上限 100），返回 SimOutcome 与状态哈希；纯内存、不触碰玩家存档。",
                vec![
                    ("seed", "string"),
                    ("world_id", "string"),
                    ("ticks", "number"),
                    ("tick_minutes", "number"),
                    ("player_location", "string"),
                    ("action", "string"),
                ],
                vec![],
            ),
            t(
                "import_report",
                "返回一张卡/世界书的 world-card ImportReport（来自 inline、inbox 路径或 pack_id）。",
                vec![("card", "json"), ("path", "string"), ("pack_id", "string")],
                vec![],
            ),
            t(
                "create_theme",
                "创建主题包 themes/<id>/theme.json（若不存在）；随后可 set_theme_asset / upsert_theme_tokens。",
                vec![
                    ("theme_id", "string"),
                    ("name", "string"),
                    ("version", "string"),
                    ("extends", "string"),
                    ("tokens", "json"),
                ],
                vec!["theme_id", "name"],
            ),
            t(
                "validate_theme",
                "复用 world-theme ThemePack::from_json + validate 校验主题包，并核对资源文件存在、字节数、sha256 与体积上限。",
                vec![("theme_id", "string"), ("theme", "json")],
                vec![],
            ),
            t(
                "read_theme",
                "读取主题包 JSON、资源列表、解析后的 token（含 extends）与工作区引用计数。",
                vec![("theme_id", "string")],
                vec!["theme_id"],
            ),
            t(
                "upsert_theme_tokens",
                "更新主题 token（按 world-theme 分区校验）；默认生成 pending patch，apply=true 时自动应用。",
                vec![
                    ("theme_id", "string"),
                    ("tokens", "json"),
                    ("apply", "boolean"),
                    ("summary", "string"),
                ],
                vec!["theme_id", "tokens"],
            ),
            t(
                "set_theme_asset",
                "登记主题资源：来源为 inbox 相对路径或 data_base64；校验扩展名白名单与大小上限，默认生成 pending patch 登记资源，apply=true 时应用。",
                vec![
                    ("theme_id", "string"),
                    ("name", "string"),
                    ("source_path", "string"),
                    ("data_base64", "string"),
                    ("apply", "boolean"),
                ],
                vec!["theme_id", "name"],
            ),
            t(
                "remove_theme_asset",
                "从主题包移除资源声明（默认 pending patch；apply=true 时应用并删除资产文件）。",
                vec![
                    ("theme_id", "string"),
                    ("name", "string"),
                    ("apply", "boolean"),
                ],
                vec!["theme_id", "name"],
            ),
            t(
                "preview_theme",
                "解析主题包（或 pack_id 绑定的全部主题）的最终 token 与警告；不写文件。",
                vec![("theme_id", "string"), ("pack_id", "string")],
                vec![],
            ),
            t(
                "convert_silly_theme",
                "从 SillyTavern 风格 CSS 变量文本确定性提取可映射 token；不支持项列入 unsupported，不执行任何 CSS/JS。",
                vec![
                    ("css", "string"),
                    ("path", "string"),
                    ("theme_id", "string"),
                    ("name", "string"),
                ],
                vec![],
            ),
            t(
                "diff_theme",
                "对比主题包当前与 pending patch，或对比两个主题包 JSON 的差异。",
                vec![
                    ("theme_id", "string"),
                    ("other_theme_id", "string"),
                    ("patch_id", "string"),
                ],
                vec![],
            ),
            t(
                "bundle_theme",
                "把主题包与其已声明资源打包为单文件 JSON（exports/），含校验与 sha256。",
                vec![("theme_id", "string"), ("out", "string")],
                vec!["theme_id"],
            ),
            t(
                "export_theme",
                "把主题包 theme.json 与已声明资源导出到 exports/ 目录。",
                vec![("theme_id", "string"), ("out_dir", "string")],
                vec!["theme_id"],
            ),
            t(
                "attach_theme_to_pack",
                "把主题包绑定到内容包 themes 数组（默认 pending patch；apply=true 时应用；随后需重新校验 pack）。",
                vec![
                    ("pack_id", "string"),
                    ("theme_id", "string"),
                    ("apply", "boolean"),
                ],
                vec!["pack_id", "theme_id"],
            ),
            t(
                "detach_theme_from_pack",
                "从内容包解除主题绑定并返回剩余引用计数（默认 pending patch；apply=true 时应用）。",
                vec![
                    ("pack_id", "string"),
                    ("theme_id", "string"),
                    ("apply", "boolean"),
                ],
                vec!["pack_id", "theme_id"],
            ),
            t(
                "delete_theme",
                "仅在无内容包引用（引用计数 0）时删除主题包目录与资产；被引用时拒绝并列出 owners。",
                vec![("theme_id", "string")],
                vec!["theme_id"],
            ),
            t(
                "export_web_book",
                "把微澜世界书（inline lorebook/entries 或 pack_id）按网络平台 profile 导出到 exports/：默认裸数组，whole_package=true 时输出包对象；默认上限 1000 条/20000 字、可配，超限报数整次拒绝不截断，保留展示分组 group 与全部条目字段。",
                vec![
                    ("lorebook", "json"),
                    ("entries", "json"),
                    ("pack_id", "string"),
                    ("lore_id", "string"),
                    ("lorebook_index", "number"),
                    ("whole_package", "boolean"),
                    ("package_fields", "json"),
                    ("max_entries", "number"),
                    ("max_value_chars", "number"),
                    ("out", "string"),
                ],
                vec![],
            ),
            t(
                "check_web_vars",
                "检测并校验网络平台变量四件（ai_variable_json / ai_variable_template / ai_variable_prompt / extend.ai_variable_enabled）：支持 card、model_config 或直接字段；Handlebars 子集引用缺失字段即报错，返回规范化 model_config 与提示。",
                vec![
                    ("card", "json"),
                    ("model_config", "json"),
                    ("ai_variable_json", "json"),
                    ("ai_variable_template", "string"),
                    ("ai_variable_prompt", "string"),
                    ("enabled", "boolean"),
                    ("ai_variable_enabled", "boolean"),
                ],
                vec![],
            ),
            t(
                "import_web_configurator",
                "只读解析现成网络平台 HTML 玩家信息配置器：抽表单层字段表（input/select/textarea/checkbox 与组合控件）、Persona 草稿与映射建议，原样保留 generatePreview 类固定文本模板与预设数据表，丢弃其余 JS UI 外壳并在未提取项报告列出；对照变量四件与 ai_variable_json 骨架做只读绑定校验（missing/undefined/unused/type_mismatch）。默认只返回草稿与报告，不写存档；给 out 时才落 exports/ 草稿文件，原 HTML 绝不修改。",
                vec![
                    ("path", "string"),
                    ("html", "string"),
                    ("text", "string"),
                    ("card", "json"),
                    ("model_config", "json"),
                    ("ai_variable_json", "json"),
                    ("ai_variable_template", "string"),
                    ("ai_variable_prompt", "string"),
                    ("enabled", "boolean"),
                    ("ai_variable_enabled", "boolean"),
                    ("out", "string"),
                ],
                vec![],
            ),
            t(
                "audit_tail",
                "读取最近 N 条审计日志（默认 20，上限 200）。",
                vec![("limit", "number")],
                vec![],
            ),
        ];
        tools.sort_by_key(|tool| {
            tool.get("name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string()
        });
        Json::Array(tools)
    }

    // ---------- pack & card ----------

    fn create_pack(&self, args: &Json) -> Result<Json, McpError> {
        let pack_id = req_str(args, "pack_id")?;
        if !Workspace::valid_id(&pack_id) {
            return Err(McpError::invalid_params(format!("非法 pack_id：{pack_id}")));
        }
        if self.workspace.pack_exists(&pack_id) {
            return Err(McpError::conflict(format!("内容包已存在：{pack_id}")));
        }
        let asset_meta = |assets: &[world_card::AssetPayload]| -> Vec<Json> {
            assets
                .iter()
                .map(|asset| {
                    Json::object(vec![
                        ("name", Json::from(asset.name.clone())),
                        ("kind", Json::from(asset.kind.clone())),
                        ("sha256", Json::from(asset.sha256.clone())),
                        ("bytes", Json::from(asset.bytes.len() as u64)),
                    ])
                })
                .collect()
        };
        let (card_raw, import_report, imported_lorebooks, imported_assets) = if let Some(path) =
            opt_str(args, "path")
        {
            let resolved = self.workspace.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
            let bytes = std::fs::read(&resolved)?;
            let imported = world_card::import_package(&bytes)
                .map_err(|err| McpError::new(err.code(), format!("角色卡导入失败：{err}")))?;
            let report = imported.report.to_json();
            let lorebooks = imported.lorebooks.clone();
            let assets = asset_meta(&imported.assets);
            // PNG 的归一化卡没有原始 chara/ccv3 文本，回写为 V3 包装；JSON 卡直接保留原对象。
            let is_png =
                bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            let card = if is_png {
                let name_hint = imported
                    .card
                    .get("identity")
                    .and_then(|v| v.get("name"))
                    .and_then(Json::as_str)
                    .unwrap_or("未命名角色");
                normalized_to_v3(&imported.card, name_hint)
            } else {
                world_core::json::parse_str(&String::from_utf8_lossy(&bytes))
                    .map_err(|err| McpError::validation(format!("角色卡 JSON 解析失败：{err}")))?
            };
            (card, report, lorebooks, assets)
        } else {
            let card = parse_json_arg(args, "card")?;
            let imported = world_card::import_package(card.to_json_string().as_bytes())
                .map_err(|err| McpError::new(err.code(), format!("角色卡校验失败：{err}")))?;
            let report = imported.report.to_json();
            let lorebooks = imported.lorebooks.clone();
            let assets = asset_meta(&imported.assets);
            (card, report, lorebooks, assets)
        };
        let lorebooks = if args.get("lorebooks").is_some() {
            let value = parse_json_arg(args, "lorebooks")?;
            let Some(items) = value.as_array() else {
                return Err(McpError::invalid_params("lorebooks 必须是数组"));
            };
            for (index, book) in items.iter().enumerate() {
                world_lore::parse_lorebook(book).map_err(|errors| {
                    McpError::validation(format!(
                        "lorebooks[{index}] 校验失败：{}",
                        errors.join("；")
                    ))
                })?;
            }
            items.clone()
        } else {
            imported_lorebooks
        };
        let themes = match args.get("themes") {
            Some(Json::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(|s| {
                            if !self.workspace.theme_exists(s) {
                                Err(McpError::validation(format!(
                                    "themes 引用了不存在的主题包：{s}"
                                )))
                            } else {
                                Ok(Json::from(s))
                            }
                        })
                        .unwrap_or_else(|| Err(McpError::invalid_params("themes 元素必须是字符串")))
                })
                .collect::<Result<Vec<Json>, McpError>>()?,
            _ => Vec::new(),
        };
        let title = opt_str(args, "title").unwrap_or_else(|| pack_id.clone());
        let pack = Json::object(vec![
            ("pack_id", Json::from(pack_id.clone())),
            ("title", Json::from(title)),
            ("version", Json::from("0.1.0")),
            ("revision", Json::from(0u64)),
            ("created_at", Json::from(world_core::now_iso8601())),
            ("card", card_raw),
            ("lorebooks", Json::Array(lorebooks)),
            ("graph", graph::normalize_graph(&empty_graph())?),
            ("themes", Json::Array(themes)),
            ("assets", Json::Array(imported_assets)),
        ]);
        let validation = patch::validate_pack(&self.workspace, &pack_id, &pack)?;
        self.workspace.write_pack(&pack_id, &pack)?;
        Ok(Json::object(vec![
            ("pack_id", Json::from(pack_id)),
            ("revision", Json::from(0u64)),
            ("created", Json::from(true)),
            ("validation", validation),
            ("import_report", import_report),
        ]))
    }

    fn list_packs(&self) -> Result<Json, McpError> {
        let mut packs = Vec::new();
        for id in self.workspace.list_pack_ids()? {
            if let Ok(pack) = self.workspace.read_pack(&id) {
                packs.push(pack_summary(&pack, &id));
            }
        }
        Ok(Json::object(vec![
            ("count", Json::from(packs.len() as u64)),
            ("packs", Json::Array(packs)),
        ]))
    }

    fn get_pack(&self, args: &Json) -> Result<Json, McpError> {
        let pack_id = req_str(args, "pack_id")?;
        let pack = self.workspace.read_pack(&pack_id)?;
        let validation = patch::validate_pack(&self.workspace, &pack_id, &pack)?;
        Ok(Json::object(vec![
            ("pack", pack),
            ("validation", validation),
        ]))
    }

    fn validate_card(&self, args: &Json) -> Result<Json, McpError> {
        let (bytes, source) = self.card_bytes_from_args(args)?;
        let imported = import_package_or_lorebook(&bytes)
            .map_err(|err| McpError::new(err.code(), format!("角色卡校验失败：{err}")))?;
        Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("source", Json::from(source)),
            ("kind", Json::from(imported.kind.clone())),
            (
                "format_version",
                Json::from(imported.format_version.clone()),
            ),
            ("card_id", Json::from(imported.card_id.clone())),
            ("report", imported.report.to_json()),
            ("normalized_card", imported.card),
            (
                "lorebook_count",
                Json::from(imported.lorebooks.len() as u64),
            ),
        ]))
    }

    fn parse_card(&self, args: &Json) -> Result<Json, McpError> {
        let (bytes, source) = self.card_bytes_from_args(args)?;
        let imported = import_package_or_lorebook(&bytes)
            .map_err(|err| McpError::new(err.code(), format!("角色卡解析失败：{err}")))?;
        let assets: Vec<Json> = imported
            .assets
            .iter()
            .map(|asset| {
                Json::object(vec![
                    ("name", Json::from(asset.name.clone())),
                    ("kind", Json::from(asset.kind.clone())),
                    ("sha256", Json::from(asset.sha256.clone())),
                    ("bytes", Json::from(asset.bytes.len() as u64)),
                    ("source", Json::from(asset.source.clone())),
                ])
            })
            .collect();
        Ok(Json::object(vec![
            ("source", Json::from(source)),
            ("card_id", Json::from(imported.card_id.clone())),
            ("kind", Json::from(imported.kind.clone())),
            (
                "format_version",
                Json::from(imported.format_version.clone()),
            ),
            ("card", imported.card),
            ("lorebooks", Json::Array(imported.lorebooks)),
            ("assets", Json::Array(assets)),
            ("report", imported.report.to_json()),
            (
                "repair_suggestions",
                import_repair_suggestions(&imported.report.to_json()),
            ),
            (
                "report_digest",
                Json::from(sha256_hex(
                    imported.report.to_json().to_json_string().as_bytes(),
                )),
            ),
        ]))
    }

    fn extract_png_card(&self, args: &Json) -> Result<Json, McpError> {
        let path = req_str(args, "path")?;
        if !path.to_ascii_lowercase().ends_with(".png") {
            return Err(McpError::invalid_params(
                "extract_png_card 只接受 .png 路径",
            ));
        }
        let resolved = self.workspace.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
        let bytes = std::fs::read(&resolved)?;
        let info = world_card::parse_png(&bytes)
            .map_err(|err| McpError::new("PNG_INVALID", format!("PNG 解析失败：{err}")))?;
        let keywords: Vec<String> = info.text_blocks.iter().map(|b| b.keyword.clone()).collect();
        let has_chara = keywords.iter().any(|k| k.eq_ignore_ascii_case("chara"));
        let has_ccv3 = keywords.iter().any(|k| k.eq_ignore_ascii_case("ccv3"));
        let mut blocks = BTreeMap::new();
        for keyword in ["chara", "ccv3"] {
            if let Some(block) = world_card::find_text_block(&info, keyword) {
                if let Ok(text) = world_card::decode_text_block_json(block) {
                    if let Ok(value) = world_core::json::parse_str(&text) {
                        blocks.insert(keyword.to_string(), value);
                    }
                }
            }
        }
        let preferred = if has_ccv3 {
            Some("ccv3")
        } else if has_chara {
            Some("chara")
        } else {
            None
        };
        let mut warnings = Vec::new();
        if has_chara && has_ccv3 {
            warnings.push(Json::from(
                "PNG_CHARA_SUPERSEDED_BY_CCV3：同时存在 chara 与 ccv3 时优先 ccv3",
            ));
        }
        let imported = world_card::import_package(&bytes)
            .map_err(|err| McpError::new(err.code(), format!("PNG 卡导入失败：{err}")))?;
        let mut blocks_json: Vec<Json> = blocks
            .iter()
            .map(|(keyword, value)| {
                Json::object(vec![
                    ("keyword", Json::from(keyword.clone())),
                    ("card", value.clone()),
                ])
            })
            .collect();
        blocks_json.sort_by_key(|b| {
            b.get("keyword")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string()
        });
        let selected = preferred
            .and_then(|key| blocks.get(key).cloned())
            .unwrap_or(Json::Null);
        Ok(Json::object(vec![
            ("ok", Json::from(true)),
            (
                "png",
                Json::object(vec![
                    ("width", Json::from(info.width)),
                    ("height", Json::from(info.height)),
                    ("chunk_count", Json::from(info.chunk_count as u64)),
                    (
                        "text_blocks",
                        Json::Array(keywords.iter().cloned().map(Json::from).collect()),
                    ),
                ]),
            ),
            ("preferred", preferred.map(Json::from).unwrap_or(Json::Null)),
            ("blocks", Json::Array(blocks_json)),
            ("selected_card", selected),
            ("warnings", Json::Array(warnings)),
            ("report", imported.report.to_json()),
            (
                "source_asset",
                Json::object(vec![
                    (
                        "name",
                        Json::from(
                            resolved
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("card.png"),
                        ),
                    ),
                    ("bytes", Json::from(bytes.len() as u64)),
                    ("sha256", Json::from(sha256_hex(&bytes))),
                ]),
            ),
        ]))
    }

    fn normalize_card(&self, args: &Json) -> Result<Json, McpError> {
        let (bytes, _source) = self.card_bytes_from_args(args)?;
        let imported = import_package_or_lorebook(&bytes)
            .map_err(|err| McpError::new(err.code(), format!("角色卡归一化失败：{err}")))?;
        let name = imported
            .card
            .get("identity")
            .and_then(|v| v.get("name"))
            .and_then(Json::as_str)
            .unwrap_or("未命名角色");
        let report_json = imported.report.to_json();
        Ok(Json::object(vec![
            ("schema_version", Json::from(1u64)),
            ("card_id", Json::from(imported.card_id.clone())),
            ("kind", Json::from(imported.kind.clone())),
            (
                "exportable_v3",
                if imported.kind == "world" || imported.kind == "lorebook" {
                    Json::Null
                } else {
                    normalized_to_v3(&imported.card, name)
                },
            ),
            ("normalized_card", imported.card),
            ("lorebooks", Json::Array(imported.lorebooks)),
            ("report", report_json.clone()),
            (
                "repair_suggestions",
                import_repair_suggestions(&report_json),
            ),
            (
                "report_digest",
                Json::from(sha256_hex(report_json.to_json_string().as_bytes())),
            ),
        ]))
    }

    fn export_card(&self, args: &Json) -> Result<Json, McpError> {
        let format = opt_str(args, "format").unwrap_or_else(|| "v3".to_string());
        if format != "v2" && format != "v3" {
            return Err(McpError::invalid_params("format 只支持 v2 或 v3"));
        }
        let (normalized, lorebooks, name_hint) = if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            patch::validate_pack(&self.workspace, &pack_id, &pack)?;
            let card = pack
                .get("card")
                .ok_or_else(|| McpError::validation("内容包缺少 card"))?;
            let imported = world_card::import_package(card.to_json_string().as_bytes())
                .map_err(|err| McpError::new(err.code(), format!("内容包卡校验失败：{err}")))?;
            let lorebooks = pack
                .get("lorebooks")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default();
            let hint = opt_str(args, "name")
                .or_else(|| pack.get("title").and_then(Json::as_str).map(str::to_string))
                .unwrap_or_else(|| pack_id.clone());
            (imported.card, lorebooks, hint)
        } else if args.get("card").is_some() {
            let value = parse_json_arg(args, "card")?;
            let imported = world_card::import_package(value.to_json_string().as_bytes())
                .map_err(|err| McpError::new(err.code(), format!("角色卡校验失败：{err}")))?;
            let lorebooks = imported.lorebooks.clone();
            let hint = opt_str(args, "name").unwrap_or_else(|| "card".to_string());
            (imported.card, lorebooks, hint)
        } else {
            return Err(McpError::invalid_params("export_card 需要 pack_id 或 card"));
        };
        let card_name = normalized
            .get("identity")
            .and_then(|v| v.get("name"))
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&name_hint)
            .to_string();
        let exported = if format == "v3" {
            normalized_to_v3_with_lore(&normalized, &card_name, &lorebooks)
        } else {
            normalized_to_v2_with_lore(&normalized, &card_name, &lorebooks)
        };
        // 导出自检：产物必须能被 world-card 再导入，避免产出不可用卡。
        world_card::import_package(exported.to_json_string().as_bytes()).map_err(|err| {
            McpError::validation(format!("导出卡自检失败（world-card 拒绝）：{err}"))
        })?;
        let safe_name: String = card_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let default_out = format!("exports/{safe_name}-{format}.json");
        let out = opt_str(args, "out").unwrap_or(default_out);
        let target = self.workspace.resolve_write(&out, ALLOWED_WRITE_PREFIXES)?;
        let text = exported.to_json_string();
        std::fs::write(&target, text.as_bytes())?;
        Ok(Json::object(vec![
            ("exported", Json::from(true)),
            ("format", Json::from(format)),
            ("path", Json::from(out)),
            ("sha256", Json::from(sha256_hex(text.as_bytes()))),
            ("bytes", Json::from(text.len() as u64)),
            ("card", exported),
        ]))
    }

    fn web_book_entries_from_args(
        &self,
        args: &Json,
    ) -> Result<(Vec<Json>, Option<Json>, String), McpError> {
        if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            let books = pack
                .get("lorebooks")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default();
            if books.is_empty() {
                return Err(McpError::validation("内容包没有 lorebooks 可导出"));
            }
            let selected = if let Some(lore_id) = opt_str(args, "lore_id") {
                books
                    .iter()
                    .find(|book| {
                        book.get("lore_id").and_then(Json::as_str) == Some(lore_id.as_str())
                    })
                    .ok_or_else(|| {
                        McpError::not_found(format!("内容包中没有 lore_id={lore_id} 的世界书"))
                    })?
            } else {
                let index = opt_u64(args, "lorebook_index", 0)?;
                let index = usize::try_from(index)
                    .map_err(|_| McpError::invalid_params("lorebook_index 超出范围"))?;
                books.get(index).ok_or_else(|| {
                    McpError::invalid_params(format!("lorebook_index 越界：{index}"))
                })?
            };
            let entries = selected
                .get("entries")
                .and_then(Json::as_array)
                .cloned()
                .ok_or_else(|| McpError::validation("所选世界书缺少 entries 数组"))?;
            let package_fields =
                world_card::web_platform::WebPlatformBook::package_fields_of(Some(&pack));
            return Ok((entries, package_fields, format!("pack:{pack_id}")));
        }
        let source = if args.get("lorebook").is_some() {
            parse_json_arg(args, "lorebook")?
        } else if args.get("entries").is_some() {
            parse_json_arg(args, "entries")?
        } else {
            return Err(McpError::invalid_params(
                "export_web_book 需要 lorebook、entries 或 pack_id",
            ));
        };
        match source {
            Json::Array(items) => Ok((items, None, "inline".to_string())),
            Json::Object(ref map) => {
                if let Some(Json::Array(items)) = map.get("entries") {
                    let fields =
                        world_card::web_platform::WebPlatformBook::package_fields_of(Some(&source));
                    return Ok((items.clone(), fields, "inline".to_string()));
                }
                if let Some(Json::Array(items)) = map.get("world_book") {
                    let fields =
                        world_card::web_platform::WebPlatformBook::package_fields_of(Some(&source));
                    return Ok((items.clone(), fields, "inline".to_string()));
                }
                Err(McpError::invalid_params(
                    "lorebook 需要包含 entries 数组（或直接传条目数组）",
                ))
            }
            _ => Err(McpError::invalid_params(
                "lorebook 需要是 JSON 对象或条目数组",
            )),
        }
    }

    fn export_web_book(&self, args: &Json) -> Result<Json, McpError> {
        use world_card::web_platform::{
            DEFAULT_MAX_ENTRIES, DEFAULT_MAX_VALUE_CHARS, WebPlatformBook, WebPlatformBookError,
            WebPlatformProfile,
        };
        let whole_package = opt_bool(args, "whole_package", false)?;
        let raw_max_entries = if args.get("max_entries").is_some() {
            opt_u64(args, "max_entries", DEFAULT_MAX_ENTRIES as u64)?
        } else {
            DEFAULT_MAX_ENTRIES as u64
        };
        let raw_max_chars = if args.get("max_value_chars").is_some() {
            opt_u64(args, "max_value_chars", DEFAULT_MAX_VALUE_CHARS as u64)?
        } else {
            DEFAULT_MAX_VALUE_CHARS as u64
        };
        let max_entries = usize::try_from(raw_max_entries)
            .map_err(|_| McpError::invalid_params("max_entries 超出范围"))?;
        let max_value_chars = usize::try_from(raw_max_chars)
            .map_err(|_| McpError::invalid_params("max_value_chars 超出范围"))?;
        let profile = WebPlatformProfile::new(max_entries, max_value_chars)
            .map_err(|err| McpError::invalid_params(err.to_string()))?;
        let (entries, auto_package_fields, source) = self.web_book_entries_from_args(args)?;
        let package_fields = match args.get("package_fields") {
            None | Some(Json::Null) => auto_package_fields,
            Some(_) => Some(parse_json_arg(args, "package_fields")?),
        };
        let text =
            WebPlatformBook::export(&entries, whole_package, package_fields.as_ref(), &profile)
                .map_err(|err| match err {
                    WebPlatformBookError::Precheck(limit) => McpError::new(
                        "LIMIT_EXCEEDED",
                        format!(
                            "{}（超限数量：条数 +{}，字数 +{}）",
                            limit.message, limit.over_entries, limit.over_chars
                        ),
                    ),
                    WebPlatformBookError::InvalidLimit { message, .. } => {
                        McpError::invalid_params(message)
                    }
                    other => McpError::validation(other.to_string()),
                })?;
        let default_out = format!(
            "exports/web-book-{}.json",
            if whole_package { "package" } else { "array" }
        );
        let out = opt_str(args, "out").unwrap_or(default_out);
        let target = self.workspace.resolve_write(&out, ALLOWED_WRITE_PREFIXES)?;
        std::fs::write(&target, text.as_bytes())?;
        let parsed = world_core::json::parse_str(&text)
            .map_err(|err| McpError::validation(format!("导出产物 JSON 解析失败：{err}")))?;
        let value_chars: usize = entries
            .iter()
            .map(|entry| {
                ["value", "content"]
                    .iter()
                    .find_map(|key| {
                        entry
                            .get(key)
                            .and_then(Json::as_str)
                            .map(|value| value.chars().count())
                    })
                    .unwrap_or(0)
            })
            .sum();
        Ok(Json::object(vec![
            ("exported", Json::from(true)),
            ("format", Json::from("web-platform-book")),
            (
                "shell",
                Json::from(if whole_package {
                    "whole_package"
                } else {
                    "bare_array"
                }),
            ),
            ("source", Json::from(source)),
            ("path", Json::from(out)),
            ("sha256", Json::from(sha256_hex(text.as_bytes()))),
            ("bytes", Json::from(text.len() as u64)),
            ("entry_count", Json::from(entries.len() as u64)),
            ("value_chars", Json::from(value_chars as u64)),
            ("max_entries", Json::from(max_entries as u64)),
            ("max_value_chars", Json::from(max_value_chars as u64)),
            ("world_book", parsed),
        ]))
    }

    fn check_web_vars(&self, args: &Json) -> Result<Json, McpError> {
        use world_card::web_platform::{
            KEY_ENABLED, KEY_JSON, KEY_PROMPT, KEY_TEMPLATE, VarsDetection, WebPlatformVars,
        };
        let (skeleton_json, template, prompt, enabled, source, detection) = if let Some(_card_arg) =
            args.get("card").filter(|value| !value.is_null())
        {
            let card = parse_json_arg(args, "card")?;
            let detection = WebPlatformVars::detect(&card);
            if !detection.uses_panel() {
                return Ok(Json::object(vec![
                    ("ok", Json::from(true)),
                    ("valid", Json::from(true)),
                    ("source", Json::from("card")),
                    ("detection", detection.to_json()),
                    ("notices", Json::Array(Vec::new())),
                ]));
            }
            let model_config = card
                .get("model_config")
                .and_then(Json::as_object)
                .ok_or_else(|| McpError::validation("card.model_config 必须是 JSON 对象"))?;
            let skeleton = model_config
                .get(KEY_JSON)
                .and_then(Json::as_str)
                .ok_or_else(|| {
                    McpError::validation("model_config 见到面板字段但缺少字符串 ai_variable_json")
                })?
                .to_string();
            let template = model_config
                .get(KEY_TEMPLATE)
                .and_then(Json::as_str)
                .map(str::to_string);
            let prompt = model_config
                .get(KEY_PROMPT)
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            (
                skeleton,
                template,
                prompt,
                detection.enabled,
                "card",
                detection,
            )
        } else if args.get("model_config").is_some() {
            let config = parse_json_arg(args, "model_config")?;
            let map = config
                .as_object()
                .ok_or_else(|| McpError::validation("model_config 必须是 JSON 对象"))?;
            let has_key = |key: &str| map.contains_key(key);
            let enabled = map
                .get("extend")
                .and_then(Json::as_object)
                .and_then(|extend| extend.get(KEY_ENABLED))
                .and_then(Json::as_bool);
            let detection = VarsDetection {
                has_json: has_key(KEY_JSON),
                has_template: has_key(KEY_TEMPLATE),
                has_prompt: has_key(KEY_PROMPT),
                enabled,
            };
            let skeleton = map
                .get(KEY_JSON)
                .and_then(Json::as_str)
                .ok_or_else(|| McpError::validation("model_config.ai_variable_json 必须是字符串"))?
                .to_string();
            let template = map
                .get(KEY_TEMPLATE)
                .and_then(Json::as_str)
                .map(str::to_string);
            let prompt = map
                .get(KEY_PROMPT)
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            (
                skeleton,
                template,
                prompt,
                enabled,
                "model_config",
                detection,
            )
        } else {
            let skeleton = match args.get(KEY_JSON) {
                Some(Json::String(text)) => text.clone(),
                Some(value) if value.is_object() => value.to_json_string(),
                Some(Json::Null) | None => {
                    return Err(McpError::invalid_params(
                        "check_web_vars 需要 card、model_config 或 ai_variable_json",
                    ));
                }
                Some(_) => {
                    return Err(McpError::invalid_params(
                        "ai_variable_json 必须是字符串或 JSON 对象",
                    ));
                }
            };
            let template = match args.get(KEY_TEMPLATE) {
                Some(Json::String(text)) => Some(text.clone()),
                Some(Json::Null) | None => None,
                Some(_) => {
                    return Err(McpError::invalid_params(
                        "ai_variable_template 必须是字符串",
                    ));
                }
            };
            let prompt = match args.get(KEY_PROMPT) {
                Some(Json::String(text)) => text.clone(),
                Some(Json::Null) | None => String::new(),
                Some(_) => {
                    return Err(McpError::invalid_params("ai_variable_prompt 必须是字符串"));
                }
            };
            let enabled_value = args.get("enabled").or_else(|| args.get(KEY_ENABLED));
            let enabled = match enabled_value {
                Some(Json::Bool(value)) => Some(*value),
                Some(Json::Null) | None => None,
                Some(_) => return Err(McpError::invalid_params("enabled 必须是布尔值")),
            };
            let detection = VarsDetection {
                has_json: true,
                has_template: template.is_some(),
                has_prompt: !prompt.is_empty(),
                enabled,
            };
            (skeleton, template, prompt, enabled, "fields", detection)
        };
        let exported =
            WebPlatformVars::export(&skeleton_json, template.as_deref(), &prompt, enabled)
                .map_err(|err| McpError::validation(err.message))?;
        let notices = exported
            .notices
            .iter()
            .cloned()
            .map(Json::from)
            .collect::<Vec<_>>();
        Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("valid", Json::from(true)),
            ("source", Json::from(source)),
            ("detection", detection.to_json()),
            ("model_config", exported.model_config),
            ("notices", Json::Array(notices)),
        ]))
    }

    fn import_web_configurator(&self, args: &Json) -> Result<Json, McpError> {
        use world_card::web_configurator::{FORMAT, import_html};
        let html_arg = match args.get("html") {
            None | Some(Json::Null) => None,
            Some(Json::String(text)) => Some(text.clone()),
            Some(_) => return Err(McpError::invalid_params("html 必须是字符串")),
        };
        let text_arg = match args.get("text") {
            None | Some(Json::Null) => None,
            Some(Json::String(text)) => Some(text.clone()),
            Some(_) => return Err(McpError::invalid_params("text 必须是字符串")),
        };
        let path_arg = opt_str(args, "path");
        let source_count = usize::from(html_arg.is_some())
            + usize::from(text_arg.is_some())
            + usize::from(path_arg.is_some());
        if source_count == 0 {
            return Err(McpError::invalid_params(
                "import_web_configurator 需要 path、html 或 text 之一",
            ));
        }
        if source_count > 1 {
            return Err(McpError::invalid_params(
                "path、html、text 只能给一个（避免来源歧义）",
            ));
        }
        let (html, source_kind, source_path) = if let Some(path) = path_arg {
            let resolved = self.workspace.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
            let bytes = std::fs::read(&resolved)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| McpError::validation("HTML 文件不是合法的 UTF-8 文本"))?;
            (text, "file", Some(path))
        } else if let Some(text) = html_arg {
            (text, "inline_html", None)
        } else {
            (text_arg.unwrap_or_default(), "inline_text", None)
        };
        if html.trim().is_empty() {
            return Err(McpError::validation("HTML 内容为空"));
        }

        let model_config = if args.get("card").is_some_and(|value| !value.is_null()) {
            let card = parse_json_arg(args, "card")?;
            let config = card
                .get("model_config")
                .filter(|value| value.is_object())
                .cloned()
                .unwrap_or_else(|| Json::object(Vec::new()));
            Some(config)
        } else if args
            .get("model_config")
            .is_some_and(|value| !value.is_null())
        {
            let config = parse_json_arg(args, "model_config")?;
            if !config.is_object() {
                return Err(McpError::validation("model_config 必须是 JSON 对象"));
            }
            Some(config)
        } else if args
            .get("ai_variable_json")
            .is_some_and(|value| !value.is_null())
            || args
                .get("ai_variable_template")
                .is_some_and(|value| !value.is_null())
            || args
                .get("ai_variable_prompt")
                .is_some_and(|value| !value.is_null())
            || args.get("enabled").is_some_and(|value| !value.is_null())
            || args
                .get("ai_variable_enabled")
                .is_some_and(|value| !value.is_null())
        {
            let mut map = BTreeMap::new();
            if let Some(value) = args
                .get("ai_variable_json")
                .filter(|value| !value.is_null())
            {
                match value {
                    Json::String(_) => {
                        map.insert("ai_variable_json".to_string(), value.clone());
                    }
                    Json::Object(_) | Json::Array(_) => {
                        map.insert(
                            "ai_variable_json".to_string(),
                            Json::from(value.to_json_string()),
                        );
                    }
                    _ => {
                        return Err(McpError::invalid_params(
                            "ai_variable_json 必须是字符串或 JSON 对象",
                        ));
                    }
                }
            }
            if let Some(value) = args
                .get("ai_variable_template")
                .filter(|value| !value.is_null())
            {
                match value {
                    Json::String(_) => {
                        map.insert("ai_variable_template".to_string(), value.clone());
                    }
                    _ => {
                        return Err(McpError::invalid_params(
                            "ai_variable_template 必须是字符串",
                        ));
                    }
                }
            }
            if let Some(value) = args
                .get("ai_variable_prompt")
                .filter(|value| !value.is_null())
            {
                match value {
                    Json::String(_) => {
                        map.insert("ai_variable_prompt".to_string(), value.clone());
                    }
                    _ => return Err(McpError::invalid_params("ai_variable_prompt 必须是字符串")),
                }
            }
            let enabled_value = args
                .get("enabled")
                .or_else(|| args.get("ai_variable_enabled"));
            if let Some(value) = enabled_value.filter(|value| !value.is_null()) {
                match value {
                    Json::Bool(flag) => {
                        map.insert(
                            "extend".to_string(),
                            Json::object(vec![("ai_variable_enabled", Json::from(*flag))]),
                        );
                    }
                    _ => return Err(McpError::invalid_params("enabled 必须是布尔值")),
                }
            }
            Some(Json::Object(map))
        } else {
            None
        };

        let result = import_html(&html, model_config.as_ref())
            .map_err(|err| McpError::validation(err.message))?;
        let mut map = result.as_object().cloned().unwrap_or_default();
        map.insert("ok".to_string(), Json::from(true));
        map.insert("format".to_string(), Json::from(FORMAT));
        map.insert("written".to_string(), Json::from(false));
        map.insert("out".to_string(), Json::Null);
        map.insert(
            "source".to_string(),
            Json::object(vec![
                ("kind", Json::from(source_kind)),
                (
                    "path",
                    source_path
                        .as_deref()
                        .map(|path| Json::from(path.to_string()))
                        .unwrap_or(Json::Null),
                ),
                ("sha256", Json::from(sha256_hex(html.as_bytes()))),
                ("bytes", Json::from(html.len() as u64)),
                ("chars", Json::from(html.chars().count() as u64)),
                ("html_modified", Json::from(false)),
            ]),
        );

        if let Some(out) = opt_str(args, "out") {
            let target = self.workspace.resolve_write(&out, ALLOWED_WRITE_PREFIXES)?;
            let mut written_map = map.clone();
            written_map.insert("written".to_string(), Json::from(true));
            written_map.insert("out".to_string(), Json::from(out.clone()));
            let payload = Json::Object(written_map);
            write_json_atomic(&target, &payload)?;
            let bytes = std::fs::read(&target)?;
            map.insert("written".to_string(), Json::from(true));
            map.insert("out".to_string(), Json::from(out));
            map.insert("out_sha256".to_string(), Json::from(sha256_hex(&bytes)));
            map.insert("out_bytes".to_string(), Json::from(bytes.len() as u64));
        }
        Ok(Json::Object(map))
    }

    fn card_bytes_from_args(&self, args: &Json) -> Result<(Vec<u8>, String), McpError> {
        if let Some(path) = opt_str(args, "path") {
            let resolved = self.workspace.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
            let bytes = std::fs::read(&resolved)?;
            return Ok((bytes, path));
        }
        let card = parse_json_arg(args, "card")?;
        Ok((card.to_json_string().into_bytes(), "inline".to_string()))
    }

    fn load_pack_and_lorebooks(
        &self,
        args: &Json,
    ) -> Result<(String, Vec<LoreBook>, Vec<Json>), McpError> {
        if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            let items = pack
                .get("lorebooks")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default();
            let mut books = Vec::new();
            let mut raw = Vec::new();
            for (index, value) in items.iter().enumerate() {
                let book = world_lore::parse_lorebook(value).map_err(|errors| {
                    McpError::validation(format!(
                        "内容包 lorebooks[{index}] 解析失败：{}",
                        errors.join("；")
                    ))
                })?;
                books.push(book);
                raw.push(value.clone());
            }
            if books.is_empty() {
                return Err(McpError::validation(format!(
                    "内容包 {pack_id} 没有世界书条目"
                )));
            }
            return Ok((pack_id, books, raw));
        }
        let value = parse_json_arg(args, "lorebook")?;
        let book = world_lore::parse_lorebook(&value).map_err(|errors| {
            McpError::validation(format!("世界书解析失败：{}", errors.join("；")))
        })?;
        Ok(("inline".to_string(), vec![book], vec![value]))
    }

    // ---------- lore ----------

    fn lint_worldbook(&self, args: &Json) -> Result<Json, McpError> {
        let (_card_id, raw_books, raw_values) = self.lorebooks_for_lint(args)?;
        let mut issues = Vec::new();
        for (book_index, raw) in raw_values.iter().enumerate() {
            if let Err(errors) = world_lore::parse_lorebook(raw) {
                for error in errors {
                    issues.push(issue("error", "PARSE_ERROR", None, &error));
                }
                continue;
            }
            let book = &raw_books[book_index];
            let label = |entry_id: &str| {
                if book.lore_id.is_empty() {
                    entry_id.to_string()
                } else {
                    format!("{}::{}", book.lore_id, entry_id)
                }
            };
            if book.entries.is_empty() {
                issues.push(issue("error", "EMPTY_ENTRIES", None, "entries 为空"));
            }
            let mut seen_ids = BTreeSet::new();
            let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
            let mut key_entry_counts: BTreeMap<String, usize> = BTreeMap::new();
            for entry in &book.entries {
                if let Some(group) = &entry.inclusion_group {
                    *group_counts.entry(group.clone()).or_insert(0) += 1;
                }
                let mut seen_keys = BTreeSet::new();
                for key in entry.keys.iter().chain(entry.aliases.iter()) {
                    let normalized = key.trim().to_lowercase();
                    if !normalized.is_empty() && seen_keys.insert(normalized.clone()) {
                        *key_entry_counts.entry(normalized).or_insert(0) += 1;
                    }
                }
            }
            for entry in &book.entries {
                let eid = label(&entry.id);
                if entry.id.trim().is_empty() {
                    issues.push(issue("warning", "EMPTY_ID", Some(&eid), "条目 id 为空"));
                } else if !seen_ids.insert(entry.id.clone()) {
                    issues.push(issue(
                        "error",
                        "DUPLICATE_ENTRY_ID",
                        Some(&eid),
                        "同一本世界书内条目 id 重复",
                    ));
                }
                let constant = entry
                    .extra
                    .get("constant")
                    .and_then(Json::as_bool)
                    .unwrap_or(false);
                if entry.keys.is_empty() && entry.aliases.is_empty() && !constant {
                    issues.push(issue(
                        "warning",
                        "EMPTY_KEYS",
                        Some(&eid),
                        "非常驻条目没有任何关键词，检索可能永不命中",
                    ));
                }
                if constant && !entry.keys.is_empty() {
                    issues.push(issue(
                        "info",
                        "CONSTANT_AND_KEYS",
                        Some(&eid),
                        "常驻条目同时写了关键词，请确认是否有意",
                    ));
                }
                if entry.priority < 0 {
                    issues.push(issue(
                        "info",
                        "NEGATIVE_PRIORITY",
                        Some(&eid),
                        format!("优先级为负数：{}", entry.priority),
                    ));
                }
                if entry.content.trim().is_empty() {
                    issues.push(issue("error", "EMPTY_CONTENT", Some(&eid), "content 为空"));
                }
                if let Some(probability) = entry.probability {
                    if !(0.0..=1.0).contains(&probability) {
                        issues.push(issue(
                            "warning",
                            "HIGH_PROBABILITY",
                            Some(&eid),
                            format!("probability 不在 0..=1：{probability}"),
                        ));
                    }
                }
                let lowered = entry.content.to_ascii_lowercase();
                for needle in ["<script", "javascript:", "{{setvar", "{{getvar"] {
                    if lowered.contains(needle) {
                        issues.push(issue(
                            "error",
                            "SCRIPT_LIKE_CONTENT",
                            Some(&eid),
                            format!("内容包含不可执行脚本样式片段：{needle}"),
                        ));
                    }
                }
                if entry.regex_keys && entry.keys.is_empty() {
                    issues.push(issue(
                        "info",
                        "REGEX_KEYS_WITHOUT_KEYS",
                        Some(&eid),
                        "开启正则键但没有关键词",
                    ));
                }
                let char_count = entry.content.chars().count();
                if char_count > 4000 {
                    issues.push(issue(
                        "info",
                        "LARGE_ENTRY",
                        Some(&eid),
                        format!("单条内容 {char_count} 字符，超过 4000，建议拆分"),
                    ));
                }
                if let Some(timed) = &entry.timed {
                    if timed.sticky < 0 || timed.cooldown < 0 || timed.delay < 0 {
                        issues.push(issue(
                            "error",
                            "TIMED_NEGATIVE",
                            Some(&eid),
                            "sticky / cooldown / delay 不能为负",
                        ));
                    }
                }
                for key in entry.keys.iter().chain(entry.aliases.iter()) {
                    let trimmed = key.trim();
                    if trimmed.chars().count() == 1 {
                        issues.push(issue(
                            "warning",
                            "SINGLE_CHAR_KEY",
                            Some(&eid),
                            format!("单字关键词「{trimmed}」命中范围过宽（积分刺客风险）"),
                        ));
                    }
                }
            }
            // 宽关键词警示：单个关键词命中 ≥10% 条目时，递归阶段会按 已激活数 × 总条目数 放大匹配成本。
            let total_entries = book.entries.len();
            if total_entries >= 10 {
                let mut key_hits: BTreeMap<String, usize> = BTreeMap::new();
                for entry in &book.entries {
                    let mut seen_in_entry = BTreeSet::new();
                    for key in entry.keys.iter().chain(entry.aliases.iter()) {
                        let normalized = key.trim().to_lowercase();
                        if normalized.is_empty() || !seen_in_entry.insert(normalized.clone()) {
                            continue;
                        }
                        *key_hits.entry(normalized).or_insert(0) += 1;
                    }
                }
                for (key, hits) in key_hits {
                    if hits * 10 >= total_entries {
                        issues.push(issue(
                            "warning",
                            "BROAD_KEYWORD",
                            None,
                            format!(
                                "关键词「{key}」命中 {hits}/{total_entries} 条（≥10% 条目）；递归/大世界书检索延迟可能放大，建议收窄关键词或拆分世界书"
                            ),
                        ));
                    }
                }
            }
            for entry in &book.entries {
                if let Some(group) = &entry.inclusion_group {
                    if group_counts.get(group).copied().unwrap_or(0) == 1 {
                        issues.push(issue(
                            "info",
                            "DANGLING_INCLUSION_GROUP",
                            Some(&label(&entry.id)),
                            format!("包含组 {group} 只出现一次"),
                        ));
                    }
                }
            }
            // M7-PERF-04：宽关键词会让递归检索命中面爆炸，提示作者收窄或拆分。
            let total_entries = book.entries.len();
            if total_entries >= 10 {
                for (key, count) in &key_entry_counts {
                    if *count >= 2 && count.saturating_mul(10) >= total_entries {
                        issues.push(issue(
                            "warning",
                            "HOT_KEY",
                            None,
                            format!(
                                "关键词「{key}」命中 {count}/{total_entries} 条（≥10%），递归检索成本可能显著上升"
                            ),
                        ));
                    }
                }
            }
            let _ = book_index;
        }
        let error_count = issues
            .iter()
            .filter(|i| i.get("severity").and_then(Json::as_str) == Some("error"))
            .count();
        let warning_count = issues
            .iter()
            .filter(|i| i.get("severity").and_then(Json::as_str) == Some("warning"))
            .count();
        Ok(Json::object(vec![
            ("ok", Json::from(error_count == 0)),
            ("error_count", Json::from(error_count as u64)),
            ("warning_count", Json::from(warning_count as u64)),
            ("issue_count", Json::from(issues.len() as u64)),
            ("issues", Json::Array(issues)),
        ]))
    }

    fn lorebooks_for_lint(
        &self,
        args: &Json,
    ) -> Result<(String, Vec<LoreBook>, Vec<Json>), McpError> {
        if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            let items = pack
                .get("lorebooks")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default();
            let mut books = Vec::new();
            let mut raws = Vec::new();
            for value in &items {
                if let Ok(book) = world_lore::parse_lorebook(value) {
                    books.push(book);
                } else {
                    // lint 要报告解析错误；用占位书塞入，解析失败会在外层再次被发现。
                    let placeholder = world_lore::parse_lorebook(&empty_lore_like())
                        .map_err(|_| McpError::new("INTERNAL", "无法构造占位世界书"))?;
                    books.push(placeholder);
                }
                raws.push(value.clone());
            }
            return Ok((pack_id, books, raws));
        }
        let value = parse_json_arg(args, "lorebook")?;
        let book = world_lore::parse_lorebook(&value).unwrap_or_else(|_| {
            world_lore::parse_lorebook(&empty_lore_like()).expect("占位世界书必须合法")
        });
        Ok(("inline".to_string(), vec![book], vec![value]))
    }

    fn classify_entries(&self, args: &Json) -> Result<Json, McpError> {
        let (card_id, books, _raw) = self.load_pack_and_lorebooks(args)?;
        let mut classified = Vec::new();
        let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
        for book in &books {
            for entry in &book.entries {
                let (category, reasons) = classify_one(entry);
                *counts.entry(category).or_insert(0) += 1;
                classified.push(Json::object(vec![
                    ("lore_id", Json::from(book.lore_id.clone())),
                    ("entry_id", Json::from(entry.id.clone())),
                    ("category", Json::from(category)),
                    (
                        "reasons",
                        Json::Array(reasons.into_iter().map(Json::from).collect()),
                    ),
                    ("priority", Json::from(entry.priority)),
                ]));
            }
        }
        let count_fields: Vec<(&str, Json)> = [
            "static_setting",
            "entity_profile",
            "rule_constraint",
            "special_node",
            "atmosphere",
        ]
        .iter()
        .map(|key| (*key, Json::from(counts.get(*key).copied().unwrap_or(0))))
        .collect();
        Ok(Json::object(vec![
            ("card_id", Json::from(card_id)),
            ("entry_count", Json::from(classified.len() as u64)),
            ("summary", Json::object(count_fields)),
            ("entries", Json::Array(classified)),
        ]))
    }

    fn query_lore(&self, args: &Json) -> Result<Json, McpError> {
        let (card_id, books, _raw) = self.load_pack_and_lorebooks(args)?;
        let text = req_str(args, "text")?;
        let sources: Vec<LoreSource> = books
            .into_iter()
            .map(|book| LoreSource {
                card_id: card_id.clone(),
                book,
            })
            .collect();
        let mut query = LoreQuery::default();
        query.text = text;
        query.seed = opt_str(args, "seed").unwrap_or_else(|| "weilan-m6".to_string());
        query.turn_id = opt_str(args, "turn_id").unwrap_or_else(|| "turn-000001".to_string());
        query.max_hops = opt_u64(args, "max_hops", u64::from(query.max_hops))?.min(2) as u8;
        query.budget_chars = opt_u64(args, "budget_chars", query.budget_chars as u64)? as usize;
        query.scan_messages = opt_u64(args, "scan_messages", query.scan_messages as u64)? as usize;
        query.case_sensitive = opt_bool(args, "case_sensitive", false)?;
        query.message_index = opt_u64(args, "message_index", 0)? as i64;
        if let Some(scope_value) = args.get("scopes") {
            let items = scope_value
                .as_array()
                .ok_or_else(|| McpError::invalid_params("scopes 必须是字符串数组"))?;
            for item in items {
                let scope_text = item
                    .as_str()
                    .ok_or_else(|| McpError::invalid_params("scopes 元素必须是字符串"))?;
                let scope = LoreScope::parse(scope_text)
                    .ok_or_else(|| McpError::invalid_params(format!("未知 scope：{scope_text}")))?;
                query.scopes.push(scope);
            }
        }
        let slice = world_lore::query_lore(&sources, &query, None);
        let hits: Vec<Json> = slice
            .hits
            .iter()
            .map(|hit| {
                Json::object(vec![
                    ("card_id", Json::from(hit.card_id.clone())),
                    ("lore_id", Json::from(hit.lore_id.clone())),
                    ("scope", Json::from(hit.scope.as_str())),
                    ("entry_id", Json::from(hit.entry_id.clone())),
                    (
                        "namespace",
                        hit.namespace.clone().map(Json::from).unwrap_or(Json::Null),
                    ),
                    ("priority", Json::from(hit.priority)),
                    ("content", Json::from(hit.content.clone())),
                    ("hop", Json::from(u64::from(hit.hop))),
                    (
                        "matched_keys",
                        Json::Array(hit.matched_keys.iter().cloned().map(Json::from).collect()),
                    ),
                    (
                        "inclusion_group",
                        hit.inclusion_group
                            .clone()
                            .map(Json::from)
                            .unwrap_or(Json::Null),
                    ),
                    (
                        "probability_roll",
                        hit.probability_roll.map(json_f64).unwrap_or(Json::Null),
                    ),
                    ("timed_active", Json::from(hit.timed_active)),
                ])
            })
            .collect();
        let dropped: Vec<Json> = slice
            .dropped
            .iter()
            .map(|drop| {
                Json::object(vec![
                    ("card_id", Json::from(drop.card_id.clone())),
                    ("lore_id", Json::from(drop.lore_id.clone())),
                    ("entry_id", Json::from(drop.entry_id.clone())),
                    ("reason", Json::from(drop.reason.clone())),
                ])
            })
            .collect();
        let trace: Vec<Json> = slice
            .trace
            .iter()
            .map(|t| {
                Json::object(vec![
                    ("hop", Json::from(u64::from(t.hop))),
                    ("lore_id", Json::from(t.lore_id.clone())),
                    ("entry_id", Json::from(t.entry_id.clone())),
                    ("stage", Json::from(t.stage.clone())),
                    (
                        "matched_keys",
                        Json::Array(t.matched_keys.iter().cloned().map(Json::from).collect()),
                    ),
                    ("reason", Json::from(t.reason.clone())),
                ])
            })
            .collect();
        Ok(Json::object(vec![
            ("hits", Json::Array(hits)),
            ("dropped", Json::Array(dropped)),
            ("trace", Json::Array(trace)),
            ("used_chars", Json::from(slice.used_chars as u64)),
            ("budget_chars", Json::from(slice.budget_chars as u64)),
            ("max_hops", Json::from(u64::from(slice.max_hops))),
            ("scan_messages", Json::from(slice.scan_messages as u64)),
        ]))
    }

    // ---------- graph ----------

    fn graph_target(
        &self,
        args: &Json,
        graph_key: &str,
    ) -> Result<(Option<String>, Json), McpError> {
        if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            let graph_value = pack.get("graph").cloned().unwrap_or_else(empty_graph);
            let normalized = if graph_value.is_null() {
                empty_graph()
            } else {
                graph::normalize_graph(&graph_value)?
            };
            return Ok((Some(pack_id), normalized));
        }
        let value = parse_json_arg(args, graph_key)
            .map_err(|_| McpError::invalid_params("需要 graph（JSON 对象/字符串）或 pack_id"))?;
        Ok((None, graph::normalize_graph(&value)?))
    }

    fn graph_write_result(
        &self,
        pack_id: Option<String>,
        graph_value: Json,
        summary: &str,
    ) -> Result<Json, McpError> {
        graph::validate_graph(&graph_value)?;
        match pack_id {
            Some(pack_id) => {
                let ops = vec![Json::object(vec![
                    ("op", Json::from("replace")),
                    ("path", Json::from("/graph")),
                    ("value", graph_value.clone()),
                ])];
                let preview = propose_patch(&self.workspace, "pack", &pack_id, ops, Some(summary))?;
                let mut fields = vec![("graph", graph_value), ("proposed", Json::from(true))];
                if let Some(obj) = preview.as_object() {
                    for (k, v) in obj {
                        fields.push((k.as_str(), v.clone()));
                    }
                }
                Ok(Json::object(fields))
            }
            None => Ok(Json::object(vec![
                ("graph", graph_value.clone()),
                ("graph_sha256", Json::from(json_sha256(&graph_value))),
                ("valid", Json::from(true)),
                ("requires_apply", Json::from(true)),
            ])),
        }
    }

    fn tool_parse_dot(&self, args: &Json) -> Result<Json, McpError> {
        let dot_text = if let Some(text) = opt_str(args, "dot") {
            text
        } else if let Some(path) = opt_str(args, "path") {
            let resolved = self.workspace.resolve_read(&path, ALLOWED_READ_PREFIXES)?;
            std::fs::read_to_string(&resolved)?
        } else {
            return Err(McpError::invalid_params("parse_dot 需要 dot 文本或 path"));
        };
        let mut parsed = graph::parse_dot(&dot_text)?;
        obj_insert(&mut parsed, "source", Json::from("dot"));
        Ok(parsed)
    }

    fn tool_validate_graph(&self, args: &Json) -> Result<Json, McpError> {
        let (_, graph_value) = self.graph_target(args, "graph")?;
        let stats = graph::validate_graph(&graph_value)?;
        Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("stats", stats.to_json()),
            ("graph_sha256", Json::from(json_sha256(&graph_value))),
        ]))
    }

    fn tool_export_dot(&self, args: &Json) -> Result<Json, McpError> {
        let (_, graph_value) = self.graph_target(args, "graph")?;
        let dot = graph::export_dot(&graph_value)?;
        let mut fields = vec![
            ("ok", Json::from(true)),
            ("dot", Json::from(dot.clone())),
            ("sha256", Json::from(sha256_hex(dot.as_bytes()))),
        ];
        if let Some(out) = opt_str(args, "out") {
            let target = self.workspace.resolve_write(&out, ALLOWED_WRITE_PREFIXES)?;
            std::fs::write(&target, dot.as_bytes())?;
            fields.push(("path", Json::from(out)));
        }
        Ok(Json::object(fields))
    }

    fn node_from_args(args: &Json) -> Result<Json, McpError> {
        if let Some(node_value) = args.get("node") {
            let node = match node_value {
                Json::String(text) => world_core::json::parse_str(text)
                    .map_err(|err| McpError::invalid_params(format!("node JSON 非法：{err}")))?,
                Json::Object(_) => node_value.clone(),
                _ => return Err(McpError::invalid_params("node 必须是对象或 JSON 字符串")),
            };
            return Ok(node);
        }
        let id = req_str(args, "id")?;
        let mut fields = vec![("id", Json::from(id.clone()))];
        if let Some(label) = opt_str(args, "label") {
            fields.push(("label", Json::from(label)));
        }
        if let Some(summary) = opt_str(args, "summary") {
            fields.push(("summary", Json::from(summary)));
        }
        Ok(Json::object(fields))
    }

    fn edge_from_args(args: &Json) -> Result<Json, McpError> {
        if let Some(edge_value) = args.get("edge") {
            let edge = match edge_value {
                Json::String(text) => world_core::json::parse_str(text)
                    .map_err(|err| McpError::invalid_params(format!("edge JSON 非法：{err}")))?,
                Json::Object(_) => edge_value.clone(),
                _ => return Err(McpError::invalid_params("edge 必须是对象或 JSON 字符串")),
            };
            return Ok(edge);
        }
        let from = req_str(args, "from")?;
        let to = req_str(args, "to")?;
        let mut fields = vec![
            ("from", Json::from(from)),
            ("to", Json::from(to)),
            ("condition", Json::Null),
        ];
        if let Some(label) = opt_str(args, "label") {
            fields.push(("label", Json::from(label)));
        }
        if let Some(condition) = opt_str(args, "condition") {
            fields.retain(|(k, _)| *k != "condition");
            fields.push(("condition", Json::from(condition)));
        }
        Ok(Json::object(fields))
    }

    fn tool_upsert_node(&self, args: &Json) -> Result<Json, McpError> {
        let (pack_id, graph_value) = self.graph_target(args, "graph")?;
        let node = Self::node_from_args(args)?;
        let updated = graph::upsert_node(&graph_value, &node)?;
        self.graph_write_result(pack_id, updated, "upsert_node")
    }

    fn tool_upsert_edge(&self, args: &Json) -> Result<Json, McpError> {
        let (pack_id, graph_value) = self.graph_target(args, "graph")?;
        let edge = Self::edge_from_args(args)?;
        let updated = graph::upsert_edge(&graph_value, &edge)?;
        self.graph_write_result(pack_id, updated, "upsert_edge")
    }

    fn tool_propose_condition(&self, args: &Json) -> Result<Json, McpError> {
        let (pack_id, graph_value) = self.graph_target(args, "graph")?;
        let condition = match args.get("condition") {
            Some(Json::String(s)) if !s.trim().is_empty() => Json::from(s.trim()),
            Some(v @ Json::Object(_)) => v.clone(),
            _ => return Err(McpError::invalid_params("condition 必须是非空字符串或对象")),
        };
        let from = opt_str(args, "from");
        let to = opt_str(args, "to");
        let edge_id = opt_str(args, "edge_id");
        if edge_id.is_none() && (from.is_none() || to.is_none()) {
            return Err(McpError::invalid_params(
                "propose_condition 需要 edge_id 或 (from, to)",
            ));
        }
        let edges = graph_value
            .get("edges")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        let mut found = None;
        for edge in &edges {
            let id_match = edge_id
                .as_deref()
                .is_some_and(|id| edge.get("id").and_then(Json::as_str) == Some(id));
            let endpoint_match = from
                .as_deref()
                .is_some_and(|f| edge.get("from").and_then(Json::as_str) == Some(f))
                && to
                    .as_deref()
                    .is_some_and(|t| edge.get("to").and_then(Json::as_str) == Some(t))
                && edge.get("condition").map(Json::is_null).unwrap_or(true);
            if id_match || endpoint_match {
                let mut fields = vec![
                    ("from", edge.get("from").cloned().unwrap_or(Json::Null)),
                    ("to", edge.get("to").cloned().unwrap_or(Json::Null)),
                ];
                for key in ["id", "label", "kind"] {
                    if let Some(v) = edge.get(key) {
                        fields.push((key, v.clone()));
                    }
                }
                fields.push(("condition", condition.clone()));
                found = Some(Json::object(fields));
                break;
            }
        }
        let Some(edge) = found else {
            return Err(McpError::not_found(
                "未找到匹配的边（若边已有 condition，请用 upsert_edge 更新）",
            ));
        };
        let updated = graph::upsert_edge(&graph_value, &edge)?;
        let mut result = self.graph_write_result(pack_id, updated, "propose_condition")?;
        obj_insert(
            &mut result,
            "condition_proposal",
            Json::object(vec![
                ("condition", condition),
                ("applied", Json::from(false)),
            ]),
        );
        Ok(result)
    }

    // ---------- patch ----------

    fn patch_target_from_args(args: &Json) -> Result<(String, String), McpError> {
        let target_type = if let Some(t) = opt_str(args, "target_type") {
            t
        } else if args.get("pack_id").is_some() {
            "pack".to_string()
        } else if args.get("theme_id").is_some() {
            "theme".to_string()
        } else {
            return Err(McpError::invalid_params(
                "需要 target_type + target_id，或 pack_id / theme_id",
            ));
        };
        let target_id = if let Some(id) = opt_str(args, "target_id") {
            id
        } else if target_type == "pack" {
            req_str(args, "pack_id")?
        } else if target_type == "theme" {
            req_str(args, "theme_id")?
        } else {
            return Err(McpError::invalid_params("缺少 target_id"));
        };
        Ok((target_type, target_id))
    }

    fn tool_preview_patch(&self, args: &Json) -> Result<Json, McpError> {
        let (target_type, target_id) = Self::patch_target_from_args(args)?;
        let ops = patch::ops_from_args(args)?;
        let summary = opt_str(args, "summary");
        propose_patch(
            &self.workspace,
            &target_type,
            &target_id,
            ops,
            summary.as_deref(),
        )
    }

    fn tool_apply_patch(&self, args: &Json) -> Result<Json, McpError> {
        let (patch_id, dry_run, backup) = patch::apply_args(args)?;
        apply_patch(&self.workspace, &patch_id, dry_run, backup)
    }

    fn tool_diff_pack(&self, args: &Json) -> Result<Json, McpError> {
        let (target_type, target_id) = Self::patch_target_from_args(args)?;
        patch::diff_pack(
            &self.workspace,
            &target_type,
            &target_id,
            opt_str(args, "patch_id").as_deref(),
        )
    }

    // ---------- sim & report ----------

    fn run_scenario(&self, args: &Json) -> Result<Json, McpError> {
        let turns = opt_u64(args, "turns", 3)?;
        if turns == 0 || turns > 20 {
            return Err(McpError::invalid_params("turns 必须在 1..=20"));
        }
        let seed = opt_str(args, "seed").unwrap_or_else(|| "weilan-m6".to_string());
        let input = opt_str(args, "input").unwrap_or_else(|| "观察潮汐".to_string());
        let pack_id = opt_str(args, "pack_id");
        let mut lore_books: Vec<Json> = Vec::new();
        let mut world_id = "weilan-author-scenario".to_string();
        let mut pack_lore_hits: Vec<Json> = Vec::new();
        if let Some(pack_id) = &pack_id {
            let pack = self.workspace.read_pack(pack_id)?;
            patch::validate_pack(&self.workspace, pack_id, &pack)?;
            world_id = format!("weilan-author-{pack_id}");
            lore_books = pack
                .get("lorebooks")
                .and_then(Json::as_array)
                .cloned()
                .unwrap_or_default();
        }
        let collected_lore: Vec<LoreBook> = lore_books
            .iter()
            .filter_map(|value| world_lore::parse_lorebook(value).ok())
            .collect();
        let mut world = world_core::WorldEngine::init(&seed, &world_id);
        let cfg = world_sim::SimConfig::default();
        let mut sim = world_sim::SimState::new(&world_id, &cfg);
        let mut results = Vec::new();
        for turn in 1..=turns {
            let turn_id = format!("turn-{turn:06}");
            let input_result = world_core::WorldEngine::apply_input(&mut world, &input);
            let sim_input = world_sim::SimTickInput::idle();
            let outcome = world_sim::sim_tick(&mut world, &mut sim, &cfg, &sim_input)
                .map_err(|err| McpError::new(err.code(), err.message().to_string()))?;
            let lore_hits = if collected_lore.is_empty() {
                Vec::new()
            } else {
                let sources: Vec<LoreSource> = collected_lore
                    .iter()
                    .cloned()
                    .map(|book| LoreSource {
                        card_id: pack_id.clone().unwrap_or_else(|| "inline".to_string()),
                        book,
                    })
                    .collect();
                let query = LoreQuery {
                    text: input.clone(),
                    seed: seed.clone(),
                    turn_id: turn_id.clone(),
                    message_index: turn as i64,
                    ..Default::default()
                };
                let slice = world_lore::query_lore(&sources, &query, None);
                slice
                    .hits
                    .iter()
                    .map(|hit| {
                        Json::object(vec![
                            ("entry_id", Json::from(hit.entry_id.clone())),
                            ("content", Json::from(hit.content.clone())),
                            ("priority", Json::from(hit.priority)),
                            ("hop", Json::from(u64::from(hit.hop))),
                        ])
                    })
                    .collect::<Vec<Json>>()
            };
            if !lore_hits.is_empty() {
                pack_lore_hits.push(Json::object(vec![
                    ("turn", Json::from(turn)),
                    ("hits", Json::Array(lore_hits.clone())),
                ]));
            }
            results.push(Json::object(vec![
                ("turn", Json::from(turn)),
                ("turn_id", Json::from(turn_id)),
                ("input_result", input_result),
                ("outcome", outcome.to_json()),
                ("lore_hits", Json::Array(lore_hits)),
            ]));
        }
        Ok(Json::object(vec![
            ("pack_id", pack_id.map(Json::from).unwrap_or(Json::Null)),
            ("world_id", Json::from(world_id)),
            ("seed", Json::from(seed)),
            ("turns", Json::from(turns)),
            ("results", Json::Array(results)),
            ("lore_turns", Json::Array(pack_lore_hits)),
            ("world_hash", Json::from(world.content_hash())),
            ("persisted", Json::from(false)),
        ]))
    }

    fn simulate_tick(&self, args: &Json) -> Result<Json, McpError> {
        let ticks = opt_u64(args, "ticks", 1)?;
        if ticks == 0 || ticks > 100 {
            return Err(McpError::invalid_params("ticks 必须在 1..=100"));
        }
        let seed = opt_str(args, "seed").unwrap_or_else(|| "weilan-m6".to_string());
        let world_id = opt_str(args, "world_id").unwrap_or_else(|| "weilan-author-sim".to_string());
        let tick_minutes = opt_u64(args, "tick_minutes", 1)?;
        if tick_minutes == 0 || tick_minutes > 1440 {
            return Err(McpError::invalid_params("tick_minutes 必须在 1..=1440"));
        }
        let cfg = world_sim::SimConfig {
            tick_minutes,
            ..Default::default()
        };
        cfg.validate()
            .map_err(|err| McpError::new("SIM_VALIDATION", err))?;
        let mut world = world_core::WorldEngine::init(&seed, &world_id);
        let mut sim = world_sim::SimState::new(&world_id, &cfg);
        let mut input = world_sim::SimTickInput::idle();
        if let Some(location) = opt_str(args, "player_location") {
            input.player_location = Some(location);
        }
        if let Some(action) = opt_str(args, "action") {
            input.player_action = Some(action);
        }
        let outcomes = world_sim::advance_ticks(&mut world, &mut sim, &cfg, ticks, &input)
            .map_err(|err| McpError::new(err.code(), err.message().to_string()))?;
        let serialized: Vec<Json> = outcomes
            .iter()
            .map(world_sim::SimOutcome::to_json)
            .collect();
        let last_hash = serialized
            .last()
            .and_then(|v| v.get("state_hash"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        Ok(Json::object(vec![
            ("world_id", Json::from(world_id)),
            ("seed", Json::from(seed)),
            ("ticks", Json::from(ticks)),
            ("tick_minutes", Json::from(tick_minutes)),
            ("outcomes", Json::Array(serialized)),
            ("last_state_hash", Json::from(last_hash)),
            ("world_hash", Json::from(world.content_hash())),
            ("persisted", Json::from(false)),
        ]))
    }

    fn import_report(&self, args: &Json) -> Result<Json, McpError> {
        if let Some(pack_id) = opt_str(args, "pack_id") {
            let pack = self.workspace.read_pack(&pack_id)?;
            let card = pack
                .get("card")
                .ok_or_else(|| McpError::validation("内容包缺少 card"))?;
            let imported = world_card::import_package(card.to_json_string().as_bytes())
                .map_err(|err| McpError::new(err.code(), format!("内容包卡导入失败：{err}")))?;
            let report = imported.report.to_json();
            return Ok(Json::object(vec![
                ("pack_id", Json::from(pack_id)),
                ("repair_suggestions", import_repair_suggestions(&report)),
                (
                    "report_digest",
                    Json::from(sha256_hex(report.to_json_string().as_bytes())),
                ),
                ("report", report),
            ]));
        }
        let (bytes, _source) = self.card_bytes_from_args(args)?;
        let imported = import_package_or_lorebook(&bytes)
            .map_err(|err| McpError::new(err.code(), format!("导入失败：{err}")))?;
        let report = imported.report.to_json();
        Ok(Json::object(vec![
            ("repair_suggestions", import_repair_suggestions(&report)),
            (
                "report_digest",
                Json::from(sha256_hex(report.to_json_string().as_bytes())),
            ),
            ("summary", import_report_summary(&report)),
            ("report", report),
        ]))
    }

    fn audit_tail(&self, args: &Json) -> Result<Json, McpError> {
        let limit = opt_u64(args, "limit", 20)?;
        if limit == 0 || limit > 200 {
            return Err(McpError::invalid_params("limit 必须在 1..=200"));
        }
        let entries = self.audit.tail(limit as usize);
        Ok(Json::object(vec![
            ("count", Json::from(entries.len() as u64)),
            ("entries", Json::Array(entries)),
        ]))
    }
}

/// 角色卡导入优先；非 V2/V3 格式时回退独立世界书导入，让作者侧报告工具覆盖两类素材。
fn import_package_or_lorebook(
    bytes: &[u8],
) -> Result<world_card::ImportedPackage, world_card::CardError> {
    match world_card::import_package(bytes) {
        Ok(pkg) => Ok(pkg),
        Err(err) => match world_card::import_lorebook_bytes(bytes) {
            Ok(pkg) => Ok(pkg),
            Err(_) => Err(err),
        },
    }
}

/// 根据导入报告生成确定性的修复建议（只读、可审计，不修改原报告或任何文件）。
fn import_repair_suggestions(report: &Json) -> Json {
    fn suggestion(priority: &str, code: &str, field: &str, action: String) -> Json {
        Json::object(vec![
            ("priority", Json::from(priority)),
            ("code", Json::from(code)),
            ("field", Json::from(field)),
            ("action", Json::from(action)),
        ])
    }
    let mut suggestions: Vec<Json> = Vec::new();
    if let Some(conflicts) = report.get("conflicts").and_then(Json::as_array) {
        for (index, conflict) in conflicts.iter().enumerate() {
            let field = conflict
                .get("field")
                .and_then(Json::as_str)
                .unwrap_or("conflict");
            let message = conflict
                .get("message")
                .and_then(Json::as_str)
                .unwrap_or("导入存在冲突项");
            suggestions.push(suggestion(
                "P0",
                "RESOLVE_CONFLICT",
                &format!("conflicts[{index}].{field}"),
                format!("先处理冲突：{message}"),
            ));
        }
    }
    if let Some(warnings) = report.get("warnings").and_then(Json::as_array) {
        for warning in warnings {
            let code = warning
                .get("code")
                .and_then(Json::as_str)
                .unwrap_or("WARNING");
            let field = warning.get("field").and_then(Json::as_str).unwrap_or("");
            let message = warning.get("message").and_then(Json::as_str).unwrap_or("");
            if code.ends_with("_REQUIRES_ADULT") {
                suggestions.push(suggestion(
                    "P1",
                    "REMOVE_LEGACY_ADULT_GATE",
                    field,
                    format!("旧版强制年龄拦截已移除；按可选字段处理：{message}"),
                ));
                continue;
            }
            let action = match code {
                "IGNORED_RUNTIME_EXTENSION" => {
                    "扩展脚本不会执行；如需保留请改写为标准 V2/V3 字段".to_string()
                }
                "MISSING_INITIAL_VALUE" | "MISSING_WORLD_FIELD" | "AGE_MISSING_AS_NULL" => {
                    format!("补充缺失初值或确认使用默认值：{message}")
                }
                "IGNORED_LORE_FIELD" | "IGNORED_WORLD_FIELD" => {
                    format!("未映射字段已记入 skipped_items；确认可忽略或迁移到标准字段：{message}")
                }
                _ => format!("检查并修复：{message}"),
            };
            let priority = if code == "CONFLICT" { "P0" } else { "P2" };
            suggestions.push(suggestion(priority, code, field, action));
        }
    }
    if let Some(missing) = report
        .get("missing_initial_values")
        .and_then(Json::as_array)
    {
        for field in missing {
            if let Some(name) = field.as_str() {
                let already = suggestions.iter().any(|s| {
                    s.get("field").and_then(Json::as_str) == Some(name)
                        || s.get("action")
                            .and_then(Json::as_str)
                            .is_some_and(|a| a.contains(name))
                });
                if !already {
                    suggestions.push(suggestion(
                        "P2",
                        "FILL_INITIAL_VALUE",
                        name,
                        format!("缺少初值 {name}；请补充或确认使用平台默认值"),
                    ));
                }
            }
        }
    }
    if suggestions.is_empty() {
        suggestions.push(suggestion(
            "P3",
            "NO_ACTION",
            "",
            "未发现需修复项".to_string(),
        ));
    }
    Json::Array(suggestions)
}

fn import_report_summary(report: &Json) -> Json {
    let count = |key: &str| -> u64 {
        report
            .get(key)
            .and_then(Json::as_array)
            .map_or(0, |items| items.len() as u64)
    };
    Json::object(vec![
        ("kind", report.get("kind").cloned().unwrap_or(Json::Null)),
        (
            "format_version",
            report.get("format_version").cloned().unwrap_or(Json::Null),
        ),
        ("warnings", Json::from(count("warnings"))),
        ("ignored_fields", Json::from(count("ignored_fields"))),
        ("skipped_items", Json::from(count("skipped_items"))),
        ("conflicts", Json::from(count("conflicts"))),
        (
            "missing_initial_values",
            Json::from(count("missing_initial_values")),
        ),
        ("resources", Json::from(count("resources"))),
        ("mapped_fields", Json::from(count("mapped_fields"))),
    ])
}

fn issue(severity: &str, code: &str, entry_id: Option<&str>, message: impl Into<String>) -> Json {
    let mut fields = vec![
        ("severity", Json::from(severity)),
        ("code", Json::from(code)),
        ("message", Json::from(message.into())),
    ];
    if let Some(entry_id) = entry_id {
        fields.push(("entry_id", Json::from(entry_id)));
    }
    Json::object(fields)
}

fn schema_object(props: &[(&str, &str)], required: &[&str]) -> Json {
    let mut properties = BTreeMap::new();
    for (name, kind) in props {
        let schema = match *kind {
            "string" => Json::object(vec![("type", Json::from("string"))]),
            "number" => Json::object(vec![("type", Json::from("number"))]),
            "boolean" => Json::object(vec![("type", Json::from("boolean"))]),
            "array" => Json::object(vec![
                ("type", Json::from("array")),
                ("items", Json::object(vec![("type", Json::from("object"))])),
            ]),
            _ => Json::object(vec![("type", Json::from("object"))]),
        };
        properties.insert((*name).to_string(), schema);
    }
    Json::object(vec![
        ("type", Json::from("object")),
        ("properties", Json::Object(properties)),
        (
            "required",
            Json::Array(required.iter().map(|item| Json::from(*item)).collect()),
        ),
        ("additionalProperties", Json::from(false)),
    ])
}

fn empty_graph() -> Json {
    Json::object(vec![
        ("nodes", Json::Array(Vec::new())),
        ("edges", Json::Array(Vec::new())),
    ])
}

fn empty_lore_like() -> Json {
    Json::object(vec![
        ("lore_id", Json::from("placeholder")),
        ("scope", Json::from("character")),
        ("entries", Json::Array(Vec::new())),
    ])
}

fn pack_summary(pack: &Json, pack_id: &str) -> Json {
    let card_name = pack
        .get("card")
        .and_then(|card| card.get("data"))
        .and_then(|data| data.get("name"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let title = pack
        .get("title")
        .and_then(Json::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| pack_id.to_string());
    Json::object(vec![
        ("pack_id", Json::from(pack_id)),
        ("title", Json::from(title)),
        (
            "version",
            pack.get("version").cloned().unwrap_or(Json::Null),
        ),
        (
            "revision",
            pack.get("revision").cloned().unwrap_or(Json::from(0u64)),
        ),
        ("card_name", Json::from(card_name)),
        (
            "lorebook_count",
            Json::from(
                pack.get("lorebooks")
                    .and_then(Json::as_array)
                    .map(|a| a.len() as u64)
                    .unwrap_or(0),
            ),
        ),
        (
            "themes",
            pack.get("themes")
                .cloned()
                .unwrap_or(Json::Array(Vec::new())),
        ),
    ])
}

fn classify_one(entry: &world_lore::LoreEntry) -> (&'static str, Vec<String>) {
    let mut reasons = Vec::new();
    let id_lower = entry.id.to_ascii_lowercase();
    let content = &entry.content;
    let keys_state = |needle: &str| entry.keys.iter().any(|k| k == needle);
    let condition_present = !entry.conditions.is_null();
    if condition_present
        || key_has_any(
            content,
            &["禁止", "不得", "必须", "规则", "违反", "触发条件"],
        )
        || entry
            .extra
            .get("kind")
            .and_then(Json::as_str)
            .is_some_and(|k| k.contains("rule"))
    {
        reasons.push("包含条件/规则约束语义".to_string());
        return ("rule_constraint", reasons);
    }
    if id_lower.contains("node")
        || id_lower.contains("location")
        || id_lower.contains("place")
        || id_lower.contains("scene")
        || id_lower.contains("节点")
        || id_lower.contains("地点")
        || entry
            .extra
            .get("type")
            .and_then(Json::as_str)
            .is_some_and(|t| t.contains("node") || t.contains("location"))
        || keys_state("观测站")
        || entry
            .keys
            .iter()
            .any(|k| k.contains("站") || k.contains("馆") || k.contains("塔"))
    {
        reasons.push("地点/特殊节点语义".to_string());
        return ("special_node", reasons);
    }
    if entry.priority >= 60
        || entry
            .extra
            .get("type")
            .and_then(Json::as_str)
            .is_some_and(|t| t.contains("entity") || t.contains("character"))
        || entry
            .extra
            .get("kind")
            .and_then(Json::as_str)
            .is_some_and(|k| k.contains("entity"))
        || entry.id.contains("character")
    {
        reasons.push("实体档案或高优先级条目".to_string());
        return ("entity_profile", reasons);
    }
    let char_count = content.chars().count();
    if char_count <= 60 && entry.keys.is_empty() && entry.aliases.is_empty() {
        reasons.push("短文本、无检索键，按氛围描写归档".to_string());
        return ("atmosphere", reasons);
    }
    reasons.push("默认按静态设定归档".to_string());
    ("static_setting", reasons)
}

fn key_has_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

fn normalized_fields(
    normalized: &Json,
) -> (String, String, String, String, BTreeMap<String, Json>) {
    let name = normalized
        .get("identity")
        .and_then(|v| v.get("name"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let description = normalized
        .get("psychology")
        .and_then(|v| v.get("description"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let personality = normalized
        .get("psychology")
        .and_then(|v| v.get("personality"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let scenario = normalized
        .get("psychology")
        .and_then(|v| v.get("scenario"))
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string();
    let mut static_fields = BTreeMap::new();
    if let Some(static_layer) = normalized.get("static_layer").and_then(Json::as_object) {
        for (key, value) in static_layer {
            static_fields.insert(key.clone(), value.clone());
        }
    }
    (name, description, personality, scenario, static_fields)
}

fn lore_to_st_character_book(lorebooks: &[Json]) -> Json {
    let mut entries = Vec::new();
    for book in lorebooks {
        let Ok(parsed) = world_lore::parse_lorebook(book) else {
            continue;
        };
        for entry in &parsed.entries {
            entries.push(Json::object(vec![
                ("id", Json::from(entry.id.clone())),
                (
                    "keys",
                    Json::Array(entry.keys.iter().cloned().map(Json::from).collect()),
                ),
                (
                    "secondary_keys",
                    Json::Array(entry.aliases.iter().cloned().map(Json::from).collect()),
                ),
                ("content", Json::from(entry.content.clone())),
                ("enabled", Json::from(true)),
                ("insertion_order", Json::from(entry.priority)),
                ("constant", Json::from(false)),
                ("selective", Json::from(!entry.aliases.is_empty())),
                ("position", Json::from("before_char")),
                (
                    "extensions",
                    Json::object(vec![
                        (
                            "namespace",
                            entry
                                .namespace
                                .clone()
                                .map(Json::from)
                                .unwrap_or(Json::Null),
                        ),
                        ("depth", entry.depth.map(Json::from).unwrap_or(Json::Null)),
                        (
                            "probability",
                            entry.probability.map(json_f64).unwrap_or(Json::Null),
                        ),
                    ]),
                ),
            ]));
        }
    }
    Json::object(vec![
        ("name", Json::from("weilan-lore")),
        ("entries", Json::Array(entries)),
    ])
}

fn data_fields_from_normalized(
    normalized: &Json,
    name_hint: &str,
    format: &str,
    lorebooks: &[Json],
) -> Json {
    let (name, description, personality, scenario, static_fields) = normalized_fields(normalized);
    let mut fields = vec![
        (
            "name",
            Json::from(if name.trim().is_empty() {
                name_hint.to_string()
            } else {
                name
            }),
        ),
        ("description", Json::from(description)),
        ("personality", Json::from(personality)),
        ("scenario", Json::from(scenario)),
        (
            "first_mes",
            static_fields
                .get("first_mes")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "mes_example",
            static_fields
                .get("mes_example")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "tags",
            normalized
                .get("tags")
                .cloned()
                .unwrap_or_else(|| Json::Array(Vec::new())),
        ),
        (
            "creator",
            static_fields
                .get("creator")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "character_version",
            static_fields
                .get("character_version")
                .cloned()
                .unwrap_or_else(|| Json::from("0.1.0")),
        ),
        (
            "system_prompt",
            static_fields
                .get("system_prompt")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "post_history_instructions",
            static_fields
                .get("post_history_instructions")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "alternate_greetings",
            static_fields
                .get("alternate_greetings")
                .cloned()
                .unwrap_or_else(|| Json::Array(Vec::new())),
        ),
        (
            "creator_notes",
            static_fields
                .get("creator_notes")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        ("character_book", lore_to_st_character_book(lorebooks)),
    ];
    if format == "v3" {
        fields.push((
            "group_only_greetings",
            static_fields
                .get("group_only_greetings")
                .cloned()
                .unwrap_or_else(|| Json::Array(Vec::new())),
        ));
        if let Some(nickname) = static_fields.get("nickname") {
            fields.push(("nickname", nickname.clone()));
        }
    }
    Json::object(fields)
}

fn normalized_to_v3(normalized: &Json, name_hint: &str) -> Json {
    normalized_to_v3_with_lore(normalized, name_hint, &[])
}

fn normalized_to_v3_with_lore(normalized: &Json, name_hint: &str, lorebooks: &[Json]) -> Json {
    Json::object(vec![
        ("spec", Json::from("chara_card_v3")),
        ("spec_version", Json::from("3.0")),
        (
            "data",
            data_fields_from_normalized(normalized, name_hint, "v3", lorebooks),
        ),
    ])
}

fn normalized_to_v2_with_lore(normalized: &Json, name_hint: &str, lorebooks: &[Json]) -> Json {
    Json::object(vec![
        ("spec", Json::from("chara_card_v2")),
        ("spec_version", Json::from("2.0")),
        (
            "data",
            data_fields_from_normalized(normalized, name_hint, "v2", lorebooks),
        ),
    ])
}

/// 把错误对象转为工具错误结果（给需要“返回 ok=false”的调用方复用）。
pub fn error_payload(err: &McpError) -> Json {
    error_result(err)
}

/// 供 headless 校验的工作区打开辅助：路径解析到绝对路径。
pub fn ensure_workspace(path: &std::path::Path) -> Result<Workspace, McpError> {
    Workspace::open(path)
}

/// 文件写入辅助（headless 夹具生成用；只写 UTF-8 文本）。
pub fn write_export_json(ws: &Workspace, rel: &str, value: &Json) -> Result<String, McpError> {
    let target = ws.resolve_write(rel, ALLOWED_WRITE_PREFIXES)?;
    write_json_atomic(&target, value)?;
    Ok(rel.to_string())
}

#[cfg(test)]
mod repair_tests {
    use super::*;

    #[test]
    fn world_card_import_report_is_deterministic_with_repair_suggestions() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../spec/fixtures/world-card.v1.json"),
        )
        .unwrap();
        let first = world_card::import_package(&bytes).unwrap();
        let second = world_card::import_package(&bytes).unwrap();
        assert_eq!(first.kind, "world");
        let report = first.report.to_json();
        assert_eq!(
            report.to_json_string(),
            second.report.to_json().to_json_string()
        );
        assert_eq!(
            import_repair_suggestions(&report).to_json_string(),
            import_repair_suggestions(&second.report.to_json()).to_json_string()
        );
        let summary = import_report_summary(&report);
        assert_eq!(summary.get("kind").and_then(Json::as_str), Some("world"));
        assert_eq!(summary.get("warnings").and_then(Json::as_u64), Some(0));
    }

    #[test]
    fn lore_group_survives_pack_and_does_not_affect_query_lore() {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-lore-group-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).expect("workspace");
        let router = ToolRouter::new(ws);
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let card = world_core::json::parse_str(
            r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"分组测试","description":"d"}}"#,
        )
        .unwrap();
        let book = world_core::json::parse_str(
            r#"{"schema_version":1,"lore_id":"lore-group","scope":"world","entries":[
              {"id":"g1","keys":["潮汐"],"content":"同展示分组甲","priority":10,"group":"场景/潮汐"},
              {"id":"g2","keys":["潮汐"],"content":"同展示分组乙","priority":10,"group":"场景/潮汐"},
              {"id":"plain","keys":["潮汐"],"content":"未分组条目","priority":10}
            ]}"#,
        )
        .unwrap();
        let create_args = Json::object(vec![
            ("pack_id", Json::from("lore-group-pack")),
            ("card", card),
            ("lorebooks", Json::Array(vec![book])),
        ]);
        router
            .call("create_pack", &create_args, &ctx)
            .expect("create_pack");
        let pack_args = Json::object(vec![("pack_id", Json::from("lore-group-pack"))]);
        let got = router.call("get_pack", &pack_args, &ctx).expect("get_pack");
        let entries = got
            .get("pack")
            .and_then(|p| p.get("lorebooks"))
            .and_then(Json::as_array)
            .and_then(|books| books.first())
            .and_then(|b| b.get("entries"))
            .and_then(Json::as_array)
            .expect("保存的世界书条目");
        assert_eq!(
            entries[0].get("group").and_then(Json::as_str),
            Some("场景/潮汐"),
            "create_pack 必须保留展示分组"
        );
        assert!(
            entries[0].get("inclusion_group").is_none(),
            "group 不得写入 inclusion_group"
        );
        assert!(entries[2].get("group").is_none(), "未分组保持缺失");

        let lint = router
            .call("lint_worldbook", &pack_args, &ctx)
            .expect("lint_worldbook");
        assert!(
            !lint
                .get("issues")
                .and_then(Json::as_array)
                .map(|items| items
                    .iter()
                    .any(|i| i.get("severity").and_then(Json::as_str) == Some("error")))
                .unwrap_or(false),
            "带展示分组的世界书不应产生 lint error：{lint:?}"
        );

        let query_args = Json::object(vec![
            ("pack_id", Json::from("lore-group-pack")),
            ("text", Json::from("潮汐")),
        ]);
        let queried = router
            .call("query_lore", &query_args, &ctx)
            .expect("query_lore");
        let hit_ids: Vec<&str> = queried
            .get("hits")
            .and_then(Json::as_array)
            .expect("hits")
            .iter()
            .filter_map(|h| h.get("entry_id").and_then(Json::as_str))
            .collect();
        assert_eq!(
            hit_ids.len(),
            3,
            "同展示分组的条目仍应全部可命中：{hit_ids:?}"
        );
        assert!(hit_ids.contains(&"g1") && hit_ids.contains(&"g2") && hit_ids.contains(&"plain"));
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn warnings_become_actionable_repair_suggestions() {
        let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"修复样本","description":"d","extensions":{"tavern_helper":{"scripts":["x"]}}}}"#;
        let pkg = world_card::import_package(card.as_bytes()).unwrap();
        let suggestions = import_repair_suggestions(&pkg.report.to_json());
        let list = suggestions.as_array().unwrap();
        assert!(
            list.iter()
                .any(|s| s.get("code").and_then(Json::as_str) == Some("IGNORED_RUNTIME_EXTENSION"))
        );
        assert!(
            list.iter()
                .all(|s| s.get("action").and_then(Json::as_str).is_some())
        );
    }

    #[test]
    fn external_export_fixtures_pass_author_tools_deterministically() {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-import-fixtures-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).expect("workspace");
        let router = ToolRouter::new(ws);
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let fixtures = [
            (
                include_str!("../../../../spec/fixtures/import/world-book-mcp-card-v2.json"),
                "character_card_v2",
                "v2",
                "card:st-v2:闻溪",
            ),
            (
                include_str!("../../../../spec/fixtures/import/world-book-mcp-card-v3.json"),
                "character_card_v3",
                "v3",
                "card:st-v3:闻溪",
            ),
            (
                include_str!("../../../../spec/fixtures/import/yongsheng-compat-card.json"),
                "character_card_v3",
                "v3",
                "card:st-v3:修真世界模拟器（脱敏夹具）",
            ),
        ];
        for (source, kind, version, card_id) in fixtures {
            let card = world_core::json::parse_str(source).expect("fixture JSON");
            let args = Json::object(vec![("card", card)]);
            let parsed = router.call("parse_card", &args, &ctx).expect("parse_card");
            assert_eq!(parsed.get("kind").and_then(Json::as_str), Some(kind));
            assert_eq!(
                parsed.get("format_version").and_then(Json::as_str),
                Some(version)
            );
            assert_eq!(parsed.get("card_id").and_then(Json::as_str), Some(card_id));
            let parsed_again = router
                .call("parse_card", &args, &ctx)
                .expect("parse_card repeat");
            assert_eq!(parsed, parsed_again, "parse_card 同输入同输出");

            let validated = router
                .call("validate_card", &args, &ctx)
                .expect("validate_card");
            assert_eq!(validated.get("ok").and_then(Json::as_bool), Some(true));
            assert_eq!(
                validated.get("card_id").and_then(Json::as_str),
                Some(card_id)
            );

            let normalized = router
                .call("normalize_card", &args, &ctx)
                .expect("normalize_card");
            assert_eq!(
                normalized.get("schema_version").and_then(Json::as_u64),
                Some(1)
            );
            assert_eq!(
                normalized.get("card_id").and_then(Json::as_str),
                Some(card_id)
            );
            assert_eq!(
                normalized.get("report_digest"),
                parsed.get("report_digest"),
                "parse_card 与 normalize_card 报告摘要一致"
            );
            let normalized_again = router
                .call("normalize_card", &args, &ctx)
                .expect("normalize_card repeat");
            assert_eq!(normalized, normalized_again, "normalize_card 同输入同输出");

            let report = router
                .call("import_report", &args, &ctx)
                .expect("import_report");
            assert_eq!(
                report
                    .get("summary")
                    .and_then(|s| s.get("kind"))
                    .and_then(Json::as_str),
                Some(kind)
            );
            assert_eq!(report.get("report_digest"), parsed.get("report_digest"));
        }

        let lorebook = world_core::json::parse_str(include_str!(
            "../../../../spec/fixtures/import/world-book-mcp-lorebook.json"
        ))
        .expect("lorebook JSON");
        let lore_args = Json::object(vec![("card", lorebook)]);
        let report = router
            .call("import_report", &lore_args, &ctx)
            .expect("lorebook import_report");
        assert_eq!(
            report
                .get("summary")
                .and_then(|s| s.get("kind"))
                .and_then(Json::as_str),
            Some("lorebook")
        );
        let report_again = router
            .call("import_report", &lore_args, &ctx)
            .expect("lorebook import_report repeat");
        assert_eq!(report, report_again);
        let normalized = router
            .call("normalize_card", &lore_args, &ctx)
            .expect("lorebook normalize");
        assert_eq!(
            normalized.get("kind").and_then(Json::as_str),
            Some("lorebook")
        );
        assert!(normalized.get("exportable_v3").is_some_and(Json::is_null));
        assert_eq!(
            normalized
                .get("lorebooks")
                .and_then(Json::as_array)
                .map(|books| books.len()),
            Some(1)
        );
    }

    fn web_platform_workspace(tag: &str) -> (ToolRouter, std::path::PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).expect("workspace");
        (ToolRouter::new(ws), dir)
    }

    #[test]
    fn export_web_book_default_shell_package_limit_and_audit() {
        let (router, dir) = web_platform_workspace("web-book");
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let lorebook = world_core::json::parse_str(
            r#"{"schema_version":1,"lore_id":"web-book","scope":"world","entries":[
              {"id":"g1","keys":["潮汐"],"aliases":["涨潮"],"keysecondary":["夜"],"logic":"AND_ANY",
               "conditions":{"enabled":true},"priority":10,"content":"潮汐条目","group":"场景/潮汐"},
              {"id":"g2","keys":["灯塔"],"content":"灯塔条目","priority":5}
            ]}"#,
        )
        .unwrap();
        let base_args = Json::object(vec![
            ("lorebook", lorebook.clone()),
            ("out", Json::from("exports/web-book-array.json")),
        ]);
        let exported = router
            .call("export_web_book", &base_args, &ctx)
            .expect("export bare array");
        assert_eq!(exported.get("exported").and_then(Json::as_bool), Some(true));
        assert_eq!(
            exported.get("shell").and_then(Json::as_str),
            Some("bare_array")
        );
        assert_eq!(exported.get("entry_count").and_then(Json::as_u64), Some(2));
        let array_text = std::fs::read_to_string(dir.join("exports/web-book-array.json")).unwrap();
        assert!(
            array_text.trim_start().starts_with('['),
            "默认外壳应为裸数组"
        );
        let array = world_core::json::parse_str(&array_text).unwrap();
        let first = array.as_array().unwrap().first().unwrap();
        assert_eq!(first.get("group").and_then(Json::as_str), Some("场景/潮汐"));
        assert_eq!(
            first.get("content").and_then(Json::as_str),
            Some("潮汐条目")
        );
        assert!(first.get("inclusion_group").is_none());
        assert_eq!(
            first.get("keys").and_then(Json::as_array).map(Vec::len),
            Some(1)
        );
        assert_eq!(first.get("aliases").and_then(Json::as_str), None);
        assert_eq!(
            first
                .get("aliases")
                .and_then(Json::as_array)
                .and_then(|items| items.first())
                .and_then(Json::as_str),
            Some("涨潮")
        );

        let package_fields = Json::object(vec![
            ("pre_text", Json::from("前情")),
            ("post_text", Json::Null),
            ("unknown", Json::from("忽略")),
        ]);
        let package_args = Json::object(vec![
            ("lorebook", lorebook),
            ("whole_package", Json::from(true)),
            ("package_fields", package_fields),
            ("out", Json::from("exports/web-book-package.json")),
        ]);
        let packaged = router
            .call("export_web_book", &package_args, &ctx)
            .expect("export package");
        assert_eq!(
            packaged.get("shell").and_then(Json::as_str),
            Some("whole_package")
        );
        let package_text =
            std::fs::read_to_string(dir.join("exports/web-book-package.json")).unwrap();
        let package = world_core::json::parse_str(&package_text).unwrap();
        assert_eq!(package.get("pre_text").and_then(Json::as_str), Some("前情"));
        assert!(package.get("post_text").is_none());
        assert!(package.get("unknown").is_none());
        let items = package.get("world_book").and_then(Json::as_array).unwrap();
        assert_eq!(
            items[0].get("group").and_then(Json::as_str),
            Some("场景/潮汐")
        );

        let over_args = Json::object(vec![
            (
                "lorebook",
                world_core::json::parse_str(
                    r#"{"entries":[{"id":"a","keys":["甲"],"content":"一"},{"id":"b","keys":["乙"],"content":"二"}]}"#,
                )
                .unwrap(),
            ),
            ("max_entries", Json::from(1u64)),
            ("out", Json::from("exports/over-limit.json")),
        ]);
        let err = router
            .call("export_web_book", &over_args, &ctx)
            .expect_err("超限必须拒绝");
        assert_eq!(err.code, "LIMIT_EXCEEDED");
        assert!(err.message.contains("当前 2 条/2 字"));
        assert!(err.message.contains("超限数量：条数 +1"));
        assert!(
            !dir.join("exports/over-limit.json").exists(),
            "超限不得写出截断产物"
        );

        let audit = router.audit_log().read_all();
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:export_web_book")
                && entry.get("outcome").and_then(Json::as_str) == Some("ok")
        }));
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:export_web_book")
                && entry.get("code").and_then(Json::as_str) == Some("LIMIT_EXCEEDED")
        }));
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn export_web_book_from_pack_keeps_group_and_fields() {
        let (router, dir) = web_platform_workspace("web-book-pack");
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let card = world_core::json::parse_str(
            r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"导书测试","description":"d"}}"#,
        )
        .unwrap();
        let book = world_core::json::parse_str(
            r#"{"schema_version":1,"lore_id":"pack-book","scope":"world","entries":[
              {"id":"g1","keys":["潮汐"],"content":"潮汐条目","priority":10,"group":"场景/潮汐","inclusion_group":"互斥甲"}
            ]}"#,
        )
        .unwrap();
        router
            .call(
                "create_pack",
                &Json::object(vec![
                    ("pack_id", Json::from("web-book-pack")),
                    ("card", card),
                    ("lorebooks", Json::Array(vec![book])),
                ]),
                &ctx,
            )
            .expect("create_pack");
        let exported = router
            .call(
                "export_web_book",
                &Json::object(vec![
                    ("pack_id", Json::from("web-book-pack")),
                    ("lore_id", Json::from("pack-book")),
                    ("out", Json::from("exports/from-pack.json")),
                ]),
                &ctx,
            )
            .expect("export from pack");
        let world_book = exported.get("world_book").and_then(Json::as_array).unwrap();
        assert_eq!(
            world_book[0].get("group").and_then(Json::as_str),
            Some("场景/潮汐")
        );
        assert_eq!(
            world_book[0].get("inclusion_group").and_then(Json::as_str),
            Some("互斥甲")
        );
        assert_eq!(
            world_book[0].get("content").and_then(Json::as_str),
            Some("潮汐条目")
        );
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn check_web_vars_validates_templates_switches_and_audits() {
        let (router, dir) = web_platform_workspace("web-vars");
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let card = world_core::json::parse_str(
            r#"{"model_config":{
              "ai_variable_json":"{\"name\":\"阿岚\",\"tags\":[\"雨夜\"]}",
              "ai_variable_template":"<p>{{name}}</p>{{#each tags}}{{this}}{{/each}}",
              "ai_variable_prompt":"保持简短",
              "extend":{"ai_variable_enabled":true}
            }}"#,
        )
        .unwrap();
        let checked = router
            .call("check_web_vars", &Json::object(vec![("card", card)]), &ctx)
            .expect("check card vars");
        assert_eq!(checked.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(checked.get("valid").and_then(Json::as_bool), Some(true));
        assert_eq!(checked.get("source").and_then(Json::as_str), Some("card"));
        assert_eq!(
            checked
                .get("detection")
                .and_then(|d| d.get("uses_panel"))
                .and_then(Json::as_bool),
            Some(true)
        );
        assert!(
            checked
                .get("model_config")
                .and_then(|m| m.get("ai_variable_template"))
                .and_then(Json::as_str)
                .is_some()
        );

        let invalid = router.call(
            "check_web_vars",
            &Json::object(vec![
                ("ai_variable_json", Json::from("{\"name\":\"阿岚\"}")),
                ("ai_variable_template", Json::from("<p>{{missing}}</p>")),
                ("enabled", Json::from(true)),
            ]),
            &ctx,
        );
        let err = invalid.expect_err("非法模板必须拦截");
        assert_eq!(err.code, "VALIDATION");
        assert!(err.message.contains("missing"));
        assert!(err.message.contains("模板引用了骨架里没有的字段"));

        let off = router
            .call(
                "check_web_vars",
                &Json::object(vec![
                    ("ai_variable_json", Json::from("{\"name\":\"阿岚\"}")),
                    ("ai_variable_template", Json::from("<p>{{name}}</p>")),
                    ("enabled", Json::from(false)),
                ]),
                &ctx,
            )
            .expect("switch off check");
        assert!(
            off.get("notices")
                .and_then(Json::as_array)
                .map(|items| !items.is_empty())
                .unwrap_or(false)
        );
        assert!(
            off.get("model_config")
                .and_then(|m| m.get("ai_variable_template"))
                .is_none(),
            "开关关闭时不得写出模板"
        );
        assert_eq!(
            off.get("detection")
                .and_then(|d| d.get("enabled"))
                .and_then(Json::as_bool),
            Some(false)
        );

        let audit = router.audit_log().read_all();
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:check_web_vars")
                && entry.get("outcome").and_then(Json::as_str) == Some("ok")
        }));
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:check_web_vars")
                && entry.get("code").and_then(Json::as_str) == Some("VALIDATION")
        }));
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn import_web_configurator_returns_draft_report_audits_and_never_saves() {
        let (router, dir) = web_platform_workspace("web-configurator");
        let ctx = RequestContext::new("test", "127.0.0.1", None);
        let tools = router.list_tools();
        assert!(
            tools
                .as_array()
                .is_some_and(|items| items.iter().any(|tool| {
                    tool.get("name").and_then(Json::as_str) == Some("import_web_configurator")
                })),
            "tools/list 必须包含 import_web_configurator"
        );

        let html = r#"<!doctype html>
<html><body>
<label for="name">姓名</label>
<input id="name" name="name" value="阿岚" required maxlength="20">
<select id="age"><option value="18">18</option><option value="22" selected>22</option></select>
<textarea id="bio" name="bio">设定文本</textarea>
<label><input type="checkbox" id="consent" name="consent" checked> 同意</label>
<div id="personality-chips" data-composite="chips"><span class="chip" data-value="冷静">冷静</span><span class="chip" data-value="直率" data-selected="true">直率</span></div>
<script type="application/json" id="model_config">{"ai_variable_json":"{\"name\":\"阿岚\",\"age\":22,\"mood\":\"\",\"unused\":1}","ai_variable_template":"<p>{{name}} / {{missingTemplate}}</p>","ai_variable_prompt":"p","extend":{"ai_variable_enabled":true}}</script>
<script>
const SERIAL_TYPES = ["速度", "力量"];
function generatePreview() { return "姓名：" + document.getElementById('name').value; }
function nextStep(){ document.getElementById('step2').style.display = 'block'; }
</script>
</body></html>"#;
        std::fs::write(dir.join("inbox/sample.html"), html).unwrap();
        let before = std::fs::read(dir.join("inbox/sample.html")).unwrap();

        let imported = router
            .call(
                "import_web_configurator",
                &Json::object(vec![("path", Json::from("inbox/sample.html"))]),
                &ctx,
            )
            .expect("导入只读样例");
        assert_eq!(imported.get("ok").and_then(Json::as_bool), Some(true));
        assert_eq!(imported.get("written").and_then(Json::as_bool), Some(false));
        assert!(imported.get("out").is_some_and(Json::is_null));
        assert_eq!(
            imported
                .get("source")
                .and_then(|s| s.get("html_modified"))
                .and_then(Json::as_bool),
            Some(false)
        );
        let fields = imported
            .get("configurator_fields")
            .and_then(Json::as_array)
            .unwrap();
        assert!(
            fields
                .iter()
                .any(|f| f.get("id").and_then(Json::as_str) == Some("name"))
        );
        assert!(
            fields
                .iter()
                .any(|f| f.get("kind").and_then(Json::as_str) == Some("composite"))
        );
        let persona = imported.get("draft_persona").unwrap();
        assert_eq!(
            persona.get("status").and_then(Json::as_str),
            Some("draft_requires_review")
        );
        assert_eq!(
            persona.get("requires_human_review").and_then(Json::as_bool),
            Some(true)
        );
        let suggestions = persona
            .get("mapping_suggestions")
            .and_then(Json::as_array)
            .unwrap();
        assert!(suggestions.iter().any(|s| {
            s.get("target").and_then(Json::as_str) == Some("card.identity.name")
                && s.get("applied").and_then(Json::as_bool) == Some(false)
        }));
        let preview = imported
            .get("preview_template")
            .and_then(Json::as_array)
            .unwrap();
        assert!(preview.iter().any(|item| {
            item.get("name").and_then(Json::as_str) == Some("generatePreview")
                && item
                    .get("source")
                    .and_then(Json::as_str)
                    .is_some_and(|source| source.contains("document.getElementById('name').value"))
        }));
        let presets = imported.get("presets").and_then(Json::as_array).unwrap();
        assert!(
            presets
                .iter()
                .any(|p| p.get("name").and_then(Json::as_str) == Some("SERIAL_TYPES"))
        );
        let report = imported.get("report").unwrap();
        let summary = report.get("summary").unwrap();
        assert_eq!(
            summary.get("html_modified").and_then(Json::as_bool),
            Some(false)
        );
        assert_eq!(
            summary.get("draft_requires_review").and_then(Json::as_bool),
            Some(true)
        );
        let dynamic = report
            .get("unparsed_dynamic_logic")
            .and_then(Json::as_array)
            .unwrap();
        assert!(dynamic.iter().any(|item| {
            item.get("kind").and_then(Json::as_str) == Some("script_block")
                && item.get("dropped").and_then(Json::as_bool) == Some(true)
        }));
        let issues = imported
            .get("variable_bindings")
            .and_then(|v| v.get("issues"))
            .and_then(Json::as_array)
            .unwrap();
        let kinds: Vec<&str> = issues
            .iter()
            .filter_map(|issue| issue.get("kind").and_then(Json::as_str))
            .collect();
        assert!(
            kinds.contains(&"missing"),
            "缺少字段必须在绑定校验报告：{kinds:?}"
        );
        assert!(
            kinds.contains(&"undefined"),
            "模板未知引用必须报告：{kinds:?}"
        );
        assert!(kinds.contains(&"unused"), "骨架未用变量必须报告：{kinds:?}");
        assert_eq!(
            std::fs::read(dir.join("inbox/sample.html")).unwrap(),
            before
        );
        assert!(
            std::fs::read_dir(dir.join("exports"))
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(true),
            "默认只返回草稿，不得写 exports/"
        );

        let out_call = router
            .call(
                "import_web_configurator",
                &Json::object(vec![
                    ("html", Json::from(html)),
                    ("out", Json::from("exports/configurator-draft.json")),
                ]),
                &ctx,
            )
            .expect("带 out 落草稿");
        assert_eq!(out_call.get("written").and_then(Json::as_bool), Some(true));
        assert_eq!(
            out_call.get("out").and_then(Json::as_str),
            Some("exports/configurator-draft.json")
        );
        let draft_path = dir.join("exports/configurator-draft.json");
        let draft_text = std::fs::read_to_string(&draft_path).unwrap();
        let draft = world_core::json::parse_str(&draft_text).unwrap();
        assert!(draft.get("draft_persona").is_some());
        assert!(draft.get("configurator_fields").is_some());
        assert!(draft.get("report").is_some());
        assert_eq!(
            std::fs::read(dir.join("inbox/sample.html")).unwrap(),
            before
        );

        let missing_source = router.call("import_web_configurator", &Json::object(vec![]), &ctx);
        assert_eq!(missing_source.expect_err("缺来源").code, "INVALID_PARAMS");
        let both_sources = router.call(
            "import_web_configurator",
            &Json::object(vec![
                ("html", Json::from("<p>x</p>")),
                ("text", Json::from("<p>y</p>")),
            ]),
            &ctx,
        );
        assert_eq!(both_sources.expect_err("来源二选一").code, "INVALID_PARAMS");
        let empty_html = router.call(
            "import_web_configurator",
            &Json::object(vec![("html", Json::from("   "))]),
            &ctx,
        );
        assert_eq!(empty_html.expect_err("空 HTML").code, "VALIDATION");
        let wrong_type = router.call(
            "import_web_configurator",
            &Json::object(vec![("html", Json::from(42i64))]),
            &ctx,
        );
        assert_eq!(wrong_type.expect_err("类型错误").code, "INVALID_PARAMS");
        assert!(
            router
                .call(
                    "import_web_configurator",
                    &Json::object(vec![
                        ("html", Json::from(html)),
                        ("out", Json::from("packs/evil.json")),
                    ]),
                    &ctx,
                )
                .is_err(),
            "out 不得写入 exports/ 之外"
        );

        let audit = router.audit_log().read_all();
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:import_web_configurator")
                && entry.get("outcome").and_then(Json::as_str) == Some("ok")
        }));
        assert!(audit.iter().any(|entry| {
            entry.get("action").and_then(Json::as_str) == Some("tool:import_web_configurator")
                && entry.get("outcome").and_then(Json::as_str) == Some("error")
        }));
        assert!(!dir.join("packs/evil.json").exists(), "越界 out 绝不能落盘");
        crate::util::remove_dir_best_effort(&dir);
    }
}

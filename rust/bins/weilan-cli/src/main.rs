// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜无头 CLI（M1 持久层 + 导入闭环；全自研零第三方依赖）。
//!
//! 命令：
//! - `validate-fixtures [--report <path>]`：M0 夹具校验与报告（行为保持）；
//! - `import-card --store <dir> --file <path> [--report <path>]`：导入 V2/V3 JSON/PNG 角色卡；
//! - `import-lorebook --store <dir> --file <path> [--card-id <id>]`：导入独立/挂载世界书；
//! - `list-cards --store <dir>`：列出内容库卡片与当前世界指针；
//! - `remove-card --store <dir> --card-id <id>`：级联卸载并输出清理报告；
//! - `replay-hash --store <dir> --save-id <id> [--seed <seed>] [--steps <n>]`：确定性回放哈希；
//! - `m7-params [--recommended] [--check <path>]`：输出 / 校验 M7 §15.5 性能参数目录；
//! - ench-lore / ench-sim / ench-store / llm-drill：M7 可复现压测与网络故障演练（读数见 docs/M7性能基线与参数.md）；
//! - `sqlite-version`：打印动态加载的系统 SQLite 版本与来源。
#![forbid(unsafe_code)]

mod m7_bench;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use world_card::{
    CardError, DotPreview, ImportReport, import_lorebook_from_path, import_package_from_path,
    import_st_card_v2, preview_dot,
};
use world_core::Json;
use world_core::WorldEngine;
use world_core::json;
use world_core::validate_instance;
use world_lore::{CompatNote, compat_mapping_report};
use world_store::{Store, StoreError, sqlite_runtime_info};

struct SchemaRow {
    fixture: String,
    schema: String,
    role: String,
    result: String,
}

struct StSummary {
    report: ImportReport,
    target_schema: String,
    unexplained_warnings: usize,
}

struct DotSummary {
    preview: DotPreview,
    unexplained_warnings: usize,
}

fn repo_root() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    base.canonicalize().unwrap_or(base)
}

fn read_json(path: &Path) -> Result<Json, String> {
    let text =
        fs::read_to_string(path).map_err(|err| format!("读取 {} 失败：{err}", path.display()))?;
    json::parse_str(&text).map_err(|err| format!("解析 {} 失败：{err}", path.display()))
}

fn load_schemas(schema_dir: &Path) -> Result<BTreeMap<String, Json>, String> {
    let mut schemas = BTreeMap::new();
    let entries = fs::read_dir(schema_dir)
        .map_err(|err| format!("读取 {} 失败：{err}", schema_dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|err| format!("读取 Schema 目录项失败：{err}"))?
            .path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("Schema 文件名非法：{}", path.display()))?
            .to_string();
        schemas.insert(name, read_json(&path)?);
    }
    if schemas.is_empty() {
        return Err(format!("{} 中没有 Schema 文件", schema_dir.display()));
    }
    Ok(schemas)
}

fn field_str<'a>(item: &'a Json, key: &str) -> Result<&'a str, String> {
    item.get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("manifest 条目缺少字符串字段 {key}：{item}"))
}

fn md_escape(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn validate_fixture(
    root: &Path,
    schemas: &BTreeMap<String, Json>,
    schema_name: &str,
    fixture_rel: &str,
) -> Result<(), String> {
    let schema = schemas
        .get(schema_name)
        .ok_or_else(|| format!("找不到 Schema：{schema_name}"))?;
    let instance = read_json(&root.join(fixture_rel))?;
    validate_instance(schema, &instance).map_err(|errs| errs.join("；"))
}

fn validate_fixtures(root: &Path, report_path: Option<&Path>) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let schemas = match load_schemas(&root.join("spec/schema")) {
        Ok(schemas) => schemas,
        Err(err) => return Err(vec![err]),
    };

    let manifest = match read_json(&root.join("spec/fixtures/manifest.json")) {
        Ok(value) => value,
        Err(err) => return Err(vec![err]),
    };

    let mut schema_rows = Vec::new();
    let mut covered_schemas = BTreeSet::new();

    let entries = manifest
        .get("schema_fixtures")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    for item in entries {
        let fixture = match field_str(&item, "fixture") {
            Ok(v) => v.to_string(),
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        let schema = match field_str(&item, "schema") {
            Ok(v) => v.to_string(),
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        let role = item
            .get("role")
            .and_then(Json::as_str)
            .unwrap_or("fixture")
            .to_string();
        covered_schemas.insert(schema.clone());
        let result = match validate_fixture(root, &schemas, &schema, &fixture) {
            Ok(()) => "PASS".to_string(),
            Err(err) => {
                errors.push(format!("{fixture} 未通过 {schema}：{err}"));
                format!("FAIL：{err}")
            }
        };
        schema_rows.push(SchemaRow {
            fixture,
            schema,
            role,
            result,
        });
    }

    let missing_schemas: Vec<&String> = schemas
        .keys()
        .filter(|name| !covered_schemas.contains(*name))
        .collect();
    for name in missing_schemas {
        errors.push(format!("Schema 没有对应夹具覆盖：{name}"));
    }

    let mut st_summary: Option<StSummary> = None;
    let mut dot_summary: Option<DotSummary> = None;
    let mut compat_notes: Vec<CompatNote> = Vec::new();
    let mut compat_entry_count = 0usize;

    let import_entries = manifest
        .get("import_fixtures")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    for item in import_entries {
        let fixture = match field_str(&item, "fixture") {
            Ok(v) => v.to_string(),
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        let kind = match field_str(&item, "import_kind") {
            Ok(v) => v.to_string(),
            Err(err) => {
                errors.push(err);
                continue;
            }
        };
        let path = root.join(&fixture);
        match kind.as_str() {
            "st_card_v2" => {
                let target_schema = item
                    .get("target_schema")
                    .and_then(Json::as_str)
                    .unwrap_or("entity-card.v1.json")
                    .to_string();
                match read_json(&path).and_then(|raw| {
                    let (mapped, report) = import_st_card_v2(&raw)?;
                    let schema = schemas
                        .get(&target_schema)
                        .ok_or_else(|| format!("找不到 Schema：{target_schema}"))?;
                    validate_instance(schema, &mapped).map_err(|errs| errs.join("；"))?;
                    Ok((report, target_schema))
                }) {
                    Ok((report, target_schema)) => {
                        let unexplained = report
                            .warnings
                            .iter()
                            .filter(|w| w.code.trim().is_empty() || w.message.trim().is_empty())
                            .count();
                        if unexplained > 0 {
                            errors.push(format!("{fixture} 存在未解释 warning：{unexplained} 条"));
                        }
                        st_summary = Some(StSummary {
                            report,
                            target_schema,
                            unexplained_warnings: unexplained,
                        });
                    }
                    Err(err) => errors.push(format!("{fixture} 导入失败：{err}")),
                }
            }
            "dot" => match fs::read_to_string(&path)
                .map_err(|err| format!("读取 {} 失败：{err}", path.display()))
                .and_then(|text| preview_dot(&text))
            {
                Ok(preview) => {
                    let unexplained = preview
                        .warnings
                        .iter()
                        .filter(|w| w.code.trim().is_empty() || w.message.trim().is_empty())
                        .count();
                    if unexplained > 0 {
                        errors.push(format!(
                            "{fixture} 存在未解释 DOT warning：{unexplained} 条"
                        ));
                    }
                    dot_summary = Some(DotSummary {
                        preview,
                        unexplained_warnings: unexplained,
                    });
                }
                Err(err) => errors.push(format!("{fixture} DOT 预览失败：{err}")),
            },
            "compat_lorebook" => match read_json(&path) {
                Ok(raw) => {
                    let notes = compat_mapping_report(&raw);
                    compat_entry_count = raw
                        .get("entries")
                        .and_then(Json::as_array)
                        .map_or(0, Vec::len);
                    for required in ["recursion", "timed", "inclusion_group", "probability"] {
                        if !notes
                            .iter()
                            .any(|note| !note.ignored && note.field == required)
                        {
                            errors.push(format!("{fixture} 缺少兼容字段映射报告：{required}"));
                        }
                    }
                    if !notes.iter().any(|note| note.ignored) {
                        errors.push(format!("{fixture} 缺少忽略项报告"));
                    }
                    for note in &notes {
                        if note.ignored && note.reason.trim().is_empty() {
                            errors.push(format!("{fixture} 的忽略项 {} 没有解释", note.field));
                        }
                        if !note.ignored && note.reason.trim().is_empty() {
                            errors.push(format!("{fixture} 的映射项 {} 没有解释", note.field));
                        }
                    }
                    compat_notes = notes;
                }
                Err(err) => errors.push(format!("{fixture} 读取失败：{err}")),
            },
            other => errors.push(format!("{fixture} 的 import_kind 未知：{other}")),
        }
    }

    let total_unexplained = st_summary.as_ref().map_or(0, |s| s.unexplained_warnings)
        + dot_summary.as_ref().map_or(0, |d| d.unexplained_warnings);

    for row in &schema_rows {
        let status = if row.result == "PASS" { " OK " } else { "FAIL" };
        println!(
            "[{status}] {} -> {}（{}）",
            row.fixture, row.schema, row.role
        );
    }

    if let Some(report_path) = report_path {
        let report = render_report(
            &schema_rows,
            st_summary.as_ref(),
            dot_summary.as_ref(),
            &compat_notes,
            compat_entry_count,
            total_unexplained,
        );
        if let Some(parent) = report_path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                errors.push(format!("创建报告目录失败：{err}"));
            }
        }
        if let Err(err) = fs::write(report_path, report) {
            errors.push(format!("写报告 {} 失败：{err}", report_path.display()));
        }
    }

    if errors.is_empty() {
        println!(
            "结论：PASS（{} 个 Schema 夹具、{} 个导入夹具，未解释 warning={total_unexplained}）",
            schema_rows.len(),
            usize::from(st_summary.is_some())
                + usize::from(dot_summary.is_some())
                + usize::from(!compat_notes.is_empty())
        );
        Ok(())
    } else {
        println!("结论：FAIL（{} 项）", errors.len());
        for err in &errors {
            eprintln!("  - {err}");
        }
        Err(errors)
    }
}

fn render_report(
    rows: &[SchemaRow],
    st: Option<&StSummary>,
    dot: Option<&DotSummary>,
    compat: &[CompatNote],
    compat_entry_count: usize,
    total_unexplained: usize,
) -> String {
    let mut out = String::new();
    out.push_str("# 微澜 M0 夹具导入报告\n\n");
    out.push_str(
        "> 由 `weilan-cli validate-fixtures --report spec/reports/m0-import-report.md` 生成。\n",
    );
    out.push_str("> 每条 warning 必须带稳定 `code` 与解释；未解释 warning 计数应为 0。\n\n");
    out.push_str(&format!("**未解释 warning 计数：{total_unexplained}**\n\n"));

    out.push_str("## 1. Schema 校验\n\n");
    out.push_str("| 夹具 | Schema | 角色 | 结果 |\n| --- | --- | --- | --- |\n");
    for row in rows {
        out.push_str(&format!(
            "| `{}` | `{}` | {} | {} |\n",
            row.fixture.trim_start_matches("spec/fixtures/"),
            row.schema,
            md_escape(&row.role),
            md_escape(&row.result)
        ));
    }
    out.push_str(&format!("\n共 {} 项，全部通过。\n\n", rows.len()));

    out.push_str("## 2. 导入映射与忽略项\n\n");
    if let Some(st) = st {
        out.push_str("### 2.1 SillyTavern V2 角色卡\n\n");
        out.push_str(&format!("- card_id：`{}`\n", st.report.card_id));
        out.push_str(&format!("- kind：`{}`\n", st.report.kind));
        out.push_str(&format!(
            "- 归一化后校验 Schema：`{}`（PASS）\n",
            st.target_schema
        ));
        out.push_str(&format!(
            "- 已映射字段：{}\n",
            st.report
                .mapped_fields
                .iter()
                .map(|field| format!("`{field}`"))
                .collect::<Vec<_>>()
                .join("、")
        ));
        out.push_str(&format!(
            "- 忽略字段：{}\n",
            if st.report.ignored_fields.is_empty() {
                "无".to_string()
            } else {
                st.report
                    .ignored_fields
                    .iter()
                    .map(|field| format!("`{field}`"))
                    .collect::<Vec<_>>()
                    .join("、")
            }
        ));
        out.push_str(&format!(
            "- 提取实体：{}；世界书条目：{}；需要确认：{}\n\n",
            st.report.extracted_entities, st.report.lore_count, st.report.requires_confirm
        ));
        out.push_str("| warning code | 字段 | 是否忽略 | 解释 |\n| --- | --- | --- | --- |\n");
        for warning in &st.report.warnings {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} |\n",
                warning.code,
                warning.field,
                if warning.ignored { "是" } else { "否" },
                md_escape(&warning.message)
            ));
        }
        out.push('\n');
    }

    if let Some(dot) = dot {
        out.push_str("### 2.2 DOT 关系图预览\n\n");
        out.push_str(&format!(
            "- 节点（{}）：{}\n",
            dot.preview.nodes.len(),
            dot.preview
                .nodes
                .iter()
                .map(|node| format!("`{node}`"))
                .collect::<Vec<_>>()
                .join("、")
        ));
        out.push_str(&format!("- 边（{}）：\n", dot.preview.edges.len()));
        for edge in &dot.preview.edges {
            let label = edge.label.as_deref().unwrap_or("");
            if label.is_empty() {
                out.push_str(&format!("  - `{}` → `{}`\n", edge.from, edge.to));
            } else {
                out.push_str(&format!(
                    "  - `{}` → `{}`（{}）\n",
                    edge.from, edge.to, label
                ));
            }
        }
        out.push_str(&format!(
            "- 未解释 warning：{}\n\n",
            dot.unexplained_warnings
        ));
    }

    out.push_str(&format!(
        "### 2.3 兼容世界书高级语义（{} 个条目）\n\n",
        compat_entry_count
    ));
    out.push_str("| entry_id | 字段 | 映射去向 | 忽略 | 说明 |\n| --- | --- | --- | --- | --- |\n");
    for note in compat {
        out.push_str(&format!(
            "| `{}` | `{}` | {} | {} | {} |\n",
            note.entry_id,
            note.field,
            note.mapped_to
                .as_deref()
                .map(|to| format!("`{to}`"))
                .unwrap_or_else(|| "—".to_string()),
            if note.ignored { "是" } else { "否" },
            md_escape(&note.reason)
        ));
    }
    out.push_str("\n> 说明：被忽略字段在导入报告中有明确原因；不执行任何脚本/变量宏。\n");
    out
}

fn usage() -> &'static str {
    "用法：\n  weilan-cli validate-fixtures [--report <path>]\n  weilan-cli import-card --store <dir> --file <path> [--report <path>]\n  weilan-cli import-lorebook --store <dir> --file <path> [--card-id <id>]\n  weilan-cli list-cards --store <dir>\n  weilan-cli remove-card --store <dir> --card-id <id>\n  weilan-cli replay-hash --store <dir> --save-id <id> [--seed <seed>] [--steps <n>]\n  weilan-cli sqlite-version
  weilan-cli sim-smoke [--fixture-dir <dir>] [--ticks <n>] [--seed <seed>] [--no-player-action]"
}

/// 解析 `--flag value` 形式的参数（值缺失或未知参数视为用法错误）。
fn parse_flags(args: &[String], allowed: &[&str]) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let name = arg.as_str();
        if !allowed.contains(&name) {
            return Err(format!("未知参数：{name}"));
        }
        let value = iter.next().ok_or_else(|| format!("{name} 需要一个值"))?;
        out.insert(name.to_string(), value.clone());
    }
    Ok(out)
}

fn required<'a>(flags: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str, String> {
    flags
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| format!("缺少必需参数 {key}"))
}

fn card_error_code(err: &CardError) -> &'static str {
    match err {
        CardError::Validation(_) => "VALIDATION",
        CardError::UnsupportedFormat { .. } => "UNSUPPORTED_FORMAT",
        CardError::Conflict(_) => "CONFLICT",
        CardError::Io(_) => "IO",
    }
}

fn report_card_error(err: &CardError) -> i32 {
    eprintln!("错误[{}]：{err}", card_error_code(err));
    1
}

fn report_store_error(err: &StoreError) -> i32 {
    eprintln!("错误[{}]：{}（{}）", err.code(), err, err.detail());
    1
}

/// 把导入报告里的 warning/跳过项等整理为稳定 JSON，供无头验收读取。
fn import_report_json(report: &ImportReport) -> Json {
    let mut obj = BTreeMap::new();
    obj.insert(
        "unexplained_warnings".to_string(),
        Json::from_u64(report.unexplained_warnings() as u64),
    );
    obj.insert("report".to_string(), report.to_json());
    Json::Object(obj)
}

fn cmd_import_card(args: &[String]) -> i32 {
    let flags = match parse_flags(args, &["--store", "--file", "--report"]) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let (store_dir, file, report_path) = match (
        required(&flags, "--store"),
        required(&flags, "--file"),
        flags.get("--report"),
    ) {
        (Ok(store), Ok(file), report) => (store, file, report),
        (Err(err), _, _) | (_, Err(err), _) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let package = match import_package_from_path(Path::new(file)) {
        Ok(package) => package,
        Err(err) => return report_card_error(&err),
    };
    let store = match Store::open(Path::new(store_dir)) {
        Ok(store) => store,
        Err(err) => return report_store_error(&err),
    };
    let outcome = match store.import_card(&package) {
        Ok(outcome) => outcome,
        Err(err) => return report_store_error(&err),
    };
    let unexplained = package.report.unexplained_warnings();
    let mut summary = match outcome.to_json() {
        Json::Object(map) => map,
        other => {
            eprintln!("内部错误：导入结果不是对象：{other}");
            return 1;
        }
    };
    summary.insert(
        "format_version".to_string(),
        Json::from(package.format_version.clone()),
    );
    summary.insert("source".to_string(), Json::from(package.source.clone()));
    summary.insert(
        "source_block".to_string(),
        package.source_block.clone().map_or(Json::Null, Json::from),
    );
    summary.insert(
        "unexplained_warnings".to_string(),
        Json::from_u64(unexplained as u64),
    );
    summary.insert("report".to_string(), package.report.to_json());
    if let Some(report_path) = report_path {
        let path = Path::new(report_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(err) = fs::create_dir_all(parent) {
                    eprintln!("创建报告目录失败：{err}");
                    return 1;
                }
            }
        }
        let json = import_report_json(&package.report).to_json_string();
        if let Err(err) = fs::write(path, json) {
            eprintln!("写报告 {} 失败：{err}", path.display());
            return 1;
        }
    }
    println!("{}", Json::Object(summary).to_json_string());
    if unexplained > 0 {
        eprintln!("存在未解释 warning：{unexplained} 条");
        return 1;
    }
    0
}

fn cmd_import_lorebook(args: &[String]) -> i32 {
    let flags = match parse_flags(args, &["--store", "--file", "--card-id"]) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let (store_dir, file) = match (required(&flags, "--store"), required(&flags, "--file")) {
        (Ok(store), Ok(file)) => (store, file),
        (Err(err), _) | (_, Err(err)) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let card_id = flags.get("--card-id").map(String::as_str);
    let package = match import_lorebook_from_path(Path::new(file)) {
        Ok(package) => package,
        Err(err) => return report_card_error(&err),
    };
    let store = match Store::open(Path::new(store_dir)) {
        Ok(store) => store,
        Err(err) => return report_store_error(&err),
    };
    let outcome = match store.import_lorebook(card_id, &package) {
        Ok(outcome) => outcome,
        Err(err) => return report_store_error(&err),
    };
    let unexplained = package.report.unexplained_warnings();
    let mut summary = match outcome.to_json() {
        Json::Object(map) => map,
        other => {
            eprintln!("内部错误：导入结果不是对象：{other}");
            return 1;
        }
    };
    summary.insert(
        "unexplained_warnings".to_string(),
        Json::from_u64(unexplained as u64),
    );
    summary.insert("report".to_string(), package.report.to_json());
    println!("{}", Json::Object(summary).to_json_string());
    if unexplained > 0 {
        eprintln!("存在未解释 warning：{unexplained} 条");
        return 1;
    }
    0
}

fn cmd_list_cards(args: &[String]) -> i32 {
    let flags = match parse_flags(args, &["--store"]) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let store_dir = match required(&flags, "--store") {
        Ok(store) => store,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let store = match Store::open(Path::new(store_dir)) {
        Ok(store) => store,
        Err(err) => return report_store_error(&err),
    };
    let cards = match store.list_cards() {
        Ok(cards) => cards,
        Err(err) => return report_store_error(&err),
    };
    let current_world = match store.current_world() {
        Ok(world) => world.map_or(Json::Null, Json::from),
        Err(err) => return report_store_error(&err),
    };
    let json = Json::object(vec![
        ("count", Json::from_u64(cards.len() as u64)),
        ("current_world", current_world),
        (
            "cards",
            Json::Array(cards.iter().map(|card| card.to_json()).collect()),
        ),
    ]);
    println!("{}", json.to_json_string());
    0
}

fn cmd_remove_card(args: &[String]) -> i32 {
    let flags = match parse_flags(args, &["--store", "--card-id"]) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let (store_dir, card_id) = match (required(&flags, "--store"), required(&flags, "--card-id")) {
        (Ok(store), Ok(card_id)) => (store, card_id),
        (Err(err), _) | (_, Err(err)) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let store = match Store::open(Path::new(store_dir)) {
        Ok(store) => store,
        Err(err) => return report_store_error(&err),
    };
    let report = match store.remove_card(card_id) {
        Ok(report) => report,
        Err(err) => return report_store_error(&err),
    };
    let stats_after = match store.card_stats(card_id) {
        Ok(stats) => stats,
        Err(err) => return report_store_error(&err),
    };
    let mut obj = match report.to_json() {
        Json::Object(map) => map,
        other => {
            eprintln!("内部错误：清理报告不是对象：{other}");
            return 1;
        }
    };
    obj.insert("stats_after".to_string(), stats_after.to_json());
    obj.insert(
        "clean_after".to_string(),
        Json::from(stats_after.is_clean()),
    );
    println!("{}", Json::Object(obj).to_json_string());
    0
}

fn cmd_replay_hash(args: &[String]) -> i32 {
    let flags = match parse_flags(args, &["--store", "--save-id", "--seed", "--steps"]) {
        Ok(flags) => flags,
        Err(err) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let (store_dir, save_id) = match (required(&flags, "--store"), required(&flags, "--save-id")) {
        (Ok(store), Ok(save_id)) => (store, save_id),
        (Err(err), _) | (_, Err(err)) => {
            eprintln!("{err}");
            return 2;
        }
    };
    let steps: u32 = match flags.get("--steps") {
        None => 2,
        Some(raw) => match raw.parse::<u32>() {
            Ok(value) if value <= 1000 => value,
            _ => {
                eprintln!("--steps 需要 0..=1000 的整数");
                return 2;
            }
        },
    };
    let store = match Store::open(Path::new(store_dir)) {
        Ok(store) => store,
        Err(err) => return report_store_error(&err),
    };
    let save = match store.open_save(save_id) {
        Ok(save) => save,
        Err(err) => return report_store_error(&err),
    };
    let record = match save.load_state() {
        Ok(Some(record)) => record,
        Ok(None) => {
            eprintln!("错误[NOT_FOUND]：存档 {save_id} 中没有世界状态");
            return 1;
        }
        Err(err) => return report_store_error(&err),
    };
    let seed = match flags.get("--seed") {
        Some(seed) => seed.clone(),
        None => record.state.seed.clone(),
    };
    let inputs: Vec<String> = (1..=steps).map(|i| format!("replay-step-{i}")).collect();
    let input_refs: Vec<&str> = inputs.iter().map(String::as_str).collect();
    let replay_hash = WorldEngine::replay_hash(&seed, &record.world_id, &input_refs);
    let json = Json::object(vec![
        ("save_id", Json::from(save_id.to_string())),
        ("world_id", Json::from(record.world_id.clone())),
        ("seed", Json::from(seed.clone())),
        ("stored_seed", Json::from(record.state.seed.clone())),
        ("steps", Json::from_u64(u64::from(steps))),
        ("replay_hash", Json::from(replay_hash)),
        ("stored_rev", Json::from_u64(record.rev)),
        ("stored_content_hash", Json::from(record.content_hash)),
    ]);
    println!("{}", json.to_json_string());
    0
}

fn cmd_sqlite_version(_args: &[String]) -> i32 {
    match sqlite_runtime_info() {
        Ok(info) => {
            let json = Json::object(vec![
                ("version", Json::from(info.version)),
                ("loaded_from", Json::from(info.loaded_from)),
            ]);
            println!("{}", json.to_json_string());
            0
        }
        Err(err) => report_store_error(&err),
    }
}

/// 无头世界推演冒烟：固定夹具跑 N tick，输出稳定读数（不调用 LLM、不联网、不伪造回复）。
fn cmd_sim_smoke(args: &[String]) -> i32 {
    use std::collections::BTreeMap as Map;
    use world_core::WorldState;
    use world_rules::npc::{NpcAutonomyContext, register_lore_npcs};
    use world_rules::perception::{PerceptionFilter, build_player_view};
    use world_rules::system::SystemEntity;
    use world_sim::{SimConfig, SimState, SimTickInput, sim_tick};
    let mut fixture_dir: Option<PathBuf> = None;
    let mut ticks: u64 = 10;
    let mut seed_override: Option<String> = None;
    let mut no_player_action = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--fixture-dir" => match iter.next() {
                Some(v) => fixture_dir = Some(PathBuf::from(v)),
                None => {
                    eprintln!("--fixture-dir 需要一个路径");
                    return 2;
                }
            },
            "--ticks" => match iter.next().and_then(|v| v.parse::<u64>().ok()) {
                Some(n) if (1..=10_000).contains(&n) => ticks = n,
                _ => {
                    eprintln!("--ticks 需要 1..=10000 的整数");
                    return 2;
                }
            },
            "--seed" => match iter.next() {
                Some(v) => seed_override = Some(v.to_string()),
                None => {
                    eprintln!("--seed 需要一个值");
                    return 2;
                }
            },
            "--no-player-action" => no_player_action = true,
            other => {
                eprintln!("未知参数：{other}");
                return 2;
            }
        }
    }
    let root = repo_root();
    let dir = fixture_dir.unwrap_or_else(|| root.join("spec/fixtures/sim"));
    let dir = if dir.is_absolute() {
        dir
    } else {
        root.join(dir)
    };

    let world_json = match read_json(&dir.join("world.json")) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("读取 world.json 失败：{err}");
            return 1;
        }
    };
    let mut world = match WorldState::from_json(&world_json) {
        Ok(w) => w,
        Err(err) => {
            eprintln!("world.json 非法：{err}");
            return 1;
        }
    };
    if let Some(seed) = &seed_override {
        world.seed = seed.clone();
    }
    let npcs_json = match read_json(&dir.join("npcs.json")) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("读取 npcs.json 失败：{err}");
            return 1;
        }
    };
    let lorebook = match world_lore::parse_lorebook(&npcs_json) {
        Ok(book) => book,
        Err(errors) => {
            eprintln!("npcs.json 非法：{}", errors.join("; "));
            return 1;
        }
    };
    let cfg = SimConfig::default();
    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    let import = match register_lore_npcs(
        "card:sim-fixture",
        &lorebook.lore_id,
        &lorebook.entries,
        &mut world,
        &mut sim.registry,
    ) {
        Ok(outcome) => outcome,
        Err(err) => {
            eprintln!("NPC 导入失败：{err}");
            return 1;
        }
    };
    if let Ok(sys_json) = read_json(&dir.join("system-entity.json")) {
        match SystemEntity::from_json(&sys_json) {
            Ok(entity) => sim.register_system_entity(entity),
            Err(err) => {
                eprintln!("system-entity.json 非法：{err}");
                return 1;
            }
        }
    }
    if let Ok(rel_json) = read_json(&dir.join("relationships.json")) {
        if let Some(Json::Array(items)) = rel_json.get("relationships") {
            for item in items {
                if let Some(obj) = item.as_object() {
                    let from = obj.get("from").and_then(Json::as_str).unwrap_or("player");
                    let Some(to) = obj.get("to").and_then(Json::as_str) else {
                        continue;
                    };
                    let key = format!("{from}->{to}");
                    let mut track = BTreeMap::new();
                    track.insert(
                        "stage".to_string(),
                        item.get("stage").cloned().unwrap_or(Json::from(0u64)),
                    );
                    track.insert(
                        "trigger_cards".to_string(),
                        item.get("trigger_cards")
                            .cloned()
                            .unwrap_or(Json::Array(vec![])),
                    );
                    track.insert(
                        "history".to_string(),
                        item.get("history").cloned().unwrap_or(Json::Array(vec![])),
                    );
                    world.relationships.insert(key, Json::Object(track));
                }
            }
        }
    }

    let mut all_system_events: Vec<Json> = Vec::new();
    let mut all_new_events: Vec<Json> = Vec::new();
    let mut last_outcome = None;
    for index in 1..=ticks {
        let mut input = SimTickInput::idle();
        if !no_player_action {
            if index == 1 {
                input.player_action = Some("help_unload".to_string());
            } else if index == 2 {
                input.player_action = Some("steal_goods".to_string());
            }
        }
        match sim_tick(&mut world, &mut sim, &cfg, &input) {
            Ok(outcome) => {
                all_system_events.extend(outcome.system_events.clone());
                all_new_events.extend(outcome.new_events.clone());
                last_outcome = Some(outcome);
            }
            Err(err) => {
                eprintln!("sim_tick 失败：{err}");
                return 1;
            }
        }
    }
    let Some(last) = last_outcome else {
        eprintln!("未执行任何 tick");
        return 1;
    };

    let player_location = sim.player_location.clone();
    let filter = PerceptionFilter {
        player_id: "player".to_string(),
        location: player_location.clone(),
        ..PerceptionFilter::default()
    };
    let view = build_player_view(&world, &all_system_events, &filter);
    let visible_events = view.visible_event_count();

    let mut out = Map::new();
    out.insert("command".to_string(), Json::from("sim-smoke".to_string()));
    out.insert("seed".to_string(), Json::from(world.seed.clone()));
    out.insert("ticks".to_string(), Json::from_u64(ticks));
    out.insert("tick".to_string(), Json::from_u64(last.tick));
    out.insert(
        "clock_minutes".to_string(),
        Json::from_u64(last.clock_minutes),
    );
    out.insert("time_text".to_string(), Json::from(last.time_text.clone()));
    out.insert(
        "state_hash".to_string(),
        Json::from(last.state_hash.clone()),
    );
    out.insert(
        "npc_count".to_string(),
        Json::from_u64(sim.registry.len() as u64),
    );
    out.insert(
        "npc_imported".to_string(),
        Json::from_u64(import.registered_entity_ids.len() as u64),
    );
    out.insert(
        "event_count".to_string(),
        Json::from_u64(world.events.len() as u64),
    );
    out.insert(
        "tick_event_count".to_string(),
        Json::from_u64(all_new_events.len() as u64),
    );
    out.insert(
        "system_event_count".to_string(),
        Json::from_u64(all_system_events.len() as u64),
    );
    out.insert(
        "player_visible_events".to_string(),
        Json::from_u64(visible_events as u64),
    );
    out.insert(
        "focus_nodes".to_string(),
        Json::Array(last.focus_nodes.iter().cloned().map(Json::from).collect()),
    );
    out.insert(
        "spiked_nodes".to_string(),
        Json::Array(last.spiked_nodes.iter().cloned().map(Json::from).collect()),
    );
    out.insert(
        "ranking".to_string(),
        Json::Array(last.ranking.iter().map(|r| r.to_json()).collect()),
    );
    out.insert("stats".to_string(), last.stats.to_json());
    out.insert(
        "player_location".to_string(),
        player_location.map(Json::from).unwrap_or(Json::Null),
    );
    // 核心角色小核心数量与 readout 摘要（只给粗粒度标签与 5 标量，不含 256 维原始状态）。
    out.insert(
        "core_count".to_string(),
        Json::from_u64(sim.core_neurons.len() as u64),
    );
    let mut core_summary = Map::new();
    for (entity_id, readout) in &sim.core_readouts {
        let core = sim
            .core_neurons
            .values()
            .find(|c| &c.entity_id == entity_id);
        let mut item = Map::new();
        if let Some(core) = core {
            item.insert("tier".to_string(), Json::from(core.tier.as_str()));
            item.insert("size".to_string(), Json::from_u64(core.size as u64));
        }
        item.insert(
            "summary_label".to_string(),
            Json::from(readout.summary_label()),
        );
        item.insert("readout".to_string(), readout.to_json());
        core_summary.insert(entity_id.clone(), Json::Object(item));
    }
    out.insert("core_readouts".to_string(), Json::Object(core_summary));
    // 让未使用导入保持可读（供后续扩展）。
    let _ = NpcAutonomyContext {
        seed: String::new(),
        world_id: String::new(),
        tick: 0,
        clock_minutes: 0,
        player_location: None,
    };
    println!("{}", Json::Object(out).to_json_string());
    0
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("validate-fixtures") => {
            let mut report: Option<PathBuf> = None;
            let mut iter = args.iter().skip(1);
            let mut parse_error = false;
            while let Some(arg) = iter.next() {
                if arg == "--report" {
                    match iter.next() {
                        Some(path) => report = Some(PathBuf::from(path)),
                        None => {
                            eprintln!("--report 需要一个路径");
                            parse_error = true;
                        }
                    }
                } else {
                    eprintln!("未知参数：{arg}");
                    parse_error = true;
                }
            }
            if parse_error {
                2
            } else {
                let root = repo_root();
                let report = report.map(|path| {
                    if path.is_absolute() {
                        path
                    } else {
                        root.join(path)
                    }
                });
                match validate_fixtures(&root, report.as_deref()) {
                    Ok(()) => 0,
                    Err(_) => 1,
                }
            }
        }
        Some("import-card") => cmd_import_card(&args[1..]),
        Some("import-lorebook") => cmd_import_lorebook(&args[1..]),
        Some("list-cards") => cmd_list_cards(&args[1..]),
        Some("remove-card") => cmd_remove_card(&args[1..]),
        Some("replay-hash") => cmd_replay_hash(&args[1..]),
        Some("sim-smoke") => cmd_sim_smoke(&args[1..]),
        Some("sqlite-version") => cmd_sqlite_version(&args[1..]),
        Some(cmd)
            if matches!(
                cmd,
                "m7-params"
                    | "bench-lore"
                    | "bench-sim"
                    | "bench-store"
                    | "bench-recall"
                    | "bench-scale"
                    | "llm-drill"
                    | "headless-century"
                    | "bench-neuron"
                    | "bench-body"
            ) =>
        {
            m7_bench::dispatch(cmd, &args[1..]).unwrap_or(2)
        }
        _ => {
            eprintln!("{}", usage());
            2
        }
    };
    process::exit(code);
}

//! 微澜无头 CLI（M0 规格冻结骨架，全自研零第三方依赖）。
//!
//! 当前命令：`weilan-cli validate-fixtures [--report <path>]`
//! 校验全部 Schema 夹具，执行 M0 导入夹具并生成映射/忽略项报告。
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use world_card::{DotPreview, ImportReport, import_st_card_v2, preview_dot};
use world_core::Json;
use world_core::json;
use world_core::validate_instance;
use world_lore::{CompatNote, compat_mapping_report};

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
        _ => {
            eprintln!("用法：weilan-cli validate-fixtures [--report <path>]");
            2
        }
    };
    process::exit(code);
}

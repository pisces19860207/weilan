//! 微澜卡片导入与格式归一化（M0 规格冻结骨架，全自研零第三方依赖）。
//!
//! M0 只实现 V2 JSON 角色卡的最小映射与 DOT 预览；PNG 内嵌、V3 资源与完整
//! 导入报告在 M1 落地。
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use world_core::Json;

/// 导入过程中产生的 warning；每条必须有稳定 code 与人类可读解释。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportWarning {
    pub code: String,
    pub field: String,
    pub message: String,
    pub ignored: bool,
}

/// 一次导入的报告（M0 最小合同）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub card_id: String,
    pub kind: String,
    pub warnings: Vec<ImportWarning>,
    pub extracted_entities: u32,
    pub lore_count: u32,
    pub requires_confirm: bool,
    pub mapped_fields: Vec<String>,
    pub ignored_fields: Vec<String>,
}

/// DOT 图中的一条边。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
}

/// DOT 预览结果；提交前不写入存档。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DotPreview {
    pub preview_id: String,
    pub nodes: Vec<String>,
    pub edges: Vec<DotEdge>,
    pub warnings: Vec<ImportWarning>,
}

/// 把 SillyTavern V2 JSON 角色卡归一化为 `EntityCard` JSON。
///
/// 只映射设计稿 11.47 列出的静态字段；扩展脚本/未知 extension 剥离并写入报告。
pub fn import_st_card_v2(value: &Json) -> Result<(Json, ImportReport), String> {
    if value.get("spec").and_then(Json::as_str) != Some("chara_card_v2") {
        return Err("不是 chara_card_v2 角色卡".to_string());
    }
    let data = value
        .get("data")
        .and_then(Json::as_object)
        .ok_or_else(|| "V2 卡缺少 data 对象".to_string())?;

    let name = data
        .get("name")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "V2 卡缺少 data.name".to_string())?
        .to_string();

    let mut mapped_fields = Vec::new();
    let mut warnings = Vec::new();
    let mut ignored_fields = Vec::new();

    for field in [
        "name",
        "description",
        "personality",
        "scenario",
        "first_mes",
        "mes_example",
        "alternate_greetings",
        "system_prompt",
        "post_history_instructions",
        "tags",
        "creator",
        "character_version",
    ] {
        if data.contains_key(field) {
            mapped_fields.push(format!("data.{field}"));
        }
    }

    let mut static_layer = BTreeMap::new();
    for field in [
        "first_mes",
        "mes_example",
        "alternate_greetings",
        "system_prompt",
        "post_history_instructions",
        "creator",
        "character_version",
    ] {
        if let Some(v) = data.get(field) {
            static_layer.insert(field.to_string(), v.clone());
        }
    }

    let age = match data.get("age") {
        Some(v) if v.is_integer() && v.as_i64().is_some_and(|age| age >= 0) => {
            Json::from(v.as_i64().unwrap_or_default())
        }
        _ => {
            warnings.push(ImportWarning {
                code: "AGE_MISSING_AS_NULL".to_string(),
                field: "identity.age".to_string(),
                message: "V2 卡未提供整数年龄，按设计最小必填规则留空（null）".to_string(),
                ignored: false,
            });
            Json::Null
        }
    };

    let mut extension_keys = BTreeSet::new();
    if let Some(extensions) = data.get("extensions").and_then(Json::as_object) {
        extension_keys.extend(extensions.keys().cloned());
    }
    for key in extension_keys {
        let field = format!("data.extensions.{key}");
        ignored_fields.push(field.clone());
        warnings.push(ImportWarning {
            code: "IGNORED_RUNTIME_EXTENSION".to_string(),
            field,
            message: "v1 不运行第三方扩展/脚本，字段已剥离并记录".to_string(),
            ignored: true,
        });
    }

    let lore_count = data
        .get("character_book")
        .and_then(|book| book.get("entries"))
        .and_then(Json::as_array)
        .map_or(0, |entries| entries.len() as u32);

    let identity = Json::object(vec![("name", Json::from(name.clone())), ("age", age)]);
    let psychology = Json::object(vec![
        (
            "description",
            data.get("description")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "personality",
            data.get("personality")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
        (
            "scenario",
            data.get("scenario")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        ),
    ]);
    let source = Json::object(vec![
        ("format", Json::from("chara_card_v2")),
        (
            "spec_version",
            value.get("spec_version").cloned().unwrap_or(Json::Null),
        ),
    ]);
    let mapped = Json::object(vec![
        ("schema_version", Json::from(1u32)),
        ("role_type", Json::from("character")),
        ("identity", identity),
        ("psychology", psychology),
        ("static_layer", Json::Object(static_layer)),
        (
            "tags",
            data.get("tags")
                .cloned()
                .unwrap_or_else(|| Json::Array(Vec::new())),
        ),
        ("source", source),
    ]);

    let report = ImportReport {
        card_id: format!("card:st-v2:{name}"),
        kind: "character_card_v2".to_string(),
        warnings,
        extracted_entities: 1,
        lore_count,
        requires_confirm: false,
        mapped_fields,
        ignored_fields,
    };
    Ok((mapped, report))
}

/// 极简 DOT 预览：抽取节点与边，不提交到存档。
pub fn preview_dot(dot_text: &str) -> Result<DotPreview, String> {
    if !dot_text.contains("digraph") && !dot_text.contains("graph") {
        return Err("不是 DOT 图（缺少 digraph/graph）".to_string());
    }
    let mut nodes = BTreeSet::new();
    let mut edges = Vec::new();

    for raw in dot_text.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        let line = line.trim_end_matches(';').trim();
        if line.is_empty()
            || line.starts_with("digraph")
            || line.starts_with("graph")
            || line.starts_with("rankdir")
            || line == "{"
            || line == "}"
        {
            continue;
        }
        if let Some((left, right)) = line.split_once("->") {
            let from = dot_node_id(left);
            let to = dot_node_id(right);
            if from.is_empty() || to.is_empty() {
                return Err(format!("无法解析 DOT 边：{line}"));
            }
            let label = extract_label(right);
            nodes.insert(from.clone());
            nodes.insert(to.clone());
            edges.push(DotEdge { from, to, label });
        } else if let Some(id) = line.split('[').next().map(str::trim) {
            let id = id.trim_matches('"');
            if !id.is_empty() && !id.contains('=') {
                nodes.insert(id.to_string());
            }
        }
    }

    if nodes.is_empty() {
        return Err("DOT 图中没有节点".to_string());
    }

    Ok(DotPreview {
        preview_id: "dot-preview-v1".to_string(),
        nodes: nodes.into_iter().collect(),
        edges,
        warnings: Vec::new(),
    })
}

fn dot_node_id(part: &str) -> String {
    part.split('[')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('"')
        .to_string()
}

fn extract_label(part: &str) -> Option<String> {
    let marker = "label=\"";
    let start = part.find(marker)? + marker.len();
    let rest = &part[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::json::parse_str;

    #[test]
    fn imports_st_v2_fixture_with_explained_warnings() {
        let raw = parse_str(include_str!(
            "../../../../spec/fixtures/import/st-card-v2.json"
        ))
        .expect("fixture JSON");
        let (mapped, report) = import_st_card_v2(&raw).expect("V2 导入应成功");
        assert_eq!(
            mapped.get("role_type").and_then(Json::as_str),
            Some("character")
        );
        assert_eq!(
            mapped
                .get("identity")
                .and_then(|identity| identity.get("name"))
                .and_then(Json::as_str),
            Some("沈砚")
        );
        assert!(
            mapped
                .get("identity")
                .and_then(|identity| identity.get("age"))
                .is_some_and(Json::is_null)
        );
        assert_eq!(mapped.get("schema_version").and_then(Json::as_u64), Some(1));
        assert!(!report.mapped_fields.is_empty());
        assert_eq!(report.ignored_fields.len(), 2);
        assert!(!report.warnings.is_empty());
        for warning in &report.warnings {
            assert!(!warning.code.is_empty(), "warning 缺 code");
            assert!(!warning.message.is_empty(), "warning 缺解释");
            assert!(!warning.field.is_empty(), "warning 缺字段");
        }
    }

    #[test]
    fn previews_dot_fixture() {
        let preview = preview_dot(include_str!("../../../../spec/fixtures/import/sample.dot"))
            .expect("DOT 预览应成功");
        assert_eq!(preview.nodes, vec!["npc", "player"]);
        assert_eq!(preview.edges.len(), 2);
        assert_eq!(preview.edges[0].label.as_deref(), Some("信任"));
    }
}

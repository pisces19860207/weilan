// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的补丁事务（先提议后应用）与内容包 / 主题包本地校验。
//!
//! 本文件职责：JSON 补丁 op 应用（add / replace / remove）、逐路径 diff、pending patch 持久化与
//! `apply`（dry-run、备份、base_sha 冲突检测）、revision 递增，以及 pack/theme 的 Server 本地校验
//! （复用 world-card / world-lore / world-theme / 图校验）。
//! 口径：任何写入必须经 `preview_patch` 产候选与 diff，再凭 `patch_id` 应用；非法 patch 拒绝且不落库；
//! 校验只在本地完成，不提供裸 SQL、不触碰玩家存档。
//! 依赖边界：std + world-core + world-card + world-lore + world-theme + 本 crate graph/util/workspace。

use crate::McpError;
use crate::graph::{parse_dot, validate_graph};
use crate::util::{json_sha256, obj_insert, opt_bool, read_json_file, write_json_atomic};
use crate::workspace::Workspace;
use std::fs;
use std::path::PathBuf;
use world_core::{Json, sha256_hex};

#[derive(Debug, Clone, PartialEq)]
pub struct PendingPatch {
    pub patch_id: String,
    pub target_type: String,
    pub target_id: String,
    pub base_sha256: String,
    pub ops: Vec<Json>,
    pub summary: String,
    pub created_at: String,
}

impl PendingPatch {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("patch_id", Json::from(self.patch_id.clone())),
            ("target_type", Json::from(self.target_type.clone())),
            ("target_id", Json::from(self.target_id.clone())),
            ("base_sha256", Json::from(self.base_sha256.clone())),
            ("ops", Json::Array(self.ops.clone())),
            ("summary", Json::from(self.summary.clone())),
            ("created_at", Json::from(self.created_at.clone())),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self, McpError> {
        let patch_id = value
            .get("patch_id")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", "pending patch 缺少 patch_id"))?
            .to_string();
        let target_type = value
            .get("target_type")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", "pending patch 缺少 target_type"))?
            .to_string();
        let target_id = value
            .get("target_id")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", "pending patch 缺少 target_id"))?
            .to_string();
        let base_sha256 = value
            .get("base_sha256")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", "pending patch 缺少 base_sha256"))?
            .to_string();
        let ops = value
            .get("ops")
            .and_then(Json::as_array)
            .cloned()
            .ok_or_else(|| McpError::new("PATCH_INVALID", "pending patch 缺少 ops 数组"))?;
        Ok(Self {
            patch_id,
            target_type,
            target_id,
            base_sha256,
            ops,
            summary: value
                .get("summary")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            created_at: value
                .get("created_at")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
        })
    }
}

pub fn valid_patch_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("patch_") else {
        return false;
    };
    rest.len() == 16 && rest.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn valid_target_type(target_type: &str) -> bool {
    target_type == "pack" || target_type == "theme"
}

pub fn validate_pack(ws: &Workspace, pack_id: &str, pack: &Json) -> Result<Json, McpError> {
    let Some(obj) = pack.as_object() else {
        return Err(McpError::validation("pack 必须是 JSON 对象"));
    };
    let declared_id = obj
        .get("pack_id")
        .or_else(|| obj.get("card_id"))
        .and_then(Json::as_str)
        .ok_or_else(|| McpError::validation("pack 缺少 pack_id"))?;
    if declared_id != pack_id {
        return Err(McpError::validation(format!(
            "pack_id 不一致：目录/参数为 {pack_id}，文件内为 {declared_id}"
        )));
    }
    if let Some(version) = obj.get("version") {
        let ok = version.as_str().is_some() || version.as_u64().is_some();
        if !ok {
            return Err(McpError::validation("pack.version 必须是字符串或非负整数"));
        }
    }
    let mut warnings: Vec<String> = Vec::new();
    let card = obj
        .get("card")
        .ok_or_else(|| McpError::validation("pack 缺少 card 字段"))?;
    if !card.is_object() {
        return Err(McpError::validation("pack.card 必须是 JSON 对象"));
    }
    let card_bytes = card.to_json_string().into_bytes();
    let imported = world_card::import_package(&card_bytes).map_err(|err| {
        McpError::new(
            "CARD_INVALID",
            format!(
                "pack.card 未通过 world-card 导入校验（{}）：{err}",
                err.code()
            ),
        )
    })?;
    if imported.kind == "character_card" || imported.format_version == "v1" {
        return Err(McpError::validation("pack.card 属于 V1 旧格式，非一等支持"));
    }
    let empty_lore: Vec<Json> = Vec::new();
    let lorebooks: &Vec<Json> = match obj.get("lorebooks") {
        None | Some(Json::Null) => &empty_lore,
        Some(value) => value
            .as_array()
            .ok_or_else(|| McpError::validation("pack.lorebooks 必须是数组"))?,
    };
    for (index, book) in lorebooks.iter().enumerate() {
        match world_lore::parse_lorebook(book) {
            Ok(parsed) => {
                if parsed.entries.is_empty() {
                    warnings.push(format!("lorebooks[{index}] 没有条目"));
                }
            }
            Err(errors) => {
                return Err(McpError::validation(format!(
                    "pack.lorebooks[{index}] 未通过 world-lore 校验：{}",
                    errors.join("；")
                )));
            }
        }
    }
    if let Some(graph) = obj.get("graph") {
        if !graph.is_null() {
            validate_graph(graph)?;
        }
    }
    if let Some(dot) = obj.get("graph_dot") {
        if let Some(text) = dot.as_str() {
            if !text.trim().is_empty() {
                parse_dot(text)?;
            }
        } else if !dot.is_null() {
            return Err(McpError::validation("pack.graph_dot 必须是字符串"));
        }
    }
    if let Some(themes) = obj.get("themes") {
        let list = themes
            .as_array()
            .ok_or_else(|| McpError::validation("pack.themes 必须是数组"))?;
        for theme in list {
            let Some(theme_id) = theme.as_str() else {
                return Err(McpError::validation("pack.themes 元素必须是字符串"));
            };
            if !Workspace::valid_id(theme_id) {
                return Err(McpError::validation(format!("非法 theme_id：{theme_id}")));
            }
            if !ws.theme_exists(theme_id) {
                return Err(McpError::validation(format!(
                    "pack.themes 引用了不存在的主题包：{theme_id}"
                )));
            }
        }
    }
    if let Some(assets) = obj.get("assets") {
        if !assets.is_array() && !assets.is_null() {
            return Err(McpError::validation("pack.assets 必须是数组"));
        }
    }
    let report = imported.report.to_json();
    let report_warnings = report
        .get("warnings")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    for warning in &report_warnings {
        if let Some(code) = warning.get("code").and_then(Json::as_str) {
            warnings.push(format!("world-card warning: {code}"));
        }
    }
    Ok(Json::object(vec![
        ("ok", Json::from(true)),
        ("pack_id", Json::from(pack_id)),
        ("card_kind", Json::from(imported.kind)),
        ("format_version", Json::from(imported.format_version)),
        ("lorebook_count", Json::from(lorebooks.len() as u64)),
        (
            "warnings",
            Json::Array(warnings.into_iter().map(Json::from).collect()),
        ),
    ]))
}

pub fn validate_theme(ws: &Workspace, theme_id: &str, value: &Json) -> Result<Json, McpError> {
    let pack = world_theme::ThemePack::from_json(value)
        .map_err(|err| McpError::new(&err.code, format!("主题包格式无效：{}", err.message)))?;
    if pack.theme_id != theme_id {
        return Err(McpError::validation(format!(
            "theme_id 不一致：目录/参数为 {theme_id}，文件内为 {}",
            pack.theme_id
        )));
    }
    let validation = pack
        .validate()
        .map_err(|err| McpError::new(&err.code, format!("主题包校验失败：{}", err.message)))?;
    if let Some(parent) = &pack.extends {
        if parent == theme_id {
            return Err(McpError::new("THEME_CYCLE", "主题包不能 extends 自身"));
        }
        if !ws.theme_exists(parent) {
            return Err(McpError::new(
                "THEME_PARENT_MISSING",
                format!("extends 引用的父主题包不存在：{parent}"),
            ));
        }
        // 沿 extends 链检查环。
        let mut seen = vec![theme_id.to_string()];
        let mut cursor = parent.clone();
        let mut guard = 0;
        while guard < 64 {
            guard += 1;
            if seen.contains(&cursor) {
                return Err(McpError::new("THEME_CYCLE", "主题包 extends 链存在环"));
            }
            seen.push(cursor.clone());
            let parent_json = ws.read_theme(&cursor)?;
            let parent_pack = world_theme::ThemePack::from_json(&parent_json)
                .map_err(|err| McpError::new(&err.code, err.message))?;
            match parent_pack.extends {
                Some(next) => cursor = next,
                None => break,
            }
        }
    }
    let assets = ws.list_theme_assets(theme_id)?;
    let mut declared = std::collections::BTreeSet::new();
    let mut warnings: Vec<Json> = validation
        .warnings
        .iter()
        .map(|w| {
            Json::object(vec![
                ("code", Json::from(w.code.clone())),
                ("field", Json::from(w.field.clone())),
                ("message", Json::from(w.message.clone())),
            ])
        })
        .collect();
    let mut total_bytes = 0u64;
    for asset in &pack.assets {
        if !Workspace::is_allowed_asset_name(&asset.name) {
            return Err(McpError::new(
                "THEME_ASSET_TYPE",
                format!("主题资源名或扩展名不在白名单：{}", asset.name),
            ));
        }
        if !declared.insert(asset.name.clone()) {
            return Err(McpError::validation(format!(
                "主题资源重复声明：{}",
                asset.name
            )));
        }
        let path = ws.theme_asset_path(theme_id, &asset.name)?;
        if !path.is_file() {
            return Err(McpError::new(
                "THEME_ASSET_MISSING",
                format!("主题资源文件缺失：{}", asset.name),
            ));
        }
        let bytes = fs::read(&path)?;
        if bytes.len() as u64 != asset.bytes {
            return Err(McpError::validation(format!(
                "主题资源 {} 声明字节数 {} 与实际 {} 不一致",
                asset.name,
                asset.bytes,
                bytes.len()
            )));
        }
        if bytes.len() as u64 > world_theme::MAX_THEME_ASSET_BYTES {
            return Err(McpError::new(
                "THEME_TOO_LARGE",
                format!("主题资源 {} 超过单文件上限", asset.name),
            ));
        }
        total_bytes += bytes.len() as u64;
        if let Some(sha) = &asset.sha256 {
            let actual = sha256_hex(&bytes);
            if !actual.eq_ignore_ascii_case(sha) {
                return Err(McpError::validation(format!(
                    "主题资源 {} 的 sha256 与声明不一致",
                    asset.name
                )));
            }
        }
    }
    for name in &assets {
        if !declared.contains(name) {
            warnings.push(Json::object(vec![
                ("code", Json::from("THEME_ASSET_UNDECLARED")),
                ("field", Json::from("assets")),
                (
                    "message",
                    Json::from(format!(
                        "主题目录存在未声明资源：{name}（可用 set_theme_asset 登记）"
                    )),
                ),
            ]));
        }
    }
    if total_bytes > world_theme::MAX_THEME_TOTAL_BYTES {
        return Err(McpError::new(
            "THEME_TOO_LARGE",
            format!("主题资源总大小 {total_bytes} 超过上限"),
        ));
    }
    Ok(Json::object(vec![
        ("ok", Json::from(true)),
        ("theme_id", Json::from(theme_id)),
        ("warnings", Json::Array(warnings)),
        ("total_asset_bytes", Json::from(total_bytes)),
    ]))
}

pub fn load_target_json(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
) -> Result<Json, McpError> {
    match target_type {
        "pack" => ws.read_pack(target_id),
        "theme" => ws.read_theme(target_id),
        _ => Err(McpError::invalid_params(format!(
            "target_type 只能是 pack 或 theme：{target_type}"
        ))),
    }
}

pub fn validate_target(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    value: &Json,
) -> Result<Json, McpError> {
    match target_type {
        "pack" => validate_pack(ws, target_id, value),
        "theme" => validate_theme(ws, target_id, value),
        _ => Err(McpError::invalid_params(format!(
            "target_type 只能是 pack 或 theme：{target_type}"
        ))),
    }
}

pub fn write_target_json(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    value: &Json,
) -> Result<(), McpError> {
    match target_type {
        "pack" => ws.write_pack(target_id, value),
        "theme" => ws.write_theme(target_id, value),
        _ => Err(McpError::invalid_params(format!(
            "target_type 只能是 pack 或 theme：{target_type}"
        ))),
    }
}

fn escape_pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

fn unescape_pointer_token(token: &str) -> String {
    token.replace("~1", "/").replace("~0", "~")
}

/// 逐路径 JSON diff：`op` 为 add / remove / replace，`path` 为 JSON Pointer。
pub fn diff_json(before: Option<&Json>, after: Option<&Json>, path: &str, out: &mut Vec<Json>) {
    match (before, after) {
        (None, None) => {}
        (None, Some(new_value)) => out.push(diff_entry("add", path, None, Some(new_value))),
        (Some(_), None) => out.push(diff_entry("remove", path, before, None)),
        (Some(a), Some(b)) => {
            if a == b {
                return;
            }
            match (a, b) {
                (Json::Object(a_map), Json::Object(b_map)) => {
                    let mut keys: Vec<&String> = a_map.keys().chain(b_map.keys()).collect();
                    keys.sort();
                    keys.dedup();
                    for key in keys {
                        let child_path = format!("{path}/{}", escape_pointer_token(key));
                        diff_json(a_map.get(key), b_map.get(key), &child_path, out);
                    }
                }
                (Json::Array(a_items), Json::Array(b_items)) => {
                    let common = a_items.len().min(b_items.len());
                    for index in 0..common {
                        let child_path = format!("{path}/{index}");
                        diff_json(
                            Some(&a_items[index]),
                            Some(&b_items[index]),
                            &child_path,
                            out,
                        );
                    }
                    if a_items.len() > b_items.len() {
                        for index in (b_items.len()..a_items.len()).rev() {
                            // 使用原始索引报 remove，便于按序回放。
                            let child_path = format!("{path}/{index}");
                            out.push(diff_entry(
                                "remove",
                                &child_path,
                                Some(&a_items[index]),
                                None,
                            ));
                        }
                    }
                    if b_items.len() > a_items.len() {
                        for (index, item) in b_items.iter().enumerate().skip(a_items.len()) {
                            let child_path = format!("{path}/{index}");
                            out.push(diff_entry("add", &child_path, None, Some(item)));
                        }
                    }
                }
                _ => out.push(diff_entry("replace", path, Some(a), Some(b))),
            }
        }
    }
}

fn diff_entry(op: &str, path: &str, before: Option<&Json>, after: Option<&Json>) -> Json {
    let mut fields = vec![("op", Json::from(op)), ("path", Json::from(path))];
    if let Some(before) = before {
        fields.push(("before", before.clone()));
    }
    if let Some(after) = after {
        fields.push(("after", after.clone()));
    }
    Json::object(fields)
}

fn parse_pointer(path: &str) -> Result<Vec<String>, McpError> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if !path.starts_with('/') {
        return Err(McpError::new(
            "PATCH_INVALID",
            format!("patch path 必须为空或以 / 开头：{path}"),
        ));
    }
    Ok(path[1..]
        .split('/')
        .map(unescape_pointer_token)
        .collect::<Vec<String>>())
}

/// 应用补丁 op 列表到 JSON 根（返回新值，不修改原值）。
pub fn apply_ops(root: &Json, ops: &[Json]) -> Result<Json, McpError> {
    if ops.is_empty() {
        return Err(McpError::new("PATCH_INVALID", "ops 不能为空"));
    }
    let mut current = root.clone();
    for (index, op_value) in ops.iter().enumerate() {
        let Some(_) = op_value.as_object() else {
            return Err(McpError::new(
                "PATCH_INVALID",
                format!("ops[{index}] 必须是对象"),
            ));
        };
        let op = op_value
            .get("op")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", format!("ops[{index}] 缺少 op")))?;
        let path = op_value
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| McpError::new("PATCH_INVALID", format!("ops[{index}] 缺少 path")))?;
        let tokens = parse_pointer(path)?;
        if tokens.is_empty() {
            return Err(McpError::new(
                "PATCH_INVALID",
                format!("ops[{index}] 不允许直接替换/删除整个根文档"),
            ));
        }
        if !matches!(op, "add" | "replace" | "remove") {
            return Err(McpError::new(
                "PATCH_INVALID",
                format!("ops[{index}] 不支持的 op：{op}（只允许 add / replace / remove）"),
            ));
        }
        let value = op_value.get("value");
        if (op == "add" || op == "replace") && value.is_none() {
            return Err(McpError::new(
                "PATCH_INVALID",
                format!("ops[{index}] 的 {op} 缺少 value"),
            ));
        }
        // 定位父节点。
        let mut parent = &mut current;
        for (depth, token) in tokens[..tokens.len() - 1].iter().enumerate() {
            parent = match parent {
                Json::Object(map) => map.get_mut(token).ok_or_else(|| {
                    McpError::new(
                        "PATCH_INVALID",
                        format!("ops[{index}] 路径第 {} 段不存在：{token}", depth + 1),
                    )
                })?,
                Json::Array(items) => {
                    let idx: usize = token.parse().map_err(|_| {
                        McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] 数组下标非法：{token}"),
                        )
                    })?;
                    items.get_mut(idx).ok_or_else(|| {
                        McpError::new("PATCH_INVALID", format!("ops[{index}] 数组下标越界：{idx}"))
                    })?
                }
                _ => {
                    return Err(McpError::new(
                        "PATCH_INVALID",
                        format!("ops[{index}] 路径穿过非容器节点：{token}"),
                    ));
                }
            };
        }
        let last = &tokens[tokens.len() - 1];
        match parent {
            Json::Object(map) => match op {
                "add" => {
                    map.insert(last.clone(), value.unwrap().clone());
                }
                "replace" => {
                    if !map.contains_key(last) {
                        return Err(McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] replace 的键不存在：{last}"),
                        ));
                    }
                    map.insert(last.clone(), value.unwrap().clone());
                }
                "remove" => {
                    if map.remove(last).is_none() {
                        return Err(McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] remove 的键不存在：{last}"),
                        ));
                    }
                }
                _ => unreachable!(),
            },
            Json::Array(items) => match op {
                "add" => {
                    if last == "-" {
                        items.push(value.unwrap().clone());
                    } else {
                        let idx: usize = last.parse().map_err(|_| {
                            McpError::new(
                                "PATCH_INVALID",
                                format!("ops[{index}] 数组下标非法：{last}"),
                            )
                        })?;
                        if idx > items.len() {
                            return Err(McpError::new(
                                "PATCH_INVALID",
                                format!("ops[{index}] add 下标越界：{idx} > {}", items.len()),
                            ));
                        }
                        items.insert(idx, value.unwrap().clone());
                    }
                }
                "replace" => {
                    let idx: usize = last.parse().map_err(|_| {
                        McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] 数组下标非法：{last}"),
                        )
                    })?;
                    if idx >= items.len() {
                        return Err(McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] replace 下标越界：{idx}"),
                        ));
                    }
                    items[idx] = value.unwrap().clone();
                }
                "remove" => {
                    let idx: usize = last.parse().map_err(|_| {
                        McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] 数组下标非法：{last}"),
                        )
                    })?;
                    if idx >= items.len() {
                        return Err(McpError::new(
                            "PATCH_INVALID",
                            format!("ops[{index}] remove 下标越界：{idx}"),
                        ));
                    }
                    items.remove(idx);
                }
                _ => unreachable!(),
            },
            _ => {
                return Err(McpError::new(
                    "PATCH_INVALID",
                    format!("ops[{index}] 的父节点不是对象或数组"),
                ));
            }
        }
    }
    Ok(current)
}

fn pending_dir(ws: &Workspace, target_type: &str, target_id: &str) -> Result<PathBuf, McpError> {
    let base = match target_type {
        "pack" => ws.pack_dir(target_id)?,
        "theme" => ws.theme_dir(target_id)?,
        _ => {
            return Err(McpError::invalid_params(format!(
                "target_type 只能是 pack 或 theme：{target_type}"
            )));
        }
    };
    Ok(base.join(".pending"))
}

fn pending_path(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    patch_id: &str,
) -> Result<PathBuf, McpError> {
    Ok(pending_dir(ws, target_type, target_id)?.join(format!("{patch_id}.json")))
}

fn revision_of(value: &Json) -> u64 {
    value.get("revision").and_then(Json::as_u64).unwrap_or(0)
}

/// 提议补丁：校验当前目标 → 应用 ops → 本地校验 → 计算 diff → 写 pending；不修改目标文件。
pub fn propose_patch(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    ops: Vec<Json>,
    summary: Option<&str>,
) -> Result<Json, McpError> {
    if !valid_target_type(target_type) {
        return Err(McpError::invalid_params(format!(
            "target_type 只能是 pack 或 theme：{target_type}"
        )));
    }
    let current = load_target_json(ws, target_type, target_id)?;
    validate_target(ws, target_type, target_id, &current)?;
    let candidate = apply_ops(&current, &ops)?;
    let validation = validate_target(ws, target_type, target_id, &candidate)?;
    let mut diff = Vec::new();
    diff_json(Some(&current), Some(&candidate), "", &mut diff);
    if diff.is_empty() {
        return Err(McpError::new("PATCH_INVALID", "补丁未产生任何变化"));
    }
    let base_sha256 = json_sha256(&current);
    let ops_text = Json::Array(ops.clone()).to_json_string();
    let work = format!("{target_type}|{target_id}|{base_sha256}|{ops_text}");
    let patch_id = format!("patch_{}", &sha256_hex(work.as_bytes())[..16]);
    let summary = summary.unwrap_or("").to_string();
    let pending = PendingPatch {
        patch_id: patch_id.clone(),
        target_type: target_type.to_string(),
        target_id: target_id.to_string(),
        base_sha256: base_sha256.clone(),
        ops,
        summary: summary.clone(),
        created_at: world_core::now_iso8601(),
    };
    let dir = pending_dir(ws, target_type, target_id)?;
    fs::create_dir_all(&dir)?;
    write_json_atomic(
        &pending_path(ws, target_type, target_id, &patch_id)?,
        &pending.to_json(),
    )?;
    Ok(Json::object(vec![
        ("patch_id", Json::from(patch_id)),
        ("target_type", Json::from(target_type)),
        ("target_id", Json::from(target_id)),
        ("base_sha256", Json::from(base_sha256)),
        ("base_revision", Json::from(revision_of(&current))),
        ("ops_count", Json::from(pending.ops.len() as u64)),
        ("diff", Json::Array(diff)),
        ("summary", Json::from(summary)),
        ("requires_apply", Json::from(true)),
        ("validation", validation),
    ]))
}

fn find_pending(
    ws: &Workspace,
    patch_id: &str,
) -> Result<Option<(PathBuf, PendingPatch)>, McpError> {
    if !valid_patch_id(patch_id) {
        return Err(McpError::new(
            "PATCH_INVALID",
            format!("非法 patch_id：{patch_id}"),
        ));
    }
    for (target_type, ids) in [
        ("pack", ws.list_pack_ids()?),
        ("theme", ws.list_theme_ids()?),
    ] {
        for id in ids {
            let path = pending_path(ws, target_type, &id, patch_id)?;
            if path.is_file() {
                let value = read_json_file(&path)?;
                return Ok(Some((path, PendingPatch::from_json(&value)?)));
            }
        }
    }
    Ok(None)
}

/// 应用 pending patch：校验 base_sha、候选合法性、diff；支持 dry-run 与备份；非法 patch 不落库。
pub fn apply_patch(
    ws: &Workspace,
    patch_id: &str,
    dry_run: bool,
    backup: bool,
) -> Result<Json, McpError> {
    let Some((pending_path, pending)) = find_pending(ws, patch_id)? else {
        return Err(McpError::new(
            "PATCH_NOT_FOUND",
            format!("未找到待应用补丁：{patch_id}"),
        ));
    };
    let current = load_target_json(ws, &pending.target_type, &pending.target_id)?;
    let current_sha = json_sha256(&current);
    if current_sha != pending.base_sha256 {
        return Err(McpError::new(
            "PATCH_STALE",
            format!(
                "补丁基线已变化（base {} 当前 {}），请重新 preview_patch",
                pending.base_sha256, current_sha
            ),
        ));
    }
    validate_target(ws, &pending.target_type, &pending.target_id, &current)?;
    let mut candidate = apply_ops(&current, &pending.ops)?;
    validate_target(ws, &pending.target_type, &pending.target_id, &candidate)?;
    let mut diff = Vec::new();
    diff_json(Some(&current), Some(&candidate), "", &mut diff);
    if diff.is_empty() {
        return Err(McpError::new("PATCH_INVALID", "补丁未产生任何变化"));
    }
    let old_revision = revision_of(&current);
    let new_revision = old_revision + 1;
    obj_insert(&mut candidate, "revision", Json::from(new_revision));
    if dry_run {
        return Ok(Json::object(vec![
            ("applied", Json::from(false)),
            ("dry_run", Json::from(true)),
            ("patch_id", Json::from(patch_id)),
            ("target_type", Json::from(pending.target_type.clone())),
            ("target_id", Json::from(pending.target_id.clone())),
            ("base_sha256", Json::from(pending.base_sha256.clone())),
            ("valid", Json::from(true)),
            ("diff", Json::Array(diff)),
            ("revision_after", Json::from(new_revision)),
        ]));
    }
    let backup_path = if backup {
        let dir = ws
            .root()
            .join("backups")
            .join(&pending.target_type)
            .join(&pending.target_id);
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{}__{}.json", patch_id, &pending.base_sha256[..12]));
        write_json_atomic(&file, &current)?;
        Some(
            file.strip_prefix(ws.root())
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/"),
        )
    } else {
        None
    };
    write_target_json(ws, &pending.target_type, &pending.target_id, &candidate)?;
    // 已应用的 patch 不直接丢弃：移入 backups/<type>/<id>/applied/ 归档，既保留审计线索，
    // 也避免某些受限 Windows 环境下 `fs::remove_file` 假成功导致 pending 残留。
    let applied_dir = ws
        .root()
        .join("backups")
        .join(&pending.target_type)
        .join(&pending.target_id)
        .join("applied");
    fs::create_dir_all(&applied_dir)?;
    let archived = applied_dir.join(format!("{patch_id}.json"));
    fs::rename(&pending_path, &archived).map_err(|err| {
        McpError::new(
            "IO",
            format!(
                "归档 pending {} -> {} 失败：{err}",
                pending_path.display(),
                archived.display()
            ),
        )
    })?;
    let candidate_sha = json_sha256(&candidate);
    let mut fields = vec![
        ("applied", Json::from(true)),
        ("dry_run", Json::from(false)),
        ("patch_id", Json::from(patch_id)),
        ("target_type", Json::from(pending.target_type.clone())),
        ("target_id", Json::from(pending.target_id.clone())),
        ("base_sha256", Json::from(pending.base_sha256.clone())),
        ("result_sha256", Json::from(candidate_sha)),
        ("revision_before", Json::from(old_revision)),
        ("revision_after", Json::from(new_revision)),
        ("diff", Json::Array(diff)),
    ];
    match backup_path {
        Some(path) => fields.push(("backup_path", Json::from(path))),
        None => fields.push(("backup_path", Json::Null)),
    }
    Ok(Json::object(fields))
}

/// 对比内容包当前状态与某个 pending patch（不指定 patch_id 时列出所有 pending 的 diff）。
pub fn diff_pack(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
    patch_id: Option<&str>,
) -> Result<Json, McpError> {
    if !valid_target_type(target_type) {
        return Err(McpError::invalid_params(format!(
            "target_type 只能是 pack 或 theme：{target_type}"
        )));
    }
    let current = load_target_json(ws, target_type, target_id)?;
    let current_sha = json_sha256(&current);
    if let Some(patch_id) = patch_id {
        let Some((_, pending)) = find_pending(ws, patch_id)? else {
            return Err(McpError::new(
                "PATCH_NOT_FOUND",
                format!("未找到待应用补丁：{patch_id}"),
            ));
        };
        if pending.target_type != target_type || pending.target_id != target_id {
            return Err(McpError::invalid_params(format!(
                "补丁 {patch_id} 属于 {}:{}，与请求的 {target_type}:{target_id} 不一致",
                pending.target_type, pending.target_id
            )));
        }
        if pending.base_sha256 != current_sha {
            return Err(McpError::new(
                "PATCH_STALE",
                format!("补丁 {patch_id} 的基线已变化，请重新 preview_patch"),
            ));
        }
        let candidate = apply_ops(&current, &pending.ops)?;
        let mut diff = Vec::new();
        diff_json(Some(&current), Some(&candidate), "", &mut diff);
        return Ok(Json::object(vec![
            ("target_type", Json::from(target_type)),
            ("target_id", Json::from(target_id)),
            ("patch_id", Json::from(patch_id)),
            ("base_sha256", Json::from(current_sha)),
            ("diff", Json::Array(diff)),
        ]));
    }
    let dir = pending_dir(ws, target_type, target_id)?;
    let mut pending_items = Vec::new();
    if dir.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        files.sort();
        for path in files {
            let value = read_json_file(&path)?;
            let pending = PendingPatch::from_json(&value)?;
            let stale = pending.base_sha256 != current_sha;
            let diff = if stale {
                Json::Array(Vec::new())
            } else {
                match apply_ops(&current, &pending.ops) {
                    Ok(candidate) => {
                        let mut diff = Vec::new();
                        diff_json(Some(&current), Some(&candidate), "", &mut diff);
                        Json::Array(diff)
                    }
                    Err(err) => crate::util::error_result(&err),
                }
            };
            pending_items.push(Json::object(vec![
                ("patch_id", Json::from(pending.patch_id.clone())),
                ("summary", Json::from(pending.summary.clone())),
                ("created_at", Json::from(pending.created_at.clone())),
                ("stale", Json::from(stale)),
                ("diff", diff),
            ]));
        }
    }
    Ok(Json::object(vec![
        ("target_type", Json::from(target_type)),
        ("target_id", Json::from(target_id)),
        ("base_sha256", Json::from(current_sha)),
        ("pending_count", Json::from(pending_items.len() as u64)),
        ("pending", Json::Array(pending_items)),
    ]))
}

/// 清理某个目标下所有 pending patch（只用于测试/回滚未应用的提议，不触碰正式文件）。
pub fn clear_pending(ws: &Workspace, target_type: &str, target_id: &str) -> Result<u64, McpError> {
    let dir = pending_dir(ws, target_type, target_id)?;
    let archive = ws
        .root()
        .join("backups")
        .join(target_type)
        .join(target_id)
        .join("cleared");
    let mut removed = 0;
    if dir.is_dir() {
        let paths: Vec<PathBuf> = fs::read_dir(&dir)?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        for path in paths {
            fs::create_dir_all(&archive)?;
            let name = path
                .file_name()
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("cleared-{removed}.json"));
            fs::rename(&path, archive.join(name))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// 从 MCP 参数读取 ops 并拒绝空数组。
pub fn ops_from_args(args: &Json) -> Result<Vec<Json>, McpError> {
    let value = crate::util::parse_json_arg(args, "ops")?;
    let Some(items) = value.as_array() else {
        return Err(McpError::new("PATCH_INVALID", "ops 必须是数组"));
    };
    if items.is_empty() {
        return Err(McpError::new("PATCH_INVALID", "ops 不能为空"));
    }
    if items.len() > 256 {
        return Err(McpError::new("PATCH_INVALID", "ops 数量超过上限 256"));
    }
    Ok(items.clone())
}

pub fn apply_args(args: &Json) -> Result<(String, bool, bool), McpError> {
    let patch_id = crate::util::req_str(args, "patch_id")?;
    let dry_run = opt_bool(args, "dry_run", false)?;
    let backup = opt_bool(args, "backup", true)?;
    Ok((patch_id, dry_run, backup))
}

pub fn list_pending_files(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
) -> Result<Vec<PathBuf>, McpError> {
    let dir = pending_dir(ws, target_type, target_id)?;
    let mut files = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub fn backup_dir(ws: &Workspace, target_type: &str, target_id: &str) -> Result<PathBuf, McpError> {
    if !valid_target_type(target_type) {
        return Err(McpError::invalid_params("target_type 只能是 pack 或 theme"));
    }
    validate_target_id(target_id)?;
    Ok(ws.root().join("backups").join(target_type).join(target_id))
}

pub fn validate_target_id(id: &str) -> Result<(), McpError> {
    if !Workspace::valid_id(id) {
        return Err(McpError::invalid_params(format!("非法 id：{id}")));
    }
    Ok(())
}

pub fn target_exists(ws: &Workspace, target_type: &str, target_id: &str) -> bool {
    match target_type {
        "pack" => ws.pack_exists(target_id),
        "theme" => ws.theme_exists(target_id),
        _ => false,
    }
}

pub fn target_path(
    ws: &Workspace,
    target_type: &str,
    target_id: &str,
) -> Result<PathBuf, McpError> {
    validate_target_id(target_id)?;
    match target_type {
        "pack" => Ok(ws.pack_dir(target_id)?.join("pack.json")),
        "theme" => Ok(ws.theme_dir(target_id)?.join("theme.json")),
        _ => Err(McpError::invalid_params("target_type 只能是 pack 或 theme")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;
    use std::path::Path;

    fn temp_ws(tag: &str) -> (Workspace, PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-patch-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).unwrap();
        (ws, dir)
    }

    fn minimal_pack(pack_id: &str) -> Json {
        let card = world_core::json::parse_str(
            &std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../spec/fixtures/import/st-card-v2.json"),
            )
            .unwrap(),
        )
        .unwrap();
        Json::object(vec![
            ("pack_id", Json::from(pack_id)),
            ("revision", Json::from(0u64)),
            ("card", card),
            ("lorebooks", Json::Array(Vec::new())),
        ])
    }

    fn sample_lorebook() -> Json {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../spec/fixtures/import/lorebook-weilan.json"),
        )
        .unwrap();
        world_core::json::parse_str(&text).unwrap()
    }

    #[test]
    fn apply_ops_add_replace_remove_nested() {
        let root = world_core::json::parse_str("{\"a\":{\"b\":[1,2]},\"k\":true}").unwrap();
        let ops = vec![
            Json::object(vec![
                ("op", Json::from("replace")),
                ("path", Json::from("/a/b/1")),
                ("value", Json::from(9i64)),
            ]),
            Json::object(vec![
                ("op", Json::from("add")),
                ("path", Json::from("/a/c")),
                ("value", Json::from("x")),
            ]),
            Json::object(vec![
                ("op", Json::from("remove")),
                ("path", Json::from("/k")),
            ]),
        ];
        let out = apply_ops(&root, &ops).unwrap();
        assert_eq!(
            out.get("a").unwrap().get("b").unwrap().as_array().unwrap()[1].as_i64(),
            Some(9)
        );
        assert_eq!(
            out.get("a").unwrap().get("c").and_then(Json::as_str),
            Some("x")
        );
        assert!(out.get("k").is_none());
        let bad = Json::object(vec![
            ("op", Json::from("delete")),
            ("path", Json::from("/a")),
        ]);
        assert!(apply_ops(&root, &[bad]).is_err());
        let bad_path = Json::object(vec![
            ("op", Json::from("remove")),
            ("path", Json::from("/a/nope")),
        ]);
        assert!(apply_ops(&root, &[bad_path]).is_err());
    }

    #[test]
    fn diff_json_reports_changes() {
        let a = world_core::json::parse_str("{\"a\":1,\"b\":[1,2]}").unwrap();
        let b = world_core::json::parse_str("{\"a\":2,\"b\":[1,2,3],\"c\":true}").unwrap();
        let mut diff = Vec::new();
        diff_json(Some(&a), Some(&b), "", &mut diff);
        assert!(
            diff.iter()
                .any(|d| d.get("path").and_then(Json::as_str) == Some("/a"))
        );
        assert!(
            diff.iter()
                .any(|d| d.get("op").and_then(Json::as_str) == Some("add")
                    && d.get("path").and_then(Json::as_str) == Some("/b/2"))
        );
    }

    #[test]
    fn pending_patch_applies_with_backup_and_rejects_stale_and_invalid() {
        let (ws, dir) = temp_ws("apply");
        let pack_id = "demo-pack";
        let mut pack = minimal_pack(pack_id);
        let lore = sample_lorebook();
        obj_insert(&mut pack, "lorebooks", Json::Array(vec![lore]));
        ws.write_pack(pack_id, &pack).unwrap();

        // 非法 patch：把 lorebooks[0].entries 改成非数组 → 校验拒绝，不写 pending、不改库。
        let bad_ops = vec![Json::object(vec![
            ("op", Json::from("replace")),
            ("path", Json::from("/lorebooks/0/entries")),
            ("value", Json::from("not-array")),
        ])];
        let err = propose_patch(&ws, "pack", pack_id, bad_ops, Some("bad")).unwrap_err();
        assert_eq!(err.code, "VALIDATION");
        assert!(list_pending_files(&ws, "pack", pack_id).unwrap().is_empty());
        assert_eq!(ws.read_pack(pack_id).unwrap(), pack);

        // 修改一条世界书条目 content 的 pending
        let ops = vec![Json::object(vec![
            ("op", Json::from("replace")),
            ("path", Json::from("/lorebooks/0/entries/0/content")),
            ("value", Json::from("新的条目内容（已修改）")),
        ])];
        let preview =
            propose_patch(&ws, "pack", pack_id, ops.clone(), Some("修改条目内容")).unwrap();
        let patch_id = preview
            .get("patch_id")
            .and_then(Json::as_str)
            .unwrap()
            .to_string();
        assert!(
            !preview
                .get("diff")
                .and_then(Json::as_array)
                .unwrap()
                .is_empty()
        );
        // 目标文件在 apply 前未改变
        assert_eq!(ws.read_pack(pack_id).unwrap(), pack);

        // dry-run 不落库
        let dry = apply_patch(&ws, &patch_id, true, true).unwrap();
        assert_eq!(dry.get("applied").and_then(Json::as_bool), Some(false));
        assert_eq!(ws.read_pack(pack_id).unwrap(), pack);

        // 正式 apply：写备份、revision +1、pending 清除
        let applied = apply_patch(&ws, &patch_id, false, true).unwrap();
        assert_eq!(applied.get("applied").and_then(Json::as_bool), Some(true));
        assert_eq!(
            applied.get("revision_after").and_then(Json::as_u64),
            Some(1)
        );
        let backup = applied.get("backup_path").and_then(Json::as_str).unwrap();
        assert!(ws.root().join(backup).is_file());
        let after = ws.read_pack(pack_id).unwrap();
        assert_eq!(after.get("revision").and_then(Json::as_u64), Some(1));
        assert_ne!(after, pack);
        assert!(list_pending_files(&ws, "pack", pack_id).unwrap().is_empty());

        // 已应用的 patch 不能重复应用
        let err = apply_patch(&ws, &patch_id, false, true).unwrap_err();
        assert_eq!(err.code, "PATCH_NOT_FOUND");
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn stale_patch_is_rejected() {
        let (ws, dir) = temp_ws("stale");
        let pack_id = "stale-pack";
        let mut pack = minimal_pack(pack_id);
        obj_insert(&mut pack, "lorebooks", Json::Array(vec![sample_lorebook()]));
        ws.write_pack(pack_id, &pack).unwrap();
        let ops = vec![Json::object(vec![
            ("op", Json::from("add")),
            ("path", Json::from("/summary")),
            ("value", Json::from("first")),
        ])];
        let preview = propose_patch(&ws, "pack", pack_id, ops, None).unwrap();
        let patch_id = preview
            .get("patch_id")
            .and_then(Json::as_str)
            .unwrap()
            .to_string();
        // 手动改目标文件模拟基线变化
        let mut changed = pack.clone();
        obj_insert(&mut changed, "summary", Json::from("concurrent"));
        ws.write_pack(pack_id, &changed).unwrap();
        let err = apply_patch(&ws, &patch_id, false, true).unwrap_err();
        assert_eq!(err.code, "PATCH_STALE");
        crate::util::remove_dir_best_effort(&dir);
    }
}

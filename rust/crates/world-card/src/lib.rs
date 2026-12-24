// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜卡片导入与格式归一化（M1：V2/V3 JSON + PNG，独立世界书，全自研零第三方依赖）。
//!
//! 口径（设计稿 §11.47 / §11.63.5 / §15.7）：
//! - 支持 V2 JSON、V2 PNG（tEXt `chara`）、V3 JSON、V3 PNG（tEXt `ccv3`，同时存在 `chara` 时优先 `ccv3`）；
//! - V1 卡只识别并给出「建议升级 V2/V3」的明确提示，不崩溃、不伪装成功；
//! - 不执行任何脚本/变量宏：扩展脚本剥离并记录，`{{setvar}}`/`{{getvar}}` 宏剥离并记录；
//! - PNG 原图复制到资产清单；V3 `assets` 落盘（data URI / 本地相对路径），远程 URL 不抓取只记录；
//! - 导入报告固定包含：格式版本与来源（JSON/PNG/哪个文本块）、已映射字段与实体、已转规则、
//!   跳过项、冲突项、缺失初值、资源清单；每条 warning 有稳定 code 与解释。
#![forbid(unsafe_code)]

pub mod base64;
pub mod card_export;
pub mod png;
pub mod web_configurator;
pub mod web_platform;

pub use base64::{decode_base64, encode_base64};
pub use png::{PngInfo, PngTextBlock, decode_text_block_json, find_text_block, parse_png};

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use world_core::{Json, sha256_hex};
use world_lore::parse_lorebook;

/// 导入过程中产生的 warning；每条必须有稳定 code 与人类可读解释。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportWarning {
    pub code: String,
    pub field: String,
    pub message: String,
    pub ignored: bool,
}

impl ImportWarning {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("code", Json::from(self.code.clone())),
            ("field", Json::from(self.field.clone())),
            ("message", Json::from(self.message.clone())),
            ("ignored", Json::from(self.ignored)),
        ])
    }
}

/// 已转换的兼容规则记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleConversion {
    pub source_field: String,
    pub rule: String,
    pub entry_id: Option<String>,
}

impl RuleConversion {
    pub fn to_json(&self) -> Json {
        let mut map = BTreeMap::new();
        map.insert(
            "source_field".to_string(),
            Json::from(self.source_field.clone()),
        );
        map.insert("rule".to_string(), Json::from(self.rule.clone()));
        if let Some(entry_id) = &self.entry_id {
            map.insert("entry_id".to_string(), Json::from(entry_id.clone()));
        }
        Json::Object(map)
    }
}

/// 资源清单条目（落盘资源的元数据，不含字节）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceRecord {
    pub name: String,
    pub kind: String,
    pub source: String,
    pub sha256: String,
    pub bytes: usize,
}

impl ResourceRecord {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("name", Json::from(self.name.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("source", Json::from(self.source.clone())),
            ("sha256", Json::from(self.sha256.clone())),
            ("bytes", Json::from(self.bytes as u64)),
        ])
    }
}

/// 一次导入的报告（M1 固定字段；保留 M0 字段名以兼容既有报告）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub card_id: String,
    pub kind: String,
    pub format_version: String,
    pub source: String,
    pub source_block: Option<String>,
    pub warnings: Vec<ImportWarning>,
    pub extracted_entities: u32,
    pub lore_count: u32,
    pub requires_confirm: bool,
    pub mapped_fields: Vec<String>,
    pub mapped_entities: Vec<String>,
    pub ignored_fields: Vec<String>,
    pub converted_rules: Vec<RuleConversion>,
    pub skipped_items: Vec<String>,
    pub conflicts: Vec<String>,
    pub missing_initial_values: Vec<String>,
    pub resources: Vec<ResourceRecord>,
}

impl ImportReport {
    /// 未解释 warning 数量（code 或 message 为空即算未解释）。
    pub fn unexplained_warnings(&self) -> usize {
        self.warnings
            .iter()
            .filter(|w| w.code.trim().is_empty() || w.message.trim().is_empty())
            .count()
    }

    pub fn to_json(&self) -> Json {
        let mut map = BTreeMap::new();
        map.insert("card_id".to_string(), Json::from(self.card_id.clone()));
        map.insert("kind".to_string(), Json::from(self.kind.clone()));
        map.insert(
            "format_version".to_string(),
            Json::from(self.format_version.clone()),
        );
        map.insert("source".to_string(), Json::from(self.source.clone()));
        map.insert(
            "source_block".to_string(),
            self.source_block.clone().map_or(Json::Null, Json::from),
        );
        map.insert(
            "warnings".to_string(),
            Json::Array(self.warnings.iter().map(ImportWarning::to_json).collect()),
        );
        map.insert(
            "extracted_entities".to_string(),
            Json::from(self.extracted_entities),
        );
        map.insert("lore_count".to_string(), Json::from(self.lore_count));
        map.insert(
            "requires_confirm".to_string(),
            Json::from(self.requires_confirm),
        );
        map.insert(
            "mapped_fields".to_string(),
            Json::Array(self.mapped_fields.iter().cloned().map(Json::from).collect()),
        );
        map.insert(
            "mapped_entities".to_string(),
            Json::Array(
                self.mapped_entities
                    .iter()
                    .cloned()
                    .map(Json::from)
                    .collect(),
            ),
        );
        map.insert(
            "ignored_fields".to_string(),
            Json::Array(
                self.ignored_fields
                    .iter()
                    .cloned()
                    .map(Json::from)
                    .collect(),
            ),
        );
        map.insert(
            "converted_rules".to_string(),
            Json::Array(
                self.converted_rules
                    .iter()
                    .map(RuleConversion::to_json)
                    .collect(),
            ),
        );
        map.insert(
            "skipped_items".to_string(),
            Json::Array(self.skipped_items.iter().cloned().map(Json::from).collect()),
        );
        map.insert(
            "conflicts".to_string(),
            Json::Array(self.conflicts.iter().cloned().map(Json::from).collect()),
        );
        map.insert(
            "missing_initial_values".to_string(),
            Json::Array(
                self.missing_initial_values
                    .iter()
                    .cloned()
                    .map(Json::from)
                    .collect(),
            ),
        );
        map.insert(
            "resources".to_string(),
            Json::Array(self.resources.iter().map(ResourceRecord::to_json).collect()),
        );
        Json::Object(map)
    }
}

/// 待写入 `assets/<card_id>/` 的二进制资源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPayload {
    pub name: String,
    pub kind: String,
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub source: String,
}

/// 一次导入的完整产物（交由 world-store 落库/落盘）。
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPackage {
    pub card_id: String,
    pub kind: String,
    pub format_version: String,
    pub source: String,
    pub source_block: Option<String>,
    pub card: Json,
    pub lorebooks: Vec<Json>,
    pub assets: Vec<AssetPayload>,
    pub report: ImportReport,
}

/// 导入错误（稳定语义；不崩溃、不伪装成功）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardError {
    Validation(String),
    UnsupportedFormat { kind: String, reason: String },
    Conflict(String),
    Io(String),
}

impl CardError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "VALIDATION",
            Self::UnsupportedFormat { .. } => "UNSUPPORTED_FORMAT",
            Self::Conflict(_) => "CONFLICT",
            Self::Io(_) => "IO",
        }
    }
}

impl std::fmt::Display for CardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(msg) => write!(f, "导入校验失败：{msg}"),
            Self::UnsupportedFormat { kind, reason } => write!(f, "{kind}：{reason}"),
            Self::Conflict(msg) => write!(f, "导入冲突：{msg}"),
            Self::Io(msg) => write!(f, "导入读写失败：{msg}"),
        }
    }
}

impl std::error::Error for CardError {}

/// 识别到的包格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFormat {
    Png,
    Json,
}

/// 识别 PNG 签名或 JSON 文本。
pub fn detect_format(bytes: &[u8]) -> Result<PackageFormat, CardError> {
    if bytes.len() >= 8 && bytes[..8] == png::PNG_SIGNATURE {
        return Ok(PackageFormat::Png);
    }
    if bytes
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'{')
    {
        return Ok(PackageFormat::Json);
    }
    Err(CardError::UnsupportedFormat {
        kind: "unknown".to_string(),
        reason: "无法识别的文件格式：既不是 PNG 也不是 JSON 对象".to_string(),
    })
}

/// 自动识别并导入角色卡（V2/V3，JSON 或 PNG）。
pub fn import_package(bytes: &[u8]) -> Result<ImportedPackage, CardError> {
    import_package_with_base_dir(bytes, None)
}

/// 从文件路径导入角色卡；JSON 内的相对路径资源按该文件所在目录解析。
pub fn import_package_from_path(path: &Path) -> Result<ImportedPackage, CardError> {
    let bytes =
        std::fs::read(path).map_err(|err| CardError::Io(format!("读取导入文件失败：{err}")))?;
    import_package_with_base_dir(&bytes, path.parent())
}

fn import_package_with_base_dir(
    bytes: &[u8],
    base_dir: Option<&Path>,
) -> Result<ImportedPackage, CardError> {
    match detect_format(bytes)? {
        PackageFormat::Png => import_png_card(bytes, base_dir),
        PackageFormat::Json => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| CardError::Validation("JSON 文件不是合法 UTF-8".to_string()))?;
            let value = world_core::json::parse_str(text)
                .map_err(|err| CardError::Validation(format!("JSON 解析失败：{err}")))?;
            import_card_value(&value, "json", None, base_dir)
        }
    }
}

fn import_png_card(bytes: &[u8], base_dir: Option<&Path>) -> Result<ImportedPackage, CardError> {
    let info = parse_png(bytes).map_err(CardError::Validation)?;
    let ccv3 = find_text_block(&info, "ccv3");
    let chara = find_text_block(&info, "chara");
    let (block, superseded) = match (ccv3, chara) {
        (Some(ccv3), Some(chara)) => (ccv3, Some(chara.keyword.clone())),
        (Some(ccv3), None) => (ccv3, None),
        (None, Some(chara)) => (chara, None),
        (None, None) => {
            return Err(CardError::Validation(
                "PNG 中没有找到 chara 或 ccv3 文本块".to_string(),
            ));
        }
    };
    let json_text = decode_text_block_json(block).map_err(CardError::Validation)?;
    let value = world_core::json::parse_str(&json_text)
        .map_err(|err| CardError::Validation(format!("PNG 文本块 JSON 解析失败：{err}")))?;
    let source = format!("png:tEXt:{}", block.keyword.to_lowercase());
    let source_block = Some(block.keyword.clone());
    let mut package = import_card_value(&value, &source, source_block, base_dir)?;
    if let Some(ignored_keyword) = superseded {
        let warning = ImportWarning {
            code: "PNG_CHARA_SUPERSEDED_BY_CCV3".to_string(),
            field: "png.tEXt.chara".to_string(),
            message: format!(
                "PNG 同时包含 {} 与 chara 文本块，按 V3 优先使用 {}，chara 已忽略",
                block.keyword, block.keyword
            ),
            ignored: true,
        };
        package.report.warnings.push(warning);
        package
            .report
            .ignored_fields
            .push(format!("png.tEXt.{ignored_keyword}"));
        package
            .report
            .skipped_items
            .push(format!("png.tEXt.{ignored_keyword}"));
    }
    // 原图原样复制到资产目录（不解码、不改像素）。
    let image_asset = AssetPayload {
        name: "card.png".to_string(),
        kind: "card_image".to_string(),
        bytes: bytes.to_vec(),
        sha256: sha256_hex(bytes),
        source: format!("{source}:original_png"),
    };
    package.report.resources.push(ResourceRecord {
        name: image_asset.name.clone(),
        kind: image_asset.kind.clone(),
        source: image_asset.source.clone(),
        sha256: image_asset.sha256.clone(),
        bytes: image_asset.bytes.len(),
    });
    package.assets.insert(0, image_asset);
    Ok(package)
}

fn import_card_value(
    value: &Json,
    source: &str,
    source_block: Option<String>,
    base_dir: Option<&Path>,
) -> Result<ImportedPackage, CardError> {
    // 微澜世界卡（`type: world`）与角色卡共用同一个导入入口，由内核按顶层字段分流。
    if is_world_card(value) {
        return import_world_card_value(value, source, source_block);
    }
    if value.get("spec").and_then(Json::as_str) == Some("weilan_card_v1") {
        return import_weilan_card_v1(value, source, source_block);
    }
    let spec = value.get("spec").and_then(Json::as_str);
    let (version, card_kind) = match spec {
        Some("chara_card_v2") => ("v2", "character_card_v2"),
        Some("chara_card_v3") => ("v3", "character_card_v3"),
        _ => {
            if is_v1_card(value) {
                return Err(CardError::UnsupportedFormat {
                    kind: "chara_card_v1".to_string(),
                    reason:
                        "检测到 V1 角色卡：V1 仅做识别，不提供完整兼容；建议升级到 V2/V3 后重新导入"
                            .to_string(),
                });
            }
            if value.get("lore_id").is_some() && value.get("entries").is_some() {
                return Err(CardError::Validation(
                    "这是独立世界书 JSON，不是角色卡；请使用 import-lorebook".to_string(),
                ));
            }
            return Err(CardError::UnsupportedFormat {
                kind: "unknown".to_string(),
                reason: "不是 chara_card_v2 / chara_card_v3 角色卡".to_string(),
            });
        }
    };
    normalize_card(value, version, card_kind, source, source_block, base_dir)
}

/// 微澜标准卡（`weilan_card_v1`）：归一化卡 + 世界书原样往返，不丢展示分组等字段。
fn import_weilan_card_v1(
    value: &Json,
    source: &str,
    source_block: Option<String>,
) -> Result<ImportedPackage, CardError> {
    let card = value
        .get("card")
        .filter(|card| card.is_object())
        .cloned()
        .ok_or_else(|| CardError::Validation("微澜标准卡缺少 card 对象".to_string()))?;
    let name = card
        .get("identity")
        .and_then(|identity| identity.get("name"))
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| CardError::Validation("微澜标准卡缺少 identity.name".to_string()))?
        .to_string();
    let mut lorebooks = Vec::new();
    if let Some(raw_books) = value.get("lorebooks") {
        let items = raw_books
            .as_array()
            .ok_or_else(|| CardError::Validation("微澜标准卡 lorebooks 必须是数组".to_string()))?;
        for item in items {
            let book = parse_lorebook(item).map_err(|errs| {
                CardError::Validation(format!("微澜标准卡内世界书校验失败：{}", errs.join("；")))
            })?;
            lorebooks.push(book.to_json());
        }
    }
    let card_id = format!("card:weilan:{name}");
    let lore_count = lorebooks
        .iter()
        .map(|book| {
            book.get("entries")
                .and_then(Json::as_array)
                .map_or(0, Vec::len)
        })
        .sum::<usize>() as u32;
    let report = ImportReport {
        card_id: card_id.clone(),
        kind: "weilan_card_v1".to_string(),
        format_version: "weilan-card-v1".to_string(),
        source: source.to_string(),
        source_block: source_block.clone(),
        warnings: Vec::new(),
        extracted_entities: 1,
        lore_count,
        requires_confirm: false,
        mapped_fields: vec![
            "card".to_string(),
            "lorebooks".to_string(),
            "group".to_string(),
        ],
        mapped_entities: vec![format!("entity:{card_id}")],
        ignored_fields: Vec::new(),
        converted_rules: Vec::new(),
        skipped_items: Vec::new(),
        conflicts: Vec::new(),
        missing_initial_values: Vec::new(),
        resources: Vec::new(),
    };
    Ok(ImportedPackage {
        card_id,
        kind: "weilan_card_v1".to_string(),
        format_version: "weilan-card-v1".to_string(),
        source: source.to_string(),
        source_block,
        card,
        lorebooks,
        assets: Vec::new(),
        report,
    })
}

/// 微澜世界卡识别：显式声明 `type: "world"`，或 `schema_version: 1` + `world_id` 且没有角色卡 `spec` / 世界书 `lore_id`。
fn is_world_card(value: &Json) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj.get("spec").is_some() || obj.get("lore_id").is_some() {
        return false;
    }
    if obj.get("type").and_then(Json::as_str) == Some("world") {
        return true;
    }
    obj.get("schema_version").and_then(Json::as_u64) == Some(1)
        && obj.get("world_id").and_then(Json::as_str).is_some()
}

/// 导入 `type: world` 世界卡：按 `spec/schema/world-card.v1.json` 做字段校验，
/// 归一化出 `identity.name` 供内容库落库；不改写原始字段，不伪造角色卡字段。
fn import_world_card_value(
    value: &Json,
    source: &str,
    source_block: Option<String>,
) -> Result<ImportedPackage, CardError> {
    let Some(obj) = value.as_object() else {
        return Err(CardError::Validation(
            "世界卡顶层必须是 JSON 对象".to_string(),
        ));
    };
    let mut errors = Vec::new();
    if let Some(version) = obj.get("schema_version") {
        if version.as_u64() != Some(1) {
            errors.push("schema_version 必须为 1".to_string());
        }
    }
    if let Some(kind) = obj.get("type") {
        if kind.as_str() != Some("world") {
            errors.push("type 必须为 world".to_string());
        }
    }
    let world_id = obj
        .get("world_id")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if world_id.is_none() {
        errors.push("缺少非空 world_id".to_string());
    }
    let name = obj
        .get("name")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if name.is_none() {
        errors.push("缺少非空 name".to_string());
    }
    match obj.get("mode").and_then(Json::as_str) {
        Some("modern" | "fictional" | "custom") => {}
        Some(other) => errors.push(format!(
            "mode 非法：{other}（仅支持 modern/fictional/custom）"
        )),
        None => errors.push("缺少 mode".to_string()),
    }
    match obj.get("ruleset") {
        Some(Json::String(s)) if !s.trim().is_empty() => {}
        Some(Json::Object(map)) => {
            let module_ok = map
                .get("module_id")
                .and_then(Json::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !module_ok {
                errors.push("ruleset.module_id 不能为空".to_string());
            }
            if let Some(params) = map.get("params") {
                if !matches!(params, Json::Object(_)) {
                    errors.push("ruleset.params 必须是对象".to_string());
                }
            }
        }
        _ => errors.push("ruleset 必须是非空字符串或含 module_id 的对象".to_string()),
    }
    if !matches!(obj.get("initial_state"), Some(Json::Object(_))) {
        errors.push("initial_state 必须是对象".to_string());
    }
    if let Some(tick) = obj.get("tick_config") {
        match tick.as_object() {
            None => errors.push("tick_config 必须是对象".to_string()),
            Some(map) => {
                if let Some(unit) = map.get("tick_unit") {
                    if !unit.is_string() {
                        errors.push("tick_config.tick_unit 必须是字符串".to_string());
                    }
                }
                if let Some(every) = map.get("background_every_n_ticks") {
                    if every.as_u64().is_none_or(|n| n == 0) {
                        errors.push(
                            "tick_config.background_every_n_ticks 必须是 >= 1 的整数".to_string(),
                        );
                    }
                }
                if let Some(radius) = map.get("focus_radius") {
                    if radius.as_i64().is_none_or(|n| n < 0) {
                        errors.push("tick_config.focus_radius 必须是非负整数".to_string());
                    }
                }
            }
        }
    }
    let mut system_count = 0u32;
    if let Some(systems) = obj.get("system_entities") {
        match systems.as_array() {
            None => errors.push("system_entities 必须是数组".to_string()),
            Some(items) => {
                let mut seen = BTreeSet::new();
                for (index, item) in items.iter().enumerate() {
                    let Some(sys) = item.as_object() else {
                        errors.push(format!("system_entities[{index}] 必须是对象"));
                        continue;
                    };
                    let sys_id = sys
                        .get("system_id")
                        .and_then(Json::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    match sys_id {
                        None => errors.push(format!("system_entities[{index}].system_id 不能为空")),
                        Some(id) => {
                            if !seen.insert(id.to_string()) {
                                errors
                                    .push(format!("system_entities[{index}].system_id 重复：{id}"));
                            }
                        }
                    }
                    if let Some(name) = sys.get("name") {
                        if !name.is_string() {
                            errors.push(format!("system_entities[{index}].name 必须是字符串"));
                        }
                    }
                    if let Some(rules) = sys.get("rules") {
                        if !matches!(rules, Json::Object(_) | Json::Array(_)) {
                            errors.push(format!(
                                "system_entities[{index}].rules 必须是对象或规则数组"
                            ));
                        }
                    }
                    system_count = system_count.saturating_add(1);
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(CardError::Validation(errors.join("；")));
    }
    let world_id = world_id.unwrap_or_default();
    let name = name.unwrap_or_default();
    let card_id = format!("world:{world_id}");
    let mut normalized = obj.clone();
    normalized.insert(
        "identity".to_string(),
        Json::object(vec![("name", Json::from(name.clone()))]),
    );
    normalized
        .entry("role_type".to_string())
        .or_insert_with(|| Json::from("world"));
    let mapped_fields: Vec<String> = [
        "world_id",
        "name",
        "mode",
        "ruleset",
        "initial_state",
        "tick_config",
        "system_entities",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let report = ImportReport {
        card_id: card_id.clone(),
        kind: "world".to_string(),
        format_version: "world-card-v1".to_string(),
        source: source.to_string(),
        source_block: source_block.clone(),
        warnings: Vec::new(),
        extracted_entities: system_count,
        lore_count: 0,
        requires_confirm: false,
        mapped_fields,
        mapped_entities: if system_count > 0 {
            vec!["system_entities".to_string()]
        } else {
            Vec::new()
        },
        ignored_fields: Vec::new(),
        converted_rules: Vec::new(),
        skipped_items: Vec::new(),
        conflicts: Vec::new(),
        missing_initial_values: Vec::new(),
        resources: Vec::new(),
    };
    Ok(ImportedPackage {
        card_id,
        kind: "world".to_string(),
        format_version: "world-card-v1".to_string(),
        source: source.to_string(),
        source_block,
        card: Json::Object(normalized),
        lorebooks: Vec::new(),
        assets: Vec::new(),
        report,
    })
}

/// 旧版 V1 角色卡识别：显式声明 `spec: "chara_card_v1"`，或没有 `spec` / `data`、
/// 但顶层有 `name` 与 `description`（或 `first_mes`）。
fn is_v1_card(value: &Json) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if let Some(spec) = obj.get("spec").and_then(Json::as_str) {
        return spec == "chara_card_v1";
    }
    if obj.contains_key("data") {
        return false;
    }
    obj.get("name").is_some_and(Json::is_string)
        && (obj.get("description").is_some() || obj.get("first_mes").is_some())
}

fn normalize_card(
    value: &Json,
    version: &str,
    card_kind: &str,
    source: &str,
    source_block: Option<String>,
    base_dir: Option<&Path>,
) -> Result<ImportedPackage, CardError> {
    let data = value
        .get("data")
        .and_then(Json::as_object)
        .ok_or_else(|| CardError::Validation(format!("{version} 卡缺少 data 对象")))?;
    let name = data
        .get("name")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| CardError::Validation(format!("{version} 卡缺少 data.name")))?
        .to_string();
    let is_v3 = version == "v3";

    let mut mapped_fields = Vec::new();
    let mut warnings = Vec::new();
    let mut ignored_fields = Vec::new();
    let mut skipped_items = Vec::new();
    let mut converted_rules = Vec::new();
    let mut conflicts = Vec::new();
    let mut missing_initial_values = Vec::new();
    let mut resources = Vec::new();
    let mut assets = Vec::new();

    let mut mapped_field_names: Vec<&str> = vec![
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
    ];
    if is_v3 {
        mapped_field_names.extend_from_slice(&[
            "group_only_greetings",
            "creator_notes",
            "nickname",
            "character_book",
            "assets",
        ]);
    } else if data.contains_key("character_book") {
        mapped_field_names.push("character_book");
    }
    for field in &mapped_field_names {
        if data.contains_key(*field) {
            mapped_fields.push(format!("data.{field}"));
        }
    }

    // 识别并记录不能映射的字段（不静默丢弃）。
    let mut known_data: BTreeSet<&str> = mapped_field_names.iter().copied().collect();
    known_data.insert("age");
    known_data.insert("extensions");
    known_data.insert("character_book");
    for key in data.keys() {
        if !known_data.contains(key.as_str()) {
            let field = format!("data.{key}");
            ignored_fields.push(field.clone());
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "UNMAPPED_FIELD".to_string(),
                field,
                message: "字段无法映射到 v1 实体模型，已跳过并保留在报告中".to_string(),
                ignored: true,
            });
        }
    }
    if let Some(root) = value.as_object() {
        for key in root.keys() {
            if !matches!(key.as_str(), "spec" | "spec_version" | "data") {
                let field = format!("root.{key}");
                ignored_fields.push(field.clone());
                skipped_items.push(field.clone());
                warnings.push(ImportWarning {
                    code: "UNMAPPED_FIELD".to_string(),
                    field,
                    message: "顶层字段无法映射到 v1 实体模型，已跳过并保留在报告中".to_string(),
                    ignored: true,
                });
            }
        }
    }

    // 静态层（旧 V2 字段 + V3 字段）。
    let mut static_field_names: Vec<&str> = vec![
        "first_mes",
        "mes_example",
        "alternate_greetings",
        "system_prompt",
        "post_history_instructions",
        "creator",
        "character_version",
    ];
    if is_v3 {
        static_field_names.extend_from_slice(&[
            "group_only_greetings",
            "creator_notes",
            "nickname",
        ]);
    }
    let mut static_layer = BTreeMap::new();
    for field in static_field_names {
        if field == "group_only_greetings" && !data.contains_key(field) {
            static_layer.insert(field.to_string(), Json::Array(Vec::new()));
            continue;
        }
        if let Some(v) = data.get(field) {
            let sanitized = sanitize_value(
                v,
                &format!("data.{field}"),
                &mut warnings,
                &mut skipped_items,
            );
            static_layer.insert(field.to_string(), sanitized);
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
        skipped_items.push(field.clone());
        warnings.push(ImportWarning {
            code: "IGNORED_RUNTIME_EXTENSION".to_string(),
            field,
            message: "v1 不运行第三方扩展/脚本，字段已剥离并记录".to_string(),
            ignored: true,
        });
    }

    // 缺失初值：开场白。
    let first_mes_missing = match data.get("first_mes") {
        Some(Json::String(text)) => text.trim().is_empty(),
        Some(_) => false,
        None => true,
    };
    if first_mes_missing && !data.contains_key("first_mes") {
        missing_initial_values.push("first_mes".to_string());
        warnings.push(ImportWarning {
            code: "MISSING_INITIAL_VALUE".to_string(),
            field: "data.first_mes".to_string(),
            message: "缺少开场白 first_mes，初始状态没有开场白锚点".to_string(),
            ignored: false,
        });
    }

    let card_id = if is_v3 {
        format!("card:st-v3:{name}")
    } else {
        format!("card:st-v2:{name}")
    };

    // 世界书（角色卡内嵌 character_book）。
    let mut lorebooks = Vec::new();
    let lore_count = match data.get("character_book") {
        Some(book) if !book.is_null() => {
            let entries_count = book
                .get("entries")
                .and_then(Json::as_array)
                .map_or(0, |entries| entries.len() as u32);
            if entries_count > 0 {
                let lore_json = convert_character_book(
                    &card_id,
                    book,
                    &mut warnings,
                    &mut skipped_items,
                    &mut converted_rules,
                    &mut conflicts,
                )?;
                let parsed = parse_lorebook(&lore_json).map_err(|errs| {
                    CardError::Validation(format!(
                        "character_book 归一化后校验失败：{}",
                        errs.join("；")
                    ))
                })?;
                lorebooks.push(parsed.to_json());
                record_lore_compat_notes(
                    &parsed.compat_notes,
                    "character_book",
                    &mut warnings,
                    &mut skipped_items,
                    &mut converted_rules,
                    &mut ignored_fields,
                );
            }
            entries_count
        }
        _ => 0,
    };

    // V3 assets 落盘（收集字节；远程 URL 不抓取）。
    if is_v3 {
        if let Some(list) = data.get("assets").and_then(Json::as_array) {
            let mut used_names = BTreeSet::new();
            for (index, item) in list.iter().enumerate() {
                if let Some(asset) = resolve_asset(
                    index,
                    item,
                    base_dir,
                    &mut used_names,
                    &mut warnings,
                    &mut skipped_items,
                ) {
                    resources.push(ResourceRecord {
                        name: asset.name.clone(),
                        kind: asset.kind.clone(),
                        source: asset.source.clone(),
                        sha256: asset.sha256.clone(),
                        bytes: asset.bytes.len(),
                    });
                    assets.push(asset);
                }
            }
        } else if data.contains_key("assets") {
            warnings.push(ImportWarning {
                code: "ASSETS_NOT_ARRAY".to_string(),
                field: "data.assets".to_string(),
                message: "data.assets 不是数组，已跳过".to_string(),
                ignored: true,
            });
            skipped_items.push("data.assets".to_string());
        }
    }

    let psychology = Json::object(vec![
        (
            "description",
            sanitize_value(
                data.get("description").unwrap_or(&Json::from("")),
                "data.description",
                &mut warnings,
                &mut skipped_items,
            ),
        ),
        (
            "personality",
            sanitize_value(
                data.get("personality").unwrap_or(&Json::from("")),
                "data.personality",
                &mut warnings,
                &mut skipped_items,
            ),
        ),
        (
            "scenario",
            sanitize_value(
                data.get("scenario").unwrap_or(&Json::from("")),
                "data.scenario",
                &mut warnings,
                &mut skipped_items,
            ),
        ),
    ]);
    let identity = Json::object(vec![("name", Json::from(name.clone())), ("age", age)]);
    let source_json = Json::object(vec![
        (
            "format",
            Json::from(if is_v3 {
                "chara_card_v3"
            } else {
                "chara_card_v2"
            }),
        ),
        (
            "spec_version",
            value.get("spec_version").cloned().unwrap_or(Json::Null),
        ),
    ]);
    let mut mapped = BTreeMap::new();
    mapped.insert("schema_version".to_string(), Json::from(1u32));
    mapped.insert("role_type".to_string(), Json::from("character"));
    mapped.insert("identity".to_string(), identity);
    mapped.insert("psychology".to_string(), psychology);
    mapped.insert("static_layer".to_string(), Json::Object(static_layer));
    mapped.insert(
        "tags".to_string(),
        data.get("tags")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new())),
    );
    mapped.insert("source".to_string(), source_json);
    if is_v3 && !assets.is_empty() {
        mapped.insert(
            "assets".to_string(),
            Json::Array(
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
                    .collect(),
            ),
        );
    }

    let mapped_entities = vec![format!("entity:{card_id}")];
    let report = ImportReport {
        card_id: card_id.clone(),
        kind: card_kind.to_string(),
        format_version: version.to_string(),
        source: source.to_string(),
        source_block,
        warnings,
        extracted_entities: 1,
        lore_count,
        requires_confirm: false,
        mapped_fields,
        mapped_entities,
        ignored_fields,
        converted_rules,
        skipped_items,
        conflicts,
        missing_initial_values,
        resources,
    };
    Ok(ImportedPackage {
        card_id,
        kind: card_kind.to_string(),
        format_version: version.to_string(),
        source: source.to_string(),
        source_block: report.source_block.clone(),
        card: Json::Object(mapped),
        lorebooks,
        assets,
        report,
    })
}

/// 剥离 `{{setvar}}` / `{{getvar}}` 等运行时变量宏（只剥离、不执行），返回剥离后的文本与宏名。
pub fn strip_runtime_macros(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut removed = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let inner = &after[..end];
        let trimmed = inner.trim();
        let lowered = trimmed.to_ascii_lowercase();
        let mut macro_name = None;
        for name in ["setvar", "getvar"] {
            if let Some(tail) = lowered.strip_prefix(name) {
                let boundary_ok = tail.is_empty() || tail.starts_with([':', '|', ' ', '\t', '\n']);
                if boundary_ok {
                    macro_name = Some(name.to_string());
                    break;
                }
            }
        }
        if let Some(name) = macro_name {
            removed.push(name);
        } else {
            out.push_str("{{");
            out.push_str(inner);
            out.push_str("}}");
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    (out, removed)
}

fn sanitize_value(
    value: &Json,
    field: &str,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
) -> Json {
    match value {
        Json::String(text) => {
            let (cleaned, removed) = strip_runtime_macros(text);
            if !removed.is_empty() {
                for name in removed {
                    skipped_items.push(field.to_string());
                    warnings.push(ImportWarning {
                        code: "STRIPPED_VARIABLE_MACRO".to_string(),
                        field: field.to_string(),
                        message: format!("已剥离运行时变量宏 {{{{{name}}}}}（不执行）"),
                        ignored: true,
                    });
                }
            }
            Json::from(cleaned)
        }
        Json::Array(items) => Json::Array(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    sanitize_value(item, &format!("{field}[{index}]"), warnings, skipped_items)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn record_lore_compat_notes(
    notes: &[world_lore::CompatNote],
    prefix: &str,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
    converted_rules: &mut Vec<RuleConversion>,
    ignored_fields: &mut Vec<String>,
) {
    for note in notes {
        let field = format!("{prefix}[{}].{}", note.entry_id, note.field);
        if note.ignored {
            ignored_fields.push(field.clone());
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "IGNORED_LORE_FIELD".to_string(),
                field,
                message: note.reason.clone(),
                ignored: true,
            });
        } else {
            converted_rules.push(RuleConversion {
                source_field: field,
                rule: note
                    .mapped_to
                    .clone()
                    .unwrap_or_else(|| note.reason.clone()),
                entry_id: Some(note.entry_id.clone()),
            });
        }
    }
}

fn strings_from_value(value: Option<&Json>) -> Vec<String> {
    match value {
        Some(Json::Array(items)) => items
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_string)
            .collect(),
        Some(Json::String(text)) => text
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// 拆网络平台原生关键词串：`_or_a@wb@b`（任一词命中）/ `_and_a@wb@b`（全部词命中）。
/// `_and_` 按微澜现有运行语义落到 `keys[0]` + `keysecondary` + `logic=AND_ALL`
/// （主词先命中、次级词全部命中才触发，结果等价）；
/// 不带前缀且不含 `@wb@` 时沿用 ST/Tavo 兼容形态（逗号分隔）。
fn parse_web_platform_keywords(
    value: Option<&Json>,
) -> (Vec<String>, Vec<String>, Option<&'static str>) {
    let Some(Json::String(text)) = value else {
        return (strings_from_value(value), Vec::new(), None);
    };
    let trimmed = text.trim();
    let (mode, body) = if let Some(rest) = trimmed.strip_prefix("_and_") {
        (Some("AND_ALL"), rest)
    } else if let Some(rest) = trimmed.strip_prefix("_or_") {
        (None, rest)
    } else {
        (None, trimmed)
    };
    let words: Vec<String> = if mode.is_some() || body.contains("@wb@") {
        body.split("@wb@")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        body.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    };
    match mode {
        Some(logic) if words.len() > 1 => {
            let mut iter = words.into_iter();
            let primary = iter.next().into_iter().collect();
            (primary, iter.collect(), Some(logic))
        }
        _ => (words, Vec::new(), None),
    }
}

/// 网络平台原生字段里微澜没有对应运行语义的（触发区域 / 注入位置 / 正则匹配）：
/// 按字段聚合各记一条 ignored 警告，既不静默丢字段，也不把告警刷成逐条。
fn push_unmapped_web_platform_warnings(
    raw_entries: &[(String, &Json)],
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
) {
    let count_present = |name: &str| -> usize {
        raw_entries
            .iter()
            .filter(|(_, item)| item.get(name).map(|v| !v.is_null()).unwrap_or(false))
            .count()
    };
    for (name, message) in [
        (
            "key_region",
            "网络平台 key_region（触发区域 1-7）微澜不区分触发来源，未映射",
        ),
        (
            "value_region",
            "网络平台 value_region（注入位置 1-7）微澜无提示词/前置词/后置词分段注入，未映射",
        ),
    ] {
        let count = count_present(name);
        if count > 0 {
            skipped_items.push(format!("entries[*].{name}"));
            warnings.push(ImportWarning {
                code: "UNMAPPED_WEB_PLATFORM_FIELD".to_string(),
                field: format!("entries[*].{name}"),
                message: format!("{message}（共 {count} 条）"),
                ignored: true,
            });
        }
    }
    let regex_count = raw_entries
        .iter()
        .filter(|(_, item)| item.get("match_type").and_then(Json::as_i64) == Some(3))
        .count();
    if regex_count > 0 {
        skipped_items.push("entries[*].match_type".to_string());
        warnings.push(ImportWarning {
            code: "UNMAPPED_WEB_PLATFORM_FIELD".to_string(),
            field: "entries[*].match_type".to_string(),
            message: format!(
                "网络平台 match_type=3（正则）微澜运行期不支持正则关键词，按普通关键词导入、不按正则执行（共 {regex_count} 条）"
            ),
            ignored: true,
        });
    }
}

fn convert_character_book(
    card_id: &str,
    book: &Json,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
    converted_rules: &mut Vec<RuleConversion>,
    conflicts: &mut Vec<String>,
) -> Result<Json, CardError> {
    let entries = book
        .get("entries")
        .and_then(Json::as_array)
        .ok_or_else(|| CardError::Validation("character_book.entries 必须是数组".to_string()))?;
    let mut normalized_entries = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for (index, item) in entries.iter().enumerate() {
        let entry = convert_worldinfo_entry(
            item,
            index,
            None,
            "character_book",
            &format!("character_book.entries[{index}]"),
            &mut seen_ids,
            warnings,
            skipped_items,
            converted_rules,
            conflicts,
        );
        normalized_entries.push(entry);
    }
    let lore_id = format!("{card_id}::character_book");
    Ok(Json::object(vec![
        ("schema_version", Json::from(1u32)),
        ("lore_id", Json::from(lore_id)),
        ("scope", Json::from("character")),
        ("entries", Json::Array(normalized_entries)),
    ]))
}

#[allow(clippy::too_many_arguments)]
fn convert_worldinfo_entry(
    item: &Json,
    index: usize,
    fallback_id: Option<&str>,
    namespace_prefix: &str,
    field_prefix: &str,
    seen_ids: &mut BTreeSet<String>,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
    converted_rules: &mut Vec<RuleConversion>,
    conflicts: &mut Vec<String>,
) -> Json {
    let mut entry_id = item
        .get("id")
        .map(json_to_id_string)
        .filter(|s| !s.is_empty())
        .or_else(|| fallback_id.map(str::to_string).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| format!("entry-{index}"));
    if !seen_ids.insert(entry_id.clone()) {
        let renamed = format!("{entry_id}-{index}");
        conflicts.push(format!(
            "{field_prefix}.id 重复：{entry_id} 已改名为 {renamed}"
        ));
        entry_id = renamed;
        seen_ids.insert(entry_id.clone());
    }
    let (keys, derived_secondary, derived_logic) = if item.get("keys").is_some() {
        (strings_from_value(item.get("keys")), Vec::new(), None)
    } else {
        parse_web_platform_keywords(item.get("key"))
    };
    let aliases = if item.get("aliases").is_some() {
        strings_from_value(item.get("aliases"))
    } else {
        Vec::new()
    };
    let mut keysecondary = if item.get("keysecondary").is_some() {
        strings_from_value(item.get("keysecondary"))
    } else {
        strings_from_value(item.get("secondary_keys"))
    };
    if keysecondary.is_empty() {
        keysecondary = derived_secondary;
    }
    let logic = if let Some(text) = item.get("logic").and_then(Json::as_str) {
        match text.trim().to_ascii_uppercase().as_str() {
            "AND_ALL" => Some("AND_ALL"),
            "AND_ANY" => Some("AND_ANY"),
            "NOT_ANY" => Some("NOT_ANY"),
            _ => None,
        }
    } else if let Some(code) = item.get("selectiveLogic").and_then(Json::as_i64) {
        match code {
            0 => Some("AND_ANY"),
            2 => Some("NOT_ANY"),
            3 => Some("AND_ALL"),
            _ => {
                warnings.push(ImportWarning {
                    code: "UNSUPPORTED_SELECTIVE_LOGIC".to_string(),
                    field: format!("{field_prefix}.selectiveLogic"),
                    message: "selectiveLogic=NOT_ALL 未支持，按 AND_ANY 导入".to_string(),
                    ignored: true,
                });
                None
            }
        }
    } else {
        derived_logic
    };
    let content = {
        // 标准字段 content 优先；网络平台原生条目用 value 承载正文。
        let mut raw = item
            .get("content")
            .and_then(Json::as_str)
            .or_else(|| item.get("value").and_then(Json::as_str))
            .unwrap_or_default();
        if raw.trim().is_empty() {
            // value_type=1 概率模式：正文在 value_configs 变体列表里，运行期加权未接，取首个非空变体并告警。
            if let Some(configs) = item.get("value_configs").and_then(Json::as_array) {
                if let Some(picked) = configs.iter().find_map(|config| {
                    config
                        .get("value")
                        .and_then(Json::as_str)
                        .map(str::trim)
                        .filter(|text| !text.is_empty())
                }) {
                    skipped_items.push(format!("{field_prefix}.value_configs"));
                    warnings.push(ImportWarning {
                        code: "VALUE_CONFIGS_PROBABILITY_MODE".to_string(),
                        field: format!("{field_prefix}.value_configs"),
                        message: format!(
                            "网络平台 value_type=1 概率模式（{} 个变体）运行期加权未接，正文取首个变体，其余 {} 个变体未导入",
                            configs.len(),
                            configs.len().saturating_sub(1)
                        ),
                        ignored: true,
                    });
                    raw = picked;
                }
            }
        }
        let (cleaned, removed) = strip_runtime_macros(raw);
        if !removed.is_empty() {
            for name in removed {
                skipped_items.push(format!("{field_prefix}.content"));
                warnings.push(ImportWarning {
                    code: "STRIPPED_VARIABLE_MACRO".to_string(),
                    field: format!("{field_prefix}.content"),
                    message: format!("已剥离运行时变量宏 {{{{{name}}}}}（不执行）"),
                    ignored: true,
                });
            }
        }
        cleaned
    };
    let priority = item
        .get("priority")
        .or_else(|| item.get("order"))
        .or_else(|| item.get("insertion_order"))
        .or_else(|| item.get("sort"))
        .and_then(Json::as_i64)
        .unwrap_or(0)
        .clamp(-1000, 1000);
    let constant = item
        .get("constant")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let disabled = item.get("disable").and_then(Json::as_bool).unwrap_or(false)
        || item.get("enabled").and_then(Json::as_bool) == Some(false)
        || item.get("enable").and_then(Json::as_bool) == Some(false);
    let mut conditions = BTreeMap::new();
    if constant {
        conditions.insert("constant".to_string(), Json::Bool(true));
    }
    if disabled {
        conditions.insert("enabled".to_string(), Json::Bool(false));
    }
    let mut entry = BTreeMap::new();
    entry.insert("id".to_string(), Json::from(entry_id.clone()));
    entry.insert(
        "keys".to_string(),
        Json::Array(keys.into_iter().map(Json::from).collect()),
    );
    entry.insert(
        "aliases".to_string(),
        Json::Array(aliases.into_iter().map(Json::from).collect()),
    );
    if !keysecondary.is_empty() {
        entry.insert(
            "keysecondary".to_string(),
            Json::Array(keysecondary.into_iter().map(Json::from).collect()),
        );
    }
    if let Some(logic) = logic {
        entry.insert("logic".to_string(), Json::from(logic));
    }
    entry.insert("conditions".to_string(), Json::Object(conditions));
    entry.insert("priority".to_string(), Json::from(priority));
    entry.insert("content".to_string(), Json::from(content));
    entry.insert(
        "namespace".to_string(),
        Json::from(format!("{namespace_prefix}::{entry_id}")),
    );

    // 递归：支持微澜形态的 recursion 或 ST 的 exclude_recursion/prevent_recursion/max_recursion。
    if let Some(recursion) = item.get("recursion") {
        entry.insert("recursion".to_string(), recursion.clone());
    } else {
        let exclude = item
            .get("exclude_recursion")
            .and_then(Json::as_bool)
            .unwrap_or(false)
            || item
                .get("prevent_recursion")
                .and_then(Json::as_bool)
                .unwrap_or(false);
        if item.get("exclude_recursion").is_some()
            || item.get("prevent_recursion").is_some()
            || item.get("max_recursion").is_some()
        {
            let max_hops = item
                .get("max_recursion")
                .and_then(Json::as_i64)
                .unwrap_or(2)
                .clamp(0, 2);
            entry.insert(
                "recursion".to_string(),
                Json::object(vec![
                    ("enabled", Json::from(!exclude)),
                    ("max_hops", Json::from(max_hops)),
                ]),
            );
        }
    }

    // 时效：微澜 timed 或 ST 顶层 sticky/cooldown/delay。
    if let Some(timed) = item.get("timed") {
        entry.insert("timed".to_string(), timed.clone());
    } else if item.get("sticky").is_some()
        || item.get("cooldown").is_some()
        || item.get("delay").is_some()
    {
        let read = |name: &str| item.get(name).and_then(Json::as_i64).unwrap_or(0).max(0);
        entry.insert(
            "timed".to_string(),
            Json::object(vec![
                ("sticky", Json::from(read("sticky"))),
                ("cooldown", Json::from(read("cooldown"))),
                ("delay", Json::from(read("delay"))),
            ]),
        );
    }

    // 源数据里的 group 是界面展示分组；标准 group 只承接它，
    // 绝不能回退写入运行期互斥组 inclusion_group。
    let display_group = item
        .get("group")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(group) = display_group {
        entry.insert("group".to_string(), Json::from(group.to_string()));
    }
    let inclusion_group = item
        .get("inclusion_group")
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(group) = inclusion_group {
        entry.insert("inclusion_group".to_string(), Json::from(group.to_string()));
    }

    if let Some(probability) = item.get("probability") {
        let use_probability = item
            .get("useProbability")
            .and_then(Json::as_bool)
            .unwrap_or(true);
        if use_probability {
            if let Some(raw) = probability.as_f64() {
                let normalized = if raw > 1.0 { raw / 100.0 } else { raw };
                if (0.0..=1.0).contains(&normalized) {
                    if let Some(number) = Json::from_f64(normalized) {
                        entry.insert("probability".to_string(), number);
                    }
                }
            }
            converted_rules.push(RuleConversion {
                source_field: format!("{field_prefix}.probability"),
                rule: "probability → world_rng(seed + turn_id + lore_id) 确定性掷骰（0..1）"
                    .to_string(),
                entry_id: Some(entry_id.clone()),
            });
        }
    }

    if let Some(position) = item.get("position") {
        let text = json_to_id_string(position);
        if !text.is_empty() {
            entry.insert("position".to_string(), Json::from(text));
        }
    }
    if let Some(depth) = item.get("depth").and_then(Json::as_i64) {
        if depth >= 0 {
            entry.insert("depth".to_string(), Json::from(depth));
        }
    }
    if item.get("regex_keys").and_then(Json::as_bool) == Some(true) {
        entry.insert("regex_keys".to_string(), Json::Bool(true));
    }
    Json::Object(entry)
}

fn json_to_id_string(value: &Json) -> String {
    match value {
        Json::String(text) => text.trim().to_string(),
        Json::Number(number) => number
            .as_u64()
            .map(|n| n.to_string())
            .or_else(|| number.as_i64().map(|n| n.to_string()))
            .unwrap_or_else(|| number.as_f64().to_string()),
        _ => String::new(),
    }
}

fn sanitize_file_name(raw: &str) -> Option<String> {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('.');
    if base.is_empty() || base == "." || base == ".." {
        return None;
    }
    let mut out = String::new();
    for ch in base.chars() {
        if ch.is_control() || matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '/' | '\\') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let out = out.trim_matches('.').trim().to_string();
    if out.is_empty() { None } else { Some(out) }
}

fn unique_asset_name(raw: String, used: &mut BTreeSet<String>) -> String {
    if used.insert(raw.clone()) {
        return raw;
    }
    let (stem, ext) = match raw.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (raw.clone(), String::new()),
    };
    let mut index = 2;
    loop {
        let candidate = format!("{stem}_{index}{ext}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        index += 1;
    }
}

fn resolve_asset(
    index: usize,
    item: &Json,
    base_dir: Option<&Path>,
    used_names: &mut BTreeSet<String>,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
) -> Option<AssetPayload> {
    let field = format!("data.assets[{index}]");
    let kind = item
        .get("type")
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("asset")
        .to_string();
    let declared_name = item.get("name").and_then(Json::as_str).unwrap_or("");
    let declared_ext = item.get("ext").and_then(Json::as_str).unwrap_or("");
    let Some(uri) = item.get("uri").and_then(Json::as_str) else {
        skipped_items.push(field.clone());
        warnings.push(ImportWarning {
            code: "ASSET_URI_MISSING".to_string(),
            field,
            message: "V3 资产缺少 uri，已跳过".to_string(),
            ignored: true,
        });
        return None;
    };

    let (bytes, source, default_name) = if let Some(rest) = uri.strip_prefix("data:") {
        let Some((meta, payload)) = rest.split_once(',') else {
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "ASSET_DATA_URI_UNSUPPORTED".to_string(),
                field,
                message: "data URI 缺少逗号分隔，已跳过".to_string(),
                ignored: true,
            });
            return None;
        };
        if !meta.ends_with(";base64") {
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "ASSET_DATA_URI_UNSUPPORTED".to_string(),
                field,
                message: "data URI 不是 base64 编码，已跳过".to_string(),
                ignored: true,
            });
            return None;
        }
        let mime = meta.trim_end_matches(";base64");
        let ext = match mime {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            _ => "bin",
        };
        let decoded = match decode_base64(payload) {
            Ok(bytes) => bytes,
            Err(err) => {
                skipped_items.push(field.clone());
                warnings.push(ImportWarning {
                    code: "ASSET_BASE64_INVALID".to_string(),
                    field,
                    message: format!("data URI 的 base64 解码失败：{err}"),
                    ignored: true,
                });
                return None;
            }
        };
        (decoded, format!("data:{mime}"), format!("{kind}.{ext}"))
    } else if uri.starts_with("http://") || uri.starts_with("https://") {
        skipped_items.push(field.clone());
        warnings.push(ImportWarning {
            code: "ASSET_REMOTE_NOT_FETCHED".to_string(),
            field,
            message: "远程 URL 资源不在导入时抓取，已跳过并记录".to_string(),
            ignored: true,
        });
        return None;
    } else {
        let relative = uri.strip_prefix("embeded://").unwrap_or(uri);
        let relative_path = Path::new(relative);
        let traversal = relative_path.is_absolute()
            || relative_path.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            });
        if traversal {
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "ASSET_PATH_REJECTED".to_string(),
                field,
                message: "资产路径越界（绝对路径或包含 ..），已跳过".to_string(),
                ignored: true,
            });
            return None;
        }
        let Some(base) = base_dir else {
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "ASSET_SOURCE_MISSING".to_string(),
                field,
                message: "资产引用本地相对路径，但导入源没有可用的基础目录，已跳过".to_string(),
                ignored: true,
            });
            return None;
        };
        let mut candidates = vec![base.join(relative_path)];
        if uri.starts_with("embeded://") {
            candidates.push(base.join("assets").join(relative_path));
        }
        let found = candidates.into_iter().find(|path| path.is_file());
        let Some(path) = found else {
            skipped_items.push(field.clone());
            warnings.push(ImportWarning {
                code: "ASSET_SOURCE_MISSING".to_string(),
                field,
                message: "资产引用的本地文件不存在，已跳过".to_string(),
                ignored: true,
            });
            return None;
        };
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(_) => {
                skipped_items.push(field.clone());
                warnings.push(ImportWarning {
                    code: "ASSET_SOURCE_MISSING".to_string(),
                    field,
                    message: "资产引用的本地文件无法读取，已跳过".to_string(),
                    ignored: true,
                });
                return None;
            }
        };
        let default_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{kind}.bin"));
        (data, format!("file:{relative}"), default_name)
    };

    let mut name_source = if declared_name.trim().is_empty() {
        default_name
    } else {
        declared_name.to_string()
    };
    if !declared_ext.trim().is_empty() && !name_source.contains('.') {
        name_source.push('.');
        name_source.push_str(declared_ext.trim().trim_start_matches('.'));
    }
    let name = sanitize_file_name(&name_source).unwrap_or_else(|| format!("{kind}_{index}.bin"));
    let name = unique_asset_name(name, used_names);
    let sha256 = sha256_hex(&bytes);
    Some(AssetPayload {
        name,
        kind,
        bytes,
        sha256,
        source,
    })
}

/// 把 SillyTavern V2 JSON 角色卡归一化为 `EntityCard` JSON（M0 兼容入口；行为与 M0 冻结一致）。
pub fn import_st_card_v2(value: &Json) -> Result<(Json, ImportReport), String> {
    let package = import_card_value(value, "json", None, None).map_err(|err| err.to_string())?;
    if package.kind != "character_card_v2" {
        return Err("不是 chara_card_v2 角色卡".to_string());
    }
    Ok((package.card, package.report))
}

/// 识别独立世界书格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LorebookFormat {
    /// 微澜 `lore-entry.v1.json`（含 `lore_id` + `scope` + `entries`）。
    WeilanLoreEntry,
    /// SillyTavern / Tavo World Info JSON（`entries` 为对象或数组）。
    StWorldInfo,
    /// 网络平台世界书裸数组（默认导出外壳）。
    WebPlatformArray,
    /// 网络平台世界书整包对象（含 `world_book` 数组）。
    WebPlatformPackage,
}

/// 自动识别并归一化独立世界书 JSON。
pub fn import_lorebook_bytes(bytes: &[u8]) -> Result<ImportedPackage, CardError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| CardError::Validation("世界书 JSON 不是合法 UTF-8".to_string()))?;
    let value = world_core::json::parse_str(text)
        .map_err(|err| CardError::Validation(format!("世界书 JSON 解析失败：{err}")))?;
    import_lorebook_value(&value)
}

/// 从文件路径导入独立世界书 JSON。
pub fn import_lorebook_from_path(path: &Path) -> Result<ImportedPackage, CardError> {
    let bytes =
        std::fs::read(path).map_err(|err| CardError::Io(format!("读取世界书文件失败：{err}")))?;
    import_lorebook_bytes(&bytes)
}

/// 识别世界书格式。
pub fn detect_lorebook_format(value: &Json) -> Option<LorebookFormat> {
    if value.is_array() {
        return Some(LorebookFormat::WebPlatformArray);
    }
    if value.get("world_book").is_some_and(Json::is_array) {
        return Some(LorebookFormat::WebPlatformPackage);
    }
    if value.get("lore_id").is_some()
        && value.get("scope").is_some()
        && value.get("entries").is_some()
    {
        return Some(LorebookFormat::WeilanLoreEntry);
    }
    match value.get("entries") {
        Some(Json::Object(_)) | Some(Json::Array(_)) => Some(LorebookFormat::StWorldInfo),
        _ => None,
    }
}

/// 按识别结果归一化为微澜 LoreEntry JSON 并生成导入报告。
pub fn import_lorebook_value(value: &Json) -> Result<ImportedPackage, CardError> {
    let format = detect_lorebook_format(value).ok_or_else(|| CardError::UnsupportedFormat {
        kind: "unknown_lorebook".to_string(),
        reason: "不是可识别的世界书 JSON（缺少 lore_id/scope/entries 或 entries）".to_string(),
    })?;
    let mut warnings = Vec::new();
    let mut ignored_fields = Vec::new();
    let mut skipped_items = Vec::new();
    let mut converted_rules = Vec::new();
    let mut conflicts = Vec::new();
    let mut mapped_fields = Vec::new();
    let mut mapped_entities = Vec::new();

    let (normalized, format_version, lore_id, entries_len) = match format {
        LorebookFormat::WeilanLoreEntry => {
            let book = parse_lorebook(value).map_err(|errs| {
                CardError::Validation(format!(
                    "世界书未通过 lore-entry.v1 校验：{}",
                    errs.join("；")
                ))
            })?;
            let normalized = book.to_json();
            mapped_fields.extend(
                ["lore_id", "scope", "entries"]
                    .iter()
                    .map(|s| s.to_string()),
            );
            if book.entries.iter().any(|entry| entry.group.is_some()) {
                mapped_fields.push("group".to_string());
            }
            if book
                .entries
                .iter()
                .any(|entry| entry.inclusion_group.is_some())
            {
                mapped_fields.push("inclusion_group".to_string());
            }
            for entry in &book.entries {
                mapped_entities.push(format!("lore_entry:{}", entry.id));
            }
            (
                normalized,
                "lore-entry-v1".to_string(),
                book.lore_id.clone(),
                book.entries.len(),
            )
        }
        LorebookFormat::StWorldInfo => {
            let (normalized, lore_id) = convert_st_world_info(
                value,
                &mut warnings,
                &mut skipped_items,
                &mut converted_rules,
                &mut conflicts,
                &mut mapped_fields,
            )?;
            let book = parse_lorebook(&normalized).map_err(|errs| {
                CardError::Validation(format!(
                    "SillyTavern 世界书归一化后校验失败：{}",
                    errs.join("；")
                ))
            })?;
            let normalized = book.to_json();
            for entry in &book.entries {
                mapped_entities.push(format!("lore_entry:{}", entry.id));
            }
            (
                normalized,
                "st-worldinfo".to_string(),
                lore_id,
                book.entries.len(),
            )
        }
        LorebookFormat::WebPlatformArray | LorebookFormat::WebPlatformPackage => {
            let (normalized, lore_id) = convert_web_platform_book(
                value,
                &mut warnings,
                &mut skipped_items,
                &mut converted_rules,
                &mut conflicts,
                &mut mapped_fields,
            )?;
            let book = parse_lorebook(&normalized).map_err(|errs| {
                CardError::Validation(format!(
                    "网络平台世界书归一化后校验失败：{}",
                    errs.join("；")
                ))
            })?;
            let normalized = book.to_json();
            for entry in &book.entries {
                mapped_entities.push(format!("lore_entry:{}", entry.id));
            }
            (
                normalized,
                "web-platform-book".to_string(),
                lore_id,
                book.entries.len(),
            )
        }
    };

    let book = parse_lorebook(&normalized).map_err(|errs| {
        CardError::Validation(format!("世界书归一化结果校验失败：{}", errs.join("；")))
    })?;
    record_lore_compat_notes(
        &book.compat_notes,
        &format!("lore:{}", book.lore_id),
        &mut warnings,
        &mut skipped_items,
        &mut converted_rules,
        &mut ignored_fields,
    );

    let card_id = format!("lorebook:{lore_id}");
    let report = ImportReport {
        card_id: card_id.clone(),
        kind: "lorebook".to_string(),
        format_version: format_version.clone(),
        source: "json".to_string(),
        source_block: None,
        warnings,
        extracted_entities: entries_len as u32,
        lore_count: entries_len as u32,
        requires_confirm: false,
        mapped_fields,
        mapped_entities,
        ignored_fields,
        converted_rules,
        skipped_items,
        conflicts,
        missing_initial_values: Vec::new(),
        resources: Vec::new(),
    };
    Ok(ImportedPackage {
        card_id,
        kind: "lorebook".to_string(),
        format_version,
        source: "json".to_string(),
        source_block: None,
        card: Json::object(vec![
            ("schema_version", Json::from(1u32)),
            ("role_type", Json::from("lorebook")),
            ("lore_id", Json::from(lore_id)),
        ]),
        lorebooks: vec![book.to_json()],
        assets: Vec::new(),
        report,
    })
}

fn convert_st_world_info(
    value: &Json,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
    converted_rules: &mut Vec<RuleConversion>,
    conflicts: &mut Vec<String>,
    mapped_fields: &mut Vec<String>,
) -> Result<(Json, String), CardError> {
    let lore_id = value
        .get("lore_id")
        .and_then(Json::as_str)
        .or_else(|| value.get("name").and_then(Json::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("st-worldbook")
        .to_string();
    let scope = value.get("scope").and_then(Json::as_str).unwrap_or("world");
    let raw_entries: Vec<(String, &Json)> = match value.get("entries") {
        Some(Json::Object(map)) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Some(Json::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let key = item
                    .get("id")
                    .map(json_to_id_string)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| (index + 1).to_string());
                (key, item)
            })
            .collect(),
        _ => {
            return Err(CardError::Validation(
                "SillyTavern 世界书 entries 必须是对象或数组".to_string(),
            ));
        }
    };
    mapped_fields.push("entries".to_string());
    mapped_fields.push("keys/aliases".to_string());
    let mut seen_ids = BTreeSet::new();
    let mut entries = Vec::new();
    for (raw_key, item) in &raw_entries {
        let fallback_id = match value.get("entries") {
            Some(Json::Object(_)) => Some(raw_key.as_str()),
            _ => None,
        };
        let entry = convert_worldinfo_entry(
            item,
            entries.len(),
            fallback_id,
            &lore_id,
            &format!("entries[{raw_key}]"),
            &mut seen_ids,
            warnings,
            skipped_items,
            converted_rules,
            conflicts,
        );
        entries.push(entry);
    }
    push_unmapped_web_platform_warnings(&raw_entries, warnings, skipped_items);
    if entries.iter().any(|entry| entry.get("group").is_some()) {
        mapped_fields.push("group".to_string());
    }
    if entries
        .iter()
        .any(|entry| entry.get("inclusion_group").is_some())
    {
        mapped_fields.push("inclusion_group".to_string());
    }
    let normalized = Json::object(vec![
        ("schema_version", Json::from(1u32)),
        ("lore_id", Json::from(lore_id.clone())),
        ("scope", Json::from(scope.to_string())),
        ("entries", Json::Array(entries)),
    ]);
    Ok((normalized, lore_id))
}

/// 网络平台世界书（裸数组 / 整包 `world_book`）：标准条目优先原样校验，保留 group 等字段；
/// 若条目是 ST/Tavo 兼容形态，再回退到 ST World Info 转换。
fn convert_web_platform_book(
    value: &Json,
    warnings: &mut Vec<ImportWarning>,
    skipped_items: &mut Vec<String>,
    converted_rules: &mut Vec<RuleConversion>,
    conflicts: &mut Vec<String>,
    mapped_fields: &mut Vec<String>,
) -> Result<(Json, String), CardError> {
    let entries = if let Some(items) = value.as_array() {
        items.clone()
    } else {
        value
            .get("world_book")
            .and_then(Json::as_array)
            .cloned()
            .ok_or_else(|| {
                CardError::Validation("网络平台世界书缺少 world_book 数组".to_string())
            })?
    };
    if entries.is_empty() {
        return Err(CardError::Validation(
            "网络平台世界书 entries 不能为空".to_string(),
        ));
    }
    let scope = value
        .get("scope")
        .and_then(Json::as_str)
        .filter(|scope| !scope.trim().is_empty())
        .unwrap_or("world")
        .to_string();
    let explicit_id = value
        .get("lore_id")
        .or_else(|| value.get("name"))
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);
    let lore_id = explicit_id.unwrap_or_else(|| {
        let digest = sha256_hex(Json::Array(entries.clone()).to_json_string().as_bytes());
        format!("web-book-{}", &digest[..10])
    });
    mapped_fields.push("entries".to_string());
    mapped_fields.push("keys/aliases".to_string());

    let wrapped = Json::object(vec![
        ("schema_version", Json::from(1u32)),
        ("lore_id", Json::from(lore_id.clone())),
        ("scope", Json::from(scope.clone())),
        ("entries", Json::Array(entries.clone())),
    ]);
    if let Ok(book) = parse_lorebook(&wrapped) {
        if book.entries.iter().any(|entry| entry.group.is_some()) {
            mapped_fields.push("group".to_string());
        }
        if book
            .entries
            .iter()
            .any(|entry| entry.inclusion_group.is_some())
        {
            mapped_fields.push("inclusion_group".to_string());
        }
        return Ok((book.to_json(), lore_id));
    }

    // 兼容网络平台里直接粘贴的 ST/Tavo 形态条目（key 为逗号串、disable 等）。
    let synthetic = Json::object(vec![
        ("name", Json::from(lore_id.clone())),
        ("scope", Json::from(scope)),
        ("entries", Json::Array(entries)),
    ]);
    convert_st_world_info(
        &synthetic,
        warnings,
        skipped_items,
        converted_rules,
        conflicts,
        mapped_fields,
    )
}

// ---------------------------------------------------------------------------
// DOT 预览（M0 保留）
// ---------------------------------------------------------------------------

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
        assert_eq!(report.unexplained_warnings(), 0);
    }

    #[test]
    fn previews_dot_fixture() {
        let preview = preview_dot(include_str!("../../../../spec/fixtures/import/sample.dot"))
            .expect("DOT 预览应成功");
        assert_eq!(preview.nodes, vec!["npc", "player"]);
        assert_eq!(preview.edges.len(), 2);
        assert_eq!(preview.edges[0].label.as_deref(), Some("信任"));
    }

    #[test]
    fn strips_variable_macros_without_executing() {
        let (cleaned, removed) = strip_runtime_macros(
            "你好 {{setvar::好感度::1}}，这是 {{getvar::好感度}} 值；{{random::a::b}} 保留",
        );
        assert_eq!(cleaned, "你好 ，这是  值；{{random::a::b}} 保留");
        assert_eq!(removed, vec!["setvar".to_string(), "getvar".to_string()]);
    }

    #[test]
    fn v1_card_is_rejected_with_upgrade_hint() {
        let v1 = parse_str(r#"{"name":"旧卡","description":"旧格式","first_mes":"你好"}"#).unwrap();
        let err = import_package(v1.to_json_string().as_bytes()).expect_err("V1 不能伪装成功");
        match &err {
            CardError::UnsupportedFormat { kind, reason } => {
                assert_eq!(kind, "chara_card_v1");
                assert!(reason.contains("建议升级到 V2/V3"));
            }
            other => panic!("错误类型不对：{other:?}"),
        }
        let declared =
            parse_str(r#"{"spec":"chara_card_v1","spec_version":"1.0","name":"旧卡"}"#).unwrap();
        let err = import_package(declared.to_json_string().as_bytes())
            .expect_err("显式声明 V1 也不能伪装成功");
        match &err {
            CardError::UnsupportedFormat { kind, reason } => {
                assert_eq!(kind, "chara_card_v1");
                assert!(reason.contains("建议升级到 V2/V3"));
            }
            other => panic!("错误类型不对：{other:?}"),
        }
    }

    #[test]
    fn v3_json_imports_assets_and_group_only_greetings() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join("spec/fixtures/import/st-card-v3.json");
        let package = import_package_from_path(&fixture).expect("V3 JSON 导入应成功");
        assert_eq!(package.card_id, "card:st-v3:白露");
        assert_eq!(package.format_version, "v3");
        assert_eq!(package.source, "json");
        let static_layer = package
            .card
            .get("static_layer")
            .and_then(Json::as_object)
            .expect("static_layer");
        let greetings = static_layer
            .get("group_only_greetings")
            .and_then(Json::as_array)
            .expect("group_only_greetings 不丢");
        assert_eq!(greetings.len(), 1);
        assert!(package.assets.iter().any(|a| a.name == "icon.png"));
        assert!(package.assets.iter().any(|a| a.name == "emblem.bin"));
        assert!(
            package
                .report
                .mapped_fields
                .contains(&"data.assets".to_string())
        );
        assert!(
            package
                .report
                .mapped_fields
                .contains(&"data.group_only_greetings".to_string())
        );
        assert_eq!(package.report.resources.len(), package.assets.len());
        assert_eq!(package.report.unexplained_warnings(), 0);
    }

    #[test]
    fn v2_png_matches_v2_json() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        let json_pkg = import_package_from_path(&dir.join("st-card-v2.json")).expect("JSON");
        let png_pkg = import_package_from_path(&dir.join("st-card-v2.png")).expect("PNG");
        assert_eq!(json_pkg.card, png_pkg.card);
        assert_eq!(json_pkg.card_id, png_pkg.card_id);
        assert_eq!(json_pkg.kind, png_pkg.kind);
        assert_eq!(png_pkg.source, "png:tEXt:chara");
        assert!(png_pkg.assets.iter().any(|a| a.name == "card.png"));
        let json_warnings: Vec<(String, String)> = json_pkg
            .report
            .warnings
            .iter()
            .map(|w| (w.code.clone(), w.field.clone()))
            .collect();
        let png_warnings: Vec<(String, String)> = png_pkg
            .report
            .warnings
            .iter()
            .map(|w| (w.code.clone(), w.field.clone()))
            .collect();
        assert_eq!(json_warnings, png_warnings);
    }

    #[test]
    fn v3_png_prefers_ccv3_block() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        let png_pkg = import_package_from_path(&dir.join("st-card-v3-dual.png")).expect("PNG");
        assert_eq!(png_pkg.format_version, "v3");
        assert_eq!(png_pkg.source_block.as_deref(), Some("ccv3"));
        assert_eq!(png_pkg.card_id, "card:st-v3:白露");
        assert!(
            png_pkg
                .report
                .warnings
                .iter()
                .any(|w| w.code == "PNG_CHARA_SUPERSEDED_BY_CCV3")
        );
    }

    #[test]
    fn st_worldinfo_fixture_imports_with_compat_report() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        let pkg = import_lorebook_from_path(&dir.join("lorebook-st.json")).expect("ST 世界书");
        assert_eq!(pkg.kind, "lorebook");
        assert_eq!(pkg.format_version, "st-worldinfo");
        assert_eq!(pkg.lorebooks.len(), 1);
        assert!(
            pkg.report
                .converted_rules
                .iter()
                .any(|r| r.source_field.ends_with(".recursion"))
        );
        for field in ["timed", "probability"] {
            assert!(
                pkg.report
                    .converted_rules
                    .iter()
                    .any(|r| r.source_field.ends_with(&format!(".{field}"))),
                "缺少已转规则：{field}"
            );
        }
        assert!(
            pkg.report.mapped_fields.iter().any(|f| f == "group"),
            "源 group 应映射到展示分组标准字段"
        );
        let book = world_lore::parse_lorebook(&pkg.lorebooks[0]).expect("归一化 ST 世界书可解析");
        assert_eq!(book.entries[0].group.as_deref(), Some("tide-group"));
        assert_eq!(
            book.entries[0].inclusion_group, None,
            "源 group 不得写入运行期包含组"
        );
        assert_eq!(book.entries[1].group, None, "空 group 归入未分组");
        assert!(
            pkg.report
                .warnings
                .iter()
                .any(|w| w.code == "IGNORED_LORE_FIELD")
        );
        assert_eq!(pkg.report.unexplained_warnings(), 0);
    }

    #[test]
    fn weilan_lorebook_fixture_imports() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        let pkg = import_lorebook_from_path(&dir.join("lorebook-weilan.json")).expect("微澜世界书");
        assert_eq!(pkg.format_version, "lore-entry-v1");
        assert_eq!(pkg.card_id, "lorebook:lore-m1-tide");
        assert_eq!(pkg.report.unexplained_warnings(), 0);
    }

    #[test]
    fn display_group_and_inclusion_group_import_separately() {
        let raw = parse_str(
            r#"{"name":"group-book","entries":{
              "0":{"uid":0,"key":["潮汐"],"content":"只有展示分组","group":"场景/潮汐"},
              "1":{"uid":1,"key":["潮汐"],"content":"只有运行包含组","inclusion_group":"tide-mutex"},
              "2":{"uid":2,"key":["潮汐"],"content":"两者都有","group":"场景/港区","inclusion_group":"tide-mutex"}
            }}"#,
        )
        .expect("json");
        let pkg = import_lorebook_value(&raw).expect("ST 世界书导入");
        let book = world_lore::parse_lorebook(&pkg.lorebooks[0]).expect("归一化世界书");
        assert_eq!(book.entries[0].group.as_deref(), Some("场景/潮汐"));
        assert_eq!(book.entries[0].inclusion_group, None);
        assert_eq!(book.entries[1].group, None);
        assert_eq!(
            book.entries[1].inclusion_group.as_deref(),
            Some("tide-mutex")
        );
        assert_eq!(book.entries[2].group.as_deref(), Some("场景/港区"));
        assert_eq!(
            book.entries[2].inclusion_group.as_deref(),
            Some("tide-mutex")
        );
    }

    #[test]
    fn v02_fix_05_regex_keys_reported_ignored_and_keysecondary_mapped() {
        let raw = parse_str(
            r#"{"lore_id":"lore-rx","scope":"world","entries":[
              {"id":"rx","keys":["潮汐"],"regex_keys":true,"content":"正则条目不参与匹配"},
              {"id":"sec","keys":["潮汐"],"keysecondary":["灯塔"],"logic":"AND_ALL","content":"次级词条目"}
            ]}"#,
        )
        .expect("json");
        let pkg = import_lorebook_value(&raw).expect("librebook 导入应成功");
        assert!(
            pkg.report
                .ignored_fields
                .iter()
                .any(|field| field == "lore:lore-rx[rx].regex_keys"),
            "regex_keys=true 必须进入 ignored 报告：{:?}",
            pkg.report.ignored_fields
        );
        assert!(
            pkg.report
                .warnings
                .iter()
                .any(|w| w.code == "IGNORED_LORE_FIELD"
                    && w.ignored
                    && w.field.ends_with("[rx].regex_keys")),
            "应生成 IGNORED_LORE_FIELD 警告：{:?}",
            pkg.report.warnings
        );
        let book = world_lore::parse_lorebook(pkg.lorebooks.first().expect("归一化世界书"))
            .expect("世界书解析");
        let sec = book
            .entries
            .iter()
            .find(|e| e.id == "sec")
            .expect("sec 条目");
        assert_eq!(sec.keysecondary, vec!["灯塔".to_string()]);
        assert_eq!(sec.logic, world_lore::SecondaryLogic::AndAll);
        assert!(sec.aliases.is_empty(), "次级词不得再被塞进别名");
    }

    #[test]
    fn world_card_fixture_imports_as_world_kind() {
        let pkg = import_package(include_bytes!(
            "../../../../spec/fixtures/world-card.v1.json"
        ))
        .expect("微澜世界卡");
        assert_eq!(pkg.kind, "world");
        assert_eq!(pkg.card_id, "world:canglan-001");
        assert_eq!(pkg.format_version, "world-card-v1");
        assert!(pkg.lorebooks.is_empty());
        assert_eq!(pkg.report.kind, "world");
        assert_eq!(pkg.report.extracted_entities, 1);
        assert_eq!(pkg.report.unexplained_warnings(), 0);
        assert_eq!(
            pkg.card
                .get("identity")
                .and_then(|v| v.get("name"))
                .and_then(Json::as_str),
            Some("苍蓝大陆·落难滩")
        );
        assert_eq!(
            pkg.card.get("world_id").and_then(Json::as_str),
            Some("canglan-001")
        );
        assert_eq!(
            pkg.card.get("role_type").and_then(Json::as_str),
            Some("world")
        );
    }

    #[test]
    fn world_card_validation_reports_missing_fields() {
        let err = import_package(r#"{"type":"world","name":"缺字段"}"#.as_bytes()).unwrap_err();
        assert!(matches!(err, CardError::Validation(_)), "{err:?}");
        let text = err.to_string();
        for field in ["world_id", "mode", "ruleset", "initial_state"] {
            assert!(text.contains(field), "缺少字段提示：{field} / {text}");
        }
    }

    #[test]
    fn world_book_mcp_exports_and_yongsheng_fixture_import_deterministically() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        for (file, expected_kind, expected_version, expected_card_id) in [
            (
                "world-book-mcp-card-v2.json",
                "character_card_v2",
                "v2",
                "card:st-v2:闻溪",
            ),
            (
                "world-book-mcp-card-v3.json",
                "character_card_v3",
                "v3",
                "card:st-v3:闻溪",
            ),
            (
                "yongsheng-compat-card.json",
                "character_card_v3",
                "v3",
                "card:st-v3:修真世界模拟器（脱敏夹具）",
            ),
        ] {
            let bytes = std::fs::read(dir.join(file)).expect("读取外部导出兼容夹具");
            let pkg = import_package(&bytes).expect("V2/V3 兼容夹具应可导入");
            assert_eq!(pkg.kind, expected_kind, "{file}");
            assert_eq!(pkg.format_version, expected_version, "{file}");
            assert_eq!(pkg.card_id, expected_card_id, "{file}");
            assert_eq!(pkg.lorebooks.len(), 1, "{file} 内嵌世界书应保留");
            assert_eq!(pkg.report.unexplained_warnings(), 0, "{file}");
            let again = import_package(&bytes).expect("重复导入");
            assert_eq!(pkg, again, "{file} 同输入同输出");
        }

        // 独立世界书：Tavo 形态（entries 为 uid 字典、key 为逗号串）走 ST World Info 兼容转换。
        let lorebook_bytes =
            std::fs::read(dir.join("world-book-mcp-lorebook.json")).expect("读取外部世界书夹具");
        let first = import_lorebook_bytes(&lorebook_bytes).expect("世界书兼容夹具应可导入");
        assert_eq!(first.kind, "lorebook");
        assert_eq!(first.format_version, "st-worldinfo");
        assert_eq!(first.card_id, "lorebook:新月港潮汐与船规（脱敏世界书）");
        let normalized = &first.lorebooks[0];
        let entries = normalized
            .get("entries")
            .and_then(Json::as_array)
            .expect("归一化条目数组");
        assert_eq!(entries.len(), 3);
        assert!(
            entries
                .iter()
                .any(|e| e.get("id").and_then(Json::as_str) == Some("201")
                    && e.get("conditions")
                        .and_then(|c| c.get("constant"))
                        .and_then(Json::as_bool)
                        == Some(true)),
            "constant 条件应转换"
        );
        let ferry = entries
            .iter()
            .find(|e| e.get("id").and_then(Json::as_str) == Some("203"))
            .expect("203 条目");
        assert_eq!(
            ferry.get("content").and_then(Json::as_str),
            Some("船票价格随潮位变化：。")
        );
        assert_eq!(first.report.unexplained_warnings(), 0);
        assert!(
            first
                .report
                .warnings
                .iter()
                .any(|w| w.code == "STRIPPED_VARIABLE_MACRO")
        );
        let again = import_lorebook_bytes(&lorebook_bytes).expect("重复导入世界书");
        assert_eq!(first, again);
    }

    #[test]
    fn web_platform_native_worldbook_keeps_content_keywords_and_enable() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import");
        let pkg = import_lorebook_from_path(&dir.join("web-platform-worldbook-native.json"))
            .expect("网络平台原生世界书应可导入");
        assert_eq!(pkg.kind, "lorebook");
        assert_eq!(pkg.format_version, "web-platform-book");
        assert!(pkg.card_id.starts_with("lorebook:web-book-"));
        let book = world_lore::parse_lorebook(&pkg.lorebooks[0]).expect("归一化世界书可解析");
        assert_eq!(book.entries.len(), 4);

        // `_or_a@wb@b`：拆成并列关键词；value 进 content；sort 进 priority。
        let tide = &book.entries[0];
        assert_eq!(
            tide.keys,
            vec!["潮位".to_string(), "涨潮".to_string(), "灯塔".to_string()]
        );
        assert_eq!(tide.content, "涨潮时灯塔钟声比平日早一刻响。");
        assert_eq!(tide.priority, 12);
        assert_eq!(tide.group.as_deref(), Some("港区场景"));
        assert_eq!(tide.inclusion_group, None);
        assert!(!tide.disabled());
        assert_eq!(tide.probability, Some(1.0));

        // `_and_a@wb@b`：主词 + 次级词 + AND_ALL，运行期语义等价。
        let and_entry = &book.entries[1];
        assert_eq!(and_entry.keys, vec!["守夜人".to_string()]);
        assert_eq!(and_entry.keysecondary, vec!["雾钟".to_string()]);
        assert_eq!(and_entry.logic, world_lore::SecondaryLogic::AndAll);
        assert_eq!(and_entry.content, "守夜人只在雾钟响过后才点灯。");
        assert_eq!(and_entry.priority, 7);
        assert_eq!(and_entry.probability, Some(0.8));

        // enable=false 映射为停用；value_type=1 取首个变体并告警。
        let ticket = &book.entries[2];
        assert!(ticket.disabled(), "enable=false 应映射为停用");
        assert_eq!(ticket.keys, vec!["旧船票".to_string(), "渡口".to_string()]);
        assert_eq!(ticket.content, "旧船票的背面印着一条已经停运的航线。");

        // match_type=3（正则）不写 regex_keys，按普通关键词保存并告警。
        let regex = &book.entries[3];
        assert!(!regex.regex_keys);
        assert_eq!(
            regex.keys,
            vec!["^第[零一二三四五六七八九十]+声钟$".to_string()]
        );

        let warnings = &pkg.report.warnings;
        assert!(
            warnings
                .iter()
                .any(|w| w.code == "VALUE_CONFIGS_PROBABILITY_MODE" && w.ignored)
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.code == "UNMAPPED_WEB_PLATFORM_FIELD"
                    && w.field == "entries[*].key_region"
                    && w.message.contains("共 4 条"))
        );
        assert!(warnings.iter().any(
            |w| w.code == "UNMAPPED_WEB_PLATFORM_FIELD" && w.field == "entries[*].value_region"
        ));
        assert!(
            warnings
                .iter()
                .any(|w| w.code == "UNMAPPED_WEB_PLATFORM_FIELD"
                    && w.field == "entries[*].match_type"
                    && w.message.contains("共 1 条"))
        );
        assert_eq!(pkg.report.unexplained_warnings(), 0);

        // 导出裸数组再导入：正文、关键词、展示分组都不丢。
        let exported = card_export::export_web_platform_lorebook(
            &pkg.lorebooks[0],
            false,
            &web_platform::WebPlatformProfile::default(),
        )
        .expect("导出网络平台裸数组");
        assert_eq!(exported.shell, "bare_array");
        let parsed = parse_str(&exported.content).expect("导出 JSON");
        let reimport = import_lorebook_value(&parsed).expect("导出结果可再导入");
        assert_eq!(reimport.format_version, "web-platform-book");
        let again = world_lore::parse_lorebook(&reimport.lorebooks[0]).expect("再导入世界书");
        assert_eq!(again.entries.len(), 4);
        assert_eq!(again.entries[0].content, "涨潮时灯塔钟声比平日早一刻响。");
        assert_eq!(
            again.entries[0].keys,
            vec!["潮位".to_string(), "涨潮".to_string(), "灯塔".to_string()]
        );
        assert_eq!(again.entries[0].group.as_deref(), Some("港区场景"));
        assert!(
            again
                .entries
                .iter()
                .all(|entry| !entry.content.trim().is_empty())
        );
    }
}

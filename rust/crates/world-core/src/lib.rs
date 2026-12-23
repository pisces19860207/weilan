// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜内核（ZG Kernel）：微澜的世界模型确定性内核，代码落点 `world-core`（全自研零第三方依赖）。
//!
//! 最纯内核为 `state / rng / sha256 / json`：规范化状态、内容哈希、快照、确定性 RNG 与可复现回放；
//! `records` / Schema 校验等公共记录与规格支撑也暂放本 crate。`world-sim`、`world-rules`、`world-store`
//! 等上层均建立在 `world-core` 的确定性状态底座之上。
//!
//! M0 的 Schema 校验器是**自维护的 Draft 2020-12 子集**，覆盖 `spec/schema/`
//! 实际使用的关键字；遇到未支持的关键字、format 或 pattern 会报错，避免静默放宽。
//! 全部实现只用 `std`，不引入 serde / serde_json / regex / jsonschema 等第三方 crate。
#![forbid(unsafe_code)]

pub mod garment;
pub mod json;
pub mod records;
pub mod rng;
pub mod sha256;
pub mod species;
pub mod state;
pub mod topology;

pub use garment::{
    GARMENT_FIELDS, GarmentError, GarmentPosition, GarmentSlot, GarmentState, OpenState,
    garments_of_entity, validate_transition,
};
pub use json::Json;
pub use records::{
    ChatMessage, ConnectionProfile, DraftStatus, EffectOp, LoreActivation, MemorySummary,
    MessageRole, ParseStatus, PromptProfile, PromptSlots, RecordError, ReplyVariant, TurnDraft,
    WorldEffect,
};
pub use rng::{ChaCha8, WorldRng};
pub use sha256::{Sha256, sha256, sha256_hex};
pub use species::{NEUTRAL_ESTRUS_PHASES, SPECIES_PROFILE_KEY, SpeciesProfile};
pub use state::{Snapshot, WorldEngine, WorldState, now_iso8601};
pub use topology::{
    ANCHOR_ORDER, BodyTopologyParams, CurvatureDir, PIERCING_SITES, TipShape, anchor_before,
    anchor_index,
};

/// 冻结的 Schema 版本。
pub const SCHEMA_VERSION: u32 = 1;

const ALLOWED_KEYWORDS: &[&str] = &[
    "$schema",
    "$id",
    "$defs",
    "$ref",
    "$comment",
    "schema_version",
    "title",
    "description",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    "type",
    "enum",
    "const",
    "properties",
    "required",
    "additionalProperties",
    "minProperties",
    "maxProperties",
    "items",
    "minItems",
    "maxItems",
    "uniqueItems",
    "minLength",
    "maxLength",
    "pattern",
    "format",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
];

/// 按 Draft 2020-12 子集校验一个 JSON 实例。
///
/// 返回 `Err` 时包含所有校验错误；Schema 本身无法解析或使用未支持关键字时也返回 `Err`。
pub fn validate_instance(schema: &Json, instance: &Json) -> Result<(), Vec<String>> {
    let validator = Validator { root: schema };
    let mut errors = Vec::new();
    validator.validate_subschema(schema, instance, "", &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

struct Validator<'a> {
    root: &'a Json,
}

impl Validator<'_> {
    fn validate_subschema(
        &self,
        schema: &Json,
        instance: &Json,
        path: &str,
        errors: &mut Vec<String>,
    ) {
        let Some(map) = schema.as_object() else {
            if let Some(allowed) = schema.as_bool() {
                if !allowed {
                    errors.push(format!("{}: Schema 禁止此值", display_path(path)));
                }
                return;
            }
            errors.push("Schema 节点必须是对象或布尔值".to_string());
            return;
        };

        for key in map.keys() {
            if !ALLOWED_KEYWORDS.contains(&key.as_str()) {
                errors.push(format!("Schema 使用未支持的关键字：{key}"));
                return;
            }
        }

        if let Some(reference) = map.get("$ref").and_then(Json::as_str) {
            match self.resolve_ref(reference) {
                Some(target) => self.validate_subschema(target, instance, path, errors),
                None => errors.push(format!("Schema $ref 无法解析：{reference}")),
            }
            return;
        }

        if let Some(type_spec) = map.get("type") {
            let types: Vec<&str> = match type_spec {
                Json::String(s) => vec![s.as_str()],
                Json::Array(items) => items.iter().filter_map(Json::as_str).collect(),
                _ => {
                    errors.push("Schema type 必须是字符串或字符串数组".to_string());
                    return;
                }
            };
            if types.is_empty() || !types.iter().any(|t| matches_type(instance, t)) {
                errors.push(format!(
                    "{}: 类型应为 {}，实际为 {}",
                    display_path(path),
                    types.join("|"),
                    type_name(instance)
                ));
                return;
            }
        }

        if let Some(enum_values) = map.get("enum").and_then(Json::as_array) {
            if !enum_values.iter().any(|v| v == instance) {
                errors.push(format!("{}: 值不在枚举范围", display_path(path)));
            }
        }
        if let Some(const_value) = map.get("const") {
            if const_value != instance {
                errors.push(format!("{}: 值不等于 const", display_path(path)));
            }
        }

        if let Some(s) = instance.as_str() {
            self.validate_string(map, s, path, errors);
        }
        if let Some(n) = instance.as_f64() {
            self.validate_number(map, n, path, errors);
        }
        if let Some(obj) = instance.as_object() {
            self.validate_object(map, obj, path, errors);
        }
        if let Some(arr) = instance.as_array() {
            self.validate_array(map, arr, path, errors);
        }

        if let Some(all_of) = map.get("allOf").and_then(Json::as_array) {
            for sub in all_of {
                self.validate_subschema(sub, instance, path, errors);
            }
        }
        if let Some(any_of) = map.get("anyOf").and_then(Json::as_array) {
            let matched = any_of.iter().any(|sub| {
                let mut tmp = Vec::new();
                self.validate_subschema(sub, instance, path, &mut tmp);
                tmp.is_empty()
            });
            if !matched {
                errors.push(format!("{}: 不满足 anyOf 任一分支", display_path(path)));
            }
        }
        if let Some(one_of) = map.get("oneOf").and_then(Json::as_array) {
            let matches = one_of
                .iter()
                .filter(|sub| {
                    let mut tmp = Vec::new();
                    self.validate_subschema(sub, instance, path, &mut tmp);
                    tmp.is_empty()
                })
                .count();
            if matches != 1 {
                errors.push(format!(
                    "{}: oneOf 应恰好匹配 1 个分支，实际 {matches}",
                    display_path(path)
                ));
            }
        }
        if let Some(not_schema) = map.get("not") {
            let mut tmp = Vec::new();
            self.validate_subschema(not_schema, instance, path, &mut tmp);
            if tmp.is_empty() {
                errors.push(format!("{}: 不得满足 not 分支", display_path(path)));
            }
        }
        if let Some(if_schema) = map.get("if") {
            let mut tmp = Vec::new();
            self.validate_subschema(if_schema, instance, path, &mut tmp);
            if tmp.is_empty() {
                if let Some(then_schema) = map.get("then") {
                    self.validate_subschema(then_schema, instance, path, errors);
                }
            } else if let Some(else_schema) = map.get("else") {
                self.validate_subschema(else_schema, instance, path, errors);
            }
        }
    }

    fn validate_string(
        &self,
        map: &std::collections::BTreeMap<String, Json>,
        s: &str,
        path: &str,
        errors: &mut Vec<String>,
    ) {
        let chars = s.chars().count();
        if let Some(min) = map.get("minLength").and_then(Json::as_u64) {
            if chars < min as usize {
                errors.push(format!(
                    "{}: 字符串长度应至少为 {min}，实际 {chars}",
                    display_path(path)
                ));
            }
        }
        if let Some(max) = map.get("maxLength").and_then(Json::as_u64) {
            if chars > max as usize {
                errors.push(format!(
                    "{}: 字符串长度应至多为 {max}，实际 {chars}",
                    display_path(path)
                ));
            }
        }
        if let Some(pattern) = map.get("pattern").and_then(Json::as_str) {
            match pattern_matches(pattern, s) {
                Ok(true) => {}
                Ok(false) => errors.push(format!(
                    "{}: 字符串不匹配 pattern {pattern}",
                    display_path(path)
                )),
                Err(err) => errors.push(err),
            }
        }
        if let Some(format) = map.get("format").and_then(Json::as_str) {
            match format {
                "date-time" => {
                    if !is_date_time(s) {
                        errors.push(format!("{}: 不是合法的 date-time", display_path(path)));
                    }
                }
                "uri" => {
                    if !is_uri(s) {
                        errors.push(format!("{}: 不是合法的 uri", display_path(path)));
                    }
                }
                other => errors.push(format!("Schema 使用未支持的 format：{other}")),
            }
        }
    }

    fn validate_number(
        &self,
        map: &std::collections::BTreeMap<String, Json>,
        n: f64,
        path: &str,
        errors: &mut Vec<String>,
    ) {
        if let Some(min) = map.get("minimum").and_then(Json::as_f64) {
            if n < min {
                errors.push(format!(
                    "{}: 数值应不小于 {min}，实际 {n}",
                    display_path(path)
                ));
            }
        }
        if let Some(max) = map.get("maximum").and_then(Json::as_f64) {
            if n > max {
                errors.push(format!(
                    "{}: 数值应不大于 {max}，实际 {n}",
                    display_path(path)
                ));
            }
        }
        if let Some(min) = map.get("exclusiveMinimum").and_then(Json::as_f64) {
            if n <= min {
                errors.push(format!(
                    "{}: 数值应大于 {min}，实际 {n}",
                    display_path(path)
                ));
            }
        }
        if let Some(max) = map.get("exclusiveMaximum").and_then(Json::as_f64) {
            if n >= max {
                errors.push(format!(
                    "{}: 数值应小于 {max}，实际 {n}",
                    display_path(path)
                ));
            }
        }
    }

    fn validate_object(
        &self,
        map: &std::collections::BTreeMap<String, Json>,
        obj: &std::collections::BTreeMap<String, Json>,
        path: &str,
        errors: &mut Vec<String>,
    ) {
        if let Some(min) = map.get("minProperties").and_then(Json::as_u64) {
            if (obj.len() as u64) < min {
                errors.push(format!(
                    "{}: 对象至少应有 {min} 个字段，实际 {}",
                    display_path(path),
                    obj.len()
                ));
            }
        }
        if let Some(max) = map.get("maxProperties").and_then(Json::as_u64) {
            if (obj.len() as u64) > max {
                errors.push(format!(
                    "{}: 对象至多有 {max} 个字段，实际 {}",
                    display_path(path),
                    obj.len()
                ));
            }
        }
        let properties = map.get("properties").and_then(Json::as_object);
        if let Some(required) = map.get("required").and_then(Json::as_array) {
            for key in required.iter().filter_map(Json::as_str) {
                if !obj.contains_key(key) {
                    errors.push(format!("{}: 缺少必填字段 {key}", display_path(path)));
                }
            }
        }
        for (key, value) in obj {
            let child_path = join_path(path, key);
            if let Some(sub) = properties.and_then(|props| props.get(key)) {
                self.validate_subschema(sub, value, &child_path, errors);
                continue;
            }
            match map.get("additionalProperties") {
                Some(Json::Bool(false)) => errors.push(format!(
                    "{}: 不允许出现额外字段 {key}",
                    display_path(&child_path)
                )),
                Some(Json::Object(_)) | Some(Json::Bool(true)) | None => {
                    if let Some(sub) = map.get("additionalProperties").filter(|v| v.is_object()) {
                        self.validate_subschema(sub, value, &child_path, errors);
                    }
                }
                Some(_) => {
                    errors.push("Schema additionalProperties 必须是布尔值或对象".to_string());
                }
            }
        }
    }

    fn validate_array(
        &self,
        map: &std::collections::BTreeMap<String, Json>,
        arr: &[Json],
        path: &str,
        errors: &mut Vec<String>,
    ) {
        if let Some(min) = map.get("minItems").and_then(Json::as_u64) {
            if (arr.len() as u64) < min {
                errors.push(format!(
                    "{}: 数组至少应有 {min} 项，实际 {}",
                    display_path(path),
                    arr.len()
                ));
            }
        }
        if let Some(max) = map.get("maxItems").and_then(Json::as_u64) {
            if (arr.len() as u64) > max {
                errors.push(format!(
                    "{}: 数组至多有 {max} 项，实际 {}",
                    display_path(path),
                    arr.len()
                ));
            }
        }
        if map.get("uniqueItems").and_then(Json::as_bool) == Some(true) {
            for i in 0..arr.len() {
                for j in (i + 1)..arr.len() {
                    if arr[i] == arr[j] {
                        errors.push(format!(
                            "{}: 数组项必须唯一（索引 {i} 与 {j} 重复）",
                            display_path(path)
                        ));
                        break;
                    }
                }
            }
        }
        if let Some(items) = map.get("items") {
            match items {
                Json::Object(_) | Json::Bool(_) => {
                    for (index, value) in arr.iter().enumerate() {
                        let child_path = join_path(path, &index.to_string());
                        self.validate_subschema(items, value, &child_path, errors);
                    }
                }
                _ => errors.push("Schema items 必须是对象或布尔值".to_string()),
            }
        }
    }

    fn resolve_ref(&self, reference: &str) -> Option<&Json> {
        let pointer = reference.strip_prefix('#')?;
        if pointer.is_empty() {
            return Some(self.root);
        }
        let pointer = pointer.strip_prefix('/')?;
        let mut current = self.root;
        for raw in pointer.split('/') {
            let token = raw.replace("~1", "/").replace("~0", "~");
            current = match current {
                Json::Object(map) => map.get(&token)?,
                Json::Array(arr) => arr.get(token.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(current)
    }
}

fn matches_type(value: &Json, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_integer(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}

fn type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

fn display_path(path: &str) -> &str {
    if path.is_empty() { "$" } else { path }
}

fn join_path(base: &str, token: &str) -> String {
    let escaped = token.replace('~', "~0").replace('/', "~1");
    format!("{base}/{escaped}")
}

/// 自研模式匹配器：仅覆盖 M0 冻结的 5 类 Schema pattern。
/// 遇到其他模式直接报错，后续新增模式时在此显式扩展，不引第三方正则引擎。
fn pattern_matches(pattern: &str, text: &str) -> Result<bool, String> {
    match pattern {
        "^/[^\\s]+$" => {
            let mut chars = text.chars();
            Ok(chars.next() == Some('/')
                && chars.next().is_some()
                && chars.all(|c| !c.is_whitespace()))
        }
        "^[A-Za-z0-9_.:/-]+$" => Ok(!text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '-'))),
        "^[^\\s]+\\.(png|jpg|jpeg|webp|svg|ttf|otf|woff|woff2)$" => {
            if text.chars().any(char::is_whitespace) {
                return Ok(false);
            }
            let Some((prefix, ext)) = text.rsplit_once('.') else {
                return Ok(false);
            };
            Ok(!prefix.is_empty()
                && matches!(
                    ext,
                    "png" | "jpg" | "jpeg" | "webp" | "svg" | "ttf" | "otf" | "woff" | "woff2"
                ))
        }
        "^[a-f0-9]{64}$" => Ok(text.len() == 64
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
        "^https?://[^\\s]+$" => {
            let rest = text
                .strip_prefix("http://")
                .or_else(|| text.strip_prefix("https://"));
            Ok(rest.is_some_and(|r| !r.is_empty() && !text.chars().any(char::is_whitespace)))
        }
        _ => Err(format!(
            "Schema pattern 暂不支持（自研匹配器仅覆盖冻结模式）：{pattern}"
        )),
    }
}

fn is_date_time(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    for i in [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18] {
        if !digit(i) {
            return false;
        }
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return false;
    }
    let number =
        |start: usize, len: usize| -> u32 { s[start..start + len].parse().unwrap_or(u32::MAX) };
    let (year, month, day) = (number(0, 4), number(5, 2), number(8, 2));
    let (hour, minute, second) = (number(11, 2), number(14, 2), number(17, 2));
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > max_day {
        return false;
    }
    let mut i = 19;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    match bytes.get(i) {
        Some(b'Z') | Some(b'z') => i + 1 == bytes.len(),
        Some(b'+') | Some(b'-') => {
            if bytes.len() != i + 6
                || !digit(i + 1)
                || !digit(i + 2)
                || bytes.get(i + 3) != Some(&b':')
            {
                return false;
            }
            !digit(i + 4) || !digit(i + 5) || number(i + 1, 2) > 23 || number(i + 4, 2) > 59
        }
        _ => false,
    }
}

fn is_uri(s: &str) -> bool {
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    if scheme.is_empty() || rest.is_empty() {
        return false;
    }
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use super::json::parse_str;
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn repo_path(rel: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join(rel)
    }

    fn load_json(rel: &str) -> Json {
        let path = repo_path(rel);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("读取 {} 失败：{err}", path.display()));
        parse_str(&text).unwrap_or_else(|err| panic!("解析 {} 失败：{err}", path.display()))
    }

    #[test]
    fn all_schemas_compile() {
        let schema_dir = repo_path("spec/schema");
        let mut count = 0;
        for entry in fs::read_dir(&schema_dir).expect("读取 spec/schema 失败") {
            let path = entry.expect("目录项失败").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let schema: Json = parse_str(&fs::read_to_string(&path).expect("读取 Schema 失败"))
                .expect("Schema JSON 解析失败");
            let errs = validate_instance(&schema, &Json::object(Vec::new()))
                .err()
                .unwrap_or_default();
            assert!(
                !errs
                    .iter()
                    .any(|err| err.contains("未支持") || err.contains("无法")),
                "{} 使用了未支持的关键字或无法编译：{errs:?}",
                path.display()
            );
            count += 1;
        }
        assert_eq!(count, 16, "M0 应有 16 份 Schema");
    }

    #[test]
    fn entity_card_fixture_is_valid() {
        let schema = load_json("spec/schema/entity-card.v1.json");
        let instance = load_json("spec/fixtures/entity-card.v1.json");
        validate_instance(&schema, &instance).expect("Persona 夹具应通过 entity-card Schema");
    }

    #[test]
    fn entity_card_has_no_intimate_age_gate() {
        // M2.1-STATIC：年龄仅可选自填，不做年龄核验/强制拦截；亲密与体貌字段不再按年龄拒绝。
        let schema = load_json("spec/schema/entity-card.v1.json");
        let with_intimate = parse_str(
            r#"{"schema_version":1,"role_type":"character","identity":{"name":"少年","age":16},"intimate":{"note":"可选分区"}}"#,
        )
        .expect("测试 JSON");
        validate_instance(&schema, &with_intimate).expect("不再按年龄拦截亲密分区");

        let adult = parse_str(
            r#"{"schema_version":1,"role_type":"character","identity":{"name":"成年角色","age":18},"intimate":{"note":"可选分区"},"body_profile":{"sensitivity":["后颈"]}}"#,
        )
        .expect("测试 JSON");
        validate_instance(&schema, &adult).expect("成年角色可以携带可选分区");

        let bad_body = parse_str(
            r#"{"schema_version":1,"role_type":"character","identity":{"name":"坏字段"},"body_profile":"不是对象"}"#,
        )
        .expect("测试 JSON");
        assert!(
            validate_instance(&schema, &bad_body).is_err(),
            "body_profile 仍须为对象"
        );
    }

    #[test]
    fn unsupported_keyword_and_pattern_fail_loudly() {
        let bad_keyword = parse_str(r#"{"type":"object","x-unknown":true}"#).expect("测试 JSON");
        let errs = validate_instance(&bad_keyword, &Json::object(Vec::new()))
            .expect_err("未知关键字应报错");
        assert!(errs.iter().any(|e| e.contains("未支持的关键字")));

        let bad_pattern =
            parse_str(r#"{"type":"string","pattern":"^[a-z]+$"}"#).expect("测试 JSON");
        let errs = validate_instance(&bad_pattern, &Json::String("abc".to_string()))
            .expect_err("未知 pattern 应报错");
        assert!(errs.iter().any(|e| e.contains("pattern 暂不支持")));
    }

    #[test]
    fn cargo_lock_has_no_third_party_dependencies() {
        let lock = fs::read_to_string(repo_path("rust/Cargo.lock")).expect("读取 Cargo.lock");
        assert!(
            !lock.contains("source = \"registry+") && !lock.contains("source = \"git+"),
            "Rust 内核必须零第三方依赖，Cargo.lock 出现了外部来源包"
        );
    }
}

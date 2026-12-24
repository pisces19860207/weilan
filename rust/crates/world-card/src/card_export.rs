// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 制卡数据层导出薄桥：五族卡与世界书的导出编码。
//!
//! 口径：本模块只做「已落库的归一化卡 / 世界书 → 目标族文本或 PNG」，不读写数据库、
//! 不改变 world-lore 运行语义；展示分组 `group` 原样保留，绝不回退写入 `inclusion_group`。
//! 依赖边界：std + world-core / world-lore 自研实现；零第三方 crate。

use std::collections::{BTreeMap, BTreeSet};
use world_core::sha256_hex;

use crate::web_platform::{WebPlatformBook, WebPlatformBookError, WebPlatformProfile};
use crate::{CardError, encode_base64, png::make_minimal_png_with_text};
use world_core::Json;
use world_lore::parse_lorebook;

/// 导出结果：统一给 FFI / 测试使用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedArtifact {
    pub filename: String,
    pub format: String,
    pub encoding: &'static str,
    pub content: String,
    pub bytes: usize,
    pub entry_count: usize,
    pub shell: String,
}

impl ExportedArtifact {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("filename", Json::from(self.filename.clone())),
            ("format", Json::from(self.format.clone())),
            ("encoding", Json::from(self.encoding)),
            ("content", Json::from(self.content.clone())),
            ("bytes", Json::from(self.bytes as u64)),
            ("sha256", Json::from(sha256_hex(self.content.as_bytes()))),
            ("entry_count", Json::from(self.entry_count as u64)),
            ("shell", Json::from(self.shell.clone())),
        ])
    }
}

fn name_of(card: &Json) -> Result<String, CardError> {
    card.get("identity")
        .and_then(|identity| identity.get("name"))
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .ok_or_else(|| CardError::Validation("卡片缺少 identity.name".to_string()))
}

fn safe_stem(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "card".to_string()
    } else {
        trimmed
    }
}

fn card_text(card: &Json, key: &str) -> Json {
    card.get(key).cloned().unwrap_or_else(|| Json::from(""))
}

fn static_text(card: &Json, key: &str) -> Json {
    card.get("static_layer")
        .and_then(|layer| layer.get(key))
        .cloned()
        .unwrap_or_else(|| {
            if matches!(key, "alternate_greetings" | "group_only_greetings") {
                Json::Array(Vec::new())
            } else {
                Json::from("")
            }
        })
}

/// 把归一化世界书条目转成 ST / V3 character_book 条目形态（保留展示分组与运行期互斥组）。
fn entries_to_st(entries: &[Json]) -> Result<Vec<Json>, CardError> {
    let mut out = Vec::with_capacity(entries.len());
    let mut used = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let id = entry
            .get("id")
            .and_then(Json::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("entry-{index}"));
        if !used.insert(id.clone()) {
            return Err(CardError::Validation(format!("世界书条目 id 重复：{id}")));
        }
        let conditions = entry.get("conditions").and_then(Json::as_object);
        let constant = conditions
            .and_then(|map| map.get("constant"))
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let enabled = conditions
            .and_then(|map| map.get("enabled"))
            .and_then(Json::as_bool)
            .unwrap_or(true);
        let keys = entry
            .get("keys")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new()));
        let mut map = BTreeMap::new();
        map.insert("id".to_string(), Json::from(id.clone()));
        map.insert("name".to_string(), Json::from(id.clone()));
        map.insert(
            "comment".to_string(),
            entry
                .get("comment")
                .or_else(|| entry.get("title"))
                .cloned()
                .unwrap_or_else(|| Json::from(id.clone())),
        );
        map.insert("keys".to_string(), keys);
        if let Some(aliases) = entry.get("aliases") {
            map.insert("aliases".to_string(), aliases.clone());
        }
        if let Some(secondary) = entry.get("keysecondary") {
            map.insert("keysecondary".to_string(), secondary.clone());
        }
        if let Some(logic) = entry.get("logic") {
            map.insert("logic".to_string(), logic.clone());
        }
        map.insert(
            "content".to_string(),
            entry
                .get("content")
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        );
        map.insert("constant".to_string(), Json::from(constant));
        map.insert("enabled".to_string(), Json::from(enabled));
        map.insert("disable".to_string(), Json::from(!enabled));
        map.insert(
            "priority".to_string(),
            entry
                .get("priority")
                .cloned()
                .unwrap_or_else(|| Json::from(0i64)),
        );
        map.insert(
            "insertion_order".to_string(),
            entry
                .get("priority")
                .cloned()
                .unwrap_or_else(|| Json::from(0i64)),
        );
        if let Some(group) = entry.get("group").and_then(Json::as_str) {
            if !group.trim().is_empty() {
                map.insert("group".to_string(), Json::from(group.to_string()));
            }
        }
        if let Some(group) = entry.get("inclusion_group").and_then(Json::as_str) {
            if !group.trim().is_empty() {
                map.insert("inclusion_group".to_string(), Json::from(group.to_string()));
            }
        }
        if let Some(probability) = entry.get("probability") {
            map.insert("probability".to_string(), probability.clone());
            map.insert("useProbability".to_string(), Json::Bool(true));
        }
        for key in ["recursion", "timed", "position", "depth"] {
            if let Some(value) = entry.get(key) {
                map.insert(key.to_string(), value.clone());
            }
        }
        out.push(Json::Object(map));
    }
    Ok(out)
}

fn merged_entries(lorebooks: &[Json]) -> Result<Vec<Json>, CardError> {
    let mut all = Vec::new();
    for book in lorebooks {
        let entries = book
            .get("entries")
            .and_then(Json::as_array)
            .ok_or_else(|| CardError::Validation("世界书缺少 entries 数组".to_string()))?;
        all.extend(entries.iter().cloned());
    }
    Ok(all)
}

fn build_character_book(lorebooks: &[Json]) -> Result<Option<Json>, CardError> {
    let entries = merged_entries(lorebooks)?;
    if entries.is_empty() {
        return Ok(None);
    }
    let title = lorebooks
        .first()
        .and_then(|book| book.get("lore_id"))
        .and_then(Json::as_str)
        .unwrap_or("weilan-character-book");
    Ok(Some(Json::object(vec![
        ("name", Json::from(title.to_string())),
        ("entries", Json::Array(entries_to_st(&entries)?)),
    ])))
}

/// 导出微澜标准卡（可无损再导入的归一化卡 + 全部世界书）。
pub fn export_weilan_card(card: &Json, lorebooks: &[Json]) -> Result<String, CardError> {
    let name = name_of(card)?;
    let root = Json::object(vec![
        ("spec", Json::from("weilan_card_v1")),
        ("spec_version", Json::from("1")),
        ("card_id", Json::from(format!("card:weilan:{name}"))),
        ("card", card.clone()),
        ("lorebooks", Json::Array(lorebooks.to_vec())),
    ]);
    Ok(format!("{}\n", root.to_json_string()))
}

/// 导出 V2 / V3 角色卡 JSON。
pub fn export_st_card(card: &Json, lorebooks: &[Json], version: &str) -> Result<String, CardError> {
    if version != "v2" && version != "v3" {
        return Err(CardError::UnsupportedFormat {
            kind: "export_card".to_string(),
            reason: format!("不支持的角色卡导出版本：{version}"),
        });
    }
    let name = name_of(card)?;
    let is_v3 = version == "v3";
    let mut data = BTreeMap::new();
    data.insert("name".to_string(), Json::from(name));
    for key in ["description", "personality", "scenario"] {
        data.insert(
            key.to_string(),
            card_text(card, "psychology")
                .get(key)
                .cloned()
                .unwrap_or_else(|| Json::from("")),
        );
    }
    for key in [
        "first_mes",
        "mes_example",
        "alternate_greetings",
        "system_prompt",
        "post_history_instructions",
        "creator",
        "character_version",
    ] {
        data.insert(key.to_string(), static_text(card, key));
    }
    if is_v3 {
        for key in ["group_only_greetings", "creator_notes", "nickname"] {
            data.insert(key.to_string(), static_text(card, key));
        }
    }
    data.insert(
        "tags".to_string(),
        card.get("tags")
            .cloned()
            .unwrap_or_else(|| Json::Array(Vec::new())),
    );
    if let Some(book) = build_character_book(lorebooks)? {
        data.insert("character_book".to_string(), book);
    }
    let root = Json::object(vec![
        (
            "spec",
            Json::from(if is_v3 {
                "chara_card_v3"
            } else {
                "chara_card_v2"
            }),
        ),
        (
            "spec_version",
            Json::from(if is_v3 { "3.0" } else { "2.0" }),
        ),
        ("data", Json::Object(data)),
    ]);
    Ok(format!("{}\n", root.to_json_string()))
}

/// 导出 PNG 角色卡（1x1 占位图 + `ccv3` tEXt 块；自研编码，零第三方依赖）。
pub fn export_png_card(card: &Json, lorebooks: &[Json]) -> Result<ExportedArtifact, CardError> {
    let v3 = export_st_card(card, lorebooks, "v3")?;
    let encoded = encode_base64(v3.trim_end().as_bytes());
    let png = make_minimal_png_with_text(&[("ccv3", &encoded)]);
    let content = encode_base64(&png);
    let name = name_of(card)?;
    Ok(ExportedArtifact {
        filename: format!("{}.png", safe_stem(&name)),
        format: "png".to_string(),
        encoding: "base64",
        bytes: png.len(),
        content,
        entry_count: lorebooks
            .iter()
            .map(|b| {
                b.get("entries")
                    .and_then(Json::as_array)
                    .map_or(0, Vec::len)
            })
            .sum(),
        shell: "png".to_string(),
    })
}

/// 导出微澜标准世界书 JSON。
pub fn export_weilan_lorebook(book: &Json) -> Result<ExportedArtifact, CardError> {
    let parsed = parse_lorebook(book)
        .map_err(|errs| CardError::Validation(format!("世界书校验失败：{}", errs.join("；"))))?;
    let text = format!("{}\n", parsed.to_json().to_json_string());
    Ok(ExportedArtifact {
        filename: format!("{}.lore.json", safe_stem(&parsed.lore_id)),
        format: "weilan-lore-entry-v1".to_string(),
        encoding: "utf-8",
        bytes: text.len(),
        entry_count: parsed.entries.len(),
        content: text,
        shell: "bare_object".to_string(),
    })
}

/// 导出 Tavo 形态世界书（entries 为 uid 字典，key 为逗号串；仍保留显示分组 group）。
pub fn export_tavo_lorebook(book: &Json) -> Result<ExportedArtifact, CardError> {
    let parsed = parse_lorebook(book)
        .map_err(|errs| CardError::Validation(format!("世界书校验失败：{}", errs.join("；"))))?;
    let mut entries = BTreeMap::new();
    for (index, entry) in parsed.entries.iter().enumerate() {
        let uid = entry.id.parse::<u64>().unwrap_or((index + 1) as u64);
        let mut item = BTreeMap::new();
        item.insert("uid".to_string(), Json::from(uid));
        item.insert("display_index".to_string(), Json::from(index as u64));
        item.insert("name".to_string(), Json::from(entry.id.clone()));
        let comment = entry
            .extra
            .get("comment")
            .or_else(|| entry.extra.get("title"))
            .and_then(Json::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| entry.id.clone());
        item.insert("comment".to_string(), Json::from(comment));
        item.insert("content".to_string(), Json::from(entry.content.clone()));
        item.insert("key".to_string(), Json::from(entry.keys.join(",")));
        item.insert(
            "keys".to_string(),
            Json::Array(entry.keys.iter().cloned().map(Json::from).collect()),
        );
        item.insert(
            "aliases".to_string(),
            Json::Array(entry.aliases.iter().cloned().map(Json::from).collect()),
        );
        item.insert(
            "keysecondary".to_string(),
            Json::Array(entry.keysecondary.iter().cloned().map(Json::from).collect()),
        );
        item.insert("logic".to_string(), Json::from(entry.logic.as_str()));
        item.insert(
            "selective".to_string(),
            Json::from(!entry.keysecondary.is_empty()),
        );
        item.insert(
            "selectiveLogic".to_string(),
            Json::from(match entry.logic {
                world_lore::SecondaryLogic::AndAll => 3i64,
                world_lore::SecondaryLogic::AndAny => 0i64,
                world_lore::SecondaryLogic::NotAny => 2i64,
            }),
        );
        let enabled = !entry.disabled();
        item.insert(
            "constant".to_string(),
            Json::from(enabled && entry.is_constant()),
        );
        item.insert("enabled".to_string(), Json::from(enabled));
        item.insert("disable".to_string(), Json::from(!enabled));
        item.insert("order".to_string(), Json::from(entry.priority));
        item.insert("priority".to_string(), Json::from(entry.priority));
        if let Some(group) = &entry.group {
            item.insert("group".to_string(), Json::from(group.clone()));
        }
        if let Some(group) = &entry.inclusion_group {
            item.insert("inclusion_group".to_string(), Json::from(group.clone()));
        }
        item.insert("useProbability".to_string(), Json::Bool(true));
        let probability = entry.probability.unwrap_or(1.0);
        if let Some(number) = Json::from_f64(probability) {
            item.insert("probability".to_string(), number);
        }
        let (sticky, cooldown, delay) = entry
            .timed
            .as_ref()
            .map(|timed| (timed.sticky, timed.cooldown, timed.delay))
            .unwrap_or((0, 0, 0));
        item.insert("sticky".to_string(), Json::from(sticky));
        item.insert("cooldown".to_string(), Json::from(cooldown));
        item.insert("delay".to_string(), Json::from(delay));
        if let Some(recursion) = &entry.recursion {
            item.insert(
                "recursion".to_string(),
                Json::object(vec![
                    ("enabled", Json::from(recursion.enabled)),
                    ("max_hops", Json::from(recursion.max_hops as u64)),
                ]),
            );
        }
        if let Some(position) = &entry.position {
            item.insert("position".to_string(), Json::from(position.clone()));
        }
        if let Some(depth) = entry.depth {
            item.insert("depth".to_string(), Json::from(depth));
        }
        entries.insert(uid.to_string(), Json::Object(item));
    }
    let root = Json::object(vec![
        ("name", Json::from(parsed.lore_id.clone())),
        ("tavo_spec", Json::from("lorebook")),
        ("tavo_spec_version", Json::from(2u64)),
        ("entries", Json::Object(entries)),
    ]);
    let text = format!("{}\n", root.to_json_string());
    Ok(ExportedArtifact {
        filename: format!("{}.tavo.json", safe_stem(&parsed.lore_id)),
        format: "tavo-lorebook".to_string(),
        encoding: "utf-8",
        bytes: text.len(),
        entry_count: parsed.entries.len(),
        content: text,
        shell: "tavo_lorebook".to_string(),
    })
}

/// 导出网络平台世界书（默认裸数组；`whole_package=true` 时输出整包对象）。
pub fn export_web_platform_lorebook(
    book: &Json,
    whole_package: bool,
    profile: &WebPlatformProfile,
) -> Result<ExportedArtifact, WebPlatformBookError> {
    let entries = book
        .get("entries")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let package_fields = WebPlatformBook::package_fields_of(Some(book));
    let text = WebPlatformBook::export(&entries, whole_package, package_fields.as_ref(), profile)?;
    let lore_id = book
        .get("lore_id")
        .and_then(Json::as_str)
        .unwrap_or("web-platform-book");
    Ok(ExportedArtifact {
        filename: format!(
            "{}.web-platform.{}.json",
            safe_stem(lore_id),
            if whole_package { "package" } else { "array" }
        ),
        format: "web-platform-book".to_string(),
        encoding: "utf-8",
        bytes: text.len(),
        entry_count: entries.len(),
        content: text,
        shell: if whole_package {
            "whole_package".to_string()
        } else {
            "bare_array".to_string()
        },
    })
}

/// 制卡页统一导出入口：按 `format` 选择卡片族。
pub fn export_card(
    card: &Json,
    lorebooks: &[Json],
    format: &str,
) -> Result<ExportedArtifact, CardError> {
    match format {
        "weilan" => {
            let text = export_weilan_card(card, lorebooks)?;
            let name = name_of(card)?;
            Ok(ExportedArtifact {
                filename: format!("{}.weilan.json", safe_stem(&name)),
                format: "weilan-card-v1".to_string(),
                encoding: "utf-8",
                bytes: text.len(),
                entry_count: merged_entries(lorebooks)?.len(),
                content: text,
                shell: "weilan_card_v1".to_string(),
            })
        }
        "v2" | "v3" => {
            let text = export_st_card(card, lorebooks, format)?;
            let name = name_of(card)?;
            Ok(ExportedArtifact {
                filename: format!("{}.{format}.json", safe_stem(&name)),
                format: format!("chara-card-{format}"),
                encoding: "utf-8",
                bytes: text.len(),
                entry_count: merged_entries(lorebooks)?.len(),
                content: text,
                shell: format!("st_{format}"),
            })
        }
        "png" => export_png_card(card, lorebooks),
        other => Err(CardError::UnsupportedFormat {
            kind: "export_card".to_string(),
            reason: format!("不支持的导出格式：{other}"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode_base64, import_lorebook_value, import_package};
    use world_core::json::parse_str;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/../../../spec/fixtures/import/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn sample_book_with_group() -> Json {
        let raw = String::from_utf8(fixture("lorebook-weilan.json")).unwrap();
        let mut value = parse_str(&raw).unwrap();
        let mut entry = value.get("entries").and_then(Json::as_array).unwrap()[0].clone();
        let mut map = entry.as_object().unwrap().clone();
        map.insert("group".to_string(), Json::from("潮汐展示组"));
        map.insert("inclusion_group".to_string(), Json::from("tide-warning"));
        entry = Json::Object(map);
        let mut root = value.as_object().unwrap().clone();
        root.insert("entries".to_string(), Json::Array(vec![entry]));
        value = Json::Object(root);
        parse_lorebook(&value).unwrap().to_json()
    }

    #[test]
    fn card_export_weilan_v3_png_roundtrip_preserves_group() {
        let pkg = import_package(&fixture("st-card-v3.json")).unwrap();
        let mut books = pkg.lorebooks.clone();
        assert!(!books.is_empty());
        let mut book = books[0].as_object().unwrap().clone();
        let mut entries = book.get("entries").unwrap().as_array().unwrap().clone();
        let mut entry = entries[0].as_object().unwrap().clone();
        entry.insert("group".to_string(), Json::from("界面展示组"));
        entry.insert("inclusion_group".to_string(), Json::from("runtime-group"));
        entries[0] = Json::Object(entry);
        book.insert("entries".to_string(), Json::Array(entries));
        books[0] = Json::Object(book);

        let weilan = export_card(&pkg.card, &books, "weilan").unwrap();
        assert_eq!(weilan.format, "weilan-card-v1");
        let re = import_package(weilan.content.as_bytes()).unwrap();
        assert_eq!(re.kind, "weilan_card_v1");
        let re_entry = re.lorebooks[0].get("entries").unwrap().as_array().unwrap()[0].clone();
        assert_eq!(
            re_entry.get("group").and_then(Json::as_str),
            Some("界面展示组")
        );
        assert_eq!(
            re_entry.get("inclusion_group").and_then(Json::as_str),
            Some("runtime-group")
        );

        let v3 = export_card(&pkg.card, &books, "v3").unwrap();
        let re_v3 = import_package(v3.content.as_bytes()).unwrap();
        let v3_entry = re_v3.lorebooks[0]
            .get("entries")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .clone();
        assert_eq!(
            v3_entry.get("group").and_then(Json::as_str),
            Some("界面展示组")
        );
        assert_eq!(
            v3_entry.get("inclusion_group").and_then(Json::as_str),
            Some("runtime-group")
        );

        let png = export_card(&pkg.card, &books, "png").unwrap();
        assert_eq!(png.encoding, "base64");
        let raw_png = decode_base64(&png.content).unwrap();
        assert_eq!(
            &raw_png[..8],
            &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]
        );
        let re_png = import_package(&raw_png).unwrap();
        assert!(!re_png.lorebooks.is_empty());
    }

    #[test]
    fn web_platform_lorebook_export_shell_switch_and_group_roundtrip() {
        let book = sample_book_with_group();
        let profile = WebPlatformProfile::default();
        let bare = export_web_platform_lorebook(&book, false, &profile).unwrap();
        assert_eq!(bare.shell, "bare_array");
        let parsed = parse_str(&bare.content).unwrap();
        assert!(parsed.is_array());
        assert_eq!(
            parsed.as_array().unwrap()[0]
                .get("group")
                .and_then(Json::as_str),
            Some("潮汐展示组")
        );
        let reimport = import_lorebook_value(&parsed).unwrap();
        assert_eq!(reimport.format_version, "web-platform-book");
        let entry = reimport.lorebooks[0]
            .get("entries")
            .and_then(Json::as_array)
            .unwrap()[0]
            .clone();
        assert_eq!(
            entry.get("group").and_then(Json::as_str),
            Some("潮汐展示组")
        );
        assert_eq!(
            entry.get("inclusion_group").and_then(Json::as_str),
            Some("tide-warning")
        );

        let whole = export_web_platform_lorebook(&book, true, &profile).unwrap();
        assert_eq!(whole.shell, "whole_package");
        let parsed_whole = parse_str(&whole.content).unwrap();
        assert!(parsed_whole.get("world_book").is_some());
        let reimport_whole = import_lorebook_value(&parsed_whole).unwrap();
        assert_eq!(reimport_whole.format_version, "web-platform-book");
        assert_eq!(
            reimport_whole.lorebooks[0]
                .get("entries")
                .and_then(Json::as_array)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn web_platform_lorebook_export_reports_over_limit_without_truncation() {
        let book = sample_book_with_group();
        let profile = WebPlatformProfile::new(1, 1).unwrap();
        let err = export_web_platform_lorebook(&book, false, &profile).unwrap_err();
        match err {
            WebPlatformBookError::Precheck(limit) => {
                assert_eq!(limit.entry_count, 1);
                assert!(limit.over_chars > 0);
                assert_eq!(limit.value_chars, 1 + limit.over_chars);
            }
            other => panic!("expected precheck error, got {other:?}"),
        }

        // 超条数同样报数不截断：复制一条后以 1 条为上限。
        let entry = book.get("entries").and_then(Json::as_array).unwrap()[0].clone();
        let mut two = book.as_object().unwrap().clone();
        two.insert(
            "entries".to_string(),
            Json::Array(vec![entry.clone(), entry]),
        );
        let two_book = Json::Object(two);
        let profile_two = WebPlatformProfile::new(1, 100_000).unwrap();
        let err = export_web_platform_lorebook(&two_book, false, &profile_two).unwrap_err();
        match err {
            WebPlatformBookError::Precheck(limit) => {
                assert_eq!(limit.entry_count, 2);
                assert_eq!(limit.over_entries, 1);
                assert_eq!(limit.over_chars, 0);
            }
            other => panic!("expected precheck error, got {other:?}"),
        }
    }

    #[test]
    fn tavo_lorebook_export_roundtrip_preserves_group_and_inclusion_group() {
        let book = sample_book_with_group();
        let artifact = export_tavo_lorebook(&book).unwrap();
        let value = parse_str(&artifact.content).unwrap();
        assert_eq!(
            value.get("tavo_spec").and_then(Json::as_str),
            Some("lorebook")
        );
        let reimport = import_lorebook_value(&value).unwrap();
        let entry = reimport.lorebooks[0]
            .get("entries")
            .and_then(Json::as_array)
            .unwrap()[0]
            .clone();
        assert_eq!(
            entry.get("group").and_then(Json::as_str),
            Some("潮汐展示组")
        );
        assert_eq!(
            entry.get("inclusion_group").and_then(Json::as_str),
            Some("tide-warning")
        );
    }
}

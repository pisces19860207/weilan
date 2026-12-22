// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 人物锚定七维（设计稿 §11.62，对应 `spec/schema/anchor.v1.json`）。
//!
//! 七维：face / body / posture / genitals / tension / ability + kinks + free_text（L1/L2/L3）。
//! - L1 核心标签来自 [`crate::l1::L1_TAGS`]（15 个，不增不减）；空 = 未设定，非空必须 2–4 个且去重；
//! - kinks：name 非空、weight 0..=5、role = giver|receiver|switch（缺省归一为 switch），同名项拒绝；
//! - 各维度未知细项原样保留在 `extra`；不设 orientation 字段，旧原文只进 free_text / extra_notes。
#![forbid(unsafe_code)]

use crate::error::{CharacterError, codes};
use crate::l1::validate_l1_tags;
use std::collections::BTreeMap;
use world_core::Json;

/// 归一化记录（不静默丢弃字段：旧分区/旧字段归一后逐条记录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizationNote {
    pub code: String,
    pub path: String,
    pub message: String,
}

impl NormalizationNote {
    pub fn new(code: &str, path: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            path: path.to_string(),
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("code", Json::from(self.code.clone())),
            ("path", Json::from(self.path.clone())),
            ("message", Json::from(self.message.clone())),
        ])
    }
}

/// 单个锚定维度（L2 细项）：`tags` + `details` + 未知细项原样保留。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dimension {
    pub tags: Vec<String>,
    pub details: Option<String>,
    pub extra: BTreeMap<String, Json>,
}

impl Dimension {
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.details.is_none() && self.extra.is_empty()
    }

    pub fn from_json(path: &str, value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation(format!("{path} 必须是对象")));
        };
        let mut tags = Vec::new();
        if let Some(raw_tags) = obj.get("tags") {
            let Some(arr) = raw_tags.as_array() else {
                return Err(CharacterError::validation(format!(
                    "{path}.tags 必须是字符串数组"
                )));
            };
            for item in arr {
                let Some(tag) = item.as_str() else {
                    return Err(CharacterError::validation(format!(
                        "{path}.tags 必须是字符串数组"
                    )));
                };
                let tag = tag.trim();
                if tag.is_empty() || tag.chars().count() > 40 {
                    return Err(CharacterError::validation(format!(
                        "{path}.tags 每项长度需为 1–40"
                    )));
                }
                if tags.iter().any(|existing| existing == tag) {
                    return Err(CharacterError::validation(format!(
                        "{path}.tags 存在重复项：{tag}"
                    )));
                }
                tags.push(tag.to_string());
            }
            if tags.len() > 4 {
                return Err(CharacterError::validation(format!(
                    "{path}.tags 最多 4 项，实际 {}",
                    tags.len()
                )));
            }
        }
        let mut details = None;
        if let Some(raw_details) = obj.get("details") {
            let Some(text) = raw_details.as_str() else {
                return Err(CharacterError::validation(format!(
                    "{path}.details 必须是字符串"
                )));
            };
            if text.chars().count() > 2000 {
                return Err(CharacterError::validation(format!(
                    "{path}.details 超过 2000 字上限"
                )));
            }
            details = Some(text.to_string());
        }
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if key == "tags" || key == "details" {
                continue;
            }
            if key == "orientation" {
                // 不保留性取向枚举字段；改写到 details 的自由文本里。
                let text = json_text(val);
                let note = format!("性取向自述（仅自由文本保留，不参与匹配）：{text}");
                details = Some(match details {
                    Some(prev) if !prev.is_empty() => format!("{prev}\n{note}"),
                    _ => note,
                });
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            tags,
            details,
            extra,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        if !self.tags.is_empty() {
            obj.insert(
                "tags".to_string(),
                Json::Array(self.tags.iter().cloned().map(Json::from).collect()),
            );
        }
        if let Some(details) = &self.details {
            obj.insert("details".to_string(), Json::from(details.clone()));
        }
        for (key, value) in &self.extra {
            if key == "orientation" || key == "tags" || key == "details" {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }
}

/// kink 角色方向（缺省归一为 `Switch`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KinkRole {
    Giver,
    Receiver,
    Switch,
}

impl KinkRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Giver => "giver",
            Self::Receiver => "receiver",
            Self::Switch => "switch",
        }
    }

    pub fn parse(raw: Option<&str>) -> Result<Self, CharacterError> {
        match raw.map(str::trim) {
            None | Some("") | Some("switch") => Ok(Self::Switch),
            Some("giver") => Ok(Self::Giver),
            Some("receiver") => Ok(Self::Receiver),
            Some(other) => Err(CharacterError::new(
                codes::INVALID_KINK,
                format!("kink role 只能是 giver|receiver|switch，实际 {other}"),
            )),
        }
    }

    /// 两个方向是否“同向兼容”：角色相同，或任一方为 switch/缺省；giver 与 receiver 相反不兼容。
    pub fn compatible(self, other: KinkRole) -> bool {
        matches!(self, Self::Switch) || matches!(other, Self::Switch) || self == other
    }
}

/// 性癖条目（仅保留在 `AnchorProfile.kinks` 一处，不重复维护）。
#[derive(Debug, Clone, PartialEq)]
pub struct Kink {
    pub name: String,
    pub weight: u8,
    pub role: KinkRole,
    pub notes: Option<String>,
    pub extra: BTreeMap<String, Json>,
}

impl Kink {
    pub fn new(name: &str, weight: u8, role: KinkRole) -> Result<Self, CharacterError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CharacterError::new(
                codes::INVALID_KINK,
                "kink name 不能为空",
            ));
        }
        if weight > 5 {
            return Err(CharacterError::new(
                codes::INVALID_KINK,
                format!("kink weight 必须在 0..=5，实际 {weight}"),
            ));
        }
        Ok(Self {
            name: name.to_string(),
            weight,
            role,
            notes: None,
            extra: BTreeMap::new(),
        })
    }

    pub fn from_json(path: &str, value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::new(
                codes::INVALID_KINK,
                format!("{path} 必须是对象"),
            ));
        };
        let name = obj
            .get("name")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CharacterError::new(codes::INVALID_KINK, format!("{path}.name 不能为空"))
            })?;
        let weight_raw = obj.get("weight").and_then(Json::as_i64).ok_or_else(|| {
            CharacterError::new(codes::INVALID_KINK, format!("{path}.weight 必须是整数"))
        })?;
        if !(0..=5).contains(&weight_raw) {
            return Err(CharacterError::new(
                codes::INVALID_KINK,
                format!("{path}.weight 必须在 0..=5，实际 {weight_raw}"),
            ));
        }
        let role = KinkRole::parse(obj.get("role").and_then(Json::as_str))?;
        let mut notes = None;
        if let Some(raw_notes) = obj.get("notes") {
            let Some(text) = raw_notes.as_str() else {
                return Err(CharacterError::new(
                    codes::INVALID_KINK,
                    format!("{path}.notes 必须是字符串"),
                ));
            };
            notes = Some(text.to_string());
        }
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(key.as_str(), "name" | "weight" | "role" | "notes") {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            name: name.to_string(),
            weight: weight_raw as u8,
            role,
            notes,
            extra,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("name".to_string(), Json::from(self.name.clone()));
        obj.insert("weight".to_string(), Json::from(u64::from(self.weight)));
        obj.insert("role".to_string(), Json::from(self.role.as_str()));
        if let Some(notes) = &self.notes {
            obj.insert("notes".to_string(), Json::from(notes.clone()));
        }
        for (key, value) in &self.extra {
            if matches!(key.as_str(), "name" | "weight" | "role" | "notes") {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }
}

/// 人物锚定档案（七维 + L1/L2/L3）。
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorProfile {
    pub schema_version: u32,
    pub l1_tags: Vec<String>,
    pub face: Dimension,
    pub body: Dimension,
    pub posture: Dimension,
    pub genitals: Dimension,
    pub tension: Dimension,
    pub ability: Dimension,
    pub kinks: Vec<Kink>,
    pub free_text: String,
    pub extra: BTreeMap<String, Json>,
}

impl Default for AnchorProfile {
    fn default() -> Self {
        Self {
            schema_version: 1,
            l1_tags: Vec::new(),
            face: Dimension::default(),
            body: Dimension::default(),
            posture: Dimension::default(),
            genitals: Dimension::default(),
            tension: Dimension::default(),
            ability: Dimension::default(),
            kinks: Vec::new(),
            free_text: String::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl AnchorProfile {
    /// 从 JSON 解析并校验；同时返回归一化记录（如 orientation 文本改写）。
    pub fn from_json_with_notes(
        value: &Json,
    ) -> Result<(Self, Vec<NormalizationNote>), CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("anchor 必须是对象"));
        };
        let mut notes = Vec::new();
        let mut profile = Self::default();
        if let Some(version) = obj.get("schema_version") {
            match version.as_i64() {
                Some(1) => {}
                _ => {
                    return Err(CharacterError::validation("anchor.schema_version 只支持 1"));
                }
            }
        }
        if let Some(raw_l1) = obj.get("l1_tags") {
            let Some(arr) = raw_l1.as_array() else {
                return Err(CharacterError::validation(
                    "anchor.l1_tags 必须是字符串数组",
                ));
            };
            let mut tags = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(tag) = item.as_str() else {
                    return Err(CharacterError::validation(
                        "anchor.l1_tags 必须是字符串数组",
                    ));
                };
                tags.push(tag.to_string());
            }
            profile.l1_tags = validate_l1_tags(&tags)?;
        }
        profile.face = dim_or_default(obj, "face")?;
        profile.body = dim_or_default(obj, "body")?;
        profile.posture = dim_or_default(obj, "posture")?;
        profile.genitals = dim_or_default(obj, "genitals")?;
        profile.tension = dim_or_default(obj, "tension")?;
        profile.ability = dim_or_default(obj, "ability")?;
        if let Some(raw_kinks) = obj.get("kinks") {
            let Some(arr) = raw_kinks.as_array() else {
                return Err(CharacterError::new(
                    codes::INVALID_KINK,
                    "anchor.kinks 必须是数组",
                ));
            };
            for (index, item) in arr.iter().enumerate() {
                let kink = Kink::from_json(&format!("anchor.kinks[{index}]"), item)?;
                if profile
                    .kinks
                    .iter()
                    .any(|existing| existing.name == kink.name)
                {
                    return Err(CharacterError::new(
                        codes::INVALID_KINK,
                        format!("kink 同名项重复：{}", kink.name),
                    ));
                }
                profile.kinks.push(kink);
            }
        }
        if let Some(raw_free) = obj.get("free_text") {
            let Some(text) = raw_free.as_str() else {
                return Err(CharacterError::validation("anchor.free_text 必须是字符串"));
            };
            if text.chars().count() > 4000 {
                return Err(CharacterError::validation(
                    "anchor.free_text 超过 4000 字上限",
                ));
            }
            profile.free_text = text.to_string();
        }
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "schema_version"
                    | "l1_tags"
                    | "face"
                    | "body"
                    | "posture"
                    | "genitals"
                    | "tension"
                    | "ability"
                    | "kinks"
                    | "free_text"
            ) {
                continue;
            }
            if key == "orientation" {
                let text = json_text(val);
                let line = format!("性取向自述（仅自由文本保留，不参与匹配）：{text}");
                if profile.free_text.is_empty() {
                    profile.free_text = line;
                } else {
                    profile.free_text = format!("{}\n{line}", profile.free_text);
                }
                notes.push(NormalizationNote::new(
                    "ORIENTATION_AS_FREE_TEXT",
                    "anchor.orientation",
                    "anchor 不设 orientation 字段，原文已改写到 anchor.free_text，不参与匹配",
                ));
                continue;
            }
            profile.extra.insert(key.clone(), val.clone());
        }
        Ok((profile, notes))
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        Self::from_json_with_notes(value).map(|(profile, _)| profile)
    }

    /// 规范化序列化（不产生 orientation 字段）。
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("schema_version".to_string(), Json::from(1u32));
        if !self.l1_tags.is_empty() {
            obj.insert(
                "l1_tags".to_string(),
                Json::Array(self.l1_tags.iter().cloned().map(Json::from).collect()),
            );
        }
        for (name, dim) in [
            ("face", &self.face),
            ("body", &self.body),
            ("posture", &self.posture),
            ("genitals", &self.genitals),
            ("tension", &self.tension),
            ("ability", &self.ability),
        ] {
            if !dim.is_empty() {
                obj.insert(name.to_string(), dim.to_json());
            }
        }
        if !self.kinks.is_empty() {
            obj.insert(
                "kinks".to_string(),
                Json::Array(self.kinks.iter().map(Kink::to_json).collect()),
            );
        }
        if !self.free_text.is_empty() {
            obj.insert("free_text".to_string(), Json::from(self.free_text.clone()));
        }
        for (key, value) in &self.extra {
            if key == "orientation" {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    /// 是否包含亲密分区内容（genitals 维度、kinks，或归一到 extra 的旧 intimate 原文；用于年龄门禁）。
    pub fn has_intimate_content(&self) -> bool {
        !self.genitals.is_empty()
            || !self.kinks.is_empty()
            || self
                .extra
                .keys()
                .any(|key| key.starts_with("legacy_intimate"))
    }

    /// 校验（重新检查 L1 / kinks / 维度长度等）。
    pub fn validate(&self) -> Result<(), CharacterError> {
        validate_l1_tags(&self.l1_tags)?;
        let mut seen: Vec<&str> = Vec::new();
        for kink in &self.kinks {
            if kink.name.trim().is_empty() {
                return Err(CharacterError::new(
                    codes::INVALID_KINK,
                    "kink name 不能为空",
                ));
            }
            if kink.weight > 5 {
                return Err(CharacterError::new(
                    codes::INVALID_KINK,
                    format!("kink weight 必须在 0..=5，实际 {}", kink.weight),
                ));
            }
            if seen.contains(&kink.name.as_str()) {
                return Err(CharacterError::new(
                    codes::INVALID_KINK,
                    format!("kink 同名项重复：{}", kink.name),
                ));
            }
            seen.push(&kink.name);
        }
        for (name, dim) in [
            ("face", &self.face),
            ("body", &self.body),
            ("posture", &self.posture),
            ("genitals", &self.genitals),
            ("tension", &self.tension),
            ("ability", &self.ability),
        ] {
            if dim.tags.len() > 4 {
                return Err(CharacterError::validation(format!(
                    "anchor.{name}.tags 最多 4 项，实际 {}",
                    dim.tags.len()
                )));
            }
        }
        Ok(())
    }
}

fn dim_or_default(obj: &BTreeMap<String, Json>, name: &str) -> Result<Dimension, CharacterError> {
    match obj.get(name) {
        None => Ok(Dimension::default()),
        Some(value) => Dimension::from_json(&format!("anchor.{name}"), value),
    }
}

pub(crate) fn json_text(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => other.to_json_string(),
    }
}

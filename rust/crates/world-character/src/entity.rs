// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 实体档案 `EntityCard`：对应 `spec/schema/entity-card.v1.json` 的三类实体同构档案。
//!
//! - 最小必填：姓名 + 角色类型；`age` 可为 `None`（兼容历史导入卡与默认 Player）；
//! - 未知顶层/分区字段原样保留在 `extra` / `sections`，不在往返中丢失；
//! - `age` 仅可选自填，不做年龄核验/身份校验，也不作为亲密内容必填门槛；
//! - 未知顶层/分区字段原样保留在 `extra` / `sections`，不在往返中丢失；
//! - 可选 `body_profile`（体貌与第二性征/外生殖器解剖/生殖与泌尿健康/敏感度）
//!   由 Persona/角色卡/NPC 共用，缺项保持未设定、不编造；
//! - 不设 `orientation` 字段：原文只进 `extra_notes` 等自由文本，不转枚举标签、不参与匹配；
//! - 未填字段保持未设定，不补造。
#![forbid(unsafe_code)]

use crate::anchor::{AnchorProfile, Dimension, Kink, KinkRole, NormalizationNote};
use crate::error::{CharacterError, codes};
use crate::preferences::Preferences;
use std::collections::BTreeMap;
use world_core::Json;

/// 详细档案的八个分区（设计稿 §15.4 / entity-card.v1.json）。
pub const DETAIL_SECTIONS: [&str; 8] = [
    "appearance",
    "physiology",
    "capabilities",
    "psychology",
    "social",
    "possessions",
    "knowledge",
    "dynamic_state",
];

/// 成年年龄门槛。
pub const ADULT_AGE: u32 = 18;
/// 年龄上限（与 entity-card.v1.json 的 `maximum: 100000` 一致）。
pub const MAX_AGE: u32 = 100_000;

/// 实体角色类型：`player` / `character` / `npc`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleType {
    Player,
    Character,
    Npc,
}

impl RoleType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Character => "character",
            Self::Npc => "npc",
        }
    }

    pub fn parse(value: &Json) -> Result<Self, CharacterError> {
        match value.as_str() {
            Some("player") => Ok(Self::Player),
            Some("character") => Ok(Self::Character),
            Some("npc") => Ok(Self::Npc),
            other => Err(CharacterError::new(
                codes::INVALID_ROLE_TYPE,
                format!("role_type 只能是 player|character|npc，实际 {other:?}"),
            )),
        }
    }
}

/// 身份分区：姓名 + 年龄（可为空）+ 其他身份字段（别名/性别自述等）原样保留。
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub name: String,
    pub age: Option<u32>,
    pub extra: BTreeMap<String, Json>,
}

/// 归一化报告（旧字段归一逐条留痕）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NormalizationReport {
    pub notes: Vec<NormalizationNote>,
}

impl NormalizationReport {
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "notes".to_string(),
            Json::Array(self.notes.iter().map(NormalizationNote::to_json).collect()),
        );
        match self.notes.first() {
            Some(_) => {}
            None => {
                obj.insert("clean".to_string(), Json::from(true));
            }
        }
        Json::Object(obj)
    }
}

/// 实体同构档案（玩家 Persona / 角色卡角色 / NPC 共用）。
#[derive(Debug, Clone, PartialEq)]
pub struct EntityCard {
    pub role_type: RoleType,
    pub identity: Identity,
    /// 八个详细分区（只存出现的分区，原样 JSON）。
    pub sections: BTreeMap<String, Json>,
    pub anchor: Option<AnchorProfile>,
    pub preferences: Option<Preferences>,
    /// 可选的男性身体/生理静态档案（与 Persona/角色卡/NPC 共用；缺项不补造）。
    pub body_profile: Option<Json>,
    pub tags: Vec<String>,
    /// 自由补充文本（如旧“性取向”原文改写而来）。
    pub extra_notes: Option<String>,
    /// 不认识的顶层字段（`static_layer`、`source`、`assets` 等）原样保留。
    pub extra: BTreeMap<String, Json>,
}

impl EntityCard {
    /// 最小创建：只填角色类型 + 姓名 + 年龄；其余分区保持未设定。
    pub fn new_minimal(role_type: RoleType, name: &str, age: u32) -> Result<Self, CharacterError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CharacterError::new(codes::EMPTY_NAME, "姓名不能为空"));
        }
        if age > MAX_AGE {
            return Err(CharacterError::new(
                codes::INVALID_AGE,
                format!("年龄必须是 0..={MAX_AGE} 的整数，实际 {age}"),
            ));
        }
        Ok(Self {
            role_type,
            identity: Identity {
                name: name.to_string(),
                age: Some(age),
                extra: BTreeMap::new(),
            },
            sections: BTreeMap::new(),
            anchor: None,
            preferences: None,
            body_profile: None,
            tags: Vec::new(),
            extra_notes: None,
            extra: BTreeMap::new(),
        })
    }

    /// 默认 Player：“旅人”，age = None，不包含任何亲密字段，不臆造身份。
    pub fn default_player() -> Self {
        Self {
            role_type: RoleType::Player,
            identity: Identity {
                name: "旅人".to_string(),
                age: None,
                extra: BTreeMap::new(),
            },
            sections: BTreeMap::new(),
            anchor: None,
            preferences: None,
            body_profile: None,
            tags: Vec::new(),
            extra_notes: None,
            extra: BTreeMap::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.identity.name
    }

    pub fn age(&self) -> Option<u32> {
        self.identity.age
    }

    pub fn role_type(&self) -> RoleType {
        self.role_type
    }

    pub fn is_adult(&self) -> bool {
        self.identity.age.is_some_and(|age| age >= ADULT_AGE)
    }

    pub fn section(&self, name: &str) -> Option<&Json> {
        self.sections.get(name)
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn anchor(&self) -> Option<&AnchorProfile> {
        self.anchor.as_ref()
    }

    pub fn preferences(&self) -> Option<&Preferences> {
        self.preferences.as_ref()
    }

    pub fn body_profile(&self) -> Option<&Json> {
        self.body_profile.as_ref()
    }

    /// 是否包含亲密分区内容（年龄门禁依据）。
    pub fn has_intimate_content(&self) -> bool {
        self.anchor
            .as_ref()
            .is_some_and(AnchorProfile::has_intimate_content)
            || self
                .preferences
                .as_ref()
                .is_some_and(Preferences::has_intimate_content)
    }

    /// 从 JSON 解析并规范化；归一化记录见 `from_json_with_report`。
    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        Self::from_json_with_report(value).map(|(card, _)| card)
    }

    /// 从 JSON 解析、规范化并返回归一化报告（旧字段归一逐条留痕，不静默丢弃）。
    pub fn from_json_with_report(
        value: &Json,
    ) -> Result<(Self, NormalizationReport), CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("EntityCard 必须是 JSON 对象"));
        };
        let mut report = NormalizationReport::default();

        let role_type = match obj.get("role_type") {
            Some(raw) => RoleType::parse(raw)?,
            None => {
                return Err(CharacterError::new(
                    codes::INVALID_ROLE_TYPE,
                    "缺少 role_type（player|character|npc）",
                ));
            }
        };

        let identity = parse_identity(obj.get("identity"))?;

        let body_profile = match obj.get("body_profile") {
            None | Some(Json::Null) => None,
            Some(Json::Object(map)) => Some(Json::Object(map.clone())),
            Some(_) => {
                return Err(CharacterError::validation("body_profile 必须是对象"));
            }
        };
        let mut sections = BTreeMap::new();
        for name in DETAIL_SECTIONS {
            if let Some(section) = obj.get(name) {
                if !section.is_object() {
                    return Err(CharacterError::validation(format!(
                        "分区 {name} 必须是对象"
                    )));
                }
                sections.insert(name.to_string(), section.clone());
            }
        }

        let tags = match obj.get("tags") {
            None => Vec::new(),
            Some(raw) => {
                let Some(arr) = raw.as_array() else {
                    return Err(CharacterError::validation("tags 必须是字符串数组"));
                };
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(text) = item.as_str() else {
                        return Err(CharacterError::validation("tags 必须是字符串数组"));
                    };
                    out.push(text.to_string());
                }
                out
            }
        };

        let mut anchor = match obj.get("anchor") {
            None | Some(Json::Null) => None,
            Some(raw) => {
                let (profile, mut notes) = AnchorProfile::from_json_with_notes(raw)?;
                report.notes.append(&mut notes);
                Some(profile)
            }
        };

        let mut preferences = match obj.get("preferences") {
            None | Some(Json::Null) => None,
            Some(raw) => Some(Preferences::from_json(raw)?),
        };

        let mut extra_notes = match obj.get("extra_notes") {
            None | Some(Json::Null) => None,
            Some(raw) => {
                let Some(text) = raw.as_str() else {
                    return Err(CharacterError::validation("extra_notes 必须是字符串"));
                };
                Some(text.to_string())
            }
        };

        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if key == "schema_version"
                || key == "role_type"
                || key == "identity"
                || key == "anchor"
                || key == "preferences"
                || key == "body_profile"
                || key == "tags"
                || key == "extra_notes"
                || DETAIL_SECTIONS.contains(&key.as_str())
                || matches!(
                    key.as_str(),
                    "intimate" | "intimate_anatomy" | "intimacy_preferences" | "orientation"
                )
            {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }

        // identity 内的旧 orientation：同样只进自由文本，不进类型/序列化。
        if let Some(raw) = obj
            .get("identity")
            .and_then(Json::as_object)
            .and_then(|identity| identity.get("orientation"))
        {
            let text = crate::anchor::json_text(raw);
            let line = format!("性取向自述（仅自由文本保留，不参与匹配）：{text}");
            append_note_line(&mut extra_notes, &line);
            report.notes.push(NormalizationNote::new(
                "ORIENTATION_AS_FREE_TEXT",
                "identity.orientation",
                "不设 orientation 字段；原文已改写到 extra_notes 自由文本，不参与匹配",
            ));
        }

        // 旧 orientation：只进自由文本，不转枚举标签、不参与匹配。
        if let Some(raw) = obj.get("orientation") {
            let text = crate::anchor::json_text(raw);
            let line = format!("性取向自述（仅自由文本保留，不参与匹配）：{text}");
            append_note_line(&mut extra_notes, &line);
            report.notes.push(NormalizationNote::new(
                "ORIENTATION_AS_FREE_TEXT",
                "orientation",
                "不设 orientation 字段；原文已改写到 extra_notes 自由文本，不参与匹配",
            ));
        }

        // 旧 intimate / intimate_anatomy：归一到 anchor.extra，原文保留，按亲密分区做年龄门禁。
        for legacy_key in ["intimate", "intimate_anatomy"] {
            if let Some(raw) = obj.get(legacy_key) {
                let Some(dim) = raw.as_object() else {
                    return Err(CharacterError::validation(format!(
                        "{legacy_key} 必须是对象"
                    )));
                };
                let profile = anchor.get_or_insert_with(AnchorProfile::default);
                for (k, v) in dim {
                    profile
                        .extra
                        .insert(format!("legacy_{legacy_key}_{k}"), v.clone());
                }
                profile.extra.insert(
                    format!("legacy_{legacy_key}_raw"),
                    Json::Object(dim.clone()),
                );
                report.notes.push(NormalizationNote::new(
                    "LEGACY_INTIMATE_NORMALIZED",
                    legacy_key,
                    format!(
                        "旧 {legacy_key} 分区已归一到 anchor（原文保留），按亲密分区做年龄门禁"
                    ),
                ));
            }
        }

        // 旧 intimacy_preferences：归一到 preferences（原文保留在 extra，kinks 映射到 anchor.kinks）。
        if let Some(raw) = obj.get("intimacy_preferences") {
            let Some(legacy_obj) = raw.as_object() else {
                return Err(CharacterError::validation(
                    "intimacy_preferences 必须是对象",
                ));
            };
            let prefs = preferences.get_or_insert_with(Preferences::default);
            for field in ["boundaries", "limits"] {
                if let Some(list) = legacy_obj.get(field).and_then(Json::as_array) {
                    for item in list {
                        if let Some(text) = item.as_str() {
                            let target = if field == "boundaries" {
                                &mut prefs.boundaries
                            } else {
                                &mut prefs.limits
                            };
                            if !target.iter().any(|existing| existing == text) {
                                target.push(text.to_string());
                            }
                        }
                    }
                }
            }
            let mut converted = 0usize;
            if let Some(kinks) = legacy_obj.get("kinks").and_then(Json::as_array) {
                let profile = anchor.get_or_insert_with(AnchorProfile::default);
                for item in kinks {
                    let Some(kobj) = item.as_object() else {
                        continue;
                    };
                    let Some(name) = kobj.get("name").and_then(Json::as_str) else {
                        continue;
                    };
                    let name = name.trim();
                    if name.is_empty() || profile.kinks.iter().any(|k| k.name == name) {
                        continue;
                    }
                    let weight = match kobj.get("weight").and_then(Json::as_i64) {
                        Some(w) if (0..=5).contains(&w) => w as u8,
                        _ => match kobj.get("intensity").and_then(Json::as_str) {
                            Some("low") => 1,
                            Some("high") => 5,
                            _ => 3,
                        },
                    };
                    let role = KinkRole::parse(kobj.get("role").and_then(Json::as_str))
                        .unwrap_or(KinkRole::Switch);
                    if let Ok(kink) = Kink::new(name, weight, role) {
                        profile.kinks.push(kink);
                        converted += 1;
                    }
                }
            }
            prefs.extra.insert(
                "legacy_intimacy_preferences".to_string(),
                Json::Object(legacy_obj.clone()),
            );
            report.notes.push(NormalizationNote::new(
                "LEGACY_INTIMACY_PREFERENCES_NORMALIZED",
                "intimacy_preferences",
                format!(
                    "旧 intimacy_preferences 已归一到 preferences（boundaries/limits 合并、{converted} 个 kink 归一，原文保留在 preferences.extra.legacy_intimacy_preferences）"
                ),
            ));
        }

        let card = Self {
            role_type,
            identity,
            sections,
            anchor,
            preferences,
            body_profile,
            tags,
            extra_notes,
            extra,
        };
        card.validate()?;
        Ok((card, report))
    }

    /// 规范化序列化；不产生 `orientation` 字段。
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("schema_version".to_string(), Json::from(1u32));
        obj.insert("role_type".to_string(), Json::from(self.role_type.as_str()));
        let mut identity = BTreeMap::new();
        identity.insert("name".to_string(), Json::from(self.identity.name.clone()));
        identity.insert(
            "age".to_string(),
            self.identity
                .age
                .map_or(Json::Null, |age| Json::from(u64::from(age))),
        );
        for (key, value) in &self.identity.extra {
            if key == "name" || key == "age" || key == "orientation" {
                continue;
            }
            identity.insert(key.clone(), value.clone());
        }
        obj.insert("identity".to_string(), Json::Object(identity));
        for name in DETAIL_SECTIONS {
            if let Some(section) = self.sections.get(name) {
                obj.insert(name.to_string(), section.clone());
            }
        }
        if let Some(anchor) = &self.anchor {
            obj.insert("anchor".to_string(), anchor.to_json());
        }
        if let Some(preferences) = &self.preferences {
            obj.insert("preferences".to_string(), preferences.to_json());
        }
        if let Some(body_profile) = &self.body_profile {
            obj.insert("body_profile".to_string(), body_profile.clone());
        }
        if !self.tags.is_empty() {
            obj.insert(
                "tags".to_string(),
                Json::Array(self.tags.iter().cloned().map(Json::from).collect()),
            );
        }
        if let Some(extra_notes) = &self.extra_notes {
            obj.insert("extra_notes".to_string(), Json::from(extra_notes.clone()));
        }
        for (key, value) in &self.extra {
            if key == "orientation"
                || key == "role_type"
                || key == "identity"
                || key == "schema_version"
                || DETAIL_SECTIONS.contains(&key.as_str())
                || matches!(
                    key.as_str(),
                    "anchor" | "preferences" | "body_profile" | "tags" | "extra_notes"
                )
            {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    /// 校验：姓名非空、年龄合法、锚定/偏好合法、亲密分区年龄门禁。
    pub fn validate(&self) -> Result<(), CharacterError> {
        if self.identity.name.trim().is_empty() {
            return Err(CharacterError::new(codes::EMPTY_NAME, "姓名不能为空"));
        }
        if let Some(age) = self.identity.age {
            if age > MAX_AGE {
                return Err(CharacterError::new(
                    codes::INVALID_AGE,
                    format!("年龄必须是 0..={MAX_AGE} 的整数，实际 {age}"),
                ));
            }
        }
        if let Some(anchor) = &self.anchor {
            anchor.validate()?;
        }
        if let Some(preferences) = &self.preferences {
            preferences.validate()?;
        }
        if let Some(body_profile) = &self.body_profile {
            if !body_profile.is_object() {
                return Err(CharacterError::validation("body_profile 必须是对象"));
            }
        }
        // 年龄仅可选自填，不做强制拦截/核验；亲密字段不再要求年龄必填。
        Ok(())
    }
}

fn parse_identity(raw: Option<&Json>) -> Result<Identity, CharacterError> {
    let Some(raw) = raw else {
        return Err(CharacterError::new(codes::EMPTY_NAME, "缺少 identity 分区"));
    };
    let Some(obj) = raw.as_object() else {
        return Err(CharacterError::validation("identity 必须是对象"));
    };
    let name = obj
        .get("name")
        .and_then(Json::as_str)
        .map(str::trim)
        .unwrap_or("");
    if name.is_empty() {
        return Err(CharacterError::new(codes::EMPTY_NAME, "姓名不能为空"));
    }
    let age = match obj.get("age") {
        None | Some(Json::Null) => None,
        Some(value) => {
            let Some(num) = value.as_i64() else {
                return Err(CharacterError::new(
                    codes::INVALID_AGE,
                    "年龄必须是整数或 null",
                ));
            };
            if !(0..=i64::from(MAX_AGE)).contains(&num) {
                return Err(CharacterError::new(
                    codes::INVALID_AGE,
                    format!("年龄必须是 0..={MAX_AGE} 的整数，实际 {num}"),
                ));
            }
            Some(num as u32)
        }
    };
    let mut extra = BTreeMap::new();
    for (key, val) in obj {
        if key == "name" || key == "age" {
            continue;
        }
        if key == "orientation" {
            continue;
        }
        extra.insert(key.clone(), val.clone());
    }
    Ok(Identity {
        name: name.to_string(),
        age,
        extra,
    })
}

fn append_note_line(notes: &mut Option<String>, line: &str) {
    match notes {
        Some(existing) if !existing.is_empty() => {
            existing.push('\n');
            existing.push_str(line);
        }
        _ => *notes = Some(line.to_string()),
    }
}

#[allow(dead_code)]
fn _dimension_type_anchor(_: &Dimension) {}

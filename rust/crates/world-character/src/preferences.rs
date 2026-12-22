// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 玩家 / NPC 偏好卡（设计稿 §11.62）。
//!
//! `want_l1` / `bonus` / `exclude` 与 15 个 L1 标签表对齐并去重；
//! `boundaries` / `limits` 为硬边界，原样保留（后续提示词与规则必须尊重）。
#![forbid(unsafe_code)]

use crate::error::CharacterError;
use crate::l1::validate_preference_tags;
use std::collections::BTreeMap;
use world_core::Json;

/// 玩家 / NPC 偏好卡。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preferences {
    pub want_l1: Vec<String>,
    pub bonus: Vec<String>,
    pub exclude: Vec<String>,
    /// 硬边界：原样保留，不删改。
    pub boundaries: Vec<String>,
    /// 硬上限：原样保留，不删改。
    pub limits: Vec<String>,
    pub free_text: String,
    /// 未知字段（含旧 `intimacy_preferences` 原文）原样保留，不丢弃。
    pub extra: BTreeMap<String, Json>,
}

impl Preferences {
    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("preferences 必须是对象"));
        };
        let want_l1 = string_list(obj, "want_l1", "preferences.want_l1")?;
        let bonus = string_list(obj, "bonus", "preferences.bonus")?;
        let exclude = string_list(obj, "exclude", "preferences.exclude")?;
        let boundaries = string_list(obj, "boundaries", "preferences.boundaries")?;
        let limits = string_list(obj, "limits", "preferences.limits")?;
        let mut free_text = String::new();
        if let Some(raw_free) = obj.get("free_text") {
            let Some(text) = raw_free.as_str() else {
                return Err(CharacterError::validation(
                    "preferences.free_text 必须是字符串",
                ));
            };
            free_text = text.to_string();
        }
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "want_l1" | "bonus" | "exclude" | "boundaries" | "limits" | "free_text"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        let mut prefs = Self {
            want_l1: validate_preference_tags("want_l1", &want_l1)?,
            bonus: validate_preference_tags("bonus", &bonus)?,
            exclude: validate_preference_tags("exclude", &exclude)?,
            boundaries,
            limits,
            free_text,
            extra,
        };
        if let Some(raw) = obj.get("orientation") {
            let text = crate::anchor::json_text(raw);
            let line = format!("性取向自述（仅自由文本保留，不参与匹配）：{text}");
            prefs.free_text = if prefs.free_text.is_empty() {
                line
            } else {
                format!("{}\n{line}", prefs.free_text)
            };
            prefs.extra.remove("orientation");
        }
        Ok(prefs)
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "want_l1".to_string(),
            Json::Array(self.want_l1.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "bonus".to_string(),
            Json::Array(self.bonus.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "exclude".to_string(),
            Json::Array(self.exclude.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "boundaries".to_string(),
            Json::Array(self.boundaries.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "limits".to_string(),
            Json::Array(self.limits.iter().cloned().map(Json::from).collect()),
        );
        obj.insert("free_text".to_string(), Json::from(self.free_text.clone()));
        for (key, value) in &self.extra {
            if key == "orientation" {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    pub fn validate(&self) -> Result<(), CharacterError> {
        validate_preference_tags("want_l1", &self.want_l1)?;
        validate_preference_tags("bonus", &self.bonus)?;
        validate_preference_tags("exclude", &self.exclude)?;
        Ok(())
    }

    /// 是否含归一到 `extra` 的旧亲密偏好原文（年龄门禁依据）。
    pub fn has_intimate_content(&self) -> bool {
        self.extra
            .keys()
            .any(|key| key.starts_with("legacy_intimacy_preferences"))
    }
}

fn string_list(
    obj: &BTreeMap<String, Json>,
    key: &str,
    path: &str,
) -> Result<Vec<String>, CharacterError> {
    let Some(raw) = obj.get(key) else {
        return Ok(Vec::new());
    };
    let Some(arr) = raw.as_array() else {
        return Err(CharacterError::validation(format!(
            "{path} 必须是字符串数组"
        )));
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(text) = item.as_str() else {
            return Err(CharacterError::validation(format!(
                "{path} 必须是字符串数组"
            )));
        };
        out.push(text.to_string());
    }
    Ok(out)
}

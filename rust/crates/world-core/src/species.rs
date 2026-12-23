// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 物种/发情设定参数（M3.2-S6 · G6）：角色实体上的可选 `species_profile`。
//!
//! - 结构：`{ cycle_days, estrus_phase, reflex_flags }`，全部可选、缺省即中性（`0` / 空 / 空列表）；
//! - **设定优先、不纠正不评判**：不做现实基线校验（任何 `cycle_days` 数值都按设定接受）；
//! - 未知键原样保存在 `extra`；字段类型不符按缺省中性读，不让整个世界状态解析失败；
//! - 只读静态档案：`world-patch` 不可写（实体静态字段受保护）。
#![forbid(unsafe_code)]

use crate::json::Json;
use std::collections::BTreeMap;

/// 角色档案上的可选字段名。
pub const SPECIES_PROFILE_KEY: &str = "species_profile";

/// 发情期判定视为「未处于发情期」的保留词（大小写不敏感）。
pub const NEUTRAL_ESTRUS_PHASES: [&str; 4] = ["", "none", "neutral", "未设定"];

/// 物种/发情设定档案（缺省中性）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpeciesProfile {
    /// 周期天数；`0` 表示未设定（中性）。
    pub cycle_days: u32,
    /// 发情期阶段标签（自由文本，如 `estrus` / `follicular` / `luteal`）；空或中性保留词 = 未设定。
    pub estrus_phase: String,
    /// 反射/体质标签（自由文本列表，如声明的怕热/敏感等）；缺省空列表。
    pub reflex_flags: Vec<String>,
    /// 未知键原样保留。
    pub extra: BTreeMap<String, Json>,
}

impl SpeciesProfile {
    /// 从 `species_profile` 值宽松解析：`null`/非对象 → `None`；缺字段/类型不符 → 对应字段中性默认。
    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        let mut profile = Self::default();
        for (key, val) in obj {
            match key.as_str() {
                "cycle_days" => {
                    if let Some(n) = val.as_u64() {
                        profile.cycle_days = u32::try_from(n).unwrap_or(u32::MAX);
                    }
                }
                "estrus_phase" => {
                    if let Some(s) = val.as_str() {
                        profile.estrus_phase = s.trim().to_string();
                    }
                }
                "reflex_flags" => {
                    if let Some(list) = val.as_array() {
                        for item in list {
                            if let Some(flag) = item.as_str() {
                                let flag = flag.trim();
                                if !flag.is_empty() {
                                    profile.reflex_flags.push(flag.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {
                    profile.extra.insert(key.clone(), val.clone());
                }
            }
        }
        Some(profile)
    }

    /// 从角色实体读可选档案：缺失或 `null` → `None`（中性，不强制）。
    pub fn from_entity(entity: &Json) -> Option<Self> {
        match entity.get(SPECIES_PROFILE_KEY) {
            None | Some(Json::Null) => None,
            Some(value) => Self::from_json(value),
        }
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "cycle_days".to_string(),
            Json::from(i64::from(self.cycle_days)),
        );
        obj.insert(
            "estrus_phase".to_string(),
            Json::from(self.estrus_phase.clone()),
        );
        obj.insert(
            "reflex_flags".to_string(),
            Json::Array(self.reflex_flags.iter().cloned().map(Json::from).collect()),
        );
        for (key, val) in &self.extra {
            if matches!(key.as_str(), "cycle_days" | "estrus_phase" | "reflex_flags") {
                continue;
            }
            obj.insert(key.clone(), val.clone());
        }
        Json::Object(obj)
    }

    /// 是否处于发情期（仅按设定标签判断，不推断、不校验现实周期）。
    pub fn is_estrus_active(&self) -> bool {
        let phase = self.estrus_phase.trim().to_ascii_lowercase();
        !NEUTRAL_ESTRUS_PHASES.contains(&phase.as_str())
    }

    pub fn has_flag(&self, flag: &str) -> bool {
        self.reflex_flags.iter().any(|f| f == flag)
    }

    /// 是否完全中性（未设定）。
    pub fn is_neutral(&self) -> bool {
        self.cycle_days == 0 && !self.is_estrus_active() && self.reflex_flags.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn species_profile_default_neutral_and_values_take_effect() {
        let empty = Json::object(vec![]);
        assert!(
            SpeciesProfile::from_entity(&empty).is_none(),
            "缺省 null/不强制"
        );
        let null_entity = Json::object(vec![("species_profile", Json::Null)]);
        assert!(SpeciesProfile::from_entity(&null_entity).is_none());
        let neutral = SpeciesProfile::from_json(&Json::object(vec![])).expect("空对象 → 中性档案");
        assert_eq!(neutral.cycle_days, 0);
        assert!(!neutral.is_estrus_active());
        assert!(neutral.reflex_flags.is_empty());
        assert!(neutral.is_neutral());

        let given = Json::object(vec![
            ("cycle_days", Json::from(3i64)),
            ("estrus_phase", Json::from("estrus")),
            (
                "reflex_flags",
                Json::Array(vec![Json::from("cold_sensitive")]),
            ),
            ("custom_note", Json::from("作者自定义")),
        ]);
        let entity = Json::object(vec![("species_profile", given.clone())]);
        let parsed = SpeciesProfile::from_entity(&entity).expect("给值生效");
        assert_eq!(parsed.cycle_days, 3, "不做现实基线校验，设定优先");
        assert!(parsed.is_estrus_active());
        assert!(parsed.has_flag("cold_sensitive"));
        assert!(!parsed.is_neutral());
        assert_eq!(
            parsed.extra.get("custom_note").and_then(Json::as_str),
            Some("作者自定义")
        );
        // 往返保留自定义键。
        let roundtrip = SpeciesProfile::from_json(&parsed.to_json()).expect("往返");
        assert_eq!(roundtrip, parsed);
        // 中性保留词不算发情。
        for phase in ["none", "neutral", "未设定", ""] {
            let p = SpeciesProfile {
                estrus_phase: phase.to_string(),
                ..SpeciesProfile::default()
            };
            assert!(!p.is_estrus_active(), "{phase}");
        }
    }
}

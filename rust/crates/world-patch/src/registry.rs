// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 变量注册表与 JSON Pointer 解析：决定哪些路径可写、值的类型与范围。
//!
//! 所有校验/预览/应用/commit_turn 共用同一注册表与校验器，不存在第二套逻辑。
#![forbid(unsafe_code)]

use crate::error::PatchError;
use std::collections::BTreeMap;
use world_core::Json;

/// 受保护字段（权威字段，禁止写入）：任何出现在顶层的这些键一律 `PROTECTED_PATH`。
pub const PROTECTED_TOP_LEVEL: [&str; 15] = [
    "world_id",
    "seed",
    "rev",
    "epoch",
    "tick",
    "clock_minutes",
    "counters",
    "events",
    "event_log",
    "snapshots",
    "schema_version",
    "state_hash",
    "content_hash",
    "saved_at",
    "created_at",
];

/// 受保护的 `/world/<key>` 变量名。
pub const PROTECTED_WORLD_KEYS: [&str; 8] = [
    "world_id",
    "seed",
    "rev",
    "epoch",
    "tick",
    "clock_minutes",
    "counters",
    "events",
];

/// 关系阶段合法值（设计稿 0..6 / X / 4p）。
pub const STAGES: [&str; 9] = ["0", "1", "2", "3", "4", "5", "6", "X", "4p"];

/// 关系质量五变量（M3.2-S6 · G7）：整型 0..=100；字段名与 S5 `turn_delta` 读取的
/// `relationships.<key>.quality.{trust,intimacy,power_gap,dependence,conflict}` 完全一致。
pub const RELATIONSHIP_QUALITY_FIELDS: [&str; 5] =
    ["trust", "intimacy", "power_gap", "dependence", "conflict"];

/// 值类型与范围约束。
#[derive(Debug, Clone, PartialEq)]
pub enum ValueKind {
    String {
        max_len: usize,
        allow_empty: bool,
    },
    Integer {
        min: i64,
        max: i64,
    },
    Number {
        min: f64,
        max: f64,
    },
    Bool,
    StringEnum(Vec<String>),
    /// 关系阶段：整数 0..=6 或 `"0".."6"/"X"/"4p"`。
    Stage,
    /// 场景锚点（M3.2-S6 · G8）：字符串 ≤120 字符，或对象（仅 material/light/acoustics 三键，
    /// 每个值是非空字符串 ≤48 字符）。
    SceneAnchor,
}

/// 场景锚点对象允许的键（材质 / 光线 / 声学），顺序固定。
pub const SCENE_ANCHOR_KEYS: [&str; 3] = ["material", "light", "acoustics"];
/// 场景锚点字符串上限与单键值上限。
pub const SCENE_ANCHOR_MAX_CHARS: usize = 120;
pub const SCENE_ANCHOR_VALUE_MAX_CHARS: usize = 48;

impl ValueKind {
    pub fn validate(&self, value: &Json) -> Result<(), PatchError> {
        match self {
            Self::String {
                max_len,
                allow_empty,
            } => match value {
                Json::String(s) => {
                    if !allow_empty && s.trim().is_empty() {
                        return Err(PatchError::validation("TYPE_MISMATCH", "字符串不能为空"));
                    }
                    if s.chars().count() > *max_len {
                        return Err(PatchError::validation(
                            "OUT_OF_RANGE",
                            format!("字符串长度超过上限 {max_len}"),
                        ));
                    }
                    Ok(())
                }
                _ => Err(PatchError::validation("TYPE_MISMATCH", "需要字符串")),
            },
            Self::Integer { min, max } => match value {
                Json::Number(num) => match num.as_i64() {
                    Some(v) if v >= *min && v <= *max => Ok(()),
                    Some(_) => Err(PatchError::validation(
                        "OUT_OF_RANGE",
                        format!("整数必须在 {min}..={max}"),
                    )),
                    None => Err(PatchError::validation("TYPE_MISMATCH", "需要整数")),
                },
                _ => Err(PatchError::validation("TYPE_MISMATCH", "需要整数")),
            },
            Self::Number { min, max } => match value.as_f64() {
                Some(v) if v.is_finite() && v >= *min && v <= *max => Ok(()),
                Some(_) => Err(PatchError::validation(
                    "OUT_OF_RANGE",
                    format!("数值必须在 {min}..={max}"),
                )),
                None => Err(PatchError::validation("TYPE_MISMATCH", "需要数值")),
            },
            Self::Bool => match value {
                Json::Bool(_) => Ok(()),
                _ => Err(PatchError::validation("TYPE_MISMATCH", "需要布尔值")),
            },
            Self::StringEnum(allowed) => match value {
                Json::String(s) if allowed.iter().any(|a| a == s) => Ok(()),
                Json::String(_) => {
                    Err(PatchError::validation("OUT_OF_RANGE", "值不在允许的枚举内"))
                }
                _ => Err(PatchError::validation("TYPE_MISMATCH", "需要枚举字符串")),
            },
            Self::SceneAnchor => match value {
                Json::String(s) => {
                    if s.trim().is_empty() {
                        return Err(PatchError::validation("TYPE_MISMATCH", "场景锚点不能为空"));
                    }
                    if s.chars().count() > SCENE_ANCHOR_MAX_CHARS {
                        return Err(PatchError::validation(
                            "OUT_OF_RANGE",
                            format!("场景锚点字符串长度超过上限 {SCENE_ANCHOR_MAX_CHARS}"),
                        ));
                    }
                    Ok(())
                }
                Json::Object(map) => {
                    if map.is_empty() {
                        return Err(PatchError::validation(
                            "OUT_OF_RANGE",
                            "场景锚点对象不能为空",
                        ));
                    }
                    if map.len() > SCENE_ANCHOR_KEYS.len() {
                        return Err(PatchError::validation(
                            "OUT_OF_RANGE",
                            format!("场景锚点最多 {} 个键", SCENE_ANCHOR_KEYS.len()),
                        ));
                    }
                    for (key, val) in map {
                        if !SCENE_ANCHOR_KEYS.contains(&key.as_str()) {
                            return Err(PatchError::validation(
                                "UNKNOWN_PATH",
                                format!("场景锚点只支持 material/light/acoustics：{key}"),
                            ));
                        }
                        match val {
                            Json::String(s) => {
                                if s.trim().is_empty() {
                                    return Err(PatchError::validation(
                                        "TYPE_MISMATCH",
                                        format!("场景锚点 {key} 不能为空"),
                                    ));
                                }
                                if s.chars().count() > SCENE_ANCHOR_VALUE_MAX_CHARS {
                                    return Err(PatchError::validation(
                                        "OUT_OF_RANGE",
                                        format!(
                                            "场景锚点 {key} 超过上限 {SCENE_ANCHOR_VALUE_MAX_CHARS} 字符"
                                        ),
                                    ));
                                }
                            }
                            _ => {
                                return Err(PatchError::validation(
                                    "TYPE_MISMATCH",
                                    format!("场景锚点 {key} 需要字符串"),
                                ));
                            }
                        }
                    }
                    Ok(())
                }
                _ => Err(PatchError::validation(
                    "TYPE_MISMATCH",
                    "场景锚点需要字符串或对象",
                )),
            },
            Self::Stage => match value {
                Json::String(s) if STAGES.contains(&s.as_str()) => Ok(()),
                Json::String(_) => Err(PatchError::validation(
                    "OUT_OF_RANGE",
                    "关系阶段不在合法集合内",
                )),
                Json::Number(num) => match num.as_i64() {
                    Some(v) if (0..=6).contains(&v) => Ok(()),
                    _ => Err(PatchError::validation(
                        "OUT_OF_RANGE",
                        "关系阶段整数必须在 0..=6",
                    )),
                },
                _ => Err(PatchError::validation(
                    "TYPE_MISMATCH",
                    "关系阶段需要字符串或整数",
                )),
            },
        }
    }
}

/// 解析后的可写目标（实体/关系引用的存在性由状态校验器检查）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    WorldVar {
        key: String,
    },
    EntityField {
        entity_id: String,
        field: String,
    },
    RelationshipField {
        rel_id: String,
        field: String,
    },
    /// `/entities/<entity_id>/garments/<garment_id>/<field>`（M3.2-S4 衣物状态机）。
    GarmentField {
        entity_id: String,
        garment_id: String,
        field: String,
    },
}

/// 变量注册表（白名单）。
#[derive(Debug, Clone, PartialEq)]
pub struct VariableRegistry {
    pub world: BTreeMap<String, ValueKind>,
    pub entity_fields: BTreeMap<String, ValueKind>,
    pub relationship_fields: BTreeMap<String, ValueKind>,
    pub garment_fields: BTreeMap<String, ValueKind>,
}

impl Default for VariableRegistry {
    fn default() -> Self {
        Self::default_m4()
    }
}

impl VariableRegistry {
    /// M4 默认白名单（M3.2-S4 增衣物字段）。
    pub fn default_m4() -> Self {
        let mut registry = Self {
            world: BTreeMap::new(),
            entity_fields: BTreeMap::new(),
            relationship_fields: BTreeMap::new(),
            garment_fields: BTreeMap::new(),
        };
        registry.register_world_var(
            "time",
            ValueKind::String {
                max_len: 64,
                allow_empty: false,
            },
        );
        registry.register_world_var(
            "location",
            ValueKind::String {
                max_len: 64,
                allow_empty: false,
            },
        );
        registry.register_world_var(
            "weather",
            ValueKind::String {
                max_len: 64,
                allow_empty: false,
            },
        );
        registry.register_world_var(
            "day",
            ValueKind::Integer {
                min: 0,
                max: 10_000_000,
            },
        );
        registry.register_world_var(
            "tide",
            ValueKind::Number {
                min: 0.0,
                max: 10.0,
            },
        );
        // M3.2-S6（G8）：场景锚点（材质/光线/声学）结构化只读锚点，经现有 register_world_var 机制可写。
        registry.register_world_var("scene_anchor", ValueKind::SceneAnchor);
        for field in ["location", "health", "mood", "status"] {
            registry.register_entity_field(
                field,
                ValueKind::String {
                    max_len: 64,
                    allow_empty: false,
                },
            );
        }
        registry.register_relationship_field("stage", ValueKind::Stage);
        registry.register_relationship_field(
            "label",
            ValueKind::String {
                max_len: 64,
                allow_empty: true,
            },
        );
        // M3.2-S6（G7）：关系质量五变量白名单（整型 0..=100，落在 relationships.<key>.quality 下）。
        for field in RELATIONSHIP_QUALITY_FIELDS {
            registry.register_relationship_field(field, ValueKind::Integer { min: 0, max: 100 });
        }
        // M3.2-S4：衣物状态机字段（只注册 position/open_state/covered/strain/worn_by/slot）。
        registry.register_garment_field(
            "worn_by",
            ValueKind::String {
                max_len: 64,
                allow_empty: true,
            },
        );
        registry.register_garment_field(
            "slot",
            ValueKind::StringEnum(
                world_core::GarmentSlot::ALL
                    .iter()
                    .map(|s| s.as_str().to_string())
                    .collect(),
            ),
        );
        registry.register_garment_field(
            "position",
            ValueKind::StringEnum(
                world_core::GarmentPosition::ALL
                    .iter()
                    .map(|s| s.as_str().to_string())
                    .collect(),
            ),
        );
        registry.register_garment_field(
            "open_state",
            ValueKind::StringEnum(
                world_core::OpenState::ALL
                    .iter()
                    .map(|s| s.as_str().to_string())
                    .collect(),
            ),
        );
        registry.register_garment_field("covered", ValueKind::Bool);
        registry.register_garment_field("strain", ValueKind::Integer { min: 0, max: 3 });
        registry
    }

    pub fn register_garment_field(&mut self, field: &str, kind: ValueKind) {
        self.garment_fields.insert(field.to_string(), kind);
    }

    pub fn register_world_var(&mut self, key: &str, kind: ValueKind) {
        self.world.insert(key.to_string(), kind);
    }

    pub fn register_entity_field(&mut self, field: &str, kind: ValueKind) {
        self.entity_fields.insert(field.to_string(), kind);
    }

    pub fn register_relationship_field(&mut self, field: &str, kind: ValueKind) {
        self.relationship_fields.insert(field.to_string(), kind);
    }

    /// 分类路径（不做实体/关系存在性检查）；保护字段/未知路径/非法路径在此拒绝。
    pub fn classify(&self, path: &str) -> Result<(Target, ValueKind), PatchError> {
        let segments = parse_pointer(path)?;
        let first = segments[0].as_str();
        if PROTECTED_TOP_LEVEL.contains(&first) {
            return Err(PatchError::validation(
                "PROTECTED_PATH",
                format!("受保护字段不可写入：{first}"),
            ));
        }
        match first {
            "world" => {
                if segments.len() != 2 {
                    return Err(if segments.len() == 1 {
                        PatchError::validation("PROTECTED_PATH", "不能整体替换 /world")
                    } else {
                        PatchError::validation("UNKNOWN_PATH", "未注册的世界变量路径")
                    });
                }
                let key = &segments[1];
                if PROTECTED_WORLD_KEYS.contains(&key.as_str()) {
                    return Err(PatchError::validation(
                        "PROTECTED_PATH",
                        format!("受保护的世界变量：{key}"),
                    ));
                }
                let kind = self.world.get(key).ok_or_else(|| {
                    PatchError::validation("UNKNOWN_PATH", format!("未注册的世界变量：{key}"))
                })?;
                Ok((Target::WorldVar { key: key.clone() }, kind.clone()))
            }
            "entities" => {
                if segments.len() < 3 {
                    return Err(PatchError::validation(
                        "PROTECTED_PATH",
                        "不能整体替换实体集合",
                    ));
                }
                let entity_id = &segments[1];
                if entity_id.is_empty() {
                    return Err(PatchError::validation("INVALID_PATH", "实体 id 不能为空"));
                }
                if segments[2] == "garments" {
                    // M3.2-S4：`/entities/<id>/garments/<garment_id>/<field>`；整表/整件替换仍拒。
                    if segments.len() < 5 {
                        return Err(PatchError::validation(
                            "PROTECTED_PATH",
                            "不能整体替换衣物集合或整件衣物状态，只能逐字段写入",
                        ));
                    }
                    if segments.len() != 5 {
                        return Err(PatchError::validation(
                            "UNKNOWN_PATH",
                            "衣物路径只支持 /entities/<id>/garments/<garment_id>/<field>",
                        ));
                    }
                    let garment_id = &segments[3];
                    if garment_id.is_empty() {
                        return Err(PatchError::validation("INVALID_PATH", "衣物 id 不能为空"));
                    }
                    let field = &segments[4];
                    let kind = self.garment_fields.get(field).ok_or_else(|| {
                        PatchError::validation("UNKNOWN_PATH", format!("未注册的衣物字段：{field}"))
                    })?;
                    return Ok((
                        Target::GarmentField {
                            entity_id: entity_id.clone(),
                            garment_id: garment_id.clone(),
                            field: field.clone(),
                        },
                        kind.clone(),
                    ));
                }
                if segments[2] == "body_topology" || segments[2] == "topology" {
                    return Err(PatchError::validation(
                        "PROTECTED_PATH",
                        "body_topology 是角色档案真值受保护字段，不可经 patch 改写",
                    ));
                }
                if segments[2] != "dynamic_state" {
                    return Err(PatchError::validation(
                        "PROTECTED_PATH",
                        "实体静态字段受保护，只能写 dynamic_state 与 garments",
                    ));
                }
                if segments.len() != 4 {
                    return Err(PatchError::validation(
                        "UNKNOWN_PATH",
                        "实体动态状态只支持单层字段",
                    ));
                }
                let field = &segments[3];
                let kind = self.entity_fields.get(field).ok_or_else(|| {
                    PatchError::validation("UNKNOWN_PATH", format!("未注册的实体动态字段：{field}"))
                })?;
                Ok((
                    Target::EntityField {
                        entity_id: entity_id.clone(),
                        field: field.clone(),
                    },
                    kind.clone(),
                ))
            }
            "relationships" => {
                if segments.len() < 3 {
                    return Err(PatchError::validation(
                        "PROTECTED_PATH",
                        "关系整体字段受保护",
                    ));
                }
                let rel_id = &segments[1];
                if rel_id.is_empty() {
                    return Err(PatchError::validation("INVALID_PATH", "关系 id 不能为空"));
                }
                if segments.len() != 3 {
                    return Err(PatchError::validation(
                        "UNKNOWN_PATH",
                        "关系字段只支持单层路径",
                    ));
                }
                let field = &segments[2];
                let kind = self.relationship_fields.get(field).ok_or_else(|| {
                    PatchError::validation("UNKNOWN_PATH", format!("未注册的关系字段：{field}"))
                })?;
                Ok((
                    Target::RelationshipField {
                        rel_id: rel_id.clone(),
                        field: field.clone(),
                    },
                    kind.clone(),
                ))
            }
            _ => Err(PatchError::validation(
                "UNKNOWN_PATH",
                format!("未注册的路径前缀：{first}"),
            )),
        }
    }
}

/// 解析 JSON Pointer 风格路径（`/a/b`；支持 `~0`/`~1` 转义；拒绝空段与尾斜杠）。
pub fn parse_pointer(path: &str) -> Result<Vec<String>, PatchError> {
    if !path.starts_with('/') || path.len() < 2 {
        return Err(PatchError::validation(
            "INVALID_PATH",
            "path 必须是以 / 开头的 JSON Pointer",
        ));
    }
    if path.chars().any(char::is_whitespace) {
        return Err(PatchError::validation("INVALID_PATH", "path 不能包含空白"));
    }
    let mut segments = Vec::new();
    for raw in path[1..].split('/') {
        if raw.is_empty() {
            return Err(PatchError::validation(
                "INVALID_PATH",
                "path 不能包含空段或尾斜杠",
            ));
        }
        let mut decoded = String::with_capacity(raw.len());
        let mut chars = raw.chars();
        while let Some(ch) = chars.next() {
            if ch == '~' {
                match chars.next() {
                    Some('0') => decoded.push('~'),
                    Some('1') => decoded.push('/'),
                    _ => {
                        return Err(PatchError::validation(
                            "INVALID_PATH",
                            "JSON Pointer 转义非法",
                        ));
                    }
                }
            } else {
                decoded.push(ch);
            }
        }
        segments.push(decoded);
    }
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_registered_and_rejects_protected_and_unknown() {
        let registry = VariableRegistry::default_m4();
        assert!(matches!(
            registry.classify("/world/time").expect("世界时间已注册").0,
            Target::WorldVar { .. }
        ));
        assert!(matches!(
            registry
                .classify("/entities/ent-lin/dynamic_state/health")
                .expect("实体动态字段已注册")
                .0,
            Target::EntityField { .. }
        ));
        assert!(matches!(
            registry
                .classify("/relationships/rel-lin/stage")
                .expect("关系阶段已注册")
                .0,
            Target::RelationshipField { .. }
        ));
        assert_eq!(
            registry.classify("/world_id").expect_err("受保护").code(),
            "PROTECTED_PATH"
        );
        assert_eq!(
            registry.classify("/rev").expect_err("受保护").code(),
            "PROTECTED_PATH"
        );
        assert_eq!(
            registry
                .classify("/entities/ent-lin/name")
                .expect_err("实体静态字段受保护")
                .code(),
            "PROTECTED_PATH"
        );
        assert_eq!(
            registry
                .classify("/world/unknown_key")
                .expect_err("未注册")
                .code(),
            "UNKNOWN_PATH"
        );
        assert_eq!(
            registry.classify("world/time").expect_err("非法").code(),
            "INVALID_PATH"
        );
        assert_eq!(
            registry
                .classify("/world/time/extra")
                .expect_err("多段")
                .code(),
            "UNKNOWN_PATH"
        );
    }

    #[test]
    fn relationship_quality_five_fields_are_whitelisted_and_bounded() {
        let registry = VariableRegistry::default_m4();
        for field in RELATIONSHIP_QUALITY_FIELDS {
            let path = format!("/relationships/player->npc/{field}");
            let (target, kind) = registry.classify(&path).expect("五变量已注册");
            assert!(
                matches!(target, Target::RelationshipField { .. }),
                "{field}"
            );
            assert_eq!(kind, ValueKind::Integer { min: 0, max: 100 }, "{field}");
            assert!(kind.validate(&Json::from(0i64)).is_ok());
            assert!(kind.validate(&Json::from(100i64)).is_ok());
            assert_eq!(
                kind.validate(&Json::from(101i64)).expect_err("越界").code(),
                "OUT_OF_RANGE"
            );
            assert_eq!(
                kind.validate(&Json::from(-1i64)).expect_err("负数").code(),
                "OUT_OF_RANGE"
            );
            assert_eq!(
                kind.validate(&Json::from("50")).expect_err("类型错").code(),
                "TYPE_MISMATCH"
            );
        }
        // 整表 / 整关系替换仍拒；未注册字段拒。
        assert_eq!(
            registry
                .classify("/relationships/player->npc")
                .expect_err("整关系替换")
                .code(),
            "PROTECTED_PATH"
        );
        assert_eq!(
            registry
                .classify("/relationships/player->npc/quality")
                .expect_err("quality 整表替换")
                .code(),
            "UNKNOWN_PATH"
        );
        assert_eq!(
            registry
                .classify("/relationships/player->npc/love")
                .expect_err("未注册字段")
                .code(),
            "UNKNOWN_PATH"
        );
        // 既有 stage/label 仍在。
        assert!(
            registry
                .classify("/relationships/player->npc/stage")
                .is_ok()
        );
        assert!(
            registry
                .classify("/relationships/player->npc/label")
                .is_ok()
        );
    }

    #[test]
    fn value_kinds_validate_type_and_range() {
        let string = ValueKind::String {
            max_len: 4,
            allow_empty: false,
        };
        assert!(string.validate(&Json::from("子夜")).is_ok());
        assert_eq!(
            string
                .validate(&Json::from(12i64))
                .expect_err("类型")
                .code(),
            "TYPE_MISMATCH"
        );
        assert_eq!(
            string
                .validate(&Json::from("超过四个字"))
                .expect_err("超长")
                .code(),
            "OUT_OF_RANGE"
        );
        let integer = ValueKind::Integer { min: 0, max: 10 };
        assert_eq!(
            integer
                .validate(&Json::from(11i64))
                .expect_err("越界")
                .code(),
            "OUT_OF_RANGE"
        );
        let stage = ValueKind::Stage;
        assert!(stage.validate(&Json::from("4p")).is_ok());
        assert!(stage.validate(&Json::from(6i64)).is_ok());
        assert_eq!(
            stage
                .validate(&Json::from("7"))
                .expect_err("非法阶段")
                .code(),
            "OUT_OF_RANGE"
        );
    }
}

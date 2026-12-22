// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 玩家 Persona、世界覆盖、私密字段与不可变存档快照。
//!
//! - Persona 不带开场白/问候语/示例对话；
//! - `private_fields` 为逐字段“仅本地保存”路径列表（点分路径，相对 Persona JSON 根，如
//!   `card.anchor.genitals`），默认空；`local_json()` 完整保留，`export_for_cloud()` 必须过滤；
//! - `PersonaSnapshot` 不可变：内容哈希锁定，修改或删除 Persona 库条目不得改写既有快照。
#![forbid(unsafe_code)]

use crate::entity::{EntityCard, RoleType};
use crate::error::{CharacterError, codes};
use std::collections::BTreeMap;
use world_core::{Json, sha256_hex};

/// 玩家 Persona。
#[derive(Debug, Clone, PartialEq)]
pub struct Persona {
    pub persona_id: String,
    pub card: EntityCard,
    pub avatar: Option<String>,
    /// 元信息（创建时间、备注等），原样保留。
    pub meta: BTreeMap<String, Json>,
    /// 按世界/卡 id 的覆盖补丁；应用时只作用于副本，不影响基础 Persona。
    pub world_overrides: BTreeMap<String, Json>,
    /// 逐字段“仅本地保存”路径列表（点分路径，相对 Persona JSON 根）；默认空。
    pub private_fields: Vec<String>,
    /// 未知字段原样保留。
    pub extra: BTreeMap<String, Json>,
}

impl Persona {
    /// 最小创建：只填 persona_id + 姓名 + 年龄；其余全部未设定。
    pub fn new_minimal(persona_id: &str, name: &str, age: u32) -> Result<Self, CharacterError> {
        let persona_id = persona_id.trim();
        if persona_id.is_empty() {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "persona_id 不能为空",
            ));
        }
        let card = EntityCard::new_minimal(RoleType::Player, name, age)?;
        Ok(Self {
            persona_id: persona_id.to_string(),
            card,
            avatar: None,
            meta: BTreeMap::new(),
            world_overrides: BTreeMap::new(),
            private_fields: Vec::new(),
            extra: BTreeMap::new(),
        })
    }

    /// 默认 Player Persona（“旅人”，age = None）。
    pub fn default_player(persona_id: &str) -> Result<Self, CharacterError> {
        let persona_id = persona_id.trim();
        if persona_id.is_empty() {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "persona_id 不能为空",
            ));
        }
        Ok(Self {
            persona_id: persona_id.to_string(),
            card: EntityCard::default_player(),
            avatar: None,
            meta: BTreeMap::new(),
            world_overrides: BTreeMap::new(),
            private_fields: Vec::new(),
            extra: BTreeMap::new(),
        })
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "Persona 必须是 JSON 对象",
            ));
        };
        let persona_id = obj
            .get("persona_id")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CharacterError::new(codes::INVALID_PERSONA, "persona_id 不能为空"))?;
        let card_raw = obj
            .get("card")
            .ok_or_else(|| CharacterError::new(codes::INVALID_PERSONA, "Persona 缺少 card"))?;
        let card = EntityCard::from_json(card_raw)?;
        if card.role_type != RoleType::Player {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "Persona.card.role_type 必须为 player",
            ));
        }
        let avatar = match obj.get("avatar") {
            None | Some(Json::Null) => None,
            Some(raw) => {
                let Some(text) = raw.as_str() else {
                    return Err(CharacterError::new(
                        codes::INVALID_PERSONA,
                        "Persona.avatar 必须是字符串或 null",
                    ));
                };
                Some(text.to_string())
            }
        };
        let meta = opt_object(obj, "meta")?;
        let world_overrides = opt_object(obj, "world_overrides")?;
        let mut private_fields = Vec::new();
        if let Some(raw) = obj.get("private_fields") {
            let Some(arr) = raw.as_array() else {
                return Err(CharacterError::new(
                    codes::INVALID_PERSONA,
                    "private_fields 必须是路径字符串数组",
                ));
            };
            for item in arr {
                let Some(path) = item.as_str() else {
                    return Err(CharacterError::new(
                        codes::INVALID_PERSONA,
                        "private_fields 必须是路径字符串数组",
                    ));
                };
                let path = path.trim();
                validate_private_path(path)?;
                if !private_fields.iter().any(|existing| existing == path) {
                    private_fields.push(path.to_string());
                }
            }
        }
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "schema_version"
                    | "persona_id"
                    | "card"
                    | "avatar"
                    | "meta"
                    | "world_overrides"
                    | "private_fields"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        let persona = Self {
            persona_id: persona_id.to_string(),
            card,
            avatar,
            meta,
            world_overrides,
            private_fields,
            extra,
        };
        persona.validate()?;
        Ok(persona)
    }

    /// 校验（id 非空、card 为 Player 且合法、覆盖/私密路径结构合法）。
    pub fn validate(&self) -> Result<(), CharacterError> {
        if self.persona_id.trim().is_empty() {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "persona_id 不能为空",
            ));
        }
        if self.card.role_type != RoleType::Player {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "Persona.card.role_type 必须为 player",
            ));
        }
        self.card.validate()?;
        for (world_id, patch) in &self.world_overrides {
            if world_id.trim().is_empty() || !patch.is_object() {
                return Err(CharacterError::new(
                    codes::INVALID_PERSONA,
                    "world_overrides 的键必须非空且值为对象补丁",
                ));
            }
        }
        for path in &self.private_fields {
            validate_private_path(path)?;
        }
        Ok(())
    }

    /// 本地完整序列化（含私密字段；仅用于本地库/存档，不上云）。
    pub fn local_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("schema_version".to_string(), Json::from(1u32));
        obj.insert(
            "persona_id".to_string(),
            Json::from(self.persona_id.clone()),
        );
        obj.insert("card".to_string(), self.card.to_json());
        if let Some(avatar) = &self.avatar {
            obj.insert("avatar".to_string(), Json::from(avatar.clone()));
        }
        if !self.meta.is_empty() {
            obj.insert("meta".to_string(), Json::Object(self.meta.clone()));
        }
        if !self.world_overrides.is_empty() {
            obj.insert(
                "world_overrides".to_string(),
                Json::Object(self.world_overrides.clone()),
            );
        }
        if !self.private_fields.is_empty() {
            obj.insert(
                "private_fields".to_string(),
                Json::Array(
                    self.private_fields
                        .iter()
                        .cloned()
                        .map(Json::from)
                        .collect(),
                ),
            );
        }
        for (key, value) in &self.extra {
            if matches!(
                key.as_str(),
                "schema_version"
                    | "persona_id"
                    | "card"
                    | "avatar"
                    | "meta"
                    | "world_overrides"
                    | "private_fields"
            ) {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    /// 内容哈希：本地完整序列化 JSON 的 SHA-256（64 位小写 hex）。
    pub fn content_hash(&self) -> String {
        sha256_hex(self.local_json().to_json_string().as_bytes())
    }

    /// 云端导出序列化：按 `private_fields` 路径过滤私密字段后返回 JSON。
    pub fn export_for_cloud(&self) -> Json {
        strip_private_fields(&self.local_json(), &self.private_fields)
    }

    /// 返回应用 `world_id` 覆盖补丁后的副本；缺少覆盖时返回原 Persona 的副本。
    /// 不会修改库中原始 Persona。
    pub fn resolve_for_world(&self, world_id: &str) -> Result<Persona, CharacterError> {
        let Some(patch) = self.world_overrides.get(world_id) else {
            return Ok(self.clone());
        };
        let mut card_json = self.card.to_json();
        merge_patch(&mut card_json, patch);
        let card = EntityCard::from_json(&card_json).map_err(|err| {
            CharacterError::new(
                codes::INVALID_PERSONA,
                format!("世界覆盖补丁应用后无效：{}", err.message()),
            )
        })?;
        if card.role_type != RoleType::Player {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                "世界覆盖不能把 Player 改成其他角色类型",
            ));
        }
        let mut resolved = self.clone();
        resolved.card = card;
        resolved.validate()?;
        Ok(resolved)
    }
}

/// 不可变 Persona 存档快照：绑定时的 Persona 完整副本 + 来源哈希 + 内容哈希。
#[derive(Debug, Clone, PartialEq)]
pub struct PersonaSnapshot {
    persona_id: String,
    source_hash: String,
    persona: Persona,
    content_hash: String,
}

impl PersonaSnapshot {
    /// 绑定时刻捕获 Persona 快照（之后修改/删除库中 Persona 不影响本快照）。
    pub fn from_persona(persona: &Persona) -> Result<Self, CharacterError> {
        persona.validate()?;
        let source_hash = persona.content_hash();
        let mut snapshot = Self {
            persona_id: persona.persona_id.clone(),
            source_hash,
            persona: persona.clone(),
            content_hash: String::new(),
        };
        snapshot.content_hash = snapshot.compute_content_hash();
        Ok(snapshot)
    }

    pub fn persona_id(&self) -> &str {
        &self.persona_id
    }

    pub fn source_hash(&self) -> &str {
        &self.source_hash
    }

    pub fn persona(&self) -> &Persona {
        &self.persona
    }

    pub fn card(&self) -> &EntityCard {
        &self.persona.card
    }

    /// 快照内容哈希（64 位小写 hex），只读不可变。
    pub fn content_hash(&self) -> &str {
        &self.content_hash
    }

    fn compute_content_hash(&self) -> String {
        let payload = Json::object(vec![
            ("persona_id", Json::from(self.persona_id.clone())),
            ("source_hash", Json::from(self.source_hash.clone())),
            ("persona", self.persona.local_json()),
        ]);
        sha256_hex(payload.to_json_string().as_bytes())
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("schema_version", Json::from(1u32)),
            ("persona_id", Json::from(self.persona_id.clone())),
            ("source_hash", Json::from(self.source_hash.clone())),
            ("content_hash", Json::from(self.content_hash.clone())),
            ("persona", self.persona.local_json()),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation(
                "PersonaSnapshot 必须是 JSON 对象",
            ));
        };
        let persona_id = obj
            .get("persona_id")
            .and_then(Json::as_str)
            .ok_or_else(|| CharacterError::validation("PersonaSnapshot 缺少 persona_id"))?
            .to_string();
        let source_hash = obj
            .get("source_hash")
            .and_then(Json::as_str)
            .ok_or_else(|| CharacterError::validation("PersonaSnapshot 缺少 source_hash"))?
            .to_string();
        let persona_raw = obj
            .get("persona")
            .ok_or_else(|| CharacterError::validation("PersonaSnapshot 缺少 persona"))?;
        let persona = Persona::from_json(persona_raw)?;
        if persona.persona_id != persona_id {
            return Err(CharacterError::validation(
                "PersonaSnapshot 的 persona_id 与 persona.persona_id 不一致",
            ));
        }
        let recorded_hash = obj
            .get("content_hash")
            .and_then(Json::as_str)
            .ok_or_else(|| CharacterError::validation("PersonaSnapshot 缺少 content_hash"))?
            .to_string();
        let mut snapshot = Self {
            persona_id,
            source_hash,
            persona,
            content_hash: String::new(),
        };
        snapshot.content_hash = snapshot.compute_content_hash();
        if snapshot.content_hash != recorded_hash {
            return Err(CharacterError::validation(
                "PersonaSnapshot 内容哈希不匹配（快照不可变）",
            ));
        }
        Ok(snapshot)
    }
}

/// 校验 private_fields 的点分路径（每段非空，只允许字母数字下划线连字符）。
pub fn validate_private_path(path: &str) -> Result<(), CharacterError> {
    if path.trim().is_empty() {
        return Err(CharacterError::new(
            codes::INVALID_PERSONA,
            "private_fields 路径不能为空",
        ));
    }
    for segment in path.split('.') {
        if segment.is_empty()
            || !segment
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        {
            return Err(CharacterError::new(
                codes::INVALID_PERSONA,
                format!("private_fields 路径非法：{path}"),
            ));
        }
    }
    Ok(())
}

/// 按点分路径过滤私密字段（返回删除这些路径后的副本；路径不存在时忽略）。
pub fn strip_private_fields(value: &Json, paths: &[String]) -> Json {
    let mut out = value.clone();
    for path in paths {
        let segments: Vec<&str> = path.split('.').collect();
        if segments.is_empty() {
            continue;
        }
        strip_path(&mut out, &segments);
    }
    out
}

fn strip_path(value: &mut Json, segments: &[&str]) {
    let Some((first, rest)) = segments.split_first() else {
        return;
    };
    let Json::Object(obj) = value else {
        return;
    };
    if rest.is_empty() {
        obj.remove(*first);
        return;
    }
    if let Some(child) = obj.get_mut(*first) {
        strip_path(child, rest);
    }
}

/// 递归对象合并补丁（patch 中的 null 表示移除该键）。
fn merge_patch(base: &mut Json, patch: &Json) {
    match (base, patch) {
        (Json::Object(base_obj), Json::Object(patch_obj)) => {
            for (key, value) in patch_obj {
                if matches!(value, Json::Null) {
                    base_obj.remove(key);
                } else if let Some(existing) = base_obj.get_mut(key) {
                    merge_patch(existing, value);
                } else {
                    base_obj.insert(key.clone(), value.clone());
                }
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

fn opt_object(
    obj: &BTreeMap<String, Json>,
    key: &str,
) -> Result<BTreeMap<String, Json>, CharacterError> {
    match obj.get(key) {
        None | Some(Json::Null) => Ok(BTreeMap::new()),
        Some(value) => value.as_object().cloned().ok_or_else(|| {
            CharacterError::new(codes::INVALID_PERSONA, format!("Persona.{key} 必须是对象"))
        }),
    }
}

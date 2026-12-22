// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M4 共享记录类型：草稿/候选/消息/摘要/档案（设计稿 §11.63.1 / §15.4）。
//!
//! 这些类型放在 `world-core` 是为了让 `world-store`（持久化）、`world-narrate`
//! （装配/生成）与 `world-patch`（校验/提交）共用同一份结构，避免各自维护一份字段口径。
//! 全部只用 `std` 与 `world_core::Json`；不接触 SQLite、不接触网络。
#![forbid(unsafe_code)]

use crate::json::Json;
use std::collections::BTreeMap;

/// 记录解析/校验错误（稳定错误码 + 简短中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordError {
    pub code: &'static str,
    pub message: String,
}

impl RecordError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}：{}", self.code, self.message)
    }
}

impl std::error::Error for RecordError {}

fn req_str<'a>(value: &'a Json, key: &str, code: &'static str) -> Result<&'a str, RecordError> {
    value
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| RecordError::new(code, format!("缺少必填字段或类型错误：{key}")))
}

fn req_u64(value: &Json, key: &str, code: &'static str) -> Result<u64, RecordError> {
    value
        .get(key)
        .and_then(Json::as_u64)
        .ok_or_else(|| RecordError::new(code, format!("缺少必填整数字段：{key}")))
}

fn opt_str(value: &Json, key: &str) -> Option<String> {
    value.get(key).and_then(Json::as_str).map(str::to_string)
}

fn opt_bool(value: &Json, key: &str) -> Option<bool> {
    value.get(key).and_then(Json::as_bool)
}

// ---------------------------------------------------------------------------
// world_effects / Patch op
// ---------------------------------------------------------------------------

/// `world_effects` 单条操作类型（与 `patch.v1.json` 的 `op` 枚举一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectOp {
    Add,
    Replace,
    Remove,
}

impl EffectOp {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Remove => "remove",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "add" => Some(Self::Add),
            "replace" => Some(Self::Replace),
            "remove" => Some(Self::Remove),
            _ => None,
        }
    }
}

/// 一条结构化世界变更提议（`<world_effects>` 元素 / Patch op 共用）。
#[derive(Debug, Clone, PartialEq)]
pub struct WorldEffect {
    pub op: EffectOp,
    pub path: String,
    pub value: Json,
}

impl WorldEffect {
    pub fn new(op: EffectOp, path: impl Into<String>, value: Json) -> Self {
        Self {
            op,
            path: path.into(),
            value,
        }
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("op", Json::from(self.op.as_str())),
            ("path", Json::from(self.path.clone())),
            ("value", self.value.clone()),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let obj = value
            .as_object()
            .ok_or_else(|| RecordError::new("INVALID_EFFECT", "world_effect 必须是对象"))?;
        let op_str = obj
            .get("op")
            .and_then(Json::as_str)
            .ok_or_else(|| RecordError::new("INVALID_EFFECT", "world_effect 缺少 op"))?;
        let op = EffectOp::parse(op_str).ok_or_else(|| {
            RecordError::new("INVALID_EFFECT", format!("world_effect.op 非法：{op_str}"))
        })?;
        let path = obj
            .get("path")
            .and_then(Json::as_str)
            .ok_or_else(|| RecordError::new("INVALID_EFFECT", "world_effect 缺少 path"))?;
        if !valid_effect_path(path) {
            return Err(RecordError::new(
                "INVALID_EFFECT",
                "world_effect.path 必须是以 / 开头且不含空白的 JSON Pointer",
            ));
        }
        let value = obj.get("value").cloned().unwrap_or(Json::Null);
        if op != EffectOp::Remove && obj.get("value").is_none() {
            return Err(RecordError::new(
                "INVALID_EFFECT",
                "world_effect 的 add/replace 必须携带 value",
            ));
        }
        Ok(Self {
            op,
            path: path.to_string(),
            value,
        })
    }
}

/// 与 `patch.v1.json` 的 `path` pattern `^/[^\s]+$` 对齐。
pub fn valid_effect_path(path: &str) -> bool {
    path.starts_with('/') && path.len() > 1 && !path.chars().any(char::is_whitespace)
}

// ---------------------------------------------------------------------------
// TurnDraft / ReplyVariant
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftStatus {
    Draft,
    Ready,
    Committed,
    Discarded,
}

impl DraftStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Ready => "ready",
            Self::Committed => "committed",
            Self::Discarded => "discarded",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "draft" => Some(Self::Draft),
            "ready" => Some(Self::Ready),
            "committed" => Some(Self::Committed),
            "discarded" => Some(Self::Discarded),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseStatus {
    Ok,
    Partial,
    Failed,
}

impl ParseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ok" => Some(Self::Ok),
            "partial" => Some(Self::Partial),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Sticky/Cooldown 激活记录：生成时记录，**只有 commit_turn** 才写入 LoreState。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoreActivation {
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
    pub sticky: i64,
    pub cooldown: i64,
}

impl LoreActivation {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("lore_id", Json::from(self.lore_id.clone())),
            ("entry_id", Json::from(self.entry_id.clone())),
            ("sticky", Json::from(self.sticky)),
            ("cooldown", Json::from(self.cooldown)),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        Ok(Self {
            card_id: req_str(value, "card_id", "INVALID_VARIANT")?.to_string(),
            lore_id: req_str(value, "lore_id", "INVALID_VARIANT")?.to_string(),
            entry_id: req_str(value, "entry_id", "INVALID_VARIANT")?.to_string(),
            sticky: value.get("sticky").and_then(Json::as_i64).unwrap_or(0),
            cooldown: value.get("cooldown").and_then(Json::as_i64).unwrap_or(0),
        })
    }
}

/// 候选回复（草稿阶段只是提议，未 commit 绝不生效）。
#[derive(Debug, Clone, PartialEq)]
pub struct ReplyVariant {
    pub variant_id: String,
    pub draft_id: String,
    pub text_raw: String,
    pub text_display: String,
    pub world_effects: Vec<WorldEffect>,
    pub parse_status: ParseStatus,
    pub profile_id: Option<String>,
    pub seed: Option<i64>,
    pub created_at: String,
    pub continues_variant_id: Option<String>,
    pub lore_activations: Vec<LoreActivation>,
    pub attempts: u32,
    pub note: Option<String>,
}

impl ReplyVariant {
    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("variant_id", Json::from(self.variant_id.clone())),
            ("draft_id", Json::from(self.draft_id.clone())),
            ("text_raw", Json::from(self.text_raw.clone())),
            ("text_display", Json::from(self.text_display.clone())),
            (
                "world_effects",
                Json::Array(
                    self.world_effects
                        .iter()
                        .map(WorldEffect::to_json)
                        .collect(),
                ),
            ),
            ("parse_status", Json::from(self.parse_status.as_str())),
            ("created_at", Json::from(self.created_at.clone())),
            (
                "lore_activations",
                Json::Array(
                    self.lore_activations
                        .iter()
                        .map(LoreActivation::to_json)
                        .collect(),
                ),
            ),
            ("attempts", Json::from(self.attempts as u64)),
        ];
        if let Some(profile_id) = &self.profile_id {
            fields.push(("profile_id", Json::from(profile_id.clone())));
        }
        if let Some(seed) = self.seed {
            fields.push(("seed", Json::from(seed)));
        }
        if let Some(continues) = &self.continues_variant_id {
            fields.push(("continues_variant_id", Json::from(continues.clone())));
        }
        if let Some(note) = &self.note {
            fields.push(("note", Json::from(note.clone())));
        }
        Json::object(fields)
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let effect_values = value
            .get("world_effects")
            .and_then(Json::as_array)
            .ok_or_else(|| {
                RecordError::new("INVALID_VARIANT", "variant 缺少 world_effects 数组")
            })?;
        let mut world_effects = Vec::new();
        for item in effect_values {
            world_effects.push(WorldEffect::from_json(item)?);
        }
        let parse_status_str = value
            .get("parse_status")
            .and_then(Json::as_str)
            .ok_or_else(|| RecordError::new("INVALID_VARIANT", "variant 缺少 parse_status"))?;
        let parse_status = ParseStatus::parse(parse_status_str)
            .ok_or_else(|| RecordError::new("INVALID_VARIANT", "variant.parse_status 非法"))?;
        let mut lore_activations = Vec::new();
        if let Some(items) = value.get("lore_activations").and_then(Json::as_array) {
            for item in items {
                lore_activations.push(LoreActivation::from_json(item)?);
            }
        }
        let text_raw = req_str(value, "text_raw", "INVALID_VARIANT")?.to_string();
        let text_display = opt_str(value, "text_display").unwrap_or_else(|| text_raw.clone());
        Ok(Self {
            variant_id: req_str(value, "variant_id", "INVALID_VARIANT")?.to_string(),
            draft_id: opt_str(value, "draft_id").unwrap_or_default(),
            text_raw,
            text_display,
            world_effects,
            parse_status,
            profile_id: opt_str(value, "profile_id"),
            seed: value.get("seed").and_then(Json::as_i64),
            created_at: opt_str(value, "created_at").unwrap_or_default(),
            continues_variant_id: opt_str(value, "continues_variant_id"),
            lore_activations,
            attempts: value.get("attempts").and_then(Json::as_u64).unwrap_or(1) as u32,
            note: opt_str(value, "note"),
        })
    }
}

/// 回合草稿：`begin_turn` 冻结 `base_rev`；同一草稿多个候选共用它。
#[derive(Debug, Clone, PartialEq)]
pub struct TurnDraft {
    pub draft_id: String,
    pub session_id: String,
    pub epoch: u64,
    pub base_rev: u64,
    pub player_input: String,
    pub continues_message_id: Option<String>,
    pub selected_variant_id: Option<String>,
    pub status: DraftStatus,
    pub variants: Vec<ReplyVariant>,
    pub created_at: String,
    pub updated_at: String,
}

impl TurnDraft {
    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("schema_version", Json::from(1u32)),
            ("draft_id", Json::from(self.draft_id.clone())),
            ("session_id", Json::from(self.session_id.clone())),
            ("epoch", Json::from(self.epoch)),
            ("base_rev", Json::from(self.base_rev)),
            ("player_input", Json::from(self.player_input.clone())),
            ("status", Json::from(self.status.as_str())),
            (
                "variants",
                Json::Array(self.variants.iter().map(ReplyVariant::to_json).collect()),
            ),
            ("created_at", Json::from(self.created_at.clone())),
            ("updated_at", Json::from(self.updated_at.clone())),
        ];
        if let Some(id) = &self.continues_message_id {
            fields.push(("continues_message_id", Json::from(id.clone())));
        }
        if let Some(id) = &self.selected_variant_id {
            fields.push(("selected_variant_id", Json::from(id.clone())));
        }
        Json::object(fields)
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let status_str = value
            .get("status")
            .and_then(Json::as_str)
            .unwrap_or("draft");
        let status = DraftStatus::parse(status_str)
            .ok_or_else(|| RecordError::new("INVALID_DRAFT", "draft.status 非法"))?;
        let mut variants = Vec::new();
        if let Some(items) = value.get("variants").and_then(Json::as_array) {
            for item in items {
                variants.push(ReplyVariant::from_json(item)?);
            }
        }
        Ok(Self {
            draft_id: req_str(value, "draft_id", "INVALID_DRAFT")?.to_string(),
            session_id: req_str(value, "session_id", "INVALID_DRAFT")?.to_string(),
            epoch: req_u64(value, "epoch", "INVALID_DRAFT")?,
            base_rev: req_u64(value, "base_rev", "INVALID_DRAFT")?,
            player_input: opt_str(value, "player_input").unwrap_or_default(),
            continues_message_id: opt_str(value, "continues_message_id"),
            selected_variant_id: opt_str(value, "selected_variant_id"),
            status,
            variants,
            created_at: opt_str(value, "created_at").unwrap_or_default(),
            updated_at: opt_str(value, "updated_at").unwrap_or_default(),
        })
    }
}

// ---------------------------------------------------------------------------
// ChatMessage / MemorySummary
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Narrator,
}

impl MessageRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Narrator => "narrator",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::System),
            "user" => Some(Self::User),
            "assistant" => Some(Self::Assistant),
            "narrator" => Some(Self::Narrator),
            _ => None,
        }
    }

    /// 发给 OpenAI 兼容 Chat 协议时的角色：narrator 归并到 assistant（不发明新角色）。
    pub fn openai_role(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant | Self::Narrator => "assistant",
        }
    }
}

/// 聊天消息（与 `chat-message.v1.json` 对齐）。
#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub message_id: String,
    pub session_id: String,
    pub role: MessageRole,
    pub speaker_id: Option<String>,
    pub text: String,
    pub raw_text: String,
    pub included_in_context: bool,
    pub turn_id: Option<String>,
    pub variant_id: Option<String>,
    pub created_at: String,
}

impl ChatMessage {
    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("schema_version", Json::from(1u32)),
            ("message_id", Json::from(self.message_id.clone())),
            ("session_id", Json::from(self.session_id.clone())),
            ("role", Json::from(self.role.as_str())),
            ("text", Json::from(self.text.clone())),
            ("raw_text", Json::from(self.raw_text.clone())),
            ("included_in_context", Json::from(self.included_in_context)),
            ("created_at", Json::from(self.created_at.clone())),
        ];
        if let Some(speaker_id) = &self.speaker_id {
            fields.push(("speaker_id", Json::from(speaker_id.clone())));
        }
        if let Some(turn_id) = &self.turn_id {
            fields.push(("turn_id", Json::from(turn_id.clone())));
        }
        if let Some(variant_id) = &self.variant_id {
            fields.push(("variant_id", Json::from(variant_id.clone())));
        }
        Json::object(fields)
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let role_str = req_str(value, "role", "INVALID_MESSAGE")?;
        let role = MessageRole::parse(role_str)
            .ok_or_else(|| RecordError::new("INVALID_MESSAGE", "消息 role 非法"))?;
        let text = req_str(value, "text", "INVALID_MESSAGE")?.to_string();
        let raw_text = opt_str(value, "raw_text").unwrap_or_else(|| text.clone());
        Ok(Self {
            message_id: req_str(value, "message_id", "INVALID_MESSAGE")?.to_string(),
            session_id: req_str(value, "session_id", "INVALID_MESSAGE")?.to_string(),
            role,
            speaker_id: opt_str(value, "speaker_id"),
            text,
            raw_text,
            included_in_context: opt_bool(value, "included_in_context").unwrap_or(true),
            turn_id: opt_str(value, "turn_id"),
            variant_id: opt_str(value, "variant_id"),
            created_at: opt_str(value, "created_at").unwrap_or_default(),
        })
    }
}

/// 派生记忆摘要：不是世界事实，可重新生成；失败不得阻塞回合。
#[derive(Debug, Clone, PartialEq)]
pub struct MemorySummary {
    pub summary_id: String,
    pub session_id: String,
    pub covers_message_ids: Vec<String>,
    pub text: String,
    pub source_rev: Option<u64>,
    pub created_at: String,
    pub generator: String,
}

impl MemorySummary {
    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("schema_version", Json::from(1u32)),
            ("summary_id", Json::from(self.summary_id.clone())),
            ("session_id", Json::from(self.session_id.clone())),
            (
                "covers_message_ids",
                Json::Array(
                    self.covers_message_ids
                        .iter()
                        .map(|id| Json::from(id.clone()))
                        .collect(),
                ),
            ),
            ("text", Json::from(self.text.clone())),
            ("created_at", Json::from(self.created_at.clone())),
            ("generator", Json::from(self.generator.clone())),
        ];
        if let Some(rev) = self.source_rev {
            fields.push(("source_rev", Json::from(rev)));
        }
        Json::object(fields)
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let covers = value
            .get("covers_message_ids")
            .and_then(Json::as_array)
            .ok_or_else(|| RecordError::new("INVALID_SUMMARY", "summary 缺少 covers_message_ids"))?
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>();
        if covers.is_empty() {
            return Err(RecordError::new(
                "INVALID_SUMMARY",
                "summary.covers_message_ids 不能为空",
            ));
        }
        Ok(Self {
            summary_id: req_str(value, "summary_id", "INVALID_SUMMARY")?.to_string(),
            session_id: req_str(value, "session_id", "INVALID_SUMMARY")?.to_string(),
            covers_message_ids: covers,
            text: opt_str(value, "text").unwrap_or_default(),
            source_rev: value.get("source_rev").and_then(Json::as_u64),
            created_at: opt_str(value, "created_at").unwrap_or_default(),
            generator: opt_str(value, "generator").unwrap_or_else(|| "llm".to_string()),
        })
    }
}

// ---------------------------------------------------------------------------
// PromptProfile / ConnectionProfile
// ---------------------------------------------------------------------------

/// 四个受控提示词槽位；未知槽位在解析期直接拒绝。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptSlots {
    pub main_prompt: Option<String>,
    pub author_note: Option<String>,
    pub post_history_instructions: Option<String>,
    pub group_nudge: Option<String>,
}

pub const PROMPT_SLOT_NAMES: [&str; 4] = [
    "main_prompt",
    "author_note",
    "post_history_instructions",
    "group_nudge",
];

impl PromptSlots {
    pub fn is_empty(&self) -> bool {
        self.main_prompt.is_none()
            && self.author_note.is_none()
            && self.post_history_instructions.is_none()
            && self.group_nudge.is_none()
    }

    pub fn to_json(&self) -> Json {
        let mut map = BTreeMap::new();
        map.insert(
            "main_prompt".to_string(),
            self.main_prompt.clone().map_or(Json::Null, Json::from),
        );
        map.insert(
            "author_note".to_string(),
            self.author_note.clone().map_or(Json::Null, Json::from),
        );
        map.insert(
            "post_history_instructions".to_string(),
            self.post_history_instructions
                .clone()
                .map_or(Json::Null, Json::from),
        );
        map.insert(
            "group_nudge".to_string(),
            self.group_nudge.clone().map_or(Json::Null, Json::from),
        );
        Json::Object(map)
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let obj = value
            .as_object()
            .ok_or_else(|| RecordError::new("PROMPT_SLOT_UNKNOWN", "slots 必须是对象"))?;
        for key in obj.keys() {
            if !PROMPT_SLOT_NAMES.contains(&key.as_str()) {
                return Err(RecordError::new(
                    "PROMPT_SLOT_UNKNOWN",
                    format!("未知提示词槽位：{key}"),
                ));
            }
        }
        let read = |key: &str| -> Result<Option<String>, RecordError> {
            match obj.get(key) {
                None | Some(Json::Null) => Ok(None),
                Some(Json::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(RecordError::new(
                    "INVALID_PROMPT_PROFILE",
                    format!("槽位 {key} 必须是字符串或 null"),
                )),
            }
        };
        Ok(Self {
            main_prompt: read("main_prompt")?,
            author_note: read("author_note")?,
            post_history_instructions: read("post_history_instructions")?,
            group_nudge: read("group_nudge")?,
        })
    }
}

/// 受控提示词档案（`prompt-profile.v1.json`）。
#[derive(Debug, Clone, PartialEq)]
pub struct PromptProfile {
    pub profile_id: String,
    pub core_version: String,
    pub slots: PromptSlots,
    pub author_note_depth: u8,
    pub extra: BTreeMap<String, Json>,
}

impl PromptProfile {
    pub fn new(profile_id: impl Into<String>) -> Self {
        Self {
            profile_id: profile_id.into(),
            core_version: "v1".to_string(),
            slots: PromptSlots::default(),
            author_note_depth: 2,
            extra: BTreeMap::new(),
        }
    }

    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let obj = value.as_object().ok_or_else(|| {
            RecordError::new("INVALID_PROMPT_PROFILE", "PromptProfile 必须是对象")
        })?;
        let profile_id = req_str(value, "profile_id", "INVALID_PROMPT_PROFILE")?.to_string();
        if profile_id.is_empty() {
            return Err(RecordError::new(
                "INVALID_PROMPT_PROFILE",
                "profile_id 不能为空",
            ));
        }
        let core_version = value
            .get("core_version")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if core_version != "v1" {
            return Err(RecordError::new(
                "INVALID_PROMPT_PROFILE",
                "core_version 只支持 v1",
            ));
        }
        let slots_json = value
            .get("slots")
            .ok_or_else(|| RecordError::new("INVALID_PROMPT_PROFILE", "缺少 slots"))?;
        let slots = PromptSlots::from_json(slots_json)?;
        let author_note_depth = match value.get("author_note_depth") {
            None | Some(Json::Null) => 2,
            Some(v) => match v.as_u64() {
                Some(depth) if depth <= 4 => depth as u8,
                _ => {
                    return Err(RecordError::new(
                        "INVALID_PROMPT_PROFILE",
                        "author_note_depth 必须在 0..=4",
                    ));
                }
            },
        };
        let known = [
            "schema_version",
            "profile_id",
            "core_version",
            "slots",
            "author_note_depth",
        ];
        let mut extra = BTreeMap::new();
        for (key, item) in obj {
            if !known.contains(&key.as_str()) {
                extra.insert(key.clone(), item.clone());
            }
        }
        let profile = Self {
            profile_id,
            core_version,
            slots,
            author_note_depth,
            extra,
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn validate(&self) -> Result<(), RecordError> {
        if self.profile_id.is_empty() {
            return Err(RecordError::new(
                "INVALID_PROMPT_PROFILE",
                "profile_id 不能为空",
            ));
        }
        if self.core_version != "v1" {
            return Err(RecordError::new(
                "INVALID_PROMPT_PROFILE",
                "core_version 只支持 v1",
            ));
        }
        if self.author_note_depth > 4 {
            return Err(RecordError::new(
                "INVALID_PROMPT_PROFILE",
                "author_note_depth 必须在 0..=4",
            ));
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("schema_version", Json::from(1u32)),
            ("profile_id", Json::from(self.profile_id.clone())),
            ("core_version", Json::from(self.core_version.clone())),
            ("slots", self.slots.to_json()),
            (
                "author_note_depth",
                Json::from(u64::from(self.author_note_depth)),
            ),
        ];
        for (key, value) in &self.extra {
            fields.push((key.as_str(), value.clone()));
        }
        Json::object(fields)
    }
}

/// 禁止明文落盘/落日志的密钥字段名（大小写不敏感 + 去掉下划线比较）。
const FORBIDDEN_SECRET_KEYS: [&str; 4] = ["api_key", "apikey", "password", "secret"];

/// 递归检查 JSON 中是否出现明文密钥字段。
pub fn find_plaintext_secret_keys(value: &Json) -> Vec<String> {
    let mut found = Vec::new();
    collect_secret_keys(value, "", &mut found);
    found
}

fn collect_secret_keys(value: &Json, prefix: &str, found: &mut Vec<String>) {
    match value {
        Json::Object(map) => {
            for (key, item) in map {
                let normalized = key.to_ascii_lowercase().replace(['-', '_'], "");
                let forbidden = FORBIDDEN_SECRET_KEYS
                    .iter()
                    .any(|f| f.replace(['-', '_'], "") == normalized);
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if forbidden {
                    found.push(path.clone());
                }
                collect_secret_keys(item, &path, found);
            }
        }
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect_secret_keys(item, &format!("{prefix}[{index}]"), found);
            }
        }
        _ => {}
    }
}

/// 连接档案（`connection-profile.v1.json`）：只存 `secret_ref`，拒绝明文密钥字段。
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionProfile {
    pub profile_id: String,
    pub name: String,
    pub api_base: String,
    pub model: String,
    pub context_window: u64,
    pub max_output_tokens: Option<u64>,
    pub secret_ref: Option<String>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub stop: Vec<String>,
    pub seed: Option<i64>,
    pub reasoning_mode: Option<String>,
    pub capabilities: BTreeMap<String, bool>,
    pub timeout_seconds: Option<u64>,
    pub retry_count: Option<u64>,
    pub extra: BTreeMap<String, Json>,
}

impl ConnectionProfile {
    pub fn from_json(value: &Json) -> Result<Self, RecordError> {
        let obj = value.as_object().ok_or_else(|| {
            RecordError::new("INVALID_CONNECTION_PROFILE", "ConnectionProfile 必须是对象")
        })?;
        let secret_fields = find_plaintext_secret_keys(value);
        if !secret_fields.is_empty() {
            return Err(RecordError::new(
                "PLAINTEXT_SECRET_FORBIDDEN",
                format!("禁止明文密钥字段：{}", secret_fields.join(", ")),
            ));
        }
        let read_string = |key: &str, required: bool| -> Result<Option<String>, RecordError> {
            match obj.get(key) {
                None | Some(Json::Null) if !required => Ok(None),
                Some(Json::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
                _ => Err(RecordError::new(
                    "INVALID_CONNECTION_PROFILE",
                    format!("字段 {key} 必须是非空字符串"),
                )),
            }
        };
        let read_u64 = |key: &str, required: bool| -> Result<Option<u64>, RecordError> {
            match obj.get(key) {
                None | Some(Json::Null) if !required => Ok(None),
                None => Err(RecordError::new(
                    "INVALID_CONNECTION_PROFILE",
                    format!("缺少必填整数字段：{key}"),
                )),
                Some(v) => v.as_u64().map(Some).ok_or_else(|| {
                    RecordError::new(
                        "INVALID_CONNECTION_PROFILE",
                        format!("字段 {key} 必须是非负整数"),
                    )
                }),
            }
        };
        let read_f64 = |key: &str| -> Result<Option<f64>, RecordError> {
            match obj.get(key) {
                None | Some(Json::Null) => Ok(None),
                Some(v) => v.as_f64().map(Some).ok_or_else(|| {
                    RecordError::new(
                        "INVALID_CONNECTION_PROFILE",
                        format!("字段 {key} 必须是数值"),
                    )
                }),
            }
        };
        let mut stop = Vec::new();
        if let Some(v) = obj.get("stop") {
            let arr = v.as_array().ok_or_else(|| {
                RecordError::new("INVALID_CONNECTION_PROFILE", "stop 必须是字符串数组")
            })?;
            for item in arr {
                let s = item.as_str().ok_or_else(|| {
                    RecordError::new("INVALID_CONNECTION_PROFILE", "stop 必须是字符串数组")
                })?;
                stop.push(s.to_string());
            }
        }
        let mut capabilities = BTreeMap::new();
        if let Some(v) = obj.get("capabilities") {
            let cap_obj = v.as_object().ok_or_else(|| {
                RecordError::new("INVALID_CONNECTION_PROFILE", "capabilities 必须是对象")
            })?;
            for (key, item) in cap_obj {
                if !matches!(key.as_str(), "json_schema" | "tools" | "vision") {
                    return Err(RecordError::new(
                        "INVALID_CONNECTION_PROFILE",
                        format!("capabilities 未知能力：{key}"),
                    ));
                }
                let flag = item.as_bool().ok_or_else(|| {
                    RecordError::new("INVALID_CONNECTION_PROFILE", "capabilities 值必须是布尔值")
                })?;
                capabilities.insert(key.clone(), flag);
            }
        }
        let known = [
            "schema_version",
            "profile_id",
            "name",
            "api_base",
            "model",
            "context_window",
            "max_output_tokens",
            "secret_ref",
            "temperature",
            "top_p",
            "presence_penalty",
            "frequency_penalty",
            "stop",
            "seed",
            "reasoning_mode",
            "capabilities",
            "timeout_seconds",
            "retry_count",
        ];
        let mut extra = BTreeMap::new();
        for (key, item) in obj {
            if !known.contains(&key.as_str()) {
                extra.insert(key.clone(), item.clone());
            }
        }
        let profile = Self {
            profile_id: read_string("profile_id", true)?.unwrap_or_default(),
            name: read_string("name", true)?.unwrap_or_default(),
            api_base: read_string("api_base", true)?.unwrap_or_default(),
            model: read_string("model", true)?.unwrap_or_default(),
            context_window: read_u64("context_window", true)?.unwrap_or(0),
            max_output_tokens: read_u64("max_output_tokens", false)?,
            secret_ref: read_string("secret_ref", false)?,
            temperature: read_f64("temperature")?,
            top_p: read_f64("top_p")?,
            presence_penalty: read_f64("presence_penalty")?,
            frequency_penalty: read_f64("frequency_penalty")?,
            stop,
            seed: obj.get("seed").and_then(Json::as_i64),
            reasoning_mode: read_string("reasoning_mode", false)?,
            capabilities,
            timeout_seconds: read_u64("timeout_seconds", false)?,
            retry_count: read_u64("retry_count", false)?,
            extra,
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn validate(&self) -> Result<(), RecordError> {
        if self.profile_id.is_empty() || self.name.is_empty() {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "profile_id/name 不能为空",
            ));
        }
        if !valid_api_base(&self.api_base) {
            return Err(RecordError::new(
                "API_BASE_SCHEME",
                "api_base 只接受 http:// 或 https:// 地址",
            ));
        }
        if self.model.is_empty() {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "model 不能为空",
            ));
        }
        if self.context_window == 0 {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "context_window 必须大于 0",
            ));
        }
        if self.max_output_tokens.is_some_and(|v| v == 0) {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "max_output_tokens 必须大于 0",
            ));
        }
        if let Some(secret_ref) = &self.secret_ref {
            let ok = !secret_ref.is_empty()
                && secret_ref
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '-'));
            if !ok {
                return Err(RecordError::new(
                    "INVALID_CONNECTION_PROFILE",
                    "secret_ref 只能是引用标识符",
                ));
            }
        }
        if let Some(v) = self.temperature {
            if !(0.0..=2.0).contains(&v) {
                return Err(RecordError::new(
                    "INVALID_CONNECTION_PROFILE",
                    "temperature 必须在 0..=2",
                ));
            }
        }
        if let Some(v) = self.top_p {
            if !(0.0..=1.0).contains(&v) {
                return Err(RecordError::new(
                    "INVALID_CONNECTION_PROFILE",
                    "top_p 必须在 0..=1",
                ));
            }
        }
        for (name, value) in [
            ("presence_penalty", self.presence_penalty),
            ("frequency_penalty", self.frequency_penalty),
        ] {
            if let Some(v) = value {
                if !(-2.0..=2.0).contains(&v) {
                    return Err(RecordError::new(
                        "INVALID_CONNECTION_PROFILE",
                        format!("{name} 必须在 -2..=2"),
                    ));
                }
            }
        }
        if self.timeout_seconds.is_some_and(|v| v == 0) {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "timeout_seconds 必须大于 0",
            ));
        }
        if self.retry_count.is_some_and(|v| v > 10) {
            return Err(RecordError::new(
                "INVALID_CONNECTION_PROFILE",
                "retry_count 必须在 0..=10",
            ));
        }
        let secret_fields = find_plaintext_secret_keys(&Json::Object(self.extra.clone()));
        if !secret_fields.is_empty() {
            return Err(RecordError::new(
                "PLAINTEXT_SECRET_FORBIDDEN",
                "禁止明文密钥字段",
            ));
        }
        Ok(())
    }

    /// 未知字段映射报告（保留但记录）。
    pub fn unknown_fields(&self) -> Vec<String> {
        self.extra.keys().cloned().collect()
    }

    pub fn to_json(&self) -> Json {
        let mut fields: Vec<(&str, Json)> = vec![
            ("schema_version", Json::from(1u32)),
            ("profile_id", Json::from(self.profile_id.clone())),
            ("name", Json::from(self.name.clone())),
            ("api_base", Json::from(self.api_base.clone())),
            ("model", Json::from(self.model.clone())),
            ("context_window", Json::from(self.context_window)),
        ];
        if let Some(v) = self.max_output_tokens {
            fields.push(("max_output_tokens", Json::from(v)));
        }
        if let Some(v) = &self.secret_ref {
            fields.push(("secret_ref", Json::from(v.clone())));
        }
        if let Some(v) = self.temperature {
            if let Some(json) = Json::from_f64(v) {
                fields.push(("temperature", json));
            }
        }
        if let Some(v) = self.top_p {
            if let Some(json) = Json::from_f64(v) {
                fields.push(("top_p", json));
            }
        }
        if let Some(v) = self.presence_penalty {
            if let Some(json) = Json::from_f64(v) {
                fields.push(("presence_penalty", json));
            }
        }
        if let Some(v) = self.frequency_penalty {
            if let Some(json) = Json::from_f64(v) {
                fields.push(("frequency_penalty", json));
            }
        }
        if !self.stop.is_empty() {
            fields.push((
                "stop",
                Json::Array(self.stop.iter().cloned().map(Json::from).collect()),
            ));
        }
        if let Some(v) = self.seed {
            fields.push(("seed", Json::from(v)));
        }
        if let Some(v) = &self.reasoning_mode {
            fields.push(("reasoning_mode", Json::from(v.clone())));
        }
        if !self.capabilities.is_empty() {
            let mut map = BTreeMap::new();
            for (key, flag) in &self.capabilities {
                map.insert(key.clone(), Json::from(*flag));
            }
            fields.push(("capabilities", Json::Object(map)));
        }
        if let Some(v) = self.timeout_seconds {
            fields.push(("timeout_seconds", Json::from(v)));
        }
        if let Some(v) = self.retry_count {
            fields.push(("retry_count", Json::from(v)));
        }
        for (key, value) in &self.extra {
            fields.push((key.as_str(), value.clone()));
        }
        Json::object(fields)
    }
}

/// `api_base` 校验：只接受 `http://` / `https://`，且 host 非空。
pub fn valid_api_base(api_base: &str) -> bool {
    if api_base.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = if let Some(r) = api_base.strip_prefix("http://") {
        r
    } else if let Some(r) = api_base.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse_str;

    #[test]
    fn prompt_profile_rejects_unknown_slot_and_extra_depth() {
        let bad_slot = parse_str(
            r#"{"schema_version":1,"profile_id":"p","core_version":"v1","slots":{"jailbreak":"x"}}"#,
        )
        .expect("json");
        let err = PromptProfile::from_json(&bad_slot).expect_err("未知槽位应被拒");
        assert_eq!(err.code, "PROMPT_SLOT_UNKNOWN");

        let bad_depth = parse_str(
            r#"{"schema_version":1,"profile_id":"p","core_version":"v1","slots":{},"author_note_depth":5}"#,
        )
        .expect("json");
        let err = PromptProfile::from_json(&bad_depth).expect_err("深度越界应被拒");
        assert_eq!(err.code, "INVALID_PROMPT_PROFILE");

        let ok = parse_str(
            r#"{"schema_version":1,"profile_id":"p","core_version":"v1","slots":{"main_prompt":null}}"#,
        )
        .expect("json");
        let profile = PromptProfile::from_json(&ok).expect("合法档案");
        assert_eq!(profile.author_note_depth, 2);
        assert!(profile.slots.is_empty());
    }

    #[test]
    fn connection_profile_rejects_plaintext_secret() {
        let bad = parse_str(
            r#"{"profile_id":"c","name":"n","api_base":"https://x.test/v1","model":"m","context_window":1024,"api_key":"sk-should-not-store"}"#,
        )
        .expect("json");
        let err = ConnectionProfile::from_json(&bad).expect_err("明文 api_key 必须拒绝");
        assert_eq!(err.code, "PLAINTEXT_SECRET_FORBIDDEN");

        let bad_case = parse_str(
            r#"{"profile_id":"c","name":"n","api_base":"https://x.test/v1","model":"m","context_window":1024,"apiKey":"x"}"#,
        )
        .expect("json");
        assert_eq!(
            ConnectionProfile::from_json(&bad_case)
                .expect_err("apiKey 必须拒绝")
                .code,
            "PLAINTEXT_SECRET_FORBIDDEN"
        );

        let bad_scheme = parse_str(
            r#"{"profile_id":"c","name":"n","api_base":"ftp://x.test/v1","model":"m","context_window":1024}"#,
        )
        .expect("json");
        assert_eq!(
            ConnectionProfile::from_json(&bad_scheme)
                .expect_err("非法协议必须拒绝")
                .code,
            "API_BASE_SCHEME"
        );
    }

    #[test]
    fn profile_roundtrip_preserves_unknown_fields() {
        let raw = parse_str(
            r#"{"profile_id":"c","name":"n","api_base":"http://127.0.0.1:11434/v1","model":"m","context_window":4096,"secret_ref":"env:KEY","vendor_hint":"keep-me"}"#,
        )
        .expect("json");
        let profile = ConnectionProfile::from_json(&raw).expect("合法连接档案");
        assert_eq!(profile.unknown_fields(), vec!["vendor_hint".to_string()]);
        let roundtrip = ConnectionProfile::from_json(&profile.to_json()).expect("回读");
        assert_eq!(roundtrip, profile);
    }

    #[test]
    fn effect_parse_and_reject() {
        let good = parse_str(r#"{"op":"replace","path":"/world/time","value":"初春·午前"}"#)
            .expect("json");
        let effect = WorldEffect::from_json(&good).expect("合法 effect");
        assert_eq!(effect.op, EffectOp::Replace);
        let bad_path =
            parse_str(r#"{"op":"replace","path":"world/time","value":1}"#).expect("json");
        assert!(WorldEffect::from_json(&bad_path).is_err());
        let bad_op = parse_str(r#"{"op":"move","path":"/world/time","value":1}"#).expect("json");
        assert!(WorldEffect::from_json(&bad_op).is_err());
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 关系轨迹状态机（设计稿 §11.62，对应 `spec/schema/relationship-track.v1.json`）。
//!
//! 格位：0–6 → X → 4′；4 不可逆；3→4 必须非空触发牌；X→4′ 必须同时满足三条件；
//! 关系质量（`RelationshipQuality`）与格位分离：改质量不自动跳格，跳格不自动改质量。
#![forbid(unsafe_code)]

use crate::error::{CharacterError, codes};
use crate::matching::MatchConfig;
use std::collections::BTreeMap;
use world_core::Json;

/// 六类已知触发牌（允许作者自定义其他非空触发牌；不得仅因 L1 标签命中自动跳 4）。
pub const KNOWN_TRIGGER_CARDS: [&str; 6] = [
    "喝醉",
    "受伤/崩溃",
    "离别前",
    "庆祝",
    "一起看片/打赌/开玩笑没收住",
    "太久没碰人",
];

/// 是否为六类已知触发牌之一。
pub fn is_known_trigger_card(name: &str) -> bool {
    let name = name.trim();
    KNOWN_TRIGGER_CARDS.contains(&name)
}

/// 关系格位：`Stage(0..=6)` / `X` / `Ghost4p`（4′，JSON 键为 `"4p"`，展示文案 `4′`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelationshipStage {
    Stage(u8),
    X,
    Ghost4p,
}

impl RelationshipStage {
    pub fn new_stage(level: u8) -> Result<Self, CharacterError> {
        if level > 6 {
            return Err(CharacterError::new(
                codes::INVALID_STAGE,
                format!("普通阶段必须是 0..=6，实际 {level}"),
            ));
        }
        Ok(Self::Stage(level))
    }

    /// 规范化 JSON 值：数字 0–6 / `"X"` / `"4p"`（与 Schema 一致）。
    pub fn to_json(&self) -> Json {
        match self {
            Self::Stage(level) => Json::from(u64::from(*level)),
            Self::X => Json::from("X"),
            Self::Ghost4p => Json::from("4p"),
        }
    }

    /// 解析 JSON 值（容错接受 `"4′"` 与 `"4'"` 作为 4′ 的历史写法，规范化输出仍为 `"4p"`）。
    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        if let Some(num) = value.as_i64() {
            if (0..=6).contains(&num) {
                return Ok(Self::Stage(num as u8));
            }
            return Err(CharacterError::new(
                codes::INVALID_STAGE,
                format!("普通阶段必须是 0..=6，实际 {num}"),
            ));
        }
        match value.as_str() {
            Some("X") => Ok(Self::X),
            Some("4p") | Some("4′") | Some("4'") => Ok(Self::Ghost4p),
            other => Err(CharacterError::new(
                codes::INVALID_STAGE,
                format!("stage 只能是 0..=6|\"X\"|\"4p\"，实际 {other:?}"),
            )),
        }
    }

    /// 展示文案（4′ 用撇号）。
    pub fn label(&self) -> String {
        match self {
            Self::Stage(level) => level.to_string(),
            Self::X => "X".to_string(),
            Self::Ghost4p => "4′".to_string(),
        }
    }

    /// 稳定键（用于报告/索引）：`0`..`6` / `X` / `4p`。
    pub fn code(&self) -> String {
        match self {
            Self::Stage(level) => level.to_string(),
            Self::X => "X".to_string(),
            Self::Ghost4p => "4p".to_string(),
        }
    }

    fn is_stage_4_or_later(&self) -> bool {
        matches!(self, Self::Stage(4..=6) | Self::Ghost4p)
    }
}

/// X→4′ 的三个复联条件（缺任一拒绝）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReturnConditions {
    /// 内在分（需 ≥ `MatchConfig::return_inner_threshold`，默认 60）。
    pub inner_score: u32,
    /// 已经发生过亲密关系。
    pub has_been_intimate: bool,
    /// 没好好结束。
    pub ended_badly: bool,
    pub extra: BTreeMap<String, Json>,
}

impl ReturnConditions {
    pub fn new(inner_score: u32, has_been_intimate: bool, ended_badly: bool) -> Self {
        Self {
            inner_score,
            has_been_intimate,
            ended_badly,
            extra: BTreeMap::new(),
        }
    }

    /// 三条件是否同时满足（阈值取 `MatchConfig::return_inner_threshold`）。
    pub fn satisfied(&self, cfg: &MatchConfig) -> bool {
        self.inner_score >= cfg.return_inner_threshold && self.has_been_intimate && self.ended_badly
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "inner_score".to_string(),
            Json::from(u64::from(self.inner_score)),
        );
        obj.insert(
            "has_been_intimate".to_string(),
            Json::from(self.has_been_intimate),
        );
        obj.insert("ended_badly".to_string(), Json::from(self.ended_badly));
        for (key, value) in &self.extra {
            if matches!(
                key.as_str(),
                "inner_score" | "has_been_intimate" | "ended_badly"
            ) {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    /// 解析（缺省字段按 0 / false，未知字段保留在 extra；不静默丢弃）。
    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("return_conditions 必须是对象"));
        };
        let inner_score = match obj.get("inner_score") {
            None => 0,
            Some(raw) => raw.as_u64().ok_or_else(|| {
                CharacterError::validation("return_conditions.inner_score 必须是非负整数")
            })? as u32,
        };
        let has_been_intimate = match obj.get("has_been_intimate") {
            None => false,
            Some(raw) => raw.as_bool().ok_or_else(|| {
                CharacterError::validation("return_conditions.has_been_intimate 必须是布尔值")
            })?,
        };
        let ended_badly = match obj.get("ended_badly") {
            None => false,
            Some(raw) => raw.as_bool().ok_or_else(|| {
                CharacterError::validation("return_conditions.ended_badly 必须是布尔值")
            })?,
        };
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "inner_score" | "has_been_intimate" | "ended_badly"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            inner_score,
            has_been_intimate,
            ended_badly,
            extra,
        })
    }
}

/// 关系质量（0–100）：与格位分离，互不自动同步。
#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipQuality {
    pub trust: u32,
    pub intimacy: u32,
    pub power_gap: u32,
    pub dependence: u32,
    pub conflict: u32,
    pub extra: BTreeMap<String, Json>,
}

impl RelationshipQuality {
    /// 使用 `MatchConfig::quality_defaults` 的默认初值。
    pub fn from_config(cfg: &MatchConfig) -> Self {
        let d = cfg.quality_defaults;
        Self {
            trust: d.trust.min(100),
            intimacy: d.intimacy.min(100),
            power_gap: d.power_gap.min(100),
            dependence: d.dependence.min(100),
            conflict: d.conflict.min(100),
            extra: BTreeMap::new(),
        }
    }

    pub fn validate(&self) -> Result<(), CharacterError> {
        for (name, value) in [
            ("trust", self.trust),
            ("intimacy", self.intimacy),
            ("power_gap", self.power_gap),
            ("dependence", self.dependence),
            ("conflict", self.conflict),
        ] {
            if value > 100 {
                return Err(CharacterError::validation(format!(
                    "relationship quality.{name} 必须在 0..=100，实际 {value}"
                )));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        for (name, value) in [
            ("trust", self.trust),
            ("intimacy", self.intimacy),
            ("power_gap", self.power_gap),
            ("dependence", self.dependence),
            ("conflict", self.conflict),
        ] {
            obj.insert(name.to_string(), Json::from(u64::from(value)));
        }
        for (key, value) in &self.extra {
            if matches!(
                key.as_str(),
                "trust" | "intimacy" | "power_gap" | "dependence" | "conflict"
            ) {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("quality 必须是对象"));
        };
        let read = |key: &str| -> Result<u32, CharacterError> {
            match obj.get(key) {
                None => Ok(0),
                Some(raw) => {
                    let num = raw.as_u64().ok_or_else(|| {
                        CharacterError::validation(format!("quality.{key} 必须是非负整数"))
                    })?;
                    if num > 100 {
                        return Err(CharacterError::validation(format!(
                            "quality.{key} 必须在 0..=100，实际 {num}"
                        )));
                    }
                    Ok(num as u32)
                }
            }
        };
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "trust" | "intimacy" | "power_gap" | "dependence" | "conflict"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            trust: read("trust")?,
            intimacy: read("intimacy")?,
            power_gap: read("power_gap")?,
            dependence: read("dependence")?,
            conflict: read("conflict")?,
            extra,
        })
    }
}

/// 状态流转历史条目（每次成功流转追加一条）。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackEvent {
    pub at_message_id: Option<String>,
    pub from_stage: RelationshipStage,
    pub to_stage: RelationshipStage,
    pub trigger: String,
    pub extra: BTreeMap<String, Json>,
}

impl TrackEvent {
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        if let Some(id) = &self.at_message_id {
            obj.insert("at_message_id".to_string(), Json::from(id.clone()));
        }
        obj.insert("from_stage".to_string(), self.from_stage.to_json());
        obj.insert("to_stage".to_string(), self.to_stage.to_json());
        obj.insert("trigger".to_string(), Json::from(self.trigger.clone()));
        for (key, value) in &self.extra {
            if matches!(
                key.as_str(),
                "at_message_id" | "from_stage" | "to_stage" | "trigger"
            ) {
                continue;
            }
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("event_history 条目必须是对象"));
        };
        let at_message_id = match obj.get("at_message_id") {
            None | Some(Json::Null) => None,
            Some(raw) => Some(
                raw.as_str()
                    .ok_or_else(|| {
                        CharacterError::validation("event_history.at_message_id 必须是字符串")
                    })?
                    .to_string(),
            ),
        };
        let from_stage = RelationshipStage::from_json(
            obj.get("from_stage")
                .ok_or_else(|| CharacterError::validation("event_history 条目缺少 from_stage"))?,
        )?;
        let to_stage = RelationshipStage::from_json(
            obj.get("to_stage")
                .ok_or_else(|| CharacterError::validation("event_history 条目缺少 to_stage"))?,
        )?;
        let trigger = obj
            .get("trigger")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "at_message_id" | "from_stage" | "to_stage" | "trigger"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            at_message_id,
            from_stage,
            to_stage,
            trigger,
            extra,
        })
    }
}

/// 关系轨迹（`from_id → to_id` 的关系格位状态机）。
#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipTrack {
    pub schema_version: u32,
    pub from_id: String,
    pub to_id: String,
    pub stage: RelationshipStage,
    pub trigger_card: String,
    pub return_conditions: ReturnConditions,
    pub cooldown: u32,
    pub event_history: Vec<TrackEvent>,
    pub quality: Option<RelationshipQuality>,
    pub extra: BTreeMap<String, Json>,
}

impl RelationshipTrack {
    pub fn new(from_id: &str, to_id: &str) -> Result<Self, CharacterError> {
        if from_id.trim().is_empty() || to_id.trim().is_empty() {
            return Err(CharacterError::validation("from_id / to_id 不能为空"));
        }
        Ok(Self {
            schema_version: 1,
            from_id: from_id.to_string(),
            to_id: to_id.to_string(),
            stage: RelationshipStage::Stage(0),
            trigger_card: String::new(),
            return_conditions: ReturnConditions::default(),
            cooldown: 0,
            event_history: Vec::new(),
            quality: None,
            extra: BTreeMap::new(),
        })
    }

    /// 读取/设置关系质量：修改质量不自动跳格；跳格不自动改质量。
    pub fn quality_mut(&mut self) -> Option<&mut RelationshipQuality> {
        self.quality.as_mut()
    }

    /// 每回合推进：冷却递减到 0 为止。
    pub fn advance_turn(&mut self) -> u32 {
        if self.cooldown > 0 {
            self.cooldown -= 1;
        }
        self.cooldown
    }

    /// 执行一次格位流转：成功则追加 `event_history`，失败不改任何字段。
    ///
    /// - `trigger`：3→4 必填非空触发牌（可为六类已知之一或作者自定义）；其他流转用于事件记录，缺省记 `"advance"`。
    /// - `at_message_id`：可选消息 id。
    /// - `conditions`：仅 X→4′ 使用。
    pub fn advance_to(
        &mut self,
        target: RelationshipStage,
        trigger: Option<&str>,
        at_message_id: Option<&str>,
        conditions: &ReturnConditions,
        cfg: &MatchConfig,
    ) -> Result<(), CharacterError> {
        let from = self.stage;
        if from == target {
            // 保持不动（含 4′ 复联后保持 4′）：不流转、不写历史。
            return Ok(());
        }
        // 4 不可逆：4/5/6/4′ 回 3 或更低一律拒绝。
        if from.is_stage_4_or_later()
            && matches!(target, RelationshipStage::Stage(level) if level <= 3)
        {
            return Err(CharacterError::new(
                codes::IRREVERSIBLE_STAGE_4,
                format!("格位 {} 不可逆，不能回到 {}", from.label(), target.label()),
            ));
        }
        let allowed = matches!(
            (from, target),
            (RelationshipStage::Stage(0), RelationshipStage::Stage(1))
                | (RelationshipStage::Stage(1), RelationshipStage::Stage(2))
                | (RelationshipStage::Stage(2), RelationshipStage::Stage(3))
                | (RelationshipStage::Stage(3), RelationshipStage::Stage(4))
                | (RelationshipStage::Stage(4), RelationshipStage::Stage(5))
                | (RelationshipStage::Stage(4), RelationshipStage::X)
                | (RelationshipStage::Stage(5), RelationshipStage::Stage(6))
                | (RelationshipStage::Stage(5), RelationshipStage::X)
                | (RelationshipStage::Stage(6), RelationshipStage::X)
                | (RelationshipStage::X, RelationshipStage::Ghost4p)
                | (RelationshipStage::Ghost4p, RelationshipStage::Stage(5))
        );
        if !allowed {
            // X 不能直接回 5，也不能直接回 4；需先进 4′。
            return Err(CharacterError::new(
                codes::INVALID_STAGE_TRANSITION,
                format!("不允许的流转：{} → {}", from.label(), target.label()),
            ));
        }

        let mut new_trigger_card: Option<String> = None;
        let mut new_cooldown: Option<u32> = None;
        let event_trigger: String;

        match (from, target) {
            (RelationshipStage::Stage(3), RelationshipStage::Stage(4)) => {
                let card = trigger.map(str::trim).unwrap_or("");
                if card.is_empty() {
                    return Err(CharacterError::new(
                        codes::TRIGGER_CARD_REQUIRED,
                        "3→4 必须提供非空触发牌",
                    ));
                }
                if self.cooldown != 0 {
                    return Err(CharacterError::new(
                        codes::COOLDOWN_ACTIVE,
                        format!("冷却未结束（剩余 {} 回合），不能进入 4", self.cooldown),
                    ));
                }
                new_trigger_card = Some(card.to_string());
                new_cooldown = Some(cfg.stage_4_cooldown);
                event_trigger = card.to_string();
            }
            (RelationshipStage::X, RelationshipStage::Ghost4p) => {
                if self.cooldown != 0 {
                    return Err(CharacterError::new(
                        codes::COOLDOWN_ACTIVE,
                        format!("冷却未结束（剩余 {} 回合），不能进入 4′", self.cooldown),
                    ));
                }
                if !conditions.satisfied(cfg) {
                    return Err(CharacterError::new(
                        codes::RETURN_CONDITIONS_NOT_MET,
                        format!(
                            "X→4′ 需同时满足：内在分 ≥ {}（当前 {}）、已经发生过（{}）、没好好结束（{}）",
                            cfg.return_inner_threshold,
                            conditions.inner_score,
                            conditions.has_been_intimate,
                            conditions.ended_badly
                        ),
                    ));
                }
                new_cooldown = Some(cfg.stage_4_cooldown);
                event_trigger = trigger
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or("return")
                    .to_string();
            }
            _ => {
                event_trigger = trigger
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or("advance")
                    .to_string();
            }
        }

        // 校验全部通过后才写入。
        self.stage = target;
        if let Some(card) = new_trigger_card {
            self.trigger_card = card;
        }
        if let Some(cooldown) = new_cooldown {
            self.cooldown = cooldown;
        }
        self.event_history.push(TrackEvent {
            at_message_id: at_message_id.map(|id| id.to_string()),
            from_stage: from,
            to_stage: target,
            trigger: event_trigger,
            extra: BTreeMap::new(),
        });
        Ok(())
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("RelationshipTrack 必须是对象"));
        };
        let from_id = obj
            .get("from_id")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CharacterError::validation("RelationshipTrack 缺少 from_id"))?;
        let to_id = obj
            .get("to_id")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| CharacterError::validation("RelationshipTrack 缺少 to_id"))?;
        let stage = RelationshipStage::from_json(
            obj.get("stage")
                .ok_or_else(|| CharacterError::validation("RelationshipTrack 缺少 stage"))?,
        )?;
        let trigger_card = match obj.get("trigger_card") {
            None | Some(Json::Null) => String::new(),
            Some(raw) => raw
                .as_str()
                .ok_or_else(|| CharacterError::validation("trigger_card 必须是字符串"))?
                .to_string(),
        };
        let return_conditions = match obj.get("return_conditions") {
            None | Some(Json::Null) => ReturnConditions::default(),
            Some(raw) => ReturnConditions::from_json(raw)?,
        };
        let cooldown = match obj.get("cooldown") {
            None | Some(Json::Null) => 0,
            Some(raw) => raw
                .as_u64()
                .ok_or_else(|| CharacterError::validation("cooldown 必须是非负整数"))?
                as u32,
        };
        let mut event_history = Vec::new();
        if let Some(raw) = obj.get("event_history") {
            let Some(arr) = raw.as_array() else {
                return Err(CharacterError::validation("event_history 必须是数组"));
            };
            for item in arr {
                event_history.push(TrackEvent::from_json(item)?);
            }
        }
        let quality = match obj.get("quality") {
            None | Some(Json::Null) => None,
            Some(raw) => Some(RelationshipQuality::from_json(raw)?),
        };
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if matches!(
                key.as_str(),
                "schema_version"
                    | "from_id"
                    | "to_id"
                    | "stage"
                    | "trigger_card"
                    | "return_conditions"
                    | "cooldown"
                    | "event_history"
                    | "quality"
            ) {
                continue;
            }
            extra.insert(key.clone(), val.clone());
        }
        Ok(Self {
            schema_version: 1,
            from_id: from_id.to_string(),
            to_id: to_id.to_string(),
            stage,
            trigger_card,
            return_conditions,
            cooldown,
            event_history,
            quality,
            extra,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("schema_version".to_string(), Json::from(1u32));
        obj.insert("from_id".to_string(), Json::from(self.from_id.clone()));
        obj.insert("to_id".to_string(), Json::from(self.to_id.clone()));
        obj.insert("stage".to_string(), self.stage.to_json());
        obj.insert(
            "trigger_card".to_string(),
            Json::from(self.trigger_card.clone()),
        );
        obj.insert(
            "return_conditions".to_string(),
            self.return_conditions.to_json(),
        );
        obj.insert("cooldown".to_string(), Json::from(u64::from(self.cooldown)));
        obj.insert(
            "event_history".to_string(),
            Json::Array(self.event_history.iter().map(TrackEvent::to_json).collect()),
        );
        if let Some(quality) = &self.quality {
            obj.insert("quality".to_string(), quality.to_json());
        }
        for (key, value) in &self.extra {
            obj.insert(key.clone(), value.clone());
        }
        Json::Object(obj)
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 系统实体 / 系统规则 / 确定性结算（设计稿 §11.54 / §15.4 / §15.7）。
//!
//! 边界：
//! - 只有从世界卡/规则模块 JSON 显式声明了规则的系统实体才有结算权；空规则实体与正文里的“系统奖励”文本不触发任何结算；
//! - 真实状态与显示文案分离：结算永远按真实状态，作者可显式配置不可靠显示；
//! - 同一 `dedupe_key` 在同一存档内唯一（由 `existing_dedupe` 与 world-store 唯一约束双重保证）；
//! - `SystemEvent` 结构符合 `spec/schema/system-event.v1.json`；本模块只产出事件，不直接通知 UI。
#![forbid(unsafe_code)]

use crate::error::{RuleError, codes};
use crate::science;
use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, WorldRng, WorldState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemVisibility {
    Player,
    Character,
    Hidden,
}

impl SystemVisibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Character => "character",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "player" => Some(Self::Player),
            "character" => Some(Self::Character),
            "hidden" => Some(Self::Hidden),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEventType {
    Settlement,
    TaskUpdate,
    Reward,
    Penalty,
    Alert,
    System,
}

impl SystemEventType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Settlement => "settlement",
            Self::TaskUpdate => "task_update",
            Self::Reward => "reward",
            Self::Penalty => "penalty",
            Self::Alert => "alert",
            Self::System => "system",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "settlement" => Some(Self::Settlement),
            "task_update" => Some(Self::TaskUpdate),
            "reward" => Some(Self::Reward),
            "penalty" => Some(Self::Penalty),
            "alert" => Some(Self::Alert),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    Action,
    Time,
    AttributeThreshold,
    Completion,
    RandomWeight,
}

impl TriggerKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "action" => Some(Self::Action),
            "time" => Some(Self::Time),
            "attribute_threshold" => Some(Self::AttributeThreshold),
            "completion" => Some(Self::Completion),
            "random_weight" => Some(Self::RandomWeight),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Action => "action",
            Self::Time => "time",
            Self::AttributeThreshold => "attribute_threshold",
            Self::Completion => "completion",
            Self::RandomWeight => "random_weight",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettlementTiming {
    AfterAction,
    TurnEnd,
    Daily,
    OnNode,
    Tick,
}

impl SettlementTiming {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "after_action" => Some(Self::AfterAction),
            "turn_end" => Some(Self::TurnEnd),
            "daily" => Some(Self::Daily),
            "on_node" => Some(Self::OnNode),
            "tick" => Some(Self::Tick),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::AfterAction => "after_action",
            Self::TurnEnd => "turn_end",
            Self::Daily => "daily",
            Self::OnNode => "on_node",
            Self::Tick => "tick",
        }
    }
}

/// 状态变更操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectOp {
    Add,
    Sub,
    Set,
    Clamp,
}

impl EffectOp {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "add" => Some(Self::Add),
            "sub" => Some(Self::Sub),
            "set" => Some(Self::Set),
            "clamp" => Some(Self::Clamp),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Sub => "sub",
            Self::Set => "set",
            Self::Clamp => "clamp",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effect {
    pub var: String,
    pub op: EffectOp,
    pub value: i64,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

impl Effect {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("var", Json::from(self.var.clone())),
            ("op", Json::from(self.op.as_str())),
            ("value", Json::from(self.value)),
            ("min", self.min.map_or(Json::Null, Json::from)),
            ("max", self.max.map_or(Json::Null, Json::from)),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerSpec {
    pub kind: TriggerKind,
    pub action: Option<String>,
    pub every_minutes: Option<u64>,
    pub start_minute: Option<u64>,
    pub variable: Option<String>,
    pub op: Option<String>,
    pub value: Option<i64>,
    pub weight: Option<u32>,
}

impl TriggerSpec {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("kind", Json::from(self.kind.as_str())),
            (
                "action",
                self.action
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            (
                "every_minutes",
                self.every_minutes.map_or(Json::Null, Json::from),
            ),
            (
                "start_minute",
                self.start_minute.map_or(Json::Null, Json::from),
            ),
            (
                "variable",
                self.variable
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            (
                "op",
                self.op
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            ("value", self.value.map_or(Json::Null, Json::from)),
            ("weight", self.weight.map_or(Json::Null, Json::from)),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SystemAction {
    pub action_id: String,
    pub label: String,
    pub extra: BTreeMap<String, Json>,
}

impl SystemAction {
    pub fn to_json(&self) -> Json {
        let mut obj = self.extra.clone();
        obj.insert("action_id".to_string(), Json::from(self.action_id.clone()));
        obj.insert("label".to_string(), Json::from(self.label.clone()));
        Json::Object(obj)
    }
}

/// 单条系统规则（确定性、可校验）。
#[derive(Debug, Clone, PartialEq)]
pub struct SystemRule {
    pub rule_id: String,
    pub title: String,
    pub event_type: SystemEventType,
    pub trigger: TriggerSpec,
    pub settlement: SettlementTiming,
    pub effects: Vec<Effect>,
    pub reward_label: Option<String>,
    pub penalty_label: Option<String>,
    pub max_triggers: Option<u32>,
    pub cooldown_minutes: u64,
    pub priority: i64,
    pub reliable_display: bool,
    pub display_text: Option<String>,
    pub unreliable_display: Option<String>,
    pub actions: Vec<SystemAction>,
    pub extra: BTreeMap<String, Json>,
}

impl SystemRule {
    pub fn has_effect_or_label(&self) -> bool {
        !self.effects.is_empty() || self.reward_label.is_some() || self.penalty_label.is_some()
    }

    pub fn to_json(&self) -> Json {
        let mut obj = self.extra.clone();
        obj.insert("rule_id".to_string(), Json::from(self.rule_id.clone()));
        obj.insert("title".to_string(), Json::from(self.title.clone()));
        obj.insert(
            "event_type".to_string(),
            Json::from(self.event_type.as_str()),
        );
        obj.insert("trigger".to_string(), self.trigger.to_json());
        obj.insert(
            "settlement".to_string(),
            Json::from(self.settlement.as_str()),
        );
        obj.insert(
            "effects".to_string(),
            Json::Array(self.effects.iter().map(Effect::to_json).collect()),
        );
        if let Some(label) = &self.reward_label {
            obj.insert("reward_label".to_string(), Json::from(label.clone()));
        }
        if let Some(label) = &self.penalty_label {
            obj.insert("penalty_label".to_string(), Json::from(label.clone()));
        }
        obj.insert(
            "max_triggers".to_string(),
            self.max_triggers.map_or(Json::Null, Json::from),
        );
        obj.insert(
            "cooldown_minutes".to_string(),
            Json::from(self.cooldown_minutes),
        );
        obj.insert("priority".to_string(), Json::from(self.priority));
        obj.insert(
            "reliable_display".to_string(),
            Json::from(self.reliable_display),
        );
        if let Some(text) = &self.display_text {
            obj.insert("display_text".to_string(), Json::from(text.clone()));
        }
        if let Some(text) = &self.unreliable_display {
            obj.insert("unreliable_display".to_string(), Json::from(text.clone()));
        }
        obj.insert(
            "actions".to_string(),
            Json::Array(self.actions.iter().map(SystemAction::to_json).collect()),
        );
        Json::Object(obj)
    }
}

/// 系统实体定义（从世界卡/规则模块 JSON 解析）。
#[derive(Debug, Clone, PartialEq)]
pub struct SystemEntity {
    pub schema_version: u32,
    pub system_id: String,
    pub display_name: String,
    pub broadcast_format: String,
    pub display_hint: Option<String>,
    pub visibility: SystemVisibility,
    pub initial_state: BTreeMap<String, i64>,
    pub rules: Vec<SystemRule>,
    pub extra: BTreeMap<String, Json>,
}

impl SystemEntity {
    /// 未声明规则的系统实体没有结算权（按普通剧情角色处理）。
    pub fn has_settlement_authority(&self) -> bool {
        !self.rules.is_empty()
    }

    pub fn from_json(value: &Json) -> Result<Self, RuleError> {
        let Some(obj) = value.as_object() else {
            return Err(RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                "SystemEntity 必须是 JSON 对象",
            ));
        };
        let system_id = read_required_str(obj, "system_id", codes::INVALID_SYSTEM_ENTITY)?;
        let display_name =
            read_optional_str(obj, "display_name").unwrap_or_else(|| system_id.clone());
        if display_name.trim().is_empty() {
            return Err(RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                "系统实体 display_name 不能为空",
            ));
        }
        let schema_version = obj
            .get("schema_version")
            .and_then(Json::as_i64)
            .unwrap_or(1);
        if schema_version != 1 {
            return Err(RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("system entity schema_version 只支持 1，实际 {schema_version}"),
            ));
        }
        let visibility_raw =
            read_optional_str(obj, "visibility").unwrap_or_else(|| "player".into());
        let visibility = SystemVisibility::parse(&visibility_raw).ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("visibility 只能是 player|character|hidden，实际 {visibility_raw}"),
            )
        })?;
        let broadcast_format = read_optional_str(obj, "broadcast_format")
            .unwrap_or_else(|| "【{system}】{title}".into());
        let display_hint = read_optional_str(obj, "display_hint");

        let mut initial_state = BTreeMap::new();
        if let Some(initial) = obj.get("initial_state") {
            let Some(map) = initial.as_object() else {
                return Err(RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    "initial_state 必须是对象",
                ));
            };
            for (k, v) in map {
                let n = v.as_i64().ok_or_else(|| {
                    RuleError::new(
                        codes::INVALID_SYSTEM_ENTITY,
                        format!("initial_state.{k} 必须是整数"),
                    )
                })?;
                initial_state.insert(k.clone(), n);
            }
        }

        let mut rules = Vec::new();
        if let Some(raw_rules) = obj.get("rules") {
            let Some(arr) = raw_rules.as_array() else {
                return Err(RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    "rules 必须是数组",
                ));
            };
            let mut seen = BTreeSet::new();
            for (index, item) in arr.iter().enumerate() {
                let rule = parse_rule(item, index)?;
                if !seen.insert(rule.rule_id.clone()) {
                    return Err(RuleError::new(
                        codes::INVALID_SYSTEM_ENTITY,
                        format!("规则 id 重复：{}", rule.rule_id),
                    ));
                }
                rules.push(rule);
            }
        } else {
            // 兼容规则作为顶层数组 `system_rules` 的写法（未声明规则则为空）。
            if let Some(raw_rules) = obj.get("system_rules").and_then(Json::as_array) {
                let mut seen = BTreeSet::new();
                for (index, item) in raw_rules.iter().enumerate() {
                    let rule = parse_rule(item, index)?;
                    if !seen.insert(rule.rule_id.clone()) {
                        return Err(RuleError::new(
                            codes::INVALID_SYSTEM_ENTITY,
                            format!("规则 id 重复：{}", rule.rule_id),
                        ));
                    }
                    rules.push(rule);
                }
            }
        }
        rules.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.rule_id.cmp(&b.rule_id))
        });

        let known = [
            "schema_version",
            "system_id",
            "display_name",
            "broadcast_format",
            "display_hint",
            "visibility",
            "initial_state",
            "rules",
            "system_rules",
        ];
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            if !known.contains(&key.as_str()) {
                extra.insert(key.clone(), val.clone());
            }
        }

        Ok(Self {
            schema_version: schema_version as u32,
            system_id,
            display_name,
            broadcast_format,
            display_hint,
            visibility,
            initial_state,
            rules,
            extra,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut obj = self.extra.clone();
        obj.insert(
            "schema_version".to_string(),
            Json::from(u64::from(self.schema_version)),
        );
        obj.insert("system_id".to_string(), Json::from(self.system_id.clone()));
        obj.insert(
            "display_name".to_string(),
            Json::from(self.display_name.clone()),
        );
        obj.insert(
            "broadcast_format".to_string(),
            Json::from(self.broadcast_format.clone()),
        );
        if let Some(hint) = &self.display_hint {
            obj.insert("display_hint".to_string(), Json::from(hint.clone()));
        }
        obj.insert(
            "visibility".to_string(),
            Json::from(self.visibility.as_str()),
        );
        let initial = self
            .initial_state
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(*v)))
            .collect();
        obj.insert("initial_state".to_string(), Json::Object(initial));
        obj.insert(
            "rules".to_string(),
            Json::Array(self.rules.iter().map(SystemRule::to_json).collect()),
        );
        Json::Object(obj)
    }
}

fn read_required_str(
    obj: &BTreeMap<String, Json>,
    key: &str,
    code: &'static str,
) -> Result<String, RuleError> {
    let raw = obj
        .get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .unwrap_or("");
    if raw.is_empty() {
        return Err(RuleError::new(code, format!("缺少非空字符串字段 {key}")));
    }
    Ok(raw.to_string())
}

fn read_optional_str(obj: &BTreeMap<String, Json>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
}

fn parse_rule(value: &Json, index: usize) -> Result<SystemRule, RuleError> {
    let Some(obj) = value.as_object() else {
        return Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("rules[{index}] 必须是对象"),
        ));
    };
    let rule_id = read_required_str(obj, "rule_id", codes::INVALID_SYSTEM_ENTITY)?;
    let title = read_optional_str(obj, "title").unwrap_or_else(|| rule_id.clone());
    let event_raw =
        read_optional_str(obj, "event_type").unwrap_or_else(|| "settlement".to_string());
    let event_type = SystemEventType::parse(&event_raw).ok_or_else(|| {
        RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} event_type 非法：{event_raw}"),
        )
    })?;
    let settlement_raw = read_optional_str(obj, "settlement").unwrap_or_else(|| "tick".to_string());
    let settlement = SettlementTiming::parse(&settlement_raw).ok_or_else(|| {
        RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} settlement 非法：{settlement_raw}"),
        )
    })?;
    let trigger_raw = obj.get("trigger").ok_or_else(|| {
        RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} 缺少 trigger"),
        )
    })?;
    let trigger = parse_trigger(trigger_raw, &rule_id)?;

    let mut effects = Vec::new();
    if let Some(raw) = obj.get("effects") {
        effects.extend(parse_effects(raw, &rule_id)?);
    }
    let mut reward_label = read_optional_str(obj, "reward_label");
    if let Some(reward) = obj.get("reward") {
        match reward {
            Json::String(s) => reward_label = Some(s.clone()),
            Json::Object(_) => {
                if let Some(label) = reward.get("label").and_then(Json::as_str) {
                    reward_label = Some(label.to_string());
                }
                if let Some(raw_fx) = reward.get("effects") {
                    effects.extend(parse_effects(raw_fx, &rule_id)?);
                }
            }
            _ => {
                return Err(RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    format!("规则 {rule_id} reward 必须是字符串或对象"),
                ));
            }
        }
    }
    let mut penalty_label = read_optional_str(obj, "penalty_label");
    if let Some(penalty) = obj.get("penalty") {
        match penalty {
            Json::String(s) => penalty_label = Some(s.clone()),
            Json::Object(_) => {
                if let Some(label) = penalty.get("label").and_then(Json::as_str) {
                    penalty_label = Some(label.to_string());
                }
                if let Some(raw_fx) = penalty.get("effects") {
                    effects.extend(parse_effects(raw_fx, &rule_id)?);
                }
            }
            _ => {
                return Err(RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    format!("规则 {rule_id} penalty 必须是字符串或对象"),
                ));
            }
        }
    }

    let cooldown_minutes = match obj.get("cooldown_minutes") {
        None | Some(Json::Null) => 0,
        Some(v) => v.as_u64().ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} cooldown_minutes 必须是非负整数"),
            )
        })?,
    };
    let max_triggers = match obj.get("max_triggers") {
        None | Some(Json::Null) => None,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    format!("规则 {rule_id} max_triggers 必须是非负整数"),
                )
            })?;
            if n == 0 {
                None
            } else {
                Some(n.min(u64::from(u32::MAX)) as u32)
            }
        }
    };
    let priority = obj.get("priority").and_then(Json::as_i64).unwrap_or(0);
    let reliable_display = obj
        .get("reliable_display")
        .and_then(Json::as_bool)
        .unwrap_or(true);
    let (parsed_display_text, parsed_unreliable) = parse_display(obj.get("display"), &rule_id)?;
    let display_text = parsed_display_text.or_else(|| read_optional_str(obj, "display_text"));
    let unreliable_display =
        parsed_unreliable.or_else(|| read_optional_str(obj, "unreliable_display"));
    let mut actions = Vec::new();
    if let Some(raw_actions) = obj.get("actions") {
        if let Some(arr) = raw_actions.as_array() {
            for item in arr {
                if let Some(aobj) = item.as_object() {
                    let action_id = aobj
                        .get("action_id")
                        .and_then(Json::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    let label = aobj
                        .get("label")
                        .and_then(Json::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty());
                    if let (Some(action_id), Some(label)) = (action_id, label) {
                        let mut extra = BTreeMap::new();
                        for (k, v) in aobj {
                            if k != "action_id" && k != "label" {
                                extra.insert(k.clone(), v.clone());
                            }
                        }
                        actions.push(SystemAction {
                            action_id: action_id.to_string(),
                            label: label.to_string(),
                            extra,
                        });
                    }
                }
            }
        }
    }
    let known = [
        "rule_id",
        "title",
        "event_type",
        "trigger",
        "settlement",
        "effects",
        "reward",
        "penalty",
        "reward_label",
        "penalty_label",
        "max_triggers",
        "cooldown_minutes",
        "priority",
        "reliable_display",
        "display",
        "display_text",
        "unreliable_display",
        "actions",
    ];
    let mut extra = BTreeMap::new();
    for (key, val) in obj {
        if !known.contains(&key.as_str()) {
            extra.insert(key.clone(), val.clone());
        }
    }
    Ok(SystemRule {
        rule_id,
        title,
        event_type,
        trigger,
        settlement,
        effects,
        reward_label,
        penalty_label,
        max_triggers,
        cooldown_minutes,
        priority,
        reliable_display,
        display_text,
        unreliable_display,
        actions,
        extra,
    })
}

fn parse_trigger(value: &Json, rule_id: &str) -> Result<TriggerSpec, RuleError> {
    let obj = value.as_object().ok_or_else(|| {
        RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} trigger 必须是对象"),
        )
    })?;
    let kind_raw = obj.get("kind").and_then(Json::as_str).unwrap_or("tick");
    let kind = TriggerKind::parse(kind_raw).ok_or_else(|| {
        RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} trigger.kind 非法：{kind_raw}"),
        )
    })?;
    let action = obj.get("action").and_then(Json::as_str).map(str::to_string);
    let every_minutes = match obj.get("every_minutes") {
        None | Some(Json::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} every_minutes 必须是非负整数"),
            )
        })?),
    };
    let start_minute = match obj.get("start_minute") {
        None | Some(Json::Null) => None,
        Some(v) => Some(v.as_u64().ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} start_minute 必须是非负整数"),
            )
        })?),
    };
    let variable = obj
        .get("variable")
        .and_then(Json::as_str)
        .map(str::to_string);
    let op = obj.get("op").and_then(Json::as_str).map(str::to_string);
    let value = match obj.get("value") {
        None | Some(Json::Null) => None,
        Some(v) => Some(v.as_i64().ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} trigger.value 必须是整数"),
            )
        })?),
    };
    let weight = match obj.get("weight") {
        None | Some(Json::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    RuleError::new(
                        codes::INVALID_SYSTEM_ENTITY,
                        format!("规则 {rule_id} trigger.weight 必须是非负整数"),
                    )
                })?,
        ),
    };
    if kind == TriggerKind::Time && every_minutes.unwrap_or(0) == 0 {
        return Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} 时间触发必须有 every_minutes > 0"),
        ));
    }
    if kind == TriggerKind::Action && action.as_deref().unwrap_or("").trim().is_empty() {
        return Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} 行动触发必须有 action"),
        ));
    }
    if matches!(
        kind,
        TriggerKind::AttributeThreshold | TriggerKind::Completion
    ) && variable.as_deref().unwrap_or("").trim().is_empty()
    {
        return Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} 属性/完成度触发必须有 variable"),
        ));
    }
    Ok(TriggerSpec {
        kind,
        action,
        every_minutes,
        start_minute,
        variable,
        op,
        value,
        weight,
    })
}

fn parse_effects(value: &Json, rule_id: &str) -> Result<Vec<Effect>, RuleError> {
    let Some(arr) = value.as_array() else {
        return Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} effects 必须是数组"),
        ));
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            return Err(RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} effects 条目必须是对象"),
            ));
        };
        let var = obj
            .get("var")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    format!("规则 {rule_id} effects 条目缺少 var"),
                )
            })?
            .to_string();
        let op_raw = obj.get("op").and_then(Json::as_str).unwrap_or("add");
        let op = EffectOp::parse(op_raw).ok_or_else(|| {
            RuleError::new(
                codes::INVALID_SYSTEM_ENTITY,
                format!("规则 {rule_id} effect op 非法：{op_raw}"),
            )
        })?;
        let value = obj.get("value").and_then(Json::as_i64).unwrap_or(0);
        let min = obj.get("min").and_then(Json::as_i64);
        let max = obj.get("max").and_then(Json::as_i64);
        if let (Some(lo), Some(hi)) = (min, max) {
            if lo > hi {
                return Err(RuleError::new(
                    codes::INVALID_SYSTEM_ENTITY,
                    format!("规则 {rule_id} effect 边界 min > max"),
                ));
            }
        }
        out.push(Effect {
            var,
            op,
            value,
            min,
            max,
        });
    }
    Ok(out)
}

fn parse_display(
    value: Option<&Json>,
    rule_id: &str,
) -> Result<(Option<String>, Option<String>), RuleError> {
    let Some(v) = value else {
        return Ok((None, None));
    };
    match v {
        Json::String(s) => Ok((Some(s.clone()), None)),
        Json::Object(obj) => Ok((
            obj.get("text")
                .and_then(Json::as_str)
                .or_else(|| obj.get("title").and_then(Json::as_str))
                .map(str::to_string),
            obj.get("unreliable")
                .and_then(Json::as_str)
                .map(str::to_string),
        )),
        _ => Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("规则 {rule_id} display 必须是字符串或对象"),
        )),
    }
}

/// 系统运行时状态（存在 `WorldState.variables["systems"][system_id]`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemRuntime {
    pub state: BTreeMap<String, i64>,
    pub uses: BTreeMap<String, u32>,
    pub last_fired_minute: BTreeMap<String, u64>,
    pub last_fired_tick: BTreeMap<String, u64>,
}

impl SystemRuntime {
    pub fn from_entity(entity: &SystemEntity, existing: Option<&Json>) -> Self {
        let mut base = Self {
            state: entity.initial_state.clone(),
            ..Self::default()
        };
        let Some(obj) = existing.and_then(Json::as_object) else {
            return base;
        };
        if let Some(state) = obj.get("state").and_then(Json::as_object) {
            for (k, v) in state {
                let n = v
                    .as_i64()
                    .or_else(|| base.state.get(k).copied())
                    .unwrap_or(0);
                base.state.insert(k.clone(), n);
            }
        }
        if let Some(runtime) = obj.get("runtime").and_then(Json::as_object) {
            for (rule_id, item) in runtime {
                let uses = item
                    .get("uses")
                    .and_then(Json::as_u64)
                    .unwrap_or(0)
                    .min(u64::from(u32::MAX)) as u32;
                let last_minute = item
                    .get("last_fired_minute")
                    .and_then(Json::as_u64)
                    .unwrap_or(0);
                let last_tick = item
                    .get("last_fired_tick")
                    .and_then(Json::as_u64)
                    .unwrap_or(0);
                base.uses.insert(rule_id.clone(), uses);
                base.last_fired_minute.insert(rule_id.clone(), last_minute);
                base.last_fired_tick.insert(rule_id.clone(), last_tick);
            }
        }
        base
    }

    pub fn to_json(&self) -> Json {
        let state = self
            .state
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(*v)))
            .collect();
        let mut runtime = BTreeMap::new();
        for (rule_id, uses) in &self.uses {
            runtime.insert(
                rule_id.clone(),
                Json::object(vec![
                    ("uses", Json::from(u64::from(*uses))),
                    (
                        "last_fired_minute",
                        Json::from(*self.last_fired_minute.get(rule_id).unwrap_or(&0)),
                    ),
                    (
                        "last_fired_tick",
                        Json::from(*self.last_fired_tick.get(rule_id).unwrap_or(&0)),
                    ),
                ]),
            );
        }
        Json::object(vec![
            ("state", Json::Object(state)),
            ("runtime", Json::Object(runtime)),
        ])
    }
}

/// 一次结算调用的上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleContext {
    pub world_id: String,
    pub epoch: u64,
    pub tick: u64,
    pub clock_minutes: u64,
    pub base_epoch_secs: u64,
    pub action: Option<String>,
    pub node: Option<String>,
}

/// 单次结算结果。
#[derive(Debug, Clone, PartialEq)]
pub struct SettlementOutcome {
    pub system_id: String,
    pub system_state: Json,
    pub system_events: Vec<Json>,
    pub event_log: Vec<Json>,
    pub fired_rule_ids: Vec<String>,
    pub skipped: Vec<(String, String)>,
}

impl Default for SettlementOutcome {
    fn default() -> Self {
        Self {
            system_id: String::new(),
            system_state: Json::Null,
            system_events: Vec::new(),
            event_log: Vec::new(),
            fired_rule_ids: Vec::new(),
            skipped: Vec::new(),
        }
    }
}

/// 单个系统实体结算：只在规则显式声明时产生 SystemEvent；重复 dedupe_key 被跳过。
/// 结算单个系统实体（无核心 readout 偏置）。
pub fn settle_system(
    entity: &SystemEntity,
    world_state: &mut WorldState,
    ctx: &SettleContext,
    existing_dedupe: &BTreeSet<String>,
) -> Result<SettlementOutcome, RuleError> {
    settle_system_with_bias(entity, world_state, ctx, existing_dedupe, 0)
}

/// 结算单个系统实体，带核心 readout 偏置（只微调随机权重触发概率，不改固定触发/数值/去重/冷却）。
pub fn settle_system_with_bias(
    entity: &SystemEntity,
    world_state: &mut WorldState,
    ctx: &SettleContext,
    existing_dedupe: &BTreeSet<String>,
    readout_bias_milli: i64,
) -> Result<SettlementOutcome, RuleError> {
    if !entity.has_settlement_authority() {
        // 未声明规则：按普通剧情角色处理，不自动获得结算权、不改任何状态。
        return Ok(SettlementOutcome {
            system_id: entity.system_id.clone(),
            system_state: Json::Null,
            ..SettlementOutcome::default()
        });
    }
    let systems_obj = world_state
        .variables
        .get("systems")
        .and_then(Json::as_object);
    let existing = systems_obj.and_then(|m| m.get(&entity.system_id)).cloned();
    let mut runtime = SystemRuntime::from_entity(entity, existing.as_ref());
    let mut outcome = SettlementOutcome {
        system_id: entity.system_id.clone(),
        ..SettlementOutcome::default()
    };
    let mut seen_this_call: BTreeSet<String> = BTreeSet::new();
    let epoch = ctx.epoch.max(1);
    let created_at =
        science::Calendar::default().format_iso8601(ctx.base_epoch_secs, ctx.clock_minutes);

    for rule in &entity.rules {
        // 1) 上限 / 冷却
        let uses = *runtime.uses.get(&rule.rule_id).unwrap_or(&0);
        if let Some(max) = rule.max_triggers {
            if uses >= max {
                outcome
                    .skipped
                    .push((rule.rule_id.clone(), "MAX_TRIGGERS".to_string()));
                continue;
            }
        }
        if rule.cooldown_minutes > 0 {
            if let Some(last) = runtime.last_fired_minute.get(&rule.rule_id).copied() {
                if ctx.clock_minutes >= last && ctx.clock_minutes - last < rule.cooldown_minutes {
                    outcome
                        .skipped
                        .push((rule.rule_id.clone(), "COOLDOWN".to_string()));
                    continue;
                }
            }
        }
        // 2) 触发条件
        if !trigger_matches(rule, &runtime, ctx, readout_bias_milli)? {
            continue;
        }
        // 3) dedupe_key：存档内唯一
        let dedupe_key = dedupe_key_for(entity, rule, ctx);
        if existing_dedupe.contains(&dedupe_key) || !seen_this_call.insert(dedupe_key.clone()) {
            outcome
                .skipped
                .push((rule.rule_id.clone(), "DEDUPED".to_string()));
            continue;
        }

        // 4) 按真实状态应用 effects
        let before = runtime.state.clone();
        for effect in &rule.effects {
            apply_effect(&mut runtime.state, effect);
        }
        let mut delta = BTreeMap::new();
        let mut all_vars: BTreeSet<String> = before.keys().cloned().collect();
        all_vars.extend(runtime.state.keys().cloned());
        for key in all_vars {
            let old = before.get(&key).copied().unwrap_or(0);
            let new = runtime.state.get(&key).copied().unwrap_or(0);
            if old != new {
                delta.insert(key, new - old);
            }
        }
        runtime
            .uses
            .insert(rule.rule_id.clone(), uses.saturating_add(1));
        runtime
            .last_fired_minute
            .insert(rule.rule_id.clone(), ctx.clock_minutes);
        runtime
            .last_fired_tick
            .insert(rule.rule_id.clone(), ctx.tick);

        // 5) 真实状态与显示文案分离
        let real_state_json: BTreeMap<String, Json> = runtime
            .state
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(*v)))
            .collect();
        let delta_json: BTreeMap<String, Json> = delta
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(*v)))
            .collect();
        let rendered_body = render_rule_body(rule, entity, &runtime.state, ctx, &delta);
        let display_text = if rule.reliable_display {
            rendered_body
        } else {
            rule.unreliable_display
                .clone()
                .or_else(|| entity.display_hint.clone())
                .unwrap_or_else(|| "（显示可能不准确）".to_string())
        };
        let title = render_title(entity, rule);
        let event_id = format!(
            "sysev-{}",
            &world_core::sha256_hex(dedupe_key.as_bytes())[..16]
        );
        let payload = Json::object(vec![
            ("rule_id", Json::from(rule.rule_id.clone())),
            ("real_state", Json::Object(real_state_json.clone())),
            ("real_delta", Json::Object(delta_json.clone())),
            (
                "reward_label",
                rule.reward_label
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            (
                "penalty_label",
                rule.penalty_label
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            ("display_reliable", Json::from(rule.reliable_display)),
            ("display_text", Json::from(display_text.clone())),
            ("world_minute", Json::from(ctx.clock_minutes)),
            ("tick", Json::from(ctx.tick)),
        ]);
        let actions = Json::Array(rule.actions.iter().map(SystemAction::to_json).collect());
        let system_event = Json::object(vec![
            ("schema_version", Json::from(1u32)),
            ("event_id", Json::from(event_id.clone())),
            ("system_id", Json::from(entity.system_id.clone())),
            ("world_id", Json::from(ctx.world_id.clone())),
            ("epoch", Json::from(epoch)),
            ("type", Json::from(rule.event_type.as_str())),
            ("title", Json::from(title.clone())),
            ("created_at", Json::from(created_at.clone())),
            ("visibility", Json::from(entity.visibility.as_str())),
            ("dedupe_key", Json::from(dedupe_key.clone())),
            ("payload", payload.clone()),
            ("actions", actions),
        ]);
        let log_entry = Json::object(vec![
            ("event_id", Json::from(event_id)),
            ("world_id", Json::from(ctx.world_id.clone())),
            ("rev", Json::from(world_state.rev)),
            ("kind", Json::from("system_event")),
            ("at_minutes", Json::from(ctx.clock_minutes)),
            ("tick", Json::from(ctx.tick)),
            ("system_id", Json::from(entity.system_id.clone())),
            ("rule_id", Json::from(rule.rule_id.clone())),
            ("title", Json::from(title)),
            ("visibility", Json::from(entity.visibility.as_str())),
            ("dedupe_key", Json::from(dedupe_key)),
            ("participants", Json::Array(vec![])),
            ("system_event", system_event.clone()),
        ]);
        outcome.fired_rule_ids.push(rule.rule_id.clone());
        outcome.system_events.push(system_event);
        outcome.event_log.push(log_entry);
    }

    outcome.system_state = runtime.to_json();
    // 写回世界状态变量 `systems.<system_id>`（单点、确定性键序）。
    let mut systems = world_state
        .variables
        .get("systems")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    systems.insert(entity.system_id.clone(), outcome.system_state.clone());
    world_state
        .variables
        .insert("systems".to_string(), Json::Object(systems));
    Ok(outcome)
}

fn trigger_matches(
    rule: &SystemRule,
    runtime: &SystemRuntime,
    ctx: &SettleContext,
    readout_bias_milli: i64,
) -> Result<bool, RuleError> {
    let trigger = &rule.trigger;
    match trigger.kind {
        TriggerKind::Action => {
            let want = trigger.action.as_deref().unwrap_or("");
            Ok(ctx.action.as_deref() == Some(want))
        }
        TriggerKind::Time => {
            let every = trigger.every_minutes.unwrap_or(0);
            if every == 0 {
                return Ok(false);
            }
            let start = trigger.start_minute.unwrap_or(0);
            if ctx.clock_minutes < start {
                return Ok(false);
            }
            Ok((ctx.clock_minutes - start) % every == 0)
        }
        TriggerKind::AttributeThreshold => {
            let var = trigger.variable.as_deref().unwrap_or("");
            let lhs = runtime.state.get(var).copied().unwrap_or(0);
            let rhs = trigger.value.unwrap_or(0);
            let op = trigger.op.as_deref().unwrap_or(">=");
            Ok(compare(lhs, op, rhs)?)
        }
        TriggerKind::Completion => {
            let var = trigger.variable.as_deref().unwrap_or("");
            let lhs = runtime.state.get(var).copied().unwrap_or(0);
            let rhs = trigger.value.unwrap_or(0);
            Ok(lhs >= rhs)
        }
        TriggerKind::RandomWeight => {
            let weight = trigger.weight.unwrap_or(0);
            if weight == 0 {
                return Ok(false);
            }
            let mut rng: WorldRng = science::context_rng(
                &format!("{}:{}", ctx.world_id, ctx.tick),
                "system-trigger",
                &[&rule.rule_id],
            );
            // readout 偏置：±250 千分位 → ±25 个百分点，仅作用于随机权重触发。
            let percent_bias = (readout_bias_milli / 10).clamp(-25, 25);
            let effective = (i64::from(weight.min(100)) + percent_bias).clamp(0, 100) as u32;
            Ok(science::roll_percent(&mut rng, effective))
        }
    }
}

fn compare(lhs: i64, op: &str, rhs: i64) -> Result<bool, RuleError> {
    match op {
        ">=" => Ok(lhs >= rhs),
        ">" => Ok(lhs > rhs),
        "<=" => Ok(lhs <= rhs),
        "<" => Ok(lhs < rhs),
        "==" | "=" => Ok(lhs == rhs),
        "!=" => Ok(lhs != rhs),
        other => Err(RuleError::new(
            codes::INVALID_SYSTEM_ENTITY,
            format!("触发条件比较符非法：{other}"),
        )),
    }
}

fn apply_effect(state: &mut BTreeMap<String, i64>, effect: &Effect) {
    let current = state.get(&effect.var).copied().unwrap_or(0);
    let mut next = match effect.op {
        EffectOp::Add => current.saturating_add(effect.value),
        EffectOp::Sub => current.saturating_sub(effect.value),
        EffectOp::Set => effect.value,
        EffectOp::Clamp => current,
    };
    if let Some(min) = effect.min {
        next = next.max(min);
    }
    if let Some(max) = effect.max {
        next = next.min(max);
    }
    state.insert(effect.var.clone(), next);
}

fn dedupe_key_for(entity: &SystemEntity, rule: &SystemRule, ctx: &SettleContext) -> String {
    match rule.trigger.kind {
        TriggerKind::Time => {
            let every = rule.trigger.every_minutes.unwrap_or(1).max(1);
            let bucket = ctx.clock_minutes / every;
            format!(
                "system:{}:{}:time:{}:{}",
                entity.system_id, rule.rule_id, ctx.world_id, bucket
            )
        }
        TriggerKind::Action => format!(
            "system:{}:{}:action:{}:tick:{}:{}",
            entity.system_id,
            rule.rule_id,
            ctx.action.as_deref().unwrap_or(""),
            ctx.tick,
            ctx.world_id
        ),
        _ => format!(
            "system:{}:{}:tick:{}:{}",
            entity.system_id, rule.rule_id, ctx.tick, ctx.world_id
        ),
    }
}

fn render_title(entity: &SystemEntity, rule: &SystemRule) -> String {
    render_template(
        &entity.broadcast_format,
        entity,
        rule,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &SettleContext {
            world_id: String::new(),
            epoch: 1,
            tick: 0,
            clock_minutes: 0,
            base_epoch_secs: 0,
            action: None,
            node: None,
        },
    )
}

fn render_rule_body(
    rule: &SystemRule,
    entity: &SystemEntity,
    state: &BTreeMap<String, i64>,
    ctx: &SettleContext,
    delta: &BTreeMap<String, i64>,
) -> String {
    if let Some(template) = &rule.display_text {
        return render_template(template, entity, rule, state, delta, ctx);
    }
    let mut parts = vec![rule.title.clone()];
    if let Some(label) = &rule.reward_label {
        parts.push(label.clone());
    }
    if let Some(label) = &rule.penalty_label {
        parts.push(label.clone());
    }
    if !delta.is_empty() {
        let changes = delta
            .iter()
            .map(|(k, v)| format!("{k}{}{}", if *v >= 0 { "+" } else { "" }, v))
            .collect::<Vec<_>>()
            .join(" ");
        parts.push(changes);
    }
    parts.join("：")
}

fn render_template(
    template: &str,
    entity: &SystemEntity,
    rule: &SystemRule,
    state: &BTreeMap<String, i64>,
    delta: &BTreeMap<String, i64>,
    ctx: &SettleContext,
) -> String {
    let mut out = template
        .replace("{system}", &entity.display_name)
        .replace("{system_id}", &entity.system_id)
        .replace("{title}", &rule.title)
        .replace("{rule_id}", &rule.rule_id)
        .replace("{minute}", &ctx.clock_minutes.to_string())
        .replace("{tick}", &ctx.tick.to_string());
    for (key, value) in state {
        out = out.replace(&format!("{{state.{key}}}"), &value.to_string());
    }
    for (key, value) in delta {
        out = out.replace(&format!("{{delta.{key}}}"), &value.to_string());
    }
    out
}

/// 批量结算多个系统实体（按 system_id 确定性顺序）；返回所有 SystemEvent 与事件日志记录。
/// 调用方需把 `system_events` 持久化到 `system_events` 表，并保持与状态写入同事务。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SettlementBatch {
    pub system_events: Vec<Json>,
    pub event_log: Vec<Json>,
    pub outcomes: Vec<SettlementOutcome>,
}

pub fn settle_all_systems(
    world_state: &mut WorldState,
    systems: &BTreeMap<String, SystemEntity>,
    ctx: &SettleContext,
    existing_dedupe: &mut BTreeSet<String>,
) -> Result<SettlementBatch, RuleError> {
    let empty = BTreeMap::new();
    settle_all_systems_with_readouts(world_state, systems, ctx, existing_dedupe, &empty)
}

/// 带核心角色 readout 偏置的系统结算：同系统 id 的 readout 作为随机权重触发的偏置输入，
/// 其余结算语义（固定触发/数值/冷却/上限/dedupe/真实状态与显示分离）保持不变。
pub fn settle_all_systems_with_readouts(
    world_state: &mut WorldState,
    systems: &BTreeMap<String, SystemEntity>,
    ctx: &SettleContext,
    existing_dedupe: &mut BTreeSet<String>,
    readouts: &BTreeMap<String, crate::npc::CoreReadout>,
) -> Result<SettlementBatch, RuleError> {
    let mut batch = SettlementBatch::default();
    for (system_id, entity) in systems {
        let bias = readouts
            .get(system_id)
            .map(|r| r.system_bias_milli())
            .unwrap_or(0);
        let outcome = settle_system_with_bias(entity, world_state, ctx, existing_dedupe, bias)?;
        for event in &outcome.system_events {
            if let Some(key) = event.get("dedupe_key").and_then(Json::as_str) {
                existing_dedupe.insert(key.to_string());
            }
        }
        let system_id_clone = system_id.clone();
        let _ = system_id_clone;
        batch.system_events.extend(outcome.system_events.clone());
        batch.event_log.extend(outcome.event_log.clone());
        batch.outcomes.push(outcome);
    }
    Ok(batch)
}

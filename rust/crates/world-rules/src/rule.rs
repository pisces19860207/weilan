// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 确定性规则注册表（现实通用规则 + 题材模块可选挂载）。
//!
//! 核心不写死题材词：`RuleRegistry::default_reality()` 只注册现实通用规则；
//! 玄幻/科幻等题材由内容包 ruleset 通过 `register_themed_rule` 可选挂载（稳定 id + 纯函数 + 校验）。
#![forbid(unsafe_code)]

use crate::error::{RuleError, codes};
use crate::science;
use std::collections::BTreeMap;
use world_core::Json;

pub type RuleHandler = fn(&RuleContext, &Json) -> Result<RuleOutput, RuleError>;

/// 规则分类：现实通用 / 题材模块。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleCategory {
    Reality,
    Themed(String),
}

impl RuleCategory {
    pub fn as_str(&self) -> String {
        match self {
            Self::Reality => "reality".to_string(),
            Self::Themed(name) => format!("themed:{name}"),
        }
    }

    pub fn parse(raw: &str) -> Self {
        if let Some(rest) = raw.strip_prefix("themed:") {
            Self::Themed(rest.to_string())
        } else {
            Self::Reality
        }
    }
}

/// 规则调用上下文（全部由世界模型显式提供，无系统时间/全局状态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleContext {
    pub world_id: String,
    pub seed: String,
    pub tick: u64,
    pub clock_minutes: u64,
}

impl RuleContext {
    pub fn derive_rng(&self, rule_id: &str) -> world_core::WorldRng {
        let tick = self.tick.to_string();
        let clock = self.clock_minutes.to_string();
        science::context_rng(
            &self.seed,
            "world-rule",
            &[&self.world_id, rule_id, &tick, &clock],
        )
    }
}

/// 规则输出：成功标志 + 结构化读数 + 说明（不是叙事正文）。
#[derive(Debug, Clone, PartialEq)]
pub struct RuleOutput {
    pub success: bool,
    pub values: Json,
    pub notes: Vec<String>,
}

impl RuleOutput {
    pub fn new(success: bool, values: Json) -> Self {
        Self {
            success,
            values,
            notes: Vec::new(),
        }
    }

    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("success", Json::from(self.success)),
            ("values", self.values.clone()),
            (
                "notes",
                Json::Array(self.notes.iter().cloned().map(Json::from).collect()),
            ),
        ])
    }
}

/// 规则条目元信息（只读查询）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleMeta {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: RuleCategory,
}

#[derive(Clone)]
struct RegisteredRule {
    meta: RuleMeta,
    handler: RuleHandler,
}

/// 规则注册表：稳定 id、纯函数、相同输入 + 相同上下文必得相同输出。
#[derive(Clone)]
pub struct RuleRegistry {
    rules: BTreeMap<String, RegisteredRule>,
}

impl Default for RuleRegistry {
    fn default() -> Self {
        Self::default_reality()
    }
}

impl RuleRegistry {
    pub fn empty() -> Self {
        Self {
            rules: BTreeMap::new(),
        }
    }

    /// 默认现实通用规则（不含任何题材词）。
    pub fn default_reality() -> Self {
        let mut registry = Self::empty();
        let reality = RuleCategory::Reality;
        registry
            .register_rule(
                "reality.capability_check",
                "能力检定",
                "比较角色能力值与难度阈值，输出是否成功与差值",
                reality.clone(),
                rule_capability_check,
            )
            .expect("real rule unique");
        registry
            .register_rule(
                "reality.contest_check",
                "对抗检定",
                "双方能力值加确定性随机扰动，比较结果",
                reality.clone(),
                rule_contest_check,
            )
            .expect("real rule unique");
        registry
            .register_rule(
                "reality.travel_time",
                "行程耗时",
                "按距离与速度换算秒/分钟（整数向上取整）",
                reality.clone(),
                rule_travel_time,
            )
            .expect("real rule unique");
        registry
            .register_rule(
                "reality.fall_injury",
                "跌落档位",
                "按跌落高度给出碰撞档位与末速度（基础科学原语）",
                reality.clone(),
                rule_fall_injury,
            )
            .expect("real rule unique");
        registry
            .register_rule(
                "reality.resource_change",
                "资源增减",
                "资源按增量变化并夹紧上下界（溢出安全）",
                reality,
                rule_resource_change,
            )
            .expect("real rule unique");
        registry
    }

    /// 注册一条新规则；重复 id 返回 `RULE_CONFLICT`。
    pub fn register_rule(
        &mut self,
        id: &str,
        title: &str,
        description: &str,
        category: RuleCategory,
        handler: RuleHandler,
    ) -> Result<(), RuleError> {
        let id = id.trim();
        if id.is_empty() {
            return Err(RuleError::new(codes::RULE_CONFLICT, "规则 id 不能为空"));
        }
        if self.rules.contains_key(id) {
            return Err(RuleError::new(
                codes::RULE_CONFLICT,
                format!("规则 id 重复：{id}"),
            ));
        }
        self.rules.insert(
            id.to_string(),
            RegisteredRule {
                meta: RuleMeta {
                    id: id.to_string(),
                    title: title.to_string(),
                    description: description.to_string(),
                    category,
                },
                handler,
            },
        );
        Ok(())
    }

    /// 题材模块挂载入口（核心不写死题材词）。
    pub fn register_themed_rule(
        &mut self,
        genre: &str,
        id: &str,
        title: &str,
        description: &str,
        handler: RuleHandler,
    ) -> Result<(), RuleError> {
        let genre = genre.trim();
        if genre.is_empty() {
            return Err(RuleError::new(codes::RULE_CONFLICT, "题材模块名不能为空"));
        }
        self.register_rule(
            id,
            title,
            description,
            RuleCategory::Themed(genre.to_string()),
            handler,
        )
    }

    pub fn get_meta(&self, id: &str) -> Option<&RuleMeta> {
        self.rules.get(id).map(|rule| &rule.meta)
    }

    /// 按 id 调用规则（未知 id 返回 `UNKNOWN_RULE`）。
    pub fn invoke(
        &self,
        id: &str,
        ctx: &RuleContext,
        input: &Json,
    ) -> Result<RuleOutput, RuleError> {
        let rule = self
            .rules
            .get(id)
            .ok_or_else(|| RuleError::new(codes::UNKNOWN_RULE, format!("未注册的规则 id：{id}")))?;
        if !input.is_object() {
            return Err(RuleError::validation("规则输入必须是 JSON 对象"));
        }
        (rule.handler)(ctx, input)
    }

    pub fn list_ids(&self) -> Vec<String> {
        self.rules.keys().cloned().collect()
    }

    pub fn list_meta(&self) -> Vec<RuleMeta> {
        self.rules.values().map(|r| r.meta.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
}

fn require_i64(input: &Json, key: &str) -> Result<i64, RuleError> {
    input
        .get(key)
        .and_then(Json::as_i64)
        .ok_or_else(|| RuleError::validation(format!("规则输入缺少整数字段 {key}")))
}

fn rule_capability_check(_ctx: &RuleContext, input: &Json) -> Result<RuleOutput, RuleError> {
    let value = require_i64(input, "value")?;
    let difficulty = require_i64(input, "difficulty")?;
    let margin = value.saturating_sub(difficulty);
    Ok(RuleOutput::new(
        value >= difficulty,
        Json::object(vec![
            ("value", Json::from(value)),
            ("difficulty", Json::from(difficulty)),
            ("margin", Json::from(margin)),
        ]),
    ))
}

fn rule_contest_check(ctx: &RuleContext, input: &Json) -> Result<RuleOutput, RuleError> {
    let a = require_i64(input, "a")?;
    let b = require_i64(input, "b")?;
    let mut rng = ctx.derive_rng("reality.contest_check");
    let roll_a = (rng.next_u64() % 21) as i64;
    let roll_b = (rng.next_u64() % 21) as i64;
    let score_a = a.saturating_add(roll_a);
    let score_b = b.saturating_add(roll_b);
    Ok(RuleOutput::new(
        score_a >= score_b,
        Json::object(vec![
            ("a", Json::from(a)),
            ("b", Json::from(b)),
            ("roll_a", Json::from(roll_a)),
            ("roll_b", Json::from(roll_b)),
            ("score_a", Json::from(score_a)),
            ("score_b", Json::from(score_b)),
        ]),
    ))
}

fn rule_travel_time(_ctx: &RuleContext, input: &Json) -> Result<RuleOutput, RuleError> {
    let distance_cm = require_i64(input, "distance_cm")?.max(0);
    let speed_cm_s = require_i64(input, "speed_cm_s")?;
    if speed_cm_s <= 0 {
        return Err(RuleError::validation("speed_cm_s 必须为正整数"));
    }
    let seconds = ((distance_cm + speed_cm_s - 1) / speed_cm_s).max(0);
    let minutes = (seconds + 59) / 60;
    Ok(RuleOutput::new(
        true,
        Json::object(vec![
            ("distance_cm", Json::from(distance_cm)),
            ("speed_cm_s", Json::from(speed_cm_s)),
            ("seconds", Json::from(seconds)),
            ("minutes", Json::from(minutes)),
        ]),
    ))
}

fn rule_fall_injury(_ctx: &RuleContext, input: &Json) -> Result<RuleOutput, RuleError> {
    let height_cm = require_i64(input, "height_cm")?.max(0);
    let tier = science::fall_tier(height_cm);
    let speed = science::free_fall_speed_cm_s(height_cm);
    Ok(RuleOutput::new(
        true,
        Json::object(vec![
            ("height_cm", Json::from(height_cm)),
            ("tier", Json::from(tier.as_str())),
            ("impact_speed_cm_s", Json::from(speed)),
        ]),
    ))
}

fn rule_resource_change(_ctx: &RuleContext, input: &Json) -> Result<RuleOutput, RuleError> {
    let current = require_i64(input, "current")?;
    let delta = input.get("delta").and_then(Json::as_i64).unwrap_or(0);
    let min = input.get("min").and_then(Json::as_i64).unwrap_or(i64::MIN);
    let max = input.get("max").and_then(Json::as_i64).unwrap_or(i64::MAX);
    if min > max {
        return Err(RuleError::validation("资源上下界非法：min > max"));
    }
    let raw = i128::from(current) + i128::from(delta);
    let clamped = raw.clamp(i128::from(min), i128::from(max));
    let next = i64::try_from(clamped).unwrap_or(if clamped > 0 { i64::MAX } else { i64::MIN });
    Ok(RuleOutput::new(
        true,
        Json::object(vec![
            ("before", Json::from(current)),
            ("delta", Json::from(delta)),
            ("after", Json::from(next)),
            ("clamped", Json::from(next != current.saturating_add(delta))),
        ]),
    ))
}

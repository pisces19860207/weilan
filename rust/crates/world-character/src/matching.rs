// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 基础喜欢值、双线行为与双向匹配（设计稿 §11.60–11.61）。
//!
//! 所有公式常量、阈值、离散枚举分值表集中在 [`MatchConfig`]，可调、可序列化。
//! 双线规则：身体分（`body_attraction` 0–60 + `kink_fit` 0–25，`physical_total` 0–85）
//! 与内在分（`inner_score` 0–85，开局 = `inner_initial` 0–15）相互独立，
//! `base_liking = physical_total + inner_score`（0–100）；不合并成一条分。
//! 匹配输出结构化结果与行为倾向，不把裸分数交给 LLM。
//! 不锚性取向：是否反应只看基础喜欢与身体分/内在分。
#![forbid(unsafe_code)]

use crate::entity::EntityCard;
use crate::error::CharacterError;
use std::collections::BTreeMap;
use world_core::Json;

/// 见面前交集（离散枚举，不接受调用方塞裸分）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreMeeting {
    None,
    HeardOf,
    Know,
}

impl PreMeeting {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::HeardOf => "heard_of",
            Self::Know => "know",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CharacterError> {
        match raw.trim() {
            "none" => Ok(Self::None),
            "heard_of" => Ok(Self::HeardOf),
            "know" => Ok(Self::Know),
            other => Err(CharacterError::validation(format!(
                "pre_meeting 只能是 none|heard_of|know，实际 {other}"
            ))),
        }
    }
}

/// 第一眼行为（离散枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstBehavior {
    Neutral,
    Polite,
    Confident,
    Awkward,
    Snarky,
    Rude,
}

impl FirstBehavior {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Polite => "polite",
            Self::Confident => "confident",
            Self::Awkward => "awkward",
            Self::Snarky => "snarky",
            Self::Rude => "rude",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CharacterError> {
        match raw.trim() {
            "neutral" => Ok(Self::Neutral),
            "polite" => Ok(Self::Polite),
            "confident" => Ok(Self::Confident),
            "awkward" => Ok(Self::Awkward),
            "snarky" => Ok(Self::Snarky),
            "rude" => Ok(Self::Rude),
            other => Err(CharacterError::validation(format!(
                "first_behavior 只能是 neutral|polite|confident|awkward|snarky|rude，实际 {other}"
            ))),
        }
    }
}

/// 身份职业初判（离散枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityFit {
    Neutral,
    Fit,
    Contrast,
}

impl IdentityFit {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Fit => "fit",
            Self::Contrast => "contrast",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CharacterError> {
        match raw.trim() {
            "neutral" => Ok(Self::Neutral),
            "fit" => Ok(Self::Fit),
            "contrast" => Ok(Self::Contrast),
            other => Err(CharacterError::validation(format!(
                "identity_fit 只能是 neutral|fit|contrast，实际 {other}"
            ))),
        }
    }
}

/// 内在初印象输入：三项离散枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnerInitialInput {
    pub pre_meeting: PreMeeting,
    pub first_behavior: FirstBehavior,
    pub identity_fit: IdentityFit,
}

impl Default for InnerInitialInput {
    fn default() -> Self {
        Self {
            pre_meeting: PreMeeting::None,
            first_behavior: FirstBehavior::Neutral,
            identity_fit: IdentityFit::Neutral,
        }
    }
}

impl InnerInitialInput {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("pre_meeting", Json::from(self.pre_meeting.as_str())),
            ("first_behavior", Json::from(self.first_behavior.as_str())),
            ("identity_fit", Json::from(self.identity_fit.as_str())),
        ])
    }

    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("InnerInitialInput 必须是对象"));
        };
        let get = |key: &str| -> Result<&str, CharacterError> {
            obj.get(key).and_then(Json::as_str).ok_or_else(|| {
                CharacterError::validation(format!("InnerInitialInput 缺少字符串字段 {key}"))
            })
        };
        Ok(Self {
            pre_meeting: PreMeeting::parse(get("pre_meeting")?)?,
            first_behavior: FirstBehavior::parse(get("first_behavior")?)?,
            identity_fit: IdentityFit::parse(get("identity_fit")?)?,
        })
    }
}

/// 内在分事件（不接入世界 tick；提供确定性事件表接口）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InnerEvent {
    SharedExperience,
    ValuesAligned,
    LieExposed,
    PublicEmbarrassment,
    ManipulationExposed,
}

impl InnerEvent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SharedExperience => "shared_experience",
            Self::ValuesAligned => "values_aligned",
            Self::LieExposed => "lie_exposed",
            Self::PublicEmbarrassment => "public_embarrassment",
            Self::ManipulationExposed => "manipulation_exposed",
        }
    }
}

/// 关系质量默认值（集中配置，0–100）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityDefaults {
    pub trust: u32,
    pub intimacy: u32,
    pub power_gap: u32,
    pub dependence: u32,
    pub conflict: u32,
}

impl Default for QualityDefaults {
    fn default() -> Self {
        Self {
            trust: 20,
            intimacy: 0,
            power_gap: 50,
            dependence: 10,
            conflict: 10,
        }
    }
}

/// 匹配与关系配置：所有权重/阈值/枚举分值表集中于此（可调、可序列化）。
#[derive(Debug, Clone, PartialEq)]
pub struct MatchConfig {
    /// 每个 want_l1 命中得分。
    pub per_want_hit: u32,
    /// want_l1 最多计分命中数。
    pub max_want_hits: u32,
    /// 身体吸引上限。
    pub body_cap: u32,
    /// 每点 kink 权重折算分值。
    pub kink_unit: u32,
    /// 性癖吻合上限。
    pub kink_cap: u32,
    /// 反应四型：身体分“高”阈值（对 physical_total）。
    pub physical_high: u32,
    /// 反应四型：内在分“高”阈值（对当前 inner_score）。
    pub inner_high: u32,
    /// 内在分天花板。
    pub inner_cap: u32,
    /// 内在初印象上限。
    pub inner_initial_cap: u32,
    /// 见面前交集 → 分值表。
    pub pre_meeting_scores: BTreeMap<String, u32>,
    /// 第一眼行为 → 分值表。
    pub first_behavior_scores: BTreeMap<String, u32>,
    /// 身份职业 → 分值表。
    pub identity_fit_scores: BTreeMap<String, u32>,
    /// 内在事件 → 增减分表。
    pub inner_event_deltas: BTreeMap<String, i32>,
    /// 3→4 与 X→4′ 成功后的默认冷却回合数。
    pub stage_4_cooldown: u32,
    /// X→4′ 要求的内在分下限（默认 60）。
    pub return_inner_threshold: u32,
    /// 关系质量默认初值。
    pub quality_defaults: QualityDefaults,
}

impl Default for MatchConfig {
    fn default() -> Self {
        let mut pre_meeting_scores = BTreeMap::new();
        pre_meeting_scores.insert("none".to_string(), 0);
        pre_meeting_scores.insert("heard_of".to_string(), 3);
        pre_meeting_scores.insert("know".to_string(), 5);

        let mut first_behavior_scores = BTreeMap::new();
        first_behavior_scores.insert("neutral".to_string(), 0);
        first_behavior_scores.insert("polite".to_string(), 4);
        first_behavior_scores.insert("confident".to_string(), 5);
        first_behavior_scores.insert("awkward".to_string(), 1);
        first_behavior_scores.insert("snarky".to_string(), 1);
        first_behavior_scores.insert("rude".to_string(), 0);

        let mut identity_fit_scores = BTreeMap::new();
        identity_fit_scores.insert("neutral".to_string(), 0);
        identity_fit_scores.insert("fit".to_string(), 5);
        identity_fit_scores.insert("contrast".to_string(), 3);

        let mut inner_event_deltas = BTreeMap::new();
        inner_event_deltas.insert("shared_experience".to_string(), 6);
        inner_event_deltas.insert("values_aligned".to_string(), 5);
        inner_event_deltas.insert("lie_exposed".to_string(), -10);
        inner_event_deltas.insert("public_embarrassment".to_string(), -8);
        inner_event_deltas.insert("manipulation_exposed".to_string(), -12);

        Self {
            per_want_hit: 15,
            max_want_hits: 4,
            body_cap: 60,
            kink_unit: 5,
            kink_cap: 25,
            physical_high: 45,
            inner_high: 30,
            inner_cap: 85,
            inner_initial_cap: 15,
            pre_meeting_scores,
            first_behavior_scores,
            identity_fit_scores,
            inner_event_deltas,
            stage_4_cooldown: 2,
            return_inner_threshold: 60,
            quality_defaults: QualityDefaults::default(),
        }
    }
}

impl MatchConfig {
    pub fn to_json(&self) -> Json {
        fn u32_map(map: &BTreeMap<String, u32>) -> Json {
            Json::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Json::from(u64::from(*v))))
                    .collect(),
            )
        }
        fn i32_map(map: &BTreeMap<String, i32>) -> Json {
            Json::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), Json::from(i64::from(*v))))
                    .collect(),
            )
        }
        Json::object(vec![
            ("per_want_hit", Json::from(u64::from(self.per_want_hit))),
            ("max_want_hits", Json::from(u64::from(self.max_want_hits))),
            ("body_cap", Json::from(u64::from(self.body_cap))),
            ("kink_unit", Json::from(u64::from(self.kink_unit))),
            ("kink_cap", Json::from(u64::from(self.kink_cap))),
            ("physical_high", Json::from(u64::from(self.physical_high))),
            ("inner_high", Json::from(u64::from(self.inner_high))),
            ("inner_cap", Json::from(u64::from(self.inner_cap))),
            (
                "inner_initial_cap",
                Json::from(u64::from(self.inner_initial_cap)),
            ),
            ("pre_meeting_scores", u32_map(&self.pre_meeting_scores)),
            (
                "first_behavior_scores",
                u32_map(&self.first_behavior_scores),
            ),
            ("identity_fit_scores", u32_map(&self.identity_fit_scores)),
            ("inner_event_deltas", i32_map(&self.inner_event_deltas)),
            (
                "stage_4_cooldown",
                Json::from(u64::from(self.stage_4_cooldown)),
            ),
            (
                "return_inner_threshold",
                Json::from(u64::from(self.return_inner_threshold)),
            ),
            (
                "quality_defaults",
                Json::object(vec![
                    ("trust", Json::from(u64::from(self.quality_defaults.trust))),
                    (
                        "intimacy",
                        Json::from(u64::from(self.quality_defaults.intimacy)),
                    ),
                    (
                        "power_gap",
                        Json::from(u64::from(self.quality_defaults.power_gap)),
                    ),
                    (
                        "dependence",
                        Json::from(u64::from(self.quality_defaults.dependence)),
                    ),
                    (
                        "conflict",
                        Json::from(u64::from(self.quality_defaults.conflict)),
                    ),
                ]),
            ),
        ])
    }

    /// 反序列化；缺省键沿用默认值。
    pub fn from_json(value: &Json) -> Result<Self, CharacterError> {
        let Some(obj) = value.as_object() else {
            return Err(CharacterError::validation("MatchConfig 必须是对象"));
        };
        let mut cfg = Self::default();
        let read_u32 = |key: &str, slot: &mut u32| -> Result<(), CharacterError> {
            if let Some(raw) = obj.get(key) {
                let Some(num) = raw.as_i64() else {
                    return Err(CharacterError::validation(format!(
                        "MatchConfig.{key} 必须是非负整数"
                    )));
                };
                if num < 0 {
                    return Err(CharacterError::validation(format!(
                        "MatchConfig.{key} 必须是非负整数"
                    )));
                }
                *slot = num as u32;
            }
            Ok(())
        };
        read_u32("per_want_hit", &mut cfg.per_want_hit)?;
        read_u32("max_want_hits", &mut cfg.max_want_hits)?;
        read_u32("body_cap", &mut cfg.body_cap)?;
        read_u32("kink_unit", &mut cfg.kink_unit)?;
        read_u32("kink_cap", &mut cfg.kink_cap)?;
        read_u32("physical_high", &mut cfg.physical_high)?;
        read_u32("inner_high", &mut cfg.inner_high)?;
        read_u32("inner_cap", &mut cfg.inner_cap)?;
        read_u32("inner_initial_cap", &mut cfg.inner_initial_cap)?;
        read_u32("stage_4_cooldown", &mut cfg.stage_4_cooldown)?;
        read_u32("return_inner_threshold", &mut cfg.return_inner_threshold)?;
        for (key, target) in [
            ("pre_meeting_scores", &mut cfg.pre_meeting_scores),
            ("first_behavior_scores", &mut cfg.first_behavior_scores),
            ("identity_fit_scores", &mut cfg.identity_fit_scores),
        ] {
            if let Some(raw) = obj.get(key) {
                let Some(map) = raw.as_object() else {
                    return Err(CharacterError::validation(format!(
                        "MatchConfig.{key} 必须是对象"
                    )));
                };
                let mut parsed = BTreeMap::new();
                for (k, v) in map {
                    let Some(num) = v.as_u64() else {
                        return Err(CharacterError::validation(format!(
                            "MatchConfig.{key}.{k} 必须是非负整数"
                        )));
                    };
                    parsed.insert(k.clone(), num as u32);
                }
                *target = parsed;
            }
        }
        if let Some(raw) = obj.get("inner_event_deltas") {
            let Some(map) = raw.as_object() else {
                return Err(CharacterError::validation(
                    "MatchConfig.inner_event_deltas 必须是对象",
                ));
            };
            let mut parsed = BTreeMap::new();
            for (k, v) in map {
                let Some(num) = v.as_i64() else {
                    return Err(CharacterError::validation(format!(
                        "MatchConfig.inner_event_deltas.{k} 必须是整数"
                    )));
                };
                parsed.insert(k.clone(), num as i32);
            }
            cfg.inner_event_deltas = parsed;
        }
        if let Some(raw) = obj.get("quality_defaults") {
            let Some(map) = raw.as_object() else {
                return Err(CharacterError::validation(
                    "MatchConfig.quality_defaults 必须是对象",
                ));
            };
            for (key, slot) in [
                ("trust", &mut cfg.quality_defaults.trust),
                ("intimacy", &mut cfg.quality_defaults.intimacy),
                ("power_gap", &mut cfg.quality_defaults.power_gap),
                ("dependence", &mut cfg.quality_defaults.dependence),
                ("conflict", &mut cfg.quality_defaults.conflict),
            ] {
                if let Some(v) = map.get(key) {
                    let Some(num) = v.as_u64() else {
                        return Err(CharacterError::validation(format!(
                            "MatchConfig.quality_defaults.{key} 必须是非负整数"
                        )));
                    };
                    *slot = num as u32;
                }
            }
        }
        Ok(cfg)
    }
}

/// 基础喜欢档位（0–100）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LikingTier {
    WantsImmediately,
    InterestedReserved,
    NeutralNoInitiative,
    Indifferent,
    SlightlyAverse,
    ExcludedNoInner,
}

impl LikingTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::WantsImmediately => "wants_immediately",
            Self::InterestedReserved => "interested_reserved",
            Self::NeutralNoInitiative => "neutral_no_initiative",
            Self::Indifferent => "indifferent",
            Self::SlightlyAverse => "slightly_averse",
            Self::ExcludedNoInner => "excluded_no_inner",
        }
    }

    /// 展示文案。
    pub fn label(&self) -> &'static str {
        match self {
            Self::WantsImmediately => "一见就想要",
            Self::InterestedReserved => "有兴趣但端着",
            Self::NeutralNoInitiative => "不讨厌不主动",
            Self::Indifferent => "无感",
            Self::SlightlyAverse => "有点反感",
            Self::ExcludedNoInner => "排除命中且无内在加分",
        }
    }

    pub fn from_score(score: u32) -> Self {
        match score {
            85.. => Self::WantsImmediately,
            65..=84 => Self::InterestedReserved,
            45..=64 => Self::NeutralNoInitiative,
            25..=44 => Self::Indifferent,
            10..=24 => Self::SlightlyAverse,
            _ => Self::ExcludedNoInner,
        }
    }
}

/// 反应四型（身体分 × 内在分）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionType {
    Tool,
    Obsessive,
    Ignore,
    SlowBurn,
}

impl ReactionType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Obsessive => "obsessive",
            Self::Ignore => "ignore",
            Self::SlowBurn => "slow_burn",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Tool => "工具型",
            Self::Obsessive => "痴迷型",
            Self::Ignore => "无视型",
            Self::SlowBurn => "慢热型",
        }
    }

    pub fn classify(physical_high: bool, inner_high: bool) -> Self {
        match (physical_high, inner_high) {
            (true, false) => Self::Tool,
            (true, true) => Self::Obsessive,
            (false, false) => Self::Ignore,
            (false, true) => Self::SlowBurn,
        }
    }
}

/// 行为倾向（结构化枚举，不把裸分数直接写成给 LLM 的正文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BehaviorTendency {
    Approach,
    HoldBack,
    Avoid,
    SlowWarm,
    Ignore,
}

impl BehaviorTendency {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Approach => "approach",
            Self::HoldBack => "hold_back",
            Self::Avoid => "avoid",
            Self::SlowWarm => "slow_warm",
            Self::Ignore => "ignore",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Approach => "主动靠近",
            Self::HoldBack => "端着",
            Self::Avoid => "回避",
            Self::SlowWarm => "慢热",
            Self::Ignore => "无视",
        }
    }
}

/// 内在初印象三项拆分（上限见 `MatchConfig::inner_initial_cap`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InnerInitialBreakdown {
    pub pre_meeting: u32,
    pub first_behavior: u32,
    pub identity_fit: u32,
}

/// 单向吸引评分结果（`a → b`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttractionScore {
    /// 身体吸引 0–60（exclude 命中时归零）。
    pub body_attraction: u32,
    /// 性癖吻合 0–25。
    pub kink_fit: u32,
    /// 内在初印象 0–15（一次性输入离散枚举算得）。
    pub inner_initial: u32,
    /// 身体线总分 = body_attraction + kink_fit（0–85）。
    pub physical_total: u32,
    /// 内在线当前分（开局 = inner_initial，天花板 85）。
    pub inner_score: u32,
    /// 基础喜欢值 = physical_total + inner_score（0–100）。
    pub base_liking: u32,
    pub tier: LikingTier,
    pub reaction: ReactionType,
    pub tendency: BehaviorTendency,
    /// 是否命中目标的 exclude。
    pub exclude_hit: bool,
    pub want_hits: Vec<String>,
    pub exclude_hits: Vec<String>,
    /// bonus 命中（独立信号，不进入基础 100 分公式）。
    pub bonus_hits: Vec<String>,
    pub inner_breakdown: InnerInitialBreakdown,
}

impl AttractionScore {
    pub fn to_json(&self) -> Json {
        let strs = |items: &[String]| Json::Array(items.iter().cloned().map(Json::from).collect());
        Json::object(vec![
            (
                "body_attraction",
                Json::from(u64::from(self.body_attraction)),
            ),
            ("kink_fit", Json::from(u64::from(self.kink_fit))),
            ("inner_initial", Json::from(u64::from(self.inner_initial))),
            ("physical_total", Json::from(u64::from(self.physical_total))),
            ("inner_score", Json::from(u64::from(self.inner_score))),
            ("base_liking", Json::from(u64::from(self.base_liking))),
            ("tier", Json::from(self.tier.as_str())),
            ("tier_label", Json::from(self.tier.label())),
            ("reaction", Json::from(self.reaction.as_str())),
            ("reaction_label", Json::from(self.reaction.label())),
            ("tendency", Json::from(self.tendency.as_str())),
            ("tendency_label", Json::from(self.tendency.label())),
            ("exclude_hit", Json::from(self.exclude_hit)),
            ("want_hits", strs(&self.want_hits)),
            ("exclude_hits", strs(&self.exclude_hits)),
            ("bonus_hits", strs(&self.bonus_hits)),
            (
                "inner_breakdown",
                Json::object(vec![
                    (
                        "pre_meeting",
                        Json::from(u64::from(self.inner_breakdown.pre_meeting)),
                    ),
                    (
                        "first_behavior",
                        Json::from(u64::from(self.inner_breakdown.first_behavior)),
                    ),
                    (
                        "identity_fit",
                        Json::from(u64::from(self.inner_breakdown.identity_fit)),
                    ),
                ]),
            ),
        ])
    }

    /// 内在分增减并截断到 [0, inner_cap]，同时刷新总分/档位/反应型/行为倾向。
    pub fn apply_inner_delta(&mut self, delta: i32, cfg: &MatchConfig) -> u32 {
        let cap = i64::from(cfg.inner_cap);
        let next = (i64::from(self.inner_score) + i64::from(delta)).clamp(0, cap);
        self.inner_score = next as u32;
        self.refresh(cfg);
        self.inner_score
    }

    /// 确定性事件表接口（不接入世界 tick）。
    pub fn update_inner(&mut self, event: InnerEvent, cfg: &MatchConfig) -> u32 {
        let delta = cfg
            .inner_event_deltas
            .get(event.as_str())
            .copied()
            .unwrap_or(0);
        self.apply_inner_delta(delta, cfg)
    }

    /// 按当前双线重算总分、档位、反应型与行为倾向。
    pub fn refresh(&mut self, cfg: &MatchConfig) {
        self.physical_total =
            (self.body_attraction + self.kink_fit).min(cfg.body_cap + cfg.kink_cap);
        self.inner_score = self.inner_score.min(cfg.inner_cap);
        self.base_liking = (self.physical_total + self.inner_score).min(100);
        self.tier = LikingTier::from_score(self.base_liking);
        let physical_is_high = self.physical_total >= cfg.physical_high;
        let inner_is_high = self.inner_score >= cfg.inner_high;
        self.reaction = ReactionType::classify(physical_is_high, inner_is_high);
        self.tendency = match self.reaction {
            ReactionType::Tool | ReactionType::Obsessive => BehaviorTendency::Approach,
            ReactionType::SlowBurn => BehaviorTendency::SlowWarm,
            ReactionType::Ignore => {
                if self.base_liking >= 25 {
                    BehaviorTendency::HoldBack
                } else {
                    BehaviorTendency::Avoid
                }
            }
        };
    }
}

/// 双向匹配结果（a 对 b 与 b 对 a，可不对称）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualMatch {
    pub a_to_b: AttractionScore,
    pub b_to_a: AttractionScore,
}

impl DualMatch {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("a_to_b", self.a_to_b.to_json()),
            ("b_to_a", self.b_to_a.to_json()),
        ])
    }
}

/// 计算单向吸引 `source → target`。
/// 缺失 anchor/preferences 时返回可用中性结果（身体/性癖为 0，不报错）。
pub fn score_one(
    source: &EntityCard,
    target: &EntityCard,
    input: InnerInitialInput,
    cfg: &MatchConfig,
) -> AttractionScore {
    let target_l1: &[String] = target
        .anchor()
        .map(|anchor| anchor.l1_tags.as_slice())
        .unwrap_or(&[]);

    let mut want_hits: Vec<String> = Vec::new();
    let mut exclude_hits: Vec<String> = Vec::new();
    let mut bonus_hits: Vec<String> = Vec::new();

    if let Some(prefs) = source.preferences() {
        for tag in target_l1 {
            if prefs.want_l1.iter().any(|want| want == tag) {
                want_hits.push(tag.clone());
            }
            if prefs.exclude.iter().any(|ex| ex == tag) {
                exclude_hits.push(tag.clone());
            }
            if prefs.bonus.iter().any(|bonus| bonus == tag) {
                bonus_hits.push(tag.clone());
            }
        }
    }

    let exclude_hit = !exclude_hits.is_empty();
    let body_attraction = if exclude_hit {
        0
    } else {
        let counted = want_hits.len().min(cfg.max_want_hits as usize) as u32;
        (counted * cfg.per_want_hit).min(cfg.body_cap)
    };

    // 性癖吻合：同名 + 方向兼容；每项取双方 weight 较小值累加，× unit 后封顶。
    let mut kink_sum: u32 = 0;
    if let (Some(src_anchor), Some(tgt_anchor)) = (source.anchor(), target.anchor()) {
        for src_kink in &src_anchor.kinks {
            if src_kink.weight == 0 {
                continue;
            }
            if let Some(tgt_kink) = tgt_anchor
                .kinks
                .iter()
                .find(|k| k.name == src_kink.name && k.weight > 0)
            {
                if src_kink.role.compatible(tgt_kink.role) {
                    kink_sum =
                        kink_sum.saturating_add(u32::from(src_kink.weight.min(tgt_kink.weight)));
                }
            }
        }
    }
    let kink_fit = kink_sum.saturating_mul(cfg.kink_unit).min(cfg.kink_cap);

    // 内在初印象：三项离散枚举查表，合计封顶。
    let pre = cfg
        .pre_meeting_scores
        .get(input.pre_meeting.as_str())
        .copied()
        .unwrap_or(0);
    let first = cfg
        .first_behavior_scores
        .get(input.first_behavior.as_str())
        .copied()
        .unwrap_or(0);
    let ident = cfg
        .identity_fit_scores
        .get(input.identity_fit.as_str())
        .copied()
        .unwrap_or(0);
    let inner_initial = pre
        .saturating_add(first)
        .saturating_add(ident)
        .min(cfg.inner_initial_cap);

    let mut score = AttractionScore {
        body_attraction,
        kink_fit,
        inner_initial,
        physical_total: 0,
        inner_score: inner_initial,
        base_liking: 0,
        tier: LikingTier::Indifferent,
        reaction: ReactionType::Ignore,
        tendency: BehaviorTendency::Ignore,
        exclude_hit,
        want_hits,
        exclude_hits,
        bonus_hits,
        inner_breakdown: InnerInitialBreakdown {
            pre_meeting: pre,
            first_behavior: first,
            identity_fit: ident,
        },
    };
    score.refresh(cfg);
    score
}

/// 双向匹配：分别计算 `a → b` 与 `b → a`（两个方向的初印象输入各自独立，可不对称）。
pub fn match_pair(
    a: &EntityCard,
    b: &EntityCard,
    a_view_of_b: InnerInitialInput,
    b_view_of_a: InnerInitialInput,
    cfg: &MatchConfig,
) -> DualMatch {
    DualMatch {
        a_to_b: score_one(a, b, a_view_of_b, cfg),
        b_to_a: score_one(b, a, b_view_of_a, cfg),
    }
}

/// 便利：两个方向使用同一份初印象输入。
pub fn match_pair_symmetric_input(
    a: &EntityCard,
    b: &EntityCard,
    input: InnerInitialInput,
    cfg: &MatchConfig,
) -> DualMatch {
    match_pair(a, b, input, input, cfg)
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 世界书 NPC 解析、自动注册/清理与 NPC 自治推进（消费 `world_lore::LoreEntry` 文本/结构化字段）。
//!
//! 口径：
//! - 缺字段保持未设定/留白，不编造；抽取结果附来源 `card_id / lore_id / entry_id` 与映射/未映射报告；
//! - 只有带 `npc`/`npc_profile` 结构化标记的世界书条目才会被当作 NPC 注册；普通设定条目不动；
//! - 卸载卡/世界书时按绑定索引清理实体、神经神经元与关系引用，不残留；
//! - NPC 自治只按设定日程 + 时间 + 确定性上下文随机推进；玩家行动不默认改 NPC 生活。
#![forbid(unsafe_code)]

use crate::error::{RuleError, codes};
use crate::science::{self, Calendar};
use std::collections::{BTreeMap, BTreeSet};
use world_character::{EntityCard, RoleType};
use world_core::{Json, WorldState};
use world_lore::LoreEntry;

/// 神经元规格分层（按重要程度）：
/// - `Simple`：1 个神经元，默认普通世界书 NPC；
/// - `Small`：64 个神经元（8 维 × 8）；
/// - `Medium`：128 个神经元（8 维 × 16）；
/// - `Large`：256 个神经元（8 维 × 32），默认角色卡主角色/核心角色；兼容旧 `core` 标记（等价 Large）。
///
/// 玩家 Persona 不占神经元（由用户控制，不由世界模型模拟）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NeuronTier {
    #[default]
    Simple,
    Small,
    Medium,
    Large,
}

/// 兼容旧命名（`Core` 语义现为 `Large`=256）；新代码请用 `NeuronTier`。
pub type NeuronProfile = NeuronTier;

impl NeuronTier {
    pub fn size(self) -> usize {
        match self {
            Self::Simple => 1,
            Self::Small => 64,
            Self::Medium => 128,
            Self::Large => 256,
        }
    }

    pub fn neurons_per_dimension(self) -> usize {
        match self {
            Self::Simple => 0,
            Self::Small => 8,
            Self::Medium => 16,
            Self::Large => 32,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Simple => "simple",
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    /// 解析作者声明/旧标记：`core` 等价 `Large`(256)；`256`→Large、`128`→Medium、`64`→Small、`1`/`simple`→Simple。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "simple" | "1" => Some(Self::Simple),
            "small" | "64" => Some(Self::Small),
            "medium" | "mid" | "128" => Some(Self::Medium),
            "large" | "core" | "256" | "small-core" | "small_core" => Some(Self::Large),
            _ => None,
        }
    }

    pub fn from_size(size: usize) -> Option<Self> {
        match size {
            1 => Some(Self::Simple),
            64 => Some(Self::Small),
            128 => Some(Self::Medium),
            256 => Some(Self::Large),
            _ => None,
        }
    }

    /// 是否启用小核心（>1 个神经元）：Small/Medium/Large 为 true，Simple 为 false。
    pub fn is_core(self) -> bool {
        !matches!(self, Self::Simple)
    }

    pub fn to_json(self) -> Json {
        Json::object(vec![
            ("tier", Json::from(self.as_str())),
            ("size", Json::from_u64(self.size() as u64)),
        ])
    }
}

/// 核心角色小核心的标量读出（5 个标量，千分位 0..=1000）。
///
/// 只作为规则/NPC 自治/关系/系统结算的输入偏置与玩家可见粗粒度情绪标签来源；
/// 不是世界事实，不直接改写状态，不把膜电位/权重/256 维中间量交给 LLM。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CoreReadout {
    pub tick: u64,
    pub fear_milli: i64,
    pub trust_milli: i64,
    pub hostility_milli: i64,
    pub closeness_milli: i64,
    pub alertness_milli: i64,
}

impl CoreReadout {
    pub fn clamped(mut self) -> Self {
        self.fear_milli = self.fear_milli.clamp(0, 1_000);
        self.trust_milli = self.trust_milli.clamp(0, 1_000);
        self.hostility_milli = self.hostility_milli.clamp(0, 1_000);
        self.closeness_milli = self.closeness_milli.clamp(0, 1_000);
        self.alertness_milli = self.alertness_milli.clamp(0, 1_000);
        self
    }

    /// 粗粒度情绪标签（只给玩家视角/LLM 的可见标签，不含原始数值）。
    pub fn labels(&self) -> Vec<String> {
        let mut tags = Vec::new();
        if self.fear_milli >= 350 {
            tags.push(if self.fear_milli >= 650 {
                "恐惧"
            } else {
                "不安"
            });
        }
        if self.trust_milli >= 350 {
            tags.push("信任");
        }
        if self.hostility_milli >= 350 {
            tags.push("敌意");
        }
        if self.closeness_milli >= 350 {
            tags.push("亲近");
        }
        if self.alertness_milli >= 350 {
            tags.push("警觉");
        }
        if tags.is_empty() {
            tags.push("平静");
        }
        tags.into_iter().map(str::to_string).collect()
    }

    /// 单标签摘要（最强读出）。
    pub fn summary_label(&self) -> String {
        let items = [
            (self.fear_milli, "恐惧"),
            (self.trust_milli, "信任"),
            (self.hostility_milli, "敌意"),
            (self.closeness_milli, "亲近"),
            (self.alertness_milli, "警觉"),
        ];
        let (val, label) = items
            .iter()
            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(a.1)))
            .copied()
            .unwrap_or((0, "平静"));
        if val >= 350 {
            label.to_string()
        } else {
            "平静".to_string()
        }
    }

    /// NPC 自治偏置（千分位，-1000..=1000）：警觉/恐惧提高日常风味事件的显著性选择，亲近/信任降低。
    pub fn autonomy_bias_milli(&self) -> i64 {
        (self.alertness_milli + self.fear_milli - self.closeness_milli - self.trust_milli)
            .clamp(-1_000, 1_000)
    }

    /// 关系判定偏置（只读输入偏置，不绕过 M2 状态机的任何硬规则）。
    pub fn relationship_bias_milli(&self) -> i64 {
        ((self.trust_milli + self.closeness_milli - self.fear_milli - self.hostility_milli) / 2)
            .clamp(-1_000, 1_000)
    }

    /// 规则/系统结算偏置（随机权重触发时可调权重上限，±25 个百分点内）。
    pub fn system_bias_milli(&self) -> i64 {
        ((self.trust_milli + self.alertness_milli - self.fear_milli - self.hostility_milli) / 8)
            .clamp(-250, 250)
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("tick", Json::from_u64(self.tick)),
            ("fear_milli", Json::from(self.fear_milli)),
            ("trust_milli", Json::from(self.trust_milli)),
            ("hostility_milli", Json::from(self.hostility_milli)),
            ("closeness_milli", Json::from(self.closeness_milli)),
            ("alertness_milli", Json::from(self.alertness_milli)),
            (
                "labels",
                Json::Array(self.labels().into_iter().map(Json::from).collect()),
            ),
        ])
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        Some(
            Self {
                tick: obj.get("tick").and_then(Json::as_u64).unwrap_or(0),
                fear_milli: obj.get("fear_milli").and_then(Json::as_i64).unwrap_or(0),
                trust_milli: obj.get("trust_milli").and_then(Json::as_i64).unwrap_or(0),
                hostility_milli: obj
                    .get("hostility_milli")
                    .and_then(Json::as_i64)
                    .unwrap_or(0),
                closeness_milli: obj
                    .get("closeness_milli")
                    .and_then(Json::as_i64)
                    .unwrap_or(0),
                alertness_milli: obj
                    .get("alertness_milli")
                    .and_then(Json::as_i64)
                    .unwrap_or(0),
            }
            .clamped(),
        )
    }
}

/// 神经元注册/注销接收方（由 world-sim 的 `NeuronRegistry` 实现，避免本 crate 反向依赖 world-sim）。
pub trait NeuronSink {
    fn has_neuron(&self, entity_id: &str) -> bool;
    fn register_npc_neuron(
        &mut self,
        entity_id: &str,
        name: &str,
        location: Option<&str>,
    ) -> Result<(), RuleError>;
    fn unregister_npc_neuron(&mut self, entity_id: &str) -> bool;
}

/// 一个日程时段（当日分钟 `0..1440`，支持跨午夜 start > end）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcScheduleSlot {
    pub start_minute: u32,
    pub end_minute: u32,
    pub activity: String,
    pub location: String,
}

impl NpcScheduleSlot {
    pub fn contains_minute(&self, minute_of_day: u32) -> bool {
        if self.start_minute <= self.end_minute {
            minute_of_day >= self.start_minute && minute_of_day < self.end_minute
        } else {
            minute_of_day >= self.start_minute || minute_of_day < self.end_minute
        }
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("start_minute", Json::from(u64::from(self.start_minute))),
            ("end_minute", Json::from(u64::from(self.end_minute))),
            ("activity", Json::from(self.activity.clone())),
            ("location", Json::from(self.location.clone())),
        ])
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        let start = obj.get("start_minute")?.as_u64()?;
        let end = obj.get("end_minute")?.as_u64()?;
        if start > 1440 || end > 1440 {
            return None;
        }
        let activity = obj.get("activity")?.as_str()?.trim();
        let location = obj.get("location")?.as_str()?.trim();
        if activity.is_empty() || location.is_empty() {
            return None;
        }
        Some(Self {
            start_minute: start as u32,
            end_minute: end as u32,
            activity: activity.to_string(),
            location: location.to_string(),
        })
    }
}

/// NPC 设定（缺失字段保持 None/空，不编造）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NpcProfile {
    pub npc_id: String,
    pub name: String,
    pub age: Option<u32>,
    pub occupation: Option<String>,
    pub residence: Option<String>,
    pub personality: Option<String>,
    pub relationships: Vec<String>,
    pub secrets: Vec<String>,
    pub goals: Vec<String>,
    pub routine: Vec<String>,
    pub speech_style: Option<String>,
    pub location: Option<String>,
    pub schedule: Vec<NpcScheduleSlot>,
    pub neuron_profile: NeuronTier,
    /// 可选的男性身体/生理静态档案（世界书条目里的 `body_profile` 对象）。
    pub body_profile: Option<Json>,
    pub extra: BTreeMap<String, Json>,
}

/// 来源三元组：`card_id / lore_id / entry_id`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcSource {
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
}

impl NpcSource {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("lore_id", Json::from(self.lore_id.clone())),
            ("entry_id", Json::from(self.entry_id.clone())),
        ])
    }
}

/// 映射/未映射报告。
#[derive(Debug, Clone, PartialEq)]
pub struct NpcMappingReport {
    pub entity_id: String,
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
    pub mapped_fields: Vec<String>,
    pub unmapped_fields: Vec<String>,
    pub missing_fields: Vec<String>,
    pub notes: Vec<String>,
}

impl NpcMappingReport {
    pub fn to_json(&self) -> Json {
        let arr = |items: &[String]| Json::Array(items.iter().cloned().map(Json::from).collect());
        Json::object(vec![
            ("entity_id", Json::from(self.entity_id.clone())),
            ("source", Json::from(self.card_id.clone())),
            ("lore_id", Json::from(self.lore_id.clone())),
            ("entry_id", Json::from(self.entry_id.clone())),
            ("mapped_fields", arr(&self.mapped_fields)),
            ("unmapped_fields", arr(&self.unmapped_fields)),
            ("missing_fields", arr(&self.missing_fields)),
            ("notes", arr(&self.notes)),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedNpc {
    pub entity_id: String,
    pub card: EntityCard,
    pub profile: NpcProfile,
    pub source: NpcSource,
    pub report: NpcMappingReport,
}

fn str_field(obj: &BTreeMap<String, Json>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn string_list(value: Option<&Json>) -> Vec<String> {
    match value {
        Some(Json::Array(items)) => items
            .iter()
            .filter_map(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        Some(Json::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

fn parse_content_lines(content: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        for sep in ['：', ':'] {
            if let Some((k, v)) = line.split_once(sep) {
                let key = k.trim();
                let val = v.trim();
                if !key.is_empty() && !val.is_empty() && key.chars().count() <= 12 {
                    out.entry(key.to_string())
                        .or_insert_with(|| val.to_string());
                }
                break;
            }
        }
    }
    out
}

/// 从单条世界书条目解析 NPC（结构化 `npc` / `npc_profile` 优先，文本行兜底；不补造缺字段）。
pub fn parse_npc_entry(
    card_id: &str,
    lore_id: &str,
    entry: &LoreEntry,
) -> Result<ParsedNpc, RuleError> {
    let structured = entry
        .extra
        .get("npc")
        .or_else(|| entry.extra.get("npc_profile"))
        .and_then(Json::as_object)
        .cloned();
    let lines = parse_content_lines(&entry.content);

    let name = structured
        .as_ref()
        .and_then(|obj| str_field(obj, "name"))
        .or_else(|| lines.get("姓名").cloned())
        .or_else(|| lines.get("名字").cloned())
        .or_else(|| entry.keys.first().cloned())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            RuleError::new(
                codes::NPC_PARSE,
                format!("世界书条目 {} 缺少 NPC 姓名", entry.id),
            )
        })?;

    let mut mapped_fields = Vec::new();
    let mut unmapped_fields = Vec::new();
    let mut missing_fields = Vec::new();
    let mut notes = Vec::new();

    let get_text = |keys: &[&str], label: &str| -> Option<String> {
        if let Some(obj) = &structured {
            for key in keys {
                if let Some(v) = str_field(obj, key) {
                    return Some(v);
                }
            }
        }
        for key in label.split('|') {
            if let Some(v) = lines.get(key) {
                return Some(v.clone());
            }
        }
        None
    };

    let mut profile = NpcProfile {
        npc_id: structured
            .as_ref()
            .and_then(|obj| str_field(obj, "npc_id"))
            .unwrap_or_else(|| format!("npc:{lore_id}:{}", entry.id)),
        name: name.clone(),
        ..NpcProfile::default()
    };
    mapped_fields.push("name".to_string());

    if let Some(obj) = &structured {
        if let Some(age_raw) = obj.get("age") {
            if let Some(age) = age_raw.as_u64().and_then(|a| u32::try_from(a).ok()) {
                if age <= world_character::MAX_AGE {
                    profile.age = Some(age);
                    mapped_fields.push("age".to_string());
                } else {
                    notes.push(format!("age 超出范围，保持未设定：{age}"));
                    missing_fields.push("age".to_string());
                }
            } else if !matches!(age_raw, Json::Null) {
                notes.push("age 非法，保持未设定".to_string());
                missing_fields.push("age".to_string());
            }
        }
    } else if let Some(age_raw) = lines.get("年龄") {
        if let Ok(age) = age_raw.trim().parse::<u32>() {
            if age <= world_character::MAX_AGE {
                profile.age = Some(age);
                mapped_fields.push("age".to_string());
            }
        }
    }

    profile.occupation = get_text(&["occupation", "job"], "职业|身份");
    if profile.occupation.is_some() {
        mapped_fields.push("occupation".to_string());
    } else {
        missing_fields.push("occupation".to_string());
    }
    profile.residence = get_text(&["residence", "home"], "住处|住址");
    if profile.residence.is_some() {
        mapped_fields.push("residence".to_string());
    } else {
        missing_fields.push("residence".to_string());
    }
    profile.personality = get_text(&["personality"], "性格|性格倾向");
    if profile.personality.is_some() {
        mapped_fields.push("personality".to_string());
    } else {
        missing_fields.push("personality".to_string());
    }
    profile.speech_style = get_text(&["speech_style"], "说话方式|口癖");
    if profile.speech_style.is_some() {
        mapped_fields.push("speech_style".to_string());
    } else {
        missing_fields.push("speech_style".to_string());
    }
    profile.location = get_text(&["location"], "位置|当前位置|地点");
    if profile.location.is_some() {
        mapped_fields.push("location".to_string());
    } else {
        missing_fields.push("location".to_string());
    }

    if let Some(obj) = &structured {
        profile.relationships = string_list(obj.get("relationships"));
        if !profile.relationships.is_empty() {
            mapped_fields.push("relationships".to_string());
        }
        profile.secrets = string_list(obj.get("secrets"));
        if !profile.secrets.is_empty() {
            mapped_fields.push("secrets".to_string());
        }
        profile.goals = string_list(obj.get("goals"));
        if !profile.goals.is_empty() {
            mapped_fields.push("goals".to_string());
        }
        profile.routine = string_list(obj.get("routine"));
        if !profile.routine.is_empty() {
            mapped_fields.push("routine".to_string());
        }
        if let Some(raw_schedule) = obj.get("schedule").and_then(Json::as_array) {
            let mut parsed_any = false;
            for item in raw_schedule {
                if let Some(slot) = NpcScheduleSlot::from_json(item) {
                    profile.schedule.push(slot);
                    parsed_any = true;
                } else {
                    notes.push("schedule 中存在非法时段，已跳过".to_string());
                }
            }
            if parsed_any {
                mapped_fields.push("schedule".to_string());
            }
        }
    } else {
        for (key, field) in [
            ("关系", "relationships"),
            ("秘密", "secrets"),
            ("目标", "goals"),
            ("日常习惯", "routine"),
        ] {
            if let Some(v) = lines.get(key) {
                match field {
                    "relationships" => profile.relationships.push(v.clone()),
                    "secrets" => profile.secrets.push(v.clone()),
                    "goals" => profile.goals.push(v.clone()),
                    "routine" => {
                        for part in v.split(['、', '，', ',', '；', ';']) {
                            if !part.trim().is_empty() {
                                profile.routine.push(part.trim().to_string());
                            }
                        }
                    }
                    _ => {}
                }
                mapped_fields.push(field.to_string());
            }
        }
    }

    // 神经元分层：普通世界书 NPC 默认 simple；显式声明 neuron_tier/neuron_profile/tier/size 或 core=true 才升档；
    // 旧 `core` 标记兼容解析为 large（256）。
    if let Some(obj) = &structured {
        let declared = str_field(obj, "neuron_tier")
            .or_else(|| str_field(obj, "neuron_profile"))
            .or_else(|| str_field(obj, "tier"))
            .and_then(|s| NeuronTier::parse(&s))
            .or_else(|| {
                obj.get("neurons")
                    .or_else(|| obj.get("neuron_count"))
                    .and_then(Json::as_u64)
                    .and_then(|n| NeuronTier::from_size(n as usize))
            });
        let core_flag = obj.get("core").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            Json::String(s) => Some(
                s.eq_ignore_ascii_case("core")
                    || s.eq_ignore_ascii_case("true")
                    || NeuronTier::parse(s).is_some(),
            ),
            _ => None,
        });
        if let Some(tier) = declared {
            profile.neuron_profile = tier;
            mapped_fields.push("neuron_profile".to_string());
        } else if core_flag == Some(true) {
            profile.neuron_profile = NeuronTier::Large;
            mapped_fields.push("neuron_profile".to_string());
        } else if core_flag == Some(false) {
            profile.neuron_profile = NeuronTier::Simple;
            mapped_fields.push("neuron_profile".to_string());
        }
    }
    profile.body_profile = structured
        .as_ref()
        .and_then(|obj| obj.get("body_profile"))
        .filter(|v| v.is_object())
        .cloned();
    if profile.body_profile.is_some() {
        mapped_fields.push("body_profile".to_string());
    }
    if let Some(obj) = &structured {
        let known = [
            "body_profile",
            "npc_id",
            "name",
            "age",
            "occupation",
            "job",
            "residence",
            "home",
            "personality",
            "relationships",
            "secrets",
            "goals",
            "routine",
            "speech_style",
            "location",
            "schedule",
            "neuron_profile",
            "neuron_tier",
            "neurons",
            "neuron_count",
            "tier",
            "core",
        ];
        for (k, v) in obj {
            if !known.contains(&k.as_str()) {
                profile.extra.insert(k.clone(), v.clone());
                unmapped_fields.push(k.clone());
            }
        }
    }
    if profile.schedule.is_empty() {
        missing_fields.push("schedule".to_string());
    }
    if profile.age.is_none() {
        missing_fields.push("age".to_string());
    }

    let entity_id = format!("npc:{card_id}:{}", entry.id);
    let source = NpcSource {
        card_id: card_id.to_string(),
        lore_id: lore_id.to_string(),
        entry_id: entry.id.clone(),
    };

    let mut card = EntityCard::new_minimal(RoleType::Npc, &name, profile.age.unwrap_or(18))
        .map_err(|err| {
            RuleError::new(codes::NPC_PARSE, format!("NPC 姓名非法：{}", err.message()))
        })?;
    // 最小构造会把 age 写成 Some(18)；未填年龄必须保持 None（不编造）。
    card.identity.age = profile.age;

    let mut social_obj = card
        .sections
        .get("social")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(occupation) = &profile.occupation {
        social_obj.insert("occupation".to_string(), Json::from(occupation.clone()));
    }
    if let Some(residence) = &profile.residence {
        social_obj.insert("residence".to_string(), Json::from(residence.clone()));
    }
    if !profile.relationships.is_empty() {
        social_obj.insert(
            "relationships".to_string(),
            Json::Array(
                profile
                    .relationships
                    .iter()
                    .cloned()
                    .map(Json::from)
                    .collect(),
            ),
        );
    }
    if !social_obj.is_empty() {
        card.sections
            .insert("social".to_string(), Json::Object(social_obj));
    }
    let mut psych = BTreeMap::new();
    if let Some(body_profile) = &profile.body_profile {
        card.body_profile = Some(body_profile.clone());
    }
    if let Some(personality) = &profile.personality {
        psych.insert("personality".to_string(), Json::from(personality.clone()));
    }
    if !profile.goals.is_empty() {
        psych.insert(
            "goals".to_string(),
            Json::Array(profile.goals.iter().cloned().map(Json::from).collect()),
        );
    }
    if !profile.secrets.is_empty() {
        psych.insert(
            "secrets".to_string(),
            Json::Array(profile.secrets.iter().cloned().map(Json::from).collect()),
        );
    }
    if !psych.is_empty() {
        card.sections
            .insert("psychology".to_string(), Json::Object(psych));
    }
    let mut know = BTreeMap::new();
    if !profile.routine.is_empty() {
        know.insert(
            "routine".to_string(),
            Json::Array(profile.routine.iter().cloned().map(Json::from).collect()),
        );
    }
    if let Some(style) = &profile.speech_style {
        know.insert("speech_style".to_string(), Json::from(style.clone()));
    }
    if !know.is_empty() {
        card.sections
            .insert("knowledge".to_string(), Json::Object(know));
    }
    if let Some(location) = &profile.location {
        card.sections.insert(
            "dynamic_state".to_string(),
            Json::object(vec![("location", Json::from(location.clone()))]),
        );
    }

    let mut binding = BTreeMap::new();
    binding.insert("card_id".to_string(), Json::from(source.card_id.clone()));
    binding.insert("lore_id".to_string(), Json::from(source.lore_id.clone()));
    binding.insert("entry_id".to_string(), Json::from(source.entry_id.clone()));
    binding.insert("npc_id".to_string(), Json::from(profile.npc_id.clone()));
    binding.insert(
        "neuron_profile".to_string(),
        Json::from(profile.neuron_profile.as_str()),
    );
    binding.insert(
        "neuron_tier".to_string(),
        Json::from(profile.neuron_profile.as_str()),
    );
    binding.insert(
        "neuron_size".to_string(),
        Json::from_u64(profile.neuron_profile.size() as u64),
    );
    binding.insert(
        "core".to_string(),
        Json::from(profile.neuron_profile.is_core()),
    );
    binding.insert(
        "schedule".to_string(),
        Json::Array(
            profile
                .schedule
                .iter()
                .map(NpcScheduleSlot::to_json)
                .collect(),
        ),
    );
    card.extra
        .insert("npc_binding".to_string(), Json::Object(binding));
    if !profile.extra.is_empty() {
        card.extra.insert(
            "npc_profile_extra".to_string(),
            Json::Object(profile.extra.clone()),
        );
    }
    card.validate()
        .map_err(|err| RuleError::new(codes::NPC_PARSE, err.message().to_string()))?;

    let report = NpcMappingReport {
        entity_id: entity_id.clone(),
        card_id: card_id.to_string(),
        lore_id: lore_id.to_string(),
        entry_id: entry.id.clone(),
        mapped_fields,
        unmapped_fields,
        missing_fields,
        notes,
    };
    Ok(ParsedNpc {
        entity_id,
        card,
        profile,
        source,
        report,
    })
}

/// 世界书条目是否带 NPC 结构化标记。
pub fn is_npc_entry(entry: &LoreEntry) -> bool {
    entry
        .extra
        .get("npc")
        .or_else(|| entry.extra.get("npc_profile"))
        .is_some_and(Json::is_object)
        || entry
            .extra
            .get("kind")
            .and_then(Json::as_str)
            .is_some_and(|k| k.eq_ignore_ascii_case("npc"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcImportOutcome {
    pub parsed: Vec<ParsedNpc>,
    pub reports: Vec<Json>,
    pub registered_entity_ids: Vec<String>,
    pub skipped_entry_ids: Vec<String>,
}

/// 注册世界书 NPC：插入实体、写绑定索引、注册神经元（幂等；重复导入覆盖同 id 设定并复用神经元）。
pub fn register_lore_npcs(
    card_id: &str,
    lore_id: &str,
    entries: &[LoreEntry],
    state: &mut WorldState,
    sink: &mut impl NeuronSink,
) -> Result<NpcImportOutcome, RuleError> {
    let mut ordered: Vec<&LoreEntry> = entries.iter().collect();
    ordered.sort_by(|a, b| a.id.cmp(&b.id));
    let mut outcome = NpcImportOutcome {
        parsed: Vec::new(),
        reports: Vec::new(),
        registered_entity_ids: Vec::new(),
        skipped_entry_ids: Vec::new(),
    };
    // M7 性能修复（仅内部写法，不改结果）：npc_bindings 原先在循环内逐条整表克隆再写回，
    // 大世界书（10^5 NPC）下是 O(N²)；改为循环外读一次、循环内只 insert、有变更才写回。
    let mut bindings = state
        .variables
        .get("npc_bindings")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    let mut bindings_changed = false;
    for entry in ordered {
        if !is_npc_entry(entry) {
            outcome.skipped_entry_ids.push(entry.id.clone());
            continue;
        }
        let parsed = parse_npc_entry(card_id, lore_id, entry)?;
        let entity_id = parsed.entity_id.clone();
        state
            .entities
            .insert(entity_id.clone(), parsed.card.to_json());
        bindings.insert(
            entity_id.clone(),
            Json::object(vec![
                ("card_id", Json::from(parsed.source.card_id.clone())),
                ("lore_id", Json::from(parsed.source.lore_id.clone())),
                ("entry_id", Json::from(parsed.source.entry_id.clone())),
                ("npc_id", Json::from(parsed.profile.npc_id.clone())),
            ]),
        );
        bindings_changed = true;
        if !sink.has_neuron(&entity_id) {
            sink.register_npc_neuron(
                &entity_id,
                parsed.profile.name.as_str(),
                parsed.profile.location.as_deref(),
            )?;
        }
        outcome.reports.push(parsed.report.to_json());
        outcome.registered_entity_ids.push(entity_id);
        outcome.parsed.push(parsed);
    }
    if bindings_changed {
        state
            .variables
            .insert("npc_bindings".to_string(), Json::Object(bindings));
    }
    Ok(outcome)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NpcCleanupReport {
    pub removed_entity_ids: Vec<String>,
    pub removed_neurons: Vec<String>,
    pub removed_relationships: Vec<String>,
}

impl NpcCleanupReport {
    pub fn is_clean(&self) -> bool {
        self.removed_entity_ids.is_empty()
            && self.removed_neurons.is_empty()
            && self.removed_relationships.is_empty()
    }

    pub fn to_json(&self) -> Json {
        let arr = |items: &[String]| Json::Array(items.iter().cloned().map(Json::from).collect());
        Json::object(vec![
            ("removed_entity_ids", arr(&self.removed_entity_ids)),
            ("removed_neurons", arr(&self.removed_neurons)),
            ("removed_relationships", arr(&self.removed_relationships)),
        ])
    }
}

/// 按卡/世界书卸载 NPC：清理实体、绑定索引、神经元、关系引用与运行时记录，不留残留。
pub fn unregister_lore_npcs(
    card_id: &str,
    lore_id: Option<&str>,
    state: &mut WorldState,
    sink: &mut impl NeuronSink,
) -> Result<NpcCleanupReport, RuleError> {
    let mut targets: BTreeSet<String> = BTreeSet::new();
    let mut bindings = state
        .variables
        .get("npc_bindings")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    let keys: Vec<String> = bindings.keys().cloned().collect();
    for key in keys {
        let item = bindings.get(&key);
        let matches = item.is_some_and(|v| {
            v.get("card_id").and_then(Json::as_str) == Some(card_id)
                && lore_id.is_none_or(|lid| v.get("lore_id").and_then(Json::as_str) == Some(lid))
        });
        if matches {
            targets.insert(key.clone());
            bindings.remove(&key);
        }
    }
    // 兜底：从实体自身 npc_binding 里再扫一遍（防索引缺失）。
    let entity_keys: Vec<String> = state.entities.keys().cloned().collect();
    for key in entity_keys {
        let Some(entity) = state.entities.get(&key) else {
            continue;
        };
        let binding = entity.get("npc_binding");
        let matches = binding.is_some_and(|b| {
            b.get("card_id").and_then(Json::as_str) == Some(card_id)
                && lore_id.is_none_or(|lid| b.get("lore_id").and_then(Json::as_str) == Some(lid))
        });
        if matches {
            targets.insert(key);
        }
    }
    state.variables.insert(
        "npc_bindings".to_string(),
        if bindings.is_empty() {
            Json::object(vec![])
        } else {
            Json::Object(bindings)
        },
    );

    let mut report = NpcCleanupReport::default();
    for entity_id in targets {
        state.entities.remove(&entity_id);
        report.removed_entity_ids.push(entity_id.clone());
        if sink.unregister_npc_neuron(&entity_id) {
            report.removed_neurons.push(entity_id.clone());
        }
        // 清理关系引用
        let rel_keys: Vec<String> = state.relationships.keys().cloned().collect();
        for rel_key in rel_keys {
            let hit = state.relationships.get(&rel_key).is_some_and(|rel| {
                rel.get("from_id").and_then(Json::as_str) == Some(entity_id.as_str())
                    || rel.get("to_id").and_then(Json::as_str) == Some(entity_id.as_str())
            });
            if hit {
                state.relationships.remove(&rel_key);
                report.removed_relationships.push(rel_key);
            }
        }
        // 清理 NPC 运行时记录
        if let Some(runtime_obj) = state
            .variables
            .get("npc_runtime")
            .and_then(Json::as_object)
            .cloned()
        {
            let mut runtime_obj = runtime_obj;
            if runtime_obj.remove(&entity_id).is_some() {
                state
                    .variables
                    .insert("npc_runtime".to_string(), Json::Object(runtime_obj));
            }
        }
    }
    report.removed_entity_ids.sort();
    report.removed_neurons.sort();
    report.removed_relationships.sort();
    Ok(report)
}

/// NPC 自治上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcAutonomyContext {
    pub seed: String,
    pub world_id: String,
    pub tick: u64,
    pub clock_minutes: u64,
    pub player_location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcAutonomyOptions {
    /// 随机日常事件间隔（世界分钟）；0 表示关闭随机风味事件。
    pub event_interval_minutes: u64,
    /// 每 tick 活跃 NPC 上限（0 视为不限制；默认 64）。其余 NPC 留作背景 LOD。
    pub max_active_npcs: usize,
}

impl Default for NpcAutonomyOptions {
    fn default() -> Self {
        Self {
            event_interval_minutes: 60,
            max_active_npcs: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcAction {
    pub entity_id: String,
    pub kind: String,
    pub activity: String,
    pub location: String,
    pub summary: String,
    pub visibility: String,
}

impl NpcAction {
    pub fn to_event_json(&self, ctx: &NpcAutonomyContext, rev: u64, id_seed: &str) -> Json {
        let event_id = format!(
            "evt-npc-{}",
            &world_core::sha256_hex(
                format!(
                    "{}|{}|{}|{}",
                    id_seed, self.entity_id, self.kind, ctx.clock_minutes
                )
                .as_bytes()
            )[..16]
        );
        let mut obj = BTreeMap::new();
        obj.insert("event_id".to_string(), Json::from(event_id));
        obj.insert("world_id".to_string(), Json::from(ctx.world_id.clone()));
        obj.insert("rev".to_string(), Json::from(rev));
        obj.insert("kind".to_string(), Json::from(self.kind.clone()));
        obj.insert("at_minutes".to_string(), Json::from(ctx.clock_minutes));
        obj.insert("tick".to_string(), Json::from(ctx.tick));
        obj.insert("location".to_string(), Json::from(self.location.clone()));
        obj.insert(
            "participants".to_string(),
            Json::Array(vec![Json::from(self.entity_id.clone())]),
        );
        obj.insert("activity".to_string(), Json::from(self.activity.clone()));
        obj.insert("summary".to_string(), Json::from(self.summary.clone()));
        obj.insert(
            "visibility".to_string(),
            Json::from(self.visibility.clone()),
        );
        obj.insert(
            "witnesses".to_string(),
            if self.visibility == "public" {
                Json::Array(vec![Json::from("player")])
            } else {
                Json::Array(vec![])
            },
        );
        obj.insert(
            "channel".to_string(),
            Json::from(if self.visibility == "public" {
                "witness"
            } else {
                "world"
            }),
        );
        obj.insert("source".to_string(), Json::from("world-rules.npc.autonomy"));
        Json::Object(obj)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NpcAutonomyOutcome {
    pub actions: Vec<NpcAction>,
    pub events: Vec<Json>,
    pub updated_entity_ids: Vec<String>,
}

fn entity_binding_schedule(entity: &Json) -> Option<Vec<NpcScheduleSlot>> {
    let binding = entity.get("npc_binding")?;
    let arr = binding.get("schedule")?.as_array()?;
    let slots: Vec<NpcScheduleSlot> = arr.iter().filter_map(NpcScheduleSlot::from_json).collect();
    if slots.is_empty() { None } else { Some(slots) }
}

fn entity_routine(entity: &Json) -> Vec<String> {
    entity
        .get("knowledge")
        .and_then(|k| k.get("routine"))
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn entity_location(entity: &Json) -> Option<String> {
    entity
        .get("dynamic_state")
        .and_then(|d| d.get("location"))
        .and_then(Json::as_str)
        .map(str::to_string)
}

fn set_entity_location(state: &mut WorldState, entity_id: &str, location: &str) {
    let Some(entity) = state.entities.get(entity_id).cloned() else {
        return;
    };
    let Some(mut obj) = entity.as_object().cloned() else {
        return;
    };
    let mut dynamic = obj
        .get("dynamic_state")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    dynamic.insert("location".to_string(), Json::from(location.to_string()));
    obj.insert("dynamic_state".to_string(), Json::Object(dynamic));
    state
        .entities
        .insert(entity_id.to_string(), Json::Object(obj));
}

/// NPC 自治推进：按日程 + 时间 + 确定性随机推进 NPC 位置/活动并写事件（玩家未知事件标记 hidden）。
pub fn advance_npc_autonomy(
    state: &mut WorldState,
    ctx: &NpcAutonomyContext,
    options: &NpcAutonomyOptions,
) -> Result<NpcAutonomyOutcome, RuleError> {
    let empty = BTreeMap::new();
    advance_npc_autonomy_with_readouts(state, ctx, options, &empty)
}

/// 带核心角色 readout 偏置的 NPC 自治：readout 只改变日常风味事件的确定性权重（偏置），
/// 不改日程格位/位置硬规则，不把数值写进世界事实；无对应 readout 时与原实现逐位一致。
pub fn advance_npc_autonomy_with_readouts(
    state: &mut WorldState,
    ctx: &NpcAutonomyContext,
    options: &NpcAutonomyOptions,
    readouts: &BTreeMap<String, CoreReadout>,
) -> Result<NpcAutonomyOutcome, RuleError> {
    let calendar = Calendar::default();
    let minute_of_day = calendar.minute_of_day(ctx.clock_minutes) as u32;
    let mut outcome = NpcAutonomyOutcome::default();
    let mut npc_ids: Vec<String> = state
        .entities
        .iter()
        .filter(|(_, e)| e.get("role_type").and_then(Json::as_str) == Some("npc"))
        .map(|(id, _)| id.clone())
        .collect();
    // M7-PERF-05：活跃 NPC 上限——先保证玩家同地点与有核心 readout 的 NPC 入选，
    // 其余按实体 id 确定性补齐；未入选 NPC 保持背景 LOD，不推进日程也不改状态。
    let limit = options.max_active_npcs;
    if limit > 0 && npc_ids.len() > limit {
        npc_ids.sort_by(|a, b| {
            let score = |id: &String| {
                let entity = state.entities.get(id);
                let here = ctx.player_location.is_some()
                    && entity.and_then(entity_location).as_deref()
                        == ctx.player_location.as_deref();
                let core = readouts.contains_key(id);
                i64::from(here) * 4 + i64::from(core) * 2
            };
            score(b).cmp(&score(a)).then_with(|| a.cmp(b))
        });
        npc_ids.truncate(limit);
    }
    if npc_ids.is_empty() {
        return Ok(outcome);
    }
    let mut runtimes = state
        .variables
        .get("npc_runtime")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    let mut events: Vec<Json> = Vec::new();

    for entity_id in npc_ids {
        let Some(entity) = state.entities.get(&entity_id) else {
            continue;
        };
        let Some(schedule) = entity_binding_schedule(entity) else {
            continue;
        };
        let old_location = entity_location(entity);
        let mut runtime = runtimes
            .get(&entity_id)
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        let old_slot = runtime
            .get("slot_index")
            .and_then(Json::as_u64)
            .map(|v| v as usize);
        let old_activity = runtime
            .get("activity")
            .and_then(Json::as_str)
            .map(str::to_string);

        let active = schedule
            .iter()
            .enumerate()
            .find(|(_, slot)| slot.contains_minute(minute_of_day));
        let mut changed = false;
        if let Some((idx, slot)) = active {
            let slot_changed =
                old_slot != Some(idx) || old_activity.as_deref() != Some(&slot.activity);
            if slot_changed {
                set_entity_location(state, &entity_id, &slot.location);
                runtime.insert("slot_index".to_string(), Json::from(idx as u64));
                runtime.insert("activity".to_string(), Json::from(slot.activity.clone()));
                runtime.insert("location".to_string(), Json::from(slot.location.clone()));
                runtime.insert("last_change_tick".to_string(), Json::from(ctx.tick));
                changed = true;
                let visible = ctx.player_location.as_deref() == Some(slot.location.as_str())
                    || ctx.player_location.as_deref()
                        == Some(old_location.as_deref().unwrap_or(""));
                let action = NpcAction {
                    entity_id: entity_id.clone(),
                    kind: "npc_schedule_change".to_string(),
                    activity: slot.activity.clone(),
                    location: slot.location.clone(),
                    summary: format!(
                        "{} 在 {} {}",
                        entity_display_name(&state.entities[&entity_id]),
                        slot.location,
                        slot.activity
                    ),
                    visibility: if visible { "public" } else { "hidden" }.to_string(),
                };
                let id_seed = format!("{}:{}:{}:schedule", ctx.world_id, ctx.tick, entity_id);
                events.push(action.to_event_json(ctx, state.rev, &id_seed));
                outcome.actions.push(action);
            }
        }
        // 周期性日常风味事件（仅当设定里有 routine 列表；不编造）
        if options.event_interval_minutes > 0
            && ctx.clock_minutes % options.event_interval_minutes == 0
        {
            let last_event = runtime
                .get("last_event_tick")
                .and_then(Json::as_u64)
                .unwrap_or(u64::MAX);
            if last_event != ctx.tick {
                if let Some(entity) = state.entities.get(&entity_id) {
                    let routine = entity_routine(entity);
                    if !routine.is_empty() {
                        let tick_s = ctx.tick.to_string();
                        let mut rng = science::context_rng(
                            &ctx.seed,
                            "npc-autonomy",
                            &[&ctx.world_id, &entity_id, &tick_s],
                        );
                        let mut weights = vec![1u32; routine.len()];
                        if let Some(readout) = readouts.get(&entity_id) {
                            let bias = readout.autonomy_bias_milli();
                            let base = (ctx.tick as usize)
                                .wrapping_add(bias.unsigned_abs() as usize)
                                % routine.len();
                            let boost = (bias.unsigned_abs() as u32 / 100).clamp(1, 7);
                            if bias >= 0 {
                                weights[base] = weights[base].saturating_add(boost * 2);
                            } else {
                                weights[base] = 1;
                                weights[(base + 1) % routine.len()] =
                                    weights[(base + 1) % routine.len()].saturating_add(boost);
                            }
                        }
                        let idx = science::weighted_pick(&mut rng, &weights).unwrap_or(0);
                        let act = routine[idx].clone();
                        let location = runtime
                            .get("location")
                            .and_then(Json::as_str)
                            .map(str::to_string)
                            .or_else(|| old_location.clone())
                            .unwrap_or_else(|| "unknown".to_string());
                        let visible = ctx.player_location.as_deref() == Some(location.as_str());
                        let action = NpcAction {
                            entity_id: entity_id.clone(),
                            kind: "npc_routine_event".to_string(),
                            activity: act.clone(),
                            location: location.clone(),
                            summary: format!(
                                "{}: {}",
                                entity_display_name(&state.entities[&entity_id]),
                                act
                            ),
                            visibility: if visible { "public" } else { "hidden" }.to_string(),
                        };
                        let id_seed =
                            format!("{}:{}:{}:routine", ctx.world_id, ctx.tick, entity_id);
                        events.push(action.to_event_json(ctx, state.rev, &id_seed));
                        outcome.actions.push(action);
                        runtime.insert("last_event_tick".to_string(), Json::from(ctx.tick));
                        changed = true;
                    }
                }
            }
        }
        if changed {
            runtimes.insert(entity_id.clone(), Json::Object(runtime));
            outcome.updated_entity_ids.push(entity_id);
        }
    }
    state
        .variables
        .insert("npc_runtime".to_string(), Json::Object(runtimes));
    state.events.extend(events.iter().cloned());
    outcome.events = events;
    Ok(outcome)
}

fn entity_display_name(entity: &Json) -> String {
    entity
        .get("identity")
        .and_then(|id| id.get("name"))
        .and_then(Json::as_str)
        .unwrap_or("某人")
        .to_string()
}

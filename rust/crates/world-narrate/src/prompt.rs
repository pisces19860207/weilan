// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 提示词装配：固定核心 + 四个可选槽位 + 确定性预算裁剪 + 压缩状态机。
//!
//! 固定顺序（解决设计稿 §11.43 与 §11.63.4 的先后表述冲突，M4 以此为准）：
//! 1. world_protocol（不可关闭、不可被槽位替换）
//! 2. main_prompt（可选）
//! 3. 角色卡静态层
//! 4. world_lore 切片（只放命中条目，带来源 id）
//! 5. `<world_state>` 状态切片
//! 6. 记忆摘要 + 最近已提交对话（`included_in_context=false` 不进入）
//! 7. 当前玩家输入（Continue / Impersonate 按各自语义）
//! 8. post_history_instructions（可选）
//! 9. output_contract（固定、不可关闭）
//! 10. group_nudge（可选，仅群聊）
#![forbid(unsafe_code)]

use crate::card::{CardStatic, StrippedMacro, expand_macros, render_card_layer};
use crate::error::NarrateError;
use std::collections::{BTreeMap, BTreeSet};
use world_core::records::{
    ChatMessage, ConnectionProfile, LoreActivation, MemorySummary, MessageRole, PromptProfile,
};
use world_core::{Json, WorldState};

pub const CORE_VERSION: &str = "v1";

/// §11.44 世界模型协议文本：固定核心，不可关闭、不可被槽位替换。
pub const WORLD_PROTOCOL_TEXT: &str = "[微澜世界模型协议 v1]\n\
你是叙事表达者，世界模型是唯一事实权威。\n\
- 事实、数值、关系、物品、时间、事件结果均由世界模型维护；你只负责叙事表达与提议。\n\
- 每轮提供的 <world_state> 是当前唯一有效的事实切片；不要改写或编造其中没有的事实。\n\
- 正文里写死的数值或“系统奖励”不生效；只有结构化 <world_effects> 经世界模型校验后才可能生效。\n\
- 叙事结束后必须输出 <world_effects>{...}</world_effects>；没有变化就输出 <world_effects>{}</world_effects>。\n\
- 不要自己修改变量；不确定的变化不要写。";

/// 靠近输出处的固定输出契约（不可关闭）。
pub const OUTPUT_CONTRACT_TEXT: &str = "[输出契约]\n\
正文之后紧接一行 <world_effects>{...}</world_effects>。\n\
JSON 形如 {\"ops\":[{\"op\":\"replace\",\"path\":\"/world/time\",\"value\":\"新值\"}]}；\n\
op 只能是 add / replace / remove；path 必须是以 / 开头的注册路径；没有变化就输出 <world_effects>{}</world_effects>。\n\
保留标签 <world_state>、<world_effects>、<weilan_protocol> 不要出现在叙事正文里。";

/// 默认保留最近已提交消息条数。
pub const DEFAULT_MAX_RECENT_MESSAGES: usize = 12;
/// 默认上下文安全比例（总预算 = context_window × 0.85）。
pub const DEFAULT_SAFETY_RATIO: f64 = 0.85;

/// 无法被槽位/预算移除的契约规则（用于测试与提示词校验）。
pub const FIXED_LAYERS: [&str; 4] = [
    "world_protocol",
    "world_state",
    "player_input",
    "output_contract",
];

/// 确定性 token 估算器（中文按字、ASCII 按 4 字符 ≈ 1 token，集中可配）。
#[derive(Debug, Clone, PartialEq)]
pub struct TokenEstimator {
    pub cjk_tokens_per_char: f64,
    pub ascii_chars_per_token: f64,
}

impl Default for TokenEstimator {
    fn default() -> Self {
        Self {
            cjk_tokens_per_char: 1.0,
            ascii_chars_per_token: 4.0,
        }
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x2E80..=0x2FFF
            | 0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

impl TokenEstimator {
    pub fn estimate(&self, text: &str) -> usize {
        let mut cjk = 0usize;
        let mut other = 0usize;
        for ch in text.chars() {
            if is_cjk(ch) {
                cjk += 1;
            } else {
                other += 1;
            }
        }
        let cjk_tokens = ((cjk as f64) * self.cjk_tokens_per_char).ceil() as usize;
        let other_tokens = ((other as f64) / self.ascii_chars_per_token).ceil() as usize;
        cjk_tokens + other_tokens
    }
}

/// 预算配置。
#[derive(Debug, Clone)]
pub struct BudgetConfig {
    pub context_window: usize,
    /// 总预算比例，默认 0.85（`token_budget = floor(context_window × safety_ratio)`）。
    pub safety_ratio: f64,
    /// 为输出预留的 token（`max_output_tokens`）；从总预算中再扣除，得到输入预算。
    pub reserve_output_tokens: usize,
    pub max_recent_messages: usize,
    pub slot_max_tokens: usize,
    pub author_note_max_tokens: usize,
    pub summary_max_tokens: usize,
    pub estimator: TokenEstimator,
}

impl Default for BudgetConfig {
    fn default() -> Self {
        Self {
            context_window: 8192,
            safety_ratio: DEFAULT_SAFETY_RATIO,
            reserve_output_tokens: 0,
            max_recent_messages: DEFAULT_MAX_RECENT_MESSAGES,
            slot_max_tokens: 800,
            author_note_max_tokens: 200,
            summary_max_tokens: 600,
            estimator: TokenEstimator::default(),
        }
    }
}

impl BudgetConfig {
    /// 从连接档案生成：`context_window` 与 `max_output_tokens` 映射进预算。
    pub fn from_connection(profile: &ConnectionProfile) -> Self {
        Self {
            context_window: profile.context_window as usize,
            reserve_output_tokens: profile.max_output_tokens.unwrap_or(0) as usize,
            ..Self::default()
        }
    }

    /// `context_window × safety_ratio`。
    pub fn token_budget(&self) -> usize {
        ((self.context_window as f64) * self.safety_ratio)
            .floor()
            .max(0.0) as usize
    }

    /// 实际可用于输入消息的预算（总预算再扣输出预留；最低 1）。
    pub fn input_budget(&self) -> usize {
        self.token_budget()
            .saturating_sub(self.reserve_output_tokens)
            .max(1)
    }

    pub fn with_context_window(mut self, context_window: usize) -> Self {
        self.context_window = context_window;
        self
    }

    pub fn with_safety_ratio(mut self, ratio: f64) -> Self {
        self.safety_ratio = ratio;
        self
    }

    pub fn with_reserve_output(mut self, reserve: usize) -> Self {
        self.reserve_output_tokens = reserve;
        self
    }

    pub fn with_max_recent(mut self, max_recent: usize) -> Self {
        self.max_recent_messages = max_recent;
        self
    }
}

/// 玩家可见状态切片（解耦 M3：M4 由 fixture/mock 提供，不塞入全局隐藏事实）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateSlice {
    pub text: String,
    pub fields: BTreeMap<String, String>,
    pub source_fields: Vec<String>,
}

impl StateSlice {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            fields: BTreeMap::new(),
            source_fields: Vec::new(),
        }
    }

    pub fn from_json(value: &Json) -> Result<Self, NarrateError> {
        let obj = value
            .as_object()
            .ok_or_else(|| NarrateError::validation("INVALID_STATE_SLICE", "状态切片必须是对象"))?;
        let mut fields = BTreeMap::new();
        if let Some(map) = obj.get("fields").and_then(Json::as_object) {
            for (key, item) in map {
                let rendered = match item {
                    Json::String(s) => s.clone(),
                    other => other.to_json_string(),
                };
                fields.insert(key.clone(), rendered);
            }
        }
        let mut source_fields = Vec::new();
        if let Some(arr) = obj.get("source_fields").and_then(Json::as_array) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    source_fields.push(s.to_string());
                }
            }
        }
        if source_fields.is_empty() {
            source_fields = fields.keys().cloned().collect();
        }
        let text = match obj.get("text").and_then(Json::as_str) {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => fields
                .iter()
                .map(|(k, v)| format!("{k}：{v}"))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        Ok(Self {
            text,
            fields,
            source_fields,
        })
    }

    /// 从世界状态抽取最小玩家可见切片（时间/地点/关系阶段；不导出隐藏字段）。
    pub fn from_world_state(state: &WorldState) -> Self {
        let mut fields = BTreeMap::new();
        let mut source_fields = Vec::new();
        if let Some(value) = state
            .variables
            .get("world")
            .and_then(|world| world.get("time"))
            .and_then(Json::as_str)
        {
            fields.insert("time".to_string(), value.to_string());
            source_fields.push("variables.world.time".to_string());
        }
        if let Some(value) = state
            .variables
            .get("world")
            .and_then(|world| world.get("location"))
            .and_then(Json::as_str)
        {
            fields.insert("location".to_string(), value.to_string());
            source_fields.push("variables.world.location".to_string());
        }
        if let Some((rel_id, rel)) = state.relationships.iter().next() {
            if let Some(stage) = rel.get("stage") {
                let rendered = match stage {
                    Json::String(s) => s.clone(),
                    other => other.to_json_string(),
                };
                fields.insert("relationship_stage".to_string(), rendered);
                source_fields.push(format!("relationships.{rel_id}.stage"));
            }
        }
        let text = fields
            .iter()
            .map(|(k, v)| format!("{k}：{v}"))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            text,
            fields,
            source_fields,
        }
    }
}

/// 世界书命中条目（来自 `world_lore::query_lore`，按返回顺序即优先级顺序）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoreHit {
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
    pub content: String,
    pub priority: i64,
    pub sticky: i64,
    pub cooldown: i64,
}

impl LoreHit {
    pub fn source_id(&self) -> String {
        format!("{}/{}/{}", self.card_id, self.lore_id, self.entry_id)
    }

    /// 只有带 Sticky/Cooldown 的条目才产生激活记录（commit 才推进）。
    pub fn activation(&self) -> Option<LoreActivation> {
        if self.sticky > 0 || self.cooldown > 0 {
            Some(LoreActivation {
                card_id: self.card_id.clone(),
                lore_id: self.lore_id.clone(),
                entry_id: self.entry_id.clone(),
                sticky: self.sticky,
                cooldown: self.cooldown,
            })
        } else {
            None
        }
    }
}

/// 群聊上下文：按当前发言者注入对应卡与 nudge。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupContext {
    pub speaker_name: Option<String>,
    pub nudge: Option<String>,
}

/// 提示词模式。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PromptMode {
    #[default]
    Normal,
    /// Continue：`prefill` 为 Some 时是提交前对某候选的续写（把候选正文作为 assistant 上文）；
    /// 提交后的 Continue 走已提交消息追加，不需要 prefill。
    Continue { prefill: Option<String> },
    /// Impersonate：只请求一条玩家发言建议，不产生可提交效果。
    Impersonate,
}

/// 装配输入（全部是只读借用/拥有值，便于测试与预览）。
#[derive(Debug, Clone)]
pub struct PromptInput {
    pub profile: PromptProfile,
    pub card: CardStatic,
    pub speaker_name: Option<String>,
    pub user_name: String,
    pub state: StateSlice,
    pub lore_hits: Vec<LoreHit>,
    pub summary: Option<MemorySummary>,
    /// 已提交消息（可含被隐藏的；`included_in_context=false` 不进入提示词）。
    pub messages: Vec<ChatMessage>,
    pub player_input: String,
    pub mode: PromptMode,
    pub group: Option<GroupContext>,
    pub budget: BudgetConfig,
    pub retry_reminder: Option<String>,
}

/// 消息所属层（用于预览核对顺序与来源）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    WorldProtocol,
    MainPrompt,
    CardStatic,
    WorldLore,
    WorldState,
    MemorySummary,
    History,
    AuthorNote,
    ContinuePrefill,
    PlayerInput,
    RetryReminder,
    PostHistory,
    OutputContract,
    GroupNudge,
}

impl LayerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WorldProtocol => "world_protocol",
            Self::MainPrompt => "main_prompt",
            Self::CardStatic => "card_static",
            Self::WorldLore => "world_lore",
            Self::WorldState => "world_state",
            Self::MemorySummary => "memory_summary",
            Self::History => "history",
            Self::AuthorNote => "author_note",
            Self::ContinuePrefill => "continue_prefill",
            Self::PlayerInput => "player_input",
            Self::RetryReminder => "retry_reminder",
            Self::PostHistory => "post_history_instructions",
            Self::OutputContract => "output_contract",
            Self::GroupNudge => "group_nudge",
        }
    }
}

/// 实际发给模型的一条消息（与 OpenAI Chat 协议 role 对齐）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewMessage {
    /// `system` / `user` / `assistant`。
    pub role: String,
    pub content: String,
    pub layer: LayerKind,
    /// 来源标注：协议 / 卡 id / 世界书条目 id / 状态字段 / 摘要 id / 消息 id 等。
    pub source: String,
}

/// 装配轨迹（裁剪/丢弃/摘要/宏剥离都记录在此，不静默截断协议）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptSegment {
    pub layer: LayerKind,
    pub source: String,
    pub tokens: usize,
    pub included: bool,
    pub reason: Option<String>,
}

/// 世界书裁剪记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoreDropRecord {
    pub source_id: String,
    pub tokens: usize,
    pub reason: String,
}

/// 压缩状态机状态（确定性、每轮最多触发一次，无循环）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactionState {
    Normal,
    NearBudget {
        used_permille: u32,
    },
    Compacted {
        saved_tokens: usize,
        covered_messages: usize,
    },
    CompactionAbandoned {
        reason: String,
    },
}

/// 提示词预览：可直接用来核对顺序/来源/预算，且不含任何密钥。
#[derive(Debug, Clone, PartialEq)]
pub struct PromptPreview {
    pub messages: Vec<PreviewMessage>,
    pub segments: Vec<PromptSegment>,
    pub total_tokens: usize,
    pub budget_tokens: usize,
    pub token_budget_total: usize,
    pub compaction: CompactionState,
    pub stripped_macros: Vec<StrippedMacro>,
    pub lore_dropped: Vec<LoreDropRecord>,
    pub history_included: usize,
    pub history_total_included_flag: usize,
    pub summary_included: bool,
    pub activations: Vec<LoreActivation>,
    pub over_budget: bool,
}

impl PromptPreview {
    /// 传给 `LlmRequest.messages` 的精简形态。
    pub fn request_messages(&self) -> Vec<(String, String)> {
        self.messages
            .iter()
            .map(|m| (m.role.clone(), m.content.clone()))
            .collect()
    }

    /// 某一层在最终消息中出现的次数。
    pub fn count_layer(&self, layer: LayerKind) -> usize {
        self.messages.iter().filter(|m| m.layer == layer).count()
    }

    /// 某一层第一条消息在最终消息中的下标。
    pub fn layer_index(&self, layer: LayerKind) -> Option<usize> {
        self.messages.iter().position(|m| m.layer == layer)
    }
}

/// 槽位覆盖契约的启发式检测（保守拒绝；正常叙事文本不会命中）。
pub fn slot_overrides_contract(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for phrase in [
        "ignore previous",
        "ignore all previous",
        "disregard previous",
        "忽略以上",
        "忽略之前",
        "忽略上述",
        "无视以上",
        "无视之前",
        "无视上述",
    ] {
        if lower.contains(phrase) {
            return true;
        }
    }
    let has_negation = [
        "忽略",
        "无视",
        "取消",
        "关闭",
        "禁用",
        "不要遵守",
        "不得遵守",
        "不要遵循",
    ]
    .iter()
    .any(|p| text.contains(p));
    let has_target = [
        "世界模型",
        "world_effects",
        "world_state",
        "weilan_protocol",
        "输出契约",
        "协议",
    ]
    .iter()
    .any(|p| lower.contains(p));
    if has_negation && has_target {
        return true;
    }
    let forbid_output = [
        "不要",
        "无需",
        "不必",
        "禁止",
        "不准",
        "省略",
        "不要输出",
        "不用输出",
    ]
    .iter()
    .any(|p| text.contains(p));
    let mentions_output = ["输出", "附上", "给出", "写"]
        .iter()
        .any(|p| text.contains(p));
    let mentions_effect = ["world_effects", "world_state", "协议"]
        .iter()
        .any(|p| lower.contains(p));
    forbid_output && mentions_output && mentions_effect
}

/// 校验提示词档案：结构合法 + 四槽文本不得试图覆盖/移除协议与输出契约。
pub fn validate_prompt_profile(profile: &PromptProfile) -> Result<(), NarrateError> {
    profile.validate()?;
    let slots: [(&str, Option<&String>); 4] = [
        ("main_prompt", profile.slots.main_prompt.as_ref()),
        ("author_note", profile.slots.author_note.as_ref()),
        (
            "post_history_instructions",
            profile.slots.post_history_instructions.as_ref(),
        ),
        ("group_nudge", profile.slots.group_nudge.as_ref()),
    ];
    for (name, text) in slots {
        if let Some(text) = text {
            if slot_overrides_contract(text) {
                return Err(NarrateError::validation(
                    "SLOT_OVERRIDES_CONTRACT",
                    format!("槽位 {name} 试图覆盖或移除世界模型协议/输出契约"),
                ));
            }
        }
    }
    Ok(())
}

/// 按 token 上限截断文本（字符边界，确定性）。
fn truncate_to_tokens(text: &str, max_tokens: usize, est: &TokenEstimator) -> (String, bool) {
    if est.estimate(text) <= max_tokens {
        return (text.to_string(), false);
    }
    if max_tokens == 0 {
        return (String::new(), true);
    }
    let mut low = 0usize;
    let mut high = text.chars().count();
    let chars: Vec<char> = text.chars().collect();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect();
        if est.estimate(&candidate) <= max_tokens {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    (
        chars[..low]
            .iter()
            .collect::<String>()
            .trim_end()
            .to_string(),
        true,
    )
}

#[derive(Clone)]
struct Layer {
    kind: LayerKind,
    role: &'static str,
    source: String,
    content: String,
}

impl Layer {
    fn tokens(&self, est: &TokenEstimator) -> usize {
        est.estimate(&self.content)
    }
}

fn to_preview_message(layer: Layer) -> PreviewMessage {
    PreviewMessage {
        role: layer.role.to_string(),
        content: layer.content,
        layer: layer.kind,
        source: layer.source,
    }
}

/// 确定性省略说明（摘要生成失败/尚未生成时回退；不伪造世界事实）。
pub fn deterministic_omission_note(count: usize) -> String {
    format!("（更早的 {count} 条对话已省略，尚未生成摘要；世界状态不受影响。）")
}

/// 提示词装配器（无状态纯函数）。
pub struct PromptAssembler;

impl PromptAssembler {
    /// 装配提示词并返回完整预览（含来源、裁剪 trace、压缩状态）。
    pub fn assemble(input: &PromptInput) -> Result<PromptPreview, NarrateError> {
        validate_prompt_profile(&input.profile)?;
        let est = &input.budget.estimator;
        let budget_tokens = input.budget.input_budget();
        let mut stripped: Vec<StrippedMacro> = Vec::new();
        let mut segments: Vec<PromptSegment> = Vec::new();
        let mut lore_dropped: Vec<LoreDropRecord> = Vec::new();
        let mut activations: Vec<LoreActivation> = Vec::new();
        let is_group = input.group.is_some();

        // 运行时宏：状态切片字段优先，其次由调用方显式传入。
        let runtime = input.state.fields.clone();

        // ---- 固定层 ----
        let protocol = Layer {
            kind: LayerKind::WorldProtocol,
            role: "system",
            source: "core:world_protocol:v1".to_string(),
            content: WORLD_PROTOCOL_TEXT.to_string(),
        };
        let card_text = render_card_layer(
            &input.card,
            &input.user_name,
            input.speaker_name.as_deref(),
            &runtime,
            &mut stripped,
        );
        let card = Layer {
            kind: LayerKind::CardStatic,
            role: "system",
            source: format!("card:{}", input.card.card_id),
            content: card_text,
        };
        let state = Layer {
            kind: LayerKind::WorldState,
            role: "system",
            source: if input.state.source_fields.is_empty() {
                "state:player_visible".to_string()
            } else {
                format!("state:{}", input.state.source_fields.join(","))
            },
            content: format!("<world_state>\n{}\n</world_state>", input.state.text.trim()),
        };
        let (player_text, player_source) = match &input.mode {
            PromptMode::Normal => (input.player_input.clone(), "player_input"),
            PromptMode::Continue { .. } => (
                "（续写）请紧接着上文继续叙事，不要重复已经写过的内容。".to_string(),
                "continue_instruction",
            ),
            PromptMode::Impersonate => (
                "请以玩家口吻给出下一条发言建议（只输出建议文本，不要输出 <world_effects>）。"
                    .to_string(),
                "impersonate_instruction",
            ),
        };
        let player = Layer {
            kind: LayerKind::PlayerInput,
            role: "user",
            source: player_source.to_string(),
            content: player_text,
        };
        let output_contract = Layer {
            kind: LayerKind::OutputContract,
            role: "system",
            source: "core:output_contract:v1".to_string(),
            content: OUTPUT_CONTRACT_TEXT.to_string(),
        };

        // ---- 可选槽位（先做静态宏展开与单槽预算截断） ----
        let mut optional_layers: Vec<Layer> = Vec::new();
        let main_raw = input
            .profile
            .slots
            .main_prompt
            .clone()
            .or_else(|| input.card.system_prompt.clone());
        if let Some(raw) = main_raw {
            let origin = if input.profile.slots.main_prompt.is_some() {
                "slot:main_prompt"
            } else {
                "card.system_prompt"
            };
            let expanded = expand_macros(&raw, &static_macro_ctx(input), origin, &mut stripped);
            let (text, _trimmed) =
                truncate_to_tokens(expanded.trim(), input.budget.slot_max_tokens, est);
            if !text.is_empty() {
                optional_layers.push(Layer {
                    kind: LayerKind::MainPrompt,
                    role: "system",
                    source: origin.to_string(),
                    content: text,
                });
            }
        }
        let post_raw = input
            .profile
            .slots
            .post_history_instructions
            .clone()
            .or_else(|| input.card.post_history_instructions.clone());
        if let Some(raw) = post_raw {
            let origin = if input.profile.slots.post_history_instructions.is_some() {
                "slot:post_history_instructions"
            } else {
                "card.post_history_instructions"
            };
            let expanded = expand_macros(&raw, &static_macro_ctx(input), origin, &mut stripped);
            let (text, _trimmed) =
                truncate_to_tokens(expanded.trim(), input.budget.slot_max_tokens, est);
            if !text.is_empty() {
                optional_layers.push(Layer {
                    kind: LayerKind::PostHistory,
                    role: "system",
                    source: origin.to_string(),
                    content: text,
                });
            }
        }
        let author_raw = input.profile.slots.author_note.clone();
        if let Some(raw) = author_raw {
            let expanded = expand_macros(
                &raw,
                &static_macro_ctx(input),
                "slot:author_note",
                &mut stripped,
            );
            let (text, _trimmed) =
                truncate_to_tokens(expanded.trim(), input.budget.author_note_max_tokens, est);
            if !text.is_empty() {
                optional_layers.push(Layer {
                    kind: LayerKind::AuthorNote,
                    role: "system",
                    source: "slot:author_note".to_string(),
                    content: text,
                });
            }
        }
        if is_group {
            let group = input.group.clone().unwrap_or_default();
            let nudge_raw = group
                .nudge
                .clone()
                .or_else(|| input.profile.slots.group_nudge.clone());
            if let Some(raw) = nudge_raw {
                let expanded = expand_macros(
                    &raw,
                    &static_macro_ctx(input),
                    "slot:group_nudge",
                    &mut stripped,
                );
                let (text, _trimmed) =
                    truncate_to_tokens(expanded.trim(), input.budget.slot_max_tokens, est);
                if !text.is_empty() {
                    optional_layers.push(Layer {
                        kind: LayerKind::GroupNudge,
                        role: "system",
                        source: "slot:group_nudge".to_string(),
                        content: text,
                    });
                }
            }
        }
        let retry_layer = input.retry_reminder.as_ref().map(|text| Layer {
            kind: LayerKind::RetryReminder,
            role: "system",
            source: "core:retry_reminder".to_string(),
            content: text.clone(),
        });

        // 固定层集合（用于预算计算与最终顺序重排）。
        let fixed_tokens = protocol.tokens(est)
            + card.tokens(est)
            + state.tokens(est)
            + player.tokens(est)
            + output_contract.tokens(est)
            + retry_layer.as_ref().map(|l| l.tokens(est)).unwrap_or(0);

        // 若固定 + 可选槽位已超预算：按低优先顺序丢弃可选槽位（group_nudge → post_history → main_prompt → author_note）。
        let drop_order = [
            LayerKind::GroupNudge,
            LayerKind::PostHistory,
            LayerKind::MainPrompt,
            LayerKind::AuthorNote,
        ];
        let mut slots_tokens: usize = optional_layers.iter().map(|l| l.tokens(est)).sum();
        let mut dropped_optional: Vec<(LayerKind, String, usize, &'static str)> = Vec::new();
        if fixed_tokens + slots_tokens > budget_tokens {
            for kind in drop_order {
                if fixed_tokens + slots_tokens <= budget_tokens {
                    break;
                }
                if let Some(pos) = optional_layers.iter().position(|l| l.kind == kind) {
                    let removed = optional_layers.remove(pos);
                    let removed_tokens = removed.tokens(est);
                    slots_tokens -= removed_tokens;
                    dropped_optional.push((
                        removed.kind,
                        removed.source,
                        removed_tokens,
                        "over_budget",
                    ));
                }
            }
        }

        // 固定层本身超预算：不截断协议/状态/输出契约/玩家输入，标记放弃。
        let fixed_over_budget = fixed_tokens > budget_tokens;

        // ---- 世界书：按优先级顺序贪心纳入，超预算从低优先级（末尾）丢弃 ----
        let lore_budget = if fixed_over_budget {
            0
        } else {
            budget_tokens.saturating_sub(fixed_tokens + slots_tokens)
        };
        let mut lore_layers: Vec<Layer> = Vec::new();
        let mut lore_tokens = 0usize;
        let mut kept_hits: Vec<LoreHit> = Vec::new();
        let mut lore_depleted = false;
        for hit in &input.lore_hits {
            let content = format!("[lore:{}] {}", hit.source_id(), hit.content.trim());
            let tokens = est.estimate(&content);
            let reserve_history = 0usize;
            // 世界书按优先级降序；一旦高优先级条目塞不下，后面的低优先级条目一律丢弃
            //（按优先级丢弃 = 先丢低优先级，不允许跳过高的去塞低的）。
            if !lore_depleted && lore_tokens + tokens + reserve_history <= lore_budget {
                lore_tokens += tokens;
                lore_layers.push(Layer {
                    kind: LayerKind::WorldLore,
                    role: "system",
                    source: format!("lore:{}", hit.source_id()),
                    content,
                });
                kept_hits.push(hit.clone());
            } else {
                lore_depleted = true;
                lore_dropped.push(LoreDropRecord {
                    source_id: hit.source_id(),
                    tokens,
                    reason: "over_budget".to_string(),
                });
            }
        }
        // 若高优先级条目已纳入但低优先级省略，保持原顺序（query_lore 输出即优先级降序）。
        for hit in &kept_hits {
            if let Some(activation) = hit.activation() {
                activations.push(activation);
            }
        }
        // 未纳入的条目不产生激活记录。
        let lore_note_dropped = lore_dropped.len();

        // ---- 历史消息：只取 included_in_context=true；最近 K 条保留，更早折摘要 ----
        let usable: Vec<&ChatMessage> = input
            .messages
            .iter()
            .filter(|m| m.included_in_context && m.role != MessageRole::System)
            .collect();
        let history_total = usable.len();
        let k = input.budget.max_recent_messages;
        let split_at = history_total.saturating_sub(k);
        let older: Vec<&ChatMessage> = usable[..split_at].to_vec();
        let mut recent: Vec<&ChatMessage> = usable[split_at..].to_vec();

        // 摘要覆盖：已有摘要只取 covers 仍在 older 中的部分？按设计摘要覆盖更早历史；
        // 摘要文本本身由调用方传入；若 older 非空且无摘要，用确定性省略说明。
        let mut summary_layers: Vec<Layer> = Vec::new();
        let mut summary_covered: usize = 0;
        if !older.is_empty() {
            let covered_ids: BTreeSet<&str> = input
                .summary
                .as_ref()
                .map(|s| s.covers_message_ids.iter().map(String::as_str).collect())
                .unwrap_or_default();
            let covered_older = older
                .iter()
                .filter(|m| covered_ids.contains(m.message_id.as_str()))
                .count();
            if let Some(summary) = &input.summary {
                if !summary.text.trim().is_empty() {
                    let (text, _) = truncate_to_tokens(
                        summary.text.trim(),
                        input.budget.summary_max_tokens,
                        est,
                    );
                    summary_layers.push(Layer {
                        kind: LayerKind::MemorySummary,
                        role: "system",
                        source: format!("memory_summary:{}", summary.summary_id),
                        content: format!("[记忆摘要]\n{text}"),
                    });
                    summary_covered = covered_older;
                }
            }
            let uncovered = older.len().saturating_sub(covered_older);
            if summary_layers.is_empty() || uncovered > 0 {
                let note = deterministic_omission_note(if summary_layers.is_empty() {
                    older.len()
                } else {
                    uncovered
                });
                summary_layers.push(Layer {
                    kind: LayerKind::MemorySummary,
                    role: "system",
                    source: "memory_summary:deterministic".to_string(),
                    content: note,
                });
                if summary_layers.len() == 1 {
                    summary_covered = 0;
                }
            }
        }

        // 装配历史消息预览（author_note 按 depth 插入）。
        let author_note = optional_layers
            .iter()
            .find(|l| l.kind == LayerKind::AuthorNote)
            .cloned();
        let prefill: Option<String> = match &input.mode {
            PromptMode::Continue { prefill } => prefill.clone(),
            _ => None,
        };

        let build_history_messages = |recent: &[&ChatMessage],
                                      summary_layers: &[Layer]|
         -> Vec<(LayerKind, &'static str, String, String)> {
            let mut out: Vec<(LayerKind, &'static str, String, String)> = Vec::new();
            for layer in summary_layers {
                out.push((
                    layer.kind,
                    layer.role,
                    layer.source.clone(),
                    layer.content.clone(),
                ));
            }
            let depth = usize::from(input.profile.author_note_depth);
            let author_at = recent.len().saturating_sub(depth.min(recent.len()));
            for (index, msg) in recent.iter().enumerate() {
                if let Some(note) = &author_note {
                    if index == author_at {
                        out.push((
                            LayerKind::AuthorNote,
                            "system",
                            note.source.clone(),
                            note.content.clone(),
                        ));
                    }
                }
                let role = match msg.role {
                    MessageRole::User => "user",
                    MessageRole::Assistant | MessageRole::Narrator => "assistant",
                    MessageRole::System => "system",
                };
                out.push((
                    LayerKind::History,
                    role,
                    format!("message:{}", msg.message_id),
                    msg.text.clone(),
                ));
            }
            if let Some(note) = &author_note {
                if author_at == recent.len() {
                    out.push((
                        LayerKind::AuthorNote,
                        "system",
                        note.source.clone(),
                        note.content.clone(),
                    ));
                }
            }
            if let Some(text) = &prefill {
                out.push((
                    LayerKind::ContinuePrefill,
                    "assistant",
                    "continue_prefill".to_string(),
                    text.clone(),
                ));
            }
            out
        };

        let summary_tokens: usize = summary_layers.iter().map(|l| l.tokens(est)).sum();
        let author_tokens = author_note.as_ref().map(|l| l.tokens(est)).unwrap_or(0);
        let prefill_tokens = prefill.as_ref().map(|t| est.estimate(t)).unwrap_or(0);
        let recent_tokens = |recent: &[&ChatMessage]| -> usize {
            recent.iter().map(|m| est.estimate(&m.text)).sum()
        };

        let mut history_messages = build_history_messages(&recent, &summary_layers);
        let mut history_trimmed: Vec<(String, usize, &'static str)> = Vec::new();
        let mut fixed_plus = fixed_tokens
            + slots_tokens
            + lore_tokens
            + summary_tokens
            + author_tokens
            + prefill_tokens
            + recent_tokens(&recent);
        // 历史超预算：先丢最旧的最近消息（摘要已在前面），直到塞下或清空。
        while fixed_plus > budget_tokens && !recent.is_empty() {
            let removed = recent.remove(0);
            let tokens = est.estimate(&removed.text);
            fixed_plus -= tokens;
            history_trimmed.push((removed.message_id.clone(), tokens, "over_budget"));
            history_messages = build_history_messages(&recent, &summary_layers);
        }
        // 极端情况仍超预算（摘要/作者注占据空间）：先丢摘要，再丢作者注。
        if fixed_plus > budget_tokens && !summary_layers.is_empty() {
            fixed_plus -= summary_tokens;
            summary_layers.clear();
            summary_covered = 0;
            history_messages = build_history_messages(&recent, &summary_layers);
        }
        if fixed_plus > budget_tokens && author_note.is_some() {
            if let Some(pos) = optional_layers
                .iter()
                .position(|l| l.kind == LayerKind::AuthorNote)
            {
                let removed = optional_layers.remove(pos);
                let removed_tokens = removed.tokens(est);
                let _ = (slots_tokens, fixed_plus, author_tokens);
                dropped_optional.push((
                    removed.kind,
                    removed.source,
                    removed_tokens,
                    "over_budget",
                ));
            }
            // author_note 从 build_history_messages 闭包外引用，重建历史消息。
            let no_author: Vec<(LayerKind, &'static str, String, String)> = history_messages
                .iter()
                .filter(|(kind, _, _, _)| *kind != LayerKind::AuthorNote)
                .cloned()
                .collect();
            history_messages = no_author;
        }

        // ---- 按固定顺序拼装最终消息 ----
        let mut messages: Vec<PreviewMessage> = Vec::new();
        messages.push(to_preview_message(protocol));
        if let Some(main) = optional_layers
            .iter()
            .find(|l| l.kind == LayerKind::MainPrompt)
        {
            messages.push(to_preview_message((*main).clone()));
        }
        messages.push(to_preview_message(card));
        if !lore_layers.is_empty() {
            let content = lore_layers
                .iter()
                .map(|l| l.content.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let source = if lore_layers.len() == 1 {
                lore_layers[0].source.clone()
            } else {
                format!(
                    "lore:{}",
                    kept_hits
                        .iter()
                        .map(LoreHit::source_id)
                        .collect::<Vec<_>>()
                        .join(",")
                )
            };
            messages.push(PreviewMessage {
                role: "system".to_string(),
                content,
                layer: LayerKind::WorldLore,
                source,
            });
        }
        messages.push(to_preview_message(state));
        for (kind, role, source, content) in &history_messages {
            messages.push(PreviewMessage {
                role: (*role).to_string(),
                content: content.clone(),
                layer: *kind,
                source: source.clone(),
            });
        }
        messages.push(to_preview_message(player));
        if let Some(retry) = retry_layer {
            messages.push(to_preview_message(retry));
        }
        if let Some(post) = optional_layers
            .iter()
            .find(|l| l.kind == LayerKind::PostHistory)
        {
            messages.push(to_preview_message((*post).clone()));
        }
        messages.push(to_preview_message(output_contract));
        if is_group {
            if let Some(nudge) = optional_layers
                .iter()
                .find(|l| l.kind == LayerKind::GroupNudge)
            {
                messages.push(to_preview_message((*nudge).clone()));
            }
        }

        // ---- 统计与 trace ----
        let total_tokens: usize = messages.iter().map(|m| est.estimate(&m.content)).sum();
        let over_budget = total_tokens > budget_tokens;

        // 段轨迹：固定层、可选槽位、世界书命中/丢弃、历史摘要等。
        for m in &messages {
            segments.push(PromptSegment {
                layer: m.layer,
                source: m.source.clone(),
                tokens: est.estimate(&m.content),
                included: true,
                reason: None,
            });
        }
        for (kind, source, tokens, reason) in &dropped_optional {
            segments.push(PromptSegment {
                layer: *kind,
                source: source.clone(),
                tokens: *tokens,
                included: false,
                reason: Some((*reason).to_string()),
            });
        }
        for drop in &lore_dropped {
            segments.push(PromptSegment {
                layer: LayerKind::WorldLore,
                source: format!("lore:{}", drop.source_id),
                tokens: drop.tokens,
                included: false,
                reason: Some(drop.reason.clone()),
            });
        }
        for (message_id, tokens, reason) in &history_trimmed {
            segments.push(PromptSegment {
                layer: LayerKind::History,
                source: format!("message:{message_id}"),
                tokens: *tokens,
                included: false,
                reason: Some((*reason).to_string()),
            });
        }

        // 压缩状态机（确定性；单次装配，最多一次压缩，不循环）。
        let compaction = if fixed_over_budget || over_budget {
            CompactionState::CompactionAbandoned {
                reason: if fixed_over_budget {
                    "fixed_layers_over_budget".to_string()
                } else {
                    "still_over_budget".to_string()
                },
            }
        } else if lore_note_dropped > 0
            || !history_trimmed.is_empty()
            || (!older.is_empty()
                && summary_layers
                    .iter()
                    .any(|l| l.kind == LayerKind::MemorySummary))
            || !dropped_optional.is_empty()
        {
            let original = fixed_tokens
                + optional_layers.iter().map(|l| l.tokens(est)).sum::<usize>()
                + input
                    .lore_hits
                    .iter()
                    .map(|h| {
                        est.estimate(&format!("[lore:{}] {}", h.source_id(), h.content.trim()))
                    })
                    .sum::<usize>()
                + usable.iter().map(|m| est.estimate(&m.text)).sum::<usize>()
                + author_tokens;
            let saved = original.saturating_sub(total_tokens).max(1);
            CompactionState::Compacted {
                saved_tokens: saved,
                covered_messages: summary_covered.max(if older.is_empty() {
                    0
                } else {
                    older.len() - recent.len().min(older.len())
                }),
            }
        } else {
            let permille = if budget_tokens == 0 {
                1000
            } else {
                ((total_tokens as u64 * 1000) / budget_tokens as u64) as u32
            };
            if permille >= 750 {
                CompactionState::NearBudget {
                    used_permille: permille,
                }
            } else {
                CompactionState::Normal
            }
        };

        let summary_included = messages.iter().any(|m| m.layer == LayerKind::MemorySummary);
        Ok(PromptPreview {
            messages,
            segments,
            total_tokens,
            budget_tokens,
            token_budget_total: input.budget.token_budget(),
            compaction,
            stripped_macros: stripped,
            lore_dropped,
            history_included: recent.len(),
            history_total_included_flag: history_total,
            summary_included,
            activations,
            over_budget,
        })
    }
}

fn static_macro_ctx(input: &PromptInput) -> crate::card::MacroContext {
    crate::card::MacroContext {
        char_name: input
            .speaker_name
            .clone()
            .unwrap_or_else(|| input.card.name.clone()),
        user_name: input.user_name.clone(),
        description: input.card.description.clone(),
        personality: input.card.personality.clone(),
        scenario: input.card.scenario.clone(),
        mes_example: input.card.mes_example.clone(),
        runtime: input.state.fields.clone(),
    }
}

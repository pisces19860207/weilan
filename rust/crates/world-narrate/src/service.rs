// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 候选草稿服务：begin_turn / generate_variant（Swipe/Continue/Impersonate）/ 编辑与隐藏。
//!
//! 世界模型是唯一事实权威：草稿、候选与 `<world_effects>` 只是提议，绝不改世界状态；
//! 只有 `world_patch::commit_turn` 在单事务里提交选中候选一次。
#![forbid(unsafe_code)]

use crate::card::CardStatic;
use crate::compress::SummaryCompactor;
use crate::effects::{parse_model_output, retry_reminder, strip_to_text};
use crate::error::{LlmError, NarrateError};
use crate::formatter::{DisplayFormatter, IdentityFormatter};
use crate::llm::{LlmBackend, LlmOptions, LlmRequest};
use crate::prompt::{
    BudgetConfig, GroupContext, LoreHit, PromptAssembler, PromptInput, PromptMode, PromptPreview,
    StateSlice,
};
use crate::transport::CancelFlag;
use std::sync::Arc;
use world_core::records::{
    ChatMessage, ConnectionProfile, DraftStatus, MessageRole, ParseStatus, PromptProfile,
    ReplyVariant, TurnDraft,
};
use world_core::{Json, now_iso8601};
use world_lore::{LoreQuery, LoreSource, parse_lorebook, query_lore};
use world_store::SaveStore;

/// 一次回合生成所需的只读上下文（由调用方/测试夹具提供）。
#[derive(Clone)]
pub struct TurnContext {
    pub session_id: String,
    pub epoch: u64,
    pub user_name: String,
    pub card: CardStatic,
    pub prompt_profile: PromptProfile,
    pub connection: ConnectionProfile,
    pub state_slice: Option<StateSlice>,
    pub lore_sources: Vec<LoreSource>,
    pub lore_budget_chars: usize,
    pub lore_scan_messages: usize,
    pub state_terms: Vec<String>,
    pub budget: BudgetConfig,
    pub retry_bad_effects: bool,
    pub stream: bool,
    pub group: Option<GroupContext>,
    pub formatter: Arc<dyn DisplayFormatter>,
}

impl TurnContext {
    pub fn new(
        session_id: impl Into<String>,
        epoch: u64,
        card: CardStatic,
        prompt_profile: PromptProfile,
        connection: ConnectionProfile,
    ) -> Self {
        let budget = BudgetConfig::from_connection(&connection);
        Self {
            session_id: session_id.into(),
            epoch,
            user_name: "玩家".to_string(),
            card,
            prompt_profile,
            connection,
            state_slice: None,
            lore_sources: Vec::new(),
            lore_budget_chars: 1200,
            lore_scan_messages: 6,
            state_terms: Vec::new(),
            budget,
            retry_bad_effects: true,
            stream: false,
            group: None,
            formatter: Arc::new(IdentityFormatter),
        }
    }

    pub fn with_user_name(mut self, user_name: impl Into<String>) -> Self {
        self.user_name = user_name.into();
        self
    }

    pub fn with_state_slice(mut self, slice: StateSlice) -> Self {
        self.state_slice = Some(slice);
        self
    }

    pub fn with_lore_sources(mut self, sources: Vec<LoreSource>) -> Self {
        self.lore_sources = sources;
        self
    }

    pub fn with_lore_budget_chars(mut self, chars: usize) -> Self {
        self.lore_budget_chars = chars.clamp(64, 8000);
        self
    }

    pub fn with_lore_scan_messages(mut self, messages: usize) -> Self {
        self.lore_scan_messages = messages.clamp(1, 20);
        self
    }

    pub fn with_state_terms(mut self, terms: Vec<String>) -> Self {
        self.state_terms = terms;
        self
    }

    pub fn with_budget(mut self, budget: BudgetConfig) -> Self {
        self.budget = budget;
        self
    }

    pub fn with_retry_bad_effects(mut self, retry: bool) -> Self {
        self.retry_bad_effects = retry;
        self
    }

    pub fn with_stream(mut self, stream: bool) -> Self {
        self.stream = stream;
        self
    }

    pub fn with_group(mut self, group: GroupContext) -> Self {
        self.group = Some(group);
        self
    }

    pub fn with_formatter(mut self, formatter: Arc<dyn DisplayFormatter>) -> Self {
        self.formatter = formatter;
        self
    }

    /// 从夹具 JSON 构造上下文（`spec/fixtures/narrate/prompt-fixture.json` 同构）。
    pub fn from_fixture_json(value: &Json) -> Result<Self, NarrateError> {
        let session_id = value
            .get("session_id")
            .and_then(Json::as_str)
            .unwrap_or("sess-fixture")
            .to_string();
        let epoch = value.get("epoch").and_then(Json::as_u64).unwrap_or(1);
        let card_json = value
            .get("card")
            .ok_or_else(|| NarrateError::validation("INVALID_FIXTURE", "缺少 card"))?;
        let card = CardStatic::from_json(card_json)?;
        let profile_json = value
            .get("prompt_profile")
            .ok_or_else(|| NarrateError::validation("INVALID_FIXTURE", "缺少 prompt_profile"))?;
        let prompt_profile = PromptProfile::from_json(profile_json)?;
        let conn_json = value.get("connection_profile").ok_or_else(|| {
            NarrateError::validation("INVALID_FIXTURE", "缺少 connection_profile")
        })?;
        let connection = ConnectionProfile::from_json(conn_json)?;
        let mut ctx = Self::new(session_id, epoch, card, prompt_profile, connection);
        if let Some(name) = value.get("user_name").and_then(Json::as_str) {
            ctx.user_name = name.to_string();
        }
        if let Some(slice_json) = value.get("state_slice") {
            ctx.state_slice = Some(StateSlice::from_json(slice_json)?);
        }
        if let Some(lore_json) = value.get("lorebook") {
            let book = parse_lorebook(lore_json).map_err(|errors| {
                NarrateError::validation(
                    "INVALID_FIXTURE",
                    format!("世界书非法：{}", errors.join("；")),
                )
            })?;
            let card_id = ctx.card.card_id.clone();
            ctx.lore_sources.push(LoreSource { card_id, book });
        }
        if let Some(budget_json) = value.get("budget") {
            if let Some(window) = budget_json.get("context_window").and_then(Json::as_u64) {
                ctx.budget.context_window = window as usize;
            }
            if let Some(ratio) = budget_json.get("safety_ratio").and_then(Json::as_f64) {
                ctx.budget.safety_ratio = ratio;
            }
            if let Some(reserve) = budget_json
                .get("reserve_output_tokens")
                .and_then(Json::as_u64)
            {
                ctx.budget.reserve_output_tokens = reserve as usize;
            }
            if let Some(recent) = budget_json
                .get("max_recent_messages")
                .and_then(Json::as_u64)
            {
                ctx.budget.max_recent_messages = recent as usize;
            }
            if let Some(slot) = budget_json.get("slot_max_tokens").and_then(Json::as_u64) {
                ctx.budget.slot_max_tokens = slot as usize;
            }
        }
        Ok(ctx)
    }
}

/// fixture 消息解析辅助。
pub fn parse_fixture_messages(value: &Json) -> Result<Vec<ChatMessage>, NarrateError> {
    let mut out = Vec::new();
    if let Some(items) = value.as_array() {
        for item in items {
            out.push(ChatMessage::from_json(item)?);
        }
    }
    Ok(out)
}

fn validate_epoch(save: &mut SaveStore, epoch: u64) -> Result<(), NarrateError> {
    let effective = save.init_or_get_epoch(epoch)?;
    if effective != epoch {
        return Err(NarrateError::EpochMismatch {
            expected: effective,
            actual: epoch,
        });
    }
    Ok(())
}

fn require_state(save: &SaveStore) -> Result<world_store::SaveStateRecord, NarrateError> {
    save.load_state()?
        .ok_or_else(|| NarrateError::NotFound("尚无世界状态".to_string()))
}

/// 开始一个玩家回合：冻结 `base_rev`、创建草稿；世界状态 rev 不变。
pub fn begin_turn(
    save: &mut SaveStore,
    session_id: &str,
    epoch: u64,
    player_input: &str,
    continues_message_id: Option<&str>,
) -> Result<TurnDraft, NarrateError> {
    if session_id.is_empty() {
        return Err(NarrateError::validation(
            "INVALID_SESSION",
            "session_id 不能为空",
        ));
    }
    if player_input.trim().is_empty() && continues_message_id.is_none() {
        return Err(NarrateError::validation(
            "EMPTY_PLAYER_INPUT",
            "玩家输入不能为空（Continue 需指定 continues_message_id）",
        ));
    }
    validate_epoch(save, epoch)?;
    if save.busy_draft()?.is_some() {
        return Err(NarrateError::Busy("会话正在生成候选".to_string()));
    }
    if let Some(active) = save.active_draft(session_id)? {
        return Err(NarrateError::Busy(format!(
            "已有未提交草稿 {}",
            active.draft_id
        )));
    }
    if let Some(message_id) = continues_message_id {
        let message = save
            .get_message(message_id)?
            .ok_or_else(|| NarrateError::NotFound(format!("续写目标消息不存在：{message_id}")))?;
        if message.session_id != session_id
            || !matches!(message.role, MessageRole::Assistant | MessageRole::Narrator)
        {
            return Err(NarrateError::validation(
                "INVALID_CONTINUE_TARGET",
                "续写目标必须是本会话的 assistant 消息",
            ));
        }
    }
    let state = require_state(save)?;
    let base_rev = state.rev;
    let now = now_iso8601();
    let tx = save.begin()?;
    let seq = tx.next_counter("draft_seq")?;
    let draft = TurnDraft {
        draft_id: format!("draft-{seq:06}"),
        session_id: session_id.to_string(),
        epoch,
        base_rev,
        player_input: player_input.to_string(),
        continues_message_id: continues_message_id.map(str::to_string),
        selected_variant_id: None,
        status: DraftStatus::Draft,
        variants: Vec::new(),
        created_at: now.clone(),
        updated_at: now,
    };
    tx.insert_draft(&draft)?;
    tx.commit()?;
    Ok(draft)
}

/// 提交后 Continue：空输入 + 指向已提交消息的新草稿。
pub fn begin_continue(
    save: &mut SaveStore,
    session_id: &str,
    epoch: u64,
    message_id: &str,
) -> Result<TurnDraft, NarrateError> {
    begin_turn(save, session_id, epoch, "", Some(message_id))
}

struct GenerationOutput {
    variant: ReplyVariant,
    preview: PromptPreview,
}

enum DraftMode<'a> {
    Normal,
    /// 提交前 Continue：prefill 为同草稿中某候选的正文。
    PreCommitContinue {
        parent: &'a ReplyVariant,
    },
}

struct BusyGuard<'a> {
    save: &'a mut SaveStore,
    armed: bool,
}

impl<'a> BusyGuard<'a> {
    fn arm(save: &'a mut SaveStore, draft_id: &str) -> Result<Self, NarrateError> {
        save.set_busy_draft(Some(draft_id))?;
        Ok(Self { save, armed: true })
    }

    fn save_mut(&mut self) -> &mut SaveStore {
        self.save
    }

    fn disarm(mut self) -> Result<(), NarrateError> {
        if self.armed {
            self.save.set_busy_draft(None)?;
            self.armed = false;
        }
        Ok(())
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.save.set_busy_draft(None);
        }
    }
}

fn channel_for_display(ctx: &TurnContext, raw: &str) -> String {
    ctx.formatter.format(raw)
}

fn lookup_timed(sources: &[LoreSource], hit: &LoreHit) -> (i64, i64) {
    for source in sources {
        if source.card_id == hit.card_id && source.book.lore_id == hit.lore_id {
            if let Some(entry) = source.book.entries.iter().find(|e| e.id == hit.entry_id) {
                if let Some(timed) = &entry.timed {
                    return (timed.sticky, timed.cooldown);
                }
            }
        }
    }
    (0, 0)
}

/// 用 world-lore 查询命中条目（确定性：同 seed/同存档/同草稿输入 → 同结果；草稿/Swipe 不推进计数）。
pub fn query_lore_hits(
    save: &SaveStore,
    ctx: &TurnContext,
    scan_text: &str,
    turn_id: &str,
) -> Result<(Vec<LoreHit>, Vec<world_lore::LoreDrop>), NarrateError> {
    if ctx.lore_sources.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let state = save.lore_state()?;
    let message_index = save.committed_message_count()? as i64;
    let world = require_state(save)?;
    let mut state_terms = ctx.state_terms.clone();
    state_terms.extend(world_lore::state_recall_terms(&world.state));
    let query = LoreQuery {
        text: scan_text.to_string(),
        seed: format!("{}:{}", world.world_id, world.state.seed),
        turn_id: turn_id.to_string(),
        message_index,
        budget_chars: ctx.lore_budget_chars,
        scan_messages: ctx
            .lore_scan_messages
            .clamp(1, world_lore::MAX_SCAN_MESSAGES),
        state_terms,
        ..LoreQuery::default()
    };
    let slice = query_lore(&ctx.lore_sources, &query, Some(&state));
    let hits = slice
        .hits
        .into_iter()
        .map(|hit| {
            let mut own = LoreHit {
                card_id: hit.card_id.clone(),
                lore_id: hit.lore_id.clone(),
                entry_id: hit.entry_id.clone(),
                content: hit.content.clone(),
                priority: hit.priority,
                sticky: 0,
                cooldown: 0,
            };
            let (sticky, cooldown) = lookup_timed(&ctx.lore_sources, &own);
            own.sticky = sticky;
            own.cooldown = cooldown;
            own
        })
        .collect();
    Ok((hits, slice.dropped))
}

fn scan_text_for_draft(
    messages: &[ChatMessage],
    draft: &TurnDraft,
    extra: Option<&str>,
    scan_messages: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let usable: Vec<&ChatMessage> = messages
        .iter()
        .filter(|m| m.included_in_context && m.role != MessageRole::System)
        .collect();
    let window = scan_messages.clamp(1, world_lore::MAX_SCAN_MESSAGES);
    let start = usable.len().saturating_sub(window);
    for message in &usable[start..] {
        parts.push(message.text.clone());
    }
    if let Some(extra) = extra {
        parts.push(extra.to_string());
    }
    parts.push(draft.player_input.clone());
    parts.join("\n")
}

fn build_prompt_input(
    save: &SaveStore,
    ctx: &TurnContext,
    draft: &TurnDraft,
    mode: PromptMode,
    retry: Option<String>,
) -> Result<(PromptInput, Vec<LoreHit>), NarrateError> {
    let world = require_state(save)?;
    let state_slice = ctx
        .state_slice
        .clone()
        .unwrap_or_else(|| StateSlice::from_world_state(&world.state));
    let messages = save.list_messages(&draft.session_id)?;
    let extra_text = match &mode {
        PromptMode::Continue { prefill } => prefill.clone(),
        _ => None,
    };
    let scan = scan_text_for_draft(
        &messages,
        draft,
        extra_text.as_deref(),
        ctx.lore_scan_messages,
    );
    let (hits, _dropped) = query_lore_hits(save, ctx, &scan, &draft.draft_id)?;
    let summary = save.latest_summary(&draft.session_id)?;
    let speaker_name = ctx.group.as_ref().and_then(|g| g.speaker_name.clone());
    let input = PromptInput {
        profile: ctx.prompt_profile.clone(),
        card: ctx.card.clone(),
        speaker_name,
        user_name: ctx.user_name.clone(),
        state: state_slice,
        lore_hits: hits.clone(),
        summary,
        messages,
        player_input: draft.player_input.clone(),
        mode,
        group: ctx.group.clone(),
        budget: ctx.budget.clone(),
        retry_reminder: retry,
    };
    Ok((input, hits))
}

/// 校验草稿状态/纪元/冻结 rev/候选上限并解析 PromptMode（generate 与 preview 共用）。
fn resolve_variant_mode(
    save: &SaveStore,
    ctx: &TurnContext,
    draft_id: &str,
    variant_mode: DraftMode<'_>,
) -> Result<(TurnDraft, PromptMode, Option<String>), NarrateError> {
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    if draft.session_id != ctx.session_id {
        return Err(NarrateError::validation(
            "SESSION_MISMATCH",
            "草稿与上下文会话不一致",
        ));
    }
    if draft.epoch != ctx.epoch {
        return Err(NarrateError::EpochMismatch {
            expected: draft.epoch,
            actual: ctx.epoch,
        });
    }
    match draft.status {
        DraftStatus::Draft | DraftStatus::Ready => {}
        DraftStatus::Committed => {
            return Err(NarrateError::conflict(
                "DRAFT_COMMITTED",
                "草稿已提交，不能再生成候选",
            ));
        }
        DraftStatus::Discarded => {
            return Err(NarrateError::conflict(
                "DRAFT_DISCARDED",
                "草稿已作废，不能再生成候选",
            ));
        }
    }
    let world = require_state(save)?;
    if world.rev != draft.base_rev {
        return Err(NarrateError::conflict(
            "BASE_REV_MISMATCH",
            format!(
                "草稿冻结 base_rev={}，当前世界 rev={}",
                draft.base_rev, world.rev
            ),
        ));
    }
    if draft.variants.len() >= MAX_VARIANTS_PER_DRAFT {
        return Err(NarrateError::validation(
            "VARIANT_LIMIT_REACHED",
            "单草稿最多 5 个候选；请提交当前候选或放弃草稿后再生成",
        ));
    }
    if let Some(busy) = save.busy_draft()? {
        if busy != draft_id {
            return Err(NarrateError::Busy("会话正在生成其他草稿".to_string()));
        }
    }

    let (prompt_mode, continues_variant_id) = match variant_mode {
        DraftMode::Normal => {
            if let Some(target_id) = &draft.continues_message_id {
                // 目标消息必须存在（续写不得凭空开始）。
                if save.get_message(target_id)?.is_none() {
                    return Err(NarrateError::NotFound(format!(
                        "续写目标消息不存在：{target_id}"
                    )));
                }
                (PromptMode::Continue { prefill: None }, None)
            } else {
                (PromptMode::Normal, None)
            }
        }
        DraftMode::PreCommitContinue { parent } => {
            if draft.continues_message_id.is_some() {
                return Err(NarrateError::conflict(
                    "INVALID_CONTINUE",
                    "提交后续写草稿不能使用提交前候选续写",
                ));
            }
            if parent.draft_id != draft.draft_id {
                return Err(NarrateError::validation(
                    "INVALID_CONTINUE",
                    "续写父候选不属于当前草稿",
                ));
            }
            (
                PromptMode::Continue {
                    prefill: Some(parent.text_raw.clone()),
                },
                Some(parent.variant_id.clone()),
            )
        }
    };
    Ok((draft, prompt_mode, continues_variant_id))
}

fn generate_inner(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    variant_mode: DraftMode<'_>,
    cancel: &CancelFlag,
    mut sink: Option<&mut dyn FnMut(&str)>,
) -> Result<GenerationOutput, NarrateError> {
    validate_epoch(save, ctx.epoch)?;
    let (draft, prompt_mode, continues_variant_id) =
        resolve_variant_mode(save, ctx, draft_id, variant_mode)?;

    let (input, _hits) = build_prompt_input(save, ctx, &draft, prompt_mode.clone(), None)?;
    let preview = PromptAssembler::assemble(&input)?;
    let options = LlmOptions::from_profile(&ctx.connection, ctx.stream);
    let seed = options.seed;

    let make_request = |messages: Vec<(String, String)>, options: &LlmOptions| -> LlmRequest {
        LlmRequest {
            messages,
            options: options.clone(),
            cancel: cancel.clone(),
        }
    };

    let mut attempts: u32 = 1;
    let mut note: Option<String> = None;
    let mut response = if ctx.stream {
        match sink.as_mut() {
            Some(callback) => backend.generate_streaming(
                &make_request(preview.request_messages(), &options),
                &mut **callback,
            )?,
            None => backend.generate(&make_request(preview.request_messages(), &options))?,
        }
    } else {
        backend.generate(&make_request(preview.request_messages(), &options))?
    };
    let mut parsed = parse_model_output(&response.text);
    let mut final_preview = preview;

    if ctx.retry_bad_effects && parsed.parse_status != ParseStatus::Ok {
        attempts = 2;
        let (retry_input, _) = build_prompt_input(
            save,
            ctx,
            &draft,
            prompt_mode.clone(),
            Some(retry_reminder().to_string()),
        )?;
        let retry_preview = PromptAssembler::assemble(&retry_input)?;
        let retry_result =
            backend.generate(&make_request(retry_preview.request_messages(), &options));
        match retry_result {
            Ok(retry_response) => {
                response = retry_response;
                parsed = parse_model_output(&response.text);
                final_preview = retry_preview;
                if parsed.parse_status != ParseStatus::Ok {
                    note = Some(format!(
                        "格式重试后仍为 {}：{}",
                        parsed.parse_status.as_str(),
                        parsed.note.clone().unwrap_or_default()
                    ));
                }
            }
            Err(LlmError::Cancelled) => return Err(NarrateError::Llm(LlmError::Cancelled)),
            Err(err) => {
                note = Some(format!("格式重试失败：{}", err.code()));
            }
        }
    } else if let Some(reason) = parsed.note.clone() {
        note = Some(reason);
    }

    if cancel.is_cancelled() {
        return Err(NarrateError::Llm(LlmError::Cancelled));
    }

    let tx = save.begin()?;
    let variant_seq = tx.next_counter("variant_seq")?;
    tx.commit()?;
    let variant_id = format!("variant-{variant_seq:06}");
    let display = channel_for_display(ctx, &parsed.text_display);
    let variant = ReplyVariant {
        variant_id,
        draft_id: draft.draft_id.clone(),
        text_raw: parsed.text_raw.clone(),
        text_display: display,
        world_effects: parsed.effects,
        parse_status: parsed.parse_status,
        profile_id: Some(ctx.connection.profile_id.clone()),
        seed,
        created_at: now_iso8601(),
        continues_variant_id,
        lore_activations: final_preview.activations.clone(),
        attempts,
        note,
    };
    save.insert_variant(&variant)?;
    save.set_draft_status(&draft.draft_id, DraftStatus::Ready, None)?;
    Ok(GenerationOutput {
        variant,
        preview: final_preview,
    })
}

/// 单草稿硬性候选上限（Swipe/重生成/续写合计）：最多 5 个 variant。
pub const MAX_VARIANTS_PER_DRAFT: usize = 5;

/// 生成一个候选（Swipe / 首次生成）：追加 variant，不改世界状态 rev。
pub fn generate_variant(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    cancel: &CancelFlag,
) -> Result<ReplyVariant, NarrateError> {
    generate_variant_streaming(save, backend, ctx, draft_id, cancel, None)
}

/// 流式生成候选（`sink` 接收增量；失败/取消不落库）。
pub fn generate_variant_with_preview(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    cancel: &CancelFlag,
) -> Result<(ReplyVariant, PromptPreview), NarrateError> {
    let _ = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    if let Some(busy) = save.busy_draft()? {
        if busy != draft_id {
            return Err(NarrateError::Busy("会话正在生成其他草稿".to_string()));
        }
    }
    let mut guard = BusyGuard::arm(save, draft_id)?;
    let result = generate_inner(
        guard.save_mut(),
        backend,
        ctx,
        draft_id,
        DraftMode::Normal,
        cancel,
        None,
    );
    guard.disarm()?;
    result.map(|out| (out.variant, out.preview))
}

/// 流式生成候选（`sink` 接收增量；失败/取消不落库）。
pub fn generate_variant_streaming(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    cancel: &CancelFlag,
    sink: Option<&mut dyn FnMut(&str)>,
) -> Result<ReplyVariant, NarrateError> {
    let needs_busy = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    if let Some(busy) = save.busy_draft()? {
        if busy != draft_id {
            return Err(NarrateError::Busy("会话正在生成其他草稿".to_string()));
        }
    }
    let mut guard = BusyGuard::arm(save, draft_id)?;
    let result = generate_inner(
        guard.save_mut(),
        backend,
        ctx,
        &needs_busy.draft_id,
        DraftMode::Normal,
        cancel,
        sink,
    );
    guard.disarm()?;
    result.map(|out| out.variant)
}

/// 提交前 Continue：对当前草稿追加带 `continues_variant_id` 的新候选（不重复记账）。
pub fn generate_continue_variant(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    continues_variant_id: &str,
    cancel: &CancelFlag,
) -> Result<ReplyVariant, NarrateError> {
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    let parent = draft
        .variants
        .iter()
        .find(|v| v.variant_id == continues_variant_id)
        .cloned()
        .ok_or_else(|| NarrateError::NotFound(format!("父候选不存在：{continues_variant_id}")))?;
    if parent.parse_status == ParseStatus::Failed {
        return Err(NarrateError::validation(
            "PARENT_PARSE_FAILED",
            "父候选解析失败，不能在其上续写",
        ));
    }
    let mut guard = BusyGuard::arm(save, draft_id)?;
    let result = {
        let draft_for_call = TurnDraft {
            draft_id: draft.draft_id.clone(),
            session_id: draft.session_id.clone(),
            epoch: draft.epoch,
            base_rev: draft.base_rev,
            player_input: draft.player_input.clone(),
            continues_message_id: draft.continues_message_id.clone(),
            selected_variant_id: draft.selected_variant_id.clone(),
            status: draft.status,
            variants: draft.variants.clone(),
            created_at: draft.created_at.clone(),
            updated_at: draft.updated_at.clone(),
        };
        let mode = DraftMode::PreCommitContinue { parent: &parent };
        // generate_inner 会再次加载草稿；为保持借用简单，直接调用其内部逻辑。
        generate_with_guard(
            guard.save_mut(),
            backend,
            ctx,
            &draft_for_call.draft_id,
            mode,
            cancel,
        )
    };
    guard.disarm()?;
    result.map(|out| out.variant)
}

fn generate_with_guard(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    draft_id: &str,
    mode: DraftMode<'_>,
    cancel: &CancelFlag,
) -> Result<GenerationOutput, NarrateError> {
    generate_inner(save, backend, ctx, draft_id, mode, cancel, None)
}

/// 列出草稿的全部候选（按生成顺序；不含任何密钥）。
pub fn list_variants(save: &SaveStore, draft_id: &str) -> Result<Vec<ReplyVariant>, NarrateError> {
    if save.load_draft(draft_id)?.is_none() {
        return Err(NarrateError::NotFound(format!("草稿不存在：{draft_id}")));
    }
    Ok(save.list_variants(draft_id)?)
}

/// 只读预览当前草稿会产生/已产生的提示词（调试/统一装配用）。
pub fn preview_turn(
    save: &SaveStore,
    ctx: &TurnContext,
    draft_id: &str,
) -> Result<PromptPreview, NarrateError> {
    preview_variant(save, ctx, draft_id, None)
}

/// V02-FIX-02：统一由 Rust 装配提示词；支持普通草稿与提交前候选续写（只读）。
pub fn preview_variant(
    save: &SaveStore,
    ctx: &TurnContext,
    draft_id: &str,
    continue_variant_id: Option<&str>,
) -> Result<PromptPreview, NarrateError> {
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    let parent_owned = match continue_variant_id {
        Some(variant_id) => {
            let parent = draft
                .variants
                .iter()
                .find(|v| v.variant_id == variant_id)
                .cloned()
                .ok_or_else(|| NarrateError::NotFound(format!("父候选不存在：{variant_id}")))?;
            if parent.parse_status == ParseStatus::Failed {
                return Err(NarrateError::validation(
                    "PARENT_PARSE_FAILED",
                    "父候选解析失败，不能在其上续写",
                ));
            }
            Some(parent)
        }
        None => None,
    };
    let (draft, prompt_mode, _) = match &parent_owned {
        Some(parent) => {
            resolve_variant_mode(save, ctx, draft_id, DraftMode::PreCommitContinue { parent })?
        }
        None => resolve_variant_mode(save, ctx, draft_id, DraftMode::Normal)?,
    };
    let (input, _) = build_prompt_input(save, ctx, &draft, prompt_mode, None)?;
    PromptAssembler::assemble(&input)
}

/// 草稿作废：世界状态/事件日志/消息不变。
pub fn discard_draft(save: &mut SaveStore, draft_id: &str) -> Result<TurnDraft, NarrateError> {
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    match draft.status {
        DraftStatus::Committed => {
            return Err(NarrateError::conflict(
                "DRAFT_COMMITTED",
                "已提交的草稿不能作废",
            ));
        }
        DraftStatus::Discarded => return Ok(draft),
        DraftStatus::Draft | DraftStatus::Ready => {}
    }
    save.set_draft_status(draft_id, DraftStatus::Discarded, None)?;
    save.load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))
}

/// 草稿阶段编辑玩家输入：旧候选失效（清空），世界状态不变。
pub fn edit_player_input(
    save: &mut SaveStore,
    draft_id: &str,
    new_input: &str,
) -> Result<TurnDraft, NarrateError> {
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))?;
    match draft.status {
        DraftStatus::Draft | DraftStatus::Ready => {}
        DraftStatus::Committed => {
            return Err(NarrateError::conflict(
                "DRAFT_COMMITTED",
                "已提交草稿不能编辑输入",
            ));
        }
        DraftStatus::Discarded => {
            return Err(NarrateError::conflict(
                "DRAFT_DISCARDED",
                "已作废草稿不能编辑输入",
            ));
        }
    }
    if new_input.trim().is_empty() && draft.continues_message_id.is_none() {
        return Err(NarrateError::validation(
            "EMPTY_PLAYER_INPUT",
            "玩家输入不能为空",
        ));
    }
    save.update_draft_input_and_clear_variants(draft_id, new_input)?;
    save.load_draft(draft_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("草稿不存在：{draft_id}")))
}

/// 提交后编辑消息正文：只改显示文本，不回滚世界状态。
pub fn edit_message_text(
    save: &mut SaveStore,
    message_id: &str,
    new_text: &str,
) -> Result<ChatMessage, NarrateError> {
    save.update_message_display(message_id, new_text)?;
    save.get_message(message_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("消息不存在：{message_id}")))
}

/// 设置消息是否进入后续上下文（不影响世界历史/状态）。
pub fn set_message_included(
    save: &mut SaveStore,
    message_id: &str,
    included: bool,
) -> Result<ChatMessage, NarrateError> {
    save.set_message_included(message_id, included)?;
    save.get_message(message_id)?
        .ok_or_else(|| NarrateError::NotFound(format!("消息不存在：{message_id}")))
}

/// 删除消息只影响聊天记录与上下文，不回滚世界状态。
pub fn delete_message(save: &mut SaveStore, message_id: &str) -> Result<(), NarrateError> {
    Ok(save.delete_message(message_id)?)
}

/// Impersonate：只请求一条玩家发言建议；不产生 world_effects、不写状态、不建候选。
pub fn impersonate(
    save: &mut SaveStore,
    backend: &dyn LlmBackend,
    ctx: &TurnContext,
    cancel: &CancelFlag,
) -> Result<String, NarrateError> {
    validate_epoch(save, ctx.epoch)?;
    if save.busy_draft()?.is_some() {
        return Err(NarrateError::Busy("会话正在生成候选".to_string()));
    }
    let world = require_state(save)?;
    let state_slice = ctx
        .state_slice
        .clone()
        .unwrap_or_else(|| StateSlice::from_world_state(&world.state));
    let messages = save.list_messages(&ctx.session_id)?;
    let pseudo_draft = TurnDraft {
        draft_id: "impersonate".to_string(),
        session_id: ctx.session_id.clone(),
        epoch: ctx.epoch,
        base_rev: world.rev,
        player_input: String::new(),
        continues_message_id: None,
        selected_variant_id: None,
        status: DraftStatus::Draft,
        variants: Vec::new(),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let scan = scan_text_for_draft(&messages, &pseudo_draft, None, ctx.lore_scan_messages);
    let (hits, _) = query_lore_hits(save, ctx, &scan, "impersonate")?;
    let summary = save.latest_summary(&ctx.session_id)?;
    let input = PromptInput {
        profile: ctx.prompt_profile.clone(),
        card: ctx.card.clone(),
        speaker_name: ctx.group.as_ref().and_then(|g| g.speaker_name.clone()),
        user_name: ctx.user_name.clone(),
        state: state_slice,
        lore_hits: hits,
        summary,
        messages,
        player_input: String::new(),
        mode: PromptMode::Impersonate,
        group: ctx.group.clone(),
        budget: ctx.budget.clone(),
        retry_reminder: None,
    };
    let preview = PromptAssembler::assemble(&input)?;
    let options = LlmOptions::from_profile(&ctx.connection, ctx.stream);
    let request = LlmRequest {
        messages: preview.request_messages(),
        options,
        cancel: cancel.clone(),
    };
    let response = backend.generate(&request)?;
    if cancel.is_cancelled() {
        return Err(NarrateError::Llm(LlmError::Cancelled));
    }
    let text = strip_to_text(&response.text);
    if text.is_empty() {
        return Err(NarrateError::Llm(LlmError::InvalidResponse(
            "模型返回空的玩家发言建议".to_string(),
        )));
    }
    Ok(text)
}

/// 提交后摘要更新便利入口（失败不阻塞；可忽略返回值）。
pub fn try_update_summary(
    save: &mut SaveStore,
    compactor: &dyn SummaryCompactor,
    session_id: &str,
    source_rev: u64,
    keep_recent: usize,
) -> crate::compress::SummaryUpdateOutcome {
    crate::compress::update_summary_after_commit(
        save,
        compactor,
        session_id,
        source_rev,
        keep_recent,
    )
}

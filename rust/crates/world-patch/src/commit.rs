// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! `commit_turn`：玩家回合唯一写入口。
//!
//! 单事务内完成：world_state（rev+1、tick+1、事件入状态）、event_log、
//! 消息（只写选中候选）、草稿标记 committed/selected_variant_id、StateCounters（committed_messages、LoreState）。
//! 任一步失败全部回滚；同一草稿第二次提交或改选返回 Conflict；旧 base_rev 返回 Conflict。
#![forbid(unsafe_code)]

use crate::error::PatchError;
use crate::patch::apply_ops_to_state;
use crate::registry::VariableRegistry;
use std::collections::BTreeSet;
use world_core::records::{
    ChatMessage, DraftStatus, LoreActivation, MessageRole, ParseStatus, ReplyVariant, TurnDraft,
    WorldEffect,
};
use world_core::{Json, now_iso8601};
use world_lore::Timed;
use world_store::SaveStore;

/// 提交结果（新 rev、事件与消息引用）。
#[derive(Debug, Clone, PartialEq)]
pub struct CommitResult {
    pub draft_id: String,
    pub variant_id: String,
    pub turn_id: String,
    pub new_rev: u64,
    pub event_id: String,
    pub message_ids: Vec<String>,
    pub parse_status: ParseStatus,
    pub effects_applied: usize,
    pub committed_messages: u64,
}

fn join_continuation(base: &str, suffix: &str) -> String {
    if base.is_empty() {
        suffix.to_string()
    } else if suffix.is_empty() {
        base.to_string()
    } else {
        format!("{base}\n{suffix}")
    }
}

fn worse_status(a: ParseStatus, b: ParseStatus) -> ParseStatus {
    let rank = |s: ParseStatus| match s {
        ParseStatus::Ok => 0,
        ParseStatus::Partial => 1,
        ParseStatus::Failed => 2,
    };
    if rank(b) > rank(a) { b } else { a }
}

fn resolve_chain(
    draft: &TurnDraft,
    variant: &ReplyVariant,
) -> Result<Vec<ReplyVariant>, PatchError> {
    let mut chain = vec![variant.clone()];
    let mut visited: BTreeSet<String> = BTreeSet::new();
    visited.insert(variant.variant_id.clone());
    let mut cursor = variant.clone();
    while let Some(parent_id) = cursor.continues_variant_id.clone() {
        if chain.len() >= 32 || !visited.insert(parent_id.clone()) {
            return Err(PatchError::validation(
                "INVALID_CONTINUE_CHAIN",
                "续写链存在循环或过长",
            ));
        }
        let parent = draft
            .variants
            .iter()
            .find(|v| v.variant_id == parent_id)
            .cloned()
            .ok_or_else(|| {
                PatchError::validation("INVALID_CONTINUE_CHAIN", "续写父候选不在当前草稿")
            })?;
        cursor = parent.clone();
        chain.push(parent);
    }
    chain.reverse();
    Ok(chain)
}

/// 提交选中候选（默认注册表）。
pub fn commit_turn(
    save: &mut SaveStore,
    draft_id: &str,
    variant_id: &str,
) -> Result<CommitResult, PatchError> {
    commit_turn_with_registry(save, draft_id, variant_id, &VariableRegistry::default_m4())
}

pub fn commit_turn_with_registry(
    save: &mut SaveStore,
    draft_id: &str,
    variant_id: &str,
    registry: &VariableRegistry,
) -> Result<CommitResult, PatchError> {
    // 1. 读取草稿/候选，校验状态与归属。
    let draft = save
        .load_draft(draft_id)?
        .ok_or_else(|| PatchError::NotFound(format!("草稿不存在：{draft_id}")))?;
    match draft.status {
        DraftStatus::Committed => {
            return Err(PatchError::conflict(
                "ALREADY_COMMITTED",
                "草稿已提交：不能重复提交或改选其他候选",
            ));
        }
        DraftStatus::Discarded => {
            return Err(PatchError::conflict(
                "DRAFT_DISCARDED",
                "草稿已作废：不能提交",
            ));
        }
        DraftStatus::Draft | DraftStatus::Ready => {}
    }
    if let Some(epoch_raw) = save.meta("epoch")? {
        let epoch = epoch_raw
            .parse::<u64>()
            .map_err(|_| PatchError::Store("epoch 元数据损坏".to_string()))?;
        if epoch != draft.epoch {
            return Err(PatchError::EpochMismatch {
                expected: epoch,
                actual: draft.epoch,
            });
        }
    }
    let variant = draft
        .variants
        .iter()
        .find(|v| v.variant_id == variant_id)
        .cloned()
        .ok_or_else(|| PatchError::NotFound(format!("候选不存在于该草稿：{variant_id}")))?;

    // 2. 展开续写链，汇总正文/effects/parse_status/激活记录。
    let chain = resolve_chain(&draft, &variant)?;
    let mut combined_text_raw = String::new();
    let mut combined_text_display = String::new();
    let mut combined_effects: Vec<WorldEffect> = Vec::new();
    let mut combined_status = ParseStatus::Ok;
    let mut activations: Vec<LoreActivation> = Vec::new();
    for item in &chain {
        combined_text_raw = join_continuation(&combined_text_raw, &item.text_raw);
        combined_text_display = join_continuation(&combined_text_display, &item.text_display);
        combined_effects.extend(item.world_effects.iter().cloned());
        combined_status = worse_status(combined_status, item.parse_status);
        for activation in &item.lore_activations {
            if !activations.iter().any(|existing| existing == activation) {
                activations.push(activation.clone());
            }
        }
    }
    if combined_status == ParseStatus::Failed {
        return Err(PatchError::validation(
            "PARSE_FAILED",
            "候选解析失败：拒绝提交，保持原状态，请重试",
        ));
    }

    // 3. 校验世界 rev 与续写目标。
    let record = save
        .load_state()?
        .ok_or_else(|| PatchError::NotFound("尚无世界状态".to_string()))?;
    if record.state.rev != draft.base_rev {
        return Err(PatchError::conflict(
            "BASE_REV_MISMATCH",
            format!(
                "草稿冻结 base_rev={}，当前世界 rev={}",
                draft.base_rev, record.state.rev
            ),
        ));
    }
    let continue_target = draft.continues_message_id.clone();
    let mut target_text: Option<(String, String)> = None;
    if let Some(target_id) = &continue_target {
        let target = save
            .get_message(target_id)?
            .ok_or_else(|| PatchError::NotFound(format!("续写目标消息不存在：{target_id}")))?;
        if target.session_id != draft.session_id
            || !matches!(target.role, MessageRole::Assistant | MessageRole::Narrator)
        {
            return Err(PatchError::validation(
                "INVALID_CONTINUE_TARGET",
                "续写目标必须是本会话的 assistant 消息",
            ));
        }
        target_text = Some((target.text, target.raw_text));
    }

    // 同一校验器应用 effects（空 effects 也走同一流程：无变量变化，只推进回合）。
    let (mut next_state, diff) =
        apply_ops_to_state(&record.state, draft.base_rev, &combined_effects, registry)?;
    let effects_applied = diff.len();
    let new_rev = next_state.rev;
    let now = now_iso8601();

    // 4. 单事务写：状态、事件、消息、草稿标记、计数/LoreState。
    let added_messages: u64 = if continue_target.is_some() { 0 } else { 2 };
    let previous_committed = save.committed_message_count()?;
    let new_committed = previous_committed + added_messages;
    let mut lore_state = save.lore_state()?;
    for activation in &activations {
        let timed = Timed {
            sticky: activation.sticky,
            cooldown: activation.cooldown,
            delay: 0,
        };
        lore_state.record_activation(
            &activation.card_id,
            &activation.lore_id,
            &activation.entry_id,
            &timed,
            new_committed as i64,
        );
    }

    let tx = save.begin()?;
    let turn_seq = tx.next_counter("turn_seq")?;
    let turn_id = format!("turn-{turn_seq:06}");
    let event_id = format!("evt-{turn_id}");

    let mut message_ids: Vec<String> = Vec::new();
    let mut planned_messages: Vec<ChatMessage> = Vec::new();
    let mut continuation_suffix: Option<(String, String, String)> = None;
    if let Some(target_id) = &continue_target {
        let (target_display, target_raw) = target_text
            .clone()
            .ok_or_else(|| PatchError::NotFound("续写目标消息不存在".to_string()))?;
        // append_message_continuation 语义是 `text = text || suffix`：suffix 只带分隔符与续写正文。
        let make_suffix = |existing: &str, addition: &str| -> String {
            if addition.is_empty() {
                String::new()
            } else if existing.is_empty() {
                addition.to_string()
            } else {
                format!("\n{addition}")
            }
        };
        continuation_suffix = Some((
            target_id.clone(),
            make_suffix(&target_display, &combined_text_display),
            make_suffix(&target_raw, &combined_text_raw),
        ));
        message_ids.push(target_id.clone());
    } else {
        let player_id = format!("msg-{:06}", tx.next_counter("msg_seq")?);
        let assistant_id = format!("msg-{:06}", tx.next_counter("msg_seq")?);
        planned_messages.push(ChatMessage {
            message_id: player_id.clone(),
            session_id: draft.session_id.clone(),
            role: MessageRole::User,
            speaker_id: None,
            text: draft.player_input.clone(),
            raw_text: draft.player_input.clone(),
            included_in_context: true,
            turn_id: Some(turn_id.clone()),
            variant_id: None,
            created_at: now.clone(),
        });
        planned_messages.push(ChatMessage {
            message_id: assistant_id.clone(),
            session_id: draft.session_id.clone(),
            role: MessageRole::Assistant,
            speaker_id: None,
            text: combined_text_display.clone(),
            raw_text: combined_text_raw.clone(),
            included_in_context: true,
            turn_id: Some(turn_id.clone()),
            variant_id: Some(variant.variant_id.clone()),
            created_at: now.clone(),
        });
        message_ids.push(player_id);
        message_ids.push(assistant_id);
    }

    let event = Json::object(vec![
        ("event_id", Json::from(event_id.clone())),
        ("world_id", Json::from(next_state.world_id.clone())),
        ("rev", Json::from(new_rev)),
        ("kind", Json::from("commit_turn")),
        ("session_id", Json::from(draft.session_id.clone())),
        ("draft_id", Json::from(draft.draft_id.clone())),
        ("variant_id", Json::from(variant.variant_id.clone())),
        ("turn_id", Json::from(turn_id.clone())),
        ("parse_status", Json::from(combined_status.as_str())),
        (
            "message_ids",
            Json::Array(message_ids.iter().cloned().map(Json::from).collect()),
        ),
        (
            "effects",
            Json::Array(combined_effects.iter().map(WorldEffect::to_json).collect()),
        ),
        ("created_at", Json::from(now.clone())),
    ]);
    next_state.tick = next_state.tick.saturating_add(1);
    next_state
        .counters
        .insert("turn".to_string(), new_rev as i64);
    next_state.events.push(event.clone());

    tx.save_state(&next_state)?;
    tx.append_event(&event, &now)?;
    for message in &planned_messages {
        tx.insert_message(message)?;
    }
    if let Some((target_id, suffix_display, suffix_raw)) = &continuation_suffix {
        tx.append_message_continuation(target_id, suffix_display, suffix_raw)?;
    }
    tx.set_draft_status(draft_id, DraftStatus::Committed, Some(variant_id))?;
    tx.set_counter("committed_messages", new_committed)?;
    tx.set_lore_state(&lore_state)?;
    tx.commit()?;

    Ok(CommitResult {
        draft_id: draft.draft_id,
        variant_id: variant.variant_id,
        turn_id,
        new_rev,
        event_id,
        message_ids,
        parse_status: combined_status,
        effects_applied,
        committed_messages: new_committed,
    })
}

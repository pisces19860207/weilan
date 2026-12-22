// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 上下文压缩最小闭环：派生记忆摘要（可重生成、失败不阻塞回合、绝不改世界事实）。
//!
//! 世界状态变更事实、已定事实、未完成动作队列由世界模型提供；摘要只覆盖已提交且
//! 玩家已知的对话内容，不把裸世界状态/隐藏事件写进摘要。
#![forbid(unsafe_code)]

use crate::error::LlmError;
use crate::llm::LlmBackend;
use std::collections::BTreeSet;
use world_core::now_iso8601;
use world_core::records::{ChatMessage, MemorySummary, MessageRole};
use world_store::SaveStore;

/// 摘要输入（只包含已提交、可进入上下文的对话消息）。
#[derive(Debug, Clone)]
pub struct SummaryRequest {
    pub session_id: String,
    pub source_rev: u64,
    pub messages: Vec<ChatMessage>,
}

/// 摘要器接口：可注入 LLM 或确定性实现。
pub trait SummaryCompactor {
    fn summarize(&self, request: &SummaryRequest) -> Result<String, LlmError>;
    /// 摘要来源标识，写入 `MemorySummary.generator`（默认 `llm`）。
    fn generator_name(&self) -> &'static str {
        "llm"
    }
}

/// 确定性摘要（不调用 LLM）：按消息角色拼接裁剪后的要点，保证离线可重生成。
pub struct DeterministicCompactor {
    pub max_chars: usize,
}

impl Default for DeterministicCompactor {
    fn default() -> Self {
        Self { max_chars: 1200 }
    }
}

impl SummaryCompactor for DeterministicCompactor {
    fn generator_name(&self) -> &'static str {
        "deterministic"
    }

    fn summarize(&self, request: &SummaryRequest) -> Result<String, LlmError> {
        let mut lines = Vec::new();
        for message in &request.messages {
            let speaker = match message.role {
                MessageRole::User => "玩家",
                MessageRole::Assistant | MessageRole::Narrator => "角色",
                MessageRole::System => continue,
            };
            let one_line = message
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let clipped: String = one_line.chars().take(120).collect();
            lines.push(format!("{speaker}：{clipped}"));
        }
        let mut text = lines.join("\n");
        if text.chars().count() > self.max_chars {
            text = text.chars().take(self.max_chars).collect();
        }
        if text.trim().is_empty() {
            return Err(LlmError::InvalidResponse("没有可摘要的对话".to_string()));
        }
        Ok(text)
    }
}

/// LLM 摘要器：让模型把摘要写顺（只写对话摘要，不写世界状态）。
pub struct LlmSummaryCompactor<'a> {
    pub backend: &'a dyn LlmBackend,
    pub options: crate::llm::LlmOptions,
    pub system_prompt: &'a str,
}

impl<'a> SummaryCompactor for LlmSummaryCompactor<'a> {
    fn summarize(&self, request: &SummaryRequest) -> Result<String, LlmError> {
        let mut transcript = String::new();
        for message in &request.messages {
            let speaker = match message.role {
                MessageRole::User => "玩家",
                MessageRole::Assistant | MessageRole::Narrator => "角色",
                MessageRole::System => continue,
            };
            transcript.push_str(speaker);
            transcript.push('：');
            transcript.push_str(&message.text);
            transcript.push('\n');
        }
        let llm_request = crate::llm::LlmRequest::new(
            self.system_prompt.to_string(),
            vec![("user".to_string(), transcript)],
        )
        .with_options(self.options.clone());
        let response = self.backend.generate(&llm_request)?;
        let text = crate::effects::strip_to_text(&response.text);
        if text.is_empty() {
            return Err(LlmError::InvalidResponse("摘要为空".to_string()));
        }
        Ok(text)
    }
}

/// 摘要更新结果（失败只跳过摘要更新，不阻塞回合）。
#[derive(Debug, Clone, PartialEq)]
pub enum SummaryUpdateOutcome {
    Updated(MemorySummary),
    Skipped(&'static str),
    Failed(String),
}

/// 提交后尝试更新/重建摘要：覆盖最近窗口之外的已提交且可进入上下文的消息。
/// 任何失败（模型错误、存储错误）都不会返回 `Err`，不会阻塞回合提交与恢复。
pub fn update_summary_after_commit(
    save: &mut SaveStore,
    compactor: &dyn SummaryCompactor,
    session_id: &str,
    source_rev: u64,
    keep_recent: usize,
) -> SummaryUpdateOutcome {
    let messages = match save.list_messages(session_id) {
        Ok(messages) => messages,
        Err(err) => return SummaryUpdateOutcome::Failed(format!("STORE:{}", err.code())),
    };
    let usable: Vec<ChatMessage> = messages
        .into_iter()
        .filter(|m| m.included_in_context && m.role != MessageRole::System)
        .collect();
    if usable.len() <= keep_recent {
        return SummaryUpdateOutcome::Skipped("no_older_messages");
    }
    let older = &usable[..usable.len() - keep_recent];
    let covers: Vec<String> = older.iter().map(|m| m.message_id.clone()).collect();
    let existing = save.latest_summary(session_id).ok().flatten();
    if let Some(existing) = &existing {
        let covered: BTreeSet<&str> = existing
            .covers_message_ids
            .iter()
            .map(String::as_str)
            .collect();
        if covers.iter().all(|id| covered.contains(id.as_str())) {
            return SummaryUpdateOutcome::Skipped("already_covered");
        }
    }
    let request = SummaryRequest {
        session_id: session_id.to_string(),
        source_rev,
        messages: older.to_vec(),
    };
    let text = match compactor.summarize(&request) {
        Ok(text) => text,
        Err(err) => return SummaryUpdateOutcome::Failed(err.code().to_string()),
    };
    let summary = MemorySummary {
        summary_id: format!("summary-{session_id}-rev{source_rev}"),
        session_id: session_id.to_string(),
        covers_message_ids: covers,
        text,
        source_rev: Some(source_rev),
        created_at: now_iso8601(),
        generator: compactor.generator_name().to_string(),
    };
    match save.insert_summary(&summary) {
        Ok(()) => SummaryUpdateOutcome::Updated(summary),
        Err(err) => SummaryUpdateOutcome::Failed(format!("STORE:{}", err.code())),
    }
}

/// 重新生成摘要（同一逻辑；用于显式重试/回滚后重建入口）。
pub fn regenerate_summary(
    save: &mut SaveStore,
    compactor: &dyn SummaryCompactor,
    session_id: &str,
    source_rev: u64,
    keep_recent: usize,
) -> SummaryUpdateOutcome {
    update_summary_after_commit(save, compactor, session_id, source_rev, keep_recent)
}

/// 已提交可用消息超过该阈值（>30 条）才自动触发摘要更新。
pub const SUMMARY_TRIGGER_MESSAGES: usize = 30;
/// 摘要更新时原文保留最近 12 条消息。
pub const SUMMARY_KEEP_RECENT: usize = 12;

/// 是否达到摘要更新阈值：已提交可用消息 >30 条（且超过保留窗口）。
pub fn should_update_summary(total_usable_messages: usize, keep_recent: usize) -> bool {
    total_usable_messages > SUMMARY_TRIGGER_MESSAGES.max(keep_recent)
}

/// 统计可进入上下文的消息数（included 且非 system）。
pub fn usable_message_count(save: &world_store::SaveStore, session_id: &str) -> Option<usize> {
    let messages = save.list_messages(session_id).ok()?;
    Some(
        messages
            .iter()
            .filter(|m| m.included_in_context && m.role != MessageRole::System)
            .count(),
    )
}

/// 回合提交后的自动摘要入口：仅当可用已提交消息 >30 条时更新摘要（保留最近 12 条）。
/// 摘要失败不阻塞、不返回错误；返回是否本次实际写入了一条摘要。
pub fn maybe_update_summary_after_commit(
    save: &mut world_store::SaveStore,
    compactor: &dyn SummaryCompactor,
    session_id: &str,
    source_rev: u64,
) -> bool {
    let usable = match save.list_messages(session_id) {
        Ok(messages) => messages
            .iter()
            .filter(|m| m.included_in_context && m.role != MessageRole::System)
            .count(),
        Err(_) => return false,
    };
    if !should_update_summary(usable, SUMMARY_KEEP_RECENT) {
        return false;
    }
    matches!(
        update_summary_after_commit(save, compactor, session_id, source_rev, SUMMARY_KEEP_RECENT,),
        SummaryUpdateOutcome::Updated(_)
    )
}

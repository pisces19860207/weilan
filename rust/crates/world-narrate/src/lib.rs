// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! world-narrate：提示词装配、上下文压缩、OpenAI 兼容 LLM 接入、候选草稿与效果解析。
//!
//! M4 设计基线：设计稿 §11.43 / §11.44 / §11.63.1–11.63.4 / §11.63.7 / §15.2–15.4 / §15.7。
//! 零第三方依赖；`#![forbid(unsafe_code)]`；JSON 一律走 `world_core::Json`。
//!
//! 关键边界：
//! - 世界模型是唯一事实权威；草稿/候选/`<world_effects>` 只是提议，不写状态；
//! - 仅 `world_patch::commit_turn` 在单事务里提交选中候选一次；
//! - 纯 std 传输只支持 `http://`；`https://` 返回 `UnsupportedScheme`（真实云端 HTTPS 未验证）。
#![forbid(unsafe_code)]

pub mod card;
pub mod compress;
pub mod effects;
pub mod error;
pub mod formatter;
pub mod llm;
pub mod prompt;
pub mod service;
pub mod transport;

/// 供 M0 workspace 冒烟测试引用的 crate 标识。
pub const CRATE_NAME: &str = "world-narrate";

pub use card::{CardStatic, MacroContext, StrippedMacro, expand_macros, render_card_layer};
pub use compress::{
    DeterministicCompactor, LlmSummaryCompactor, SUMMARY_KEEP_RECENT, SUMMARY_TRIGGER_MESSAGES,
    SummaryCompactor, SummaryRequest, SummaryUpdateOutcome, maybe_update_summary_after_commit,
    regenerate_summary, should_update_summary, update_summary_after_commit, usable_message_count,
};
pub use effects::{ParsedOutput, parse_model_output, strip_reserved_tags, strip_to_text};
pub use error::{LlmError, NarrateError};
pub use formatter::{DisplayFormatter, IdentityFormatter};
pub use llm::{
    EnvSecretResolver, LlmBackend, LlmOptions, LlmRequest, LlmResponse, LlmUsage,
    MemorySecretResolver, MockLlmBackend, OpenAiCompatibleBackend, SecretResolver,
};
pub use prompt::{
    BudgetConfig, CompactionState, GroupContext, LayerKind, LoreDropRecord, LoreHit,
    OUTPUT_CONTRACT_TEXT, PromptAssembler, PromptInput, PromptMode, PromptPreview, PromptSegment,
    StateSlice, TokenEstimator, WORLD_PROTOCOL_TEXT, validate_prompt_profile,
};
pub use service::{
    MAX_VARIANTS_PER_DRAFT, TurnContext, begin_continue, begin_turn, delete_message, discard_draft,
    edit_message_text, edit_player_input, generate_continue_variant, generate_variant,
    generate_variant_streaming, generate_variant_with_preview, impersonate, list_variants,
    parse_fixture_messages, preview_turn, preview_variant, set_message_included,
    try_update_summary,
};
pub use transport::{
    CancelFlag, HttpRequest, HttpResponse, HttpTransport, MockReply, MockTransport,
    StdHttpTransport, TransportError,
};

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! world-narrate 错误模型：LLM 错误、装配/压缩错误、草稿服务错误。
//!
//! `Display` 只输出简短中文，不包含密钥、完整内部 URL、SQL 或存档路径。
#![forbid(unsafe_code)]

use world_core::RecordError;
use world_store::StoreError;

/// LLM 调用错误（稳定语义；与传输/HTTP 细节解耦）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    /// 连接失败 / DNS / 对端断开。
    Unreachable(String),
    /// 超过 `timeout_seconds`。
    Timeout,
    /// 被取消（旧响应必须丢弃）。
    Cancelled,
    /// 非 2xx 且不是 401/403/429（例如 400/500/503）。
    HttpStatus(u16),
    /// 401 / 403 或缺凭据。
    Unauthorized,
    /// 429 限流。
    RateLimited,
    /// 响应不是合法 OpenAI 兼容 JSON / SSE，或 SSE 中断。
    InvalidResponse(String),
    /// M4 纯 std 传输不支持该协议（例如 `https://` 未接平台传输层）。
    UnsupportedScheme(String),
}

impl LlmError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unreachable(_) => "LLM_UNREACHABLE",
            Self::Timeout => "LLM_TIMEOUT",
            Self::Cancelled => "LLM_CANCELLED",
            Self::HttpStatus(_) => "LLM_HTTP_STATUS",
            Self::Unauthorized => "LLM_UNAUTHORIZED",
            Self::RateLimited => "LLM_RATE_LIMITED",
            Self::InvalidResponse(_) => "LLM_INVALID_RESPONSE",
            Self::UnsupportedScheme(_) => "LLM_UNSUPPORTED_SCHEME",
        }
    }

    /// 是否允许按 `retry_count` 重试（取消、鉴权、协议不支持、无效响应不重试）。
    pub fn retryable(&self) -> bool {
        match self {
            Self::Unreachable(_) | Self::Timeout | Self::RateLimited => true,
            Self::HttpStatus(status) => *status >= 500,
            _ => false,
        }
    }

    /// 诊断细节（不含密钥/完整 URL，仅用于日志/报告）。
    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::Unreachable(detail)
            | Self::InvalidResponse(detail)
            | Self::UnsupportedScheme(detail) => Some(detail),
            _ => None,
        }
    }
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(_) => write!(f, "无法连接模型服务"),
            Self::Timeout => write!(f, "模型服务请求超时"),
            Self::Cancelled => write!(f, "模型请求已取消"),
            Self::HttpStatus(status) => write!(f, "模型服务返回 HTTP {status}"),
            Self::Unauthorized => write!(f, "模型服务鉴权失败，请检查连接配置"),
            Self::RateLimited => write!(f, "模型服务限流，请稍后重试"),
            Self::InvalidResponse(_) => write!(f, "模型响应格式无法解析"),
            Self::UnsupportedScheme(_) => {
                write!(f, "当前版本不支持该连接协议（https 需平台传输层）")
            }
        }
    }
}

impl std::error::Error for LlmError {}

/// 叙事层错误。
#[derive(Debug, Clone, PartialEq)]
pub enum NarrateError {
    /// 通用校验错误（带稳定子码，例如 `EMPTY_PLAYER_INPUT`）。
    Validation { code: &'static str, message: String },
    /// 未找到（草稿 / 会话状态 / 候选等）。
    NotFound(String),
    /// 状态冲突（重复提交、草稿已废弃等）。
    Conflict { code: &'static str, message: String },
    /// 会话正忙（已有未提交草稿 / 正在生成）。
    Busy(String),
    /// epoch 不匹配。
    EpochMismatch { expected: u64, actual: u64 },
    /// 模型调用失败（不伪造回复）。
    Llm(LlmError),
    /// 存档读写失败（Display 不泄露 SQL/路径）。
    Store(String),
}

impl NarrateError {
    pub fn validation(code: &'static str, message: impl Into<String>) -> Self {
        Self::Validation {
            code,
            message: message.into(),
        }
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::Conflict {
            code,
            message: message.into(),
        }
    }

    /// 稳定语义码。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation { code, .. } | Self::Conflict { code, .. } => code,
            Self::NotFound(_) => "NOT_FOUND",
            Self::Busy(_) => "BUSY",
            Self::EpochMismatch { .. } => "EPOCH_MISMATCH",
            Self::Llm(err) => err.code(),
            Self::Store(_) => "STORE",
        }
    }
}

impl std::fmt::Display for NarrateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation { message, .. } => write!(f, "校验失败：{message}"),
            Self::NotFound(message) => write!(f, "未找到：{message}"),
            Self::Conflict { message, .. } => write!(f, "状态冲突：{message}"),
            Self::Busy(message) => write!(f, "会话正忙：{message}"),
            Self::EpochMismatch { expected, actual } => {
                write!(f, "会话 epoch 不匹配（期望 {expected}，实际 {actual}）")
            }
            Self::Llm(err) => write!(f, "{err}"),
            Self::Store(_) => write!(f, "本地存储读写失败"),
        }
    }
}

impl std::error::Error for NarrateError {}

impl From<LlmError> for NarrateError {
    fn from(err: LlmError) -> Self {
        Self::Llm(err)
    }
}

impl From<RecordError> for NarrateError {
    fn from(err: RecordError) -> Self {
        Self::Validation {
            code: err.code,
            message: err.message,
        }
    }
}

impl From<StoreError> for NarrateError {
    fn from(err: StoreError) -> Self {
        match err {
            StoreError::Validation(detail) => Self::Validation {
                code: "STORE_VALIDATION",
                message: detail,
            },
            StoreError::NotFound(detail) => Self::NotFound(detail),
            StoreError::Conflict(detail) => Self::Conflict {
                code: "CONFLICT",
                message: detail,
            },
            StoreError::Io(detail) => Self::Store(detail),
        }
    }
}

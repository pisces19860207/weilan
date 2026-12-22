// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! world-patch 错误模型：稳定错误码 + 简短中文 `Display`（不泄露路径/SQL/密钥）。
#![forbid(unsafe_code)]

use world_store::StoreError;

#[derive(Debug, Clone, PartialEq)]
pub enum PatchError {
    Validation { code: &'static str, message: String },
    NotFound(String),
    Conflict { code: &'static str, message: String },
    EpochMismatch { expected: u64, actual: u64 },
    Store(String),
}

impl PatchError {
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

    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation { code, .. } | Self::Conflict { code, .. } => code,
            Self::NotFound(_) => "NOT_FOUND",
            Self::EpochMismatch { .. } => "EPOCH_MISMATCH",
            Self::Store(_) => "STORE",
        }
    }
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation { code, message } => write!(f, "校验拒绝（{code}）：{message}"),
            Self::NotFound(message) => write!(f, "未找到：{message}"),
            Self::Conflict { code, message } => write!(f, "冲突（{code}）：{message}"),
            Self::EpochMismatch { expected, actual } => {
                write!(f, "epoch 不匹配（期望 {expected}，实际 {actual}）")
            }
            Self::Store(_) => write!(f, "本地存储读写失败"),
        }
    }
}

impl std::error::Error for PatchError {}

impl From<StoreError> for PatchError {
    fn from(err: StoreError) -> Self {
        match err {
            StoreError::Validation(detail) => Self::Validation {
                code: "STORE_VALIDATION",
                message: detail,
            },
            StoreError::NotFound(detail) => Self::NotFound(detail),
            StoreError::Conflict(detail) => Self::conflict("COMMIT_CONFLICT", detail),
            StoreError::Io(detail) => Self::Store(detail),
        }
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 存储层错误：只映射到设计稿 15.3 冻结语义（Validation / NotFound / Conflict / Io）。
//!
//! `Display` 只输出简短安全提示，不包含内部路径或 SQL；详细诊断信息仅通过 [`StoreError::detail`]
//! 供日志/CLI 诊断使用，禁止直接展示给 UI。
#![forbid(unsafe_code)]

/// 存储层错误（冻结四语义）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Validation(String),
    NotFound(String),
    Conflict(String),
    Io(String),
}

impl StoreError {
    pub fn validation(detail: impl Into<String>) -> Self {
        Self::Validation(detail.into())
    }

    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::NotFound(detail.into())
    }

    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::Conflict(detail.into())
    }

    pub fn io(detail: impl Into<String>) -> Self {
        Self::Io(detail.into())
    }

    /// 稳定语义码：`VALIDATION` / `NOT_FOUND` / `CONFLICT` / `IO`。
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "VALIDATION",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::Io(_) => "IO",
        }
    }

    /// 冻结语义名（设计稿 15.3 写法）。
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Validation(_) => "Validation",
            Self::NotFound(_) => "NotFound",
            Self::Conflict(_) => "Conflict",
            Self::Io(_) => "Io",
        }
    }

    /// 诊断细节（可能来自 SQLite 错误文本，仅用于日志/CLI 诊断，不直接给 UI）。
    pub fn detail(&self) -> &str {
        match self {
            Self::Validation(detail)
            | Self::NotFound(detail)
            | Self::Conflict(detail)
            | Self::Io(detail) => detail,
        }
    }

    /// 把 SQLite 返回码映射到四语义（约束错误 → Conflict，其余 → Io）。
    pub(crate) fn from_sqlite_rc(rc: i32, message: &str) -> Self {
        const SQLITE_CONSTRAINT: i32 = 19;
        if rc == SQLITE_CONSTRAINT {
            Self::Conflict(format!("唯一约束或写入冲突（SQLite code {rc}）"))
        } else {
            Self::Io(format!("SQLite 调用失败（code {rc}）：{message}"))
        }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(detail) => write!(f, "校验失败：{detail}"),
            Self::NotFound(detail) => write!(f, "未找到：{detail}"),
            Self::Conflict(detail) => write!(f, "冲突：{detail}"),
            Self::Io(_) => write!(f, "本地存储读写失败"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<world_card::CardError> for StoreError {
    fn from(err: world_card::CardError) -> Self {
        match err {
            world_card::CardError::Validation(msg) => Self::Validation(msg),
            world_card::CardError::UnsupportedFormat { kind, reason } => {
                Self::Validation(format!("{kind}：{reason}"))
            }
            world_card::CardError::Conflict(msg) => Self::Conflict(msg),
            world_card::CardError::Io(msg) => Self::Io(msg),
        }
    }
}

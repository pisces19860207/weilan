//! 微澜手写 FFI 调用面类型草案（M0 冻结）。
//!
//! 按 ADR-0001 **不引入 UniFFI**；M0 只冻结类型形状与错误枚举。
//! M5 接入 Android 时由手写 C ABI / JNI 薄桥复用这些类型，不引第三方绑定生成器。
#![forbid(unsafe_code)]

use std::fmt;

/// FFI 契约版本标识（手写边界）。
pub const FFI_CONTRACT_VERSION: &str = "m0-v1";

/// 校验错误详情；不携带内部路径或密钥。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    pub path: Option<String>,
}

/// 统一错误枚举（设计稿 15.3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfiError {
    Validation(ErrorDetail),
    NotFound(String),
    Conflict(String),
    EpochMismatch { expected: u64, actual: u64 },
    Busy,
    Cancelled,
    BudgetExceeded { kind: String, limit: u64 },
    UnsupportedFormat { kind: String, reason: String },
    Io(String),
}

impl FfiError {
    /// 给 UI 的稳定错误码（不含路径/密钥）。
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "VALIDATION",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::EpochMismatch { .. } => "EPOCH_MISMATCH",
            Self::Busy => "BUSY",
            Self::Cancelled => "CANCELLED",
            Self::BudgetExceeded { .. } => "BUDGET_EXCEEDED",
            Self::UnsupportedFormat { .. } => "UNSUPPORTED_FORMAT",
            Self::Io(_) => "IO",
        }
    }

    /// 给 UI 的简短提示；不把原始内部消息直接透给用户。
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Validation(_) => "输入校验失败，请检查后重试",
            Self::NotFound(_) => "请求的对象不存在，可能已被移除",
            Self::Conflict(_) => "状态已变化，请刷新后重试",
            Self::EpochMismatch { .. } => "世界已切换，旧响应已丢弃",
            Self::Busy => "当前会话已有生成在进行中",
            Self::Cancelled => "操作已取消",
            Self::BudgetExceeded { .. } => "超出当前预算限制",
            Self::UnsupportedFormat { .. } => "暂不支持该格式",
            Self::Io(_) => "本地存储读写失败",
        }
    }
}

impl fmt::Display for FfiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.user_message())
    }
}

impl std::error::Error for FfiError {}

/// 会话句柄；世界切换时 `epoch` 递增。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHandle {
    pub session_id: String,
    pub world_id: String,
    pub epoch: u64,
}

/// 导入报告中的一条 warning。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiImportWarning {
    pub code: String,
    pub field: String,
    pub message: String,
    pub ignored: bool,
}

/// 内容导入报告（15.3 合同）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiImportReport {
    pub card_id: String,
    pub kind: String,
    pub warnings: Vec<FfiImportWarning>,
    pub extracted_entities: u32,
    pub lore_count: u32,
    pub requires_confirm: bool,
}

/// 系统事件（15.3/15.4 合同）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiSystemEvent {
    pub event_id: String,
    pub system_id: String,
    pub world_id: String,
    pub epoch: u64,
    pub event_type: String,
    pub title: String,
    pub created_at: String,
    pub dedupe_key: Option<String>,
    pub visibility: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_have_stable_codes_and_safe_messages() {
        let errors = [
            FfiError::Validation(ErrorDetail {
                code: "BAD".into(),
                message: "bad".into(),
                path: Some("/secret/path".into()),
            }),
            FfiError::NotFound("id".into()),
            FfiError::Conflict("rev".into()),
            FfiError::EpochMismatch {
                expected: 2,
                actual: 1,
            },
            FfiError::Busy,
            FfiError::Cancelled,
            FfiError::BudgetExceeded {
                kind: "tokens".into(),
                limit: 100,
            },
            FfiError::UnsupportedFormat {
                kind: "png".into(),
                reason: "unsupported".into(),
            },
            FfiError::Io("C:/secret/key.txt".into()),
        ];
        for err in errors {
            assert!(!err.error_code().is_empty());
            let text = err.to_string();
            assert!(!text.is_empty());
            assert!(!text.contains("secret"), "UI 提示不得泄露内部路径");
        }
    }
}

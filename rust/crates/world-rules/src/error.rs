// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜世界规则层的稳定错误（错误码稳定、消息可展示给调用方但不泄露 SQL/路径）。
#![forbid(unsafe_code)]

use std::fmt;

/// 稳定错误码集合（`code()` 返回值不随文案变化）。
pub mod codes {
    pub const VALIDATION: &str = "VALIDATION";
    pub const UNKNOWN_RULE: &str = "UNKNOWN_RULE";
    pub const RULE_CONFLICT: &str = "RULE_CONFLICT";
    pub const INVALID_SYSTEM_ENTITY: &str = "INVALID_SYSTEM_ENTITY";
    pub const SYSTEM_NOT_FOUND: &str = "SYSTEM_NOT_FOUND";
    pub const INVALID_TRIGGER: &str = "INVALID_TRIGGER";
    pub const DUPLICATE_DEDUPE_KEY: &str = "DUPLICATE_DEDUPE_KEY";
    pub const RELATIONSHIP_ERROR: &str = "RELATIONSHIP_ERROR";
    pub const PHYSIOLOGY_INVALID: &str = "PHYSIOLOGY_INVALID";
    pub const NPC_PARSE: &str = "NPC_PARSE";
    pub const CLOCK_ERROR: &str = "CLOCK_ERROR";
}

/// 世界规则错误：`code` 稳定，`message` 为中文说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleError {
    code: &'static str,
    message: String,
}

impl RuleError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(codes::VALIDATION, message)
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RuleError {}

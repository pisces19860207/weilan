// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 人物层错误：稳定错误码 + 简短中文说明；不泄露内部路径或 SQL。
#![forbid(unsafe_code)]

use std::fmt;

/// 人物层稳定错误码。
pub mod codes {
    pub const VALIDATION: &str = "VALIDATION";
    pub const EMPTY_NAME: &str = "EMPTY_NAME";
    pub const INVALID_AGE: &str = "INVALID_AGE";
    pub const INVALID_ROLE_TYPE: &str = "INVALID_ROLE_TYPE";
    pub const INTIMATE_REQUIRES_ADULT: &str = "INTIMATE_REQUIRES_ADULT";
    pub const UNKNOWN_L1_TAG: &str = "UNKNOWN_L1_TAG";
    pub const INVALID_L1_TAG_COUNT: &str = "INVALID_L1_TAG_COUNT";
    pub const DUPLICATE_L1_TAG: &str = "DUPLICATE_L1_TAG";
    pub const INVALID_KINK: &str = "INVALID_KINK";
    pub const INVALID_PERSONA: &str = "INVALID_PERSONA";
    pub const INVALID_STAGE: &str = "INVALID_STAGE";
    pub const INVALID_STAGE_TRANSITION: &str = "INVALID_STAGE_TRANSITION";
    pub const IRREVERSIBLE_STAGE_4: &str = "IRREVERSIBLE_STAGE_4";
    pub const TRIGGER_CARD_REQUIRED: &str = "TRIGGER_CARD_REQUIRED";
    pub const COOLDOWN_ACTIVE: &str = "COOLDOWN_ACTIVE";
    pub const RETURN_CONDITIONS_NOT_MET: &str = "RETURN_CONDITIONS_NOT_MET";
}

/// 人物层错误（`code()` 为稳定错误码；`Display` 只给简短中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterError {
    code: &'static str,
    message: String,
}

impl CharacterError {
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

impl fmt::Display for CharacterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}：{}", self.code, self.message)
    }
}

impl std::error::Error for CharacterError {}

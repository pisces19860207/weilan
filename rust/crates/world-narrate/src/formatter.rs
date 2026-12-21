//! 显示清洗接口（FormatRule 保留接口）。
//!
//! M4 必做项不含显示正则 FormatRule 的实现；`text_display` 初始等于 `text_raw`，
//! 任何显示清洗都不得改动 `text_raw` / `world_effects` / 世界状态。
#![forbid(unsafe_code)]

/// 显示格式化器：只影响 `text_display`，不触碰原文与效果提议。
pub trait DisplayFormatter: Send + Sync {
    fn format(&self, text_raw: &str) -> String;
}

/// M4 默认：恒等映射（`text_display = text_raw`）。
#[derive(Debug, Default, Clone, Copy)]
pub struct IdentityFormatter;

impl DisplayFormatter for IdentityFormatter {
    fn format(&self, text_raw: &str) -> String {
        text_raw.to_string()
    }
}

/// 保留的 FormatRule 占位（M4 不启用；后续里程碑接入显示正则）。
#[derive(Debug, Clone, Default)]
pub struct FormatRuleStub {
    pub enabled: bool,
}

impl DisplayFormatter for FormatRuleStub {
    fn format(&self, text_raw: &str) -> String {
        text_raw.to_string()
    }
}

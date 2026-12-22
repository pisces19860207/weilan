// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! L1 核心标签表（设计稿 §11.62 原文 15 个，不增不减）。
#![forbid(unsafe_code)]

use crate::error::{CharacterError, codes};

/// 设计稿 §11.62 的 15 个 L1 核心标签（按原文顺序）。
pub const L1_TAGS: [&str; 15] = [
    "薄肌",
    "肉壮",
    "软白",
    "精瘦",
    "露头",
    "包茎",
    "大龟头",
    "细长",
    "早泄",
    "久战",
    "软着流精",
    "一碰就湿",
    "爱玩马眼",
    "穿刺",
    "注射play",
];

/// L1 标签允许的个数范围（非空时）。
pub const L1_MIN_SELECTED: usize = 2;
pub const L1_MAX_SELECTED: usize = 4;

/// 是否为 15 个合法 L1 标签之一。
pub fn is_known_l1_tag(tag: &str) -> bool {
    L1_TAGS.contains(&tag)
}

/// 校验并规范化一组 L1 标签。
///
/// - 空列表 = 未设定，合法；
/// - 非空：去重后必须为 2–4 个（原文重复视为重复选择，返回 `DUPLICATE_L1_TAG`）；
/// - 每个标签必须属于 15 个合法标签，否则返回 `UNKNOWN_L1_TAG`。
pub fn validate_l1_tags(tags: &[String]) -> Result<Vec<String>, CharacterError> {
    if tags.is_empty() {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = Vec::with_capacity(tags.len());
    for raw in tags {
        let tag = raw.trim();
        if !is_known_l1_tag(tag) {
            return Err(CharacterError::new(
                codes::UNKNOWN_L1_TAG,
                format!("未知 L1 标签：{tag}"),
            ));
        }
        if out.iter().any(|existing| existing == tag) {
            return Err(CharacterError::new(
                codes::DUPLICATE_L1_TAG,
                format!("L1 标签重复：{tag}"),
            ));
        }
        out.push(tag.to_string());
    }
    if !(L1_MIN_SELECTED..=L1_MAX_SELECTED).contains(&out.len()) {
        return Err(CharacterError::new(
            codes::INVALID_L1_TAG_COUNT,
            format!(
                "L1 标签非空时必须选 {L1_MIN_SELECTED}–{L1_MAX_SELECTED} 个，实际 {}",
                out.len()
            ),
        ));
    }
    Ok(out)
}

/// 校验偏好侧的标签列表（`want_l1` / `bonus` / `exclude`）：
/// 每个标签必须属于 15 个合法 L1 标签，去重保序；空列表合法。
pub fn validate_preference_tags(
    field: &str,
    tags: &[String],
) -> Result<Vec<String>, CharacterError> {
    let mut out: Vec<String> = Vec::new();
    for raw in tags {
        let tag = raw.trim();
        if !is_known_l1_tag(tag) {
            return Err(CharacterError::new(
                codes::UNKNOWN_L1_TAG,
                format!("{field} 含未知 L1 标签：{tag}"),
            ));
        }
        if !out.iter().any(|existing| existing == tag) {
            out.push(tag.to_string());
        }
    }
    Ok(out)
}

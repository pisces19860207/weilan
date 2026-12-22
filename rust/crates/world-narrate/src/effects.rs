// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 模型输出解析：剥离保留标签，提取 `<world_effects>` 并通过自研 JSON 解析。
//!
//! 规则（设计稿 §11.63.4 / 派工单 §4.4）：
//! - 缺失标签 → `partial`、`effects=[]`（可按配置重试一次）；
//! - JSON 非法 / 结构非法 / 未闭合 → `failed`、`effects=[]`；
//! - `<world_effects>{}</world_effects>` 或 `{"ops":[]}` → `ok`、空 effects；
//! - 标签内接受：op 数组 `[{op,path,value}]`、`{"ops":[...]}`、单条 op 对象；
//! - 保留标签 `<world_state>` / `<world_effects>` / `<weilan_protocol>` 绝不进入正文显示。
#![forbid(unsafe_code)]

use world_core::json::parse_str;
use world_core::{Json, ParseStatus, WorldEffect};

/// 解析结果（对应一条候选的正文与效果提议）。
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedOutput {
    /// 叙事原文（已剥离保留标签）。
    pub text_raw: String,
    /// 初始显示文本（M4 等于 text_raw；FormatRule 显示清洗不在 M4 必做）。
    pub text_display: String,
    pub effects: Vec<WorldEffect>,
    pub parse_status: ParseStatus,
    /// 标签是否存在（便于调试/重试判断）。
    pub tag_present: bool,
    /// 解析失败/缺失的原因（简短中文，不进入正文）。
    pub note: Option<String>,
}

const RESERVED_TAGS: [&str; 3] = ["world_effects", "world_state", "weilan_protocol"];

fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    if from > haystack.len() || !haystack.is_char_boundary(from) {
        return None;
    }
    let lower_h = haystack[from..].to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    lower_h.find(&lower_n).map(|idx| from + idx)
}

/// 找到 `<tag>` 的开始位置与起始标签结束位置（`<tag>` 之后）。
fn find_open_ci(text: &str, tag: &str, from: usize) -> Option<(usize, usize)> {
    let needle = format!("<{tag}>");
    let start = find_ci(text, &needle, from)?;
    Some((start, start + needle.len()))
}

/// 找到 `</tag>` 的开始与结束位置。
fn find_close_ci(text: &str, tag: &str, from: usize) -> Option<(usize, usize)> {
    let needle = format!("</{tag}>");
    let start = find_ci(text, &needle, from)?;
    Some((start, start + needle.len()))
}

/// 提取最后一个 `<tag>...</tag>` 块：返回 (块内内容, 是否有未闭合标签)。
fn extract_last_block(text: &str, tag: &str) -> (Option<String>, bool) {
    let mut last_complete: Option<(usize, usize, String)> = None;
    let mut cursor = 0usize;
    while let Some((open_start, content_start)) = find_open_ci(text, tag, cursor) {
        if let Some((close_start, close_end)) = find_close_ci(text, tag, content_start) {
            last_complete = Some((
                open_start,
                close_end,
                text[content_start..close_start].to_string(),
            ));
            cursor = close_end;
        } else {
            // 遇到未闭合标签：从该位置截断，记录未闭合。
            let unclosed = last_complete
                .as_ref()
                .map(|(start, _, _)| *start > open_start)
                .unwrap_or(false);
            if unclosed {
                return (last_complete.map(|(_, _, c)| c), true);
            }
            return (last_complete.map(|(_, _, c)| c), true);
        }
    }
    (last_complete.map(|(_, _, c)| c), false)
}

/// 剥离所有保留标签（含属性、跨行、多个块、未闭合残段）。
pub fn strip_reserved_tags(text: &str) -> String {
    let mut out = text.to_string();
    for tag in RESERVED_TAGS {
        loop {
            // 也处理带属性的开标签，例如 <world_effects type="...">
            let open_pattern = format!("<{tag}");
            let Some(open_start) = find_ci(&out, &open_pattern, 0) else {
                break;
            };
            let after = &out[open_start + open_pattern.len()..];
            let Some(gt_rel) = after.find('>') else {
                // 未闭合开标签：截掉尾部残段。
                out.truncate(open_start);
                break;
            };
            let tag_end = open_start + open_pattern.len() + gt_rel + 1;
            if let Some((_, close_end)) = find_close_ci(&out, tag, tag_end) {
                let mut next = String::with_capacity(out.len());
                next.push_str(&out[..open_start]);
                next.push_str(&out[close_end..]);
                out = next;
            } else {
                // 无闭合标签：保留标签后的内容不是合法正文（解析层会标记 failed），直接截断残段。
                out.truncate(open_start);
                break;
            }
        }
    }
    out
}

fn parse_effects_body(body: &str) -> Result<Vec<WorldEffect>, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("world_effects 标签内容为空".to_string());
    }
    let json = parse_str(trimmed).map_err(|err| format!("world_effects JSON 非法：{err}"))?;
    parse_effects_json(&json)
}

fn parse_effects_json(json: &Json) -> Result<Vec<WorldEffect>, String> {
    match json {
        Json::Array(items) => parse_effect_list(items),
        Json::Object(map) => {
            if map.is_empty() {
                return Ok(Vec::new());
            }
            if let Some(ops) = map.get("ops") {
                match ops {
                    Json::Array(items) => return parse_effect_list(items),
                    _ => return Err("world_effects.ops 必须是数组".to_string()),
                }
            }
            if map.contains_key("op") || map.contains_key("path") {
                let effect = WorldEffect::from_json(json).map_err(|err| err.message)?;
                return Ok(vec![effect]);
            }
            if map.len() == 1 {
                // 兼容 {"effects":[...]} 形态。
                if let Some(Json::Array(items)) = map.get("effects") {
                    return parse_effect_list(items);
                }
            }
            Err("world_effects 对象结构无法识别（需要 ops 数组或空对象）".to_string())
        }
        Json::Null => Ok(Vec::new()),
        _ => Err("world_effects 必须是对象或数组".to_string()),
    }
}

fn parse_effect_list(items: &[Json]) -> Result<Vec<WorldEffect>, String> {
    let mut effects = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let effect = WorldEffect::from_json(item)
            .map_err(|err| format!("world_effects[{index}] 非法：{}", err.message))?;
        effects.push(effect);
    }
    Ok(effects)
}

/// 解析模型完整输出（正文 + `<world_effects>`）。
pub fn parse_model_output(raw: &str) -> ParsedOutput {
    let text_raw = strip_reserved_tags(raw).trim().to_string();
    let text_display = text_raw.clone();
    let (block, unclosed) = extract_last_block(raw, "world_effects");
    match (block, unclosed) {
        (_, true) => ParsedOutput {
            text_raw,
            text_display,
            effects: Vec::new(),
            parse_status: ParseStatus::Failed,
            tag_present: true,
            note: Some("world_effects 标签未闭合".to_string()),
        },
        (None, false) => {
            if text_raw.is_empty() {
                ParsedOutput {
                    text_raw,
                    text_display,
                    effects: Vec::new(),
                    parse_status: ParseStatus::Failed,
                    tag_present: false,
                    note: Some("模型输出为空".to_string()),
                }
            } else {
                ParsedOutput {
                    text_raw,
                    text_display,
                    effects: Vec::new(),
                    parse_status: ParseStatus::Partial,
                    tag_present: false,
                    note: Some("缺少 world_effects 标签".to_string()),
                }
            }
        }
        (Some(body), false) => match parse_effects_body(&body) {
            Ok(effects) => ParsedOutput {
                text_raw,
                text_display,
                effects,
                parse_status: ParseStatus::Ok,
                tag_present: true,
                note: None,
            },
            Err(note) => ParsedOutput {
                text_raw,
                text_display,
                effects: Vec::new(),
                parse_status: ParseStatus::Failed,
                tag_present: true,
                note: Some(note),
            },
        },
    }
}

/// 仅取正文（Impersonate 建议 / 显示清洗用；永远丢弃 effects）。
pub fn strip_to_text(raw: &str) -> String {
    strip_reserved_tags(raw).trim().to_string()
}

/// 格式不合规时的重试提醒（附在下一次请求末尾，不改协议本身）。
pub fn retry_reminder() -> &'static str {
    "上一轮回复未按输出契约给出合法的 <world_effects>{...}</world_effects>。请输出叙事正文，并在结尾严格附上 <world_effects>{\"ops\":[...]}</world_effects>；没有变化则输出 <world_effects>{}</world_effects>。"
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::EffectOp;

    #[test]
    fn parse_ok_with_ops_object_and_strips_tags() {
        let raw = "<world_state>{\"time\":\"x\"}</world_state>她推开门。\n<world_effects>{\"ops\":[{\"op\":\"replace\",\"path\":\"/world/time\",\"value\":\"子夜\"}]}</world_effects>";
        let parsed = parse_model_output(raw);
        assert_eq!(parsed.parse_status, ParseStatus::Ok);
        assert_eq!(parsed.text_raw, "她推开门。");
        assert_eq!(parsed.text_display, "她推开门。");
        assert_eq!(parsed.effects.len(), 1);
        assert_eq!(parsed.effects[0].op, EffectOp::Replace);
        assert_eq!(parsed.effects[0].path, "/world/time");
    }

    #[test]
    fn parse_empty_object_is_ok_no_effects() {
        let parsed = parse_model_output("正文<world_effects>{}</world_effects>");
        assert_eq!(parsed.parse_status, ParseStatus::Ok);
        assert!(parsed.effects.is_empty());
        assert_eq!(parsed.text_raw, "正文");
    }

    #[test]
    fn missing_tag_is_partial() {
        let parsed = parse_model_output("只有正文没有标签");
        assert_eq!(parsed.parse_status, ParseStatus::Partial);
        assert!(parsed.effects.is_empty());
        assert!(!parsed.tag_present);
    }

    #[test]
    fn invalid_json_is_failed_without_effects() {
        let parsed = parse_model_output("正文<world_effects>{not json}</world_effects>");
        assert_eq!(parsed.parse_status, ParseStatus::Failed);
        assert!(parsed.effects.is_empty());
        assert_eq!(parsed.text_raw, "正文");

        let bad_path = parse_model_output(
            "正文<world_effects>[{\"op\":\"replace\",\"path\":\"world/time\",\"value\":1}]</world_effects>",
        );
        assert_eq!(bad_path.parse_status, ParseStatus::Failed);
    }

    #[test]
    fn unclosed_tag_is_failed_and_not_in_text() {
        let parsed = parse_model_output("正文<world_effects>{\"ops\":[]}");
        assert_eq!(parsed.parse_status, ParseStatus::Failed);
        assert_eq!(parsed.text_raw, "正文");
        assert!(!parsed.text_raw.contains("world_effects"));
    }

    #[test]
    fn multiple_blocks_uses_last_and_strips_all() {
        let raw = "甲<world_effects>{}</world_effects>乙<world_effects>[{\"op\":\"add\",\"path\":\"/world/time\",\"value\":\"夜\"}]</world_effects>";
        let parsed = parse_model_output(raw);
        assert_eq!(parsed.parse_status, ParseStatus::Ok);
        assert_eq!(parsed.text_raw, "甲乙");
        assert_eq!(parsed.effects.len(), 1);
    }
}

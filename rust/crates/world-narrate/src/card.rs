// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 角色卡静态层与只读宏展开。
//!
//! 只支持静态只读宏与确定性运行时宏（时间/地点/关系阶段）；不执行 `{{setvar}}`、
//! `{{getvar}}`、`{{roll}}` 等可写/随机脚本 —— 一律剥离并记录，旧卡状态栏文本不会被
//! M4 当成状态来源。
#![forbid(unsafe_code)]

use crate::error::NarrateError;
use std::collections::BTreeMap;
use world_core::Json;

/// 角色卡静态字段（来自角色卡导入产物或夹具）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardStatic {
    pub card_id: String,
    pub name: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub mes_example: String,
    pub first_mes: String,
    pub system_prompt: Option<String>,
    pub post_history_instructions: Option<String>,
}

impl CardStatic {
    /// 从平面夹具 JSON 解析（字段名同静态层）。
    pub fn from_json(value: &Json) -> Result<Self, NarrateError> {
        let obj = value
            .as_object()
            .ok_or_else(|| NarrateError::validation("INVALID_CARD", "角色卡必须是对象"))?;
        let get_str = |key: &str| -> String {
            obj.get(key)
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string()
        };
        let opt_str = |key: &str| -> Option<String> {
            obj.get(key)
                .and_then(Json::as_str)
                .map(str::to_string)
                .filter(|s| !s.is_empty())
        };
        let name = get_str("name");
        if name.is_empty() {
            return Err(NarrateError::validation("INVALID_CARD", "角色卡缺少 name"));
        }
        Ok(Self {
            card_id: obj
                .get("card_id")
                .and_then(Json::as_str)
                .unwrap_or("card-fixture")
                .to_string(),
            name,
            description: get_str("description"),
            personality: get_str("personality"),
            scenario: get_str("scenario"),
            mes_example: get_str("mes_example"),
            first_mes: get_str("first_mes"),
            system_prompt: opt_str("system_prompt"),
            post_history_instructions: opt_str("post_history_instructions"),
        })
    }

    /// 从 world-card 导入产物（规范化实体卡 JSON）提取静态层。
    /// 兼容 `identity.name` + `sections.psychology.*` + `extra.static_layer` 结构。
    pub fn from_imported_card(value: &Json) -> Self {
        let text_at = |path: &[&str]| -> Option<String> {
            let mut cur = value;
            for key in path {
                cur = cur.get(key)?;
            }
            cur.as_str().map(str::to_string)
        };
        let static_layer = value
            .get("extra")
            .and_then(|v| v.get("static_layer"))
            .or_else(|| value.get("static_layer"));
        let static_text = |key: &str| -> String {
            static_layer
                .and_then(|v| v.get(key))
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string()
        };
        let first_non_empty = |candidates: &[&[&str]]| -> String {
            for path in candidates {
                if let Some(found) = text_at(path) {
                    if !found.is_empty() {
                        return found;
                    }
                }
            }
            String::new()
        };
        let card_id = value
            .get("card_id")
            .and_then(Json::as_str)
            .map(str::to_string)
            .or_else(|| text_at(&["identity", "card_id"]))
            .unwrap_or_else(|| "card-imported".to_string());
        let system_prompt = non_empty(static_text("system_prompt"));
        let post_history = non_empty(static_text("post_history_instructions"));
        Self {
            card_id,
            name: first_non_empty(&[&["name"], &["identity", "name"]]),
            description: first_non_empty(&[
                &["description"],
                &["psychology", "description"],
                &["sections", "description"],
                &["sections", "psychology", "description"],
                &["sections", "background", "description"],
            ]),
            personality: first_non_empty(&[
                &["personality"],
                &["psychology", "personality"],
                &["sections", "personality"],
                &["sections", "psychology", "personality"],
            ]),
            scenario: first_non_empty(&[
                &["scenario"],
                &["psychology", "scenario"],
                &["sections", "scenario"],
                &["sections", "psychology", "scenario"],
            ]),
            mes_example: {
                let s = static_text("mes_example");
                if s.is_empty() {
                    first_non_empty(&[&["mes_example"]])
                } else {
                    s
                }
            },
            first_mes: {
                let s = static_text("first_mes");
                if s.is_empty() {
                    first_non_empty(&[&["first_mes"]])
                } else {
                    s
                }
            },
            system_prompt,
            post_history_instructions: post_history,
        }
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

/// 被剥离的脚本/随机宏记录（进入预览 trace，便于核对旧卡没有执行脚本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrippedMacro {
    pub name: String,
    pub reason: &'static str,
    /// 出现位置：静态字段名 / `slot:main_prompt` / `slot:author_note` 等。
    pub origin: String,
}

/// 宏展开上下文（静态字段 + 确定性运行时字段）。
#[derive(Debug, Clone, Default)]
pub struct MacroContext {
    pub char_name: String,
    pub user_name: String,
    pub description: String,
    pub personality: String,
    pub scenario: String,
    pub mes_example: String,
    pub runtime: BTreeMap<String, String>,
}

/// 确定性运行时宏白名单（由世界模型状态切片提供，不执行任何脚本）。
pub const RUNTIME_MACROS: [&str; 3] = ["time", "location", "relationship_stage"];

/// 只读宏展开：已知静态/运行时宏替换；可写/随机/未知宏整体剥离并记录。
/// 展开结果不会二次扫描（防止卡内文本注入宏）。
pub fn expand_macros(
    text: &str,
    ctx: &MacroContext,
    origin: &str,
    stripped: &mut Vec<StrippedMacro>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            // 不闭合的 `{{` 原样保留，不触发任何脚本解释。
            out.push_str(&rest[start..]);
            return out;
        };
        let raw_name = &after_open[..end];
        let name = raw_name.trim();
        let (base, arg) = match name.split_once(':') {
            Some((base, arg)) => (base.trim(), Some(arg.trim())),
            None => (name, None),
        };
        let value: Option<String> = match base.to_ascii_lowercase().as_str() {
            "char" => Some(ctx.char_name.clone()),
            "user" => Some(ctx.user_name.clone()),
            "description" => Some(ctx.description.clone()),
            "personality" => Some(ctx.personality.clone()),
            "scenario" => Some(ctx.scenario.clone()),
            "mes_example" | "mesexample" => Some(ctx.mes_example.clone()),
            "time" | "location" | "relationship_stage" => ctx.runtime.get(base).cloned(),
            _ => None,
        };
        match value {
            Some(v) => out.push_str(&v),
            None => {
                let lower = base.to_ascii_lowercase();
                let reason = if matches!(
                    lower.as_str(),
                    "setvar"
                        | "getvar"
                        | "addvar"
                        | "setglobalvar"
                        | "getglobalvar"
                        | "setvarglobal"
                        | "getvarglobal"
                ) {
                    "writable_script"
                } else if matches!(
                    lower.as_str(),
                    "roll" | "random" | "pick" | "choose" | "rand"
                ) {
                    "random_script"
                } else if matches!(lower.as_str(), "//") {
                    "comment"
                } else {
                    "unknown_macro"
                };
                stripped.push(StrippedMacro {
                    name: arg
                        .map(|a| format!("{base}:{a}"))
                        .unwrap_or_else(|| base.to_string()),
                    reason,
                    origin: origin.to_string(),
                });
            }
        }
        rest = &after_open[end + 2..];
    }
    out.push_str(rest);
    out
}

/// 生成角色卡静态层文本（当前发言者；群聊按 `speaker_name` 切到对应卡）。
pub fn render_card_layer(
    card: &CardStatic,
    user_name: &str,
    speaker_name: Option<&str>,
    runtime: &BTreeMap<String, String>,
    stripped: &mut Vec<StrippedMacro>,
) -> String {
    let char_name = speaker_name.unwrap_or(&card.name);
    let ctx = MacroContext {
        char_name: char_name.to_string(),
        user_name: user_name.to_string(),
        description: card.description.clone(),
        personality: card.personality.clone(),
        scenario: card.scenario.clone(),
        mes_example: card.mes_example.clone(),
        runtime: runtime.clone(),
    };
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("[角色] {char_name}"));
    let mut push_section = |parts: &mut Vec<String>, title: &str, raw: &str, origin: &str| {
        if raw.trim().is_empty() {
            return;
        }
        let expanded = expand_macros(raw, &ctx, origin, stripped);
        let trimmed = expanded.trim();
        if !trimmed.is_empty() {
            parts.push(format!("[{title}]\n{trimmed}"));
        }
    };
    push_section(
        &mut parts,
        "角色描述",
        &card.description,
        "card.description",
    );
    push_section(&mut parts, "性格", &card.personality, "card.personality");
    push_section(&mut parts, "场景", &card.scenario, "card.scenario");
    push_section(
        &mut parts,
        "示例对话",
        &card.mes_example,
        "card.mes_example",
    );
    push_section(&mut parts, "开场白", &card.first_mes, "card.first_mes");
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_macros_expand_and_scripts_are_stripped_and_recorded() {
        let ctx = MacroContext {
            char_name: "玛蒂尔达".to_string(),
            user_name: "玩家".to_string(),
            description: "一位档案员".to_string(),
            personality: "冷静".to_string(),
            scenario: "冷雨夜".to_string(),
            mes_example: "示例".to_string(),
            runtime: BTreeMap::from([("time".to_string(), "子夜".to_string())]),
        };
        let mut stripped = Vec::new();
        let out = expand_macros(
            "{{char}}看向{{user}}。{{setvar::好感::1}}{{roll:1d6}}{{getvar::好感}}时间：{{time}} 未知：{{foo}}",
            &ctx,
            "slot:main_prompt",
            &mut stripped,
        );
        assert!(out.contains("玛蒂尔达看向玩家"));
        assert!(out.contains("时间：子夜"));
        assert!(!out.contains("setvar"));
        assert!(!out.contains("1d6"));
        assert!(!out.contains("好感"));
        assert!(!out.contains("{{foo}}"));
        assert_eq!(stripped.len(), 4);
        assert_eq!(stripped[0].reason, "writable_script");
        assert_eq!(stripped[1].reason, "random_script");
        assert_eq!(stripped[2].reason, "writable_script");
        assert_eq!(stripped[3].reason, "unknown_macro");
    }

    #[test]
    fn card_layer_does_not_reexpand_injected_macro_text() {
        let card = CardStatic {
            card_id: "c1".to_string(),
            name: "甲".to_string(),
            description: "描述里写着 {{char}} 与 {{roll:1d100}}".to_string(),
            ..CardStatic::default()
        };
        let mut stripped = Vec::new();
        let layer = render_card_layer(&card, "玩家", None, &BTreeMap::new(), &mut stripped);
        assert!(layer.contains("描述里写着 甲"));
        assert!(!layer.contains("{{char}}"));
        assert!(!layer.contains("roll"));
        assert_eq!(stripped.len(), 1);
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 网络平台制卡数据层：世界书导出 profile（WebPlatformBook）与变量四件（WebPlatformVars）。
//!
//! 本文件职责：网络平台世界书上限预检与外壳导出、变量四件检测/草稿/Handlebars 子集校验/规范化导出。
//! 口径：网络平台族只保留一份 profile，不按平台名分支；展示分组仅作字段保留，
//! 不参与 world-lore 运行逻辑；变量面板只做数据与校验，不生成 HTML、不触碰 App UI。
//! 依赖边界：std + world-core 自研 JSON；零第三方 crate。

use std::collections::BTreeMap;
use world_core::Json;

/// 网络平台世界书默认上限：族内最严档（1000 条 / 20000 字）。
pub const DEFAULT_MAX_ENTRIES: usize = 1000;
/// 网络平台世界书默认单条上限：族内最严档（1000 条 / 20000 字）。
pub const DEFAULT_MAX_VALUE_CHARS: usize = 20_000;
/// 网络平台族上限说明（不写平台专名；较宽档 2000 条 / 40000 字，本档默认取最严）。
pub const FAMILY_LIMITS_NOTE: &str =
    "网络平台族较宽档 2000 条/40000 字，本档默认取族内最严 1000 条/20000 字";

pub const KEY_MODEL_CONFIG: &str = "model_config";
pub const KEY_JSON: &str = "ai_variable_json";
pub const KEY_TEMPLATE: &str = "ai_variable_template";
pub const KEY_PROMPT: &str = "ai_variable_prompt";
pub const KEY_EXTEND: &str = "extend";
pub const KEY_ENABLED: &str = "ai_variable_enabled";

/// 网络平台世界书上限配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPlatformProfile {
    pub max_entries: usize,
    pub max_value_chars: usize,
}

impl Default for WebPlatformProfile {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
            max_value_chars: DEFAULT_MAX_VALUE_CHARS,
        }
    }
}

impl WebPlatformProfile {
    pub fn new(max_entries: usize, max_value_chars: usize) -> Result<Self, WebPlatformBookError> {
        if max_entries == 0 {
            return Err(WebPlatformBookError::InvalidLimit {
                field: "maxEntries",
                value: max_entries,
                message: "maxEntries 必须是正整数（给的是 0）".to_string(),
            });
        }
        if max_value_chars == 0 {
            return Err(WebPlatformBookError::InvalidLimit {
                field: "maxValueChars",
                value: max_value_chars,
                message: "maxValueChars 必须是正整数（给的是 0）".to_string(),
            });
        }
        Ok(Self {
            max_entries,
            max_value_chars,
        })
    }

    /// 按需覆盖上限；传 None 保留当前档位，显式 0 视为非法配置而不是回退默认值。
    pub fn with_limits(
        self,
        entries: Option<usize>,
        chars: Option<usize>,
    ) -> Result<Self, WebPlatformBookError> {
        Self::new(
            entries.unwrap_or(self.max_entries),
            chars.unwrap_or(self.max_value_chars),
        )
    }
}

/// 超限预检结果：同时给出数量/字数和超出的余量，调用方不得静默截断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPlatformLimitError {
    pub entry_count: usize,
    pub value_chars: usize,
    pub max_entries: usize,
    pub max_value_chars: usize,
    pub over_entries: usize,
    pub over_chars: usize,
    pub message: String,
}

impl WebPlatformLimitError {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("code", Json::from("LIMIT_EXCEEDED")),
            ("entry_count", Json::from(self.entry_count as u64)),
            ("value_chars", Json::from(self.value_chars as u64)),
            ("max_entries", Json::from(self.max_entries as u64)),
            ("max_value_chars", Json::from(self.max_value_chars as u64)),
            ("over_entries", Json::from(self.over_entries as u64)),
            ("over_chars", Json::from(self.over_chars as u64)),
            ("message", Json::from(self.message.clone())),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebPlatformBookError {
    InvalidLimit {
        field: &'static str,
        value: usize,
        message: String,
    },
    Precheck(WebPlatformLimitError),
    InvalidEntry {
        index: usize,
        message: String,
    },
    InvalidPackageFields {
        message: String,
    },
}

impl std::fmt::Display for WebPlatformBookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidLimit { message, .. } => f.write_str(message),
            Self::Precheck(err) => f.write_str(&err.message),
            Self::InvalidEntry { index, message } => write!(f, "条目[{index}] {message}"),
            Self::InvalidPackageFields { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for WebPlatformBookError {}

/// 网络平台世界书导出 profile：一份实现同时服务族内所有站点。
pub struct WebPlatformBook;

impl WebPlatformBook {
    /// 整包导出时允许写出的可选包字段白名单（未给或 null 的字段不写出）。
    pub const OPTIONAL_PACKAGE_FIELDS: &'static [&'static str] = &[
        "pre_text",
        "post_text",
        "pre_prompt",
        "opening_statement",
        "suggested_questions",
        "preset_chats",
        "category",
    ];

    /// 预检条目数与正文字符数；超限返回完整数量/明细，不做任何截断。
    pub fn precheck(
        entries: &[Json],
        profile: &WebPlatformProfile,
    ) -> Result<(), WebPlatformLimitError> {
        let entry_count = entries.len();
        let value_chars: usize = entries.iter().map(entry_text_chars).sum();
        if entry_count <= profile.max_entries && value_chars <= profile.max_value_chars {
            return Ok(());
        }
        let message = format!(
            "网络平台族上限不一致：{FAMILY_LIMITS_NOTE}；当前 {entry_count} 条/{value_chars} 字（本档预检 {} 条/{} 字）。超限不截断，已整次拒绝；要放宽请改上限配置。",
            profile.max_entries, profile.max_value_chars
        );
        Err(WebPlatformLimitError {
            entry_count,
            value_chars,
            max_entries: profile.max_entries,
            max_value_chars: profile.max_value_chars,
            over_entries: entry_count.saturating_sub(profile.max_entries),
            over_chars: value_chars.saturating_sub(profile.max_value_chars),
            message,
        })
    }

    /// 导出网络平台世界书：默认输出裸数组；`whole_package=true` 时输出包对象（可选包字段 + `world_book`）。
    /// 不补字段、不改条目内容，展示分组 `group` 与现有标准字段原样保留。
    pub fn export(
        entries: &[Json],
        whole_package: bool,
        package_fields: Option<&Json>,
        profile: &WebPlatformProfile,
    ) -> Result<String, WebPlatformBookError> {
        Self::precheck(entries, profile).map_err(WebPlatformBookError::Precheck)?;
        for (index, entry) in entries.iter().enumerate() {
            if !entry.is_object() {
                return Err(WebPlatformBookError::InvalidEntry {
                    index,
                    message: "必须是 JSON 对象".to_string(),
                });
            }
        }
        let array = Json::Array(entries.to_vec());
        let root = if !whole_package {
            array
        } else {
            let mut map = BTreeMap::new();
            if let Some(fields) = package_fields {
                let Some(obj) = fields.as_object() else {
                    return Err(WebPlatformBookError::InvalidPackageFields {
                        message: "package_fields 必须是 JSON 对象".to_string(),
                    });
                };
                for key in Self::OPTIONAL_PACKAGE_FIELDS {
                    if let Some(value) = obj.get(*key) {
                        if !value.is_null() {
                            map.insert((*key).to_string(), value.clone());
                        }
                    }
                }
            }
            map.insert("world_book".to_string(), array);
            Json::Object(map)
        };
        Ok(format!("{}\n", pretty_json(&root, 0)))
    }

    /// 从来源对象挑出白名单内且非 null 的可选包字段；空对象返回 None。
    pub fn package_fields_of(source: Option<&Json>) -> Option<Json> {
        let obj = source?.as_object()?;
        let mut map = BTreeMap::new();
        for key in Self::OPTIONAL_PACKAGE_FIELDS {
            if let Some(value) = obj.get(*key) {
                if !value.is_null() {
                    map.insert((*key).to_string(), value.clone());
                }
            }
        }
        if map.is_empty() {
            None
        } else {
            Some(Json::Object(map))
        }
    }
}

fn entry_text_chars(entry: &Json) -> usize {
    ["value", "content"]
        .iter()
        .find_map(|key| {
            entry
                .get(key)
                .and_then(Json::as_str)
                .map(|text| text.chars().count())
        })
        .unwrap_or(0)
}

fn pretty_json(value: &Json, level: usize) -> String {
    match value {
        Json::Array(items) => {
            if items.is_empty() {
                return "[]".to_string();
            }
            let pad = "  ".repeat(level + 1);
            let close = "  ".repeat(level);
            let body = items
                .iter()
                .map(|item| format!("{pad}{}", pretty_json(item, level + 1)))
                .collect::<Vec<_>>()
                .join(",\n");
            format!("[\n{body}\n{close}]")
        }
        Json::Object(map) => {
            if map.is_empty() {
                return "{}".to_string();
            }
            let pad = "  ".repeat(level + 1);
            let close = "  ".repeat(level);
            let body = map
                .iter()
                .map(|(key, item)| {
                    format!(
                        "{pad}{}: {}",
                        Json::String(key.clone()).to_json_string(),
                        pretty_json(item, level + 1)
                    )
                })
                .collect::<Vec<_>>()
                .join(",\n");
            format!("{{\n{body}\n{close}}}")
        }
        other => other.to_json_string(),
    }
}

/// 变量四件检测结果（`extend.ai_variable_enabled` 三态：开/关/未写）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarsDetection {
    pub has_json: bool,
    pub has_template: bool,
    pub has_prompt: bool,
    pub enabled: Option<bool>,
}

impl VarsDetection {
    pub fn uses_panel(&self) -> bool {
        self.has_json || self.has_template || self.has_prompt
    }

    pub fn switch_state(&self) -> &'static str {
        match self.enabled {
            Some(true) => "开",
            Some(false) => "关",
            None => "未写（缺省按关）",
        }
    }

    pub fn message(&self) -> String {
        if !self.uses_panel() {
            return "这张卡没有变量面板（model_config 下没有 ai_variable_* 三件）。".to_string();
        }
        let mut seen = Vec::new();
        if self.has_json {
            seen.push(KEY_JSON);
        }
        if self.has_template {
            seen.push(KEY_TEMPLATE);
        }
        if self.has_prompt {
            seen.push(KEY_PROMPT);
        }
        format!(
            "这张卡用了变量面板：见到 {}；总开关 extend.{KEY_ENABLED}={}。",
            seen.join("、"),
            self.switch_state()
        )
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("uses_panel", Json::from(self.uses_panel())),
            ("has_json", Json::from(self.has_json)),
            ("has_template", Json::from(self.has_template)),
            ("has_prompt", Json::from(self.has_prompt)),
            (
                "enabled",
                self.enabled.map(Json::from).unwrap_or(Json::Null),
            ),
            ("switch_state", Json::from(self.switch_state())),
            ("message", Json::from(self.message())),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebPlatformVarsError {
    pub message: String,
}

impl WebPlatformVarsError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for WebPlatformVarsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WebPlatformVarsError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarsDraft {
    pub skeleton_json: String,
    pub template: String,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarsExport {
    pub model_config: Json,
    pub notices: Vec<String>,
}

const SAFE_CSS: &str = ".fy-vars{font-family:sans-serif;font-size:12px;color:#333;background:#fafafa;border:1px solid #ddd;border-radius:8px;padding:8px;max-width:460px}\n.fy-vars .row{margin:2px 0;line-height:1.6}\n.fy-vars b{color:#111}";

const DEFAULT_PROMPT: &str = "每轮回复末尾，用一个独立的 ```json 代码块全量输出变量面板的当前状态。\n规则：\n1. 键名与结构逐字照抄 ai_variable_json 的骨架，不许新增、改名或删键；\n2. 数值只按剧情因果变化：无因不变，有因必变，不许凭空跳变；\n3. 面板是状态的唯一事实源：正文与面板冲突时以面板为准，下一轮修正正文；\n4. 数组字段按实际增删逐项维护，不丢项。";

/// 网络平台变量四件：`ai_variable_json` / `ai_variable_template` / `ai_variable_prompt` / `extend.ai_variable_enabled`。
pub struct WebPlatformVars;

impl WebPlatformVars {
    pub fn detect(card: &Json) -> VarsDetection {
        let model_config = card.get(KEY_MODEL_CONFIG).and_then(Json::as_object);
        let has_key = |key: &str| {
            model_config
                .map(|map| map.contains_key(key))
                .unwrap_or(false)
        };
        let enabled = model_config
            .and_then(|map| map.get(KEY_EXTEND))
            .and_then(Json::as_object)
            .and_then(|map| map.get(KEY_ENABLED))
            .and_then(Json::as_bool);
        VarsDetection {
            has_json: has_key(KEY_JSON),
            has_template: has_key(KEY_TEMPLATE),
            has_prompt: has_key(KEY_PROMPT),
            enabled,
        }
    }

    /// 按状态骨架生成默认皮肤与提示词，并自校验引用。
    pub fn draft(state: &Json) -> Result<VarsDraft, WebPlatformVarsError> {
        if !state.is_object() {
            return Err(WebPlatformVarsError::new(
                "ai_variable_json 不是合法 JSON 对象（数据骨架必须是对象，不是数组/标量/坏文本）",
            ));
        }
        let skeleton_json = pretty_json(state, 0);
        let keys = top_level_keys(&skeleton_json);
        let rows = keys
            .iter()
            .map(|key| {
                let is_array = state.get(key.as_str()).map(Json::is_array).unwrap_or(false);
                let value = if is_array {
                    format!("{{{{#each {key}}}}}{{{{this}}}}、{{{{/each}}}}")
                } else {
                    format!("{{{{{key}}}}}")
                };
                format!(
                    "<div class=\"row\"><b>{}：</b>{value}</div>\n",
                    escape_html(key)
                )
            })
            .collect::<Vec<_>>()
            .join("");
        let template =
            format!("<style>\n{SAFE_CSS}</style>\n<div class=\"fy-vars\">\n{rows}</div>");
        let prompt = DEFAULT_PROMPT.to_string();
        Self::validate(&skeleton_json, &template)?;
        Ok(VarsDraft {
            skeleton_json,
            template,
            prompt,
        })
    }

    /// 校验骨架 JSON 与皮肤模板引用：骨架必须是对象；模板引用必须全部存在于骨架中。
    pub fn validate(skeleton_json: &str, template: &str) -> Result<(), WebPlatformVarsError> {
        let skeleton = parse_skeleton(skeleton_json)?;
        require_known_refs(template, &skeleton)
    }

    /// 规范化导出变量四件：骨架恒校验；给了皮肤就校验引用；开关缺省/false 时不写出皮肤并给提示。
    pub fn export(
        skeleton_json: &str,
        template: Option<&str>,
        prompt: &str,
        enabled: Option<bool>,
    ) -> Result<VarsExport, WebPlatformVarsError> {
        let skeleton = parse_skeleton(skeleton_json)?;
        let skin = template.filter(|text| !text.trim().is_empty());
        if let Some(skin) = skin {
            require_known_refs(skin, &skeleton)?;
        }
        let mut notices = Vec::new();
        let mut on = enabled.unwrap_or(false);
        if on && skin.is_none() {
            on = false;
            notices.push(
                "要开面板请给皮肤：没给 ai_variable_template，总开关已按默认 false 处理。"
                    .to_string(),
            );
        } else if !on {
            notices.push(
                "要开面板请给皮肤：总开关缺省/false，本次导出不带皮肤（ai_variable_template 未写出）。"
                    .to_string(),
            );
        }
        let mut map = BTreeMap::new();
        map.insert(
            KEY_JSON.to_string(),
            Json::String(skeleton_json.to_string()),
        );
        map.insert(KEY_PROMPT.to_string(), Json::String(prompt.to_string()));
        map.insert(
            KEY_EXTEND.to_string(),
            Json::object(vec![(KEY_ENABLED, Json::from(on))]),
        );
        if on {
            if let Some(skin) = skin {
                map.insert(KEY_TEMPLATE.to_string(), Json::String(skin.to_string()));
            }
        }
        Ok(VarsExport {
            model_config: Json::Object(map),
            notices,
        })
    }
}

fn parse_skeleton(skeleton_json: &str) -> Result<Json, WebPlatformVarsError> {
    let skeleton = world_core::json::parse_str(skeleton_json).map_err(|_| {
        WebPlatformVarsError::new(
            "ai_variable_json 不是合法 JSON 对象（数据骨架必须是对象，不是数组/标量/坏文本）",
        )
    })?;
    if !skeleton.is_object() {
        return Err(WebPlatformVarsError::new(
            "ai_variable_json 不是合法 JSON 对象（数据骨架必须是对象，不是数组/标量/坏文本）",
        ));
    }
    Ok(skeleton)
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn top_level_keys(text: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0usize;
    skip_ws(bytes, &mut index);
    if bytes.get(index) != Some(&b'{') {
        return keys;
    }
    index += 1;
    loop {
        skip_ws(bytes, &mut index);
        match bytes.get(index) {
            None | Some(b'}') => break,
            Some(b'"') => {
                let Some((key, next)) = scan_json_string(text, index) else {
                    break;
                };
                keys.push(key);
                index = next;
            }
            _ => break,
        }
        skip_ws(bytes, &mut index);
        if bytes.get(index) != Some(&b':') {
            break;
        }
        index += 1;
        skip_ws(bytes, &mut index);
        if !skip_json_value(bytes, &mut index) {
            break;
        }
        skip_ws(bytes, &mut index);
        if bytes.get(index) == Some(&b',') {
            index += 1;
        } else {
            break;
        }
    }
    keys
}

fn skip_ws(bytes: &[u8], index: &mut usize) {
    while matches!(bytes.get(*index), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        *index += 1;
    }
}

fn scan_json_string(text: &str, start: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut index = start + 1;
    let mut escaped = false;
    while let Some(byte) = bytes.get(index) {
        if escaped {
            escaped = false;
        } else if *byte == b'\\' {
            escaped = true;
        } else if *byte == b'"' {
            let end = index + 1;
            let value = world_core::json::parse_str(&text[start..end]).ok()?;
            return value.as_str().map(|key| (key.to_string(), end));
        }
        index += 1;
    }
    None
}

fn skip_json_value(bytes: &[u8], index: &mut usize) -> bool {
    match bytes.get(*index) {
        None => false,
        Some(b'"') => {
            *index += 1;
            let mut escaped = false;
            while let Some(byte) = bytes.get(*index) {
                *index += 1;
                if escaped {
                    escaped = false;
                } else if *byte == b'\\' {
                    escaped = true;
                } else if *byte == b'"' {
                    return true;
                }
            }
            false
        }
        Some(b'{' | b'[') => {
            let mut depth = 0usize;
            let mut in_string = false;
            let mut escaped = false;
            while let Some(byte) = bytes.get(*index) {
                *index += 1;
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if *byte == b'\\' {
                        escaped = true;
                    } else if *byte == b'"' {
                        in_string = false;
                    }
                    continue;
                }
                match *byte {
                    b'"' => in_string = true,
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        Some(_) => {
            while let Some(byte) = bytes.get(*index) {
                if matches!(byte, b',' | b'}' | b']') {
                    break;
                }
                *index += 1;
            }
            true
        }
    }
}

#[derive(Debug, Clone)]
struct ScopeFrame {
    shape: Option<Json>,
    rebase: bool,
}

fn require_known_refs(template: &str, skeleton: &Json) -> Result<(), WebPlatformVarsError> {
    let mut unknown: Vec<String> = Vec::new();
    let mut contexts: Vec<ScopeFrame> = Vec::new();
    for body in mustache_bodies(template) {
        let body = body.trim();
        if body.is_empty()
            || body.starts_with('!')
            || body.starts_with('>')
            || body.starts_with('^')
        {
            continue;
        }
        if let Some(stripped) = body.strip_prefix('#') {
            let block = stripped.trim();
            let (helper, arg) = split_first_token(block);
            if matches!(helper, "each" | "with" | "if" | "unless") {
                if !arg.is_empty() {
                    check_expression(arg, skeleton, &contexts, &mut unknown);
                }
                if matches!(helper, "each" | "with") {
                    let shape = if arg.is_empty() {
                        None
                    } else {
                        resolve_shape(arg, skeleton, &contexts)
                    };
                    contexts.push(ScopeFrame {
                        shape,
                        rebase: helper == "with",
                    });
                }
            }
            continue;
        }
        if let Some(stripped) = body.strip_prefix('/') {
            let helper = stripped.trim();
            if matches!(helper, "each" | "with") {
                contexts.pop();
            }
            continue;
        }
        if body == "else" {
            continue;
        }
        if let Some(rest) = body.strip_prefix("else ") {
            check_expression(rest.trim(), skeleton, &contexts, &mut unknown);
            continue;
        }
        check_expression(body, skeleton, &contexts, &mut unknown);
    }
    if unknown.is_empty() {
        return Ok(());
    }
    Err(WebPlatformVarsError::new(format!(
        "模板引用了骨架里没有的字段：{}（共 {} 处；引用不存在字段 ⇒ 报错，不静默放行）",
        unknown.join("、"),
        unknown.len()
    )))
}

fn mustache_bodies(template: &str) -> Vec<String> {
    let chars: Vec<char> = template.chars().collect();
    let mut bodies = Vec::new();
    let mut index = 0usize;
    while index + 1 < chars.len() {
        if chars[index] == '{' && chars[index + 1] == '{' {
            let start = index + 2;
            let mut end = start;
            while end < chars.len() && chars[end] != '{' && chars[end] != '}' {
                end += 1;
            }
            if end + 1 < chars.len() && chars[end] == '}' && chars[end + 1] == '}' && end > start {
                bodies.push(chars[start..end].iter().collect());
                index = end + 2;
                continue;
            }
        }
        index += 1;
    }
    bodies
}

fn split_first_token(text: &str) -> (&str, &str) {
    match text.find(char::is_whitespace) {
        Some(pos) => (&text[..pos], text[pos..].trim()),
        None => (text, ""),
    }
}

fn check_expression(
    raw: &str,
    skeleton: &Json,
    contexts: &[ScopeFrame],
    unknown: &mut Vec<String>,
) {
    let mut rest = raw.to_string();
    for sub in subexpressions(raw) {
        let inner = &sub[1..sub.len() - 1];
        let tokens = tokenize(inner);
        for (index, token) in tokens.iter().enumerate() {
            if index == 0 || token.starts_with('"') {
                continue;
            }
            check_path_token(token, skeleton, contexts, unknown);
        }
        // 与参考实现一致：相同子表达式全部抹掉，避免重复计数。
        rest = rest.replace(&sub, " ");
    }
    rest = rest.replace(['(', ')'], " ");
    for token in tokenize(&rest) {
        if token.starts_with('"') {
            continue;
        }
        check_path_token(&token, skeleton, contexts, unknown);
    }
}

fn subexpressions(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '(' {
            let mut end = index + 1;
            while end < chars.len() && chars[end] != '(' && chars[end] != ')' {
                end += 1;
            }
            if end < chars.len() && chars[end] == ')' {
                found.push(chars[index..=end].iter().collect());
                index = end + 1;
                continue;
            }
        }
        index += 1;
    }
    found
}

fn tokenize(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index].is_whitespace() {
            index += 1;
            continue;
        }
        if chars[index] == '"' {
            let start = index;
            index += 1;
            while index < chars.len() && chars[index] != '"' {
                index += 1;
            }
            if index < chars.len() {
                index += 1;
            }
            tokens.push(chars[start..index].iter().collect());
        } else {
            let start = index;
            while index < chars.len() && !chars[index].is_whitespace() && chars[index] != '"' {
                index += 1;
            }
            tokens.push(chars[start..index].iter().collect());
        }
    }
    tokens
}

fn check_path_token(
    raw: &str,
    skeleton: &Json,
    contexts: &[ScopeFrame],
    unknown: &mut Vec<String>,
) {
    let token = raw.trim();
    if token.is_empty()
        || token == "this"
        || token == "."
        || token == "true"
        || token == "false"
        || token == "null"
        || token.starts_with('"')
        || token.parse::<f64>().is_ok()
        || token.starts_with('@')
        || token.starts_with("../")
    {
        return;
    }
    let stripped = token.strip_suffix(".length").unwrap_or(token);
    let (shape, path) = if let Some(path) = stripped.strip_prefix("this.") {
        let shape = match contexts.last() {
            Some(frame) => frame.shape.clone(),
            None => Some(skeleton.clone()),
        };
        (shape, path)
    } else {
        let mut base = Some(skeleton.clone());
        for frame in contexts.iter().rev() {
            if frame.rebase {
                base = frame.shape.clone();
                break;
            }
        }
        (base, stripped)
    };
    let Some(shape) = shape else {
        return;
    };
    let mut current = &shape;
    for segment in path.split('.') {
        let Some(map) = current.as_object() else {
            push_unknown(unknown, token);
            return;
        };
        match map.get(segment) {
            Some(next) => current = next,
            None => {
                push_unknown(unknown, token);
                return;
            }
        }
    }
}

fn push_unknown(unknown: &mut Vec<String>, token: &str) {
    let token = token.trim().to_string();
    if !unknown.iter().any(|seen| seen == &token) {
        unknown.push(token);
    }
}

fn resolve_shape(arg: &str, skeleton: &Json, contexts: &[ScopeFrame]) -> Option<Json> {
    let trimmed = arg.trim();
    if trimmed == "this" || trimmed == "." {
        return contexts.last().and_then(|frame| frame.shape.clone());
    }
    let stripped = trimmed.strip_suffix(".length").unwrap_or(trimmed);
    let value = if let Some(path) = stripped.strip_prefix("this.") {
        let base = contexts
            .last()
            .and_then(|frame| frame.shape.clone())
            .or_else(|| Some(skeleton.clone()))?;
        resolve_path(&base, path)
    } else {
        let mut base = skeleton.clone();
        for frame in contexts.iter().rev() {
            if frame.rebase {
                if let Some(shape) = &frame.shape {
                    base = shape.clone();
                }
                break;
            }
        }
        resolve_path(&base, stripped)
    };
    let value = value?;
    if value.is_object() {
        return Some(value);
    }
    if let Json::Array(items) = value {
        if let Some(first) = items.first() {
            if first.is_object() {
                return Some(first.clone());
            }
        }
    }
    None
}

fn resolve_path(root: &Json, path: &str) -> Option<Json> {
    let mut current = root;
    for segment in path.split('.') {
        let map = current.as_object()?;
        current = map.get(segment)?;
    }
    Some(current.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, value: &str, group: &str) -> Json {
        Json::object(vec![
            ("uid", Json::from(format!("uid-{key}"))),
            ("key", Json::from(key)),
            ("value", Json::from(value)),
            ("group", Json::from(group)),
            ("enable", Json::from(true)),
        ])
    }

    fn standard_entry(id: &str, group: Option<&str>) -> Json {
        let mut fields = vec![
            ("id", Json::from(id)),
            (
                "keys",
                Json::Array(vec![Json::from("雨夜"), Json::from("车站")]),
            ),
            ("aliases", Json::Array(vec![Json::from("末班车")])),
            ("keysecondary", Json::Array(vec![Json::from("站台")])),
            ("logic", Json::from("AND_ANY")),
            (
                "conditions",
                Json::object(vec![("enabled", Json::from(true))]),
            ),
            ("priority", Json::from(12i64)),
            ("content", Json::from("雨夜的末班车会晚点。")),
        ];
        if let Some(group) = group {
            fields.push(("group", Json::from(group)));
        }
        Json::object(fields)
    }

    #[test]
    fn export_default_is_bare_array_and_keeps_fields() {
        let entries = vec![entry("雨", "雨夜", "天气"), entry("站", "车站", "地点")];
        let text =
            WebPlatformBook::export(&entries, false, None, &WebPlatformProfile::default()).unwrap();
        assert!(text.trim_start().starts_with('['));
        let parsed = world_core::json::parse_str(&text).unwrap();
        let items = parsed.as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].get("key").and_then(Json::as_str), Some("雨"));
        assert_eq!(items[0].get("group").and_then(Json::as_str), Some("天气"));
        assert_eq!(items[0].get("enable").and_then(Json::as_bool), Some(true));
        assert_eq!(items[0].get("uid").and_then(Json::as_str), Some("uid-雨"));
    }

    #[test]
    fn export_whole_package_whitelists_fields_and_wraps_world_book() {
        let entries = vec![entry("雨", "雨夜", "天气")];
        let source = Json::object(vec![
            ("pre_text", Json::from("前情")),
            ("post_text", Json::from("尾声")),
            ("category", Json::from("悬疑")),
            ("unknown", Json::from("忽略")),
            ("opening_statement", Json::Null),
        ]);
        let fields = WebPlatformBook::package_fields_of(Some(&source)).unwrap();
        let text = WebPlatformBook::export(
            &entries,
            true,
            Some(&fields),
            &WebPlatformProfile::default(),
        )
        .unwrap();
        let parsed = world_core::json::parse_str(&text).unwrap();
        assert_eq!(parsed.get("pre_text").and_then(Json::as_str), Some("前情"));
        assert_eq!(parsed.get("post_text").and_then(Json::as_str), Some("尾声"));
        assert_eq!(parsed.get("category").and_then(Json::as_str), Some("悬疑"));
        assert!(parsed.get("unknown").is_none());
        assert!(parsed.get("opening_statement").is_none());
        let world_book = parsed.get("world_book").and_then(Json::as_array).unwrap();
        assert_eq!(world_book.len(), 1);
    }

    #[test]
    fn package_fields_of_ignores_null_and_returns_none_when_empty() {
        let source = Json::object(vec![("pre_text", Json::Null), ("unknown", Json::from("x"))]);
        assert!(WebPlatformBook::package_fields_of(Some(&source)).is_none());
        assert!(WebPlatformBook::package_fields_of(None).is_none());
    }

    #[test]
    fn precheck_uses_strictest_default_limits_and_reports_counts() {
        let ok = vec![entry("a", &"字".repeat(20_000), "组")];
        assert!(WebPlatformBook::precheck(&ok, &WebPlatformProfile::default()).is_ok());

        let over = vec![
            entry("a", &"字".repeat(20_000), "组"),
            entry("b", "多", "组"),
        ];
        let err = WebPlatformBook::precheck(&over, &WebPlatformProfile::default()).unwrap_err();
        assert_eq!(err.entry_count, 2);
        assert_eq!(err.value_chars, 20_001);
        assert_eq!(err.max_entries, 1000);
        assert_eq!(err.max_value_chars, 20_000);
        assert_eq!(err.over_entries, 0);
        assert_eq!(err.over_chars, 1);
        assert!(err.message.contains("网络平台族上限不一致"));
        assert!(err.message.contains("2000 条/40000 字"));
        assert!(err.message.contains("当前 2 条/20001 字"));
        assert!(err.message.contains("超限不截断"));
        let detail = err.to_json();
        assert_eq!(
            detail.get("code").and_then(Json::as_str),
            Some("LIMIT_EXCEEDED")
        );
        assert_eq!(detail.get("over_chars").and_then(Json::as_u64), Some(1));
    }

    #[test]
    fn precheck_rejects_too_many_entries_without_truncation() {
        let entries = (0..1001)
            .map(|index| entry(&format!("k{index}"), "字", "组"))
            .collect::<Vec<_>>();
        let err = WebPlatformBook::precheck(&entries, &WebPlatformProfile::default()).unwrap_err();
        assert_eq!(err.entry_count, 1001);
        assert_eq!(err.over_entries, 1);
        assert!(err.message.contains("当前 1001 条/1001 字"));
        let result = WebPlatformBook::export(&entries, false, None, &WebPlatformProfile::default());
        assert!(matches!(result, Err(WebPlatformBookError::Precheck(_))));
    }

    #[test]
    fn profile_allows_override_and_rejects_non_positive() {
        let profile = WebPlatformProfile::default()
            .with_limits(Some(2), Some(10))
            .unwrap();
        let entries = vec![entry("a", "12345", "组"), entry("b", "123456", "组")];
        let err = WebPlatformBook::precheck(&entries, &profile).unwrap_err();
        assert_eq!(err.over_chars, 1);
        assert_eq!(err.max_value_chars, 10);
        assert!(entries.len() <= WebPlatformProfile::default().max_entries);

        let zero_entries = WebPlatformProfile::new(0, 20_000).unwrap_err();
        assert!(zero_entries.to_string().contains("maxEntries 必须是正整数"));
        let zero_chars = WebPlatformProfile::new(1000, 0).unwrap_err();
        assert!(
            zero_chars
                .to_string()
                .contains("maxValueChars 必须是正整数")
        );
    }

    #[test]
    fn export_rejects_non_object_entries() {
        let entries = vec![Json::from("坏条目")];
        let err = WebPlatformBook::export(&entries, false, None, &WebPlatformProfile::default())
            .unwrap_err();
        assert!(matches!(
            err,
            WebPlatformBookError::InvalidEntry { index: 0, .. }
        ));
    }

    #[test]
    fn standard_entry_group_and_fields_survive_export_and_import_round_trip() {
        let entries = vec![standard_entry("e1", Some("人物"))];
        let text =
            WebPlatformBook::export(&entries, false, None, &WebPlatformProfile::default()).unwrap();
        let exported = world_core::json::parse_str(&text).unwrap();
        let book =
            crate::import_lorebook_value(&Json::object(vec![("entries", exported)])).unwrap();
        let parsed = world_lore::parse_lorebook(&book.lorebooks[0]).unwrap();
        let saved = parsed.entries.first().unwrap();
        assert_eq!(saved.group.as_deref(), Some("人物"));
        assert_eq!(saved.inclusion_group, None);
        assert_eq!(saved.keys, vec!["雨夜", "车站"]);
        assert_eq!(saved.aliases, vec!["末班车"]);
        assert_eq!(saved.keysecondary, vec!["站台"]);
        assert_eq!(saved.logic, world_lore::SecondaryLogic::AndAny);
        assert_eq!(saved.priority, 12);
        assert_eq!(saved.content, "雨夜的末班车会晚点。");
    }

    fn vars_card_with(fields: Vec<(&str, Json)>) -> Json {
        let model_config = Json::object(fields);
        Json::object(vec![(KEY_MODEL_CONFIG, model_config)])
    }

    #[test]
    fn detect_reads_four_pieces_and_switch_states() {
        let none = WebPlatformVars::detect(&Json::object(Vec::new()));
        assert!(!none.uses_panel());
        assert!(none.message().contains("没有变量面板"));

        let card = Json::object(vec![(
            KEY_MODEL_CONFIG,
            Json::object(vec![
                (KEY_JSON, Json::from("{\"a\":1}")),
                (KEY_TEMPLATE, Json::from("<div>{{a}}</div>")),
                (KEY_PROMPT, Json::from("提示")),
                (
                    KEY_EXTEND,
                    Json::object(vec![(KEY_ENABLED, Json::from(true))]),
                ),
            ]),
        )]);
        let detected = WebPlatformVars::detect(&card);
        assert!(detected.has_json && detected.has_template && detected.has_prompt);
        assert_eq!(detected.enabled, Some(true));
        assert!(
            detected
                .message()
                .contains("总开关 extend.ai_variable_enabled=开")
        );

        let off = WebPlatformVars::detect(&vars_card_with(vec![
            (KEY_JSON, Json::from("{}")),
            (
                KEY_EXTEND,
                Json::object(vec![(KEY_ENABLED, Json::from(false))]),
            ),
        ]));
        assert_eq!(off.enabled, Some(false));
        let missing = WebPlatformVars::detect(&vars_card_with(vec![(KEY_JSON, Json::from("{}"))]));
        assert_eq!(missing.enabled, None);
        assert!(missing.message().contains("未写（缺省按关）"));
    }

    #[test]
    fn draft_follows_skeleton_key_order_and_self_validates() {
        let state = Json::object(vec![
            ("name", Json::from("阿岚")),
            ("tags", Json::Array(vec![Json::from("雨夜")])),
            ("mood", Json::from("平静")),
        ]);
        let draft = WebPlatformVars::draft(&state).unwrap();
        assert!(draft.skeleton_json.contains("\"mood\""));
        assert!(!draft.skeleton_json.contains(":root"));
        assert!(draft.template.contains("<style>"));
        assert!(draft.template.contains(".fy-vars"));
        assert!(!draft.template.contains(":root"));
        let mood = draft.template.find("mood").unwrap();
        let name = draft.template.find("name").unwrap();
        let tags = draft.template.find("tags").unwrap();
        assert!(mood < name && name < tags);
        assert!(draft.template.contains("{{#each tags}}{{this}}、{{/each}}"));
        assert!(draft.template.contains("<div class=\"row\"><b>"));
        assert!(draft.prompt.contains("ai_variable_json"));
        assert!(draft.prompt.contains("```json"));
        assert!(WebPlatformVars::validate(&draft.skeleton_json, &draft.template).is_ok());
    }

    #[test]
    fn validate_rejects_bad_skeleton_and_unknown_fields() {
        let bad = WebPlatformVars::validate("[]", "<div>{{a}}</div>").unwrap_err();
        assert!(bad.message.contains("ai_variable_json 不是合法 JSON 对象"));
        let broken = WebPlatformVars::validate("not json", "<div>{{a}}</div>").unwrap_err();
        assert!(broken.message.contains("不是合法 JSON 对象"));

        let skeleton = "{\"name\":\"阿岚\",\"nested\":{\"age\":18}}";
        let err = WebPlatformVars::validate(
            skeleton,
            "<p>{{name}}</p><p>{{missing}}</p><p>{{missing}}</p><p>{{nested.gone}}</p>",
        )
        .unwrap_err();
        assert!(err.message.contains("missing"));
        assert!(err.message.contains("nested.gone"));
        assert!(err.message.contains("（共 2 处"));
    }

    #[test]
    fn validate_handles_blocks_scopes_literals_and_helpers() {
        let skeleton = "{\"name\":\"阿岚\",\"tags\":[\"雨夜\"],\"empty\":[],\"user\":{\"age\":18}}";
        let ok = concat!(
            "{{#if name}}{{name}}{{else}}{{name}}{{/if}}",
            "{{#unless empty}}{{name}}{{/unless}}",
            "{{#each tags}}{{this}}{{@index}}{{../name}}{{/each}}",
            "{{#each empty}}{{this.x}}{{/each}}",
            "{{#with user}}{{age}}{{/with}}",
            "{{name.length}}{{#if (eq name \"x\")}}{{name}}{{/if}}"
        );
        assert!(WebPlatformVars::validate(skeleton, ok).is_ok());

        let err = WebPlatformVars::validate(
            "{\"tags\":[],\"user\":{\"age\":18}}",
            "{{#each tags}}{{bad}}{{/each}}",
        )
        .unwrap_err();
        // 空数组元素 shape=null ⇒ this.* 跳过；裸字段仍按根骨架检查。
        assert!(err.message.contains("bad"));

        let err2 = WebPlatformVars::validate(
            "{\"tags\":[{\"name\":\"a\"}]}",
            "{{#each tags}}{{this.name}}{{gone}}{{/each}}",
        )
        .unwrap_err();
        assert!(err2.message.contains("gone"));
        assert!(!err2.message.contains("name"));
    }

    #[test]
    fn export_switch_matrix_and_notices() {
        let skeleton = "{\"name\":\"阿岚\"}";
        let template = "<p>{{name}}</p>";

        let off = WebPlatformVars::export(skeleton, Some(template), "提示", None).unwrap();
        assert!(!off.model_config.get(KEY_TEMPLATE).is_some());
        assert_eq!(
            off.model_config
                .get(KEY_EXTEND)
                .and_then(|value| value.get(KEY_ENABLED))
                .and_then(Json::as_bool),
            Some(false)
        );
        assert!(off.notices[0].contains("本次导出不带皮肤"));

        let on_without_skin = WebPlatformVars::export(skeleton, None, "提示", Some(true)).unwrap();
        assert_eq!(
            on_without_skin
                .model_config
                .get(KEY_EXTEND)
                .and_then(|value| value.get(KEY_ENABLED))
                .and_then(Json::as_bool),
            Some(false)
        );
        assert!(on_without_skin.notices[0].contains("没给 ai_variable_template"));

        let on = WebPlatformVars::export(skeleton, Some(template), "提示", Some(true)).unwrap();
        assert!(on.notices.is_empty());
        assert_eq!(
            on.model_config.get(KEY_TEMPLATE).and_then(Json::as_str),
            Some(template)
        );
        assert_eq!(
            on.model_config
                .get(KEY_EXTEND)
                .and_then(|value| value.get(KEY_ENABLED))
                .and_then(Json::as_bool),
            Some(true)
        );

        let invalid =
            WebPlatformVars::export(skeleton, Some("<p>{{missing}}</p>"), "提示", Some(false))
                .unwrap_err();
        assert!(invalid.message.contains("missing"));
    }

    #[test]
    fn draft_then_export_then_detect_chain() {
        let state = Json::object(vec![
            ("name", Json::from("阿岚")),
            ("tags", Json::Array(vec![Json::from("雨夜")])),
        ]);
        let draft = WebPlatformVars::draft(&state).unwrap();
        let exported = WebPlatformVars::export(
            &draft.skeleton_json,
            Some(&draft.template),
            &draft.prompt,
            Some(true),
        )
        .unwrap();
        let card = Json::object(vec![(KEY_MODEL_CONFIG, exported.model_config)]);
        let detected = WebPlatformVars::detect(&card);
        assert!(detected.has_json && detected.has_template && detected.has_prompt);
        assert_eq!(detected.enabled, Some(true));
    }
}

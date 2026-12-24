// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 网络平台 HTML 配置器导入向导（S9）：只读抽取表单层字段表、Persona 草稿与变量绑定校验。
//!
//! 本文件职责：解析给定 HTML 文本（不抓外链、不改原文件），抽 `input/select/textarea/checkbox`
//! 与组合控件（chips / 列表 / 卡片），保留 `generatePreview` 类固定文本模板与预设数据表，
//! 丢弃其余 JS UI 外壳并逐项写报告；把字段分成 Persona/body_profile 映射建议与配置器字段表；
//! 对照 `WebPlatformVars` 四件与字段表做只读绑定校验（missing / undefined / unused / type_mismatch）。
//! 口径：原 HTML 原样只读；输出只是草稿 + 字段表 + 报告，必须人过目再导入，不写存档；
//! 不做通用 HTML 编辑器、审美模板库或 App UI；零第三方 crate，HTML/JS 解析全部自研。
//! 依赖边界：std + world-core 自研 JSON + 本 crate `web_platform`（仅复用四件检测/校验，不改其契约）。

use crate::web_platform::{
    KEY_ENABLED, KEY_EXTEND, KEY_JSON, KEY_PROMPT, KEY_TEMPLATE, WebPlatformVars,
};
use std::collections::{BTreeMap, BTreeSet};
use world_core::Json;

pub const FORMAT: &str = "web-configurator-import";
pub const SCHEMA_VERSION: u64 = 1;

const GROUP_NONE: &str = "未分组";
const MAX_NESTING: usize = 256;
const MAX_WARNINGS: usize = 500;

const FOUR_PIECES: [&str; 4] = [
    KEY_JSON,
    KEY_TEMPLATE,
    KEY_PROMPT,
    "extend.ai_variable_enabled",
];

const KNOWN_INPUT_TYPES: &[&str] = &[
    "text",
    "number",
    "range",
    "checkbox",
    "radio",
    "hidden",
    "email",
    "tel",
    "url",
    "date",
    "time",
    "datetime-local",
    "month",
    "week",
    "color",
    "file",
    "search",
    "password",
    "button",
    "submit",
    "reset",
    "image",
];

const FIELD_RECOGNIZED_ATTRS: &[&str] = &[
    "id",
    "name",
    "type",
    "value",
    "placeholder",
    "required",
    "min",
    "max",
    "minlength",
    "maxlength",
    "step",
    "pattern",
    "checked",
    "disabled",
    "readonly",
    "multiple",
    "selected",
    "rows",
    "cols",
    "wrap",
    "accept",
    "autocomplete",
    "inputmode",
    "for",
    "class",
    "style",
    "aria-label",
    "aria-required",
    "aria-describedby",
    "aria-labelledby",
    "title",
    "size",
    "maxlength",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebConfiguratorError {
    pub message: String,
}

impl WebConfiguratorError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for WebConfiguratorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WebConfiguratorError {}

#[derive(Debug, Clone)]
struct Attr {
    name: String,
    value: String,
}

#[derive(Debug, Clone)]
struct Node {
    tag: String,
    attrs: Vec<Attr>,
    text: String,
    raw: Option<String>,
    offset: usize,
    end_offset: usize,
    content_offset: usize,
    line: usize,
    children: Vec<Node>,
}

impl Node {
    fn new(tag: &str, line: usize, offset: usize) -> Self {
        Self {
            tag: tag.to_string(),
            attrs: Vec::new(),
            text: String::new(),
            raw: None,
            offset,
            end_offset: offset,
            content_offset: offset,
            line,
            children: Vec::new(),
        }
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|attr| attr.name == name)
            .map(|attr| attr.value.as_str())
    }

    fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|attr| attr.name == name)
    }

    fn is_element(&self) -> bool {
        self.tag != "#root" && self.tag != "#text"
    }
}

#[derive(Debug, Clone)]
struct Warning {
    code: String,
    message: String,
    offset: usize,
    line: usize,
}

impl Warning {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("code", Json::from(self.code.clone())),
            ("message", Json::from(self.message.clone())),
            ("offset", Json::from(self.offset as u64)),
            ("line", Json::from(self.line as u64)),
        ])
    }
}

#[derive(Debug, Clone)]
struct ParsedHtml {
    root: Node,
    warnings: Vec<Warning>,
}

fn line_starts(html: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (index, byte) in html.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn line_at(starts: &[usize], offset: usize) -> usize {
    match starts.binary_search(&offset) {
        Ok(index) => index + 1,
        Err(index) => index,
    }
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'&' {
            let ch = text[index..].chars().next().unwrap_or('&');
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        let rest = &text[index..];
        let Some(semi_rel) = rest.find(';').filter(|pos| *pos <= 16) else {
            out.push('&');
            index += 1;
            continue;
        };
        let entity = &rest[1..semi_rel];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
        } else {
            out.push('&');
        }
        index += semi_rel + 1;
    }
    out
}

fn push_warning(
    warnings: &mut Vec<Warning>,
    starts: &[usize],
    code: &str,
    message: impl Into<String>,
    offset: usize,
) {
    if warnings.len() >= MAX_WARNINGS {
        return;
    }
    warnings.push(Warning {
        code: code.to_string(),
        message: message.into(),
        offset,
        line: line_at(starts, offset),
    });
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_raw_text_tag(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "textarea" | "title")
}

fn find_raw_close(html: &str, from: usize, tag: &str) -> Option<usize> {
    let hay = html.as_bytes();
    let needle = format!("</{tag}");
    let needle_bytes = needle.as_bytes();
    let mut pos = from;
    while pos + needle_bytes.len() <= hay.len() {
        if hay[pos] == b'<' && hay[pos + 1] == b'/' {
            let mut matched = true;
            for (offset, expected) in needle_bytes.iter().enumerate() {
                if hay[pos + offset].to_ascii_lowercase() != *expected {
                    matched = false;
                    break;
                }
            }
            if matched {
                let next = pos + needle_bytes.len();
                if next >= hay.len()
                    || hay[next] == b'>'
                    || hay[next].is_ascii_whitespace()
                    || hay[next] == b'/'
                {
                    return Some(pos);
                }
            }
        }
        pos += 1;
    }
    None
}

fn parse_html(html: &str) -> ParsedHtml {
    let starts = line_starts(html);
    let mut warnings = Vec::new();
    let bytes = html.as_bytes();
    let mut root = Node::new("#root", 1, 0);
    root.end_offset = html.len();
    let mut stack: Vec<Node> = vec![root];
    let mut pos = 0usize;

    while pos < bytes.len() {
        let next_lt = bytes[pos..]
            .iter()
            .position(|byte| *byte == b'<')
            .map(|rel| pos + rel);
        let Some(lt) = next_lt else {
            let text = decode_entities(&html[pos..]);
            let mut node = Node::new("#text", line_at(&starts, pos), pos);
            node.text = text;
            node.end_offset = html.len();
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
            break;
        };
        if lt > pos {
            let text = decode_entities(&html[pos..lt]);
            let mut node = Node::new("#text", line_at(&starts, pos), pos);
            node.text = text;
            node.end_offset = lt;
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
            pos = lt;
        }
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos] != b'<' {
            let ch_len = html[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            pos += ch_len;
            continue;
        }

        if html[pos..].starts_with("<!--") {
            if let Some(rel_end) = html[pos + 4..].find("-->") {
                pos = pos + 4 + rel_end + 3;
            } else {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNCLOSED_COMMENT",
                    "HTML 注释未闭合，已吞到文件末尾",
                    pos,
                );
                pos = bytes.len();
            }
            continue;
        }
        if html[pos..].starts_with("<![CDATA[") {
            if let Some(rel_end) = html[pos + 9..].find("]]>") {
                pos = pos + 9 + rel_end + 3;
            } else {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNCLOSED_CDATA",
                    "CDATA 段未闭合",
                    pos,
                );
                pos = bytes.len();
            }
            continue;
        }
        if html[pos..].starts_with("<!") || html[pos..].starts_with("<?") {
            if let Some(rel_gt) = html[pos..].find('>') {
                pos += rel_gt + 1;
            } else {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNCLOSED_DECLARATION",
                    "声明标签未闭合",
                    pos,
                );
                pos = bytes.len();
            }
            continue;
        }
        if pos + 1 >= bytes.len()
            || (!bytes[pos + 1].is_ascii_alphabetic() && bytes[pos + 1] != b'/')
        {
            let ch_len = html[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            let mut node = Node::new("#text", line_at(&starts, pos), pos);
            node.text = "<".to_string();
            node.end_offset = pos + ch_len;
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
            pos += ch_len;
            continue;
        }

        if bytes[pos + 1] == b'/' {
            let close_start = pos;
            let mut cursor = pos + 2;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let name_start = cursor;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric()
                    || matches!(bytes[cursor], b'-' | b'_' | b':'))
            {
                cursor += 1;
            }
            let tag = html[name_start..cursor].to_ascii_lowercase();
            if let Some(rel_gt) = html[cursor..].find('>') {
                pos = cursor + rel_gt + 1;
            } else {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNCLOSED_TAG",
                    format!("结束标签 </{tag} 未闭合"),
                    close_start,
                );
                pos = bytes.len();
            }
            if tag.is_empty() {
                continue;
            }
            if let Some(match_index) = stack
                .iter()
                .rposition(|node| node.is_element() && node.tag == tag)
            {
                while stack.len() > match_index {
                    if let Some(mut done) = stack.pop() {
                        done.end_offset = pos;
                        if let Some(parent) = stack.last_mut() {
                            parent.children.push(done);
                        }
                    }
                }
            } else if !matches!(
                tag.as_str(),
                "p" | "li" | "tr" | "td" | "th" | "option" | "optgroup" | "dt" | "dd"
            ) {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNMATCHED_END_TAG",
                    format!("未见对应开始标签的结束标签 </{tag}>"),
                    close_start,
                );
            }
            continue;
        }

        // 开始标签
        let tag_start = pos;
        let line = line_at(&starts, tag_start);
        let mut cursor = pos + 1;
        let name_start = cursor;
        while cursor < bytes.len()
            && (bytes[cursor].is_ascii_alphanumeric()
                || matches!(bytes[cursor], b'-' | b'_' | b':'))
        {
            cursor += 1;
        }
        let tag = html[name_start..cursor].to_ascii_lowercase();
        let mut attrs: Vec<Attr> = Vec::new();
        let mut self_closing = false;
        let mut closed = false;
        while cursor < bytes.len() {
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor >= bytes.len() {
                break;
            }
            if bytes[cursor] == b'>' {
                cursor += 1;
                closed = true;
                break;
            }
            if bytes[cursor] == b'/' && cursor + 1 < bytes.len() && bytes[cursor + 1] == b'>' {
                self_closing = true;
                cursor += 2;
                closed = true;
                break;
            }
            if bytes[cursor] == b'/' {
                cursor += 1;
                continue;
            }
            let attr_start = cursor;
            while cursor < bytes.len()
                && !bytes[cursor].is_ascii_whitespace()
                && !matches!(bytes[cursor], b'=' | b'>' | b'/')
            {
                cursor += 1;
            }
            if cursor == attr_start {
                cursor += 1;
                continue;
            }
            let attr_name = html[attr_start..cursor].to_ascii_lowercase();
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            let mut attr_value = String::new();
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'') {
                    let quote = bytes[cursor];
                    cursor += 1;
                    let value_start = cursor;
                    while cursor < bytes.len() && bytes[cursor] != quote {
                        cursor += 1;
                    }
                    attr_value = decode_entities(&html[value_start..cursor]);
                    if cursor < bytes.len() {
                        cursor += 1;
                    } else {
                        push_warning(
                            &mut warnings,
                            &starts,
                            "UNCLOSED_ATTRIBUTE_QUOTE",
                            format!("属性 {attr_name} 的引号未闭合"),
                            attr_start,
                        );
                    }
                } else {
                    let value_start = cursor;
                    while cursor < bytes.len()
                        && !bytes[cursor].is_ascii_whitespace()
                        && !matches!(bytes[cursor], b'>')
                    {
                        cursor += 1;
                    }
                    attr_value = decode_entities(&html[value_start..cursor]);
                }
            }
            if !attrs.iter().any(|attr| attr.name == attr_name) {
                attrs.push(Attr {
                    name: attr_name,
                    value: attr_value,
                });
            }
        }
        if !closed {
            push_warning(
                &mut warnings,
                &starts,
                "UNCLOSED_TAG",
                format!("开始标签 <{tag} 未闭合"),
                tag_start,
            );
        }
        pos = cursor;

        let mut node = Node::new(&tag, line, tag_start);
        node.attrs = attrs;
        node.content_offset = pos;
        node.end_offset = pos;

        if is_raw_text_tag(&tag) && !self_closing {
            if let Some(close_at) = find_raw_close(html, pos, &tag) {
                let raw = html[pos..close_at].to_string();
                node.raw = Some(raw);
                if let Some(rel_gt) = html[close_at..].find('>') {
                    pos = close_at + rel_gt + 1;
                } else {
                    pos = bytes.len();
                }
                node.end_offset = pos;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            } else {
                push_warning(
                    &mut warnings,
                    &starts,
                    "UNCLOSED_RAW_TEXT",
                    format!("<{tag}> 原始文本未闭合"),
                    tag_start,
                );
                node.raw = Some(html[pos..].to_string());
                pos = bytes.len();
                node.end_offset = pos;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            }
            continue;
        }

        if is_void_tag(&tag) || self_closing {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
            continue;
        }
        if stack.len() >= MAX_NESTING {
            push_warning(
                &mut warnings,
                &starts,
                "MAX_NESTING_EXCEEDED",
                format!("HTML 嵌套超过 {MAX_NESTING} 层，后续子节点按叶子处理"),
                tag_start,
            );
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
            continue;
        }
        stack.push(node);
    }

    while stack.len() > 1 {
        if let Some(mut done) = stack.pop() {
            done.end_offset = html.len();
            if let Some(parent) = stack.last_mut() {
                parent.children.push(done);
            }
        }
    }
    if let Some(mut root_node) = stack.pop() {
        root_node.end_offset = html.len();
        ParsedHtml {
            root: root_node,
            warnings,
        }
    } else {
        ParsedHtml {
            root: Node::new("#root", 1, 0),
            warnings,
        }
    }
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn node_text(node: &Node) -> String {
    let mut pieces = Vec::new();
    let mut stack: Vec<&Node> = vec![node];
    while let Some(current) = stack.pop() {
        if current.tag == "script" || current.tag == "style" {
            continue;
        }
        if current.tag == "#text" {
            if !current.text.is_empty() {
                pieces.push(current.text.clone());
            }
            continue;
        }
        if let Some(raw) = &current.raw {
            if current.tag == "textarea" || current.tag == "title" {
                pieces.push(decode_entities(raw));
            }
            continue;
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    normalize_ws(&pieces.join(" "))
}

fn label_text(node: &Node) -> String {
    let mut pieces = Vec::new();
    let mut stack: Vec<&Node> = vec![node];
    while let Some(current) = stack.pop() {
        if current.tag == "script"
            || current.tag == "style"
            || current.tag == "input"
            || current.tag == "select"
            || current.tag == "textarea"
            || current.tag == "button"
        {
            continue;
        }
        if current.is_element()
            && node_attr_blob(current)
                .split_whitespace()
                .any(|token| matches!(token, "required" | "asterisk"))
        {
            continue;
        }
        if current.tag == "#text" {
            if !current.text.is_empty() {
                pieces.push(current.text.clone());
            }
            continue;
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    normalize_ws(&pieces.join(" "))
}

fn label_has_required_marker(node: &Node) -> bool {
    if node.is_element() {
        if node.has_attr("data-required")
            || node
                .attr("aria-required")
                .is_some_and(|value| value.eq_ignore_ascii_case("true"))
            || node_attr_blob(node)
                .split_whitespace()
                .any(|token| matches!(token, "required" | "asterisk" | "req"))
        {
            return true;
        }
        if node
            .attr("class")
            .is_some_and(|value| value.to_ascii_lowercase().contains("required"))
        {
            return true;
        }
    }
    node.children.iter().any(label_has_required_marker)
}

fn collect_implicit_labels(
    node: &Node,
    inherited: Option<&(String, bool)>,
    labels_by_offset: &mut BTreeMap<usize, String>,
    required_by_offset: &mut BTreeMap<usize, bool>,
) {
    let mut current: Option<(String, bool)> = inherited.cloned();
    for child in &node.children {
        if child.tag == "#text" {
            continue;
        }
        if child.tag == "label" {
            let has_for = child
                .attr("for")
                .map(str::trim)
                .is_some_and(|value| !value.is_empty());
            if !has_for {
                let text = label_text(child);
                if !text.is_empty() {
                    current = Some((text, label_has_required_marker(child)));
                }
            }
            // 包裹式 label 内的控件已由 collect_labels 处理。
            continue;
        }
        if matches!(child.tag.as_str(), "input" | "select" | "textarea") {
            if let Some((label, required)) = &current {
                labels_by_offset
                    .entry(child.offset)
                    .or_insert_with(|| label.clone());
                if *required {
                    required_by_offset.insert(child.offset, true);
                }
            }
            current = None;
            continue;
        }
        if child.tag == "script" || child.tag == "style" {
            continue;
        }
        collect_implicit_labels(
            child,
            current.as_ref(),
            labels_by_offset,
            required_by_offset,
        );
    }
}

fn direct_child<'a>(node: &'a Node, tag: &str) -> Option<&'a Node> {
    node.children.iter().find(|child| child.tag == tag)
}

fn is_heading_tag(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

#[derive(Debug, Clone)]
struct OptionDraft {
    value: String,
    label: String,
    name: Option<String>,
    description: Option<String>,
    group: Option<String>,
    selected: bool,
    extra: BTreeMap<String, String>,
    offset: usize,
    line: usize,
}

impl OptionDraft {
    fn to_json(&self) -> Json {
        let extra = self
            .extra
            .iter()
            .map(|(key, value)| (key.clone(), Json::from(value.clone())))
            .collect();
        Json::object(vec![
            ("value", Json::from(self.value.clone())),
            ("label", Json::from(self.label.clone())),
            ("name", opt_str_json(self.name.as_deref())),
            ("description", opt_str_json(self.description.as_deref())),
            ("group", opt_str_json(self.group.as_deref())),
            ("selected", Json::from(self.selected)),
            ("extra", Json::Object(extra)),
            ("offset", Json::from(self.offset as u64)),
            ("line", Json::from(self.line as u64)),
        ])
    }
}

#[derive(Debug, Clone)]
struct Mapping {
    target: String,
    confidence: String,
    matched_by: String,
    matched_token: String,
    reason: String,
}

#[derive(Debug, Clone)]
struct FieldDraft {
    key: String,
    id: String,
    name: String,
    label: String,
    kind: String,
    input_type: String,
    required: bool,
    options: Vec<OptionDraft>,
    default_value: Json,
    user_value: Json,
    value_source: String,
    group: String,
    min: Option<Json>,
    max: Option<Json>,
    step: Option<Json>,
    min_length: Option<u64>,
    max_length: Option<u64>,
    pattern: Option<String>,
    placeholder: Option<String>,
    multiple: bool,
    readonly: bool,
    disabled: bool,
    source_tag: String,
    offset: usize,
    line: usize,
    extra_attrs: BTreeMap<String, String>,
    mapping: Option<Mapping>,
}

impl FieldDraft {
    fn to_json(&self) -> Json {
        let extra = self
            .extra_attrs
            .iter()
            .map(|(key, value)| (key.clone(), Json::from(value.clone())))
            .collect();
        let options = self
            .options
            .iter()
            .map(OptionDraft::to_json)
            .collect::<Vec<_>>();
        let mapping_target = self
            .mapping
            .as_ref()
            .map(|mapping| Json::from(mapping.target.clone()))
            .unwrap_or(Json::Null);
        let mapping_confidence = self
            .mapping
            .as_ref()
            .map(|mapping| Json::from(mapping.confidence.clone()))
            .unwrap_or(Json::Null);
        Json::object(vec![
            ("key", Json::from(self.key.clone())),
            ("id", Json::from(self.id.clone())),
            ("name", Json::from(self.name.clone())),
            ("label", Json::from(self.label.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("type", Json::from(self.input_type.clone())),
            ("required", Json::from(self.required)),
            ("multiple", Json::from(self.multiple)),
            ("readonly", Json::from(self.readonly)),
            ("disabled", Json::from(self.disabled)),
            ("options", Json::Array(options)),
            ("default_value", self.default_value.clone()),
            ("user_value", self.user_value.clone()),
            ("value_source", Json::from(self.value_source.clone())),
            ("group", Json::from(self.group.clone())),
            ("min", self.min.clone().unwrap_or(Json::Null)),
            ("max", self.max.clone().unwrap_or(Json::Null)),
            ("step", self.step.clone().unwrap_or(Json::Null)),
            (
                "min_length",
                self.min_length.map(Json::from).unwrap_or(Json::Null),
            ),
            (
                "max_length",
                self.max_length.map(Json::from).unwrap_or(Json::Null),
            ),
            ("pattern", opt_str_json(self.pattern.as_deref())),
            ("placeholder", opt_str_json(self.placeholder.as_deref())),
            ("mapping_target", mapping_target),
            ("mapping_confidence", mapping_confidence),
            (
                "source",
                Json::object(vec![
                    ("tag", Json::from(self.source_tag.clone())),
                    ("offset", Json::from(self.offset as u64)),
                    ("line", Json::from(self.line as u64)),
                ]),
            ),
            ("extra_attrs", Json::Object(extra)),
        ])
    }
}

fn opt_str_json(value: Option<&str>) -> Json {
    value
        .map(|text| Json::from(text.to_string()))
        .unwrap_or(Json::Null)
}

fn attr_first<'a>(node: &'a Node, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| node.attr(name))
        .filter(|value| !value.trim().is_empty())
}

fn scalar_json(raw: &str) -> Json {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Json::Null;
    }
    if let Ok(number) = trimmed.parse::<i64>() {
        return Json::from(number);
    }
    if let Ok(number) = trimmed.parse::<f64>() {
        if let Some(value) = Json::from_f64(number) {
            return value;
        }
    }
    Json::from(trimmed.to_string())
}

fn parse_u64_attr(node: &Node, name: &str) -> Option<u64> {
    node.attr(name)
        .and_then(|value| value.trim().parse::<u64>().ok())
}

fn default_input_value(input_type: &str, node: &Node) -> Json {
    match input_type {
        "checkbox" => Json::from(
            node.has_attr("checked")
                && !node
                    .attr("checked")
                    .is_some_and(|value| value.eq_ignore_ascii_case("false")),
        ),
        "button" | "submit" | "reset" => Json::from(node.attr("value").unwrap_or("").to_string()),
        "number" | "range" => match node.attr("value") {
            Some(value) if !value.trim().is_empty() => scalar_json(value),
            _ => Json::Null,
        },
        _ => Json::from(node.attr("value").unwrap_or("").to_string()),
    }
}

fn meaningful_default(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(_) => true,
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}

fn extra_attrs_for(node: &Node) -> BTreeMap<String, String> {
    let mut extra = BTreeMap::new();
    for attr in &node.attrs {
        if FIELD_RECOGNIZED_ATTRS.contains(&attr.name.as_str()) {
            continue;
        }
        if attr.name.starts_with("on") {
            continue;
        }
        if attr.name.starts_with("data-")
            || !matches!(
                attr.name.as_str(),
                "role" | "tabindex" | "contenteditable" | "lang" | "dir"
            )
        {
            extra.insert(attr.name.clone(), attr.value.clone());
        }
    }
    extra
}

fn node_attr_text(node: &Node, names: &[&str]) -> Option<String> {
    attr_first(node, names).map(normalize_ws)
}

fn collect_labels(
    node: &Node,
    by_id: &mut BTreeMap<String, String>,
    by_offset: &mut BTreeMap<usize, String>,
) {
    if node.tag == "label" {
        let text = label_text(node);
        if !text.is_empty() {
            if let Some(for_id) = node.attr("for").map(str::trim).filter(|id| !id.is_empty()) {
                by_id
                    .entry(for_id.to_string())
                    .or_insert_with(|| text.clone());
            }
            let mut controls: Vec<&Node> = Vec::new();
            collect_controls(node, &mut controls);
            let first = controls
                .iter()
                .find(|control| {
                    !(control.tag == "input"
                        && control
                            .attr("type")
                            .map(|ty| ty.eq_ignore_ascii_case("hidden"))
                            .unwrap_or(false))
                })
                .copied()
                .or_else(|| controls.first().copied());
            if let Some(control) = first {
                by_offset
                    .entry(control.offset)
                    .or_insert_with(|| text.clone());
                if let Some(id) = control
                    .attr("id")
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                {
                    by_id.entry(id.to_string()).or_insert(text);
                }
            }
        }
    }
    for child in &node.children {
        collect_labels(child, by_id, by_offset);
    }
}

fn collect_controls<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    for child in &node.children {
        if matches!(child.tag.as_str(), "input" | "select" | "textarea") {
            out.push(child);
        }
        if child.tag != "script" && child.tag != "style" {
            collect_controls(child, out);
        }
    }
}

fn collect_dom_ids(node: &Node, ids: &mut BTreeSet<String>) {
    if node.is_element() {
        if let Some(id) = node.attr("id").map(str::trim).filter(|id| !id.is_empty()) {
            ids.insert(id.to_string());
        }
    }
    for child in &node.children {
        collect_dom_ids(child, ids);
    }
}

struct FieldWalk {
    labels_by_id: BTreeMap<String, String>,
    labels_by_offset: BTreeMap<usize, String>,
    required_by_offset: BTreeMap<usize, bool>,
    fields: Vec<FieldDraft>,
    unknown_fields: Vec<Json>,
    seq: usize,
    input_total: usize,
    select_total: usize,
    textarea_total: usize,
}

impl FieldWalk {
    fn resolve_label(&self, node: &Node, id: &str, name: &str) -> String {
        if !id.is_empty() {
            if let Some(label) = self.labels_by_id.get(id) {
                return label.clone();
            }
        }
        if let Some(label) = self.labels_by_offset.get(&node.offset) {
            return label.clone();
        }
        if let Some(label) = node_attr_text(node, &["aria-label", "title", "placeholder"]) {
            return label;
        }
        if !name.is_empty() {
            return name.to_string();
        }
        String::new()
    }

    fn is_required(&self, node: &Node) -> bool {
        node.has_attr("required")
            || node
                .attr("aria-required")
                .is_some_and(|value| value.eq_ignore_ascii_case("true"))
            || self.required_by_offset.contains_key(&node.offset)
    }
}

fn group_for_node(node: &Node) -> Option<String> {
    if node.tag == "fieldset" {
        if let Some(legend) = direct_child(node, "legend") {
            let text = node_text(legend);
            if !text.is_empty() {
                return Some(text);
            }
        }
    }
    if is_heading_tag(&node.tag) {
        let text = node_text(node);
        if !text.is_empty() {
            return Some(text);
        }
    }
    if !matches!(
        node.tag.as_str(),
        "input" | "select" | "textarea" | "option" | "optgroup"
    ) {
        let explicit = node_attr_text(
            node,
            &[
                "data-group-title",
                "data-group-label",
                "data-group",
                "data-section",
                "data-step-title",
                "data-field-group",
            ],
        );
        if let Some(value) = explicit {
            return Some(value);
        }
        let class_id = format!(
            "{} {}",
            node.attr("id").unwrap_or(""),
            node.attr("class").unwrap_or("")
        )
        .to_ascii_lowercase();
        if node.tag == "section"
            || class_id.contains("step")
            || class_id.contains("section")
            || class_id.contains("panel")
            || class_id.contains("page")
        {
            for child in &node.children {
                if is_heading_tag(&child.tag) {
                    let text = node_text(child);
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
            if let Some(step) = node
                .attr("data-step")
                .map(str::trim)
                .filter(|v| !v.is_empty())
            {
                return Some(format!("步骤 {step}"));
            }
        }
        if let Some(aria_label) = node_attr_text(node, &["aria-label"]) {
            if matches!(node.tag.as_str(), "section" | "fieldset") {
                return Some(aria_label);
            }
        }
    }
    None
}

fn collect_select_options(node: &Node, group: Option<&str>, out: &mut Vec<OptionDraft>) {
    for child in &node.children {
        match child.tag.as_str() {
            "option" => {
                let label = node_text(child);
                let value = child
                    .attr("value")
                    .map(str::to_string)
                    .unwrap_or_else(|| label.clone());
                let mut extra = BTreeMap::new();
                for attr in &child.attrs {
                    if !matches!(
                        attr.name.as_str(),
                        "value" | "selected" | "disabled" | "label" | "class" | "style"
                    ) && !attr.name.starts_with("data-")
                    {
                        extra.insert(attr.name.clone(), attr.value.clone());
                    }
                }
                out.push(OptionDraft {
                    value,
                    label,
                    name: None,
                    description: None,
                    group: group.map(str::to_string),
                    selected: child.has_attr("selected"),
                    extra,
                    offset: child.offset,
                    line: child.line,
                });
            }
            "optgroup" => {
                let group_label = node_attr_text(child, &["label"]);
                collect_select_options(child, group_label.as_deref(), out);
            }
            _ => collect_select_options(child, group, out),
        }
    }
}

fn extract_input_field(node: &Node, group: &str, walk: &mut FieldWalk) -> FieldDraft {
    walk.input_total += 1;
    walk.seq += 1;
    let input_type = node
        .attr("type")
        .map(str::trim)
        .filter(|ty| !ty.is_empty())
        .unwrap_or("text")
        .to_ascii_lowercase();
    let id = node.attr("id").map(str::trim).unwrap_or("").to_string();
    let name = node.attr("name").map(str::trim).unwrap_or("").to_string();
    let key = if !id.is_empty() {
        id.clone()
    } else if !name.is_empty() {
        name.clone()
    } else {
        format!("field_{}", walk.seq)
    };
    let label = walk.resolve_label(node, &id, &name);
    let checkbox = input_type == "checkbox";
    let default_value = default_input_value(&input_type, node);
    let value_source = if meaningful_default(&default_value) {
        "html_default"
    } else {
        "html_empty"
    };
    let user_value = if meaningful_default(&default_value) {
        default_value.clone()
    } else {
        Json::Null
    };
    let kind = if checkbox { "checkbox" } else { "input" }.to_string();
    let required = walk.is_required(node);
    if !KNOWN_INPUT_TYPES.contains(&input_type.as_str()) {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("unknown_input_type")),
            ("field_key", Json::from(key.clone())),
            ("type", Json::from(input_type.clone())),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from(format!("未识别的 input type：{input_type}，已按原样保留")),
            ),
        ]));
    }
    if id.is_empty() && name.is_empty() {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("missing_identifier")),
            ("field_key", Json::from(key.clone())),
            ("tag", Json::from("input")),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from("表单控件缺少 id 与 name，已生成临时 key，需人工确认"),
            ),
        ]));
    }
    if input_type == "file" {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("file_input")),
            ("field_key", Json::from(key.clone())),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from("file 类型输入无法从 HTML 文本抽默认值，仅保留字段定义"),
            ),
        ]));
    }
    FieldDraft {
        key,
        id,
        name,
        label,
        kind,
        input_type: input_type.clone(),
        required,
        options: Vec::new(),
        default_value,
        user_value,
        value_source: value_source.to_string(),
        group: group.to_string(),
        min: node.attr("min").map(scalar_json),
        max: node.attr("max").map(scalar_json),
        step: node.attr("step").map(scalar_json),
        min_length: parse_u64_attr(node, "minlength"),
        max_length: parse_u64_attr(node, "maxlength"),
        pattern: node.attr("pattern").map(str::to_string),
        placeholder: node.attr("placeholder").map(str::to_string),
        multiple: node.has_attr("multiple"),
        readonly: node.has_attr("readonly"),
        disabled: node.has_attr("disabled"),
        source_tag: "input".to_string(),
        offset: node.offset,
        line: node.line,
        extra_attrs: extra_attrs_for(node),
        mapping: None,
    }
}

fn extract_select_field(node: &Node, group: &str, walk: &mut FieldWalk) -> FieldDraft {
    walk.select_total += 1;
    walk.seq += 1;
    let id = node.attr("id").map(str::trim).unwrap_or("").to_string();
    let name = node.attr("name").map(str::trim).unwrap_or("").to_string();
    let key = if !id.is_empty() {
        id.clone()
    } else if !name.is_empty() {
        name.clone()
    } else {
        format!("field_{}", walk.seq)
    };
    let label = walk.resolve_label(node, &id, &name);
    let mut options = Vec::new();
    collect_select_options(node, None, &mut options);
    let selected = options
        .iter()
        .find(|option| option.selected)
        .map(|option| option.value.clone());
    let default_value = selected
        .or_else(|| options.first().map(|option| option.value.clone()))
        .map(Json::from)
        .unwrap_or_else(|| Json::from(""));
    let value_source = if meaningful_default(&default_value) {
        "html_default"
    } else {
        "html_empty"
    };
    let user_value = if meaningful_default(&default_value) {
        default_value.clone()
    } else {
        Json::Null
    };
    if id.is_empty() && name.is_empty() {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("missing_identifier")),
            ("field_key", Json::from(key.clone())),
            ("tag", Json::from("select")),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from("表单控件缺少 id 与 name，已生成临时 key，需人工确认"),
            ),
        ]));
    }
    FieldDraft {
        key,
        id,
        name,
        label,
        kind: "select".to_string(),
        input_type: "select".to_string(),
        required: walk.is_required(node),
        options,
        default_value,
        user_value,
        value_source: value_source.to_string(),
        group: group.to_string(),
        min: None,
        max: None,
        step: None,
        min_length: None,
        max_length: None,
        pattern: None,
        placeholder: None,
        multiple: node.has_attr("multiple"),
        readonly: false,
        disabled: node.has_attr("disabled"),
        source_tag: "select".to_string(),
        offset: node.offset,
        line: node.line,
        extra_attrs: extra_attrs_for(node),
        mapping: None,
    }
}

fn extract_textarea_field(node: &Node, group: &str, walk: &mut FieldWalk) -> FieldDraft {
    walk.textarea_total += 1;
    walk.seq += 1;
    let id = node.attr("id").map(str::trim).unwrap_or("").to_string();
    let name = node.attr("name").map(str::trim).unwrap_or("").to_string();
    let key = if !id.is_empty() {
        id.clone()
    } else if !name.is_empty() {
        name.clone()
    } else {
        format!("field_{}", walk.seq)
    };
    let label = walk.resolve_label(node, &id, &name);
    let default_text = node
        .raw
        .as_deref()
        .map(decode_entities)
        .unwrap_or_default()
        .trim()
        .to_string();
    let default_value = Json::from(default_text.clone());
    let value_source = if default_text.is_empty() {
        "html_empty"
    } else {
        "html_default"
    };
    let user_value = if default_text.is_empty() {
        Json::Null
    } else {
        default_value.clone()
    };
    if id.is_empty() && name.is_empty() {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("missing_identifier")),
            ("field_key", Json::from(key.clone())),
            ("tag", Json::from("textarea")),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from("表单控件缺少 id 与 name，已生成临时 key，需人工确认"),
            ),
        ]));
    }
    FieldDraft {
        key,
        id,
        name,
        label,
        kind: "textarea".to_string(),
        input_type: "textarea".to_string(),
        required: walk.is_required(node),
        options: Vec::new(),
        default_value,
        user_value,
        value_source: value_source.to_string(),
        group: group.to_string(),
        min: None,
        max: None,
        step: None,
        min_length: parse_u64_attr(node, "minlength"),
        max_length: parse_u64_attr(node, "maxlength"),
        pattern: None,
        placeholder: node.attr("placeholder").map(str::to_string),
        multiple: false,
        readonly: node.has_attr("readonly"),
        disabled: node.has_attr("disabled"),
        source_tag: "textarea".to_string(),
        offset: node.offset,
        line: node.line,
        extra_attrs: extra_attrs_for(node),
        mapping: None,
    }
}

fn process_field_node(node: &Node, group: &str, walk: &mut FieldWalk) {
    let field = match node.tag.as_str() {
        "input" => Some(extract_input_field(node, group, walk)),
        "select" => Some(extract_select_field(node, group, walk)),
        "textarea" => Some(extract_textarea_field(node, group, walk)),
        _ => None,
    };
    if let Some(field) = field {
        walk.fields.push(field);
    }
}

fn walk_fields(node: &Node, inherited_group: &str, walk: &mut FieldWalk) {
    let mut current_group = inherited_group.to_string();
    for child in &node.children {
        if child.tag == "#text" {
            continue;
        }
        if is_heading_tag(&child.tag) {
            let text = node_text(child);
            if !text.is_empty() {
                current_group = text;
                continue;
            }
        }
        if let Some(group) = group_for_node(child) {
            let is_container = !matches!(
                child.tag.as_str(),
                "input" | "select" | "textarea" | "option" | "optgroup" | "legend"
            );
            if is_container {
                walk_fields(child, &group, walk);
                continue;
            }
        }
        process_field_node(child, &current_group, walk);
        if child.tag != "script" && child.tag != "style" {
            walk_fields(child, &current_group, walk);
        }
    }
}

#[derive(Debug, Clone)]
struct CompositeCandidate<'a> {
    node: &'a Node,
    group: String,
    label_hint: Option<String>,
    required_hint: bool,
    options: Vec<OptionDraft>,
}

fn composite_signal(node: &Node) -> Option<String> {
    let combined = format!(
        "{} {} {} {} {} {}",
        node.attr("id").unwrap_or(""),
        node.attr("class").unwrap_or(""),
        node.attr("data-group").unwrap_or(""),
        node.attr("data-section").unwrap_or(""),
        node.attr("data-control").unwrap_or(""),
        node.attr("aria-label").unwrap_or("")
    )
    .to_ascii_lowercase();
    for keyword in [
        "chip",
        "tag",
        "trait",
        "personality",
        "性格",
        "标签",
        "skill",
        "relic",
        "oddit",
        "item-list",
        "items-list",
        "奇物",
        "技能",
        "origin",
        "eventcard",
        "event-card",
        "event-card",
        "events",
        "story",
        "stories",
        "起源",
        "事件卡",
        "序列能力",
        "talent",
        "perk",
    ] {
        if combined.contains(keyword) {
            return Some(keyword.to_string());
        }
    }
    None
}

fn has_skip_container_token(node: &Node) -> bool {
    let combined = format!(
        "{} {}",
        node.attr("id").unwrap_or(""),
        node.attr("class").unwrap_or("")
    )
    .to_ascii_lowercase();
    [
        "toolbar",
        "action-bar",
        "button-row",
        "stepper",
        "step-actions",
        "modal",
        "toast",
        "progress",
        "preview-actions",
        "nav",
    ]
    .iter()
    .any(|token| combined.contains(token))
}

fn contains_blocking_native_controls(node: &Node) -> bool {
    let mut stack: Vec<&Node> = node.children.iter().rev().collect();
    while let Some(current) = stack.pop() {
        if current.tag == "textarea" || current.tag == "select" {
            return true;
        }
        if current.tag == "input" {
            let input_type = current
                .attr("type")
                .map(str::trim)
                .filter(|ty| !ty.is_empty())
                .unwrap_or("text")
                .to_ascii_lowercase();
            if !matches!(input_type.as_str(), "hidden" | "radio" | "checkbox") {
                return true;
            }
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    false
}

fn node_attr_blob(node: &Node) -> String {
    format!(
        "{} {}",
        node.attr("id").unwrap_or(""),
        node.attr("class").unwrap_or("")
    )
    .to_ascii_lowercase()
}

fn is_ui_action_button(node: &Node) -> bool {
    if node.tag != "button" || node.attr("data-value").is_some() {
        return false;
    }
    let text = node_text(node);
    if text.is_empty() || text.chars().count() > 16 {
        return false;
    }
    [
        "上一步",
        "下一步",
        "生成预览",
        "复制",
        "随机",
        "重置",
        "清空",
        "生成",
        "完成",
        "保存",
        "返回",
        "撤下",
        "preview",
        "next",
        "prev",
        "copy",
        "random",
        "reset",
    ]
    .iter()
    .any(|token| text.to_ascii_lowercase().contains(token))
}

fn is_option_item(node: &Node) -> bool {
    if !node.is_element() {
        return false;
    }
    if [
        "data-value",
        "data-id",
        "data-key",
        "data-code",
        "data-origin",
        "data-origin-id",
        "data-card-id",
    ]
    .iter()
    .any(|attr| node.has_attr(attr))
    {
        return true;
    }
    if node.tag == "button" || node.tag == "li" {
        return true;
    }
    if node.has_attr("onclick") {
        return true;
    }
    if node
        .attr("role")
        .map(|role| {
            matches!(
                role.to_ascii_lowercase().as_str(),
                "option" | "checkbox" | "radio" | "button" | "tab"
            )
        })
        .unwrap_or(false)
    {
        return true;
    }
    let blob = node_attr_blob(node);
    [
        "chip", "tag", "trait", "card", "tile", "option", "item", "relic", "skill", "origin",
        "奇物", "技能", "性格", "起源",
    ]
    .iter()
    .any(|token| blob.contains(token))
}

fn collect_top_items<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    for child in &node.children {
        if !child.is_element() {
            continue;
        }
        if is_option_item(child) {
            if !is_ui_action_button(child) {
                out.push(child);
            }
            continue;
        }
        collect_top_items(child, out);
    }
}

fn option_extra(node: &Node) -> BTreeMap<String, String> {
    let mut extra = BTreeMap::new();
    for attr in &node.attrs {
        if attr.name.starts_with("data-") {
            extra.insert(attr.name.clone(), attr.value.clone());
        }
    }
    extra
}

fn descendant_control_value(node: &Node) -> Option<String> {
    let mut stack: Vec<&Node> = node.children.iter().rev().collect();
    while let Some(current) = stack.pop() {
        if current.tag == "input"
            && current
                .attr("type")
                .map(|ty| matches!(ty.to_ascii_lowercase().as_str(), "radio" | "checkbox"))
                .unwrap_or(false)
        {
            if let Some(value) = current.attr("value").filter(|value| !value.is_empty()) {
                return Some(value.to_string());
            }
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn descendant_control_checked(node: &Node) -> bool {
    let mut stack: Vec<&Node> = node.children.iter().rev().collect();
    while let Some(current) = stack.pop() {
        if current.tag == "input" && current.has_attr("checked") {
            return true;
        }
        for child in current.children.iter().rev() {
            stack.push(child);
        }
    }
    false
}

fn option_from_node(node: &Node) -> OptionDraft {
    let extra = option_extra(node);
    let label = node_text(node);
    let value = attr_first(
        node,
        &[
            "data-value",
            "data-id",
            "data-key",
            "data-code",
            "data-origin",
            "data-origin-id",
            "data-card-id",
        ],
    )
    .map(str::to_string)
    .or_else(|| descendant_control_value(node))
    .or_else(|| {
        node.attr("id")
            .map(str::trim)
            .filter(|id| !id.is_empty() && label.is_empty())
            .map(str::to_string)
    })
    .unwrap_or_else(|| label.clone());
    let name = node_attr_text(node, &["data-name", "data-label", "title"])
        .or_else(|| (!label.is_empty()).then(|| label.clone()));
    let description = node_attr_text(
        node,
        &[
            "data-desc",
            "data-description",
            "data-summary",
            "data-subtitle",
        ],
    );
    let selected = [
        "data-selected",
        "data-default",
        "data-checked",
        "aria-selected",
        "aria-checked",
    ]
    .iter()
    .any(|attr| {
        node.attr(attr).is_some_and(|value| {
            value.is_empty()
                || matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes" | "selected"
                )
        })
    }) || node_attr_blob(node)
        .split_whitespace()
        .any(|token| matches!(token, "selected" | "active" | "checked" | "is-selected"))
        || descendant_control_checked(node);
    OptionDraft {
        value,
        label,
        name,
        description,
        group: None,
        selected,
        extra,
        offset: node.offset,
        line: node.line,
    }
}

fn analyze_composite<'a>(
    node: &'a Node,
    group: &str,
    label_hint: Option<&(String, bool)>,
) -> Option<CompositeCandidate<'a>> {
    if !node.is_element()
        || matches!(
            node.tag.as_str(),
            "html" | "body" | "form" | "head" | "script" | "style" | "textarea" | "select"
        )
    {
        return None;
    }
    let explicit = node.has_attr("data-composite")
        || node.has_attr("data-configurator-control")
        || node.has_attr("data-options");
    if has_skip_container_token(node) && !explicit {
        return None;
    }
    let signal = composite_signal(node);
    if signal.is_none() && !explicit {
        return None;
    }
    if contains_blocking_native_controls(node) && !explicit {
        return None;
    }
    let mut items: Vec<&Node> = Vec::new();
    collect_top_items(node, &mut items);
    let container_tag = matches!(
        node.tag.as_str(),
        "div" | "section" | "ul" | "ol" | "fieldset" | "article" | "main"
    );
    let has_identity = node
        .attr("id")
        .is_some_and(|value| !value.trim().is_empty())
        || node
            .attr("class")
            .is_some_and(|value| !value.trim().is_empty());
    let class_blob = node.attr("class").unwrap_or("").to_ascii_lowercase();
    if items.is_empty()
        && ["hint", "desc", "help", "note", "status", "message"]
            .iter()
            .any(|token| class_blob.contains(token))
    {
        return None;
    }
    let blob = node_attr_blob(node);
    let container_like = [
        "list",
        "group",
        "grid",
        "chips",
        "tags",
        "cards",
        "options",
        "container",
    ]
    .iter()
    .any(|token| blob.contains(token));
    // 允许 JS 渲染的空容器进入候选，后续从预设数据表回填选项；
    // 只认容器样式的节点，避免把父容器里的空选项卡片（如 skill-card）当成组合控件。
    if items.is_empty() && !explicit && !(container_tag && has_identity && container_like) {
        return None;
    }
    let options = if items.is_empty() {
        Vec::new()
    } else {
        let option_like = items
            .iter()
            .filter(|item| {
                let blob = node_attr_blob(item);
                item.has_attr("data-value")
                    || item.has_attr("data-id")
                    || item.has_attr("data-key")
                    || item.tag == "li"
                    || item.tag == "button"
                    || item.has_attr("role")
                    || item.has_attr("onclick")
                    || [
                        "chip", "tag", "trait", "card", "tile", "option", "item", "relic", "skill",
                        "origin", "奇物", "技能", "性格", "起源",
                    ]
                    .iter()
                    .any(|token| blob.contains(token))
            })
            .count();
        if option_like < 2 && !explicit {
            return None;
        }
        items.into_iter().map(option_from_node).collect::<Vec<_>>()
    };
    Some(CompositeCandidate {
        node,
        group: group.to_string(),
        label_hint: label_hint.map(|(label, _)| label.clone()),
        required_hint: label_hint.map(|(_, required)| *required).unwrap_or(false),
        options,
    })
}

fn maybe_heading_text(node: &Node) -> Option<String> {
    for child in &node.children {
        if child.is_element() {
            if is_heading_tag(&child.tag) || child.tag == "legend" {
                let text = node_text(child);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            let class_blob = node_attr_blob(child);
            if class_blob.split_whitespace().any(|token| {
                matches!(
                    token,
                    "title" | "group-title" | "section-title" | "card-title"
                )
            }) {
                let text = node_text(child);
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

fn collect_composites<'a>(
    node: &'a Node,
    inherited_group: &str,
    out: &mut Vec<CompositeCandidate<'a>>,
) {
    let mut current_group = inherited_group.to_string();
    let mut current_label: Option<(String, bool)> = None;
    for child in &node.children {
        if !child.is_element() {
            continue;
        }
        if child.tag == "label" {
            let has_for = child
                .attr("for")
                .map(str::trim)
                .is_some_and(|value| !value.is_empty());
            if !has_for {
                let text = label_text(child);
                if !text.is_empty() {
                    current_label = Some((text, label_has_required_marker(child)));
                }
            }
            continue;
        }
        if is_heading_tag(&child.tag) {
            let text = node_text(child);
            if !text.is_empty() {
                current_group = text;
                continue;
            }
        }
        if child.tag == "script" || child.tag == "style" {
            continue;
        }
        if let Some(group) = group_for_node(child) {
            if !matches!(
                child.tag.as_str(),
                "input" | "select" | "textarea" | "option" | "optgroup" | "legend"
            ) {
                if let Some(candidate) = analyze_composite(child, &group, current_label.as_ref()) {
                    out.push(candidate);
                }
                collect_composites(child, &group, out);
                continue;
            }
        }
        if let Some(candidate) = analyze_composite(child, &current_group, current_label.as_ref()) {
            out.push(candidate);
        }
        collect_composites(child, &current_group, out);
    }
}

fn choose_composites<'a>(candidates: Vec<CompositeCandidate<'a>>) -> Vec<CompositeCandidate<'a>> {
    let mut sorted = candidates;
    sorted.sort_by_key(|candidate| (candidate.node.offset, candidate.node.end_offset));
    let ranges: Vec<(usize, usize)> = sorted
        .iter()
        .map(|candidate| (candidate.node.offset, candidate.node.end_offset))
        .collect();
    let mut keep = vec![true; sorted.len()];
    for outer in 0..sorted.len() {
        for inner in 0..sorted.len() {
            if outer == inner {
                continue;
            }
            let (outer_start, outer_end) = ranges[outer];
            let (inner_start, inner_end) = ranges[inner];
            let strictly_inside = inner_start >= outer_start
                && inner_end <= outer_end
                && (inner_start > outer_start || inner_end < outer_end);
            if strictly_inside {
                keep[outer] = false;
                break;
            }
        }
    }
    let mut selected = sorted
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| keep[index].then_some(candidate))
        .collect::<Vec<_>>();
    selected.sort_by_key(|candidate| candidate.node.offset);
    selected
}

fn composite_type_for(node: &Node, label: &str) -> String {
    let blob = format!(
        "{} {} {}",
        node.attr("id").unwrap_or(""),
        node.attr("class").unwrap_or(""),
        label
    )
    .to_ascii_lowercase();
    if ["chip", "tag", "personality", "性格", "标签"]
        .iter()
        .any(|token| blob.contains(token))
    {
        "chips".to_string()
    } else if ["skill", "relic", "oddit", "奇物", "技能"]
        .iter()
        .any(|token| blob.contains(token))
    {
        "list".to_string()
    } else if ["origin", "event", "起源", "事件"]
        .iter()
        .any(|token| blob.contains(token))
    {
        "cards".to_string()
    } else {
        "options".to_string()
    }
}

fn composite_multiple(node: &Node, composite_type: &str) -> bool {
    if node
        .attr("data-multiple")
        .is_some_and(|value| !matches!(value.to_ascii_lowercase().as_str(), "false" | "0"))
    {
        return true;
    }
    if node.has_attr("multiple") {
        return true;
    }
    if composite_type == "cards" {
        return false;
    }
    true
}

fn composite_to_field(
    candidate: CompositeCandidate<'_>,
    seq: usize,
    walk: &mut FieldWalk,
    presets: &[Preset],
) -> FieldDraft {
    let node = candidate.node;
    let heading = maybe_heading_text(node);
    let id = node.attr("id").map(str::trim).unwrap_or("").to_string();
    let name = node.attr("name").map(str::trim).unwrap_or("").to_string();
    let key = if !id.is_empty() {
        id.clone()
    } else if !name.is_empty() {
        name.clone()
    } else {
        format!("composite_{seq}")
    };
    let label = heading
        .or_else(|| candidate.label_hint.clone())
        .or_else(|| node_attr_text(node, &["data-label", "aria-label", "data-title"]))
        .or_else(|| {
            (!candidate.group.is_empty() && candidate.group != GROUP_NONE)
                .then(|| candidate.group.clone())
        })
        .or_else(|| (!id.is_empty()).then(|| id.clone()))
        .or_else(|| (!name.is_empty()).then(|| name.clone()))
        .unwrap_or_else(|| format!("组合控件 {seq}"));
    let composite_type = composite_type_for(node, &label);
    let multiple = composite_multiple(node, &composite_type);
    let options = if candidate.options.is_empty() {
        composite_preset_options(node, &label, presets)
    } else {
        candidate.options
    };
    let selected = options
        .iter()
        .filter(|option| option.selected)
        .map(|option| Json::from(option.value.clone()))
        .collect::<Vec<_>>();
    let default_value = Json::Array(selected);
    let value_source = if meaningful_default(&default_value) {
        "html_default"
    } else {
        "html_empty"
    };
    let user_value = if meaningful_default(&default_value) {
        default_value.clone()
    } else {
        Json::Null
    };
    if id.is_empty() && name.is_empty() {
        walk.unknown_fields.push(Json::object(vec![
            ("kind", Json::from("missing_identifier")),
            ("field_key", Json::from(key.clone())),
            ("tag", Json::from(node.tag.clone())),
            ("offset", Json::from(node.offset as u64)),
            ("line", Json::from(node.line as u64)),
            (
                "message",
                Json::from("组合控件缺少 id 与 name，已生成临时 key，需人工确认"),
            ),
        ]));
    }
    FieldDraft {
        key,
        id,
        name,
        label,
        kind: "composite".to_string(),
        input_type: composite_type,
        required: candidate.required_hint
            || node.has_attr("data-required")
            || node
                .attr("aria-required")
                .is_some_and(|value| value.eq_ignore_ascii_case("true")),
        options,
        default_value,
        user_value,
        value_source: value_source.to_string(),
        group: candidate.group,
        min: None,
        max: None,
        step: None,
        min_length: None,
        max_length: None,
        pattern: None,
        placeholder: None,
        multiple,
        readonly: false,
        disabled: node.has_attr("disabled"),
        source_tag: node.tag.clone(),
        offset: node.offset,
        line: node.line,
        extra_attrs: {
            let mut extra = BTreeMap::new();
            for attr in &node.attrs {
                if attr.name.starts_with("data-") {
                    extra.insert(attr.name.clone(), attr.value.clone());
                }
            }
            extra
        },
        mapping: None,
    }
}

fn composite_preset_options(node: &Node, label: &str, presets: &[Preset]) -> Vec<OptionDraft> {
    let blob = format!(
        "{} {} {}",
        node.attr("id").unwrap_or(""),
        node.attr("class").unwrap_or(""),
        label
    )
    .to_ascii_lowercase();
    let keywords: &[&str] = if ["personality", "tag", "chip", "trait", "性格", "标签"]
        .iter()
        .any(|token| blob.contains(token))
    {
        &["personality", "tags", "trait", "性格", "标签"]
    } else if ["skill", "relic", "oddit", "item", "技能", "奇物"]
        .iter()
        .any(|token| blob.contains(token))
    {
        &["skill", "relic", "oddit", "技能", "奇物"]
    } else if ["story", "stories"]
        .iter()
        .any(|token| blob.contains(token))
    {
        &["stories", "story"]
    } else if ["origin", "event", "起源", "事件"]
        .iter()
        .any(|token| blob.contains(token))
    {
        &["stories", "story", "origin", "event", "起源", "事件"]
    } else {
        &[]
    };
    if keywords.is_empty() {
        return Vec::new();
    }
    for preset in presets {
        if preset.kind != "array" {
            continue;
        }
        let preset_name = preset.name.to_ascii_lowercase();
        if !keywords.iter().any(|token| preset_name.contains(token)) {
            continue;
        }
        let options = options_from_preset_value(&preset.value, preset.offset, preset.line);
        if !options.is_empty() {
            return options;
        }
    }
    Vec::new()
}

fn preset_scalar(value: &Json) -> Option<String> {
    match value {
        Json::String(text) => Some(text.clone()),
        Json::Null => None,
        other => Some(other.to_json_string()),
    }
}

fn preset_object_take(
    map: &BTreeMap<String, Json>,
    keys: &[&str],
    used: &mut BTreeSet<String>,
) -> Option<String> {
    for key in keys {
        if let Some(value) = map.get(*key) {
            if let Some(text) = preset_scalar(value) {
                used.insert((*key).to_string());
                return Some(text);
            }
        }
    }
    None
}

fn options_from_preset_value(value: &Json, offset: usize, line: usize) -> Vec<OptionDraft> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut options = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let option = match item {
            Json::String(text) => Some(OptionDraft {
                value: text.clone(),
                label: text.clone(),
                name: None,
                description: None,
                group: None,
                selected: false,
                extra: BTreeMap::new(),
                offset,
                line,
            }),
            Json::Object(map) => {
                let mut used = BTreeSet::new();
                let label = preset_object_take(
                    map,
                    &["title", "name", "label", "text", "sub", "value", "id"],
                    &mut used,
                )
                .unwrap_or_else(|| format!("选项 {}", index + 1));
                let option_value = preset_object_take(
                    map,
                    &["id", "value", "code", "key", "name", "title", "label"],
                    &mut used,
                )
                .unwrap_or_else(|| label.clone());
                let name = preset_object_take(map, &["sub", "subtitle"], &mut used);
                let description = preset_object_take(
                    map,
                    &[
                        "detail",
                        "description",
                        "desc",
                        "meta",
                        "summary",
                        "effect",
                        "效果",
                    ],
                    &mut used,
                );
                let selected = map
                    .get("selected")
                    .or_else(|| map.get("default"))
                    .and_then(Json::as_bool)
                    .unwrap_or(false);
                if map.contains_key("selected") {
                    used.insert("selected".to_string());
                }
                if map.contains_key("default") {
                    used.insert("default".to_string());
                }
                let mut extra = BTreeMap::new();
                for (key, child) in map {
                    if used.contains(key) {
                        continue;
                    }
                    let text = match child {
                        Json::String(text) => text.clone(),
                        other => other.to_json_string(),
                    };
                    extra.insert(key.clone(), text);
                }
                Some(OptionDraft {
                    value: option_value,
                    label,
                    name,
                    description,
                    group: None,
                    selected,
                    extra,
                    offset,
                    line,
                })
            }
            other => preset_scalar(other).map(|text| OptionDraft {
                value: text.clone(),
                label: text,
                name: None,
                description: None,
                group: None,
                selected: false,
                extra: BTreeMap::new(),
                offset,
                line,
            }),
        };
        if let Some(option) = option {
            options.push(option);
        }
    }
    options
}

fn js_skip_line_comment(raw: &str, pos: usize) -> usize {
    let bytes = raw.as_bytes();
    let mut cursor = pos + 2;
    while cursor < bytes.len() && bytes[cursor] != b'\n' {
        cursor += 1;
    }
    cursor
}

fn js_skip_block_comment(raw: &str, pos: usize) -> usize {
    let Some(rel) = raw[pos + 2..].find("*/") else {
        return raw.len();
    };
    pos + 2 + rel + 2
}

fn js_skip_string(raw: &str, pos: usize, quote: u8) -> usize {
    let bytes = raw.as_bytes();
    let mut cursor = pos + 1;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' {
            cursor += 1;
            if cursor < bytes.len() {
                let ch_len = raw[cursor..]
                    .chars()
                    .next()
                    .map(char::len_utf8)
                    .unwrap_or(1);
                cursor += ch_len;
            }
            continue;
        }
        if bytes[cursor] == quote {
            return cursor + 1;
        }
        cursor += 1;
    }
    bytes.len()
}

fn js_skip_template(raw: &str, pos: usize) -> usize {
    let bytes = raw.as_bytes();
    let mut cursor = pos + 1;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => {
                cursor += 1;
                if cursor < bytes.len() {
                    let ch_len = raw[cursor..]
                        .chars()
                        .next()
                        .map(char::len_utf8)
                        .unwrap_or(1);
                    cursor += ch_len;
                }
            }
            b'`' => return cursor + 1,
            b'$' if cursor + 1 < bytes.len() && bytes[cursor + 1] == b'{' => {
                cursor += 2;
                let mut depth = 1usize;
                while cursor < bytes.len() && depth > 0 {
                    match bytes[cursor] {
                        b'\'' => cursor = js_skip_string(raw, cursor, b'\''),
                        b'"' => cursor = js_skip_string(raw, cursor, b'"'),
                        b'`' => cursor = js_skip_template(raw, cursor),
                        b'/' if cursor + 1 < bytes.len() && bytes[cursor + 1] == b'/' => {
                            cursor = js_skip_line_comment(raw, cursor);
                        }
                        b'/' if cursor + 1 < bytes.len() && bytes[cursor + 1] == b'*' => {
                            cursor = js_skip_block_comment(raw, cursor);
                        }
                        b'{' => {
                            depth += 1;
                            cursor += 1;
                        }
                        b'}' => {
                            depth -= 1;
                            cursor += 1;
                        }
                        _ => cursor += 1,
                    }
                }
            }
            _ => cursor += 1,
        }
    }
    bytes.len()
}

fn js_skip_ws_comments(raw: &str, mut pos: usize) -> usize {
    let bytes = raw.as_bytes();
    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'/' {
            pos = js_skip_line_comment(raw, pos);
            continue;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
            pos = js_skip_block_comment(raw, pos);
            continue;
        }
        break;
    }
    pos
}

fn find_matching_delimiter(raw: &str, start: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    if start >= bytes.len() || !matches!(bytes[start], b'(' | b'[' | b'{') {
        return None;
    }
    let mut stack: Vec<u8> = Vec::new();
    let mut pos = start;
    while pos < bytes.len() {
        let byte = bytes[pos];
        match byte {
            b'\'' => {
                pos = js_skip_string(raw, pos, b'\'');
                continue;
            }
            b'"' => {
                pos = js_skip_string(raw, pos, b'"');
                continue;
            }
            b'`' => {
                pos = js_skip_template(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'/' => {
                pos = js_skip_line_comment(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'*' => {
                pos = js_skip_block_comment(raw, pos);
                continue;
            }
            b'/' => {
                let mut lookback = pos;
                let mut regex_like = false;
                while lookback > 0 {
                    lookback -= 1;
                    let prev = bytes[lookback];
                    if prev.is_ascii_whitespace() {
                        continue;
                    }
                    regex_like = matches!(
                        prev,
                        b'=' | b'('
                            | b','
                            | b':'
                            | b'!'
                            | b'&'
                            | b'|'
                            | b'?'
                            | b'{'
                            | b'}'
                            | b';'
                            | b'['
                            | b']'
                            | b'+'
                            | b'-'
                            | b'*'
                            | b'%'
                            | b'<'
                            | b'>'
                    );
                    break;
                }
                if regex_like {
                    let mut cursor = pos + 1;
                    let mut in_class = false;
                    while cursor < bytes.len() {
                        match bytes[cursor] {
                            b'\\' => cursor += 2,
                            b'[' => {
                                in_class = true;
                                cursor += 1;
                            }
                            b']' => {
                                in_class = false;
                                cursor += 1;
                            }
                            b'/' if !in_class => {
                                cursor += 1;
                                while cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
                                    cursor += 1;
                                }
                                break;
                            }
                            b'\n' => break,
                            _ => cursor += 1,
                        }
                    }
                    pos = cursor.min(bytes.len());
                    continue;
                }
            }
            b'(' => {
                stack.push(b')');
                pos += 1;
                continue;
            }
            b'[' => {
                stack.push(b']');
                pos += 1;
                continue;
            }
            b'{' => {
                stack.push(b'}');
                pos += 1;
                continue;
            }
            b')' | b']' | b'}' => {
                if stack.last() == Some(&byte) {
                    stack.pop();
                    if stack.is_empty() {
                        return Some(pos);
                    }
                } else {
                    return None;
                }
                pos += 1;
                continue;
            }
            _ => {}
        }
        if byte >= 0x80 {
            let ch_len = raw[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
            pos += ch_len;
        } else {
            pos += 1;
        }
    }
    None
}

fn read_js_ident(raw: &str, pos: usize) -> (String, usize) {
    let mut cursor = pos;
    let mut out = String::new();
    while cursor < raw.len() {
        let Some(ch) = raw[cursor..].chars().next() else {
            break;
        };
        let allowed = if out.is_empty() {
            ch.is_alphabetic() || ch == '_' || ch == '$'
        } else {
            ch.is_alphanumeric() || ch == '_' || ch == '$'
        };
        if !allowed {
            break;
        }
        out.push(ch);
        cursor += ch.len_utf8();
    }
    (out, cursor)
}

fn decode_hex(text: &str) -> Option<u32> {
    u32::from_str_radix(text, 16).ok()
}

fn parse_js_quoted(raw: &str, start: usize, quote: u8) -> Result<(String, usize), String> {
    let bytes = raw.as_bytes();
    let mut pos = start + 1;
    let mut out = String::new();
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte == quote {
            return Ok((out, pos + 1));
        }
        if byte == b'\\' {
            pos += 1;
            if pos >= bytes.len() {
                return Err("字符串转义未结束".to_string());
            }
            let escaped = bytes[pos];
            match escaped {
                b'n' => {
                    out.push('\n');
                    pos += 1;
                }
                b'r' => {
                    out.push('\r');
                    pos += 1;
                }
                b't' => {
                    out.push('\t');
                    pos += 1;
                }
                b'b' => {
                    out.push('\u{0008}');
                    pos += 1;
                }
                b'f' => {
                    out.push('\u{000c}');
                    pos += 1;
                }
                b'v' => {
                    out.push('\u{000b}');
                    pos += 1;
                }
                b'0' => {
                    out.push('\0');
                    pos += 1;
                }
                b'\n' => {
                    pos += 1;
                }
                b'\r' => {
                    pos += 1;
                    if pos < bytes.len() && bytes[pos] == b'\n' {
                        pos += 1;
                    }
                }
                b'x' => {
                    if pos + 2 >= bytes.len() {
                        return Err("\\x 转义不完整".to_string());
                    }
                    let value = decode_hex(&raw[pos + 1..pos + 3])
                        .and_then(char::from_u32)
                        .ok_or_else(|| "\\x 转义非法".to_string())?;
                    out.push(value);
                    pos += 3;
                }
                b'u' => {
                    if pos + 1 < bytes.len() && bytes[pos + 1] == b'{' {
                        let Some(rel_end) = raw[pos + 2..].find('}') else {
                            return Err("\\u{...} 转义未闭合".to_string());
                        };
                        let hex = &raw[pos + 2..pos + 2 + rel_end];
                        let value = decode_hex(hex)
                            .and_then(char::from_u32)
                            .ok_or_else(|| "\\u{...} 转义非法".to_string())?;
                        out.push(value);
                        pos = pos + 2 + rel_end + 1;
                    } else {
                        if pos + 4 >= bytes.len() {
                            return Err("\\u 转义不完整".to_string());
                        }
                        let value = decode_hex(&raw[pos + 1..pos + 5])
                            .and_then(char::from_u32)
                            .ok_or_else(|| "\\u 转义非法".to_string())?;
                        out.push(value);
                        pos += 5;
                    }
                }
                b'\'' | b'"' | b'`' | b'\\' | b'/' => {
                    out.push(escaped as char);
                    pos += 1;
                }
                _ => {
                    let ch = raw[pos..].chars().next().unwrap_or('\\');
                    out.push(ch);
                    pos += ch.len_utf8();
                }
            }
            continue;
        }
        if byte == b'\n' || byte == b'\r' {
            return Err("字符串中出现未转义换行".to_string());
        }
        let ch = raw[pos..].chars().next().unwrap_or('\0');
        out.push(ch);
        pos += ch.len_utf8();
    }
    Err("字符串未闭合".to_string())
}

fn parse_js_template_literal(raw: &str, start: usize) -> Result<(String, usize), String> {
    let bytes = raw.as_bytes();
    let mut pos = start + 1;
    let mut out = String::new();
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte == b'`' {
            return Ok((out, pos + 1));
        }
        if byte == b'$' && pos + 1 < bytes.len() && bytes[pos + 1] == b'{' {
            return Err("模板字符串含动态插值 ${...}，无法作为静态预设".to_string());
        }
        if byte == b'\\' {
            pos += 1;
            if pos >= bytes.len() {
                return Err("模板字符串转义未结束".to_string());
            }
            match bytes[pos] {
                b'n' => {
                    out.push('\n');
                    pos += 1;
                }
                b'r' => {
                    out.push('\r');
                    pos += 1;
                }
                b't' => {
                    out.push('\t');
                    pos += 1;
                }
                b'`' | b'\\' | b'$' => {
                    out.push(bytes[pos] as char);
                    pos += 1;
                }
                _ => {
                    let ch = raw[pos..].chars().next().unwrap_or('\\');
                    out.push(ch);
                    pos += ch.len_utf8();
                }
            }
            continue;
        }
        let ch = raw[pos..].chars().next().unwrap_or('\0');
        out.push(ch);
        pos += ch.len_utf8();
    }
    Err("模板字符串未闭合".to_string())
}

struct JsLiteralParser<'a> {
    raw: &'a str,
    pos: usize,
}

impl<'a> JsLiteralParser<'a> {
    fn new(raw: &'a str) -> Self {
        Self { raw, pos: 0 }
    }

    fn skip_ws(&mut self) {
        self.pos = js_skip_ws_comments(self.raw, self.pos);
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let Some(&byte) = self.raw.as_bytes().get(self.pos) else {
            return Err("字面量提前结束".to_string());
        };
        match byte {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' | b'\'' => {
                let quote = byte;
                let (text, next) = parse_js_quoted(self.raw, self.pos, quote)
                    .map_err(|err| format!("位置 {}：{err}", self.pos))?;
                self.pos = next;
                Ok(Json::from(text))
            }
            b'`' => {
                let (text, next) = parse_js_template_literal(self.raw, self.pos)
                    .map_err(|err| format!("位置 {}：{err}", self.pos))?;
                self.pos = next;
                Ok(Json::from(text))
            }
            b'-' | b'0'..=b'9' | b'.' => self.parse_number(),
            _ => {
                let (ident, next) = read_js_ident(self.raw, self.pos);
                if ident.is_empty() {
                    return Err(format!("位置 {}：不支持的字符字面量", self.pos));
                }
                self.pos = next;
                match ident.as_str() {
                    "true" => Ok(Json::from(true)),
                    "false" => Ok(Json::from(false)),
                    "null" | "undefined" => Ok(Json::Null),
                    _ => Err(format!("位置 {}：不支持的非字面量标识符 {ident}", self.pos)),
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.raw.as_bytes().get(self.pos) == Some(&b']') {
                self.pos += 1;
                return Ok(Json::Array(items));
            }
            if self.pos >= self.raw.len() {
                return Err("数组字面量未闭合".to_string());
            }
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.raw.as_bytes().get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("位置 {}：数组缺逗号或右括号", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws();
            if self.raw.as_bytes().get(self.pos) == Some(&b'}') {
                self.pos += 1;
                return Ok(Json::Object(map));
            }
            if self.pos >= self.raw.len() {
                return Err("对象字面量未闭合".to_string());
            }
            let key = match self.raw.as_bytes().get(self.pos) {
                Some(b'"') | Some(b'\'') => {
                    let quote = self.raw.as_bytes()[self.pos];
                    let (text, next) = parse_js_quoted(self.raw, self.pos, quote)
                        .map_err(|err| format!("位置 {}：{err}", self.pos))?;
                    self.pos = next;
                    text
                }
                Some(b'0'..=b'9') => {
                    let start = self.pos;
                    while self
                        .raw
                        .as_bytes()
                        .get(self.pos)
                        .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
                    {
                        self.pos += 1;
                    }
                    self.raw[start..self.pos].to_string()
                }
                _ => {
                    let (ident, next) = read_js_ident(self.raw, self.pos);
                    if ident.is_empty() {
                        return Err(format!("位置 {}：对象键非法", self.pos));
                    }
                    self.pos = next;
                    ident
                }
            };
            self.skip_ws();
            if self.raw.as_bytes().get(self.pos) != Some(&b':') {
                return Err(format!("位置 {}：对象键 {key} 后缺少冒号", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.raw.as_bytes().get(self.pos) {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(map));
                }
                _ => return Err(format!("位置 {}：对象缺逗号或右花括号", self.pos)),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        let bytes = self.raw.as_bytes();
        if bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self
            .raw
            .as_bytes()
            .get(self.pos)
            .is_some_and(|byte| byte.is_ascii_digit())
        {
            saw_digit = true;
            self.pos += 1;
        }
        if self.raw.as_bytes().get(self.pos) == Some(&b'.') {
            self.pos += 1;
            while self
                .raw
                .as_bytes()
                .get(self.pos)
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            return Err(format!("位置 {start}：数字字面量非法"));
        }
        if matches!(self.raw.as_bytes().get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.raw.as_bytes().get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while self
                .raw
                .as_bytes()
                .get(self.pos)
                .is_some_and(|byte| byte.is_ascii_digit())
            {
                self.pos += 1;
            }
        }
        let text = &self.raw[start..self.pos];
        if !text.contains('.') && !text.contains('e') && !text.contains('E') {
            if let Ok(value) = text.parse::<i64>() {
                return Ok(Json::from(value));
            }
        }
        let value = text
            .parse::<f64>()
            .map_err(|_| format!("位置 {start}：数字 {text} 无法解析"))?;
        Json::from_f64(value).ok_or_else(|| format!("位置 {start}：数字 {text} 非有限值"))
    }
}

fn parse_js_literal(raw: &str) -> Result<Json, String> {
    let mut parser = JsLiteralParser::new(raw);
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos < raw.len() {
        return Err(format!("位置 {}：字面量后有多余内容", parser.pos));
    }
    Ok(value)
}

#[derive(Debug, Clone)]
struct Preset {
    name: String,
    kind: String,
    value: Json,
    script_index: usize,
    line: usize,
    offset: usize,
    source_kind: String,
}

impl Preset {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("name", Json::from(self.name.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("value", self.value.clone()),
            (
                "source",
                Json::object(vec![
                    ("kind", Json::from(self.source_kind.clone())),
                    ("script_index", Json::from(self.script_index as u64)),
                    ("offset", Json::from(self.offset as u64)),
                    ("line", Json::from(self.line as u64)),
                ]),
            ),
        ])
    }
}

#[derive(Debug, Clone)]
struct PreviewTemplate {
    name: String,
    source: String,
    script_index: usize,
    offset: usize,
    line: usize,
}

impl PreviewTemplate {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("name", Json::from(self.name.clone())),
            ("language", Json::from("javascript")),
            ("source", Json::from(self.source.clone())),
            (
                "sha256",
                Json::from(world_core::sha256_hex(self.source.as_bytes())),
            ),
            ("bytes", Json::from(self.source.len() as u64)),
            (
                "source_info",
                Json::object(vec![
                    ("script_index", Json::from(self.script_index as u64)),
                    ("offset", Json::from(self.offset as u64)),
                    ("line", Json::from(self.line as u64)),
                ]),
            ),
        ])
    }
}

fn local_line(node_line: usize, raw: &str, local_offset: usize) -> usize {
    node_line
        + raw.as_bytes()[..local_offset.min(raw.len())]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
}

fn preset_name_relevant(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower
        .split(|ch: char| !ch.is_alphanumeric())
        .any(|part| part == "dom")
        || [
            "listener", "handler", "element", "step", "toast", "timer", "state", "current", "els",
            "ui",
        ]
        .iter()
        .any(|token| lower.contains(token))
    {
        return false;
    }
    [
        "serial",
        "type",
        "origin",
        "event",
        "story",
        "stories",
        "random",
        "skill",
        "item",
        "relic",
        "odd",
        "tag",
        "trait",
        "personality",
        "preset",
        "table",
        "option",
        "card",
        "ability",
        "talent",
        "perk",
        "species",
        "background",
        "序列",
        "起源",
        "事件",
        "技能",
        "奇物",
        "性格",
        "随机",
        "预设",
    ]
    .iter()
    .any(|token| lower.contains(token))
}

fn value_is_non_empty(value: &Json) -> bool {
    match value {
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
        _ => false,
    }
}

fn ext_reset_preset_failure(
    findings: &mut Vec<Json>,
    warnings: &mut Vec<Warning>,
    starts: &[usize],
    name: &str,
    error: &str,
    script_index: usize,
    offset: usize,
) {
    let line = line_at(starts, offset);
    findings.push(Json::object(vec![
        ("kind", Json::from("preset_parse_failed")),
        ("name", Json::from(name.to_string())),
        ("script_index", Json::from(script_index as u64)),
        ("offset", Json::from(offset as u64)),
        ("line", Json::from(line as u64)),
        ("error", Json::from(error.to_string())),
        ("dropped", Json::from(true)),
        (
            "reason",
            Json::from("预设数据表含动态表达式或非字面量，未提取并保留在未提取报告"),
        ),
    ]));
    push_warning(
        warnings,
        starts,
        "PRESET_PARSE_FAILED",
        format!("预设数据表 {name} 解析失败：{error}"),
        offset,
    );
}

#[allow(clippy::too_many_arguments)]
fn scan_presets(
    raw: &str,
    node: &Node,
    script_index: usize,
    starts: &[usize],
    seen: &mut BTreeSet<String>,
    presets: &mut Vec<Preset>,
    unparsed: &mut Vec<Json>,
    warnings: &mut Vec<Warning>,
) {
    let bytes = raw.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let byte = bytes[pos];
        if byte == b'\'' {
            pos = js_skip_string(raw, pos, b'\'');
            continue;
        }
        if byte == b'"' {
            pos = js_skip_string(raw, pos, b'"');
            continue;
        }
        if byte == b'`' {
            pos = js_skip_template(raw, pos);
            continue;
        }
        if byte == b'/' && pos + 1 < bytes.len() && bytes[pos + 1] == b'/' {
            pos = js_skip_line_comment(raw, pos);
            continue;
        }
        if byte == b'/' && pos + 1 < bytes.len() && bytes[pos + 1] == b'*' {
            pos = js_skip_block_comment(raw, pos);
            continue;
        }
        let is_ident_start = byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$';
        if !is_ident_start {
            pos += if byte >= 0x80 {
                raw[pos..].chars().next().map(char::len_utf8).unwrap_or(1)
            } else {
                1
            };
            continue;
        }
        let (ident, after_ident) = read_js_ident(raw, pos);
        if ident == "window" {
            let mut cursor = js_skip_ws_comments(raw, after_ident);
            if bytes.get(cursor) == Some(&b'.') {
                cursor = js_skip_ws_comments(raw, cursor + 1);
                let (name, name_end) = read_js_ident(raw, cursor);
                if !name.is_empty() {
                    cursor = js_skip_ws_comments(raw, name_end);
                    if bytes.get(cursor) == Some(&b'=') && bytes.get(cursor + 1) != Some(&b'=') {
                        cursor = js_skip_ws_comments(raw, cursor + 1);
                        if matches!(bytes.get(cursor), Some(b'[' | b'{')) {
                            if let Some(end) = find_matching_delimiter(raw, cursor) {
                                let literal = &raw[cursor..=end];
                                let relevant = preset_name_relevant(&name);
                                match parse_js_literal(literal) {
                                    Ok(value) if relevant && value_is_non_empty(&value) => {
                                        if seen.insert(name.clone()) {
                                            let line = local_line(node.line, raw, pos);
                                            presets.push(Preset {
                                                name: name.clone(),
                                                kind: if value.is_array() {
                                                    "array".to_string()
                                                } else {
                                                    "object".to_string()
                                                },
                                                value,
                                                script_index,
                                                line,
                                                offset: node.content_offset + pos,
                                                source_kind: "js_literal".to_string(),
                                            });
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(error) if relevant => {
                                        ext_reset_preset_failure(
                                            unparsed,
                                            warnings,
                                            starts,
                                            &name,
                                            &error,
                                            script_index,
                                            node.content_offset + pos,
                                        );
                                    }
                                    Err(_) => {}
                                }
                                pos = end + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            pos = after_ident;
            continue;
        }
        if !matches!(ident.as_str(), "const" | "let" | "var") {
            pos = after_ident;
            continue;
        }
        let decl_start = pos;
        let mut cursor = js_skip_ws_comments(raw, after_ident);
        let (name, name_end) = read_js_ident(raw, cursor);
        if name.is_empty() {
            pos = after_ident;
            continue;
        }
        cursor = js_skip_ws_comments(raw, name_end);
        if bytes.get(cursor) != Some(&b'=') || matches!(bytes.get(cursor + 1), Some(b'=' | b'>')) {
            pos = after_ident;
            continue;
        }
        cursor = js_skip_ws_comments(raw, cursor + 1);
        if !matches!(bytes.get(cursor), Some(b'[' | b'{')) {
            pos = after_ident;
            continue;
        }
        let Some(end) = find_matching_delimiter(raw, cursor) else {
            pos = after_ident;
            continue;
        };
        let literal = &raw[cursor..=end];
        let relevant = preset_name_relevant(&name);
        match parse_js_literal(literal) {
            Ok(value) if relevant && value_is_non_empty(&value) => {
                if seen.insert(name.clone()) {
                    let line = local_line(node.line, raw, decl_start);
                    presets.push(Preset {
                        name: name.clone(),
                        kind: if value.is_array() {
                            "array".to_string()
                        } else {
                            "object".to_string()
                        },
                        value,
                        script_index,
                        line,
                        offset: node.content_offset + decl_start,
                        source_kind: "js_literal".to_string(),
                    });
                }
            }
            Ok(_) => {}
            Err(error) if relevant => {
                ext_reset_preset_failure(
                    unparsed,
                    warnings,
                    starts,
                    &name,
                    &error,
                    script_index,
                    node.content_offset + decl_start,
                );
            }
            Err(_) => {}
        }
        pos = end + 1;
    }
}

fn is_template_function(name: &str, region: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "generatepreview" {
        return true;
    }
    let name_match = lower.contains("preview")
        || lower.ends_with("template")
        || matches!(
            lower.as_str(),
            "buildprofiletext" | "generatetext" | "buildprompt" | "buildsummary" | "formatprofile"
        );
    if !name_match {
        return false;
    }
    let region_lower = region.to_ascii_lowercase();
    let dom_markers = [
        "document.",
        "innerhtml",
        "textcontent",
        "appendchild",
        "createelement",
        "queryselector",
        "addeventlistener",
        "settimeout",
        "setinterval",
        "localstorage",
        "navigator.clipboard",
    ];
    if dom_markers
        .iter()
        .any(|marker| region_lower.contains(marker))
    {
        return false;
    }
    region.contains('"') || region.contains('\'') || region.contains('`')
}

fn arrow_expression_end(raw: &str, start: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut pos = start;
    let mut stack: Vec<u8> = Vec::new();
    while pos < bytes.len() {
        let byte = bytes[pos];
        match byte {
            b'\'' => {
                pos = js_skip_string(raw, pos, b'\'');
                continue;
            }
            b'"' => {
                pos = js_skip_string(raw, pos, b'"');
                continue;
            }
            b'`' => {
                pos = js_skip_template(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'/' => {
                pos = js_skip_line_comment(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'*' => {
                pos = js_skip_block_comment(raw, pos);
                continue;
            }
            b'(' => {
                stack.push(b')');
                pos += 1;
                continue;
            }
            b'[' => {
                stack.push(b']');
                pos += 1;
                continue;
            }
            b'{' => {
                stack.push(b'}');
                pos += 1;
                continue;
            }
            b')' | b']' | b'}' => {
                if stack.last() == Some(&byte) {
                    stack.pop();
                }
                pos += 1;
                continue;
            }
            b';' if stack.is_empty() => return Some(pos + 1),
            b'\n' if stack.is_empty() => return Some(pos),
            _ => {}
        }
        if byte >= 0x80 {
            pos += raw[pos..].chars().next().map(char::len_utf8).unwrap_or(1);
        } else {
            pos += 1;
        }
    }
    Some(bytes.len())
}

#[allow(clippy::too_many_arguments)]
fn try_extract_assignment_template(
    raw: &str,
    decl_start: usize,
    name: &str,
    after_eq: usize,
    node: &Node,
    script_index: usize,
    templates: &mut Vec<PreviewTemplate>,
    seen: &mut BTreeSet<(usize, usize)>,
) {
    let bytes = raw.as_bytes();
    let mut cursor = js_skip_ws_comments(raw, after_eq);
    let decl_end = if bytes[cursor..].starts_with(b"async") {
        cursor += 5;
        js_skip_ws_comments(raw, cursor)
    } else {
        cursor
    };
    if raw[decl_end..].starts_with("function") {
        cursor = js_skip_ws_comments(raw, decl_end + 8);
        let (_func_name, next) = read_js_ident(raw, cursor);
        cursor = js_skip_ws_comments(raw, next);
        if bytes.get(cursor) == Some(&b'(') {
            if let Some(close) = find_matching_delimiter(raw, cursor) {
                cursor = js_skip_ws_comments(raw, close + 1);
            }
        }
        if bytes.get(cursor) == Some(&b'{') {
            if let Some(close) = find_matching_delimiter(raw, cursor) {
                let region = &raw[decl_start..=close];
                if is_template_function(name, region) && seen.insert((decl_start, close)) {
                    templates.push(PreviewTemplate {
                        name: name.to_string(),
                        source: region.to_string(),
                        script_index,
                        offset: node.content_offset + decl_start,
                        line: local_line(node.line, raw, decl_start),
                    });
                }
            }
        }
        return;
    }
    // 箭头函数：找到顶层 `=>`。
    let mut scan = cursor;
    let mut arrow = None;
    while scan < bytes.len() {
        match bytes[scan] {
            b'\'' => scan = js_skip_string(raw, scan, b'\''),
            b'"' => scan = js_skip_string(raw, scan, b'"'),
            b'`' => scan = js_skip_template(raw, scan),
            b'/' if scan + 1 < bytes.len() && bytes[scan + 1] == b'/' => {
                scan = js_skip_line_comment(raw, scan);
            }
            b'/' if scan + 1 < bytes.len() && bytes[scan + 1] == b'*' => {
                scan = js_skip_block_comment(raw, scan);
            }
            b'=' if bytes.get(scan + 1) == Some(&b'>') => {
                arrow = Some(scan + 2);
                break;
            }
            b';' | b'\n' => break,
            _ => {
                scan += if bytes[scan] >= 0x80 {
                    raw[scan..].chars().next().map(char::len_utf8).unwrap_or(1)
                } else {
                    1
                };
            }
        }
    }
    let Some(after_arrow) = arrow else {
        return;
    };
    let body_start = js_skip_ws_comments(raw, after_arrow);
    let end = if bytes.get(body_start) == Some(&b'{') {
        find_matching_delimiter(raw, body_start).map(|close| close + 1)
    } else {
        arrow_expression_end(raw, body_start)
    };
    let Some(end) = end else {
        return;
    };
    let region = &raw[decl_start..end];
    if is_template_function(name, region) && seen.insert((decl_start, end)) {
        templates.push(PreviewTemplate {
            name: name.to_string(),
            source: region.to_string(),
            script_index,
            offset: node.content_offset + decl_start,
            line: local_line(node.line, raw, decl_start),
        });
    }
}

fn extract_templates(raw: &str, node: &Node, script_index: usize) -> Vec<PreviewTemplate> {
    let bytes = raw.as_bytes();
    let mut templates = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        match bytes[pos] {
            b'\'' => {
                pos = js_skip_string(raw, pos, b'\'');
                continue;
            }
            b'"' => {
                pos = js_skip_string(raw, pos, b'"');
                continue;
            }
            b'`' => {
                pos = js_skip_template(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'/' => {
                pos = js_skip_line_comment(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'*' => {
                pos = js_skip_block_comment(raw, pos);
                continue;
            }
            _ => {}
        }
        if !(bytes[pos].is_ascii_alphabetic() || bytes[pos] == b'_' || bytes[pos] == b'$') {
            pos += if bytes[pos] >= 0x80 {
                raw[pos..].chars().next().map(char::len_utf8).unwrap_or(1)
            } else {
                1
            };
            continue;
        }
        let start = pos;
        let (ident, after_ident) = read_js_ident(raw, pos);
        if ident == "function" {
            let mut cursor = js_skip_ws_comments(raw, after_ident);
            let (name, name_end) = read_js_ident(raw, cursor);
            if !name.is_empty() {
                cursor = js_skip_ws_comments(raw, name_end);
                if bytes.get(cursor) == Some(&b'(') {
                    if let Some(close) = find_matching_delimiter(raw, cursor) {
                        cursor = js_skip_ws_comments(raw, close + 1);
                        if bytes.get(cursor) == Some(&b'{') {
                            if let Some(body_close) = find_matching_delimiter(raw, cursor) {
                                let region = &raw[start..=body_close];
                                if is_template_function(&name, region)
                                    && seen.insert((start, body_close + 1))
                                {
                                    templates.push(PreviewTemplate {
                                        name,
                                        source: region.to_string(),
                                        script_index,
                                        offset: node.content_offset + start,
                                        line: local_line(node.line, raw, start),
                                    });
                                }
                                pos = body_close + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            pos = after_ident;
            continue;
        }
        if matches!(ident.as_str(), "const" | "let" | "var") {
            let mut cursor = js_skip_ws_comments(raw, after_ident);
            let (name, name_end) = read_js_ident(raw, cursor);
            if !name.is_empty() {
                cursor = js_skip_ws_comments(raw, name_end);
                if bytes.get(cursor) == Some(&b'=')
                    && !matches!(bytes.get(cursor + 1), Some(b'=' | b'>'))
                {
                    let after_eq = js_skip_ws_comments(raw, cursor + 1);
                    try_extract_assignment_template(
                        raw,
                        start,
                        &name,
                        after_eq,
                        node,
                        script_index,
                        &mut templates,
                        &mut seen,
                    );
                }
            }
            pos = after_ident;
            continue;
        }
        pos = after_ident;
    }
    templates
}

fn collect_js_function_names(raw: &str) -> Vec<String> {
    let bytes = raw.as_bytes();
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        match bytes[pos] {
            b'\'' => {
                pos = js_skip_string(raw, pos, b'\'');
                continue;
            }
            b'"' => {
                pos = js_skip_string(raw, pos, b'"');
                continue;
            }
            b'`' => {
                pos = js_skip_template(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'/' => {
                pos = js_skip_line_comment(raw, pos);
                continue;
            }
            b'/' if pos + 1 < bytes.len() && bytes[pos + 1] == b'*' => {
                pos = js_skip_block_comment(raw, pos);
                continue;
            }
            _ => {}
        }
        if !(bytes[pos].is_ascii_alphabetic() || bytes[pos] == b'_' || bytes[pos] == b'$') {
            pos += 1;
            continue;
        }
        let (ident, after_ident) = read_js_ident(raw, pos);
        if ident == "function" {
            let cursor = js_skip_ws_comments(raw, after_ident);
            let (name, _) = read_js_ident(raw, cursor);
            if !name.is_empty() && seen.insert(name.clone()) {
                names.push(name);
            }
        } else if matches!(ident.as_str(), "const" | "let" | "var") {
            let mut cursor = js_skip_ws_comments(raw, after_ident);
            let (name, name_end) = read_js_ident(raw, cursor);
            if !name.is_empty() {
                cursor = js_skip_ws_comments(raw, name_end);
                if bytes.get(cursor) == Some(&b'=') {
                    let after_eq = js_skip_ws_comments(raw, cursor + 1);
                    let tail = &raw[after_eq..];
                    if (tail.starts_with("function")
                        || tail.starts_with("async")
                        || (tail.starts_with('(') && tail.contains("=>")))
                        && seen.insert(name.clone())
                    {
                        names.push(name);
                    }
                }
            }
        }
        pos = after_ident;
    }
    names
}

fn js_features(raw: &str) -> Vec<String> {
    let lower = raw.to_ascii_lowercase();
    let rules: &[(&str, &str)] = &[
        ("document.getelementbyid", "dom_query"),
        ("document.queryselector", "dom_query"),
        ("queryselectorall", "dom_query"),
        ("getelementsbyname", "dom_query"),
        (".innerhtml", "dom_write"),
        ("textcontent", "dom_write"),
        ("appendchild", "dom_write"),
        ("createelement", "dom_write"),
        ("addeventlistener", "event_listener"),
        ("navigator.clipboard", "clipboard"),
        ("execcommand", "clipboard"),
        ("toast", "toast"),
        ("progress", "progress"),
        ("完成度", "progress"),
        ("math.random", "random"),
        ("settimeout", "timer"),
        ("setinterval", "timer"),
        ("fetch(", "network"),
        ("xmlhttprequest", "network"),
        ("websocket", "network"),
        ("eval(", "dynamic_eval"),
        ("new function", "dynamic_eval"),
        ("localstorage", "storage"),
        ("sessionstorage", "storage"),
        ("nextstep", "step_ui"),
        ("prevstep", "step_ui"),
        ("preview", "preview_ui"),
        ("confirm(", "dialog"),
        ("formdata", "form_state"),
        ("reset(", "form_state"),
    ];
    let mut features = Vec::new();
    for (needle, label) in rules {
        if lower.contains(needle) && !features.iter().any(|item| item == label) {
            features.push((*label).to_string());
        }
    }
    features
}

fn snippet(text: &str, limit: usize) -> String {
    let trimmed = text.trim();
    let collected: String = trimmed.chars().take(limit).collect();
    if trimmed.chars().count() > limit {
        format!("{collected}…")
    } else {
        collected
    }
}

#[derive(Debug, Clone)]
struct HandlerAgg {
    tag: String,
    attr: String,
    count: usize,
    first_offset: usize,
    first_line: usize,
    samples: Vec<String>,
}

fn collect_inline_handlers(node: &Node, out: &mut BTreeMap<(String, String), HandlerAgg>) {
    if node.is_element() {
        for attr in &node.attrs {
            if attr.name.starts_with("on") && attr.name.len() > 2 {
                let agg = out
                    .entry((node.tag.clone(), attr.name.clone()))
                    .or_insert_with(|| HandlerAgg {
                        tag: node.tag.clone(),
                        attr: attr.name.clone(),
                        count: 0,
                        first_offset: node.offset,
                        first_line: node.line,
                        samples: Vec::new(),
                    });
                agg.count += 1;
                let sample = snippet(&attr.value, 120);
                if agg.samples.len() < 3 && !agg.samples.contains(&sample) {
                    agg.samples.push(sample);
                }
            }
        }
    }
    for child in &node.children {
        collect_inline_handlers(child, out);
    }
}

fn collect_script_and_style_nodes<'a>(
    node: &'a Node,
    scripts: &mut Vec<&'a Node>,
    styles: &mut Vec<&'a Node>,
) {
    if node.tag == "script" {
        scripts.push(node);
    } else if node.tag == "style" {
        styles.push(node);
    }
    for child in &node.children {
        if child.tag != "#text" {
            collect_script_and_style_nodes(child, scripts, styles);
        }
    }
}

struct ScriptAnalysis {
    templates: Vec<PreviewTemplate>,
    presets: Vec<Preset>,
    unparsed: Vec<Json>,
    script_total: usize,
    script_dropped: usize,
    style_blocks: usize,
}

fn analyze_scripts(root: &Node, starts: &[usize], warnings: &mut Vec<Warning>) -> ScriptAnalysis {
    let mut script_nodes = Vec::new();
    let mut style_nodes = Vec::new();
    collect_script_and_style_nodes(root, &mut script_nodes, &mut style_nodes);
    let mut templates = Vec::new();
    let mut presets = Vec::new();
    let mut unparsed = Vec::new();
    let mut seen_presets = BTreeSet::new();
    let mut script_total = 0usize;
    let mut script_dropped = 0usize;
    let mut json_script_reports = Vec::new();

    for (index, node) in script_nodes.iter().enumerate() {
        let script_type = node
            .attr("type")
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let raw = node.raw.as_deref().unwrap_or("");
        if script_type == "application/json"
            || script_type == "application/ld+json"
            || script_type.ends_with("+json")
        {
            script_total += 1;
            match world_core::json::parse_str(raw) {
                Ok(value) if value.is_array() || value.is_object() => {
                    let name = node
                        .attr("id")
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("script_json_{index}"));
                    if seen_presets.insert(name.clone()) {
                        presets.push(Preset {
                            name,
                            kind: if value.is_array() {
                                "array".to_string()
                            } else {
                                "object".to_string()
                            },
                            value,
                            script_index: index,
                            line: node.line,
                            offset: node.offset,
                            source_kind: "json_script".to_string(),
                        });
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    push_warning(
                        warnings,
                        starts,
                        "SCRIPT_JSON_PARSE_FAILED",
                        format!("JSON 数据块解析失败：{error}"),
                        node.offset,
                    );
                    json_script_reports.push(Json::object(vec![
                        ("kind", Json::from("json_script_parse_failed")),
                        ("script_index", Json::from(index as u64)),
                        ("offset", Json::from(node.content_offset as u64)),
                        ("line", Json::from(node.line as u64)),
                        ("error", Json::from(error)),
                        ("dropped", Json::from(true)),
                    ]));
                }
            }
            continue;
        }
        script_total += 1;
        script_dropped += 1;
        if let Some(src) = node
            .attr("src")
            .map(str::trim)
            .filter(|src| !src.is_empty())
        {
            unparsed.push(Json::object(vec![
                ("kind", Json::from("external_script")),
                ("script_index", Json::from(index as u64)),
                ("src", Json::from(src.to_string())),
                ("offset", Json::from(node.offset as u64)),
                ("line", Json::from(node.line as u64)),
                ("fetched", Json::from(false)),
                ("dropped", Json::from(true)),
                ("reason", Json::from("只处理给定 HTML 文本，不抓取外链脚本")),
            ]));
            continue;
        }
        let block_templates = extract_templates(raw, node, index);
        let preserved_names = block_templates
            .iter()
            .map(|template| template.name.clone())
            .collect::<Vec<_>>();
        for template in block_templates {
            templates.push(template);
        }
        scan_presets(
            raw,
            node,
            index,
            starts,
            &mut seen_presets,
            &mut presets,
            &mut unparsed,
            warnings,
        );
        let function_names = collect_js_function_names(raw);
        let dropped_functions = function_names
            .iter()
            .filter(|name| !preserved_names.iter().any(|kept| kept == *name))
            .cloned()
            .collect::<Vec<_>>();
        unparsed.push(Json::object(vec![
            ("kind", Json::from("script_block")),
            ("script_index", Json::from(index as u64)),
            ("offset", Json::from(node.offset as u64)),
            ("content_offset", Json::from(node.content_offset as u64)),
            ("line", Json::from(node.line as u64)),
            ("chars", Json::from(raw.chars().count() as u64)),
            ("bytes", Json::from(raw.len() as u64)),
            (
                "features",
                Json::Array(
                    js_features(raw)
                        .into_iter()
                        .map(Json::from)
                        .collect::<Vec<_>>(),
                ),
            ),
            (
                "functions",
                Json::Array(
                    function_names
                        .into_iter()
                        .map(Json::from)
                        .collect::<Vec<_>>(),
                ),
            ),
            (
                "preserved_templates",
                Json::Array(
                    preserved_names
                        .into_iter()
                        .map(Json::from)
                        .collect::<Vec<_>>(),
                ),
            ),
            (
                "dropped_functions",
                Json::Array(
                    dropped_functions
                        .into_iter()
                        .map(Json::from)
                        .collect::<Vec<_>>(),
                ),
            ),
            ("dropped", Json::from(true)),
            (
                "reason",
                Json::from("固定文本模板已原样保留；其余 JS 交互外壳已丢弃，原文不写入产物"),
            ),
            ("preview", Json::from(snippet(raw, 160))),
        ]));
    }

    for report in json_script_reports {
        unparsed.push(report);
    }

    let mut handlers = BTreeMap::new();
    collect_inline_handlers(root, &mut handlers);
    for agg in handlers.values() {
        unparsed.push(Json::object(vec![
            ("kind", Json::from("inline_event_handler")),
            ("tag", Json::from(agg.tag.clone())),
            ("attr", Json::from(agg.attr.clone())),
            ("count", Json::from(agg.count as u64)),
            ("offset", Json::from(agg.first_offset as u64)),
            ("line", Json::from(agg.first_line as u64)),
            (
                "samples",
                Json::Array(agg.samples.iter().cloned().map(Json::from).collect()),
            ),
            ("dropped", Json::from(true)),
            (
                "reason",
                Json::from("内联事件处理器属于 UI 动态逻辑，未抽取；原文不改动"),
            ),
        ]));
    }

    ScriptAnalysis {
        templates,
        presets,
        unparsed,
        script_total,
        script_dropped,
        style_blocks: style_nodes.len(),
    }
}

fn mapping_rule(field: &FieldDraft) -> Option<Mapping> {
    let source = if !field.id.is_empty() {
        ("id", field.id.as_str())
    } else if !field.name.is_empty() {
        ("name", field.name.as_str())
    } else if !field.label.is_empty() {
        ("label", field.label.as_str())
    } else {
        ("composite", field.key.as_str())
    };
    let raw = source.1.to_ascii_lowercase();
    let compact: String = raw
        .chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '（' | '）' | '(' | ')' | '：' | ':'))
        .collect();
    let label_lower = field.label.to_ascii_lowercase();
    let label_compact: String = label_lower
        .chars()
        .filter(|ch| !matches!(ch, '_' | '-' | ' ' | '（' | '）' | '(' | ')' | '：' | ':'))
        .collect();

    let rule = |target: &str, confidence: &str, token: &str, reason: &str| {
        Some(Mapping {
            target: target.to_string(),
            confidence: confidence.to_string(),
            matched_by: source.0.to_string(),
            matched_token: token.to_string(),
            reason: reason.to_string(),
        })
    };

    let has = |words: &[&str]| -> Option<String> {
        for word in words {
            if compact == *word || label_compact == *word {
                return Some((*word).to_string());
            }
        }
        None
    };
    let contains = |words: &[&str]| -> Option<String> {
        for word in words {
            if compact.contains(word) || label_compact.contains(word) {
                return Some((*word).to_string());
            }
        }
        None
    };

    // 组合控件优先按类型映射。
    if field.kind == "composite" {
        let blob = format!("{} {} {}", compact, label_compact, field.input_type);
        if ["chip", "tag", "personality", "性格", "标签"]
            .iter()
            .any(|token| blob.contains(token))
        {
            return rule(
                "card.tags",
                "medium",
                "composite:chips",
                "组合控件含性格标签/chips 关键词，建议映射到 Persona 标签",
            );
        }
        if ["skill", "技能", "序列能力", "ability"]
            .iter()
            .any(|token| blob.contains(token))
        {
            return rule(
                "card.capabilities.skills",
                "medium",
                "composite:skills",
                "组合控件含技能/序列能力关键词，建议映射到能力分区",
            );
        }
        if ["relic", "oddit", "奇物", "item"]
            .iter()
            .any(|token| blob.contains(token))
        {
            return rule(
                "card.possessions.oddities",
                "medium",
                "composite:items",
                "组合控件含奇物/物品关键词，建议映射到持有物分区",
            );
        }
        if ["origin", "event", "起源", "事件"]
            .iter()
            .any(|token| blob.contains(token))
        {
            return rule(
                "card.identity.origin_event",
                "medium",
                "composite:origin",
                "组合控件含起源事件卡关键词，建议映射到角色身份锚定",
            );
        }
        return None;
    }

    if let Some(token) = has(&["name", "姓名", "名字", "角色名", "称呼"]) {
        return rule(
            "card.identity.name",
            "high",
            &token,
            "字段名与 Persona 姓名直接匹配",
        );
    }
    if let Some(token) = contains(&["playername", "personaname", "charname", "角色名", "姓名"])
    {
        return rule("card.identity.name", "high", &token, "字段名包含姓名关键词");
    }
    if let Some(token) = has(&["age", "年龄", "岁数"]) {
        return rule(
            "card.identity.age",
            "high",
            &token,
            "字段名与 Persona 年龄直接匹配",
        );
    }
    if let Some(token) = contains(&["age", "年龄"]) {
        return rule(
            "card.identity.age",
            "medium",
            &token,
            "字段名包含年龄关键词",
        );
    }
    if let Some(token) = has(&["gender", "sex", "性别"]) {
        return rule(
            "card.identity.gender",
            "medium",
            &token,
            "字段名与性别匹配，写入 Persona identity 扩展字段",
        );
    }
    if let Some(token) = contains(&["gender", "性别"]) {
        return rule(
            "card.identity.gender",
            "medium",
            &token,
            "字段名包含性别关键词",
        );
    }
    if let Some(token) = contains(&["job", "occupation", "职业", "身份", "背景"]) {
        return rule(
            "card.identity.background",
            "low",
            &token,
            "字段名包含职业/身份关键词，建议映射到背景（需人工确认）",
        );
    }
    if let Some(token) = contains(&["height", "身高"]) {
        return rule(
            "card.appearance.height",
            "medium",
            &token,
            "字段名包含身高关键词，建议映射到外貌分区",
        );
    }
    if let Some(token) = contains(&["weight", "体重"]) {
        return rule(
            "card.appearance.weight",
            "medium",
            &token,
            "字段名包含体重关键词，建议映射到外貌分区",
        );
    }
    if let Some(token) = contains(&["bodyshape", "bodytype", "体型", "身材", "体态"]) {
        return rule(
            "card.appearance.body_shape",
            "medium",
            &token,
            "字段名包含体型/身材关键词，建议映射到外貌分区",
        );
    }
    if let Some(token) = contains(&["appearance", "外貌", "长相", "容貌", "外表"]) {
        return rule(
            "card.appearance.description",
            "medium",
            &token,
            "字段名包含外貌关键词，建议映射到外貌分区",
        );
    }
    if let Some(token) = contains(&["clothing", "outfit", "穿着", "服装"]) {
        return rule(
            "card.appearance.clothing",
            "low",
            &token,
            "字段名包含穿着关键词，建议映射到外貌分区（低置信）",
        );
    }
    if let Some(token) = contains(&["speaking", "speech", "说话", "语气", "处事"]) {
        return rule(
            "card.psychology.speaking_style",
            "medium",
            &token,
            "字段名包含说话/处事关键词，建议映射到心理/性格分区",
        );
    }
    if let Some(token) = contains(&["personality", "性格"]) {
        return rule(
            "card.psychology.personality",
            "medium",
            &token,
            "字段名包含性格关键词，建议映射到心理分区",
        );
    }
    if let Some(token) = contains(&["desire", "欲望", "目标", "动机"]) {
        return rule(
            "card.psychology.desire",
            "medium",
            &token,
            "字段名包含核心欲望/目标关键词，建议映射到心理分区",
        );
    }
    if let Some(token) = contains(&["sequence", "序列"]) {
        return rule(
            "card.capabilities.sequence",
            "medium",
            &token,
            "字段名包含序列关键词，建议映射到能力分区",
        );
    }
    if let Some(token) = contains(&["ability", "能力描述", "核心能力", "能力"]) {
        return rule(
            "card.capabilities.description",
            "medium",
            &token,
            "字段名包含能力描述关键词，建议映射到能力分区",
        );
    }
    if let Some(token) = contains(&["origin", "起源补充", "起源"]) {
        return rule(
            "card.identity.origin_supplement",
            "low",
            &token,
            "字段名包含起源/补充经历关键词，建议映射到角色身份背景（需人工确认）",
        );
    }
    if let Some(token) = contains(&["vehicle", "载具", "座驾"]) {
        return rule(
            "card.possessions.vehicle",
            "medium",
            &token,
            "字段名包含载具关键词，建议映射到持有物分区",
        );
    }
    if let Some(token) = contains(&["sensitivity", "敏感度", "敏感"]) {
        return rule(
            "card.body_profile.sensitivity",
            "high",
            &token,
            "字段名包含敏感度关键词，建议映射到世界模型身体档案参数",
        );
    }
    if let Some(token) = contains(&["genitalsize", "size", "尺寸", "长度", "粗度", "围度"])
    {
        return rule(
            "card.body_profile.genital_anatomy.size",
            "medium",
            &token,
            "字段名包含尺寸关键词，建议映射到身体档案（需用户确认语义）",
        );
    }
    if let Some(token) = contains(&["foreskin", "circumcision", "包皮", "环切"]) {
        return rule(
            "card.body_profile.genital_anatomy.foreskin",
            "medium",
            &token,
            "字段名包含包皮关键词，建议映射到身体档案",
        );
    }
    if let Some(token) = contains(&["curvature", "curve", "弯曲"]) {
        return rule(
            "card.body_profile.genital_anatomy.curvature",
            "medium",
            &token,
            "字段名包含弯曲关键词，建议映射到身体档案",
        );
    }
    if let Some(token) = contains(&["threshold", "阈值", "耐受"]) {
        return rule(
            "card.body_profile.sensitivity.threshold",
            "low",
            &token,
            "字段名包含阈值关键词，建议由用户确认身体档案字段",
        );
    }
    if let Some(token) = contains(&["refractory", "不应期"]) {
        return rule(
            "card.physiology.refractory_period",
            "low",
            &token,
            "字段名包含不应期关键词，建议映射到生理分区",
        );
    }
    if let Some(token) = contains(&["genital", "性器", "私密特征"]) {
        return rule(
            "card.body_profile.genital_anatomy.description",
            "medium",
            &token,
            "字段名包含性器/私密特征关键词，建议映射到身体档案（需用户确认语义）",
        );
    }
    if let Some(token) = contains(&["sexualorientation", "orientation", "性取向"]) {
        return rule(
            "card.psychology.sexual_orientation",
            "low",
            &token,
            "字段名包含性取向关键词，建议映射到心理分区（需人工确认）",
        );
    }
    if let Some(token) = contains(&["fetish", "kink", "preference", "性癖", "偏好"]) {
        return rule(
            "card.preferences",
            "low",
            &token,
            "字段名包含偏好关键词，建议映射到 Persona preferences（需人工确认）",
        );
    }
    if let Some(token) = contains(&["body", "身体", "生理"]) {
        return rule(
            "card.body_profile.notes",
            "low",
            &token,
            "字段名包含身体/生理关键词，建议映射到身体档案备注",
        );
    }
    None
}

fn apply_mapping(field: &mut FieldDraft) {
    field.mapping = mapping_rule(field);
}

#[derive(Debug, Clone)]
struct SkeletonVar {
    path: String,
    leaf: String,
    ty: &'static str,
}

fn json_type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => {
            if value.is_integer() {
                "integer"
            } else {
                "number"
            }
        }
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

fn flatten_skeleton(value: &Json, prefix: &str, out: &mut Vec<SkeletonVar>) {
    match value {
        Json::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if child.is_object() {
                    flatten_skeleton(child, &path, out);
                } else {
                    out.push(SkeletonVar {
                        path,
                        leaf: key.clone(),
                        ty: json_type_name(child),
                    });
                }
            }
        }
        _ => {
            let leaf = prefix.rsplit('.').next().unwrap_or(prefix).to_string();
            out.push(SkeletonVar {
                path: prefix.to_string(),
                leaf,
                ty: json_type_name(value),
            });
        }
    }
}

fn embedded_model_config(root: &Node) -> Option<Json> {
    let mut scripts = Vec::new();
    let mut styles = Vec::new();
    collect_script_and_style_nodes(root, &mut scripts, &mut styles);
    for node in &scripts {
        let script_type = node
            .attr("type")
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let raw = node.raw.as_deref().unwrap_or("");
        if script_type == "application/json"
            || script_type == "application/ld+json"
            || script_type.ends_with("+json")
        {
            if let Ok(Json::Object(map)) = world_core::json::parse_str(raw) {
                if let Some(model_config) =
                    map.get("model_config").filter(|value| value.is_object())
                {
                    return Some(model_config.clone());
                }
                if map.contains_key(KEY_JSON)
                    || map.contains_key(KEY_TEMPLATE)
                    || map.contains_key(KEY_PROMPT)
                {
                    return Some(Json::Object(map));
                }
            }
            continue;
        }
        let needle = "model_config";
        let mut search = 0usize;
        while let Some(rel) = raw[search..].find(needle) {
            let start = search + rel;
            let mut cursor = js_skip_ws_comments(raw, start + needle.len());
            let bytes = raw.as_bytes();
            if matches!(bytes.get(cursor), Some(b':' | b'='))
                && !matches!(bytes.get(cursor + 1), Some(b'=' | b'>'))
            {
                cursor = js_skip_ws_comments(raw, cursor + 1);
                if bytes.get(cursor) == Some(&b'{') {
                    if let Some(end) = find_matching_delimiter(raw, cursor) {
                        if let Ok(Json::Object(map)) = parse_js_literal(&raw[cursor..=end]) {
                            if map.contains_key(KEY_JSON)
                                || map.contains_key(KEY_TEMPLATE)
                                || map.contains_key(KEY_PROMPT)
                            {
                                return Some(Json::Object(map));
                            }
                        }
                    }
                }
            }
            search = start + needle.len();
        }
    }
    None
}

#[derive(Debug, Clone)]
struct RefAgg {
    key: String,
    source: String,
    count: usize,
    first_offset: usize,
    first_line: usize,
}

fn add_ref(
    refs: &mut BTreeMap<(String, String), RefAgg>,
    key: &str,
    source: &str,
    offset: usize,
    line: usize,
) {
    let key = key.trim();
    if key.is_empty() {
        return;
    }
    let entry = refs
        .entry((source.to_string(), key.to_string()))
        .or_insert_with(|| RefAgg {
            key: key.to_string(),
            source: source.to_string(),
            count: 0,
            first_offset: offset,
            first_line: line,
        });
    entry.count += 1;
}

fn local_line_from_starts(starts: &[usize], global_offset: usize) -> usize {
    line_at(starts, global_offset)
}

fn collect_mustache_refs(
    text: &str,
    base_offset: usize,
    starts: &[usize],
    refs: &mut BTreeMap<(String, String), RefAgg>,
) {
    let mut search = 0usize;
    while let Some(rel) = text[search..].find("{{") {
        let start = search + rel;
        let inner_start = if text[start..].starts_with("{{{") {
            start + 3
        } else {
            start + 2
        };
        let Some(rel_end) = text[inner_start..].find("}}") else {
            break;
        };
        let inner_end = inner_start + rel_end;
        let inner = text[inner_start..inner_end].trim();
        search = inner_end + 2;
        if inner.is_empty()
            || inner.starts_with('!')
            || inner.starts_with('>')
            || inner.starts_with('^')
            || inner == "else"
        {
            continue;
        }
        let mut spec = inner;
        if let Some(stripped) = spec.strip_prefix('#') {
            spec = stripped.trim_start();
            let mut tokens = spec.split_whitespace();
            let first = tokens.next().unwrap_or("");
            if matches!(first, "if" | "unless" | "each" | "with") {
                spec = tokens.next().unwrap_or("");
            }
        }
        if spec.starts_with('/') || spec.starts_with('(') {
            continue;
        }
        let token = spec.split_whitespace().next().unwrap_or("").trim();
        if token.is_empty()
            || token.starts_with('@')
            || token == "this"
            || token == "."
            || token.starts_with("this.")
            || token.starts_with('.')
            || token.contains('=')
            || token.starts_with('"')
            || token.starts_with('\'')
            || token.chars().next().is_some_and(|ch| ch.is_ascii_digit())
            || matches!(token, "true" | "false" | "null" | "undefined")
        {
            continue;
        }
        let mut normalized = token.trim_matches(|ch| matches!(ch, '(' | ')' | ',' | ';'));
        while let Some(stripped) = normalized.strip_prefix("../") {
            normalized = stripped;
        }
        normalized = normalized.trim_end_matches('.');
        if !normalized.is_empty() {
            let global = base_offset + start;
            add_ref(
                refs,
                normalized,
                "mustache",
                global,
                local_line_from_starts(starts, global),
            );
        }
    }
}

fn parse_selector_refs(
    selector: &str,
    selector_offset: usize,
    starts: &[usize],
    refs: &mut BTreeMap<(String, String), RefAgg>,
) {
    let bytes = selector.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'#' {
            let mut cursor = pos + 1;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric()
                    || matches!(bytes[cursor], b'_' | b'-' | b':'))
            {
                cursor += 1;
            }
            if cursor > pos + 1 {
                add_ref(
                    refs,
                    &selector[pos + 1..cursor],
                    "dom_id",
                    selector_offset,
                    local_line_from_starts(starts, selector_offset),
                );
            }
            pos = cursor;
            continue;
        }
        if bytes[pos] == b'[' {
            let Some(rel_end) = selector[pos + 1..].find(']') else {
                break;
            };
            let inside = selector[pos + 1..pos + 1 + rel_end].trim();
            if let Some(rest) = inside.strip_prefix("name") {
                let rest = rest.trim_start();
                if let Some(rest) = rest.strip_prefix('=') {
                    let value = rest
                        .trim()
                        .trim_matches(|ch| matches!(ch, '"' | '\''))
                        .trim();
                    if !value.is_empty() {
                        add_ref(
                            refs,
                            value,
                            "dom_name",
                            selector_offset,
                            local_line_from_starts(starts, selector_offset),
                        );
                    }
                }
            }
            pos = pos + rel_end + 2;
            continue;
        }
        pos += 1;
    }
}

fn collect_dom_refs_from_text(
    text: &str,
    base_offset: usize,
    starts: &[usize],
    refs: &mut BTreeMap<(String, String), RefAgg>,
) {
    for (needle, kind) in [
        ("getElementById", "dom_id"),
        ("getElementsByName", "dom_name"),
        ("querySelectorAll", "selector"),
        ("querySelector", "selector"),
    ] {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find(needle) {
            let occurrence = search + rel;
            let before_ok =
                occurrence == 0 || !text.as_bytes()[occurrence - 1].is_ascii_alphanumeric();
            let mut cursor = occurrence + needle.len();
            if !before_ok {
                search = cursor;
                continue;
            }
            let bytes = text.as_bytes();
            cursor = js_skip_ws_comments(text, cursor);
            if bytes.get(cursor) != Some(&b'(') {
                search = cursor;
                continue;
            }
            cursor = js_skip_ws_comments(text, cursor + 1);
            let Some(quote) = bytes
                .get(cursor)
                .copied()
                .filter(|b| *b == b'"' || *b == b'\'' || *b == b'`')
            else {
                search = occurrence + needle.len();
                continue;
            };
            let parsed = if quote == b'`' {
                parse_js_template_literal(text, cursor)
            } else {
                parse_js_quoted(text, cursor, quote)
            };
            if let Ok((value, _)) = parsed {
                let global = base_offset + occurrence;
                let line = local_line_from_starts(starts, global);
                if kind == "selector" {
                    parse_selector_refs(&value, global, starts, refs);
                } else if !value.trim().is_empty() {
                    add_ref(refs, value.trim(), kind, global, line);
                }
            }
            search = occurrence + needle.len();
        }
    }
}

fn collect_data_attr_refs(
    node: &Node,
    starts: &[usize],
    refs: &mut BTreeMap<(String, String), RefAgg>,
) {
    if node.is_element() {
        for attr in &node.attrs {
            if matches!(
                attr.name.as_str(),
                "data-field" | "data-bind" | "data-variable"
            ) {
                let value = attr.value.trim();
                if !value.is_empty() {
                    add_ref(
                        refs,
                        value,
                        "data_attr",
                        node.offset,
                        local_line_from_starts(starts, node.offset),
                    );
                }
            }
            if attr.name.starts_with("on") && attr.name.len() > 2 {
                collect_dom_refs_from_text(&attr.value, node.offset, starts, refs);
            }
        }
    }
    for child in &node.children {
        collect_data_attr_refs(child, starts, refs);
    }
}

fn collect_four_piece_refs(html: &str, starts: &[usize], refs: &mut BTreeMap<String, RefAgg>) {
    let tokens = [KEY_JSON, KEY_TEMPLATE, KEY_PROMPT, KEY_ENABLED];
    for token in tokens {
        let mut search = 0usize;
        while let Some(rel) = html[search..].find(token) {
            let start = search + rel;
            let canonical = if token == KEY_ENABLED {
                "extend.ai_variable_enabled"
            } else {
                token
            };
            let before = &html[..start];
            let after = &html[start + token.len()..];
            let boundary_before = before
                .chars()
                .next_back()
                .map(|ch| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(true);
            let boundary_after = after
                .chars()
                .next()
                .map(|ch| !(ch.is_alphanumeric() || ch == '_'))
                .unwrap_or(true);
            if boundary_before && boundary_after {
                let entry = refs.entry(canonical.to_string()).or_insert_with(|| RefAgg {
                    key: canonical.to_string(),
                    source: "four_piece".to_string(),
                    count: 0,
                    first_offset: start,
                    first_line: local_line_from_starts(starts, start),
                });
                entry.count += 1;
            }
            search = start + token.len();
        }
    }
}

fn field_aliases(field: &FieldDraft) -> Vec<String> {
    let mut aliases = Vec::new();
    let mut push = |value: &str| {
        let trimmed = value.trim();
        if !trimmed.is_empty() && !aliases.iter().any(|item| item == trimmed) {
            aliases.push(trimmed.to_string());
        }
    };
    push(&field.key);
    push(&field.id);
    push(&field.name);
    if let Some(mapping) = &field.mapping {
        push(&mapping.target);
        if let Some(leaf) = mapping.target.rsplit('.').next() {
            push(leaf);
        }
        if let Some(rest) = mapping.target.strip_prefix("card.") {
            push(rest);
        }
    }
    aliases
}

fn expected_types(field: &FieldDraft) -> Vec<&'static str> {
    match field.kind.as_str() {
        "checkbox" => vec!["boolean"],
        "composite" => {
            if field.multiple {
                vec!["array", "object"]
            } else {
                vec!["array", "string", "object"]
            }
        }
        "select" => {
            if field.multiple {
                vec!["array"]
            } else {
                vec!["string"]
            }
        }
        "textarea" => vec!["string"],
        "input" => match field.input_type.as_str() {
            "number" | "range" => vec!["integer", "number"],
            "checkbox" => vec!["boolean"],
            _ => vec!["string"],
        },
        _ => vec!["string"],
    }
}

fn issue_json(
    kind: &str,
    code: &str,
    severity: &str,
    target: &str,
    message: impl Into<String>,
    source: &str,
) -> Json {
    Json::object(vec![
        ("kind", Json::from(kind)),
        ("code", Json::from(code)),
        ("severity", Json::from(severity)),
        ("target", Json::from(target)),
        ("message", Json::from(message.into())),
        ("source", Json::from(source)),
    ])
}

struct BindingResult {
    json: Json,
    issues: Vec<Json>,
    notices: Vec<String>,
}

fn validate_bindings(
    html: &str,
    root: &Node,
    fields: &[FieldDraft],
    model_config_arg: Option<&Json>,
    dom_ids: &BTreeSet<String>,
    starts: &[usize],
) -> BindingResult {
    let (model_config, source_kind) = if let Some(config) = model_config_arg {
        (Some(config.clone()), "argument")
    } else if let Some(config) = embedded_model_config(root) {
        (Some(config), "embedded_html")
    } else {
        (None, "not_provided")
    };

    let mut notices = Vec::new();
    let mut issues: Vec<Json> = Vec::new();
    let mut issue_keys: BTreeSet<String> = BTreeSet::new();
    let mut push_issue =
        |kind: &str, code: &str, severity: &str, target: &str, message: String, source: &str| {
            let dedupe = format!("{kind}|{code}|{target}|{message}");
            if issue_keys.insert(dedupe) {
                issues.push(issue_json(kind, code, severity, target, message, source));
            }
        };

    let mut field_keys = BTreeSet::new();
    for field in fields {
        for alias in field_aliases(field) {
            field_keys.insert(alias);
        }
    }

    let mut refs: BTreeMap<(String, String), RefAgg> = BTreeMap::new();
    collect_mustache_refs(html, 0, starts, &mut refs);
    let mut scripts = Vec::new();
    let mut styles = Vec::new();
    collect_script_and_style_nodes(root, &mut scripts, &mut styles);
    for script in &scripts {
        let script_type = script
            .attr("type")
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if script_type == "application/json"
            || script_type == "application/ld+json"
            || script_type.ends_with("+json")
        {
            continue;
        }
        if let Some(raw) = &script.raw {
            collect_dom_refs_from_text(raw, script.content_offset, starts, &mut refs);
        }
    }
    collect_data_attr_refs(root, starts, &mut refs);

    let mut four_refs: BTreeMap<String, RefAgg> = BTreeMap::new();
    collect_four_piece_refs(html, starts, &mut four_refs);

    // 四件与骨架解析。
    let mut detection_json = Json::Null;
    let mut present_pieces: Vec<String> = Vec::new();
    let mut skeleton_vars: Vec<SkeletonVar> = Vec::new();
    let mut skeleton_valid = false;
    let mut template_validation = Json::object(vec![
        ("checked", Json::from(false)),
        ("valid", Json::Null),
        ("message", Json::Null),
    ]);
    let mut skeleton_present = false;

    if let Some(config) = &model_config {
        let synthetic = Json::object(vec![("model_config", config.clone())]);
        let detection = WebPlatformVars::detect(&synthetic);
        detection_json = detection.to_json();
        if let Some(map) = config.as_object() {
            if map.contains_key(KEY_JSON) {
                present_pieces.push(KEY_JSON.to_string());
            }
            if map.contains_key(KEY_TEMPLATE) {
                present_pieces.push(KEY_TEMPLATE.to_string());
            }
            if map.contains_key(KEY_PROMPT) {
                present_pieces.push(KEY_PROMPT.to_string());
            }
            let enabled_present = map
                .get(KEY_EXTEND)
                .and_then(Json::as_object)
                .is_some_and(|extend| extend.contains_key(KEY_ENABLED));
            if enabled_present {
                present_pieces.push("extend.ai_variable_enabled".to_string());
            }
            if !detection.uses_panel() {
                push_issue(
                    "missing",
                    "PANEL_ABSENT",
                    "warning",
                    KEY_JSON,
                    "model_config 未包含网络平台变量四件（ai_variable_json / ai_variable_template / ai_variable_prompt）".to_string(),
                    "model_config",
                );
            }
            skeleton_present = map.contains_key(KEY_JSON);
            let mut skeleton_value: Option<Json> = None;
            match map.get(KEY_JSON) {
                Some(Json::String(text)) => match world_core::json::parse_str(text) {
                    Ok(value) if value.is_object() => skeleton_value = Some(value),
                    Ok(_) => push_issue(
                        "type_mismatch",
                        "SKELETON_NOT_OBJECT",
                        "error",
                        KEY_JSON,
                        "ai_variable_json 必须是合法 JSON 对象（不是数组/标量）".to_string(),
                        "model_config",
                    ),
                    Err(error) => push_issue(
                        "type_mismatch",
                        "SKELETON_INVALID",
                        "error",
                        KEY_JSON,
                        format!("ai_variable_json 不是合法 JSON：{error}"),
                        "model_config",
                    ),
                },
                Some(value) if value.is_object() => skeleton_value = Some(value.clone()),
                Some(Json::Null) | None => {}
                Some(_) => push_issue(
                    "type_mismatch",
                    "SKELETON_NOT_STRING",
                    "error",
                    KEY_JSON,
                    "ai_variable_json 必须是 JSON 对象文本（字符串）".to_string(),
                    "model_config",
                ),
            }
            if let Some(value) = &skeleton_value {
                flatten_skeleton(value, "", &mut skeleton_vars);
                skeleton_valid = true;
            }
            // 模板/提示词/开关类型检查。
            if let Some(template_value) = map.get(KEY_TEMPLATE).filter(|value| !value.is_null()) {
                if !template_value.is_string() {
                    push_issue(
                        "type_mismatch",
                        "TEMPLATE_NOT_STRING",
                        "error",
                        KEY_TEMPLATE,
                        "ai_variable_template 必须是字符串".to_string(),
                        "model_config",
                    );
                }
            }
            if let Some(prompt_value) = map.get(KEY_PROMPT).filter(|value| !value.is_null()) {
                if !prompt_value.is_string() {
                    push_issue(
                        "type_mismatch",
                        "PROMPT_NOT_STRING",
                        "warning",
                        KEY_PROMPT,
                        "ai_variable_prompt 必须是字符串".to_string(),
                        "model_config",
                    );
                }
            }
            if let Some(extend) = map.get(KEY_EXTEND).filter(|value| !value.is_null()) {
                if extend.as_object().is_none() {
                    push_issue(
                        "type_mismatch",
                        "EXTEND_NOT_OBJECT",
                        "warning",
                        "extend.ai_variable_enabled",
                        "model_config.extend 必须是对象".to_string(),
                        "model_config",
                    );
                }
                if let Some(extend_map) = extend.as_object() {
                    if let Some(enabled) =
                        extend_map.get(KEY_ENABLED).filter(|value| !value.is_null())
                    {
                        if !enabled.is_boolean() {
                            push_issue(
                                "type_mismatch",
                                "ENABLED_NOT_BOOL",
                                "warning",
                                "extend.ai_variable_enabled",
                                "extend.ai_variable_enabled 必须是布尔值".to_string(),
                                "model_config",
                            );
                        }
                    }
                }
            }
            if skeleton_valid {
                if let Some(Json::String(template)) = map.get(KEY_TEMPLATE) {
                    if !template.trim().is_empty() {
                        let skeleton_text = match map.get(KEY_JSON) {
                            Some(Json::String(text)) => text.clone(),
                            Some(other) if other.is_object() => other.to_json_string(),
                            _ => String::new(),
                        };
                        let prompt = map.get(KEY_PROMPT).and_then(Json::as_str).unwrap_or("");
                        let enabled = detection.enabled;
                        match WebPlatformVars::export(
                            &skeleton_text,
                            Some(template),
                            prompt,
                            enabled,
                        ) {
                            Ok(exported) => {
                                template_validation = Json::object(vec![
                                    ("checked", Json::from(true)),
                                    ("valid", Json::from(true)),
                                    ("message", Json::from("模板引用与骨架一致")),
                                ]);
                                for notice in exported.notices {
                                    notices.push(notice);
                                }
                            }
                            Err(error) => {
                                template_validation = Json::object(vec![
                                    ("checked", Json::from(true)),
                                    ("valid", Json::from(false)),
                                    ("message", Json::from(error.message.clone())),
                                ]);
                                push_issue(
                                    "undefined",
                                    "TEMPLATE_REF_UNDEFINED",
                                    "error",
                                    KEY_TEMPLATE,
                                    format!("ai_variable_template 校验失败：{}", error.message),
                                    "model_config",
                                );
                            }
                        }
                    }
                } else if map.get(KEY_TEMPLATE).is_some_and(|value| {
                    value.is_string() && value.as_str().is_some_and(|text| text.trim().is_empty())
                }) {
                    template_validation = Json::object(vec![
                        ("checked", Json::from(true)),
                        ("valid", Json::from(true)),
                        (
                            "message",
                            Json::from("ai_variable_template 为空串，跳过引用校验"),
                        ),
                    ]);
                } else if map.contains_key(KEY_TEMPLATE)
                    && !map.get(KEY_TEMPLATE).is_some_and(Json::is_string)
                {
                    template_validation = Json::object(vec![
                        ("checked", Json::from(false)),
                        ("valid", Json::from(false)),
                        ("message", Json::from("ai_variable_template 不是字符串")),
                    ]);
                }
            } else if skeleton_present {
                template_validation = Json::object(vec![
                    ("checked", Json::from(false)),
                    ("valid", Json::from(false)),
                    (
                        "message",
                        Json::from("ai_variable_json 骨架无效，未执行模板引用校验"),
                    ),
                ]);
            }
        }
        for key in FOUR_PIECES {
            if four_refs.contains_key(key) && !present_pieces.iter().any(|item| item == key) {
                push_issue(
                    "missing",
                    "MISSING_FOUR_PIECE",
                    "error",
                    key,
                    format!("HTML 引用了 {key}，但提供的 model_config 中缺少该变量"),
                    "four_piece",
                );
            }
        }
    } else {
        for key in four_refs.keys() {
            push_issue(
                "missing",
                "FOUR_PIECE_NOT_DECLARED",
                "warning",
                key,
                format!(
                    "HTML 引用了 {key}，但未提供 model_config/card，也未在 HTML 内发现嵌入的 model_config"
                ),
                "four_piece",
            );
        }
        if four_refs.is_empty() {
            notices.push(
                "未提供 model_config/card，HTML 内也未发现嵌入的变量四件；本次只按字段表做只读引用校验，四件变量存在性未验证。"
                    .to_string(),
            );
        }
    }

    // 引用解析。
    let mut resolved_refs: Vec<Json> = Vec::new();
    let mut used_field_keys: BTreeSet<String> = BTreeSet::new();
    let mut used_skeleton_indices: BTreeSet<usize> = BTreeSet::new();
    let mut record_reference = |agg: &RefAgg, resolved_as: &str| {
        resolved_refs.push(Json::object(vec![
            ("key", Json::from(agg.key.clone())),
            ("source", Json::from(agg.source.clone())),
            ("count", Json::from(agg.count as u64)),
            ("offset", Json::from(agg.first_offset as u64)),
            ("line", Json::from(agg.first_line as u64)),
            ("resolved", Json::from(resolved_as != "undefined")),
            ("resolved_as", Json::from(resolved_as)),
        ]));
    };

    let mut check_ref = |key: &str, source: &str, agg: &RefAgg| {
        let mut resolved_as = "undefined";
        if field_keys.contains(key) {
            resolved_as = "field";
            used_field_keys.insert(key.to_string());
        } else if let Some(index) = skeleton_vars
            .iter()
            .position(|var| var.path == key || var.leaf == key)
        {
            resolved_as = "skeleton";
            used_skeleton_indices.insert(index);
        } else if dom_ids.contains(key) {
            resolved_as = "dom_element";
        }
        record_reference(agg, resolved_as);
        if resolved_as == "undefined" {
            let severity = if source.starts_with("dom") {
                "warning"
            } else {
                "error"
            };
            push_issue(
                "undefined",
                if source.starts_with("dom") {
                    "UNDEFINED_DOM_REFERENCE"
                } else {
                    "UNDEFINED_REFERENCE"
                },
                severity,
                key,
                format!(
                    "HTML 引用了未定义的目标「{key}」（来源 {source}）；字段表与 ai_variable_json 骨架中均未找到"
                ),
                source,
            );
        }
    };

    for agg in refs.values() {
        check_ref(&agg.key, &agg.source, agg);
    }
    for agg in four_refs.values() {
        record_reference(
            agg,
            if present_pieces.iter().any(|item| item == &agg.key) {
                "four_piece"
            } else {
                "undefined"
            },
        );
    }

    if model_config.is_some() && skeleton_valid {
        let mut field_matched_indices: BTreeSet<usize> = BTreeSet::new();
        for field in fields {
            let aliases = field_aliases(field);
            let mut exact_match: Option<usize> = None;
            let mut leaf_match: Option<usize> = None;
            for (index, var) in skeleton_vars.iter().enumerate() {
                if aliases.iter().any(|alias| alias == &var.path) {
                    exact_match = Some(index);
                    break;
                }
                if leaf_match.is_none() && aliases.iter().any(|alias| alias == &var.leaf) {
                    leaf_match = Some(index);
                }
            }
            let matched = exact_match.or(leaf_match);
            if let Some(index) = matched {
                field_matched_indices.insert(index);
                let var = &skeleton_vars[index];
                let expected = expected_types(field);
                if var.ty != "null" && !expected.contains(&var.ty) {
                    push_issue(
                        "type_mismatch",
                        "FIELD_TYPE_MISMATCH",
                        "error",
                        &field.key,
                        format!(
                            "配置器字段 {}（kind={} type={}）与 ai_variable_json.{} 的类型 {} 不匹配（期望 {}）",
                            field.key,
                            field.kind,
                            field.input_type,
                            var.path,
                            var.ty,
                            expected.join("/")
                        ),
                        "field_table",
                    );
                }
            } else {
                push_issue(
                    "missing",
                    "FIELD_NOT_IN_SKELETON",
                    "warning",
                    &field.key,
                    format!(
                        "配置器字段 {} 未在 ai_variable_json 骨架中找到对应变量（若只是额外 Persona 字段可忽略）",
                        field.key
                    ),
                    "field_table",
                );
            }
        }
        for (index, var) in skeleton_vars.iter().enumerate() {
            if field_matched_indices.contains(&index)
                || used_skeleton_indices.contains(&index)
                || used_field_keys
                    .iter()
                    .any(|key| key == &var.leaf || key == &var.path)
            {
                continue;
            }
            push_issue(
                "unused",
                "SKELETON_VAR_UNUSED",
                "warning",
                &var.path,
                format!(
                    "ai_variable_json 声明了 {}（类型 {}），但配置器字段表与 HTML 引用均未使用",
                    var.path, var.ty
                ),
                "skeleton",
            );
        }
    } else if model_config.is_some() && !skeleton_valid && skeleton_present {
        notices.push(
            "ai_variable_json 无法解析为对象骨架，字段表与骨架的逐项对齐未执行。".to_string(),
        );
    }

    for notice in &notices {
        let _ = notice;
    }

    issues.sort_by(|left, right| {
        let key = |value: &Json| {
            (
                value
                    .get("kind")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                value
                    .get("code")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                value
                    .get("target")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        };
        key(left).cmp(&key(right))
    });

    let four_pieces_json = Json::object(vec![
        (
            "keys",
            Json::Array(FOUR_PIECES.iter().map(|key| Json::from(*key)).collect()),
        ),
        (
            "present",
            Json::Array(present_pieces.iter().cloned().map(Json::from).collect()),
        ),
        (
            "referenced",
            Json::Array(four_refs.keys().cloned().map(Json::from).collect()),
        ),
        ("detected", detection_json),
    ]);
    let skeleton_fields_json = Json::Array(
        skeleton_vars
            .iter()
            .map(|var| {
                Json::object(vec![
                    ("path", Json::from(var.path.clone())),
                    ("leaf", Json::from(var.leaf.clone())),
                    ("type", Json::from(var.ty)),
                ])
            })
            .collect(),
    );

    let references_json = Json::Array(resolved_refs);
    let issues_json = Json::Array(issues.clone());
    let notices_json = Json::Array(notices.iter().cloned().map(Json::from).collect());
    let json = Json::object(vec![
        ("model_config_source", Json::from(source_kind)),
        ("four_pieces", four_pieces_json),
        ("skeleton_fields", skeleton_fields_json),
        ("template_validation", template_validation),
        ("references", references_json),
        ("issues", issues_json),
        ("notices", notices_json),
    ]);
    BindingResult {
        json,
        issues,
        notices,
    }
}

pub fn import_html(html: &str, model_config: Option<&Json>) -> Result<Json, WebConfiguratorError> {
    if html.trim().is_empty() {
        return Err(WebConfiguratorError::new("HTML 内容为空"));
    }
    if let Some(config) = model_config {
        if !config.is_object() {
            return Err(WebConfiguratorError::new("model_config 必须是 JSON 对象"));
        }
    }
    let parsed = parse_html(html);
    let starts = line_starts(html);
    let mut warnings = parsed.warnings.clone();

    let mut labels_by_id = BTreeMap::new();
    let mut labels_by_offset = BTreeMap::new();
    let mut required_by_offset = BTreeMap::new();
    collect_labels(&parsed.root, &mut labels_by_id, &mut labels_by_offset);
    collect_implicit_labels(
        &parsed.root,
        None,
        &mut labels_by_offset,
        &mut required_by_offset,
    );

    let mut walk = FieldWalk {
        labels_by_id,
        labels_by_offset,
        required_by_offset,
        fields: Vec::new(),
        unknown_fields: Vec::new(),
        seq: 0,
        input_total: 0,
        select_total: 0,
        textarea_total: 0,
    };
    walk_fields(&parsed.root, GROUP_NONE, &mut walk);

    let script_analysis = analyze_scripts(&parsed.root, &starts, &mut warnings);
    let mut candidates = Vec::new();
    collect_composites(&parsed.root, GROUP_NONE, &mut candidates);
    let selected_composites = choose_composites(candidates);
    let mut composite_total = 0usize;
    for (index, candidate) in selected_composites.into_iter().enumerate() {
        let field = composite_to_field(candidate, index + 1, &mut walk, &script_analysis.presets);
        if field.options.is_empty() {
            continue;
        }
        composite_total += 1;
        walk.fields.push(field);
    }

    walk.fields.sort_by(|left, right| {
        left.offset
            .cmp(&right.offset)
            .then_with(|| left.key.cmp(&right.key))
    });
    for field in &mut walk.fields {
        apply_mapping(field);
    }
    warnings.sort_by_key(|warning| (warning.offset, warning.code.clone()));

    let mut dom_ids = BTreeSet::new();
    collect_dom_ids(&parsed.root, &mut dom_ids);
    let binding = validate_bindings(
        html,
        &parsed.root,
        &walk.fields,
        model_config,
        &dom_ids,
        &starts,
    );

    let mut suggestions = Vec::new();
    let mut unmapped = Vec::new();
    let mut options_total = 0usize;
    let mut checkbox_total = 0usize;
    let mut value_fields_total = 0usize;
    for field in &walk.fields {
        options_total += field.options.len();
        if field.kind == "checkbox" {
            checkbox_total += 1;
        }
        if field.kind != "composite" {
            value_fields_total += 1;
        }
        if let Some(mapping) = &field.mapping {
            suggestions.push(Json::object(vec![
                ("field_key", Json::from(field.key.clone())),
                ("field_label", Json::from(field.label.clone())),
                ("target", Json::from(mapping.target.clone())),
                ("confidence", Json::from(mapping.confidence.clone())),
                ("matched_by", Json::from(mapping.matched_by.clone())),
                ("matched_token", Json::from(mapping.matched_token.clone())),
                ("reason", Json::from(mapping.reason.clone())),
                ("suggested_value", field.default_value.clone()),
                ("value_source", Json::from(field.value_source.clone())),
                ("applied", Json::from(false)),
            ]));
        } else {
            unmapped.push(Json::from(field.key.clone()));
        }
    }

    let persona_card = Json::object(vec![
        ("schema_version", Json::from(1u32)),
        ("role_type", Json::from("player")),
        (
            "identity",
            Json::object(vec![("name", Json::from("")), ("age", Json::Null)]),
        ),
        ("body_profile", Json::object(Vec::new())),
        ("tags", Json::Array(Vec::new())),
    ]);
    let persona = Json::object(vec![
        ("persona_id", Json::from("")),
        ("card", persona_card),
        ("avatar", Json::Null),
        (
            "meta",
            Json::object(vec![
                ("status", Json::from("draft_requires_review")),
                ("source_format", Json::from("web-configurator-html")),
                ("applied_to_save", Json::from(false)),
            ]),
        ),
        ("world_overrides", Json::object(Vec::new())),
        ("private_fields", Json::Array(Vec::new())),
    ]);
    let draft_persona = Json::object(vec![
        ("status", Json::from("draft_requires_review")),
        ("requires_human_review", Json::from(true)),
        (
            "note",
            Json::from(
                "只读抽取的 Persona 草稿；mapping_suggestions 仅给映射建议，不自动写入存档。",
            ),
        ),
        ("persona", persona),
        ("mapping_suggestions", Json::Array(suggestions.clone())),
        ("unmapped_field_keys", Json::Array(unmapped)),
    ]);

    let fields_json = Json::Array(walk.fields.iter().map(FieldDraft::to_json).collect());
    let templates_json = Json::Array(
        script_analysis
            .templates
            .iter()
            .map(PreviewTemplate::to_json)
            .collect(),
    );
    let presets_json = Json::Array(
        script_analysis
            .presets
            .iter()
            .map(Preset::to_json)
            .collect(),
    );

    let mut notices = binding.notices.clone();
    if script_analysis.templates.is_empty() {
        notices
            .push("未发现 generatePreview 等固定文本模板；preview_template 为空数组。".to_string());
    }
    if model_config.is_none() {
        // validate_bindings 已写提示，避免重复。
    }
    notices.sort();
    notices.dedup();

    let issues = binding.issues;
    let count_kind = |kind: &str| {
        issues
            .iter()
            .filter(|issue| issue.get("kind").and_then(Json::as_str) == Some(kind))
            .count() as u64
    };
    let warnings_json = Json::Array(warnings.iter().map(Warning::to_json).collect());
    let unknown_json = Json::Array(walk.unknown_fields.clone());
    let unparsed_json = Json::Array(script_analysis.unparsed.clone());
    let issues_json = Json::Array(issues.clone());

    let summary = Json::object(vec![
        ("input", Json::from(walk.input_total as u64)),
        ("select", Json::from(walk.select_total as u64)),
        ("textarea", Json::from(walk.textarea_total as u64)),
        ("checkbox", Json::from(checkbox_total as u64)),
        ("composite", Json::from(composite_total as u64)),
        ("form_fields_total", Json::from(value_fields_total as u64)),
        ("configurator_fields", Json::from(walk.fields.len() as u64)),
        ("options_total", Json::from(options_total as u64)),
        ("draft_persona_mapped", Json::from(suggestions.len() as u64)),
        (
            "preview_templates",
            Json::from(script_analysis.templates.len() as u64),
        ),
        ("presets", Json::from(script_analysis.presets.len() as u64)),
        (
            "script_blocks",
            Json::from(script_analysis.script_total as u64),
        ),
        (
            "script_blocks_dropped",
            Json::from(script_analysis.script_dropped as u64),
        ),
        (
            "style_blocks_dropped",
            Json::from(script_analysis.style_blocks as u64),
        ),
        (
            "unparsed_dynamic_logic",
            Json::from(unparsed_json.as_array().map_or(0, Vec::len) as u64),
        ),
        (
            "unknown_fields",
            Json::from(unknown_json.as_array().map_or(0, Vec::len) as u64),
        ),
        (
            "parse_warnings",
            Json::from(warnings_json.as_array().map_or(0, Vec::len) as u64),
        ),
        (
            "binding_issues",
            Json::from(issues_json.as_array().map_or(0, Vec::len) as u64),
        ),
        ("binding_missing", Json::from(count_kind("missing"))),
        ("binding_undefined", Json::from(count_kind("undefined"))),
        ("binding_unused", Json::from(count_kind("unused"))),
        (
            "binding_type_mismatch",
            Json::from(count_kind("type_mismatch")),
        ),
        ("html_modified", Json::from(false)),
        ("draft_requires_review", Json::from(true)),
    ]);

    let report = Json::object(vec![
        ("summary", summary),
        (
            "extracted",
            Json::object(vec![
                (
                    "by_tag",
                    Json::object(vec![
                        ("input", Json::from(walk.input_total as u64)),
                        ("select", Json::from(walk.select_total as u64)),
                        ("textarea", Json::from(walk.textarea_total as u64)),
                        ("composite", Json::from(composite_total as u64)),
                    ]),
                ),
                ("checkbox", Json::from(checkbox_total as u64)),
                ("options_total", Json::from(options_total as u64)),
            ]),
        ),
        ("unparsed_dynamic_logic", unparsed_json),
        ("unknown_fields", unknown_json),
        ("parse_warnings", warnings_json),
        ("binding_issues", issues_json),
        (
            "notices",
            Json::Array(notices.iter().cloned().map(Json::from).collect()),
        ),
    ]);

    Ok(Json::object(vec![
        ("format", Json::from(FORMAT)),
        ("schema_version", Json::from(SCHEMA_VERSION)),
        ("draft_persona", draft_persona),
        ("configurator_fields", fields_json),
        ("preview_template", templates_json),
        ("presets", presets_json),
        ("variable_bindings", binding.json),
        ("report", report),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field_by_key<'a>(result: &'a Json, key: &str) -> &'a Json {
        result
            .get("configurator_fields")
            .and_then(Json::as_array)
            .and_then(|fields| {
                fields
                    .iter()
                    .find(|field| field.get("key").and_then(Json::as_str) == Some(key))
            })
            .unwrap_or_else(|| panic!("缺少字段 {key}"))
    }

    #[test]
    fn extracts_labels_options_defaults_ranges_checkbox_groups() {
        let html = r#"
        <form>
          <fieldset>
            <legend>基础信息</legend>
            <label for="name">姓名</label>
            <input id="name" name="name" type="text" value="阿岚" required placeholder="请输入姓名">
            <label>年龄<input id="age" name="age" type="number" min="18" max="99" step="1" value="24"></label>
            <label for="gender">性别</label>
            <select id="gender" name="gender" required>
              <option value="male">男</option>
              <option value="female" selected>女</option>
            </select>
            <label for="bio">简介</label>
            <textarea id="bio" name="bio" maxlength="200" required>默认简介</textarea>
            <label><input type="checkbox" id="agree" name="agree" checked required> 同意</label>
          </fieldset>
          <div data-group="偏好">
            <label for="tags">标签</label>
            <select id="tags" name="tags" multiple>
              <optgroup label="甲组"><option value="a">甲</option></optgroup>
              <optgroup label="乙组"><option value="b" selected>乙</option></optgroup>
            </select>
          </div>
        </form>"#;
        let result = import_html(html, None).expect("import");
        let summary = result.get("report").and_then(|r| r.get("summary")).unwrap();
        assert_eq!(summary.get("input").and_then(Json::as_u64), Some(3));
        assert_eq!(summary.get("select").and_then(Json::as_u64), Some(2));
        assert_eq!(summary.get("textarea").and_then(Json::as_u64), Some(1));
        assert_eq!(summary.get("checkbox").and_then(Json::as_u64), Some(1));

        let name = field_by_key(&result, "name");
        assert_eq!(name.get("label").and_then(Json::as_str), Some("姓名"));
        assert_eq!(name.get("group").and_then(Json::as_str), Some("基础信息"));
        assert_eq!(name.get("required").and_then(Json::as_bool), Some(true));
        assert_eq!(
            name.get("default_value").and_then(Json::as_str),
            Some("阿岚")
        );
        assert_eq!(
            name.get("placeholder").and_then(Json::as_str),
            Some("请输入姓名")
        );
        assert_eq!(
            name.get("mapping_target").and_then(Json::as_str),
            Some("card.identity.name")
        );

        let age = field_by_key(&result, "age");
        assert_eq!(age.get("label").and_then(Json::as_str), Some("年龄"));
        assert_eq!(age.get("min").and_then(Json::as_i64), Some(18));
        assert_eq!(age.get("max").and_then(Json::as_i64), Some(99));
        assert_eq!(age.get("default_value").and_then(Json::as_i64), Some(24));
        assert_eq!(age.get("required").and_then(Json::as_bool), Some(false));

        let gender = field_by_key(&result, "gender");
        assert_eq!(
            gender.get("default_value").and_then(Json::as_str),
            Some("female")
        );
        let options = gender.get("options").and_then(Json::as_array).unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].get("value").and_then(Json::as_str), Some("male"));
        assert_eq!(
            options[1].get("selected").and_then(Json::as_bool),
            Some(true)
        );

        let bio = field_by_key(&result, "bio");
        assert_eq!(
            bio.get("default_value").and_then(Json::as_str),
            Some("默认简介")
        );
        assert_eq!(bio.get("max_length").and_then(Json::as_u64), Some(200));
        assert_eq!(bio.get("required").and_then(Json::as_bool), Some(true));

        let agree = field_by_key(&result, "agree");
        assert_eq!(agree.get("kind").and_then(Json::as_str), Some("checkbox"));
        assert_eq!(
            agree.get("default_value").and_then(Json::as_bool),
            Some(true)
        );
        assert_eq!(agree.get("required").and_then(Json::as_bool), Some(true));

        let tags = field_by_key(&result, "tags");
        assert_eq!(tags.get("group").and_then(Json::as_str), Some("偏好"));
        assert_eq!(tags.get("multiple").and_then(Json::as_bool), Some(true));
        assert_eq!(tags.get("default_value").and_then(Json::as_str), Some("b"));
        let options = tags.get("options").and_then(Json::as_array).unwrap();
        assert_eq!(options[0].get("group").and_then(Json::as_str), Some("甲组"));
        assert_eq!(options[1].get("group").and_then(Json::as_str), Some("乙组"));
    }

    #[test]
    fn extracts_composites_preserves_preview_and_reports_dropped_js() {
        let html = r#"
        <h2>性格标签</h2>
        <div id="personality" class="chips">
          <span class="chip" data-value="冷静" data-selected="true">冷静</span>
          <span class="chip" data-value="冲动">冲动</span>
        </div>
        <h2>技能与奇物</h2>
        <div id="skills" class="skill-list">
          <div class="skill-card" data-value="驾驶">驾驶 <button type="button">选择</button></div>
          <div class="skill-card" data-value="格斗">格斗</div>
        </div>
        <section>
          <h3>起源事件卡</h3>
          <div id="origins" class="origin-cards">
            <div class="origin-card" data-origin="公路"><h4>公路事故</h4><p>雨夜</p></div>
            <div class="origin-card" data-origin="车站"><h4>末班车站</h4></div>
          </div>
        </section>
        <script>
        const SERIAL_TYPES = [{value:"a", label:"序列甲"}, {value:"b", label:"序列乙",}];
        const RANDOM_TABLE = ["晴", "雨", "雪"];
        function generatePreview(data) {
          return `姓名：${data.name}\n序列：${data.serial}`;
        }
        function nextStep() { document.getElementById('preview').innerHTML = 'x'; }
        function copyText() { navigator.clipboard.writeText('x'); }
        </script>"#;
        let result = import_html(html, None).expect("import");
        let summary = result.get("report").and_then(|r| r.get("summary")).unwrap();
        assert_eq!(summary.get("composite").and_then(Json::as_u64), Some(3));

        let fields = result
            .get("configurator_fields")
            .and_then(Json::as_array)
            .unwrap();
        let composites = fields
            .iter()
            .filter(|field| field.get("kind").and_then(Json::as_str) == Some("composite"))
            .collect::<Vec<_>>();
        assert_eq!(composites.len(), 3);
        let personality = field_by_key(&result, "personality");
        assert_eq!(
            personality.get("type").and_then(Json::as_str),
            Some("chips")
        );
        let options = personality.get("options").and_then(Json::as_array).unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].get("value").and_then(Json::as_str), Some("冷静"));
        assert_eq!(
            options[0].get("selected").and_then(Json::as_bool),
            Some(true)
        );
        let selected = personality
            .get("default_value")
            .and_then(Json::as_array)
            .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].as_str(), Some("冷静"));
        assert_eq!(
            personality.get("mapping_target").and_then(Json::as_str),
            Some("card.tags")
        );

        let skills = field_by_key(&result, "skills");
        let options = skills.get("options").and_then(Json::as_array).unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].get("value").and_then(Json::as_str), Some("驾驶"));
        assert_eq!(options[1].get("value").and_then(Json::as_str), Some("格斗"));

        let origins = field_by_key(&result, "origins");
        let options = origins.get("options").and_then(Json::as_array).unwrap();
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].get("value").and_then(Json::as_str), Some("公路"));
        assert!(
            options[0]
                .get("label")
                .and_then(Json::as_str)
                .is_some_and(|text| text.contains("公路事故") && text.contains("雨夜"))
        );
        assert_eq!(
            origins.get("label").and_then(Json::as_str),
            Some("起源事件卡")
        );

        let templates = result
            .get("preview_template")
            .and_then(Json::as_array)
            .unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(
            templates[0].get("name").and_then(Json::as_str),
            Some("generatePreview")
        );
        let source = templates[0].get("source").and_then(Json::as_str).unwrap();
        assert!(html.contains(source), "预览模板必须逐字来自原 HTML");
        assert!(source.contains("return `姓名：${data.name}\\n序列：${data.serial}`;"));
        assert_eq!(
            templates[0].get("sha256").and_then(Json::as_str),
            Some(world_core::sha256_hex(source.as_bytes()).as_str())
        );

        let presets = result.get("presets").and_then(Json::as_array).unwrap();
        let names = presets
            .iter()
            .filter_map(|preset| preset.get("name").and_then(Json::as_str))
            .collect::<Vec<_>>();
        assert!(names.contains(&"SERIAL_TYPES"));
        assert!(names.contains(&"RANDOM_TABLE"));
        let serial_types = presets
            .iter()
            .find(|preset| preset.get("name").and_then(Json::as_str) == Some("SERIAL_TYPES"))
            .unwrap();
        assert_eq!(
            serial_types
                .get("value")
                .and_then(Json::as_array)
                .map(Vec::len),
            Some(2)
        );
        assert_eq!(
            serial_types
                .get("value")
                .and_then(Json::as_array)
                .and_then(|items| items.first())
                .and_then(|item| item.get("label"))
                .and_then(Json::as_str),
            Some("序列甲")
        );

        let unparsed = result
            .get("report")
            .and_then(|r| r.get("unparsed_dynamic_logic"))
            .and_then(Json::as_array)
            .unwrap();
        let block = unparsed
            .iter()
            .find(|entry| entry.get("kind").and_then(Json::as_str) == Some("script_block"))
            .unwrap();
        assert_eq!(block.get("dropped").and_then(Json::as_bool), Some(true));
        let features = block
            .get("features")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<_>>();
        assert!(features.contains(&"dom_write"));
        assert!(features.contains(&"clipboard"));
        let dropped = block
            .get("dropped_functions")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<_>>();
        assert!(dropped.contains(&"nextStep"));
        assert!(dropped.contains(&"copyText"));
        assert!(!dropped.contains(&"generatePreview"));
        let summary_unparsed = result
            .get("report")
            .and_then(|r| r.get("summary"))
            .and_then(|s| s.get("unparsed_dynamic_logic"))
            .and_then(Json::as_u64)
            .unwrap();
        assert!(summary_unparsed >= 1);
        assert_eq!(
            result
                .get("report")
                .and_then(|r| r.get("summary"))
                .and_then(|s| s.get("html_modified"))
                .and_then(Json::as_bool),
            Some(false)
        );
    }

    #[test]
    fn malformed_html_does_not_panic_and_reports_warnings() {
        let malformed = "<div><p>未闭合</div></nope><input id=x value=\"broken><script>function generatePreview(){return `x`;}</script>";
        let result = import_html(malformed, None).expect("malformed html 仍应产出报告");
        let warnings = result
            .get("report")
            .and_then(|r| r.get("parse_warnings"))
            .and_then(Json::as_array)
            .unwrap();
        assert!(!warnings.is_empty(), "畸形 HTML 必须列出解析告警");
        let summary = result.get("report").and_then(|r| r.get("summary")).unwrap();
        assert_eq!(
            summary.get("html_modified").and_then(Json::as_bool),
            Some(false)
        );
        assert!(
            summary
                .get("parse_warnings")
                .and_then(Json::as_u64)
                .unwrap_or(0)
                >= 1
        );
        assert!(import_html(" \n\t", None).is_err());
    }

    #[test]
    fn binding_validation_reports_missing_undefined_unused_and_type_mismatch() {
        let html = r#"
        <form>
          <input id="name" name="name" type="text">
          <input id="age" name="age" type="number">
          <input id="extra_field" name="extra_field" type="text">
        </form>
        <script>
        const title = "{{name}} {{unknown_ref}}";
        document.getElementById('age').value = 1;
        document.getElementById('ghost').value = 2;
        const prompt = model_config.ai_variable_prompt;
        </script>"#;
        let config = world_core::json::parse_str(
            r#"{
              "ai_variable_json": "{\"name\":\"\",\"age\":\"不是数字\",\"unused_var\":0}",
              "ai_variable_template": "{{name}} {{missing_template_var}}",
              "extend": {"ai_variable_enabled": true}
            }"#,
        )
        .unwrap();
        let result = import_html(html, Some(&config)).expect("import");
        let bindings = result.get("variable_bindings").unwrap();
        let issues = bindings.get("issues").and_then(Json::as_array).unwrap();
        let issue_kinds = issues
            .iter()
            .filter_map(|issue| issue.get("kind").and_then(Json::as_str))
            .collect::<Vec<_>>();
        for kind in ["missing", "undefined", "unused", "type_mismatch"] {
            assert!(
                issue_kinds.contains(&kind),
                "缺少绑定问题类型 {kind}: {issue_kinds:?}"
            );
        }
        let codes = issues
            .iter()
            .filter_map(|issue| issue.get("code").and_then(Json::as_str))
            .collect::<Vec<_>>();
        assert!(codes.contains(&"MISSING_FOUR_PIECE"));
        assert!(codes.contains(&"UNDEFINED_REFERENCE"));
        assert!(codes.contains(&"UNDEFINED_DOM_REFERENCE"));
        assert!(codes.contains(&"FIELD_NOT_IN_SKELETON"));
        assert!(codes.contains(&"SKELETON_VAR_UNUSED"));
        assert!(codes.contains(&"FIELD_TYPE_MISMATCH"));
        assert!(codes.contains(&"TEMPLATE_REF_UNDEFINED"));
        assert_eq!(
            bindings
                .get("template_validation")
                .and_then(|t| t.get("valid"))
                .and_then(Json::as_bool),
            Some(false)
        );
        let present = bindings
            .get("four_pieces")
            .and_then(|f| f.get("present"))
            .and_then(Json::as_array)
            .unwrap();
        assert!(
            present
                .iter()
                .filter_map(Json::as_str)
                .any(|key| key == "ai_variable_json")
        );
        assert!(
            present
                .iter()
                .filter_map(Json::as_str)
                .any(|key| key == "extend.ai_variable_enabled")
        );
        let summary = result.get("report").and_then(|r| r.get("summary")).unwrap();
        assert!(
            summary
                .get("binding_missing")
                .and_then(Json::as_u64)
                .unwrap_or(0)
                >= 1
        );
        assert!(
            summary
                .get("binding_undefined")
                .and_then(Json::as_u64)
                .unwrap_or(0)
                >= 1
        );
        assert!(
            summary
                .get("binding_unused")
                .and_then(Json::as_u64)
                .unwrap_or(0)
                >= 1
        );
        assert!(
            summary
                .get("binding_type_mismatch")
                .and_then(Json::as_u64)
                .unwrap_or(0)
                >= 1
        );
    }

    #[test]
    fn embedded_model_config_is_read_only_validated() {
        let html = r#"
        <label for="name">姓名</label><input id="name" type="text">
        <script type="application/json" id="cfg">
        {"model_config": {
          "ai_variable_json": "{\"name\":\"\"}",
          "ai_variable_template": "<p>{{name}}</p>",
          "ai_variable_prompt": "保持简洁",
          "extend": {"ai_variable_enabled": true}
        }}
        </script>
        <script>const UI_STEPS = ["一", "二"]; function nextStep(){ document.getElementById('name').value='x'; }</script>"#;
        let result = import_html(html, None).expect("import");
        let bindings = result.get("variable_bindings").unwrap();
        assert_eq!(
            bindings.get("model_config_source").and_then(Json::as_str),
            Some("embedded_html")
        );
        assert_eq!(
            bindings
                .get("template_validation")
                .and_then(|t| t.get("valid"))
                .and_then(Json::as_bool),
            Some(true)
        );
        let issues = bindings.get("issues").and_then(Json::as_array).unwrap();
        assert!(
            issues.is_empty(),
            "干净的嵌入 model_config 不应产生绑定问题：{issues:?}"
        );
        let presets = result.get("presets").and_then(Json::as_array).unwrap();
        assert!(
            presets
                .iter()
                .any(|preset| preset.get("name").and_then(Json::as_str) == Some("cfg"))
        );
    }
}

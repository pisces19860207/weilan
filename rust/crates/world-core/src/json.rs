// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 自研的最小 JSON 编解码器（RFC 8259 子集/核心语法，零第三方依赖）。
//!
//! M0 只需要解析夹具、Schema 与导入映射结果，并输出紧凑 JSON；不实现流式解析、
//! 注释或尾随逗号等非标准扩展。

use std::collections::BTreeMap;
use std::fmt;

/// JSON 数字：优先保留整数精度，超范围整数退化为 `Float`。
#[derive(Debug, Clone)]
pub enum Number {
    Int(i64),
    UInt(u64),
    Float(f64),
}

impl Number {
    /// 转成 f64；用于 `minimum`/`maximum` 比较。
    pub fn as_f64(&self) -> f64 {
        match self {
            Self::Int(v) => *v as f64,
            Self::UInt(v) => *v as f64,
            Self::Float(v) => *v,
        }
    }

    /// 若数值是整数且在 i64 范围内，返回 i64。
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            Self::UInt(v) => i64::try_from(*v).ok(),
            Self::Float(v) if v.is_finite() && v.fract() == 0.0 => {
                if *v >= i64::MIN as f64 && *v <= i64::MAX as f64 {
                    Some(*v as i64)
                } else {
                    None
                }
            }
            Self::Float(_) => None,
        }
    }

    /// 若数值是非负整数且在 u64 范围内，返回 u64。
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(v) => u64::try_from(*v).ok(),
            Self::UInt(v) => Some(*v),
            Self::Float(v) if v.is_finite() && v.fract() == 0.0 && *v >= 0.0 => {
                if *v <= u64::MAX as f64 {
                    Some(*v as u64)
                } else {
                    None
                }
            }
            Self::Float(_) => None,
        }
    }

    /// JSON Schema 的 integer 判定：整数或小数部分为 0 的有限浮点数。
    pub fn is_integer(&self) -> bool {
        match self {
            Self::Int(_) | Self::UInt(_) => true,
            Self::Float(v) => v.is_finite() && v.fract() == 0.0,
        }
    }

    fn to_json_text(&self) -> String {
        match self {
            Self::Int(v) => v.to_string(),
            Self::UInt(v) => v.to_string(),
            Self::Float(v) => {
                if v.fract() == 0.0 && v.abs() < 1.0e15 {
                    format!("{v:.1}")
                } else {
                    format!("{v}")
                }
            }
        }
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.as_f64() == other.as_f64()
    }
}

/// 自研 JSON 值。
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(Number),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// 构造对象，保持调用方给出的键值顺序写入（内部按字典序存储）。
    pub fn object(entries: Vec<(&str, Json)>) -> Self {
        let mut map = BTreeMap::new();
        for (key, value) in entries {
            map.insert(key.to_string(), value);
        }
        Self::Object(map)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Self::Object(map) => map.get_mut(key),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Vec<Json>> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => n.as_i64(),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(n) => n.as_u64(),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(n.as_f64()),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn is_boolean(&self) -> bool {
        matches!(self, Self::Bool(_))
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Self::Number(_))
    }

    pub fn is_integer(&self) -> bool {
        matches!(self, Self::Number(n) if n.is_integer())
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }

    pub fn is_array(&self) -> bool {
        matches!(self, Self::Array(_))
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    /// 输出紧凑 JSON 文本。
    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        write_json(self, &mut out);
        out
    }

    /// 由 u64 构造无符号整数 JSON（避免超出 i64 时丢失精度）。
    pub fn from_u64(value: u64) -> Self {
        Self::Number(Number::UInt(value))
    }

    /// 由 f64 构造浮点 JSON；NaN/无穷大拒绝（调用方应保证有限）。
    pub fn from_f64(value: f64) -> Option<Self> {
        value
            .is_finite()
            .then_some(Self::Number(Number::Float(value)))
    }
}

impl From<u64> for Json {
    fn from(value: u64) -> Self {
        Self::Number(Number::UInt(value))
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Json {
    fn from(value: i64) -> Self {
        Self::Number(Number::Int(value))
    }
}

impl From<u32> for Json {
    fn from(value: u32) -> Self {
        Self::Number(Number::UInt(u64::from(value)))
    }
}

impl From<usize> for Json {
    fn from(value: usize) -> Self {
        Self::Number(Number::UInt(value as u64))
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json_string())
    }
}

/// 把紧凑 JSON 文本输出到 `out`。
pub fn write_json(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(n) => out.push_str(&n.to_json_text()),
        Json::String(s) => write_string(s, out),
        Json::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_json(item, out);
            }
            out.push(']');
        }
        Json::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_json(item, out);
            }
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// 解析一个完整 JSON 文本；失败时返回带字节位置的错误。
pub fn parse_str(input: &str) -> Result<Json, String> {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("JSON 末尾存在多余内容（字节偏移 {}）", parser.pos));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.pos += 1;
        Some(byte)
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn error(&self, message: &str) -> String {
        format!("JSON 解析失败（字节偏移 {}）：{message}", self.pos)
    }

    fn expect_bytes(&mut self, literal: &[u8], name: &str) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(self.error(&format!("期望 {name}")))
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        match self.peek() {
            Some(b'n') => {
                self.expect_bytes(b"null", "null")?;
                Ok(Json::Null)
            }
            Some(b't') => {
                self.expect_bytes(b"true", "true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.expect_bytes(b"false", "false")?;
                Ok(Json::Bool(false))
            }
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(b'-' | b'0'..=b'9') => Ok(Json::Number(self.parse_number()?)),
            Some(other) => Err(self.error(&format!("非法值起始字节 0x{other:02x}"))),
            None => Err(self.error("输入提前结束")),
        }
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.next();
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.next();
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b']') => return Ok(Json::Array(items)),
                _ => return Err(self.error("数组期望 ',' 或 ']'")),
            }
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.next();
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.next();
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.error("对象键必须是字符串"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(b':') {
                return Err(self.error("对象键后期望 ':'"));
            }
            self.skip_ws();
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.next() {
                Some(b',') => continue,
                Some(b'}') => return Ok(Json::Object(map)),
                _ => return Err(self.error("对象期望 ',' 或 '}'")),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.next() != Some(b'"') {
            return Err(self.error("期望字符串起始 '\"'"));
        }
        let mut out = Vec::new();
        loop {
            let Some(byte) = self.next() else {
                return Err(self.error("字符串未闭合"));
            };
            match byte {
                b'"' => {
                    return String::from_utf8(out).map_err(|_| self.error("字符串不是合法 UTF-8"));
                }
                b'\\' => {
                    let Some(escape) = self.next() else {
                        return Err(self.error("转义序列未完成"));
                    };
                    match escape {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let code_point = if (0xD800..=0xDBFF).contains(&first) {
                                if self.next() != Some(b'\\') || self.next() != Some(b'u') {
                                    return Err(self.error("高代理项后缺少低代理项"));
                                }
                                let second = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(self.error("低代理项范围非法"));
                                }
                                0x10000
                                    + ((u32::from(first) - 0xD800) << 10)
                                    + (u32::from(second) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&first) {
                                return Err(self.error("出现孤立的低代理项"));
                            } else {
                                u32::from(first)
                            };
                            let Some(ch) = char::from_u32(code_point) else {
                                return Err(self.error("Unicode 码点非法"));
                            };
                            let mut buf = [0_u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.error("未知转义序列")),
                    }
                }
                0x00..=0x1f => return Err(self.error("字符串中包含未转义控制字符")),
                other => out.push(other),
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut value = 0_u16;
        for _ in 0..4 {
            let Some(byte) = self.next() else {
                return Err(self.error("\\u 转义不完整"));
            };
            let digit = match byte {
                b'0'..=b'9' => u16::from(byte - b'0'),
                b'a'..=b'f' => u16::from(byte - b'a') + 10,
                b'A'..=b'F' => u16::from(byte - b'A') + 10,
                _ => return Err(self.error("\\u 转义含非法十六进制字符")),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Number, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.error("数字不允许前导零"));
                }
            }
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.error("数字缺少整数部分")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("小数点后缺少数字"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("指数部分缺少数字"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| self.error("数字不是合法 UTF-8"))?;
        if !is_float {
            if let Ok(value) = text.parse::<i64>() {
                return Ok(Number::Int(value));
            }
            if let Ok(value) = text.parse::<u64>() {
                return Ok(Number::UInt(value));
            }
        }
        let value = text
            .parse::<f64>()
            .map_err(|_| self.error("数字无法解析"))?;
        if !value.is_finite() {
            return Err(self.error("数字超出有限范围"));
        }
        Ok(Number::Float(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_stringifies_nested_json() {
        let input = r#"{"name":"林夏","age":28,"ok":true,"nil":null,"tags":["a","b"],"prob":0.65}"#;
        let value = parse_str(input).expect("合法 JSON");
        assert_eq!(value.get("name").and_then(Json::as_str), Some("林夏"));
        assert_eq!(value.get("age").and_then(Json::as_u64), Some(28));
        assert_eq!(value.get("ok").and_then(Json::as_bool), Some(true));
        assert!(value.get("nil").is_some_and(Json::is_null));
        assert_eq!(value.get("prob").and_then(Json::as_f64), Some(0.65));
        let output = value.to_json_string();
        assert_eq!(parse_str(&output).expect("回读"), value);
    }

    #[test]
    fn handles_unicode_escapes_and_surrogates() {
        let value = parse_str(r#""\u4e2d\u6587 \ud83d\ude00""#).expect("合法转义");
        assert_eq!(value.as_str(), Some("中文 😀"));
        let output = Json::String("引号\"与\n换行".to_string()).to_json_string();
        assert_eq!(
            parse_str(&output).expect("回读").as_str(),
            Some("引号\"与\n换行")
        );
    }

    #[test]
    fn rejects_malformed_json() {
        for bad in [
            "",
            "{",
            "{\"a\":}",
            "[1,]",
            "{\"a\":1} trailing",
            "01",
            "\"unterminated",
            "\"\\uD800\"",
            "\"\\x\"",
        ] {
            assert!(parse_str(bad).is_err(), "应拒绝：{bad}");
        }
    }
}

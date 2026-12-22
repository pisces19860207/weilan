// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜（Weilan / ZG Kernel）第一方代码
//! 主题包：声明式 token + assets 清单的解析、校验、继承合并与引用计数（M5）。
//! 不执行 CSS/JS/SQL，不访问网络；资源只检查白名单扩展名与体积上限。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;

pub const MAX_THEME_ASSET_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_THEME_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
pub const ALLOWED_ASSET_EXTENSIONS: &[&str] =
    &["png", "jpg", "jpeg", "webp", "svg", "ttf", "otf", "woff2"];
pub const TOKEN_KEYS: &[&str] = &[
    "app",
    "chat",
    "panel",
    "dialog",
    "topbar",
    "sidebar",
    "bubble_user",
    "bubble_ai",
    "bubble_narrator",
    "bubble_system",
    "input",
    "button",
    "card",
    "divider",
    "shadow",
    "radius",
    "font",
    "background",
    "overlay",
    "motion",
];

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeAsset {
    pub name: String,
    pub bytes: u64,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemePack {
    pub theme_id: String,
    pub name: String,
    pub version: String,
    pub extends: Option<String>,
    pub tokens: BTreeMap<String, Json>,
    pub assets: Vec<ThemeAsset>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeWarning {
    pub code: String,
    pub field: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeValidation {
    pub warnings: Vec<ThemeWarning>,
    pub total_asset_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeError {
    pub code: String,
    pub message: String,
}

impl ThemeError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() == 7 || bytes.len() == 9)
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

fn validate_token_value(value: &Json) -> Result<(), String> {
    match value {
        Json::String(s) => {
            let lower = s.to_ascii_lowercase();
            if lower.contains("javascript:")
                || lower.contains("<script")
                || lower.contains("url(")
                || lower.contains("expression(")
                || lower.contains("http://")
                || lower.contains("https://")
            {
                return Err("token 不允许脚本、外链或 CSS url".to_string());
            }
        }
        Json::Number(_) | Json::Bool(_) | Json::Null => {}
        Json::Array(_) | Json::Object(_) => return Err("token 只接受标量值".to_string()),
    }
    Ok(())
}

fn validate_region(region: &str, value: &Json) -> Result<(), String> {
    let Some(obj) = value.as_object() else {
        return Err(format!("token.{region} 必须是对象"));
    };
    for (k, v) in obj {
        validate_token_value(v).map_err(|e| format!("token.{region}.{k}: {e}"))?;
        if k == "color" || k == "background_color" {
            if let Some(s) = v.as_str() {
                if s != "transparent" && !valid_hex_color(s) {
                    return Err(format!("token.{region}.{k} 颜色格式非法"));
                }
            }
        }
        let n = v.as_i64();
        if let Some(n) = n {
            match k.as_str() {
                "opacity" | "alpha" if !(0..=1000).contains(&n) => {
                    return Err(format!("token.{region}.{k} 超出 0..=1000"));
                }
                "blur" if !(0..=64).contains(&n) => {
                    return Err(format!("token.{region}.{k} 超出 0..=64"));
                }
                "radius" if !(0..=96).contains(&n) => {
                    return Err(format!("token.{region}.{k} 超出 0..=96"));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

impl ThemePack {
    pub fn from_json(value: &Json) -> Result<Self, ThemeError> {
        let obj = value
            .as_object()
            .ok_or_else(|| ThemeError::new("THEME_INVALID", "theme.json 必须是对象"))?;
        let theme_id = obj
            .get("theme_id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if !valid_id(&theme_id) {
            return Err(ThemeError::new("THEME_INVALID", "theme_id 缺失或非法"));
        }
        let name = obj
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or(&theme_id)
            .to_string();
        let version = obj
            .get("version")
            .and_then(Json::as_str)
            .unwrap_or("1.0.0")
            .to_string();
        let extends = obj
            .get("extends")
            .and_then(Json::as_str)
            .map(str::to_string);
        if let Some(parent) = &extends {
            if !valid_id(parent) || parent == &theme_id {
                return Err(ThemeError::new("THEME_INVALID", "extends 非法或自引用"));
            }
        }
        let tokens_json = obj
            .get("tokens")
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        if tokens_json.is_empty() {
            return Err(ThemeError::new("THEME_INVALID", "tokens 不能为空"));
        }
        let mut tokens = BTreeMap::new();
        for (region, val) in tokens_json {
            if !TOKEN_KEYS.contains(&region.as_str()) {
                return Err(ThemeError::new(
                    "THEME_INVALID",
                    format!("未知 token 分区：{region}"),
                ));
            }
            validate_region(&region, &val).map_err(|e| ThemeError::new("THEME_INVALID", e))?;
            tokens.insert(region, val);
        }
        let mut assets = Vec::new();
        if let Some(arr) = obj.get("assets").and_then(Json::as_array) {
            for item in arr {
                let a = item
                    .as_object()
                    .ok_or_else(|| ThemeError::new("THEME_INVALID", "assets 条目必须是对象"))?;
                let name = a
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                if name.is_empty()
                    || name.contains("..")
                    || name.starts_with('/')
                    || name.contains('\\')
                {
                    return Err(ThemeError::new("THEME_INVALID", "资源路径非法"));
                }
                let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if !ALLOWED_ASSET_EXTENSIONS.contains(&ext.as_str()) {
                    return Err(ThemeError::new(
                        "THEME_ASSET_TYPE",
                        format!("资源类型不允许：{name}"),
                    ));
                }
                let bytes = a.get("bytes").and_then(Json::as_u64).unwrap_or(0);
                if bytes > MAX_THEME_ASSET_BYTES {
                    return Err(ThemeError::new(
                        "THEME_TOO_LARGE",
                        format!("单个资源超过上限：{name}"),
                    ));
                }
                let sha256 = a.get("sha256").and_then(Json::as_str).map(str::to_string);
                assets.push(ThemeAsset {
                    name,
                    bytes,
                    sha256,
                });
            }
        }
        Ok(Self {
            theme_id,
            name,
            version,
            extends,
            tokens,
            assets,
        })
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("theme_id".into(), Json::from(self.theme_id.clone()));
        obj.insert("name".into(), Json::from(self.name.clone()));
        obj.insert("version".into(), Json::from(self.version.clone()));
        if let Some(parent) = &self.extends {
            obj.insert("extends".into(), Json::from(parent.clone()));
        }
        obj.insert("tokens".into(), Json::Object(self.tokens.clone()));
        obj.insert(
            "assets".into(),
            Json::Array(
                self.assets
                    .iter()
                    .map(|a| {
                        let mut m = BTreeMap::new();
                        m.insert("name".into(), Json::from(a.name.clone()));
                        m.insert("bytes".into(), Json::from_u64(a.bytes));
                        if let Some(h) = &a.sha256 {
                            m.insert("sha256".into(), Json::from(h.clone()));
                        }
                        Json::Object(m)
                    })
                    .collect(),
            ),
        );
        Json::Object(obj)
    }

    pub fn validate(&self) -> Result<ThemeValidation, ThemeError> {
        if self.tokens.is_empty() {
            return Err(ThemeError::new("THEME_INVALID", "tokens 不能为空"));
        }
        let mut total = 0u64;
        for a in &self.assets {
            total = total.saturating_add(a.bytes);
        }
        if total > MAX_THEME_TOTAL_BYTES {
            return Err(ThemeError::new(
                "THEME_TOO_LARGE",
                "主题包资源总大小超过上限",
            ));
        }
        let mut warnings = Vec::new();
        if !self.tokens.contains_key("app") {
            warnings.push(ThemeWarning {
                code: "THEME_MISSING_APP".into(),
                field: "tokens.app".into(),
                message: "缺少 app 分区，将使用默认主题兜底".into(),
            });
        }
        Ok(ThemeValidation {
            warnings,
            total_asset_bytes: total,
        })
    }

    /// 合并继承链：子覆盖父；检测循环与缺失父主题。
    pub fn resolve_with<'a>(
        &'a self,
        lookup: &dyn Fn(&str) -> Option<&'a ThemePack>,
    ) -> Result<ThemePack, ThemeError> {
        let mut chain: Vec<&ThemePack> = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut cur = self;
        loop {
            if !seen.insert(cur.theme_id.clone()) {
                return Err(ThemeError::new("THEME_CYCLE", "主题继承出现循环"));
            }
            chain.push(cur);
            match &cur.extends {
                None => break,
                Some(parent) => match lookup(parent) {
                    Some(p) => cur = p,
                    None => {
                        return Err(ThemeError::new(
                            "THEME_PARENT_MISSING",
                            format!("父主题不存在：{parent}"),
                        ));
                    }
                },
            }
        }
        // 从最老父到子依次覆盖
        let mut merged = chain[chain.len() - 1].clone();
        for idx in (0..chain.len() - 1).rev() {
            let child = chain[idx];
            merged.theme_id = child.theme_id.clone();
            merged.name = child.name.clone();
            merged.version = child.version.clone();
            merged.extends = child.extends.clone();
            for (k, v) in &child.tokens {
                merged.tokens.insert(k.clone(), v.clone());
            }
            merged.assets.extend(child.assets.clone());
        }
        Ok(merged)
    }
}

/// 主题库：BTreeMap 稳定顺序，带引用计数（多卡共用不误删）。
#[derive(Debug, Clone, Default)]
pub struct ThemeRegistry {
    themes: BTreeMap<String, ThemePack>,
    refs: BTreeMap<String, BTreeMap<String, u32>>,
}

impl ThemeRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, pack: ThemePack) -> Result<(), ThemeError> {
        pack.validate()?;
        self.themes.insert(pack.theme_id.clone(), pack);
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<&ThemePack> {
        self.themes.get(id)
    }
    pub fn list(&self) -> Vec<ThemePack> {
        self.themes.values().cloned().collect()
    }
    pub fn remove(&mut self, id: &str) -> bool {
        if self.themes.remove(id).is_some() {
            self.refs.remove(id);
            true
        } else {
            false
        }
    }
    pub fn resolve(&self, id: &str) -> Result<ThemePack, ThemeError> {
        let pack = self
            .themes
            .get(id)
            .ok_or_else(|| ThemeError::new("THEME_NOT_FOUND", "主题不存在"))?;
        pack.resolve_with(&|pid| self.themes.get(pid))
    }
    pub fn retain(&mut self, id: &str, owner: &str) -> Result<u32, ThemeError> {
        if !self.themes.contains_key(id) {
            return Err(ThemeError::new("THEME_NOT_FOUND", "主题不存在"));
        }
        let holders = self.refs.entry(id.to_string()).or_default();
        let count = holders.entry(owner.to_string()).or_insert(0);
        *count = count.saturating_add(1);
        Ok(holders.values().sum())
    }
    pub fn release(&mut self, id: &str, owner: &str) -> u32 {
        if let Some(holders) = self.refs.get_mut(id) {
            if let Some(c) = holders.get_mut(owner) {
                if *c <= 1 {
                    holders.remove(owner);
                } else {
                    *c -= 1;
                }
            }
            let total: u32 = holders.values().sum();
            if total == 0 {
                self.refs.remove(id);
                self.themes.remove(id);
                0
            } else {
                total
            }
        } else {
            0
        }
    }
    pub fn ref_count(&self, id: &str) -> u32 {
        self.refs.get(id).map(|m| m.values().sum()).unwrap_or(0)
    }
    pub fn to_json(&self) -> Json {
        Json::Array(self.themes.values().map(|p| p.to_json()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::json::parse_str;

    fn sample() -> ThemePack {
        ThemePack::from_json(
            &parse_str(
                r##"{
            "theme_id":"night","name":"夜航","version":"1.0.0",
            "tokens":{"app":{"color":"#101820","opacity":900,"blur":8},"chat":{"color":"#f0f0f0"}},
            "assets":[{"name":"bg.png","bytes":1024,"sha256":"abc"}]
        }"##,
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn parse_validate_merge_and_refcount() {
        let base = sample();
        assert_eq!(base.validate().unwrap().total_asset_bytes, 1024);
        let child = ThemePack::from_json(
            &parse_str(
                r##"{
            "theme_id":"night_child","name":"子主题","extends":"night",
            "tokens":{"app":{"color":"#202020"}}
        }"##,
            )
            .unwrap(),
        )
        .unwrap();
        let mut reg = ThemeRegistry::new();
        reg.insert(base.clone()).unwrap();
        reg.insert(child).unwrap();
        let resolved = reg.resolve("night_child").unwrap();
        assert_eq!(
            resolved
                .tokens
                .get("app")
                .and_then(|v| v.get("color"))
                .and_then(Json::as_str),
            Some("#202020")
        );
        assert!(resolved.tokens.contains_key("chat"));
        assert_eq!(reg.retain("night", "card:a").unwrap(), 1);
        assert_eq!(reg.retain("night", "card:b").unwrap(), 2);
        assert_eq!(reg.release("night", "card:a"), 1);
        assert!(reg.get("night").is_some());
        assert_eq!(reg.release("night", "card:b"), 0);
        assert!(reg.get("night").is_none());
    }

    #[test]
    fn rejects_script_assets_and_cycles() {
        let bad = parse_str(r##"{"theme_id":"x","tokens":{"app":{"color":"url(https://evil)"}}}"##)
            .unwrap();
        assert!(ThemePack::from_json(&bad).is_err());
        let bad_asset = parse_str(r##"{"theme_id":"x","tokens":{"app":{"color":"#ffffff"}},"assets":[{"name":"a.js","bytes":1}]}"##).unwrap();
        assert!(ThemePack::from_json(&bad_asset).is_err());
        let a = ThemePack::from_json(
            &parse_str(r##"{"theme_id":"a","extends":"b","tokens":{"app":{"color":"#ffffff"}}}"##)
                .unwrap(),
        )
        .unwrap();
        let b = ThemePack::from_json(
            &parse_str(r##"{"theme_id":"b","extends":"a","tokens":{"app":{"color":"#000000"}}}"##)
                .unwrap(),
        )
        .unwrap();
        let mut reg = ThemeRegistry::new();
        reg.insert(a).unwrap();
        reg.insert(b).unwrap();
        assert_eq!(reg.resolve("a").unwrap_err().code, "THEME_CYCLE");
    }
}

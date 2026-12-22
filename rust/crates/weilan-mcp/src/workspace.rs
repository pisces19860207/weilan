// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的工作区与路径白名单。
//!
//! 本文件职责：管理独立作者工作区目录（packs / themes / inbox / exports / audit / backups），
//! 提供 pack/theme 读写与严格路径白名单（拒绝绝对路径、`..`、符号链接逃逸、`.db` / `save_*.db`）。
//! 口径：MCP 只操作此工作区；打开工作区时若发现玩家存档 `save_*.db` 直接拒绝，避免误触玩家存档。
//! 依赖边界：std + 本 crate util + world-core + world-theme（主题资产名校验）。

use crate::McpError;
use crate::util::{read_json_file, write_json_atomic};
use std::fs;
use std::path::{Path, PathBuf};
use world_core::Json;

pub const ALLOWED_READ_PREFIXES: &[&str] = &["inbox", "packs", "themes", "exports"];
pub const ALLOWED_WRITE_PREFIXES: &[&str] = &["inbox", "exports"];

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    /// 打开（必要时创建）独立作者工作区；拒绝包含玩家存档 `save_*.db` 的目录。
    pub fn open(root: &Path) -> Result<Self, McpError> {
        fs::create_dir_all(root).map_err(|err| {
            McpError::new("IO", format!("创建工作区 {} 失败：{err}", root.display()))
        })?;
        let canonical = fs::canonicalize(root).map_err(|err| {
            McpError::new("IO", format!("解析工作区 {} 失败：{err}", root.display()))
        })?;
        if let Some(found) = find_player_save(&canonical, 0) {
            return Err(McpError::new(
                "FORBIDDEN_WORKSPACE",
                format!(
                    "工作区 {} 内发现玩家存档 {}；MCP 不允许直连玩家存档，请使用独立作者工作区",
                    canonical.display(),
                    found.display()
                ),
            ));
        }
        for sub in ["packs", "themes", "inbox", "exports", "audit", "backups"] {
            fs::create_dir_all(canonical.join(sub))
                .map_err(|err| McpError::new("IO", format!("创建目录 {sub} 失败：{err}")))?;
        }
        Ok(Self { root: canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn valid_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 64
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && !id.starts_with('.')
    }

    fn check_rel_components(relative: &str, prefixes: &[&str]) -> Result<Vec<String>, McpError> {
        if relative.trim().is_empty() {
            return Err(McpError::path_denied("路径不能为空"));
        }
        if relative.contains('\0') || relative.contains('\\') {
            return Err(McpError::path_denied("路径包含非法字符（NUL 或反斜杠）"));
        }
        if relative.starts_with('/') || relative.contains(':') {
            return Err(McpError::path_denied(format!(
                "禁止绝对路径或盘符路径：{relative}"
            )));
        }
        let components: Vec<String> = relative.split('/').map(str::to_string).collect();
        if components.iter().any(|c| c.is_empty()) {
            return Err(McpError::path_denied("路径包含空段"));
        }
        for component in &components {
            if *component == "." || *component == ".." {
                return Err(McpError::path_denied("路径禁止包含 . 或 .."));
            }
            if component.starts_with('.') {
                return Err(McpError::path_denied("路径禁止访问隐藏目录或文件"));
            }
            let lower = component.to_ascii_lowercase();
            if lower.ends_with(".db") || lower.ends_with(".sqlite") || lower.starts_with("save_") {
                return Err(McpError::path_denied(format!(
                    "禁止访问玩家存档或数据库文件：{component}"
                )));
            }
        }
        if !prefixes.contains(&components[0].as_str()) {
            return Err(McpError::path_denied(format!(
                "路径必须以允许的目录开头（{}）：{relative}",
                prefixes.join(" / ")
            )));
        }
        Ok(components)
    }

    /// 读取白名单内的相对路径（用于 inbox/packs/themes/exports 下的文件）。
    pub fn resolve_read(&self, relative: &str, prefixes: &[&str]) -> Result<PathBuf, McpError> {
        let components = Self::check_rel_components(relative, prefixes)?;
        let joined = components
            .iter()
            .fold(self.root.clone(), |acc, part| acc.join(part));
        let canonical = fs::canonicalize(&joined)
            .map_err(|err| McpError::new("IO", format!("文件不存在或不可读 {relative}：{err}")))?;
        if !canonical.starts_with(&self.root) {
            return Err(McpError::path_denied(format!(
                "路径逃逸出工作区：{relative}"
            )));
        }
        Ok(canonical)
    }

    /// 写入白名单内的相对路径（只允许 inbox/exports 等输出目录；父目录可创建）。
    pub fn resolve_write(&self, relative: &str, prefixes: &[&str]) -> Result<PathBuf, McpError> {
        let components = Self::check_rel_components(relative, prefixes)?;
        let joined = components
            .iter()
            .fold(self.root.clone(), |acc, part| acc.join(part));
        if let Some(parent) = joined.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| McpError::new("IO", format!("创建输出目录失败：{err}")))?;
            let canonical_parent = fs::canonicalize(parent)
                .map_err(|err| McpError::new("IO", format!("解析输出目录失败：{err}")))?;
            if !canonical_parent.starts_with(&self.root) {
                return Err(McpError::path_denied(format!(
                    "输出路径逃逸出工作区：{relative}"
                )));
            }
        }
        if let Ok(meta) = fs::symlink_metadata(&joined) {
            if meta.file_type().is_symlink() {
                return Err(McpError::path_denied("输出路径禁止是符号链接"));
            }
        }
        Ok(joined)
    }

    pub fn pack_dir(&self, pack_id: &str) -> Result<PathBuf, McpError> {
        if !Self::valid_id(pack_id) {
            return Err(McpError::invalid_params(format!(
                "非法 pack_id（仅字母数字 - _，长度 1..64）：{pack_id}"
            )));
        }
        Ok(self.root.join("packs").join(pack_id))
    }

    pub fn pack_exists(&self, pack_id: &str) -> bool {
        self.pack_dir(pack_id)
            .map(|dir| dir.join("pack.json").is_file())
            .unwrap_or(false)
    }

    pub fn read_pack(&self, pack_id: &str) -> Result<Json, McpError> {
        let path = self.pack_dir(pack_id)?.join("pack.json");
        if !path.is_file() {
            return Err(McpError::not_found(format!("内容包不存在：{pack_id}")));
        }
        read_json_file(&path)
    }

    pub fn write_pack(&self, pack_id: &str, pack: &Json) -> Result<(), McpError> {
        let path = self.pack_dir(pack_id)?.join("pack.json");
        write_json_atomic(&path, pack)
    }

    pub fn theme_dir(&self, theme_id: &str) -> Result<PathBuf, McpError> {
        if !Self::valid_id(theme_id) {
            return Err(McpError::invalid_params(format!(
                "非法 theme_id（仅字母数字 - _，长度 1..64）：{theme_id}"
            )));
        }
        Ok(self.root.join("themes").join(theme_id))
    }

    pub fn theme_exists(&self, theme_id: &str) -> bool {
        self.theme_dir(theme_id)
            .map(|dir| dir.join("theme.json").is_file())
            .unwrap_or(false)
    }

    pub fn read_theme(&self, theme_id: &str) -> Result<Json, McpError> {
        let path = self.theme_dir(theme_id)?.join("theme.json");
        if !path.is_file() {
            return Err(McpError::not_found(format!("主题包不存在：{theme_id}")));
        }
        read_json_file(&path)
    }

    pub fn write_theme(&self, theme_id: &str, theme: &Json) -> Result<(), McpError> {
        let path = self.theme_dir(theme_id)?.join("theme.json");
        write_json_atomic(&path, theme)
    }

    /// 主题资源名安全且扩展名在 `world-theme` 白名单内。
    pub fn is_allowed_asset_name(name: &str) -> bool {
        if name.is_empty()
            || name.len() > 128
            || name.contains('/')
            || name.contains('\\')
            || name.contains('\0')
            || name.contains(':')
            || name.starts_with('.')
            || name.contains("..")
        {
            return false;
        }
        let Some((stem, ext)) = name.rsplit_once('.') else {
            return false;
        };
        !stem.is_empty()
            && world_theme::ALLOWED_ASSET_EXTENSIONS
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(ext))
    }

    pub fn theme_asset_path(&self, theme_id: &str, asset_name: &str) -> Result<PathBuf, McpError> {
        if !Self::is_allowed_asset_name(asset_name) {
            return Err(McpError::path_denied(format!(
                "主题资源名不在白名单或包含非法路径：{asset_name}"
            )));
        }
        let dir = self.theme_dir(theme_id)?.join("assets");
        Ok(dir.join(asset_name))
    }

    pub fn list_theme_assets(&self, theme_id: &str) -> Result<Vec<String>, McpError> {
        let dir = self.theme_dir(theme_id)?.join("assets");
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_file() {
                if let Some(name) = entry.file_name().to_str() {
                    names.push(name.to_string());
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn list_pack_ids(&self) -> Result<Vec<String>, McpError> {
        let mut ids = Vec::new();
        let dir = self.root.join("packs");
        if dir.is_dir() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                if entry.path().join("pack.json").is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        if Self::valid_id(name) {
                            ids.push(name.to_string());
                        }
                    }
                }
            }
        }
        ids.sort();
        Ok(ids)
    }

    pub fn list_theme_ids(&self) -> Result<Vec<String>, McpError> {
        let mut ids = Vec::new();
        let dir = self.root.join("themes");
        if dir.is_dir() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                if entry.path().join("theme.json").is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        if Self::valid_id(name) {
                            ids.push(name.to_string());
                        }
                    }
                }
            }
        }
        ids.sort();
        Ok(ids)
    }
}

fn find_player_save(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth > 5 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let file_type = entry.file_type().ok()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if let Some(found) = find_player_save(&path, depth + 1) {
                return Some(found);
            }
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("save_") && lower.ends_with(".db") {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(tag: &str) -> (Workspace, PathBuf) {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-ws-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let ws = Workspace::open(&dir).unwrap();
        (ws, dir)
    }

    #[test]
    fn path_whitelist_rejects_escape_db_and_absolute() {
        let (ws, dir) = temp_ws("whitelist");
        for bad in [
            "../outside.json",
            "/etc/passwd",
            "C:/Windows/win.ini",
            "inbox/../../x.json",
            "packs/x/save_s.db",
            "inbox/a.db",
            "inbox/.pending/p.json",
            "other/file.json",
            "inbox\\a.json",
        ] {
            assert!(
                ws.resolve_read(bad, ALLOWED_READ_PREFIXES).is_err(),
                "应拒绝 {bad}"
            );
            assert!(
                ws.resolve_write(bad, ALLOWED_WRITE_PREFIXES).is_err(),
                "应拒绝写 {bad}"
            );
        }
        let ok = ws
            .resolve_write("exports/card.json", ALLOWED_WRITE_PREFIXES)
            .unwrap();
        assert!(ok.starts_with(ws.root()));
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn workspace_open_rejects_player_save() {
        let dir = crate::util::scratch_dir(&format!(
            "weilan-mcp-save-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::write(dir.join("save_demo.db"), b"not a real db").unwrap();
        let err = Workspace::open(&dir).unwrap_err();
        assert_eq!(err.code, "FORBIDDEN_WORKSPACE");
        crate::util::remove_dir_best_effort(&dir);
    }
}

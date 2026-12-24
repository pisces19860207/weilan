// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的 JSON 取值与文件小工具。
//!
//! 本文件职责：参数取值、JSON 校验、原子写文件、SHA-256 与结构化错误结果。
//! 口径：只用 world-core 自研 JSON，不引入 serde_json；写入优先临时文件 + rename 原子替换，
//! 受限 Windows 目录（目录 ACL 拒绝删除子项）退回原地截断写。
//! 依赖边界：std + world-core。

use crate::McpError;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use world_core::{Json, json, sha256_hex};

pub fn sha256_text(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

/// 向 JSON 对象插入/覆盖字段（world-core 的 Json 未提供 as_object_mut）。
pub fn obj_insert(value: &mut Json, key: &str, field: Json) {
    if let Json::Object(map) = value {
        map.insert(key.to_string(), field);
    }
}

/// 浮点数转 Json（NaN/Infinity 回退 null）。
pub fn json_f64(value: f64) -> Json {
    Json::from_f64(value).unwrap_or(Json::Null)
}

/// 递归删除目录（先收集目录项再递归，避免 Windows 下句柄未释放导致删除失败；尽力而为不报错）。
///
/// 说明：本机 Windows 上标准库 `fs::remove_dir_all` 对嵌套目录会卡住，因此统一走此实现。
pub fn remove_dir_best_effort(path: &Path) {
    fn remove(path: &Path) {
        if path.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                let children: Vec<std::path::PathBuf> =
                    entries.flatten().map(|entry| entry.path()).collect();
                for child in children {
                    remove(&child);
                }
            }
            let _ = fs::remove_dir(path);
        } else if path.exists() {
            let _ = fs::remove_file(path);
        }
    }
    remove(path);
}

/// 测试/夹具专用临时目录：优先系统临时目录；受限环境禁止写系统临时目录时退回 `rust/target/mcp-test-tmp`。
pub fn scratch_dir(name: &str) -> std::path::PathBuf {
    let candidates = [
        std::env::temp_dir().join(name),
        std::path::absolute(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/mcp-test-tmp")
                .join(name),
        )
        .unwrap_or_else(|_| std::env::temp_dir().join(name)),
    ];
    for path in candidates {
        remove_dir_best_effort(&path);
        if fs::create_dir_all(&path).is_ok() {
            return path;
        }
    }
    std::env::temp_dir().join(name)
}

pub fn json_sha256(value: &Json) -> String {
    sha256_hex(value.to_json_string().as_bytes())
}

pub fn req_str(args: &Json, key: &str) -> Result<String, McpError> {
    args.get(key)
        .and_then(Json::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| McpError::invalid_params(format!("缺少非空字符串参数 {key}")))
}

pub fn opt_str(args: &Json, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn opt_u64(args: &Json, key: &str, default: u64) -> Result<u64, McpError> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| McpError::invalid_params(format!("参数 {key} 必须是非负整数"))),
    }
}

pub fn opt_bool(args: &Json, key: &str, default: bool) -> Result<bool, McpError> {
    match args.get(key) {
        None | Some(Json::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| McpError::invalid_params(format!("参数 {key} 必须是布尔值"))),
    }
}

/// 接受 JSON 对象，或对象/数组的 JSON 文本字符串。
pub fn parse_json_arg(args: &Json, key: &str) -> Result<Json, McpError> {
    match args.get(key) {
        Some(Json::String(text)) => json::parse_str(text)
            .map_err(|err| McpError::invalid_params(format!("{key} JSON 解析失败：{err}"))),
        Some(value) if value.is_object() || value.is_array() => Ok(value.clone()),
        _ => Err(McpError::invalid_params(format!(
            "缺少参数 {key}（JSON 对象或 JSON 字符串）"
        ))),
    }
}

pub fn read_json_file(path: &Path) -> Result<Json, McpError> {
    let text = fs::read_to_string(path)
        .map_err(|err| McpError::new("IO", format!("读取 {} 失败：{err}", path.display())))?;
    json::parse_str(&text)
        .map_err(|err| McpError::new("VALIDATION", format!("解析 {} 失败：{err}", path.display())))
}

pub fn write_text_atomic(path: &Path, text: &str) -> Result<(), McpError> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            McpError::new("IO", format!("创建目录 {} 失败：{err}", parent.display()))
        })?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!(
        "{}.tmp-{}-{seq}",
        path.extension().and_then(|e| e.to_str()).unwrap_or("json"),
        std::process::id()
    ));
    fs::write(&tmp, text).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        McpError::new("IO", format!("写入临时文件 {} 失败：{err}", tmp.display()))
    })?;
    // 原子替换：std 的 rename 在 Unix 是 rename(2)，在 Windows 是 MoveFileEx(MOVEFILE_REPLACE_EXISTING)，
    // 两边都直接覆盖已存在目标。不再先删目标：删后 rename 失败会丢原文件，也会让并发读看到缺口。
    // Windows 上目标只读或被杀毒/索引短暂占用会返回拒绝访问：清只读并退避重试。
    let mut last_err = None;
    for attempt in 0..5u32 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                if attempt == 0 {
                    clear_readonly(path);
                }
                last_err = Some(err);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(10 * u64::from(attempt + 1)));
                }
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                return Err(McpError::new(
                    "IO",
                    format!("替换 {} 失败：{err}", path.display()),
                ));
            }
        }
    }
    // 受限 Windows 环境（如目录继承 Deny DeleteSubdirectoriesAndFiles）可能始终拒绝覆盖改名：
    // 退回原地截断写。原子性降级，但保证内容落盘且不残留临时文件。
    if last_err
        .as_ref()
        .is_some_and(|err| err.kind() == std::io::ErrorKind::PermissionDenied)
    {
        clear_readonly(path);
        if let Ok(mut file) = fs::OpenOptions::new().write(true).truncate(true).open(path) {
            if file.write_all(text.as_bytes()).is_ok() && file.flush().is_ok() {
                let _ = fs::remove_file(&tmp);
                return Ok(());
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(McpError::new(
        "IO",
        format!(
            "替换 {} 失败：{}",
            path.display(),
            last_err.map_or_else(|| "未知错误".to_string(), |err| err.to_string())
        ),
    ))
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            // 仅 Windows 分支编译：这里只清 FILE_ATTRIBUTE_READONLY，不涉及 Unix 权限位。
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

#[cfg(not(windows))]
fn clear_readonly(_path: &Path) {}

pub fn write_json_atomic(path: &Path, value: &Json) -> Result<(), McpError> {
    write_text_atomic(path, &value.to_json_string())
}

/// 工具成功 / 失败统一包成 JSON 对象（供 MCP 文本内容与 structuredContent 使用）。
pub fn error_result(err: &McpError) -> Json {
    Json::object(vec![("ok", Json::from(false)), ("error", err.to_json())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_arg_accepts_text_and_object() {
        let args = Json::object(vec![("v", Json::from("{\"a\":1}"))]);
        let parsed = parse_json_arg(&args, "v").unwrap();
        assert_eq!(parsed.get("a").and_then(Json::as_i64), Some(1));
        let args2 = Json::object(vec![("v", Json::object(vec![("b", Json::from(true))]))]);
        assert_eq!(
            parse_json_arg(&args2, "v")
                .unwrap()
                .get("b")
                .and_then(Json::as_bool),
            Some(true)
        );
    }

    #[test]
    fn write_json_atomic_replaces_existing() {
        let dir = scratch_dir(&format!("weilan-mcp-util-{}", std::process::id()));
        let path = dir.join("a.json");
        write_json_atomic(&path, &Json::object(vec![("v", Json::from(1u64))])).unwrap();
        write_json_atomic(&path, &Json::object(vec![("v", Json::from(2u64))])).unwrap();
        assert_eq!(
            read_json_file(&path)
                .unwrap()
                .get("v")
                .and_then(Json::as_i64),
            Some(2)
        );
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn write_json_atomic_repeated_overwrites_leave_no_temp_file() {
        let dir = scratch_dir(&format!("weilan-mcp-util-repeat-{}", std::process::id()));
        let path = dir.join("state.json");
        for i in 1..=20u64 {
            write_json_atomic(&path, &Json::object(vec![("v", Json::from(i))])).unwrap();
            assert_eq!(
                read_json_file(&path)
                    .unwrap()
                    .get("v")
                    .and_then(Json::as_i64),
                Some(i as i64)
            );
        }
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
        crate::util::remove_dir_best_effort(&dir);
    }

    #[test]
    fn write_json_atomic_replaces_readonly_target() {
        let dir = scratch_dir(&format!("weilan-mcp-util-ro-{}", std::process::id()));
        let path = dir.join("readonly.json");
        write_json_atomic(&path, &Json::object(vec![("v", Json::from(1u64))])).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
        write_json_atomic(&path, &Json::object(vec![("v", Json::from(2u64))])).unwrap();
        assert_eq!(
            read_json_file(&path)
                .unwrap()
                .get("v")
                .and_then(Json::as_i64),
            Some(2)
        );
        crate::util::remove_dir_best_effort(&dir);
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜（Weilan / ZG Kernel）第一方代码
//! 手写 FFI 调用面：M0 冻结类型 + M5 真实引擎与 JNI/C ABI 薄桥。
//!
//! 按 ADR-0001 **不引入 UniFFI**；手写 C ABI / JNI 薄桥复用这些类型，不引第三方绑定生成器。
//! `unsafe` 边界仅限 `jni.rs` 薄桥模块（ADR-0005）；业务逻辑全部留在安全 Rust 内核。
#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

mod engine;
#[allow(unsafe_code)]
mod jni;

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod android_sqlite;

pub use engine::Engine;

use std::fmt;

/// FFI 契约版本标识（手写边界）。
pub const FFI_CONTRACT_VERSION: &str = "m0-v1";

/// 校验错误详情；不携带内部路径或密钥。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    pub path: Option<String>,
}

/// 统一错误枚举（设计稿 15.3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfiError {
    Validation(ErrorDetail),
    NotFound(String),
    Conflict(String),
    EpochMismatch { expected: u64, actual: u64 },
    Busy,
    Cancelled,
    BudgetExceeded { kind: String, limit: u64 },
    UnsupportedFormat { kind: String, reason: String },
    Io(String),
}

impl FfiError {
    /// 给 UI 的稳定错误码（不含路径/密钥）。
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "VALIDATION",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::EpochMismatch { .. } => "EPOCH_MISMATCH",
            Self::Busy => "BUSY",
            Self::Cancelled => "CANCELLED",
            Self::BudgetExceeded { .. } => "BUDGET_EXCEEDED",
            Self::UnsupportedFormat { .. } => "UNSUPPORTED_FORMAT",
            Self::Io(_) => "IO",
        }
    }

    /// 给 UI 的简短提示；不把原始内部消息直接透给用户。
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Validation(_) => "输入校验失败，请检查后重试",
            Self::NotFound(_) => "请求的对象不存在，可能已被移除",
            Self::Conflict(_) => "状态已变化，请刷新后重试",
            Self::EpochMismatch { .. } => "世界已切换，旧响应已丢弃",
            Self::Busy => "当前会话已有生成在进行中",
            Self::Cancelled => "操作已取消",
            Self::BudgetExceeded { .. } => "超出当前预算限制",
            Self::UnsupportedFormat { .. } => "暂不支持该格式",
            Self::Io(_) => "本地存储读写失败",
        }
    }
}

impl fmt::Display for FfiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.user_message())
    }
}

impl std::error::Error for FfiError {}

/// 会话句柄；世界切换时 `epoch` 递增。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHandle {
    pub session_id: String,
    pub world_id: String,
    pub epoch: u64,
}

/// 导入报告中的一条 warning。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiImportWarning {
    pub code: String,
    pub field: String,
    pub message: String,
    pub ignored: bool,
}

/// 内容导入报告（15.3 合同）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiImportReport {
    pub card_id: String,
    pub kind: String,
    pub warnings: Vec<FfiImportWarning>,
    pub extracted_entities: u32,
    pub lore_count: u32,
    pub requires_confirm: bool,
}

/// 系统事件（15.3/15.4 合同）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfiSystemEvent {
    pub event_id: String,
    pub system_id: String,
    pub world_id: String,
    pub epoch: u64,
    pub event_type: String,
    pub title: String,
    pub created_at: String,
    pub dedupe_key: Option<String>,
    pub visibility: String,
}

#[cfg(test)]
mod engine_tests {
    use super::*;
    use world_core::json::parse_str;

    fn remove_dir_best_effort(path: &std::path::Path) {
        fn remove(path: &std::path::Path) {
            if path.is_dir() {
                if let Ok(entries) = std::fs::read_dir(path) {
                    let children: Vec<std::path::PathBuf> =
                        entries.flatten().map(|e| e.path()).collect();
                    for child in children {
                        remove(&child);
                    }
                }
                for attempt in 0..5 {
                    if std::fs::remove_dir(path).is_ok() && !path.exists() {
                        break;
                    }
                    if attempt < 4 {
                        std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                    }
                }
            } else if path.exists() {
                for attempt in 0..5 {
                    let _ = std::fs::remove_file(path);
                    if !path.exists() {
                        break;
                    }
                    if attempt < 4 {
                        std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                    }
                }
            }
        }
        remove(path);
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let name = format!(
            "weilan_ffi_{tag}_{}_{}",
            std::process::id(),
            world_core::now_iso8601().replace([':', 'T', 'Z', '-'], "")
        );
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let fallback = manifest.join("../../target/ffi-test-tmp").join(&name);
        for dir in [
            std::env::temp_dir().join(&name),
            std::path::absolute(&fallback).unwrap_or(fallback),
        ] {
            if std::fs::create_dir_all(&dir).is_ok() {
                return dir;
            }
        }
        panic!("创建临时目录失败：{name}");
    }

    fn call(engine: &mut Engine, method: &str, body: &str) -> world_core::Json {
        let req = parse_str(body).unwrap();
        engine
            .call(method, &req)
            .unwrap_or_else(|e| panic!("{method} failed: {e:?}"))
    }

    #[test]
    fn turn_commit_branch_theme_backup_flow() {
        let root = temp_root("flow");
        let mut engine = Engine::open(&root).unwrap();
        let import_req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(
                r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"测试角色","description":"测试卡","first_mes":"你好，旅人。"}}"#.as_bytes()
            )
        );
        let imported = call(&mut engine, "import_package", &import_req);
        let card_id = imported
            .get("card")
            .and_then(|c| c.get("card_id"))
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let created = call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w1","title":"测试角色","card_id":"{card_id}","card_kind":"character","persona_id":"p1"}}"#
            ),
        );
        assert_eq!(
            created.get("epoch").and_then(world_core::Json::as_u64),
            Some(1)
        );

        let draft = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w1","epoch":1,"player_input":"你好"}"#,
        );
        let draft_id = draft
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let variant = call(
            &mut engine,
            "generate_variant",
            &format!(
                r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","raw_response":"你好，旅人。"}}"#
            ),
        );
        let variant_id = variant
            .get("variant_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        // 候选不写世界状态。
        let opened_before = call(&mut engine, "open_world", r#"{"session_id":"w1"}"#);
        assert_eq!(
            opened_before.get("rev").and_then(world_core::Json::as_u64),
            Some(0)
        );
        let committed = call(
            &mut engine,
            "commit_turn",
            &format!(
                r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","variant_id":"{variant_id}"}}"#
            ),
        );
        let rev = committed
            .get("rev")
            .and_then(world_core::Json::as_u64)
            .unwrap();
        assert!(rev >= 1);
        // 重复提交同一候选 → Conflict。
        let req = parse_str(&format!(
            r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","variant_id":"{variant_id}"}}"#
        ))
        .unwrap();
        assert!(matches!(
            engine.call("commit_turn", &req),
            Err(FfiError::Conflict(_))
        ));
        // 旧 epoch 被拒。
        let stale = parse_str(r#"{"session_id":"w1","epoch":0,"player_input":"x"}"#).unwrap();
        assert!(matches!(
            engine.call("begin_turn", &stale),
            Err(FfiError::EpochMismatch { .. })
        ));

        // Persona 最小创建与绑定
        let persona = call(
            &mut engine,
            "upsert_persona",
            r#"{"persona_id":"p1","name":"阿澜","age":24}"#,
        );
        assert_eq!(
            persona.get("persona_id").and_then(world_core::Json::as_str),
            Some("p1")
        );
        let bound = call(
            &mut engine,
            "bind_persona",
            r#"{"session_id":"w1","persona_id":"p1"}"#,
        );
        assert_eq!(
            bound.get("bound").and_then(world_core::Json::as_bool),
            Some(true)
        );

        // 检查点与分支
        let msgs = call(&mut engine, "list_messages", r#"{"session_id":"w1"}"#);
        let first_msg = msgs
            .get("messages")
            .and_then(world_core::Json::as_array)
            .and_then(|a| a.first())
            .and_then(|m| m.get("message_id"))
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let cp = call(
            &mut engine,
            "checkpoint_from_message",
            &format!(r#"{{"session_id":"w1","epoch":1,"message_id":"{first_msg}"}}"#),
        );
        assert!(cp.get("snapshot_id").is_some());
        let branch = call(
            &mut engine,
            "branch_from_message",
            &format!(r#"{{"session_id":"w1","epoch":1,"message_id":"{first_msg}"}}"#),
        );
        let branch_session = branch
            .get("session_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let branch_epoch = branch
            .get("epoch")
            .and_then(world_core::Json::as_u64)
            .unwrap();
        assert_eq!(branch_epoch, 2);
        // 父存档独立不受分支影响
        let parent = call(&mut engine, "open_world", r#"{"session_id":"w1"}"#);
        assert_eq!(
            parent.get("rev").and_then(world_core::Json::as_u64),
            Some(rev)
        );
        assert_eq!(
            parent
                .get("session")
                .and_then(|s| s.get("epoch"))
                .and_then(world_core::Json::as_u64),
            Some(1)
        );
        let _ = branch_session;

        // 主题导入/应用/移除
        let theme = call(
            &mut engine,
            "import_theme",
            r##"{"theme_id":"t1","name":"默认","version":"1.0.0","tokens":{"app":{"color":"#101418","background_color":"#0b0e12","fg":"#f5f5f5"},"button":{"accent":"#4f8cff"}}}"##,
        );
        assert_eq!(
            theme.get("theme_id").and_then(world_core::Json::as_str),
            Some("t1")
        );
        let applied = call(
            &mut engine,
            "apply_theme",
            r#"{"session_id":"w1","theme_id":"t1"}"#,
        );
        assert!(applied.get("resolved").is_some());
        let removed = call(&mut engine, "remove_theme", r#"{"theme_id":"t1"}"#);
        assert_eq!(
            removed.get("removed").and_then(world_core::Json::as_bool),
            Some(true)
        );

        // 备份导出/恢复不含密钥
        let backup = call(&mut engine, "export_backup", "{}");
        let content = backup
            .get("content")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        assert!(!content.contains("api_key"));
        let mut engine2 = Engine::open(root.join("restored")).unwrap();
        let restored_req = parse_str(&format!(
            r#"{{"content":{}}}"#,
            world_core::Json::from(content).to_json_string()
        ))
        .unwrap();
        engine2.call("import_backup", &restored_req).unwrap();
        let sessions = call(&mut engine2, "list_sessions", "{}");
        assert!(
            sessions
                .get("sessions")
                .and_then(world_core::Json::as_array)
                .unwrap()
                .len()
                >= 2
        );

        // 卸载卡清理：级联删除后会话索引与会话存档文件均清理
        let removed = call(
            &mut engine,
            "remove_card",
            &format!(r#"{{"card_id":"{card_id}"}}"#),
        );
        let session_dbs = removed
            .get("session_save_dbs_removed")
            .and_then(world_core::Json::as_array)
            .cloned()
            .unwrap_or_default();
        assert!(
            !session_dbs.is_empty(),
            "卸载报告应列出被清理的会话存档：{removed:?}"
        );
        let leftovers: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with("save_s_"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "卸载后不应残留会话存档：{leftovers:?}"
        );
        assert!(
            removed
                .get("session_cleanup_failures")
                .and_then(world_core::Json::as_array)
                .is_some_and(|a| a.is_empty()),
            "会话存档清理不应有失败项"
        );
        let after = call(&mut engine, "list_sessions", "{}");
        assert!(
            after
                .get("sessions")
                .and_then(world_core::Json::as_array)
                .unwrap()
                .is_empty()
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn variant_limit_and_auto_summary_trigger() {
        let root = temp_root("limits");
        let mut engine = Engine::open(&root).unwrap();
        let import_req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(
                r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"限额角色","description":"测试卡"}}"#.as_bytes()
            )
        );
        let imported = call(&mut engine, "import_package", &import_req);
        let card_id = imported
            .get("card")
            .and_then(|c| c.get("card_id"))
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w1","title":"限额角色","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        let draft = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w1","epoch":1,"player_input":"第一回合"}"#,
        );
        let draft_id = draft
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let mut last_variant = String::new();
        for i in 0..5 {
            let variant = call(
                &mut engine,
                "generate_variant",
                &format!(
                    r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","raw_response":"候选正文 {i}"}}"#
                ),
            );
            last_variant = variant
                .get("variant_id")
                .and_then(world_core::Json::as_str)
                .unwrap()
                .to_string();
        }
        let sixth = parse_str(&format!(
            r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","raw_response":"第六个候选"}}"#
        ))
        .unwrap();
        match engine.call("generate_variant", &sixth) {
            Err(FfiError::Validation(detail)) => assert_eq!(detail.code, "VARIANT_LIMIT_REACHED"),
            other => panic!("第 6 个候选应被硬拒绝，实际：{other:?}"),
        }
        let active = call(&mut engine, "get_active_draft", r#"{"session_id":"w1"}"#);
        assert_eq!(
            active
                .get("variants")
                .and_then(world_core::Json::as_array)
                .map(|a| a.len()),
            Some(5)
        );
        let first_commit = call(
            &mut engine,
            "commit_turn",
            &format!(
                r#"{{"session_id":"w1","epoch":1,"draft_id":"{draft_id}","variant_id":"{last_variant}"}}"#
            ),
        );
        assert_eq!(
            first_commit
                .get("summary_updated")
                .and_then(world_core::Json::as_bool),
            Some(false),
            "2 条消息不应触发摘要"
        );

        let mut last_summary_flag = false;
        for turn in 2..=16u32 {
            let draft = call(
                &mut engine,
                "begin_turn",
                &format!(r#"{{"session_id":"w1","epoch":1,"player_input":"玩家第 {turn} 回合"}}"#),
            );
            let did = draft
                .get("draft_id")
                .and_then(world_core::Json::as_str)
                .unwrap()
                .to_string();
            let variant = call(
                &mut engine,
                "generate_variant",
                &format!(
                    r#"{{"session_id":"w1","epoch":1,"draft_id":"{did}","raw_response":"角色第 {turn} 回合回应"}}"#
                ),
            );
            let vid = variant
                .get("variant_id")
                .and_then(world_core::Json::as_str)
                .unwrap()
                .to_string();
            let committed = call(
                &mut engine,
                "commit_turn",
                &format!(
                    r#"{{"session_id":"w1","epoch":1,"draft_id":"{did}","variant_id":"{vid}"}}"#
                ),
            );
            let flag = committed
                .get("summary_updated")
                .and_then(world_core::Json::as_bool)
                .unwrap_or(false);
            if turn < 16 {
                assert!(
                    !flag,
                    "第 {turn} 回合（{} 条消息）不应触发 >30 阈值",
                    turn * 2
                );
            }
            last_summary_flag = flag;
        }
        assert!(last_summary_flag, "第 16 回合 32 条消息应触发自动摘要");
        let save = world_store::SaveStore::open(&root, "s_w1").unwrap();
        let summary = save
            .latest_summary("w1")
            .unwrap()
            .expect("提交后应落一条 MemorySummary");
        assert_eq!(summary.covers_message_ids.len(), 20);
        assert_eq!(summary.source_rev, Some(16));
        assert_eq!(summary.generator, "deterministic");
        assert!(summary.text.contains("玩家第 2 回合"));
        remove_dir_best_effort(&root);
    }

    #[test]
    fn catch_up_is_rejected_when_sim_disabled() {
        let root = temp_root("simdisabled");
        let mut engine = Engine::open(&root).unwrap();
        let import_req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(
                r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"角色卡","description":"仅角色"}}"#.as_bytes()
            )
        );
        let imported = call(&mut engine, "import_package", &import_req);
        let card_id = imported
            .get("card")
            .and_then(|c| c.get("card_id"))
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w1","title":"角色卡","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        let before = call(&mut engine, "open_world", r#"{"session_id":"w1"}"#);
        assert_eq!(
            before.get("rev").and_then(world_core::Json::as_u64),
            Some(0)
        );
        let req = parse_str(r#"{"session_id":"w1","epoch":1,"elapsed_minutes":60}"#).unwrap();
        match engine.call("catch_up", &req) {
            Err(FfiError::Validation(detail)) => assert_eq!(detail.code, "SIM_DISABLED"),
            other => panic!("未启用推演的会话应拒绝补算，实际：{other:?}"),
        }
        let after = call(&mut engine, "open_world", r#"{"session_id":"w1"}"#);
        assert_eq!(
            after.get("rev").and_then(world_core::Json::as_u64),
            Some(0),
            "被拒绝的补算不得推进 rev"
        );
        assert_eq!(
            after
                .get("tick")
                .and_then(world_core::Json::as_u64)
                .or_else(|| {
                    after
                        .get("world")
                        .and_then(|w| w.get("tick"))
                        .and_then(world_core::Json::as_u64)
                })
                .unwrap_or(0),
            0,
            "被拒绝的补算不得推进 tick"
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn world_card_imports_and_enables_sim_and_system_by_default() {
        let root = temp_root("worldcard");
        let mut engine = Engine::open(&root).unwrap();
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../spec/fixtures/world-card.v1.json"),
        )
        .unwrap();
        let import_req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(&bytes)
        );
        let imported = call(&mut engine, "import_package", &import_req);
        assert_eq!(
            imported.get("kind").and_then(world_core::Json::as_str),
            Some("world")
        );
        let card_id = imported
            .get("card")
            .and_then(|c| c.get("card_id"))
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        assert_eq!(card_id, "card:world:canglan-001");
        let cards = call(&mut engine, "list_cards", "{}");
        assert!(
            cards
                .get("cards")
                .and_then(world_core::Json::as_array)
                .unwrap()
                .iter()
                .any(|c| c.get("kind").and_then(world_core::Json::as_str) == Some("world"))
        );
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w_world","title":"苍蓝大陆·落难滩","card_id":"{card_id}","card_kind":"world"}}"#
            ),
        );
        let opened = call(&mut engine, "open_world", r#"{"session_id":"w_world"}"#);
        let session = opened.get("session").expect("open_world 返回 session");
        assert_eq!(
            session
                .get("sim_enabled")
                .and_then(world_core::Json::as_bool),
            Some(true),
            "世界卡会话应默认启用本地推演"
        );
        assert_eq!(
            session
                .get("system_enabled")
                .and_then(world_core::Json::as_bool),
            Some(true),
            "世界卡会话应默认启用系统实体"
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn jni_envelope_and_error_are_stable() {
        let root = temp_root("envelope");
        let text = jni::call_json_text(&root, "get_profile", "{}");
        let v = parse_str(&text).unwrap();
        assert_eq!(v.get("ok").and_then(world_core::Json::as_bool), Some(true));
        let bad = jni::call_json_text(&root, "open_world", r#"{"session_id":"missing"}"#);
        let v = parse_str(&bad).unwrap();
        assert_eq!(v.get("ok").and_then(world_core::Json::as_bool), Some(false));
        assert_eq!(
            v.get("error")
                .and_then(|e| e.get("code"))
                .and_then(world_core::Json::as_str),
            Some("NOT_FOUND")
        );
        remove_dir_best_effort(&root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_have_stable_codes_and_safe_messages() {
        let errors = [
            FfiError::Validation(ErrorDetail {
                code: "BAD".into(),
                message: "bad".into(),
                path: Some("/secret/path".into()),
            }),
            FfiError::NotFound("id".into()),
            FfiError::Conflict("rev".into()),
            FfiError::EpochMismatch {
                expected: 2,
                actual: 1,
            },
            FfiError::Busy,
            FfiError::Cancelled,
            FfiError::BudgetExceeded {
                kind: "tokens".into(),
                limit: 100,
            },
            FfiError::UnsupportedFormat {
                kind: "png".into(),
                reason: "unsupported".into(),
            },
            FfiError::Io("C:/secret/key.txt".into()),
        ];
        for err in errors {
            assert!(!err.error_code().is_empty());
            let text = err.to_string();
            assert!(!text.is_empty());
            assert!(!text.contains("secret"), "UI 提示不得泄露内部路径");
        }
    }
}

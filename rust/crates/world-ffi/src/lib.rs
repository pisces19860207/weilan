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

    fn import_stored(engine: &mut Engine, bytes: &[u8]) -> String {
        let req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(bytes)
        );
        let imported = call(engine, "import_package", &req);
        imported
            .get("card_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string()
    }

    #[test]
    fn standalone_lorebook_imports_and_lists_via_ffi() {
        let root = temp_root("lorebook");
        let mut engine = Engine::open(&root).unwrap();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/fixtures/import/world-book-mcp-lorebook.json"
        ))
        .unwrap();
        let req = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(&bytes)
        );
        let imported = call(&mut engine, "import_package", &req);
        assert_eq!(
            imported.get("kind").and_then(world_core::Json::as_str),
            Some("lorebook")
        );
        assert_eq!(
            imported.get("stored").and_then(world_core::Json::as_bool),
            Some(true)
        );
        let card_id = imported
            .get("card_id")
            .and_then(world_core::Json::as_str)
            .unwrap();
        assert!(card_id.starts_with("lorebook:"));
        assert!(
            imported
                .get("lore_entries")
                .and_then(world_core::Json::as_u64)
                .unwrap_or(0)
                > 0
        );
        let listed = call(&mut engine, "list_lorebooks", "{}");
        let books = listed
            .get("books")
            .and_then(world_core::Json::as_array)
            .unwrap();
        assert!(
            books
                .iter()
                .any(|b| b.get("card_id").and_then(world_core::Json::as_str) == Some(card_id))
        );
        // 重复导入同一独立世界书 → 冲突，不产生第二份数据。
        let duplicate = engine
            .call("import_package", &parse_str(&req).unwrap())
            .unwrap_err();
        assert!(matches!(duplicate, crate::FfiError::Conflict(_)));
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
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

        // 卸载卡清理：级联删除后会话索引清理
        let _ = call(
            &mut engine,
            "remove_card",
            &format!(r#"{{"card_id":"{card_id}"}}"#),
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
    fn m7_world_card_starts_sim_and_blocks_character_catch_up() {
        let root = temp_root("m7-world-card");
        let mut engine = Engine::open(&root).unwrap();
        let world_json = r#"{
          "schema_version":1,
          "type":"world",
          "world_id":"harbor-m7",
          "name":"雾港",
          "mode":"fictional",
          "ruleset":{"module_id":"harbor","params":{"scale":"1:48"}},
          "initial_state":{"time":"初春·清晨","location":"南岸滩涂","weather":"薄雾转晴"},
          "tick_config":{"tick_unit":"1 world minute","background_every_n_ticks":1,"focus_radius":2},
          "system_entities":[{
            "system_id":"sys-harbor",
            "name":"码头行会",
            "rules":{"mode":"daily_check"},
            "system_rules":[{
              "rule_id":"dock-tick",
              "title":"码头潮汐",
              "event_type":"settlement",
              "settlement":"tick",
              "trigger":{"kind":"time","every_minutes":1,"start_minute":0},
              "effects":[{"var":"points","op":"add","value":1}],
              "reward_label":"潮汐 +1",
              "max_triggers":3,
              "priority":10
            }]
          }]
        }"#;
        let card_id = import_stored(&mut engine, world_json.as_bytes());
        assert_eq!(card_id, "world:harbor-m7");

        // 不传 card_kind 时由内容库里的世界卡 kind 推导，自动启用 sim / system。
        let created = call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-m7","title":"雾港","card_id":"{card_id}","persona_id":"p1"}}"#
            ),
        );
        assert!(created.get("state_hash").is_some());
        let opened = call(&mut engine, "open_world", r#"{"session_id":"w-m7"}"#);
        assert_eq!(
            opened
                .get("session")
                .and_then(|s| s.get("sim_enabled"))
                .and_then(world_core::Json::as_bool),
            Some(true)
        );
        assert_eq!(
            opened
                .get("session")
                .and_then(|s| s.get("system_enabled"))
                .and_then(world_core::Json::as_bool),
            Some(true)
        );
        let slice = call(&mut engine, "get_state_slice", r#"{"session_id":"w-m7"}"#);
        assert_eq!(
            slice.get("location").and_then(world_core::Json::as_str),
            Some("南岸滩涂")
        );
        assert_eq!(
            slice.get("weather").and_then(world_core::Json::as_str),
            Some("薄雾转晴")
        );
        let caught = call(
            &mut engine,
            "catch_up",
            r#"{"session_id":"w-m7","epoch":1,"elapsed_minutes":60}"#,
        );
        assert_eq!(
            caught.get("tick").and_then(world_core::Json::as_u64),
            Some(60)
        );
        assert_eq!(
            caught
                .get("clock_minutes")
                .and_then(world_core::Json::as_u64),
            Some(60)
        );
        let events = call(
            &mut engine,
            "list_system_events",
            r#"{"session_id":"w-m7"}"#,
        );
        let event_count = events
            .get("events")
            .and_then(world_core::Json::as_array)
            .map_or(0, Vec::len);
        assert_eq!(event_count, 3, "离线补算应汇总横跨多个 tick 的系统事件");

        // 角色卡会话不启用世界模拟：catch_up 必须拒绝且状态保持 rev 0。
        let char_card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"白露","description":"测试卡"}}"#;
        let char_card_id = import_stored(&mut engine, char_card.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-char","title":"白露","card_id":"{char_card_id}","card_kind":"character"}}"#
            ),
        );
        let refused = engine.call(
            "catch_up",
            &parse_str(r#"{"session_id":"w-char","epoch":1,"elapsed_minutes":60}"#).unwrap(),
        );
        match refused {
            Err(FfiError::Validation(detail)) => assert_eq!(detail.code, "SIM_DISABLED"),
            other => panic!("角色卡补算应被拒绝：{other:?}"),
        }
        let opened = call(&mut engine, "open_world", r#"{"session_id":"w-char"}"#);
        assert_eq!(
            opened.get("rev").and_then(world_core::Json::as_u64),
            Some(0)
        );
        assert_eq!(
            opened
                .get("session")
                .and_then(|s| s.get("sim_enabled"))
                .and_then(world_core::Json::as_bool),
            Some(false)
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn s3b_player_physiology_seeded_and_readouts_move_after_catch_up() {
        let root = temp_root("s3bb");
        let mut engine = Engine::open(&root).unwrap();
        let world_json = r#"{
          "schema_version":1,
          "type":"world",
          "world_id":"harbor-m7",
          "name":"雾港",
          "mode":"fictional",
          "ruleset":{"module_id":"harbor","params":{"scale":"1:48"}},
          "initial_state":{"time":"初春·清晨","location":"南岸滩涂","weather":"薄雾转晴"},
          "tick_config":{"tick_unit":"1 world minute","background_every_n_ticks":1,"focus_radius":2},
          "system_entities":[{"system_id":"sys-harbor","name":"码头行会","rules":{"mode":"daily_check"},"system_rules":[{"rule_id":"dock-tick","title":"码头潮汐","event_type":"settlement","settlement":"tick","trigger":{"kind":"time","every_minutes":1,"start_minute":0},"effects":[{"var":"points","op":"add","value":1}],"reward_label":"潮汐 +1","max_triggers":3,"priority":10}]}]
        }"#;
        let card_id = import_stored(&mut engine, world_json.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(r#"{{"world_id":"w-m7","title":"雾港","card_id":"{card_id}"}}"#),
        );
        call(&mut engine, "open_world", r#"{"session_id":"w-m7"}"#);

        // 1) 新世界即种入玩家生理档案（S3b 之前 entities 为空，读数恒为环境基线）。
        let player = call(
            &mut engine,
            "get_entity_profile",
            r#"{"session_id":"w-m7","entity_id":"player"}"#,
        );
        assert!(
            player
                .get("dynamic_state")
                .and_then(|d| d.get("physiology"))
                .map(world_core::Json::is_object)
                .unwrap_or(false),
            "新建世界应种入玩家生理档案：{player:?}"
        );

        // 2) 补算前切片没有读数（还没跑过 tick）。
        let before = call(&mut engine, "get_state_slice", r#"{"session_id":"w-m7"}"#);
        assert_eq!(
            before.get("body"),
            Some(&world_core::Json::Null),
            "未推进前切片不带读数"
        );

        // 3) 离线补算 60 分钟 → 生理档案被世界模型推进，读数离开环境基线并随切片下发。
        call(
            &mut engine,
            "catch_up",
            r#"{"session_id":"w-m7","epoch":1,"elapsed_minutes":60}"#,
        );
        let after = call(&mut engine, "get_state_slice", r#"{"session_id":"w-m7"}"#);
        let body = after.get("body").expect("切片应带体感读数");
        let num = |key: &str| {
            body.get(key)
                .and_then(world_core::Json::as_i64)
                .unwrap_or(0)
        };
        assert!(num("heat") > 5, "热感应离开环境基线 5：{body:?}");
        assert!(num("recovery") >= 20, "恢复读数应由精力通道驱动：{body:?}");
        assert!(num("reflex") >= 5, "反射读数应由呼吸通道驱动：{body:?}");
        let text = after
            .get("text")
            .and_then(world_core::Json::as_str)
            .unwrap_or("");
        assert!(text.contains("body："), "文字切片应带读数行：{text}");

        // 4) 生理档案在 WorldState 里（世界真值，由 world-rules::physiology 推进），
        //    但体感读数不进 WorldState（只读派生量）。
        let mut save = world_store::SaveStore::open(&root, "s_w-m7").unwrap();
        let rec = save.load_state().unwrap().expect("世界状态");
        assert!(
            rec.state
                .entities
                .get("player")
                .and_then(|e| e.get("dynamic_state"))
                .and_then(|d| d.get("physiology"))
                .map(world_core::Json::is_object)
                .unwrap_or(false),
            "世界真值应保留被推进后的玩家生理档案"
        );
        let state_text = rec.state.to_json().to_json_string();
        assert!(
            !state_text.contains("body_readout"),
            "体感读数不得写入世界真值"
        );

        // 5) 旧会话（S3b 之前创建、entities 没有 player）在 catch_up 时回填生理档案。
        let mut legacy = rec.state.clone();
        legacy.entities.remove("player");
        save.save_state(&legacy).unwrap();
        call(
            &mut engine,
            "catch_up",
            r#"{"session_id":"w-m7","epoch":1,"elapsed_minutes":1}"#,
        );
        let backfilled = call(
            &mut engine,
            "get_entity_profile",
            r#"{"session_id":"w-m7","entity_id":"player"}"#,
        );
        assert!(
            backfilled
                .get("dynamic_state")
                .and_then(|d| d.get("physiology"))
                .map(world_core::Json::is_object)
                .unwrap_or(false),
            "旧会话补算时应回填玩家生理档案：{backfilled:?}"
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn m7_variant_cap_and_auto_summary_after_commit() {
        let root = temp_root("m7-narrate");
        let mut engine = Engine::open(&root).unwrap();
        let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"白露","description":"测试卡"}}"#;
        let card_id = import_stored(&mut engine, card.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-sum","title":"白露","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        let draft = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w-sum","epoch":1,"player_input":"开始"}"#,
        );
        let draft_id = draft
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        for idx in 0..5 {
            call(
                &mut engine,
                "generate_variant",
                &format!(
                    r#"{{"session_id":"w-sum","epoch":1,"draft_id":"{draft_id}","raw_response":"候选 {idx}"}}"#
                ),
            );
        }
        let limited = engine.call(
            "generate_variant",
            &parse_str(&format!(
                r#"{{"session_id":"w-sum","epoch":1,"draft_id":"{draft_id}","raw_response":"候选 6"}}"#
            ))
            .unwrap(),
        );
        match limited {
            Err(FfiError::Validation(detail)) => assert_eq!(detail.code, "VARIANT_LIMIT"),
            other => panic!("第 6 个候选应被上限拒绝：{other:?}"),
        }
        call(
            &mut engine,
            "discard_draft",
            r#"{"session_id":"w-sum","draft_id":"draft-000001"}"#,
        );

        // 每回合 2 条可用消息；第 15 回合达到 30 条（未超过阈值），第 16 回合 32 条触发摘要。
        let mut statuses = Vec::new();
        for turn in 1..=16u64 {
            let draft = call(
                &mut engine,
                "begin_turn",
                &format!(r#"{{"session_id":"w-sum","epoch":1,"player_input":"第 {turn} 轮"}}"#),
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
                    r#"{{"session_id":"w-sum","epoch":1,"draft_id":"{draft_id}","raw_response":"第 {turn} 轮回复"}}"#
                ),
            );
            let variant_id = variant
                .get("variant_id")
                .and_then(world_core::Json::as_str)
                .unwrap()
                .to_string();
            let committed = call(
                &mut engine,
                "commit_turn",
                &format!(
                    r#"{{"session_id":"w-sum","epoch":1,"draft_id":"{draft_id}","variant_id":"{variant_id}"}}"#
                ),
            );
            statuses.push(
                committed
                    .get("summary_status")
                    .and_then(world_core::Json::as_str)
                    .unwrap()
                    .to_string(),
            );
        }
        assert_eq!(statuses[14], "not_due", "30 条时仍未超过阈值");
        assert_eq!(statuses[15], "updated", "超过 30 条后自动更新摘要");
        let save = world_store::SaveStore::open(&root, "s_w-sum").unwrap();
        let summary = save.latest_summary("w-sum").unwrap().expect("应有摘要");
        assert!(!summary.covers_message_ids.is_empty());
        remove_dir_best_effort(&root);
    }

    #[test]
    fn m7_remove_card_cleans_session_save_files() {
        let root = temp_root("m7-remove");
        let mut engine = Engine::open(&root).unwrap();
        let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"白露","description":"测试卡"}}"#;
        let card_id = import_stored(&mut engine, card.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-clean","title":"白露","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        assert!(root.join("save_s_w-clean.db").exists());
        let removed = call(
            &mut engine,
            "remove_card",
            &format!(r#"{{"card_id":"{card_id}"}}"#),
        );
        assert!(
            removed
                .get("session_save_ids_removed")
                .and_then(world_core::Json::as_array)
                .is_some_and(|ids| ids.iter().any(|v| v.as_str() == Some("s_w-clean")))
        );
        assert!(
            removed
                .get("session_save_cleanup_errors")
                .and_then(world_core::Json::as_array)
                .is_some_and(Vec::is_empty)
        );
        assert!(!root.join("save_s_w-clean.db").exists());
        assert!(!root.join("save_s_w-clean.db-wal").exists());
        assert!(!root.join("save_s_w-clean.db-shm").exists());
        assert!(!root.join("save_s_w-clean.db-journal").exists());
        let sessions = call(&mut engine, "list_sessions", "{}");
        assert!(
            sessions
                .get("sessions")
                .and_then(world_core::Json::as_array)
                .is_some_and(Vec::is_empty)
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn m7_delete_session_cleans_session_save_files() {
        let root = temp_root("m7-delete-session");
        let mut engine = Engine::open(&root).unwrap();
        let card = r#"{"spec":"chara_card_v2","spec_version":"2.0","data":{"name":"白露","description":"测试卡"}}"#;
        let card_id = import_stored(&mut engine, card.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-del","title":"白露","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        let sessions = call(&mut engine, "list_sessions", "{}");
        let session = sessions
            .get("sessions")
            .and_then(world_core::Json::as_array)
            .and_then(|list| list.first())
            .expect("应创建会话");
        let session_id = session
            .get("session_id")
            .and_then(world_core::Json::as_str)
            .unwrap();
        let save_id = session
            .get("save_id")
            .and_then(world_core::Json::as_str)
            .unwrap();
        let save_path = root.join(format!("save_{save_id}.db"));
        assert!(save_path.exists());
        let removed = call(
            &mut engine,
            "delete_session",
            &format!(r#"{{"session_id":"{session_id}"}}"#),
        );
        assert_eq!(
            removed.get("deleted").and_then(world_core::Json::as_bool),
            Some(true)
        );
        assert!(
            removed
                .get("session_save_files_removed")
                .and_then(world_core::Json::as_array)
                .is_some_and(|files| files
                    .iter()
                    .any(|v| v.as_str().is_some_and(|name| name.starts_with("save_"))))
        );
        assert!(!save_path.exists());
        assert!(!root.join(format!("save_{save_id}.db-wal")).exists());
        assert!(!root.join(format!("save_{save_id}.db-shm")).exists());
        assert!(!root.join(format!("save_{save_id}.db-journal")).exists());
        let sessions = call(&mut engine, "list_sessions", "{}");
        assert!(
            sessions
                .get("sessions")
                .and_then(world_core::Json::as_array)
                .is_some_and(Vec::is_empty)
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

    /// M3.2-S5：commit_turn / catch_up 落 before/after 真实快照 → `sim_state.last_delta`；
    /// Δ 与反馈切片只读（不进 world_state、不进 content_hash），同快照重算逐字一致。
    #[test]
    fn s5_turn_delta_recorded_and_feedback_slice_is_read_only() {
        let root = temp_root("s5delta");
        let mut engine = Engine::open(&root).unwrap();
        let world_json = r#"{
          "schema_version":1,
          "type":"world",
          "world_id":"harbor-s5",
          "name":"雾港",
          "mode":"fictional",
          "ruleset":{"module_id":"harbor","params":{"scale":"1:48"}},
          "initial_state":{"time":"初春·清晨","location":"南岸滩涂","weather":"薄雾转晴"},
          "tick_config":{"tick_unit":"1 world minute","background_every_n_ticks":1,"focus_radius":2},
          "system_entities":[{"system_id":"sys-harbor","name":"码头行会","rules":{"mode":"daily_check"},"system_rules":[{"rule_id":"dock-tick","title":"码头潮汐","event_type":"settlement","settlement":"tick","trigger":{"kind":"time","every_minutes":1,"start_minute":0},"effects":[{"var":"points","op":"add","value":1}],"reward_label":"潮汐 +1","max_triggers":3,"priority":10}]}]
        }"#;
        let card_id = import_stored(&mut engine, world_json.as_bytes());
        call(
            &mut engine,
            "create_world",
            &format!(r#"{{"world_id":"w-s5","title":"雾港","card_id":"{card_id}"}}"#),
        );
        call(&mut engine, "open_world", r#"{"session_id":"w-s5"}"#);
        let save = world_store::SaveStore::open(&root, "s_w-s5").unwrap();
        assert!(
            world_sim::load_sim_state(&save).unwrap().is_none(),
            "尚未补算/提交前没有 sim_state"
        );

        // 1) 离线补算 10 分钟：before/after 快照对比 → 写入 last_delta（4 类键，只读派生量）。
        call(
            &mut engine,
            "catch_up",
            r#"{"session_id":"w-s5","epoch":1,"elapsed_minutes":10}"#,
        );
        let sim_after_catch = world_sim::load_sim_state(&save)
            .unwrap()
            .expect("补算后应有 sim_state");
        let delta1 = sim_after_catch
            .last_delta
            .clone()
            .expect("补算后应有 last_delta");
        for key in ["body", "garments", "relationships", "events"] {
            assert!(
                delta1
                    .get(key)
                    .and_then(world_core::Json::as_array)
                    .is_some(),
                "Δ 缺键 {key}：{delta1:?}"
            );
        }
        let state_before_gen = save
            .load_state()
            .unwrap()
            .expect("世界状态")
            .state
            .canonical_json();
        let sim_before_gen = sim_after_catch.to_json().to_json_string();

        // 2) generate_variant 只读：前后世界状态与 sim_state JSON 逐字不变；候选文本无变化也不写 Δ。
        let draft = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w-s5","epoch":1,"player_input":"四处看看"}"#,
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
                r#"{{"session_id":"w-s5","epoch":1,"draft_id":"{draft_id}","raw_response":"海风很轻。"}}"#
            ),
        );
        let variant_id = variant
            .get("variant_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        assert_eq!(
            save.load_state()
                .unwrap()
                .expect("世界状态")
                .state
                .canonical_json(),
            state_before_gen,
            "generate_variant 不得改世界状态"
        );
        assert_eq!(
            world_sim::load_sim_state(&save)
                .unwrap()
                .unwrap()
                .to_json()
                .to_json_string(),
            sim_before_gen,
            "generate_variant 不得改 sim_state"
        );
        let content_hash_before = save.load_state().unwrap().unwrap().state.content_hash();
        assert!(
            !state_before_gen.contains("last_delta"),
            "Δ 不进世界状态/content_hash"
        );

        // 3) commit_turn：落库前后快照重算的 Δ 与存档 last_delta 逐字一致（FFI 集成金样）。
        let before_state = save.load_state().unwrap().unwrap().state;
        let before_body = world_sim::load_sim_state(&save)
            .unwrap()
            .unwrap()
            .body_readout
            .to_json();
        call(
            &mut engine,
            "commit_turn",
            &format!(
                r#"{{"session_id":"w-s5","epoch":1,"draft_id":"{draft_id}","variant_id":"{variant_id}"}}"#
            ),
        );
        let after_state = save.load_state().unwrap().unwrap().state;
        assert!(
            after_state.content_hash() != content_hash_before,
            "commit_turn 正常推进世界状态（rev/tick/生理等）"
        );
        assert!(
            !after_state
                .to_json()
                .to_json_string()
                .contains("last_delta"),
            "Δ 只进 sim_state，不进世界状态 content_hash"
        );
        let sim_after_commit = world_sim::load_sim_state(&save).unwrap().unwrap();
        let stored = sim_after_commit
            .last_delta
            .clone()
            .expect("commit 后应有 last_delta");
        let expected = world_rules::turn_delta::TurnDelta::compute(
            &before_state,
            &before_body,
            &after_state,
            &sim_after_commit.body_readout.to_json(),
        )
        .to_json();
        assert_eq!(
            stored.to_json_string(),
            expected.to_json_string(),
            "同快照重算 Δ 必须逐字一致"
        );
        // 记账类事件（commit_turn/apply_patch）不进 events 行。
        assert!(
            !stored.to_json_string().contains("commit_turn"),
            "commit_turn 属记账事件，不应进 Δ events：{stored:?}"
        );
        drop(save);
        remove_dir_best_effort(&root);
    }

    #[test]
    fn v02_fix_lore_prompt_activation_and_observability() {
        let root = temp_root("v02fix");
        let mut engine = Engine::open(&root).unwrap();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/fixtures/import/world-book-mcp-card-v2.json"
        ))
        .unwrap();
        let card_id = import_stored(&mut engine, &bytes);
        call(
            &mut engine,
            "create_world",
            &format!(
                r#"{{"world_id":"w-v02","title":"潮汐测试","card_id":"{card_id}","card_kind":"character"}}"#
            ),
        );
        let books = call(
            &mut engine,
            "list_lorebooks",
            &format!(r#"{{"card_id":"{card_id}"}}"#),
        );
        let book = books
            .get("books")
            .and_then(world_core::Json::as_array)
            .and_then(|v| v.first())
            .expect("导入卡应带一本世界书");
        let lore_id = book
            .get("lore_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let created = call(
            &mut engine,
            "create_lore_entry",
            &format!(
                r#"{{"card_id":"{card_id}","lore_id":"{lore_id}","entry":{{"id":"tide","title":"潮汐规则","keys":["潮汐"],"content":"潮汐条目正文","priority":10,"conditions":{{"enabled":true,"constant":false}},"timed":{{"sticky":2,"cooldown":3}}}}}}"#
            ),
        );
        assert_eq!(
            created
                .get("entry")
                .and_then(world_core::Json::as_object)
                .and_then(|e| e.get("id"))
                .and_then(world_core::Json::as_str),
            Some("tide")
        );

        // V02-FIX-03：世界状态切片附带只读 S6 观察字段。
        let slice = call(&mut engine, "get_state_slice", r#"{"session_id":"w-v02"}"#);
        let s6 = slice
            .get("s6_observability")
            .and_then(world_core::Json::as_object)
            .expect("get_state_slice 应返回 s6_observability");
        for key in [
            "fluid_budget",
            "relationships",
            "scene_anchor",
            "event_ttl",
            "species_profiles",
            "last_delta_line",
        ] {
            assert!(s6.contains_key(key), "s6_observability 缺字段 {key}");
        }

        // V02-FIX-02：提示词由 Rust 统一装配，预览与生成同源；缺 <world_effects> 不触发假重试。
        let draft = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w-v02","epoch":1,"player_input":"潮汐涨上来了"}"#,
        );
        let draft_id = draft
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let preview = call(
            &mut engine,
            "preview_prompt",
            &format!(r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft_id}"}}"#),
        );
        let messages = preview
            .get("messages")
            .and_then(world_core::Json::as_array)
            .unwrap();
        let all_content = messages
            .iter()
            .filter_map(|m| m.get("content").and_then(world_core::Json::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            all_content.contains("<world_effects>"),
            "统一提示词必须带强制输出契约"
        );
        assert!(
            !all_content.contains("无效果可省略"),
            "不得再出现可省略契约"
        );
        assert!(
            all_content.contains("潮汐条目正文"),
            "世界书条目应经统一装配进入提示词"
        );
        let activations = preview
            .get("activations")
            .and_then(world_core::Json::as_array)
            .unwrap();
        assert!(
            activations
                .iter()
                .any(|a| a.get("entry_id").and_then(world_core::Json::as_str) == Some("tide")),
            "预览应返回 sticky/cooldown 激活：{activations:?}"
        );
        // 原生部分解析（无 <world_effects>）→ partial 可提交，且不因假重试被覆盖成 LLM_UNREACHABLE。
        let variant = call(
            &mut engine,
            "generate_variant",
            &format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft_id}","raw_response":"海风很轻。"}}"#
            ),
        );
        assert_eq!(
            variant
                .get("parse_status")
                .and_then(world_core::Json::as_str),
            Some("partial")
        );
        let variant_note = variant
            .get("note")
            .and_then(world_core::Json::as_str)
            .unwrap_or("");
        assert!(
            !variant_note.contains("LLM_UNREACHABLE"),
            "关闭假重试后 note 不应变成 LLM_UNREACHABLE：{variant_note}"
        );
        let variant_activations = variant
            .get("lore_activations")
            .and_then(world_core::Json::as_array)
            .unwrap();
        assert!(
            variant_activations
                .iter()
                .any(|a| a.get("entry_id").and_then(world_core::Json::as_str) == Some("tide")),
            "候选应记录世界书激活：{variant_activations:?}"
        );
        let variant_id = variant
            .get("variant_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();

        // preview_prompt 支持续写变体（只读，不落库）。
        let cont_preview = call(
            &mut engine,
            "preview_prompt",
            &format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft_id}","continue_variant_id":"{variant_id}"}}"#
            ),
        );
        assert!(
            cont_preview
                .get("messages")
                .and_then(world_core::Json::as_array)
                .is_some_and(|m| !m.is_empty()),
            "续写预览应返回非空 messages"
        );

        // V02-FIX-04：草稿/放弃不推进 LoreState；提交后推进并记录窗口。
        let save = world_store::SaveStore::open(&root, "s_w-v02").unwrap();
        assert!(
            save.lore_state().unwrap().windows.is_empty(),
            "生成候选/草稿阶段不得推进 LoreState"
        );
        call(
            &mut engine,
            "discard_draft",
            &format!(r#"{{"session_id":"w-v02","draft_id":"{draft_id}"}}"#),
        );
        assert!(
            save.lore_state().unwrap().windows.is_empty(),
            "放弃草稿不得推进 LoreState"
        );

        let draft2 = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w-v02","epoch":1,"player_input":"再提一次潮汐"}"#,
        );
        let draft2_id = draft2
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let variant2 = call(
            &mut engine,
            "generate_variant",
            &format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft2_id}","raw_response":"潮声渐响。"}}"#
            ),
        );
        assert_eq!(
            variant2
                .get("parse_status")
                .and_then(world_core::Json::as_str),
            Some("partial")
        );
        let variant2_id = variant2
            .get("variant_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        assert!(save.lore_state().unwrap().windows.is_empty());
        call(
            &mut engine,
            "commit_turn",
            &format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft2_id}","variant_id":"{variant2_id}"}}"#
            ),
        );
        let window_key = format!("{card_id}::{lore_id}::tide");
        let state_after = save.lore_state().unwrap();
        let window = state_after
            .windows
            .get(&window_key)
            .unwrap_or_else(|| panic!("提交后应推进 LoreState：{:?}", state_after.windows));
        assert!(window.active_until > 0 && window.ready_at > 0);

        // 失败解析（<world_effects> 非法 JSON）可生成候选但拒绝提交，且不推进 LoreState。
        let draft3 = call(
            &mut engine,
            "begin_turn",
            r#"{"session_id":"w-v02","epoch":1,"player_input":"再试一次"}"#,
        );
        let draft3_id = draft3
            .get("draft_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let failed_variant = call(
            &mut engine,
            "generate_variant",
            &format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft3_id}","raw_response":"正文。<world_effects>{{not json}}</world_effects>"}}"#
            ),
        );
        assert_eq!(
            failed_variant
                .get("parse_status")
                .and_then(world_core::Json::as_str),
            Some("failed")
        );
        let failed_id = failed_variant
            .get("variant_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();
        let rejected = engine.call(
            "commit_turn",
            &parse_str(&format!(
                r#"{{"session_id":"w-v02","epoch":1,"draft_id":"{draft3_id}","variant_id":"{failed_id}"}}"#
            ))
            .unwrap(),
        );
        assert!(rejected.is_err(), "failed 候选必须拒绝提交");
        call(
            &mut engine,
            "discard_draft",
            &format!(r#"{{"session_id":"w-v02","draft_id":"{draft3_id}"}}"#),
        );
        assert_eq!(save.lore_state().unwrap(), state_after);

        // V02-FIX-07：世界书可配项存 prompt extra 并透传到预览；无持久副作用。
        let profile = call(
            &mut engine,
            "set_prompt_profile",
            r#"{"session_id":"w-v02","profile":{"profile_id":"default","core_version":"v1","slots":{},"author_note_depth":2,"lore_scan_messages":3,"lore_budget_chars":300}}"#,
        );
        assert_eq!(
            profile
                .get("lore_scan_messages")
                .and_then(world_core::Json::as_u64),
            Some(3)
        );
        assert_eq!(
            profile
                .get("lore_budget_chars")
                .and_then(world_core::Json::as_u64),
            Some(300)
        );
        let lore_preview = call(
            &mut engine,
            "query_lore_preview",
            r#"{"session_id":"w-v02","text":"潮汐","turn_id":"turn-x"}"#,
        );
        assert_eq!(
            lore_preview
                .get("scan_messages")
                .and_then(world_core::Json::as_u64),
            Some(3)
        );
        let lore_acts = lore_preview
            .get("activations")
            .and_then(world_core::Json::as_array)
            .unwrap();
        assert!(
            lore_acts
                .iter()
                .any(|a| a.get("entry_id").and_then(world_core::Json::as_str) == Some("tide")),
            "query_lore_preview 应返回激活列表：{lore_acts:?}"
        );
        // 显式请求参数优先于档案默认值。
        let overridden = call(
            &mut engine,
            "query_lore_preview",
            r#"{"session_id":"w-v02","text":"潮汐","turn_id":"turn-y","scan_messages":9}"#,
        );
        assert_eq!(
            overridden
                .get("scan_messages")
                .and_then(world_core::Json::as_u64),
            Some(9)
        );
        // 预览不落库：LoreState 仍停在 commit 后的窗口。
        assert_eq!(save.lore_state().unwrap(), state_after);

        drop(save);
        remove_dir_best_effort(&root);
    }

    #[test]
    fn s10_forge_web_vars_and_configurator_via_ffi() {
        let root = temp_root("s10-vars");
        let mut engine = Engine::open(&root).unwrap();

        let valid = call(
            &mut engine,
            "check_web_vars",
            r#"{"ai_variable_json":"{\"mood\":\"平静\"}","ai_variable_template":"当前心情：{{mood}}","ai_variable_prompt":"保持语气一致","enabled":true}"#,
        );
        assert_eq!(
            valid.get("valid").and_then(world_core::Json::as_bool),
            Some(true)
        );
        assert!(
            valid
                .get("model_config")
                .and_then(|config| config.get("extend"))
                .and_then(|extend| extend.get("ai_variable_enabled"))
                .and_then(world_core::Json::as_bool)
                .is_some()
        );

        let invalid = engine.call(
            "check_web_vars",
            &parse_str(
                r#"{"ai_variable_json":"{\"mood\":\"平静\"}","ai_variable_template":"引用了不存在字段 {{missing}}"}"#,
            )
            .unwrap(),
        );
        assert!(invalid.is_err(), "非法 Handlebars 模板必须被拦截");

        let sample = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/fixtures/web_configurator_serial_highway.html"
        ))
        .unwrap();
        let html_json = format!(
            r#"{{"content_base64":"{}"}}"#,
            world_card::encode_base64(&sample)
        );
        let report = call(&mut engine, "import_web_configurator", &html_json);
        assert_eq!(
            report.get("stored").and_then(world_core::Json::as_bool),
            Some(false)
        );
        assert!(
            report
                .get("configurator_fields")
                .and_then(world_core::Json::as_array)
                .is_some_and(|fields| !fields.is_empty())
        );
        remove_dir_best_effort(&root);
    }

    #[test]
    fn s10_forge_export_roundtrip_via_ffi() {
        let root = temp_root("s10-export");
        let mut engine = Engine::open(&root).unwrap();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/fixtures/import/st-card-v3.json"
        ))
        .unwrap();
        let card_id = import_stored(&mut engine, &bytes);
        let books = call(
            &mut engine,
            "list_lorebooks",
            &format!(r#"{{"card_id":"{card_id}"}}"#),
        );
        let book = books
            .get("books")
            .and_then(world_core::Json::as_array)
            .and_then(|books| books.first())
            .cloned()
            .unwrap();
        let lore_id = book
            .get("lore_id")
            .and_then(world_core::Json::as_str)
            .unwrap()
            .to_string();

        let bare = call(
            &mut engine,
            "export_lorebook",
            &format!(r#"{{"card_id":"{card_id}","lore_id":"{lore_id}","format":"web_platform"}}"#),
        );
        assert_eq!(
            bare.get("shell").and_then(world_core::Json::as_str),
            Some("bare_array")
        );
        let bare_text = bare
            .get("content")
            .and_then(world_core::Json::as_str)
            .unwrap();
        assert!(bare_text.trim_start().starts_with('['));
        let imported = call(
            &mut engine,
            "import_package",
            &format!(
                r#"{{"content_base64":"{}"}}"#,
                world_card::encode_base64(bare_text.as_bytes())
            ),
        );
        assert_eq!(
            imported
                .get("format_version")
                .and_then(world_core::Json::as_str),
            Some("web-platform-book")
        );

        let whole = call(
            &mut engine,
            "export_lorebook",
            &format!(
                r#"{{"card_id":"{card_id}","lore_id":"{lore_id}","format":"web_platform","whole_package":true}}"#
            ),
        );
        assert_eq!(
            whole.get("shell").and_then(world_core::Json::as_str),
            Some("whole_package")
        );
        assert!(
            whole
                .get("content")
                .and_then(world_core::Json::as_str)
                .is_some_and(|text| text.contains("world_book"))
        );

        let over = engine.call(
            "export_lorebook",
            &parse_str(&format!(
                r#"{{"card_id":"{card_id}","lore_id":"{lore_id}","format":"web_platform","max_value_chars":1}}"#
            ))
            .unwrap(),
        );
        assert!(over.is_err(), "超限必须报错而不是截断");

        let exported_card = call(
            &mut engine,
            "export_card",
            &format!(r#"{{"card_id":"{card_id}","format":"weilan"}}"#),
        );
        assert_eq!(
            exported_card
                .get("format")
                .and_then(world_core::Json::as_str),
            Some("weilan-card-v1")
        );
        let content = exported_card
            .get("content")
            .and_then(world_core::Json::as_str)
            .unwrap();
        let reimported = call(
            &mut engine,
            "import_package",
            &format!(
                r#"{{"content_base64":"{}"}}"#,
                world_card::encode_base64(content.as_bytes())
            ),
        );
        assert_eq!(
            reimported.get("kind").and_then(world_core::Json::as_str),
            Some("weilan_card_v1")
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

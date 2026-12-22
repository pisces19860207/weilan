// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：world-store 单测——内容导入/世界书条目增删改、存档与叙事候选的落库与重载。
use super::content::{FaultPoint, card_assets_rel_dir, card_cache_rel_dir};
use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use world_card::{import_lorebook_from_path, import_package_from_path};
use world_core::{Json, WorldEngine};
use world_lore::{LoreQuery, LoreScope, LoreSource, parse_lorebook, query_lore};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn remove_dir_best_effort(path: &Path) {
    fn remove(path: &Path) {
        if path.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                let children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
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

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = format!("weilan-m1-{}-{}-{}", label, std::process::id(), id);
        // 首选系统临时目录；个别受限环境禁止写系统临时目录时退回 target/ 下。
        let candidates = [
            std::env::temp_dir().join(&name),
            std::path::absolute(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/m1-test-tmp")
                    .join(&name),
            )
            .unwrap_or_else(|_| PathBuf::from(&name)),
        ];
        let mut last_err = None;
        for path in candidates {
            remove_dir_best_effort(&path);
            match fs::create_dir_all(&path) {
                Ok(()) => return Self { path },
                Err(err) => last_err = Some(err),
            }
        }
        panic!("创建测试临时目录失败：{last_err:?}");
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn exists(&self, rel: &str) -> bool {
        self.path.join(rel).exists()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_dir_best_effort(&self.path);
    }
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/import")
}

fn import_v2_json() -> world_card::ImportedPackage {
    import_package_from_path(&fixture_dir().join("st-card-v2.json")).expect("V2 JSON")
}

fn import_v2_png() -> world_card::ImportedPackage {
    import_package_from_path(&fixture_dir().join("st-card-v2.png")).expect("V2 PNG")
}

fn import_v3_json() -> world_card::ImportedPackage {
    import_package_from_path(&fixture_dir().join("st-card-v3.json")).expect("V3 JSON")
}

#[test]
fn sqlite_runtime_is_dynamically_loaded() {
    let info = sqlite_runtime_info().expect("系统 SQLite 应可加载");
    assert!(!info.version.is_empty());
    assert!(!info.loaded_from.is_empty());
    let temp = TempDir::new("runtime");
    let store = Store::open(temp.path()).expect("打开存储");
    assert_eq!(store.sqlite_version(), info.version);
    assert!(!store.sqlite_loaded_from().is_empty());
}

#[test]
fn imports_v2_and_persists_across_reopen() {
    let temp = TempDir::new("persist");
    let package = import_v2_json();
    let outcome;
    {
        let store = Store::open(temp.path()).expect("打开存储");
        outcome = store.import_card(&package).expect("导入 V2 JSON");
        assert_eq!(outcome.card_id, "card:st-v2:沈砚");
        assert_eq!(outcome.world_id, "world:card:st-v2:沈砚");
        assert!(temp.exists("content.db"));
        assert!(temp.exists(&outcome.save_db));
        assert!(temp.exists(&outcome.assets_dir));
        // 迁移已登记（content.db 版本 3：M1 v1 + M2 Persona 库 v2 + M4 叙事档案 v3；save 在 v3 基础上追加 M3 模拟 v4）。
        assert_eq!(
            crate::migration::schema_version(store.content.connection()).expect("迁移版本"),
            3
        );
        assert_eq!(
            crate::migration::save_migrations().len(),
            4,
            "save 迁移链含版本 1 + Persona 快照 v2 + M4 叙事草稿 v3 + M3 模拟/系统事件 v4"
        );
        // 内容库与存档库隔离：存档库在独立文件里。
        assert_ne!(outcome.save_db, "content.db");
        // 重复导入 → Conflict。
        let err = store.import_card(&package).expect_err("重复导入应冲突");
        assert_eq!(err.kind(), "Conflict");
        assert_eq!(err.code(), "CONFLICT");
        // 初始世界状态已写入存档。
        let save = store.open_save(&outcome.save_id).expect("打开存档");
        let record = save.load_state().expect("读取状态").expect("存在状态");
        assert_eq!(record.world_id, outcome.world_id);
        assert_eq!(record.rev, 0);
        assert_eq!(record.content_hash, outcome.state_hash);
    }
    // 重新打开仍有卡片与状态。
    let store = Store::open(temp.path()).expect("重新打开");
    let cards = store.list_cards().expect("列卡");
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].card_id, "card:st-v2:沈砚");
    assert_eq!(
        store.current_world().expect("指针"),
        Some(outcome.world_id.clone())
    );
    let save = store.open_save(&outcome.save_id).expect("重开存档");
    let record = save.load_state().expect("读取状态").expect("存在状态");
    assert_eq!(record.content_hash, outcome.state_hash);
}

#[test]
fn v2_json_and_png_are_equivalent() {
    let temp_json = TempDir::new("eq-json");
    let temp_png = TempDir::new("eq-png");
    let store_json = Store::open(temp_json.path()).expect("store json");
    let store_png = Store::open(temp_png.path()).expect("store png");
    let out_json = store_json
        .import_card(&import_v2_json())
        .expect("json import");
    let out_png = store_png.import_card(&import_v2_png()).expect("png import");
    assert_eq!(out_json.card_id, out_png.card_id);
    assert_eq!(out_json.world_id, out_png.world_id);
    assert_eq!(out_json.content_hash, out_png.content_hash);
    assert_eq!(out_json.state_hash, out_png.state_hash);
    let save_json = store_json.open_save(&out_json.save_id).expect("save json");
    let save_png = store_png.open_save(&out_png.save_id).expect("save png");
    let state_json = save_json.load_state().unwrap().unwrap();
    let state_png = save_png.load_state().unwrap().unwrap();
    assert_eq!(state_json.state, state_png.state);
    assert_eq!(state_json.content_hash, state_png.content_hash);
    // PNG 原图落盘到资产目录。
    let assets_dir = temp_png.path().join(&out_png.assets_dir);
    assert!(assets_dir.join("card.png").is_file());
    // JSON 导入没有 PNG 原图资源，但资产目录与表仍建立。
    assert!(temp_json.path().join(&out_json.assets_dir).is_dir());
}

#[test]
fn v3_import_persists_assets_group_greetings_and_lore() {
    let temp = TempDir::new("v3");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v3_json()).expect("导入 V3");
    assert_eq!(outcome.card_id, "card:st-v3:白露");
    assert_eq!(outcome.assets, 2, "icon.png + emblem.bin（远程 URL 跳过）");
    assert_eq!(outcome.lore_books, 1);
    assert_eq!(outcome.lore_entries, 1);
    let assets_dir = temp.path().join(&outcome.assets_dir);
    assert!(assets_dir.join("icon.png").is_file());
    assert_eq!(
        fs::read(assets_dir.join("emblem.bin")).expect("读资产"),
        b"WEILAN-EMBLEM-M1\n"
    );
    assert!(!assets_dir.join("remote.png").exists());
    // group_only_greetings 不丢。
    let stats = store.card_stats(&outcome.card_id).expect("stats");
    assert_eq!(stats.card_rows, 1);
    assert!(stats.current_world_points_to_card);
    // 按 card_id 分区读取世界书。
    let books = store.load_lorebooks(&outcome.card_id).expect("读世界书");
    assert_eq!(books.len(), 1);
    let book = parse_lorebook(&books[0].1).expect("解析世界书");
    assert_eq!(book.scope, LoreScope::Character);
    let save = store.open_save(&outcome.save_id).expect("save");
    assert_eq!(
        save.meta("card_id").unwrap().as_deref(),
        Some("card:st-v3:白露")
    );
}

#[test]
fn transaction_commit_and_rollback_semantics() {
    let temp = TempDir::new("tx");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v2_json()).expect("import");
    let mut save = store.open_save(&outcome.save_id).expect("save");
    let initial = save.load_state().unwrap().unwrap();
    let mut next = initial.state.clone();
    WorldEngine::apply_input(&mut next, "试探一步");

    // 未提交即 Drop → 自动回滚。
    {
        let tx = save.begin().expect("begin");
        tx.save_state(&next).expect("写状态");
        // 不调用 commit，tx 离开作用域 Drop 回滚。
    }
    let after_drop = save.load_state().unwrap().unwrap();
    assert_eq!(after_drop.rev, initial.rev);
    assert_eq!(after_drop.content_hash, initial.content_hash);

    // 显式 rollback。
    {
        let tx = save.begin().expect("begin");
        tx.save_state(&next).expect("写状态");
        tx.rollback().expect("rollback");
    }
    assert_eq!(save.load_state().unwrap().unwrap().rev, 0);

    // 提交成功。
    let tx = save.begin().expect("begin");
    tx.save_state(&next).expect("写状态");
    tx.commit().expect("commit");
    let committed = save.load_state().unwrap().unwrap();
    assert_eq!(committed.rev, 1);
    assert_eq!(committed.content_hash, next.content_hash());

    // 事务中途失败：第一条写入成功、第二条失败/返回 → 整体回滚。
    let mut third = next.clone();
    WorldEngine::apply_input(&mut third, "再来一步");
    {
        let tx = save.begin().expect("begin");
        tx.save_state(&third).expect("写第三条状态");
        let result: Result<(), StoreError> = Err(StoreError::io("故障注入：事务中途失败"));
        assert!(result.is_err());
        // 不 commit，Drop 回滚。
    }
    let still = save.load_state().unwrap().unwrap();
    assert_eq!(still.content_hash, next.content_hash());
    // 事件重复 → Conflict。
    let event = Json::object(vec![
        ("event_id", Json::from("evt-dup")),
        ("world_id", Json::from(outcome.world_id.clone())),
        ("rev", Json::from(1i64)),
        ("kind", Json::from("test")),
    ]);
    save.append_event(&event, "2026-12-21T00:00:00Z")
        .expect("首次事件");
    let dup = save
        .append_event(&event, "2026-12-21T00:00:01Z")
        .expect_err("重复事件");
    assert_eq!(dup.kind(), "Conflict");
    assert_eq!(save.counts().unwrap().event_rows, 1);
}

#[test]
fn snapshot_and_rollback_restore_state_and_clean_wal() {
    let temp = TempDir::new("snapshot");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v2_json()).expect("import");
    let mut save = store.open_save(&outcome.save_id).expect("save");
    let initial = save.load_state().unwrap().unwrap();

    let snap = save
        .snapshot("snap-0001", "2026-12-21T00:00:00Z")
        .expect("生成快照");
    assert_eq!(snap.rev, 0);
    assert_eq!(snap.content_hash, initial.content_hash);
    assert!(temp.exists(&snap.file_name));
    assert!(snap.byte_size > 0);
    assert_eq!(save.list_snapshots().unwrap().len(), 1);

    // 推进两步并保存。
    let mut state = initial.state.clone();
    WorldEngine::apply_input(&mut state, "第一步");
    save.save_state(&state).expect("保存第一步");
    WorldEngine::apply_input(&mut state, "第二步");
    save.save_state(&state).expect("保存第二步");
    assert_eq!(save.load_state().unwrap().unwrap().rev, 2);

    let rollback = save.rollback_to_snapshot("snap-0001").expect("回滚");
    assert_eq!(rollback.rev, 0);
    assert_eq!(rollback.content_hash, initial.content_hash);
    assert!(rollback.integrity_ok);
    let restored = save.load_state().unwrap().unwrap();
    assert_eq!(restored.rev, 0);
    assert_eq!(restored.content_hash, initial.content_hash);
    assert_eq!(restored.state, initial.state);
    assert!(save.integrity_check().unwrap());
    // 回滚后数据库仍可正常写入。
    save.save_state(&state).expect("回滚后可写");
    assert_eq!(save.load_state().unwrap().unwrap().rev, 2);
    // 不存在的快照 → NotFound。
    let missing = save.rollback_to_snapshot("nope").expect_err("不存在快照");
    assert_eq!(missing.kind(), "NotFound");
}

#[test]
fn remove_card_cascades_all_tables_and_files() {
    let temp = TempDir::new("cascade");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v3_json()).expect("import v3");
    // 追加缓存、事件、快照、存档推进。
    store
        .put_cache(&outcome.card_id, "scene-cache", &Json::from("v1"))
        .expect("cache");
    store
        .record_system_event(
            &outcome.card_id,
            &outcome.world_id,
            1,
            "import",
            "导入完成",
            Some("import-1"),
            "system",
            &Json::object(vec![("ok", Json::from(true))]),
        )
        .expect("event");
    let cache_dir = temp.path().join(card_cache_rel_dir(&outcome.card_id));
    fs::create_dir_all(&cache_dir).expect("创建缓存目录");
    fs::write(cache_dir.join("tmp.bin"), b"cache").expect("写缓存文件");
    {
        let mut save = store.open_save(&outcome.save_id).expect("save");
        save.snapshot("snap-1", "2026-12-21T00:00:00Z")
            .expect("snap");
        let mut state = save.load_state().unwrap().unwrap().state;
        WorldEngine::apply_input(&mut state, "推进");
        save.save_state(&state).expect("save state");
    }
    let before = store.card_stats(&outcome.card_id).expect("stats before");
    assert!(before.card_rows == 1 && before.world_rows == 1 && before.event_rows == 1);
    assert!(
        before.lore_book_rows == 1 && before.lore_entry_rows == 1 && before.lore_index_rows > 0
    );
    assert!(before.cache_rows == 1 && before.asset_rows == 2 && before.recent_rows == 1);
    assert!(before.current_world_points_to_card);

    let plan = store.plan_remove_card(&outcome.card_id).expect("plan");
    assert!(plan.current_world_cleared);
    assert!(plan.assets_dir.is_some());
    assert!(plan.cache_dir.is_some());
    assert!(!plan.snapshot_files.is_empty());
    assert!(plan.save_db_files.iter().any(|f| f.ends_with(".db")));

    let report = store.remove_card(&outcome.card_id).expect("remove");
    assert_eq!(report.deleted.card_rows, 1);
    assert_eq!(report.deleted.world_rows, 1);
    assert_eq!(report.deleted.event_rows, 1);
    assert_eq!(report.deleted.lore_book_rows, 1);
    assert_eq!(report.deleted.lore_entry_rows, 1);
    assert!(report.deleted.lore_index_rows > 0);
    assert_eq!(report.deleted.cache_rows, 1);
    assert_eq!(report.deleted.asset_rows, 2);
    assert_eq!(report.deleted.recent_rows, 1);
    assert!(report.current_world_cleared);
    // Windows 本机在快照文件删除后可能出现删除挂起，回收站清理会如实标记 deferred；逻辑路径必须已移除。
    #[cfg(not(windows))]
    assert!(!report.trash_cleanup_deferred);
    #[cfg(windows)]
    let _ = report.trash_cleanup_deferred;
    assert!(report.save_dbs_removed.iter().any(|f| f.ends_with(".db")));
    assert!(report.snapshot_files_removed >= 1);
    assert!(report.snapshots_dir_removed);
    assert!(report.assets_dir_removed);
    assert!(report.cache_dir_removed);

    let after = store.card_stats(&outcome.card_id).expect("stats after");
    assert!(after.is_clean(), "卸载后应零残留：{after:?}");
    assert!(store.list_cards().unwrap().is_empty());
    assert_eq!(store.current_world().unwrap(), None);
    assert!(!temp.exists(&format!("save_{}.db", outcome.save_id)));
    assert!(!temp.exists(&format!("save_{}.db-wal", outcome.save_id)));
    assert!(!temp.exists(&format!("save_{}.db-shm", outcome.save_id)));
    assert!(!temp.exists(&format!("snapshots/{}", outcome.save_id)));
    assert!(!temp.exists(&card_assets_rel_dir(&outcome.card_id)));
    assert!(!temp.exists(&card_cache_rel_dir(&outcome.card_id)));
    // 不存在的卡 → NotFound。
    let missing = store.remove_card(&outcome.card_id).expect_err("已删除");
    assert_eq!(missing.kind(), "NotFound");
    // 卸载后可重新导入，得到干净的新存档（旧快照/旧进度不继承）。
    let reimport = store.import_card(&import_v3_json()).expect("重新导入");
    let save = store.open_save(&reimport.save_id).expect("new save");
    let state = save.load_state().unwrap().unwrap();
    assert_eq!(state.rev, 0);
    assert!(save.list_snapshots().unwrap().is_empty());
}

#[test]
fn remove_card_fault_injection_never_half_deletes() {
    let temp = TempDir::new("fault-delete");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v3_json()).expect("import");
    store
        .put_cache(&outcome.card_id, "k", &Json::from(1i64))
        .expect("cache");
    store
        .record_system_event(
            &outcome.card_id,
            &outcome.world_id,
            2,
            "k",
            "t",
            None,
            "system",
            &Json::from("x"),
        )
        .expect("event");
    let mut save = store.open_save(&outcome.save_id).expect("save");
    save.snapshot("snap-a", "2026-12-21T00:00:00Z")
        .expect("snap");
    drop(save);

    let before = store.card_stats(&outcome.card_id).unwrap();
    let save_db = format!("save_{}.db", outcome.save_id);
    let assets_rel = card_assets_rel_dir(&outcome.card_id);
    let snap_rel = format!("snapshots/{}", outcome.save_id);

    for fault in [
        FaultPoint::DuringDbDelete,
        FaultPoint::BeforeStage,
        FaultPoint::MidStage,
        FaultPoint::BeforeCommit,
    ] {
        let plan = store.plan_remove_card(&outcome.card_id).expect("plan");
        let err = store
            .content()
            .remove_card_with_fault_for_test(plan, fault)
            .expect_err("注入故障应失败");
        assert_eq!(err.kind(), "Io", "fault={fault:?}");
        let after = store.card_stats(&outcome.card_id).unwrap();
        assert_eq!(after, before, "失败后内容库必须完全不变（fault={fault:?}）");
        assert!(temp.exists(&save_db), "存档库必须保留（fault={fault:?}）");
        assert!(
            temp.exists(&assets_rel),
            "资产目录必须保留（fault={fault:?}）"
        );
        assert!(
            temp.exists(&snap_rel),
            "快照目录必须保留（fault={fault:?}）"
        );
        assert_eq!(
            store.current_world().unwrap().as_deref(),
            Some(outcome.world_id.as_str())
        );
        // 失败后仍可正常打开存档。
        let s = store.open_save(&outcome.save_id).expect("存档仍可用");
        assert!(s.integrity_check().unwrap());
    }

    // AfterCommit 故障：提交后回收站清理延后，但逻辑删除已完整、原路径全消失。
    let plan = store.plan_remove_card(&outcome.card_id).expect("plan");
    let report = store
        .content()
        .remove_card_with_fault_for_test(plan, FaultPoint::AfterCommit)
        .expect("提交后清理延后仍应成功");
    assert!(report.trash_cleanup_deferred);
    let after = store.card_stats(&outcome.card_id).unwrap();
    assert!(after.is_clean());
    assert!(!temp.exists(&save_db));
    assert!(!temp.exists(&assets_rel));
    assert!(!temp.exists(&snap_rel));
    assert_eq!(store.current_world().unwrap(), None);
    let _ = temp.path();
}

#[test]
fn standalone_and_attached_lorebook_import_and_query() {
    let temp = TempDir::new("lore");
    let store = Store::open(temp.path()).expect("store");
    let card = store.import_card(&import_v2_json()).expect("import card");

    // 独立微澜世界书 → 占位分区。
    let weilan =
        import_lorebook_from_path(&fixture_dir().join("lorebook-weilan.json")).expect("weilan");
    let out = store
        .import_lorebook(None, &weilan)
        .expect("导入微澜世界书");
    assert_eq!(out.card_id, "lorebook:lore-m1-tide");
    assert!(out.created_placeholder_card);
    assert_eq!(out.lore_entries, 2);
    assert!(out.lore_index_terms > 0);
    // 重复导入同一世界书 → Conflict。
    let dup = store
        .import_lorebook(None, &weilan)
        .expect_err("重复世界书");
    assert_eq!(dup.kind(), "Conflict");

    // SillyTavern 世界书挂到已有 card_id 分区。
    let st = import_lorebook_from_path(&fixture_dir().join("lorebook-st.json")).expect("st");
    let attached = store
        .import_lorebook(Some(&card.card_id), &st)
        .expect("挂载世界书");
    assert_eq!(attached.card_id, card.card_id);
    assert!(!attached.created_placeholder_card);
    // 不存在的分区 → NotFound。
    let missing = store
        .import_lorebook(Some("card:missing"), &st)
        .expect_err("不存在分区");
    assert_eq!(missing.kind(), "NotFound");

    // 读取并查询：scope 过滤 + 关键词 + 优先级 + 预算切片，可复现。
    // V2 夹具无 character_book，挂载的 ST 世界书是该 card_id 分区下唯一一本。
    let books = store.load_lorebooks(&card.card_id).expect("load");
    assert_eq!(books.len(), 1);
    let parsed = books
        .iter()
        .map(|(_, json)| parse_lorebook(json).expect("parse"))
        .find(|book| book.scope == LoreScope::World)
        .expect("挂载的 ST 世界书为 world scope");
    assert!(!parsed.entries.is_empty());
    let sources = vec![LoreSource {
        card_id: card.card_id.clone(),
        book: parsed,
    }];
    let query = LoreQuery {
        scopes: vec![LoreScope::World],
        text: "今晚潮汐很大，灯塔那边也亮了".to_string(),
        seed: "seed-m1".to_string(),
        turn_id: "turn-1".to_string(),
        budget_chars: 80,
        ..LoreQuery::default()
    };
    let slice = query_lore(&sources, &query, None);
    assert!(!slice.hits.is_empty());
    assert!(slice.used_chars <= 80);
    assert_eq!(
        slice,
        query_lore(&sources, &query, None),
        "同输入同 seed 可复现"
    );
    // 其他分区互不影响：独立世界书占位分区有自己的 1 本，不存在的分区为空。
    let placeholder = store
        .load_lorebooks("lorebook:lore-m1-tide")
        .expect("placeholder");
    assert_eq!(placeholder.len(), 1);
    let other = store.load_lorebooks("card:missing").expect("other");
    assert!(other.is_empty());
}

#[test]
fn validation_and_not_found_errors_are_stable() {
    let temp = TempDir::new("errors");
    let store = Store::open(temp.path()).expect("store");
    assert_eq!(
        store.open_save("../bad").expect_err("非法 save_id").kind(),
        "Validation"
    );
    assert_eq!(
        store
            .plan_remove_card("card:none")
            .expect_err("不存在")
            .kind(),
        "NotFound"
    );
    let err = StoreError::from_sqlite_rc(19, "UNIQUE constraint failed: cards.card_id");
    assert_eq!(err.kind(), "Conflict");
    let io = StoreError::io("内部细节：C:\\secret\\path.db SQL select");
    assert_eq!(io.to_string(), "本地存储读写失败");
    assert!(!io.to_string().contains("secret"));
    assert!(io.detail().contains("secret"));
}

// ---------- M2：Persona 库与存档快照 ----------

fn m2_persona(persona_id: &str, name: &str, age: u32) -> world_character::Persona {
    world_character::Persona::new_minimal(persona_id, name, age).expect("最小 Persona")
}

fn m2_rich_persona() -> world_character::Persona {
    use world_core::json::parse_str;
    let mut persona = world_character::Persona::new_minimal("p-linxia", "林夏", 28).unwrap();
    let card_json = parse_str(
        r#"{
            "schema_version":1,
            "role_type":"player",
            "identity":{"name":"林夏","age":28},
            "appearance":{"details":"细眉"},
            "anchor":{"l1_tags":["薄肌","精瘦"],"genitals":{"details":"仅本地私密"}},
            "preferences":{"want_l1":["薄肌"],"boundaries":["不碰触颈部"]}
        }"#,
    )
    .unwrap();
    persona.card = world_character::EntityCard::from_json(&card_json).unwrap();
    persona.private_fields = vec!["card.anchor.genitals".to_string()];
    persona.world_overrides.insert(
        "world-a".to_string(),
        parse_str(r#"{"identity":{"age":30}}"#).unwrap(),
    );
    persona
        .meta
        .insert("note".to_string(), Json::from("本地备注"));
    persona.validate().unwrap();
    persona
}

#[test]
fn persona_library_crud_and_persistence_across_reopen() {
    let temp = TempDir::new("persona-crud");
    let persona = m2_rich_persona();
    {
        let store = Store::open(temp.path()).expect("store");
        assert_eq!(store.content().persona_count().unwrap(), 0);
        assert!(store.load_persona("p-linxia").unwrap().is_none());
        let created = store.create_persona(&persona).expect("创建 Persona");
        assert_eq!(created.persona_id(), "p-linxia");
        assert_eq!(created.name(), "林夏");
        assert_eq!(created.content_hash, persona.content_hash());
        // 重复 id → Conflict，不静默覆盖。
        let err = store.create_persona(&persona).expect_err("重复 id");
        assert_eq!(err.kind(), "Conflict");
        assert_eq!(err.code(), "CONFLICT");
        assert_eq!(store.content().persona_count().unwrap(), 1);
        // 第二个 Persona。
        let other = m2_persona("p-a", "旅人", 24);
        store.create_persona(&other).expect("第二个 Persona");
        let list = store.list_personas().expect("list");
        assert_eq!(
            list.iter().map(|r| r.persona_id()).collect::<Vec<_>>(),
            vec!["p-a", "p-linxia"]
        );
        // 更新。
        let mut updated = persona.clone();
        updated.card.tags.push("更新后".to_string());
        updated
            .meta
            .insert("note".to_string(), Json::from("更新备注"));
        let record = store.update_persona(&updated).expect("更新");
        assert_ne!(record.content_hash, created.content_hash);
        assert_eq!(
            store.load_persona("p-linxia").unwrap().unwrap().persona,
            updated
        );
        // 更新不存在的 Persona → NotFound。
        let missing = store
            .update_persona(&m2_persona("p-missing", "不存在", 30))
            .expect_err("更新不存在");
        assert_eq!(missing.kind(), "NotFound");
    }
    // 重开：数据仍在。
    {
        let store = Store::open(temp.path()).expect("reopen");
        assert_eq!(store.content().persona_count().unwrap(), 2);
        let loaded = store.load_persona("p-linxia").unwrap().expect("load");
        assert_eq!(loaded.persona.card.name(), "林夏");
        assert_eq!(loaded.persona.private_fields, vec!["card.anchor.genitals"]);
        assert!(loaded.persona.world_overrides.contains_key("world-a"));
        // 本地库保留 private 字段；云端导出过滤掉。
        let local_text = loaded.persona.local_json().to_json_string();
        assert!(local_text.contains("仅本地私密"));
        let cloud_text = loaded.persona.export_for_cloud().to_json_string();
        assert!(!cloud_text.contains("仅本地私密"));
        assert!(cloud_text.contains("薄肌"));
        // 删除：彻底移除（含 private），无软删。
        let removed = store.delete_persona("p-linxia").expect("删除");
        assert_eq!(removed.persona_id(), "p-linxia");
        assert!(store.load_persona("p-linxia").unwrap().is_none());
        assert_eq!(store.content().persona_count().unwrap(), 1);
        let again = store.delete_persona("p-linxia").expect_err("再删");
        assert_eq!(again.kind(), "NotFound");
    }
    // 重开确认删除持久生效。
    {
        let store = Store::open(temp.path()).expect("reopen2");
        assert!(store.load_persona("p-linxia").unwrap().is_none());
        assert_eq!(store.list_personas().unwrap().len(), 1);
        assert_eq!(store.content().persona_count().unwrap(), 1);
        // 删除后重新创建同一 persona_id 可以成功（无软删占位）。
        let recreated = m2_persona("p-linxia", "新林夏", 30);
        store.create_persona(&recreated).expect("重建同 id Persona");
        assert_eq!(
            store.load_persona("p-linxia").unwrap().unwrap().name(),
            "新林夏"
        );
        assert_eq!(store.content().persona_count().unwrap(), 2);
    }
}

#[test]
fn persona_validation_errors_are_stable_and_tx_failure_leaves_no_half_write() {
    let temp = TempDir::new("persona-tx");
    let store = Store::open(temp.path()).expect("store");
    let persona = m2_rich_persona();
    store.create_persona(&persona).expect("create");

    // 非法 Persona（空姓名）→ Validation，库内保持原记录。
    let mut invalid = persona.clone();
    invalid.card.identity.name = "   ".to_string();
    let err = store.update_persona(&invalid).expect_err("非法更新");
    assert_eq!(err.kind(), "Validation");
    assert_eq!(
        store.load_persona("p-linxia").unwrap().unwrap().persona,
        persona
    );
    // 非法 private 路径 → Validation。
    let mut bad_private = m2_persona("p-bad", "甲", 25);
    bad_private.private_fields = vec!["card..anchor".to_string()];
    let err = store.create_persona(&bad_private).expect_err("非法路径");
    assert_eq!(err.kind(), "Validation");
    assert!(store.load_persona("p-bad").unwrap().is_none());
    // 重复创建冲突：Display 不泄露路径/SQL。
    let dup = store.create_persona(&persona).expect_err("重复");
    let text = dup.to_string();
    assert!(text.contains("冲突"));
    assert!(!text.contains("SELECT"));
    assert!(!text.contains("content.db"));
    assert!(!text.contains("SQLite"));

    // 事务中途失败回滚：在事务内写入但未提交即 Drop → 无半写。
    {
        let conn = store.content().connection();
        let tx = crate::Tx::begin_immediate(conn).expect("begin");
        store
            .content()
            .insert_persona_tx_for_test(&tx, &m2_persona("p-tx", "半写", 30))
            .expect("事务内写入");
        // 不 commit，Drop 自动 ROLLBACK。
    }
    assert!(store.load_persona("p-tx").unwrap().is_none());
    assert_eq!(store.content().persona_count().unwrap(), 1);
}

#[test]
fn remove_card_does_not_delete_persona_library() {
    let temp = TempDir::new("persona-remove-card");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v2_json()).expect("import card");
    let persona = m2_rich_persona();
    store.create_persona(&persona).expect("create persona");
    let report = store.remove_card(&outcome.card_id).expect("卸载角色卡");
    assert!(store.card_stats(&outcome.card_id).unwrap().is_clean());
    assert!(!report.save_dbs_removed.is_empty());
    // Persona 库不受卸载卡影响。
    assert_eq!(store.content().persona_count().unwrap(), 1);
    let loaded = store
        .load_persona("p-linxia")
        .unwrap()
        .expect("Persona 仍在");
    assert_eq!(loaded.persona, persona);
    drop(store);
    let reopened = Store::open(temp.path()).expect("reopen");
    assert_eq!(reopened.list_personas().unwrap().len(), 1);
    assert!(reopened.load_persona("p-linxia").unwrap().is_some());
}

#[test]
fn save_persona_snapshot_is_immutable_across_reopen_update_and_delete() {
    let temp = TempDir::new("persona-snapshot");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v2_json()).expect("import card");
    let persona = m2_rich_persona();
    store.create_persona(&persona).expect("create persona");
    let snapshot = world_character::PersonaSnapshot::from_persona(&persona).expect("快照");
    let snapshot_hash = snapshot.content_hash().to_string();
    let source_hash = snapshot.source_hash().to_string();

    {
        let mut save = store.open_save(&outcome.save_id).expect("save");
        // 未绑定 → None。
        assert!(save.load_persona_snapshot().unwrap().is_none());
        assert_eq!(save.persona_snapshot_rows().unwrap(), 0);
        let bound = save
            .bind_persona_snapshot(&snapshot, Some("2026-12-21T01:00:00Z"))
            .expect("绑定快照");
        assert!(bound.snapshot_id > 0);
        assert_eq!(bound.bound_at, "2026-12-21T01:00:00Z");
        assert_eq!(bound.snapshot.content_hash(), snapshot_hash);
        // 重复绑定 → Conflict（快照不可变；M2 不支持中途更换 Persona）。
        let dup = save
            .bind_persona_snapshot(&snapshot, Some("2026-12-21T01:00:01Z"))
            .expect_err("重复绑定");
        assert_eq!(dup.kind(), "Conflict");
        assert_eq!(save.persona_snapshot_rows().unwrap(), 1);
        let loaded = save.load_persona_snapshot().unwrap().expect("已绑定");
        assert_eq!(loaded.snapshot.content_hash(), snapshot_hash);
        assert_eq!(loaded.snapshot.source_hash(), source_hash);
        assert_eq!(loaded.snapshot.persona(), &persona);
        assert_eq!(
            save.meta("persona_id").unwrap().as_deref(),
            Some("p-linxia")
        );
    }

    // 修改全局 Persona：旧存档快照不变。
    let mut updated = persona.clone();
    updated.card.identity.name = "林夏（改）".to_string();
    store.update_persona(&updated).expect("更新全局 Persona");
    {
        let save = store.open_save(&outcome.save_id).expect("reopen save");
        let loaded = save.load_persona_snapshot().unwrap().expect("快照仍在");
        assert_eq!(loaded.snapshot.content_hash(), snapshot_hash);
        assert_eq!(loaded.snapshot.card().name(), "林夏");
        assert_eq!(loaded.snapshot.persona(), &persona);
    }
    // 删除全局 Persona：旧存档快照仍完整可读。
    store.delete_persona("p-linxia").expect("删除全局 Persona");
    assert!(store.load_persona("p-linxia").unwrap().is_none());
    drop(store);
    let reopened = Store::open(temp.path()).expect("reopen store");
    let save = reopened.open_save(&outcome.save_id).expect("reopen save 2");
    let loaded = save.load_persona_snapshot().unwrap().expect("快照仍在2");
    assert_eq!(loaded.snapshot.content_hash(), snapshot_hash);
    assert_eq!(loaded.snapshot.source_hash(), source_hash);
    assert_eq!(loaded.snapshot.card().name(), "林夏");
    assert_eq!(
        loaded.snapshot.persona().private_fields,
        vec!["card.anchor.genitals"]
    );
    assert_eq!(save.persona_snapshot_rows().unwrap(), 1);
}

#[test]
fn persona_snapshot_survives_save_snapshot_and_rollback() {
    let temp = TempDir::new("persona-rollback");
    let store = Store::open(temp.path()).expect("store");
    let outcome = store.import_card(&import_v2_json()).expect("import card");
    let persona = m2_rich_persona();
    let snapshot = world_character::PersonaSnapshot::from_persona(&persona).expect("快照");
    let snapshot_hash = snapshot.content_hash().to_string();
    let mut save = store.open_save(&outcome.save_id).expect("save");
    save.bind_persona_snapshot(&snapshot, None).expect("绑定");
    let initial = save.load_state().unwrap().unwrap();

    // 存档快照（整库 VACUUM INTO）包含 Persona 快照。
    let snap = save
        .snapshot("snap-p-1", "2026-12-21T02:00:00Z")
        .expect("存档快照");
    assert_eq!(snap.rev, initial.rev);

    let mut state = initial.state.clone();
    WorldEngine::apply_input(&mut state, "推进一回合");
    save.save_state(&state).expect("保存世界状态");
    assert_eq!(save.load_state().unwrap().unwrap().rev, initial.rev + 1);

    let rollback = save.rollback_to_snapshot("snap-p-1").expect("回滚");
    assert!(rollback.integrity_ok);
    assert_eq!(save.load_state().unwrap().unwrap().rev, initial.rev);
    // 回滚后 Persona 快照仍在且内容一致。
    let loaded = save
        .load_persona_snapshot()
        .unwrap()
        .expect("回滚后快照仍在");
    assert_eq!(loaded.snapshot.content_hash(), snapshot_hash);
    assert_eq!(save.persona_snapshot_rows().unwrap(), 1);
    assert!(save.integrity_check().unwrap());
}

#[test]
fn imported_card_entity_json_parses_into_entity_card_losslessly() {
    let temp = TempDir::new("entity-compat");
    let store = Store::open(temp.path()).expect("store");
    let v3 = store.import_card(&import_v3_json()).expect("导入 V3");
    let v2 = store.import_card(&import_v2_json()).expect("导入 V2");
    let cards = store.list_cards().expect("list cards");
    let find_payload = |card_id: &str, field: &str| -> String {
        let mut stmt = store
            .content()
            .connection()
            .prepare("SELECT payload_json FROM cards WHERE card_id = ?1")
            .unwrap();
        stmt.bind_text(1, card_id).unwrap();
        assert!(stmt.step().unwrap() == crate::sqlite_ffi::Step::Row);
        let payload = world_core::json::parse_str(&stmt.column_text(0)).unwrap();
        payload
            .get(field)
            .map(|v| v.to_json_string())
            .unwrap_or_default()
    };
    let _ = &cards;
    // V3（白露，age=24）：解析为 EntityCard，未知字段（static_layer/source/assets）不丢，性格/描述不丢，无 orientation。
    let v3_payload = find_payload(&v3.card_id, "psychology");
    let v3_entity_json = world_core::json::parse_str(&format!(
        r#"{{"schema_version":1,"role_type":"character","identity":{{"name":"白露","age":24}},
            "psychology":{v3_payload},
            "static_layer":{{"kept":true}},
            "source":{{"format":"ccv3","spec_version":"3.0"}},
            "assets":[{{"name":"char.png","kind":"icon","sha256":"abc","bytes":3}}],
            "group_only_greetings":["群聊问候"]}}"#
    ))
    .unwrap();
    let parsed_v3 = world_character::EntityCard::from_json(&v3_entity_json).expect("V3 卡片 JSON");
    assert_eq!(parsed_v3.age(), Some(24));
    assert_eq!(parsed_v3.name(), "白露");
    assert!(
        !parsed_v3
            .section("psychology")
            .unwrap()
            .to_json_string()
            .is_empty()
    );
    let out_v3 = parsed_v3.to_json();
    assert_eq!(
        out_v3.get("static_layer"),
        v3_entity_json.get("static_layer")
    );
    assert_eq!(out_v3.get("source"), v3_entity_json.get("source"));
    assert_eq!(out_v3.get("assets"), v3_entity_json.get("assets"));
    assert_eq!(
        out_v3.get("group_only_greetings"),
        v3_entity_json.get("group_only_greetings")
    );
    assert!(out_v3.get("orientation").is_none());

    // V2（沈砚，无 age）：age 为 None，不生成 orientation，未知字段保留。
    let v2_entity_json = world_core::json::parse_str(
        r#"{"schema_version":1,"role_type":"character","identity":{"name":"沈砚","age":null},
            "psychology":{"description":"修表匠","personality":"疏离"},
            "static_layer":{"preserved":1},"source":{"format":"chara","spec_version":"2"},
            "assets":[]}"#,
    )
    .unwrap();
    let parsed_v2 = world_character::EntityCard::from_json(&v2_entity_json).expect("V2 卡片 JSON");
    assert_eq!(parsed_v2.age(), None);
    assert_eq!(parsed_v2.name(), "沈砚");
    assert_eq!(
        parsed_v2
            .section("psychology")
            .and_then(|p| p.get("description"))
            .and_then(Json::as_str),
        Some("修表匠")
    );
    assert_eq!(
        parsed_v2.to_json().get("static_layer"),
        v2_entity_json.get("static_layer")
    );
    assert!(parsed_v2.to_json().get("orientation").is_none());
    let _ = v2;
}

#[test]
fn v3_migration_upgrades_v2_content_and_save_databases() {
    use crate::migration::{apply_migrations, content_migrations, save_migrations};
    use crate::sqlite_ffi::Connection;
    use world_core::json::parse_str;
    use world_core::records::{ConnectionProfile, DraftStatus, PromptProfile, TurnDraft};

    let temp = TempDir::new("migrate-v3");
    let root = temp.path();
    let content_v2: Vec<_> = content_migrations()
        .iter()
        .copied()
        .filter(|m| m.version <= 2)
        .collect();
    let save_v2: Vec<_> = save_migrations()
        .iter()
        .copied()
        .filter(|m| m.version <= 2)
        .collect();
    assert_eq!(content_v2.len(), 2);
    assert_eq!(save_v2.len(), 2);
    {
        fs::create_dir_all(root).unwrap();
        let conn = Connection::open(&root.join("content.db")).expect("旧 content.db");
        assert_eq!(apply_migrations(&conn, &content_v2).unwrap(), 2);
    }
    {
        let conn =
            Connection::open(&crate::save::save_db_path(root, "save-legacy")).expect("旧 save.db");
        assert_eq!(apply_migrations(&conn, &save_v2).unwrap(), 2);
    }

    // 用新版本打开：自动补齐 v3，旧库原有版本记录保留
    let store = Store::open(root).expect("升级 content.db");
    let profile = ConnectionProfile::from_json(
        &parse_str(
            r#"{"profile_id":"c-legacy","name":"旧库连接","api_base":"http://127.0.0.1:11434/v1","model":"mock","context_window":8192,"secret_ref":"env:LEGACY_KEY"}"#,
        )
        .unwrap(),
    )
    .unwrap();
    store
        .content()
        .upsert_connection_profile(&profile)
        .expect("v3 连接档案表可用");
    let prompt = PromptProfile::from_json(
        &parse_str(
            r#"{"profile_id":"p-legacy","core_version":"v1","slots":{"main_prompt":"旧库提示词"},"author_note_depth":2}"#,
        )
        .unwrap(),
    )
    .unwrap();
    store
        .content()
        .upsert_prompt_profile(&prompt)
        .expect("v3 提示词档案表可用");

    let mut save = store.open_save("save-legacy").expect("升级 save db");
    let mut state = WorldEngine::init("seed", "world:legacy");
    state.rev = 2;
    save.save_state(&state).unwrap();
    let draft = TurnDraft {
        draft_id: "draft-000001".to_string(),
        session_id: "sess".to_string(),
        epoch: 1,
        base_rev: 2,
        player_input: "你好".to_string(),
        continues_message_id: None,
        selected_variant_id: None,
        status: DraftStatus::Draft,
        variants: vec![],
        created_at: "2026-12-20T00:00:00Z".to_string(),
        updated_at: "2026-12-20T00:00:00Z".to_string(),
    };
    save.insert_draft(&draft).expect("v3 草稿表可用");
    assert_eq!(
        save.load_draft("draft-000001")
            .unwrap()
            .unwrap()
            .player_input,
        "你好"
    );
    assert_eq!(
        store
            .content()
            .get_connection_profile("c-legacy")
            .unwrap()
            .unwrap()
            .model,
        "mock"
    );
    assert_eq!(
        store
            .content()
            .get_prompt_profile("p-legacy")
            .unwrap()
            .unwrap()
            .slots
            .main_prompt
            .as_deref(),
        Some("旧库提示词")
    );
    drop(save);
    drop(store);

    // 重开幂等：已应用 v3 的库不再重复迁移，数据仍在
    let store = Store::open(root).expect("重开 content.db");
    assert_eq!(
        store
            .content()
            .get_connection_profile("c-legacy")
            .unwrap()
            .unwrap()
            .profile_id,
        "c-legacy"
    );
    let save = store.open_save("save-legacy").expect("重开 save db");
    assert!(save.load_draft("draft-000001").unwrap().is_some());
    assert_eq!(save.load_state().unwrap().unwrap().rev, 2);
}

#[test]
fn v4_sim_state_and_system_event_dedupe_with_auto_upgrade_from_v3() {
    use crate::migration::{apply_migrations, save_migrations, schema_version};
    use crate::save::{SaveStore, save_db_path};
    use crate::sqlite_ffi::Connection;
    use world_core::json::parse_str;

    let temp = TempDir::new("sim-v4");
    let root = temp.path();
    // 先手工建一个 v3 旧存档库，再用 SaveStore 打开自动升级到 v4。
    {
        let conn = Connection::open(&save_db_path(root, "save-v4")).expect("旧 v3 存档");
        let v3: Vec<_> = save_migrations()
            .iter()
            .copied()
            .filter(|m| m.version <= 3)
            .collect();
        assert_eq!(apply_migrations(&conn, &v3).unwrap(), 3);
        assert_eq!(schema_version(&conn).unwrap(), 3);
    }
    let mut save = SaveStore::open(root, "save-v4").expect("自动升级到 v4");
    let ev1 = parse_str(
        r#"{"schema_version":1,"event_id":"sysev-v4-1","system_id":"sys-a","world_id":"w1","epoch":1,"type":"reward","title":"奖励","created_at":"2026-01-01T00:00:00Z","visibility":"player","dedupe_key":"dedupe-1"}"#,
    )
    .unwrap();
    let ev1_same_dedupe = parse_str(
        r#"{"schema_version":1,"event_id":"sysev-v4-2","system_id":"sys-a","world_id":"w1","epoch":1,"type":"reward","title":"奖励","created_at":"2026-01-01T00:00:00Z","visibility":"player","dedupe_key":"dedupe-1"}"#,
    )
    .unwrap();
    let ev_hidden = parse_str(
        r#"{"schema_version":1,"event_id":"sysev-v4-3","system_id":"sys-b","world_id":"w1","epoch":1,"type":"alert","title":"隐藏","created_at":"2026-01-01T00:00:00Z","visibility":"hidden","dedupe_key":"dedupe-2"}"#,
    )
    .unwrap();
    {
        let tx = save.begin().unwrap();
        tx.save_sim_state("w1", 7, r#"{"ticks_simulated":7}"#)
            .unwrap();
        tx.insert_system_event(&ev1, "2026-01-01T00:00:00Z")
            .unwrap();
        tx.insert_system_event(&ev_hidden, "2026-01-01T00:00:00Z")
            .unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(
        save.load_sim_state_json().unwrap().as_deref(),
        Some(r#"{"ticks_simulated":7}"#)
    );
    assert_eq!(save.system_event_count().unwrap(), 2);
    let dedupe = save.system_event_dedupe_keys().unwrap();
    assert!(dedupe.contains("dedupe-1"));
    assert!(dedupe.contains("dedupe-2"));
    let loaded = save.load_system_events().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(
        loaded
            .iter()
            .any(|e| e.get("event_id").and_then(|v| v.as_str()) == Some("sysev-v4-1"))
    );

    // 同 dedupe_key 不同 event_id → Conflict。
    let err = save
        .begin()
        .unwrap()
        .insert_system_event(&ev1_same_dedupe, "2026-01-01T00:00:00Z")
        .expect_err("dedupe 冲突");
    assert_eq!(err.kind(), "Conflict");
    // 同 event_id → Conflict。
    let err2 = save
        .begin()
        .unwrap()
        .insert_system_event(&ev1, "2026-01-01T00:00:00Z")
        .expect_err("event_id 冲突");
    assert_eq!(err2.kind(), "Conflict");
    // 事务失败回滚：不留下半写。
    {
        let tx = save.begin().unwrap();
        tx.save_sim_state("w1", 99, r#"{"ticks_simulated":99}"#)
            .unwrap();
        assert!(
            tx.insert_system_event(&ev1, "2026-01-01T00:00:00Z")
                .is_err()
        );
        // tx 未 commit，Drop 回滚。
    }
    assert_eq!(
        save.load_sim_state_json().unwrap().as_deref(),
        Some(r#"{"ticks_simulated":7}"#)
    );
    // 非法 SystemEvent 被拒（schema 必填缺失 / visibility 非法）。
    let bad = parse_str(
        r#"{"event_id":"sysev-bad","system_id":"sys-a","world_id":"w1","epoch":0,"type":"reward","title":"坏","created_at":"x","visibility":"public"}"#,
    )
    .unwrap();
    let err3 = save
        .begin()
        .unwrap()
        .insert_system_event(&bad, "2026-01-01T00:00:00Z")
        .expect_err("非法事件");
    assert_eq!(err3.kind(), "Validation");
}

#[test]
fn card_and_lore_entry_edit_in_place_then_reload() {
    let temp = TempDir::new("edit");
    let store = Store::open(temp.path()).expect("打开存储");
    let imported = store.import_card(&import_v2_json()).expect("导入 V2 卡");
    let patch = Json::object(vec![
        ("name", Json::from("石阿青·微调")),
        ("description", Json::from("新的角色描述")),
        ("personality", Json::from("冷静、嘴硬心软")),
        ("first_mes", Json::from("新的开场白")),
        ("tags", Json::Array(vec![Json::from("测试")])),
    ]);
    let updated = store
        .content()
        .update_card_fields(&imported.card_id, &patch)
        .expect("微调卡片");
    assert_eq!(
        updated
            .get("payload")
            .and_then(|p| p.get("psychology"))
            .and_then(|p| p.get("description"))
            .and_then(Json::as_str),
        Some("新的角色描述")
    );
    let summaries = store.list_cards().expect("重新列出");
    let edited = summaries
        .iter()
        .find(|card| card.card_id == imported.card_id)
        .expect("修改后的卡");
    assert_eq!(edited.name, "石阿青·微调");

    let lore_pkg = import_lorebook_from_path(&fixture_dir().join("lorebook-weilan.json"))
        .expect("导入世界书 fixture");
    let lore_out = store.import_lorebook(None, &lore_pkg).expect("导入世界书");
    let books = store.load_lorebooks(&lore_out.card_id).expect("读取世界书");
    let (lore_id, book) = books.first().expect("至少一本世界书");
    let entry = book
        .get("entries")
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .expect("至少一条世界书条目");
    let entry_id = entry.get("id").and_then(Json::as_str).expect("entry id");
    let patch = Json::object(vec![
        ("title", Json::from("雨夜书页")),
        ("keys", Json::Array(vec![Json::from("书页")])),
        ("aliases", Json::Array(vec![Json::from("旧书")])),
        ("content", Json::from("新的世界书正文")),
        ("priority", Json::from(7i64)),
        ("enabled", Json::Bool(true)),
        ("constant", Json::Bool(true)),
    ]);
    store
        .content()
        .update_lore_entry(&lore_out.card_id, lore_id, entry_id, &patch)
        .expect("微调世界书条目");
    let books = store
        .load_lorebooks(&lore_out.card_id)
        .expect("重新读取世界书");
    let (_, book) = books.first().expect("世界书仍在");
    let entry = book
        .get("entries")
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .expect("条目仍在");
    assert_eq!(
        entry.get("content").and_then(Json::as_str),
        Some("新的世界书正文")
    );
    assert_eq!(entry.get("priority").and_then(Json::as_i64), Some(7));
    assert_eq!(
        entry
            .get("conditions")
            .and_then(|c| c.get("constant"))
            .and_then(Json::as_bool),
        Some(true)
    );

    // 策略字段：递归、时效窗口、包含组、位置/深度、正则关键词与备注都可微调。
    let advanced = Json::object(vec![
        ("comment", Json::from("雨夜备注")),
        (
            "recursion",
            Json::object(vec![
                ("enabled", Json::Bool(true)),
                ("max_hops", Json::from(1i64)),
            ]),
        ),
        (
            "timed",
            Json::object(vec![
                ("sticky", Json::from(2i64)),
                ("cooldown", Json::from(3i64)),
                ("delay", Json::from(1i64)),
            ]),
        ),
        ("inclusion_group", Json::from("夜雨")),
        ("position", Json::from("after_history")),
        ("depth", Json::from(2i64)),
        ("regex_keys", Json::Bool(true)),
    ]);
    store
        .content()
        .update_lore_entry(&lore_out.card_id, lore_id, entry_id, &advanced)
        .expect("微调世界书策略字段");
    let books = store
        .load_lorebooks(&lore_out.card_id)
        .expect("重新读取世界书");
    let (_, book) = books.first().expect("世界书仍在");
    let entry = book
        .get("entries")
        .and_then(Json::as_array)
        .and_then(|entries| entries.first())
        .expect("条目仍在");
    assert_eq!(
        entry.get("comment").and_then(Json::as_str),
        Some("雨夜备注")
    );
    assert_eq!(
        entry
            .get("recursion")
            .and_then(|r| r.get("max_hops"))
            .and_then(Json::as_i64),
        Some(1)
    );
    assert_eq!(
        entry
            .get("timed")
            .and_then(|t| t.get("cooldown"))
            .and_then(Json::as_i64),
        Some(3)
    );
    assert_eq!(
        entry.get("inclusion_group").and_then(Json::as_str),
        Some("夜雨")
    );
    assert_eq!(
        entry.get("position").and_then(Json::as_str),
        Some("after_history")
    );
    assert_eq!(entry.get("depth").and_then(Json::as_i64), Some(2));
    assert_eq!(entry.get("regex_keys").and_then(Json::as_bool), Some(true));

    // 可新增与删除条目，最后一条不允许删空。
    let created = store
        .content()
        .create_lore_entry(
            &lore_out.card_id,
            lore_id,
            &Json::object(vec![
                ("id", Json::from("entry-extra")),
                ("keys", Json::Array(vec![Json::from("灯火")])),
                ("content", Json::from("新城新增条目")),
            ]),
        )
        .expect("新增世界书条目");
    assert_eq!(
        created
            .get("entry")
            .and_then(|e| e.get("id"))
            .and_then(Json::as_str),
        Some("entry-extra")
    );
    store
        .content()
        .delete_lore_entry(&lore_out.card_id, lore_id, "entry-extra")
        .expect("删除新增条目");
    let books = store
        .load_lorebooks(&lore_out.card_id)
        .expect("重新读取世界书");
    let (_, book) = books.first().expect("世界书仍在");
    assert!(
        book.get("entries")
            .and_then(Json::as_array)
            .is_some_and(|entries| entries
                .iter()
                .all(|e| e.get("id").and_then(Json::as_str) != Some("entry-extra")))
    );
}

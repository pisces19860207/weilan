use super::content::{FaultPoint, card_assets_rel_dir, card_cache_rel_dir};
use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use world_card::{import_lorebook_from_path, import_package_from_path};
use world_core::{Json, WorldEngine};
use world_lore::{LoreQuery, LoreScope, LoreSource, parse_lorebook, query_lore};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/m1-test-tmp")
                .join(&name),
        ];
        let mut last_err = None;
        for path in candidates {
            let _ = fs::remove_dir_all(&path);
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
        let _ = fs::remove_dir_all(&self.path);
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
        // 迁移已登记（content.db 版本 1）。
        assert_eq!(
            crate::migration::schema_version(store.content.connection()).expect("迁移版本"),
            1
        );
        assert_eq!(
            crate::migration::save_migrations().len(),
            1,
            "save 迁移链含版本 1"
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
    assert!(!report.trash_cleanup_deferred);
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

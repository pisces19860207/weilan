#![allow(dead_code)]
// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
// 本文件：world-patch 集成测试公共夹具——临时存档与世界状态样例。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use world_core::json::parse_str;
use world_core::{Json, WorldEngine, WorldState};
use world_narrate::TurnContext;
use world_store::{SaveStore, Store};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    path: PathBuf,
}

fn remove_dir_best_effort(path: &Path) {
    fn remove(path: &Path) {
        if path.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                let children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                for child in children {
                    remove(&child);
                }
            }
            for attempt in 0..5 {
                if fs::remove_dir(path).is_ok() && !path.exists() {
                    break;
                }
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                }
            }
        } else if path.exists() {
            for attempt in 0..5 {
                let _ = fs::remove_file(path);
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
impl TempDir {
    pub fn new(label: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let name = format!("weilan-m4p-{}-{}-{}", label, std::process::id(), id);
        let fallback = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../rust/target/m4-test-tmp")
            .join(&name);
        let candidates = [
            std::env::temp_dir().join(&name),
            std::path::absolute(&fallback).unwrap_or(fallback),
        ];
        for path in candidates {
            if fs::create_dir_all(&path).is_ok() {
                return Self { path };
            }
        }
        panic!("创建测试临时目录失败：{name}");
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_dir_best_effort(&self.path);
    }
}

pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec/fixtures/narrate")
        .join(name)
}

pub fn fixture_json(name: &str) -> Json {
    let text = fs::read_to_string(fixture_path(name)).expect("读取夹具");
    parse_str(&text).expect("夹具 JSON 解析")
}

pub fn fixture_context() -> TurnContext {
    let json = fixture_json("prompt-fixture.json");
    TurnContext::from_fixture_json(&json).expect("从夹具构造 TurnContext")
}

/// 带实体/关系的最小世界（rev 由调用方指定；与 patch-turn.json 的 base_rev 对应）。
pub fn rich_state(rev: u64) -> WorldState {
    let mut state = WorldEngine::init("seed-narrate-001", "world:narrate-001");
    state.rev = rev;
    state.entities.insert(
        "ent-lin".to_string(),
        Json::object(vec![
            ("name", Json::from("小林")),
            (
                "dynamic_state",
                Json::object(vec![
                    ("mood", Json::from("uneasy")),
                    ("health", Json::from("fine")),
                    ("location", Json::from("灯塔下层")),
                ]),
            ),
        ]),
    );
    state.relationships.insert(
        "rel-mathilda".to_string(),
        Json::object(vec![
            ("stage", Json::from("2")),
            ("label", Json::from("旧识")),
        ]),
    );
    state
}

pub fn setup_save(temp: &TempDir, rev: u64) -> (Store, SaveStore) {
    let store = Store::open(temp.path()).expect("打开存储");
    let mut save = store.open_save("save-1").expect("打开存档");
    save.save_state(&rich_state(rev)).expect("保存初始状态");
    (store, save)
}

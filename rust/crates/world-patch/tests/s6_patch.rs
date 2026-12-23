// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S6：四缺口（G3/G6/G7/G8）在 world-patch 侧的防漂移回归（白名单、边界、受保护路径）。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::records::EffectOp;
use world_core::{Json, WorldEffect, WorldState};
use world_patch::patch::{apply_ops_to_state, lint_patch};
use world_patch::registry::VariableRegistry;

fn world() -> WorldState {
    let mut entities = BTreeMap::new();
    entities.insert(
        "player".to_string(),
        Json::object(vec![
            ("entity_id", Json::from("player")),
            (
                "dynamic_state",
                Json::object(vec![(
                    "physiology",
                    Json::object(vec![("fluid_budget", Json::from(40i64))]),
                )]),
            ),
            (
                "species_profile",
                Json::object(vec![
                    ("cycle_days", Json::from(28i64)),
                    ("estrus_phase", Json::from("estrus")),
                ]),
            ),
            (
                "body_topology",
                Json::object(vec![
                    ("tip_shape", Json::from("rounded")),
                    ("curvature_dir", Json::from("straight")),
                    ("curvature_deg", Json::from(90i64)),
                ]),
            ),
            ("garments", Json::object(vec![])),
        ]),
    );
    let mut relationships = BTreeMap::new();
    relationships.insert(
        "player->npc".to_string(),
        Json::object(vec![
            ("from_id", Json::from("player")),
            ("to_id", Json::from("npc")),
            ("stage", Json::from(2i64)),
            (
                "quality",
                Json::object(vec![
                    ("trust", Json::from(20i64)),
                    ("intimacy", Json::from(10i64)),
                    ("power_gap", Json::from(50i64)),
                    ("dependence", Json::from(5i64)),
                    ("conflict", Json::from(0i64)),
                ]),
            ),
        ]),
    );
    let mut variables = BTreeMap::new();
    variables.insert("world".to_string(), Json::object(vec![]));
    WorldState {
        world_id: "world:s6-patch".to_string(),
        seed: "seed-s6".to_string(),
        rev: 1,
        tick: 5,
        clock_minutes: 120,
        variables,
        entities,
        relationships,
        events: vec![Json::object(vec![
            ("event_id", Json::from("evt-1")),
            ("ttl_minutes", Json::from(30i64)),
        ])],
        counters: BTreeMap::new(),
    }
}

fn effects(pairs: Vec<(&str, Json)>) -> Vec<WorldEffect> {
    pairs
        .into_iter()
        .map(|(path, value)| WorldEffect {
            op: EffectOp::Replace,
            path: path.to_string(),
            value,
        })
        .collect()
}

/// G3 防漂移：液体预算等生理字段、尺寸/拓扑、物种档案是静态或内核真值，world-patch 一律拒。
#[test]
fn g3_physiology_and_profile_paths_are_rejected_by_patch() {
    let registry = VariableRegistry::default_m4();
    let state = world();
    for path in [
        "/entities/player/dynamic_state/physiology/fluid_budget",
        "/entities/player/dynamic_state/physiology",
        "/entities/player/species_profile",
        "/entities/player/species_profile/estrus_phase",
    ] {
        let err = apply_ops_to_state(
            &state,
            1,
            &effects(vec![(path, Json::from(99i64))]),
            &registry,
        )
        .expect_err(&format!("{path} 必须被拒"));
        assert!(
            matches!(err.code(), "PROTECTED_PATH" | "UNKNOWN_PATH"),
            "{path} 拒绝码应稳定，实际 {}",
            err.code()
        );
    }
    // 世界顶层 events 仍受保护（TTL 只是事件内字段，不能经 patch 改）。
    for path in ["/events", "/events/0/ttl_minutes", "/event_log"] {
        let err = apply_ops_to_state(
            &state,
            1,
            &effects(vec![(path, Json::from(1i64))]),
            &registry,
        )
        .expect_err(&format!("{path} 必须受保护"));
        assert_eq!(err.code(), "PROTECTED_PATH", "{path}");
    }
    let _ = lint_patch;
}
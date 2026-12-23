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

/// G7：关系五变量进白名单（1..=100），越界/类型错/未注册/整表替换一律拒并返结构化 code；
/// 合法写入落在 relationships.<key>.quality.<field>（与 S5 turn_delta 读取口径一致）。
#[test]
fn g7_relationship_quality_five_fields_write_into_quality_and_reject_bad_values() {
    let registry = VariableRegistry::default_m4();
    let state = world();
    let after = apply_ops_to_state(
        &state,
        1,
        &effects(vec![
            ("/relationships/player->npc/trust", Json::from(60i64)),
            ("/relationships/player->npc/intimacy", Json::from(100i64)),
            ("/relationships/player->npc/power_gap", Json::from(0i64)),
            ("/relationships/player->npc/dependence", Json::from(12i64)),
            ("/relationships/player->npc/conflict", Json::from(99i64)),
        ]),
        &registry,
    )
    .expect("合法写入")
    .0;
    let rel = after.relationships.get("player->npc").expect("关系仍在");
    let quality = rel.get("quality").expect("quality 子对象");
    for (field, want) in [
        ("trust", 60i64),
        ("intimacy", 100),
        ("power_gap", 0),
        ("dependence", 12),
        ("conflict", 99),
    ] {
        assert_eq!(
            quality.get(field).and_then(Json::as_i64),
            Some(want),
            "{field}"
        );
        assert!(rel.get(field).is_none(), "{field} 不应写在关系顶层");
    }
    assert_eq!(
        rel.get("stage").and_then(Json::as_i64),
        Some(2),
        "stage 不受影响"
    );

    // 越界 / 类型错 / 未注册字段 / 整表替换 → 结构化 code。
    for (path, value, code) in [
        (
            "/relationships/player->npc/trust",
            Json::from(101i64),
            "OUT_OF_RANGE",
        ),
        (
            "/relationships/player->npc/conflict",
            Json::from(-1i64),
            "OUT_OF_RANGE",
        ),
        (
            "/relationships/player->npc/intimacy",
            Json::from("50"),
            "TYPE_MISMATCH",
        ),
        (
            "/relationships/player->npc/dependence",
            Json::Bool(true),
            "TYPE_MISMATCH",
        ),
        (
            "/relationships/player->npc/love",
            Json::from(50i64),
            "UNKNOWN_PATH",
        ),
        (
            "/relationships/player->npc/quality",
            Json::object(vec![("trust", Json::from(1i64))]),
            "UNKNOWN_PATH",
        ),
    ] {
        let err = apply_ops_to_state(&state, 1, &effects(vec![(path, value.clone())]), &registry)
            .expect_err(path);
        assert_eq!(err.code(), code, "{path} -> {err}");
    }
    let err = apply_ops_to_state(
        &state,
        1,
        &effects(vec![(
            "/relationships/player->npc",
            Json::object(vec![("trust", Json::from(1i64))]),
        )]),
        &registry,
    )
    .expect_err("整关系替换必须拒");
    assert_eq!(err.code(), "PROTECTED_PATH");
    // 逻辑上同一注册表校验：lint 也报同一 code（不存在第二套校验）。
    let bad = world_patch::patch::Patch {
        patch_id: "p-bad".to_string(),
        session_id: "s".to_string(),
        base_rev: 1,
        ops: effects(vec![(
            "/relationships/player->npc/trust",
            Json::from(101i64),
        )]),
    };
    let report = lint_patch(&bad).expect("lint 可运行");
    assert!(!report.ok);
    assert_eq!(report.issues[0].code, "OUT_OF_RANGE");
}
/// G8：`/world/scene_anchor` 进世界变量白名单（材质/光线/声学 对象或短字符串），越界/未知键/类型错拒。
#[test]
fn g8_scene_anchor_world_var_is_bounded_and_registered() {
    let registry = VariableRegistry::default_m4();
    let state = world();
    let anchor = Json::object(vec![
        ("material", Json::from("石墙")),
        ("light", Json::from("昏黄")),
        ("acoustics", Json::from("闷响")),
    ]);
    let after = apply_ops_to_state(
        &state,
        1,
        &effects(vec![("/world/scene_anchor", anchor.clone())]),
        &registry,
    )
    .expect("合法场景锚点")
    .0;
    assert_eq!(
        after
            .variables
            .get("world")
            .and_then(|w| w.get("scene_anchor")),
        Some(&anchor)
    );
    // 字符串形式也允许。
    assert!(
        apply_ops_to_state(
            &state,
            1,
            &effects(vec![("/world/scene_anchor", Json::from("潮湿石廊·烛光"))]),
            &registry,
        )
        .is_ok()
    );
    let long = "长".repeat(121);
    let cases: Vec<(&str, Json)> = vec![
        (
            "unknown_key",
            Json::object(vec![("smell", Json::from("霉味"))]),
        ),
        (
            "too_many_keys",
            Json::object(vec![
                ("material", Json::from("木")),
                ("light", Json::from("暗")),
                ("acoustics", Json::from("静")),
                ("extra", Json::from("多")),
            ]),
        ),
        (
            "bad_value_type",
            Json::object(vec![("material", Json::from(5i64))]),
        ),
        ("empty_string", Json::from("  ")),
        ("too_long_string", Json::from(long)),
        ("empty_obj", Json::object(vec![])),
    ];
    let want = [
        "UNKNOWN_PATH",
        "OUT_OF_RANGE",
        "TYPE_MISMATCH",
        "TYPE_MISMATCH",
        "OUT_OF_RANGE",
        "OUT_OF_RANGE",
    ];
    for ((name, value), code) in cases.into_iter().zip(want) {
        let err = apply_ops_to_state(
            &state,
            1,
            &effects(vec![("/world/scene_anchor", value)]),
            &registry,
        )
        .expect_err(name);
        assert_eq!(err.code(), code, "{name} -> {err}");
    }
}

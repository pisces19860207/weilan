// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4（C1）：衣物字段白名单、合法转移与受保护路径（body_topology / 生理 / 尺寸）拒绝。
#![forbid(unsafe_code)]
#![allow(clippy::type_complexity)]

use std::collections::BTreeMap;
use world_core::records::EffectOp;
use world_core::{Json, WorldEffect, WorldState};
use world_patch::error::PatchError;
use world_patch::patch::{Patch, apply_ops_to_state, preview_patch};
use world_patch::registry::{Target, VariableRegistry};

fn garment_json(
    worn_by: &str,
    slot: &str,
    position: &str,
    open_state: &str,
    covered: bool,
    strain: i64,
) -> Json {
    Json::object(vec![
        ("covered", Json::from(covered)),
        ("open_state", Json::from(open_state)),
        ("slot", Json::from(slot)),
        ("strain", Json::from(strain)),
        ("worn_by", Json::from(worn_by)),
        ("position", Json::from(position)),
    ])
}

fn world() -> WorldState {
    let mut entities = BTreeMap::new();
    entities.insert(
        "player".to_string(),
        Json::object(vec![
            ("entity_id", Json::from("player")),
            (
                "dynamic_state",
                Json::object(vec![("health", Json::from("良好"))]),
            ),
            (
                "body_topology",
                Json::object(vec![
                    ("tip_shape", Json::from("mushroom")),
                    ("curvature_dir", Json::from("left")),
                    ("curvature_deg", Json::from(20i64)),
                ]),
            ),
            (
                "garments",
                Json::object(vec![
                    (
                        "pants",
                        garment_json("player", "lower", "worn", "none", true, 1),
                    ),
                    (
                        "shorts",
                        garment_json("player", "shorts", "worn", "none", true, 1),
                    ),
                    (
                        "shirt",
                        garment_json("player", "upper", "worn", "none", true, 1),
                    ),
                ]),
            ),
        ]),
    );
    WorldState {
        world_id: "world:garment-test".to_string(),
        seed: "seed-g".to_string(),
        rev: 3,
        tick: 0,
        clock_minutes: 0,
        variables: BTreeMap::new(),
        entities,
        relationships: BTreeMap::new(),
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

fn ops(pairs: Vec<(&str, Json)>) -> Vec<WorldEffect> {
    pairs
        .into_iter()
        .map(|(path, value)| WorldEffect {
            op: EffectOp::Replace,
            path: path.to_string(),
            value,
        })
        .collect()
}

fn preview_err(ops: Vec<WorldEffect>) -> PatchError {
    let patch = Patch {
        patch_id: "p-garment".to_string(),
        session_id: "s-1".to_string(),
        base_rev: 3,
        ops,
    };
    let state = world();
    let err = preview_patch(&state, &patch).expect_err("应当拒绝");
    // apply_ops_to_state 与 preview 共用同一校验器
    assert!(apply_ops_to_state(&state, 3, &patch.ops, &VariableRegistry::default_m4()).is_err());
    err
}

#[test]
fn registry_whitelists_garment_fields_only() {
    let registry = VariableRegistry::default_m4();
    for field in world_core::GARMENT_FIELDS {
        let target = registry
            .classify(&format!("/entities/player/garments/pants/{field}"))
            .expect("已注册衣物字段");
        assert!(matches!(target.0, Target::GarmentField { .. }));
    }
    assert_eq!(
        registry
            .classify("/entities/player/garments")
            .expect_err("整表替换拒绝")
            .code(),
        "PROTECTED_PATH"
    );
    assert_eq!(
        registry
            .classify("/entities/player/garments/pants")
            .expect_err("整件替换拒绝")
            .code(),
        "PROTECTED_PATH"
    );
    assert_eq!(
        registry
            .classify("/entities/player/garments/pants/color")
            .expect_err("未注册字段拒绝")
            .code(),
        "UNKNOWN_PATH"
    );
    assert_eq!(
        registry
            .classify("/entities/player/garments/pants/position/extra")
            .expect_err("多余段拒绝")
            .code(),
        "UNKNOWN_PATH"
    );
}

#[test]
fn body_topology_size_and_physiology_stay_protected() {
    let registry = VariableRegistry::default_m4();
    for path in [
        "/entities/player/body_topology",
        "/entities/player/body_topology/curvature_dir",
        "/entities/player/body_topology/length_erect_mm",
        "/entities/player/body_topology/tip_shape",
        "/entities/player/body_topology/prepuce",
        "/entities/player/body_topology/pubic_hair",
        "/entities/player/dynamic_state/physiology",
        "/entities/player/dynamic_state/physiology.extra",
        "/entities/player/dynamic_state/size",
        "/entities/player/name",
    ] {
        let code = registry.classify(path).expect_err(path).code();
        assert!(
            code == "PROTECTED_PATH" || code == "UNKNOWN_PATH",
            "{path} -> {code}"
        );
    }
    // body_topology 的整表写也进不了 apply
    let err = preview_err(ops(vec![(
        "/entities/player/body_topology/curvature_dir",
        Json::from("right"),
    )]));
    assert_eq!(err.code(), "PROTECTED_PATH");
    // 既有动态字段不受影响
    let (next, diff) = apply_ops_to_state(
        &world(),
        3,
        &ops(vec![(
            "/entities/player/dynamic_state/health",
            Json::from("疲惫"),
        )]),
        &VariableRegistry::default_m4(),
    )
    .expect("既有动态字段可写");
    assert_eq!(diff.len(), 1);
    assert_eq!(
        next.entities["player"]
            .get("dynamic_state")
            .and_then(|d| d.get("health"))
            .and_then(Json::as_str),
        Some("疲惫")
    );
}

#[test]
fn worn_to_at_ankles_or_removed_in_one_step_is_rejected() {
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/position",
        Json::from("at_ankles"),
    )]));
    assert_eq!(err.code(), "GARMENT_ILLEGAL_TRANSITION");
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/position",
        Json::from("removed"),
    )]));
    assert!(
        err.code() == "GARMENT_ILLEGAL_TRANSITION" || err.code() == "GARMENT_INVALID_COMBINATION",
        "worn→removed 必须拒绝：{}",
        err.code()
    );
    let err = preview_err(ops(vec![
        ("/entities/player/garments/pants/covered", Json::from(false)),
        (
            "/entities/player/garments/pants/position",
            Json::from("removed"),
        ),
    ]));
    assert_eq!(err.code(), "GARMENT_ILLEGAL_TRANSITION");
}

#[test]
fn stepwise_transfer_chain_accepts_adjacent_steps() {
    let registry = VariableRegistry::default_m4();
    let mut state = world();
    let steps: Vec<(&str, Json)> = vec![
        (
            "/entities/player/garments/pants/open_state",
            Json::from("seam_open"),
        ),
        (
            "/entities/player/garments/pants/open_state",
            Json::from("none"),
        ),
        (
            "/entities/player/garments/pants/position",
            Json::from("waist_down_thigh"),
        ),
        (
            "/entities/player/garments/pants/position",
            Json::from("waist_down_knee"),
        ),
        (
            "/entities/player/garments/pants/position",
            Json::from("at_ankles"),
        ),
        ("/entities/player/garments/pants/covered", Json::from(false)),
        (
            "/entities/player/garments/pants/position",
            Json::from("removed"),
        ),
    ];
    for (path, value) in steps {
        let (next, _diff) =
            apply_ops_to_state(&state, state.rev, &ops(vec![(path, value)]), &registry)
                .unwrap_or_else(|err| panic!("{path} 应合法：{err}"));
        state = next;
    }
    let pants = state.entities["player"]
        .get("garments")
        .and_then(|g| g.get("pants"))
        .expect("pants 仍在");
    assert_eq!(
        pants.get("position").and_then(Json::as_str),
        Some("removed")
    );
    assert_eq!(pants.get("covered").and_then(Json::as_bool), Some(false));
    // 衣物仍在状态里（没有凭空消失）
    assert!(
        state.entities["player"]
            .get("garments")
            .and_then(|g| g.get("pants"))
            .is_some()
    );
}

#[test]
fn combination_constraints_and_enums() {
    // 长裤不能 leg_open
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/position",
        Json::from("leg_open"),
    )]));
    assert_eq!(err.code(), "GARMENT_INVALID_COMBINATION");
    // 短裤 leg_open 合法
    let ok = apply_ops_to_state(
        &world(),
        3,
        &ops(vec![(
            "/entities/player/garments/shorts/position",
            Json::from("leg_open"),
        )]),
        &VariableRegistry::default_m4(),
    );
    assert!(ok.is_ok());
    // hand_in_pocket 要求 covered=true 且 worn
    let err = preview_err(ops(vec![
        ("/entities/player/garments/pants/covered", Json::from(false)),
        (
            "/entities/player/garments/pants/open_state",
            Json::from("hand_in_pocket"),
        ),
    ]));
    assert_eq!(err.code(), "GARMENT_INVALID_COMBINATION");
    // 半脱时不能手在口袋
    let err = preview_err(ops(vec![
        (
            "/entities/player/garments/pants/position",
            Json::from("waist_down_thigh"),
        ),
        (
            "/entities/player/garments/pants/open_state",
            Json::from("hand_in_pocket"),
        ),
    ]));
    assert_eq!(err.code(), "GARMENT_INVALID_COMBINATION");
    // 短裤 hem_open 必须 leg_open
    let err = preview_err(ops(vec![(
        "/entities/player/garments/shorts/open_state",
        Json::from("hem_open"),
    )]));
    assert_eq!(err.code(), "GARMENT_INVALID_COMBINATION");
    // strain 档位 0..=3 整数
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/strain",
        Json::from(4i64),
    )]));
    assert_eq!(err.code(), "OUT_OF_RANGE");
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/strain",
        Json::from("high"),
    )]));
    assert_eq!(err.code(), "TYPE_MISMATCH");
    // 未注册枚举值
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/position",
        Json::from("teleported"),
    )]));
    assert_eq!(err.code(), "OUT_OF_RANGE");
    // slot 锁死
    let err = preview_err(ops(vec![(
        "/entities/player/garments/pants/slot",
        Json::from("shorts"),
    )]));
    assert_eq!(err.code(), "GARMENT_SLOT_IMMUTABLE");
    // 未知衣物、删除字段
    let err = preview_err(ops(vec![(
        "/entities/player/garments/ghost/position",
        Json::from("waist_down_thigh"),
    )]));
    assert_eq!(err.code(), "REFERENCE_NOT_FOUND");
    let remove = vec![WorldEffect {
        op: EffectOp::Remove,
        path: "/entities/player/garments/pants/strain".to_string(),
        value: Json::Null,
    }];
    assert_eq!(preview_err(remove).code(), "GARMENT_FIELD_REQUIRED");
}

#[test]
fn shirt_only_moves_worn_or_removed_and_old_save_without_garments_loads() {
    let registry = VariableRegistry::default_m4();
    let err = preview_err(ops(vec![(
        "/entities/player/garments/shirt/position",
        Json::from("waist_down_thigh"),
    )]));
    assert_eq!(err.code(), "GARMENT_INVALID_COMBINATION");
    let ok = apply_ops_to_state(
        &world(),
        3,
        &ops(vec![
            ("/entities/player/garments/shirt/covered", Json::from(false)),
            (
                "/entities/player/garments/shirt/position",
                Json::from("removed"),
            ),
        ]),
        &registry,
    );
    assert!(ok.is_ok());

    // 旧存档实体无 garments：读取回落空表，整体校验与序列化不受影响。
    let mut legacy = world();
    if let Some(Json::Object(entity)) = legacy.entities.get_mut("player") {
        entity.remove("garments");
    }
    let roundtrip = WorldState::from_json(&legacy.to_json()).expect("旧档回读");
    assert_eq!(roundtrip.canonical_json(), legacy.canonical_json());
    let empty = world_core::garments_of_entity(&roundtrip.entities["player"]);
    assert!(empty.is_empty());
    let err = apply_ops_to_state(
        &legacy,
        legacy.rev,
        &ops(vec![(
            "/entities/player/garments/pants/position",
            Json::from("waist_down_thigh"),
        )]),
        &registry,
    )
    .expect_err("旧档无衣物表");
    assert_eq!(err.code(), "REFERENCE_NOT_FOUND");
}

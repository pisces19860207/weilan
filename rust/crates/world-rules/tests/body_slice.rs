// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S3：体感读数进玩家视图 / 状态切片，且只读（world-patch 无此路径）。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, WorldState};
use world_narrate::StateSlice;
use world_rules::{PerceptionFilter, append_body_slice, body_labels, build_player_view_with_body};

fn empty_world() -> WorldState {
    WorldState {
        world_id: "world:test".to_string(),
        seed: "seed-test".to_string(),
        rev: 3,
        tick: 7,
        clock_minutes: 480,
        variables: BTreeMap::new(),
        entities: BTreeMap::new(),
        relationships: BTreeMap::new(),
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

fn readout(pain: i64, constraint: i64, tremor: bool) -> Json {
    Json::object(vec![
        ("touch", Json::from(20i64)),
        ("heat", Json::from(12i64)),
        ("arousal", Json::from(0i64)),
        ("inhibition", Json::from(20i64)),
        ("recovery", Json::from(0i64)),
        ("pain", Json::from(pain)),
        ("itch", Json::from(0i64)),
        ("constraint", Json::from(constraint)),
        ("reflex", Json::from(18i64)),
        (
            "flags",
            Json::object(vec![
                ("tremor", Json::Bool(tremor)),
                ("holding_breath", Json::Bool(false)),
                ("garment_strain", Json::Bool(constraint >= 65)),
            ]),
        ),
        ("fired", Json::from(6i64)),
    ])
}

#[test]
fn player_view_carries_body_readout_as_read_only_slice() {
    let world = empty_world();
    let body = readout(43, 10, true);
    let view = build_player_view_with_body(&world, &[], &PerceptionFilter::default(), Some(&body));

    // fields 带数值与标签
    let numbers = view.fields.get("body_readout").expect("body_readout 字段");
    assert!(numbers.contains("pain=43"), "{numbers}");
    assert!(numbers.contains("reflex=18"), "{numbers}");
    let labels = view.fields.get("body_labels").expect("body_labels 字段");
    assert!(labels.contains("疼痛中"), "{labels}");
    assert!(labels.contains("发抖"), "{labels}");
    assert!(
        view.source_fields
            .iter()
            .any(|s| s == "sim.body_readout(read_only)")
    );

    // text 里有一行 body：
    assert!(view.text.contains("body："), "{}", view.text);

    // to_state_slice 自动带上
    let slice = view.to_state_slice();
    assert!(slice.fields.contains_key("body_readout"));
    assert!(slice.text.contains("pain=43"));

    // to_json 带 body 对象，且世界真值字段未被污染
    let json = view.to_json();
    assert_eq!(
        json.get("body")
            .and_then(|b| b.get("pain"))
            .and_then(Json::as_i64),
        Some(43)
    );
    assert_eq!(json.get("rev").and_then(Json::as_u64), Some(3));
}

#[test]
fn player_view_without_body_is_unchanged() {
    let world = empty_world();
    let plain = build_player_view_with_body(&world, &[], &PerceptionFilter::default(), None);
    assert!(plain.body.is_none());
    assert!(!plain.fields.contains_key("body_readout"));
    assert!(!plain.text.contains("body："));
    let legacy = world_rules::build_player_view(&world, &[], &PerceptionFilter::default());
    assert_eq!(legacy.text, plain.text);
}

#[test]
fn append_body_slice_into_state_slice() {
    let mut slice = StateSlice::new("时间：初春 08:00");
    append_body_slice(&mut slice, &readout(50, 70, false));
    assert!(slice.text.starts_with("时间：初春 08:00"));
    assert!(slice.text.contains("疼痛强"));
    assert!(slice.text.contains("衣料绷紧"));
    assert_eq!(
        slice.fields.get("body_labels").map(String::as_str),
        Some("触觉中、抑制中、疼痛强、约束强、衣料绷紧")
    );
}

#[test]
fn body_labels_thresholds() {
    let labels = body_labels(&readout(19, 44, false));
    assert!(labels.iter().all(|l| !l.contains("疼痛")));
    let labels = body_labels(&readout(20, 45, false));
    assert!(labels.iter().any(|l| l == "疼痛中"));
    assert!(labels.iter().any(|l| l == "约束强"));
}

#[test]
fn world_patch_rejects_body_readout_paths() {
    // 读数不是世界变量：任何指向它的 patch 路径都必须被注册表拒绝（UNKNOWN/PROTECTED），
    // 也就是说 LLM 只能读到切片里的数值，无法写回。
    let registry = world_patch::registry::VariableRegistry::default_m4();
    for path in [
        "/body_readout/pain",
        "/body_readout",
        "/sim/body_readout/pain",
        "/world/body_readout",
        "/entities/player/body_readout/pain",
    ] {
        let err = registry
            .classify(path)
            .expect_err(&format!("{path} 不应被接受"));
        let code = err.code();
        assert!(
            code == "UNKNOWN_PATH" || code == "PROTECTED_PATH",
            "{path} → {code}"
        );
    }
}

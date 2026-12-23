// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S6：G7 关系五变量 / G8 场景锚点与事件 TTL / G6 物种发情设定回归。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, SpeciesProfile, WorldState};
use world_narrate::StateSlice;
use world_rules::physiology::{PhysiologyUpdateContext, update_physiology};
use world_rules::turn_delta::{TurnDelta, append_feedback_slice, event_expired, scene_line};

fn world_with_player(physiology: Json) -> WorldState {
    let entity = Json::object(vec![
        ("entity_id", Json::from("player")),
        (
            "dynamic_state",
            Json::object(vec![("physiology", physiology)]),
        ),
    ]);
    let mut entities = BTreeMap::new();
    entities.insert("player".to_string(), entity);
    WorldState {
        world_id: "world:s6-test".to_string(),
        seed: "seed-s6".to_string(),
        rev: 1,
        tick: 0,
        clock_minutes: 0,
        variables: BTreeMap::new(),
        entities,
        relationships: BTreeMap::new(),
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

fn rel(trust: i64, conflict: i64) -> Json {
    Json::object(vec![
        ("from_id", Json::from("player")),
        ("to_id", Json::from("npc")),
        ("stage", Json::from(2i64)),
        (
            "quality",
            Json::object(vec![
                ("trust", Json::from(trust)),
                ("intimacy", Json::from(10i64)),
                ("power_gap", Json::from(50i64)),
                ("dependence", Json::from(5i64)),
                ("conflict", Json::from(conflict)),
            ]),
        ),
    ])
}

/// G7 联动：关系五变量写入 state 后，S5 TurnDelta 的 relationships 变化行能自然读到（quality 子对象口径）。
#[test]
fn g7_relationship_quality_change_is_read_by_turn_delta() {
    let mut before = world_with_player(Json::object(vec![]));
    before
        .relationships
        .insert("player->npc".to_string(), rel(20, 5));
    let mut after = before.clone();
    after
        .relationships
        .insert("player->npc".to_string(), rel(60, 0));
    let delta = TurnDelta::compute(
        &before,
        &Json::object(vec![]),
        &after,
        &Json::object(vec![]),
    );
    let fields: Vec<(&str, &str, &str)> = delta
        .relationships
        .iter()
        .map(|d| (d.field.as_str(), d.before.as_str(), d.after.as_str()))
        .collect();
    assert_eq!(
        fields,
        vec![("trust", "20", "60"), ("conflict", "5", "0")],
        "五变量变化按固定顺序进入 Δ"
    );
    let line = delta.render_delta_line().expect("有变化输出 Δ 行");
    assert_eq!(
        line,
        "Δ relationships：player->npc trust 20→60, player->npc conflict 5→0"
    );
    // 当前关系行也能读到 quality 五变量。
    let line = world_rules::relationship_line(&after, "player").expect("关系行");
    assert!(line.contains("trust=60"), "{line}");
    assert!(line.contains("conflict=0"), "{line}");
}

/// G8：声学/事件 TTL —— `ttl_minutes` + `at_minutes`（或 `clock_minutes`）过期后不再进 S5 events 切片，events 原文不删。
#[test]
fn g8_expired_events_are_filtered_from_feedback_slice_but_not_deleted() {
    let expired = Json::object(vec![
        ("event_id", Json::from("evt-sound-1")),
        ("kind", Json::from("acoustic_alert")),
        ("title", Json::from("门外脚步警觉期")),
        ("visibility", Json::from("player")),
        ("at_minutes", Json::from(100i64)),
        ("ttl_minutes", Json::from(30i64)),
    ]);
    let live = Json::object(vec![
        ("event_id", Json::from("evt-sound-2")),
        ("kind", Json::from("acoustic_alert")),
        ("title", Json::from("走廊回声")),
        ("visibility", Json::from("player")),
        ("clock_minutes", Json::from(180i64)),
        ("ttl_minutes", Json::from(60i64)),
    ]);
    assert!(event_expired(&expired, 131));
    assert!(
        !event_expired(&expired, 130),
        "过期当 tick 仍有效（含边界）"
    );
    assert!(!event_expired(&live, 200));
    assert!(event_expired(&live, 241));
    let no_ttl = Json::object(vec![
        ("event_id", Json::from("evt-plain")),
        ("title", Json::from("常驻事件")),
        ("visibility", Json::from("player")),
        ("at_minutes", Json::from(0i64)),
    ]);
    assert!(
        !event_expired(&no_ttl, 999_999),
        "无 ttl 永不过期（旧事件兼容）"
    );

    let mut before = world_with_player(Json::object(vec![]));
    before.clock_minutes = 130;
    let mut after = before.clone();
    after.clock_minutes = 200;
    after.events = vec![expired.clone(), live.clone()];
    let delta = TurnDelta::compute(
        &before,
        &Json::object(vec![]),
        &after,
        &Json::object(vec![]),
    );
    assert_eq!(delta.events.len(), 1, "只保留未过期事件");
    assert_eq!(delta.events[0].key, "evt-sound-2");
    let mut slice = StateSlice::default();
    append_feedback_slice(
        &mut slice,
        &after,
        "player",
        &Json::object(vec![]),
        Some(&delta.to_json()),
    );
    let events_field = slice.fields.get("events").cloned().unwrap_or_default();
    assert!(events_field.contains("走廊回声"));
    assert!(!events_field.contains("门外脚步警觉期"));
    assert_eq!(after.events.len(), 2, "过期事件仍在世界 events 原文中");

    // 全部过期时整行不出。
    let mut all_expired = after.clone();
    all_expired.events = vec![expired];
    let delta2 = TurnDelta::compute(
        &before,
        &Json::object(vec![]),
        &all_expired,
        &Json::object(vec![]),
    );
    assert!(delta2.events.is_empty());
    assert!(delta2.render_events_line().is_none());
}

/// G8：scene 行同时读 variables.scene 与 variables.scene_anchor（world 变量）；无 scene 仍不输出，预算与排序不破。
#[test]
fn g8_scene_line_reads_scene_anchor_without_breaking_scene_gate() {
    let scene = Json::object(vec![
        (
            "target",
            Json::object(vec![("x_cm", Json::from(0i64)), ("y_cm", Json::from(0i64))]),
        ),
        (
            "observers",
            Json::Array(vec![Json::object(vec![
                ("id", Json::from("npc")),
                ("x_cm", Json::from(100i64)),
                ("y_cm", Json::from(0i64)),
            ])]),
        ),
    ]);
    let anchor = Json::object(vec![
        ("material", Json::from("石墙")),
        ("light", Json::from("昏黄")),
        ("acoustics", Json::from("闷响")),
    ]);
    let mut state = world_with_player(Json::object(vec![]));
    state.variables.insert("scene".to_string(), scene.clone());
    state.variables.insert(
        "world".to_string(),
        Json::object(vec![("scene_anchor", anchor.clone())]),
    );
    let line = scene_line(&state).expect("有 scene 输出");
    assert!(line.contains("observers=1"), "既有 scene 字段不破：{line}");
    assert!(
        line.contains("anchor=material:石墙,light:昏黄,acoustics:闷响"),
        "{line}"
    );

    // 字符串形式锚点 + 顶层兼容位置。
    let mut str_state = world_with_player(Json::object(vec![]));
    str_state
        .variables
        .insert("scene".to_string(), scene.clone());
    str_state
        .variables
        .insert("scene_anchor".to_string(), Json::from("潮湿石廊·烛光"));
    let sline = scene_line(&str_state).expect("字符串锚点");
    assert!(sline.contains("anchor=潮湿石廊·烛光"), "{sline}");

    // 只有 scene_anchor 没有 scene → 不输出（无 scene 仍不输出）。
    let mut only_anchor = world_with_player(Json::object(vec![]));
    only_anchor.variables.insert(
        "world".to_string(),
        Json::object(vec![("scene_anchor", anchor)]),
    );
    assert!(scene_line(&only_anchor).is_none());

    // 切片装配：scene 行含锚点且固定排在最前（排序不破），字符数守预算。
    let mut slice = StateSlice::default();
    let dropped = append_feedback_slice(&mut slice, &state, "player", &Json::object(vec![]), None);
    assert_eq!(dropped, 0);
    assert!(slice.text.starts_with("scene："), "{}", slice.text);
    assert!(slice.text.chars().count() <= 1200);
    assert!(
        slice
            .source_fields
            .iter()
            .any(|s| s == "variables.scene(read_only)")
    );
}

/// G6：物种/发情设定 —— 缺省中性不生效；给值生效（发情期给确定性小基线偏置，设定优先不校验现实周期）。
#[test]
fn g6_species_profile_default_neutral_and_estrus_takes_effect() {
    // 缺省：没有 species_profile → 解析 None（中性）；空对象 → 中性。
    let entity = Json::object(vec![("entity_id", Json::from("player"))]);
    assert!(SpeciesProfile::from_entity(&entity).is_none());

    let mk = |species: Option<Json>| {
        let mut fields: Vec<(&str, Json)> = vec![
            ("entity_id", Json::from("player")),
            (
                "dynamic_state",
                Json::object(vec![(
                    "physiology",
                    Json::object(vec![
                        ("arousal", Json::from(20i64)),
                        ("body_temp_c_x10", Json::from(365i64)),
                    ]),
                )]),
            ),
        ];
        if let Some(sp) = species {
            fields.push(("species_profile", sp));
        }
        let e = Json::object(fields);
        let mut entities = BTreeMap::new();
        entities.insert("player".to_string(), e);
        WorldState {
            world_id: "world:s6-species".to_string(),
            seed: "seed-s6".to_string(),
            rev: 1,
            tick: 0,
            clock_minutes: 0,
            variables: BTreeMap::new(),
            entities,
            relationships: BTreeMap::new(),
            events: Vec::new(),
            counters: BTreeMap::new(),
        }
    };
    let ctx = PhysiologyUpdateContext {
        dt_minutes: 60,
        ambient_temp_c_x10: 200,
        ..PhysiologyUpdateContext::default()
    };
    let run = |species: Option<Json>| {
        let mut w = mk(species);
        update_physiology(&mut w, &ctx, None).expect("生理更新");
        w.entities
            .get("player")
            .and_then(|e| e.get("dynamic_state"))
            .and_then(|d| d.get("physiology"))
            .and_then(|p| p.get("arousal"))
            .and_then(Json::as_i64)
            .unwrap_or(-1)
    };
    let neutral = run(None);
    let neutral_explicit = run(Some(Json::object(vec![
        ("cycle_days", Json::from(0i64)),
        ("estrus_phase", Json::from("neutral")),
    ])));
    assert_eq!(neutral_explicit, neutral, "显式中性同样不偏置");
    // 设定优先：cycle_days=3 这类非现实周期也原样接受，不做现实基线校验。
    let estrus = run(Some(Json::object(vec![
        ("cycle_days", Json::from(3i64)),
        ("estrus_phase", Json::from("estrus")),
        (
            "reflex_flags",
            Json::Array(vec![Json::from("heat_sensitive")]),
        ),
    ])));
    assert!(
        estrus > neutral,
        "发情期设定给确定性正偏置：{neutral} → {estrus}"
    );
    // 同输入可回放。
    let estrus_again = run(Some(Json::object(vec![
        ("cycle_days", Json::from(3i64)),
        ("estrus_phase", Json::from("estrus")),
    ])));
    assert_eq!(estrus, estrus_again, "同输入逐字一致");
}

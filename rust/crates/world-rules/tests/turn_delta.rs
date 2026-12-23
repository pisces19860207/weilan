// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S5：世界模型 → AI 的每轮反馈切片（设计稿 §11.71）回归。
//!
//! 覆盖：golden 确定性（Δ 行逐字一致）、无变化不出 Δ 行、旧存档无 Δ 不臆造、关系/场景行与固定排序、
//! 事件去重与条数上限、字符预算截断计数。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::garment::{GarmentPosition, GarmentSlot, GarmentState, OpenState};
use world_core::{Json, WorldState};
use world_narrate::StateSlice;
use world_rules::turn_delta::{
    SLICE_BUDGET_CHARS, TurnDelta, append_feedback_slice, relationship_line, scene_line,
};

fn garment(
    slot: GarmentSlot,
    position: GarmentPosition,
    open_state: OpenState,
    covered: bool,
    strain: u8,
) -> Json {
    GarmentState {
        worn_by: "player".to_string(),
        slot,
        position,
        open_state,
        covered,
        strain,
    }
    .to_json()
}

fn body(vals: &[(&str, i64)]) -> Json {
    Json::object(vals.iter().map(|(k, v)| (*k, Json::from(*v))).collect())
}

fn topology() -> Json {
    Json::object(vec![
        ("tip_shape", Json::from("rounded")),
        ("curvature_dir", Json::from("straight")),
        ("curvature_deg", Json::from(90i64)),
    ])
}

fn relationship(stage: i64, trust: i64, intimacy: i64) -> Json {
    Json::object(vec![
        ("from_id", Json::from("player")),
        ("to_id", Json::from("npc")),
        ("stage", Json::from(stage)),
        (
            "quality",
            Json::object(vec![
                ("trust", Json::from(trust)),
                ("intimacy", Json::from(intimacy)),
                ("power_gap", Json::from(30i64)),
                ("dependence", Json::from(10i64)),
                ("conflict", Json::from(5i64)),
            ]),
        ),
    ])
}

fn event(id: &str, dedupe: &str, title: &str, visibility: &str, kind: &str) -> Json {
    Json::object(vec![
        ("event_id", Json::from(id)),
        ("dedupe_key", Json::from(dedupe)),
        ("title", Json::from(title)),
        ("visibility", Json::from(visibility)),
        ("kind", Json::from(kind)),
    ])
}

fn base_state(shorts: Json, rel: Json, events: Vec<Json>) -> WorldState {
    let mut garments = BTreeMap::new();
    garments.insert("shorts".to_string(), shorts);
    let entity = Json::object(vec![
        ("entity_id", Json::from("player")),
        ("garments", Json::Object(garments)),
        ("body_topology", topology()),
    ]);
    let mut entities = BTreeMap::new();
    entities.insert("player".to_string(), entity);
    let mut relationships = BTreeMap::new();
    relationships.insert("player->npc".to_string(), rel);
    let mut variables = BTreeMap::new();
    variables.insert(
        "world".to_string(),
        Json::object(vec![
            ("time", Json::from("第1天 08:00")),
            ("location", Json::from("走廊")),
        ]),
    );
    WorldState {
        world_id: "world:s5-test".to_string(),
        seed: "seed-s5".to_string(),
        rev: 1,
        tick: 0,
        clock_minutes: 0,
        variables,
        entities,
        relationships,
        events,
        counters: BTreeMap::new(),
    }
}

/// 判据 1：同 before/after → TurnDelta 与 Δ 行逐字一致（golden）。
#[test]
fn golden_delta_line_is_deterministic() {
    let before_shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::Worn,
        OpenState::None,
        true,
        1,
    );
    let after_shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::WaistDownThigh,
        OpenState::None,
        true,
        2,
    );
    let before = base_state(before_shorts.clone(), relationship(2, 40, 20), vec![]);
    let mut after = base_state(
        after_shorts.clone(),
        relationship(3, 45, 20),
        vec![
            event("evt-1", "k-1", "潮汐结算", "player", "system_event"),
            // 同 dedupe_key 重复事件 → 只出现一次
            event("evt-2", "k-1", "潮汐结算重复", "player", "system_event"),
            // 隐藏事件与记账事件不入切片
            event("evt-3", "k-3", "隐藏事件", "character", "npc_event"),
            event("evt-4", "k-4", "记账", "player", "commit_turn"),
        ],
    );
    after.rev = 2;
    let before_body = body(&[("heat", 5), ("arousal", 12)]);
    let after_body = body(&[("heat", 14), ("arousal", 31)]);

    let d1 = TurnDelta::compute(&before, &before_body, &after, &after_body);
    let d2 = TurnDelta::compute(&before, &before_body, &after, &after_body);
    assert_eq!(d1, d2, "同输入重复计算必须逐字一致");

    let line = d1.render_delta_line().expect("有变化必有 Δ 行");
    assert_eq!(
        line,
        "Δ body：heat 5→14, arousal 12→31；garments：shorts position worn→waist_down_thigh, strain 1→2；relationships：player->npc stage 2→3, player->npc trust 40→45"
    );
    assert_eq!(d1.events.len(), 1, "同 dedupe_key 去重、隐藏与记账类不入");
    assert_eq!(d1.events[0].summary, "潮汐结算");
    assert_eq!(d1.render_events_line().as_deref(), Some("events：潮汐结算"));

    // to_json / from_json 往返逐字一致。
    let restored = TurnDelta::from_json(&d1.to_json());
    assert_eq!(restored, d1);
    assert_eq!(restored.render_delta_line(), d1.render_delta_line());
}

/// 判据 4：无变化不出 Δ 行；旧存档无 Δ 键（None）不报错、不臆造。
#[test]
fn no_change_emits_no_delta_line_and_old_save_is_silent() {
    let shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::Worn,
        OpenState::None,
        true,
        1,
    );
    let state = base_state(shorts, relationship(2, 40, 20), vec![]);
    let b = body(&[("heat", 5), ("arousal", 12)]);
    let delta = TurnDelta::compute(&state, &b, &state, &b);
    assert!(delta.is_empty());
    assert_eq!(delta.render_delta_line(), None);
    assert_eq!(delta.render_events_line(), None);

    // 旧存档无 last_delta 键 → from_json 空对象，不出 Δ 行。
    let empty = TurnDelta::from_json(&Json::object(vec![]));
    assert!(empty.is_empty());
    assert_eq!(empty.render_delta_line(), None);

    let mut slice = StateSlice::from_world_state(&state);
    let dropped = append_feedback_slice(&mut slice, &state, "player", &b, None);
    assert_eq!(dropped, 0);
    assert!(
        !slice.text.contains("Δ "),
        "无 Δ 时整行不出：{}",
        slice.text
    );
    assert!(!slice.fields.contains_key("turn_delta"));
    assert!(!slice.text.contains("events："));
}

fn scene() -> Json {
    Json::object(vec![
        (
            "target",
            Json::object(vec![("x_cm", Json::from(0i64)), ("y_cm", Json::from(0i64))]),
        ),
        (
            "observers",
            Json::Array(vec![
                Json::object(vec![
                    ("id", Json::from("npc")),
                    ("x_cm", Json::from(100i64)),
                    ("y_cm", Json::from(0i64)),
                ]),
                Json::object(vec![
                    ("id", Json::from("guard")),
                    ("x_cm", Json::from(200i64)),
                    ("y_cm", Json::from(0i64)),
                ]),
            ]),
        ),
        (
            "obstacles",
            Json::Array(vec![Json::object(vec![
                ("min_x_cm", Json::from(150i64)),
                ("min_y_cm", Json::from(-50i64)),
                ("max_x_cm", Json::from(160i64)),
                ("max_y_cm", Json::from(50i64)),
            ])]),
        ),
    ])
}

/// 判据 2/排序：scene → relationships → garments → body_topology → body → Δ → events 固定顺序；只读切片。
#[test]
fn slice_order_and_scene_relationship_rows_are_stable() {
    let shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::Worn,
        OpenState::None,
        true,
        1,
    );
    let before = base_state(shorts.clone(), relationship(2, 40, 20), vec![]);
    let after_shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::LegOpen,
        OpenState::HemOpen,
        true,
        2,
    );
    let mut after = base_state(after_shorts, relationship(3, 40, 20), vec![]);
    after.variables.insert("scene".to_string(), scene());
    after
        .events
        .push(event("evt-1", "k-1", "潮汐结算", "player", "system_event"));

    let scene_text = scene_line(&after).expect("有 scene 必出 scene 行");
    assert_eq!(
        scene_text, "target=(0,0) observers=2 los=1 obstacles=1 ids=npc,guard",
        "guard 被障碍挡住，只有 npc 通视"
    );
    assert_eq!(scene_line(&before), None, "无 scene 不输出");
    assert_eq!(
        relationship_line(&after, "player").as_deref(),
        Some("player->npc stage=3 trust=40 intimacy=20 power_gap=30 dependence=10 conflict=5")
    );

    let before_body = body(&[("heat", 5), ("arousal", 12)]);
    let after_body = body(&[("heat", 14), ("arousal", 31)]);
    let delta = TurnDelta::compute(&before, &before_body, &after, &after_body);

    let mut slice = StateSlice::from_world_state(&after);
    let dropped = append_feedback_slice(
        &mut slice,
        &after,
        "player",
        &after_body,
        Some(&delta.to_json()),
    );
    assert_eq!(dropped, 0);
    let lines: Vec<&str> = slice.text.lines().collect();
    let pos = |prefix: &str| {
        lines
            .iter()
            .position(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("缺少 {prefix} 行：{:?}", lines))
    };
    // 原 world_state 字段（由 BTreeMap 字典序输出）永远在最前。
    let scene_at = pos("scene：");
    assert_eq!(
        scene_at, 3,
        "原 world_state 三行之后才是 scene：{:?}",
        lines
    );
    let order = [
        pos("scene："),
        pos("relationships："),
        pos("garments："),
        pos("body_topology："),
        pos("body："),
        pos("Δ "),
        pos("events："),
    ];
    let mut sorted = order.to_vec();
    sorted.sort_unstable();
    assert_eq!(order.to_vec(), sorted, "固定排序不可变：{:?}", lines);
    // 同输入重复调用逐字一致。
    let mut slice2 = StateSlice::from_world_state(&after);
    append_feedback_slice(
        &mut slice2,
        &after,
        "player",
        &after_body,
        Some(&delta.to_json()),
    );
    assert_eq!(slice, slice2);
    assert_eq!(
        slice.fields.get("turn_delta"),
        delta.render_delta_line().as_ref()
    );
    assert!(
        slice
            .source_fields
            .iter()
            .any(|s| s.contains("sim.last_delta"))
    );
}

/// 判据 5：超预算从低到高截断并记条数，切片字符数 ≤ 预算。
#[test]
fn slice_budget_truncates_low_priority_and_counts() {
    let mut garments = BTreeMap::new();
    for i in 0..40 {
        garments.insert(
            format!("garment_with_long_id_{i:02}"),
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        );
    }
    let entity = Json::object(vec![
        ("entity_id", Json::from("player")),
        ("garments", Json::Object(garments)),
    ]);
    let mut entities = BTreeMap::new();
    entities.insert("player".to_string(), entity);
    let mut state = WorldState {
        world_id: "world:s5-budget".to_string(),
        seed: "seed-s5".to_string(),
        rev: 1,
        tick: 0,
        clock_minutes: 0,
        variables: BTreeMap::new(),
        entities,
        relationships: BTreeMap::new(),
        events: vec![],
        counters: BTreeMap::new(),
    };
    state.variables.insert("scene".to_string(), scene());
    state
        .events
        .push(event("evt-1", "k-1", "潮汐结算", "player", "system_event"));
    let delta = TurnDelta::compute(&state, &body(&[("heat", 0)]), &state, &body(&[("heat", 9)]));
    let mut slice = StateSlice::from_world_state(&state);
    let dropped = append_feedback_slice(
        &mut slice,
        &state,
        "player",
        &body(&[("heat", 9), ("arousal", 2)]),
        Some(&delta.to_json()),
    );
    assert!(dropped > 0, "超预算必须截断");
    assert!(
        slice.text.chars().count() <= SLICE_BUDGET_CHARS,
        "切片 {} 字符超过预算 {}",
        slice.text.chars().count(),
        SLICE_BUDGET_CHARS
    );
    assert_eq!(
        slice.fields.get("slice_truncated"),
        Some(&dropped.to_string()),
        "被截条数写入字段，不静默"
    );
    assert!(slice.text.contains(&format!("已截断 {dropped} 段")));
    // 低优先级先丢：scene 与 relationships 保留，events 被截。
    assert!(slice.fields.contains_key("scene"));
    assert!(!slice.fields.contains_key("events"));
}

/// 判据：事件仅保留最近 3 条（MAX_EVENTS）。
#[test]
fn events_are_capped_to_latest_three() {
    let shorts = garment(
        GarmentSlot::Shorts,
        GarmentPosition::Worn,
        OpenState::None,
        true,
        1,
    );
    let before = base_state(shorts.clone(), relationship(2, 40, 20), vec![]);
    let mut after = base_state(shorts, relationship(2, 40, 20), vec![]);
    for i in 1..=5 {
        after.events.push(event(
            &format!("evt-{i}"),
            &format!("k-{i}"),
            &format!("事件{i}"),
            "player",
            "system_event",
        ));
    }
    let delta = TurnDelta::compute(
        &before,
        &Json::object(vec![]),
        &after,
        &Json::object(vec![]),
    );
    assert_eq!(delta.events.len(), 3);
    assert_eq!(
        delta.render_events_line().as_deref(),
        Some("events：事件3；事件4；事件5")
    );
}

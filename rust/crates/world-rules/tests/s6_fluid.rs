// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S6 · G3 液体预算与蒸发回归。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, WorldState};
use world_rules::physiology::{PhysiologyUpdateContext, update_physiology};
use world_rules::science::{
    EVAPORATION_DEFAULT_HUMIDITY_PCT, PhysiologyInputs, PhysiologyState, step_physiology,
};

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

fn player_fluid(world: &WorldState) -> i64 {
    world
        .entities
        .get("player")
        .and_then(|e| e.get("dynamic_state"))
        .and_then(|d| d.get("physiology"))
        .and_then(|p| p.get("fluid_budget"))
        .and_then(Json::as_i64)
        .unwrap_or(-1)
}

/// G3：旧 JSON 缺 `fluid_budget` → 默认 0 不报错；蒸发单调衰减到 0、边界 0 不负数、同输入可回放。
#[test]
fn g3_fluid_budget_evaporates_monotonically_to_zero() {
    let old = PhysiologyState::from_json(&Json::object(vec![("fatigue", Json::from(20i64))]))
        .expect("旧生理 JSON 可读");
    assert_eq!(old.fluid_budget, 0, "缺键按中性 0 读");
    let clamped = PhysiologyState::from_json(&Json::object(vec![(
        "fluid_budget",
        Json::from(-5i64),
    )]))
    .expect("越界值夹紧");
    assert_eq!(clamped.fluid_budget, 0);
    // to_json/from_json 同步。
    let with_fluid = PhysiologyState {
        fluid_budget: 37,
        ..PhysiologyState::default()
    };
    let back = PhysiologyState::from_json(&with_fluid.to_json()).expect("往返");
    assert_eq!(back.fluid_budget, 37);

    let mut state = PhysiologyState {
        fluid_budget: 80,
        ..PhysiologyState::default()
    };
    assert_eq!(EVAPORATION_DEFAULT_HUMIDITY_PCT, 50);
    let inputs = PhysiologyInputs {
        dt_minutes: 1,
        ambient_temp_c_x10: 200,
        ..PhysiologyInputs::default()
    };
    let mut prev = state.fluid_budget;
    let first = step_physiology(&state, &inputs).state.fluid_budget;
    assert!(first < prev, "首个 tick 必须下降：{prev} -> {first}");
    state.fluid_budget = first;
    let mut steps = 0;
    while state.fluid_budget > 0 {
        state = step_physiology(&state, &inputs).state;
        assert!(
            state.fluid_budget <= prev,
            "必须单调不增：prev={prev} now={}",
            state.fluid_budget
        );
        assert!(state.fluid_budget >= 0, "不得为负");
        prev = state.fluid_budget;
        steps += 1;
        assert!(steps < 200, "应在有限 tick 内蒸发到 0（实际 {steps}）");
    }
    let after = step_physiology(&state, &inputs).state;
    assert_eq!(after.fluid_budget, 0, "到 0 后保持 0，不负数");

    let run = |seed_state: &PhysiologyState| {
        let mut cur = seed_state.clone();
        let mut seq = Vec::new();
        for _ in 0..10 {
            cur = step_physiology(&cur, &inputs).state;
            seq.push(cur.fluid_budget);
        }
        seq
    };
    let start = PhysiologyState {
        fluid_budget: 80,
        ..PhysiologyState::default()
    };
    assert_eq!(run(&start), run(&start), "同输入必须逐 tick 一致");
}

/// G3：预算注入只来自世界模型信号（PhysiologyUpdateContext.fluid_inputs），有界 0..=100；角色给值优先。
#[test]
fn g3_fluid_budget_injection_is_bounded_and_setting_wins() {
    let mut world = world_with_player(Json::object(vec![("fluid_budget", Json::from(40i64))]));
    let mut fluid_inputs = BTreeMap::new();
    fluid_inputs.insert("player".to_string(), 500);
    let ctx = PhysiologyUpdateContext {
        dt_minutes: 1,
        ambient_temp_c_x10: 200,
        fluid_inputs,
        ..PhysiologyUpdateContext::default()
    };
    let out = update_physiology(&mut world, &ctx, None).expect("注入更新");
    assert_eq!(out.updated.len(), 1);
    let v = player_fluid(&world);
    assert!(v > 0 && v <= 100, "越界注入须夹紧到 0..=100，实际 {v}");

    let mut world2 = world_with_player(Json::object(vec![("fluid_budget", Json::from(40i64))]));
    let ctx2 = PhysiologyUpdateContext {
        dt_minutes: 1,
        ambient_temp_c_x10: 200,
        ..PhysiologyUpdateContext::default()
    };
    update_physiology(&mut world2, &ctx2, None).expect("纯蒸发");
    let v2 = player_fluid(&world2);
    assert!(
        v2 < 40 && v2 > 0,
        "既有预算按比例蒸发，不重置为默认，实际 {v2}"
    );
}
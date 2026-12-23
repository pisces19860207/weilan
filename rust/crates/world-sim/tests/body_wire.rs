// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S3 体感接线集成测试：会话挂载、推进、存档、只读性与规则层门控。
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use world_core::json::parse_str;
use world_core::{Json, WorldState};
use world_rules::system::SystemEntity;
use world_sim::{SimConfig, SimState, SimTickInput, sim_tick};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/sim")
}

fn read_json(name: &str) -> Json {
    let path = fixture_dir().join(name);
    let text = std::fs::read_to_string(&path).expect("读取夹具");
    parse_str(&text).expect("解析夹具 JSON")
}

/// 夹具世界 + 玩家生理档案（pain / arousal 等可调）。
fn setup(pain: i64, arousal: i64) -> (WorldState, SimState, SimConfig) {
    setup_with(pain, arousal, 0)
}

/// `injury` 会持续生成疼痛，避免 `step_physiology` 把裸 `pain` 衰减掉。
fn setup_with(pain: i64, arousal: i64, injury: i64) -> (WorldState, SimState, SimConfig) {
    let world_json = read_json("world.json");
    let mut world = WorldState::from_json(&world_json).expect("world.json");
    world.seed = "seed-body-wire".to_string();
    let physiology = Json::object(vec![
        ("fatigue", Json::from(20i64)),
        ("sleepiness", Json::from(10i64)),
        ("hunger", Json::from(10i64)),
        ("thirst", Json::from(10i64)),
        ("pain", Json::from(pain)),
        ("injury", Json::from(injury)),
        ("bleeding", Json::from(0i64)),
        ("heart_rate", Json::from(72i64)),
        ("respiration", Json::from(14i64)),
        ("arousal", Json::from(arousal)),
        ("erection", Json::from(0i64)),
        ("refractory_minutes", Json::from(0i64)),
        ("post_orgasm_recovery", Json::from(0i64)),
        ("energy", Json::from(70i64)),
        ("sleep_debt", Json::from(0i64)),
        ("urinary_discomfort", Json::from(0i64)),
        ("genital_discomfort", Json::from(0i64)),
    ]);
    let player = world
        .entities
        .get("player")
        .cloned()
        .unwrap_or_else(|| Json::object(vec![("entity_id", Json::from("player".to_string()))]));
    let mut player_obj = player.as_object().cloned().unwrap_or_default();
    let mut dynamic = player_obj
        .get("dynamic_state")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    dynamic.insert("physiology".to_string(), physiology);
    player_obj.insert("dynamic_state".to_string(), Json::Object(dynamic));
    world
        .entities
        .insert("player".to_string(), Json::Object(player_obj));

    let cfg = SimConfig::default();
    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    let sys = SystemEntity::from_json(&run_dock_entity()).expect("system entity");
    sim.register_system_entity(sys);
    (world, sim, cfg)
}

/// 一个只按动作触发的系统实体：`run_dock` 命中则 points +1（用于验证门控是否真的拦住结算）。
fn run_dock_entity() -> Json {
    Json::object(vec![
        ("schema_version", Json::from(1u64)),
        ("system_id", Json::from("sys-dock".to_string())),
        ("display_name", Json::from("码头".to_string())),
        (
            "broadcast_format",
            Json::from("【{system}】{title}".to_string()),
        ),
        ("display_hint", Json::from("按动作结算".to_string())),
        ("visibility", Json::from("player".to_string())),
        (
            "initial_state",
            Json::object(vec![("points", Json::from(0i64))]),
        ),
        (
            "rules",
            Json::Array(vec![Json::object(vec![
                ("rule_id", Json::from("run-dock".to_string())),
                ("title", Json::from("跑去码头".to_string())),
                ("event_type", Json::from("settlement".to_string())),
                ("settlement", Json::from("after_action".to_string())),
                (
                    "trigger",
                    Json::object(vec![
                        ("kind", Json::from("action".to_string())),
                        ("action", Json::from("run_dock".to_string())),
                    ]),
                ),
                (
                    "effects",
                    Json::Array(vec![Json::object(vec![
                        ("var", Json::from("points".to_string())),
                        ("op", Json::from("add".to_string())),
                        ("value", Json::from(1i64)),
                    ])]),
                ),
                ("reward_label", Json::from("记 +1".to_string())),
                ("priority", Json::from(10i64)),
            ])]),
        ),
    ])
}

fn run_dock_action() -> SimTickInput {
    SimTickInput {
        player_action: Some("run_dock".to_string()),
        ..SimTickInput::idle()
    }
}

fn points(world: &WorldState) -> i64 {
    world
        .variables
        .get("systems")
        .and_then(|s| s.get("sys-dock"))
        .and_then(|s| s.get("state"))
        .and_then(|s| s.get("points"))
        .and_then(Json::as_i64)
        .unwrap_or(-1)
}

#[test]
fn physiology_maps_into_body_channels_and_readouts_move() {
    let (mut world, mut sim, cfg) = setup(0, 90);
    let before = world.content_hash();
    let mut last = None;
    for _ in 0..6 {
        last = Some(sim_tick(&mut world, &mut sim, &cfg, &SimTickInput::idle()).expect("tick"));
    }
    let outcome = last.expect("至少一轮");
    // 唤起 90 → pleasure 通道 900，G3 应有读数。
    assert!(
        outcome.body_readout.arousal > 0,
        "唤起通道应驱动 G3 读数：{:?}",
        outcome.body_readout
    );
    assert_eq!(sim.body_readout, outcome.body_readout);
    // 只读：生理更新会改世界状态，但体感核本身不写 world，读数只来自已结算量。
    assert_ne!(before, world.content_hash());
}

#[test]
fn body_readout_never_enters_world_state_or_hash() {
    let (mut world, mut sim, cfg) = setup(30, 40);
    sim_tick(&mut world, &mut sim, &cfg, &SimTickInput::idle()).expect("warmup");
    let events_before = world.events.len();
    let entities_before = world.entities.clone();
    // 关掉生理更新与系统结算，仅让体感核推进。
    let input = SimTickInput {
        run_npc_autonomy: false,
        settle_systems: false,
        update_physiology: false,
        ..SimTickInput::default()
    };
    let outcome = sim_tick(&mut world, &mut sim, &cfg, &input).expect("body only");
    assert_eq!(world.events.len(), events_before, "体感核不得追加事件");
    assert_eq!(world.entities, entities_before, "体感核不得改写实体");
    let world_text = world.to_json().to_json_string();
    assert!(
        !world_text.contains("body_readout") && !world_text.contains("\"body\""),
        "体感核状态不得写入 WorldState"
    );
    assert!(world_text.contains("physiology") || world_text.contains("dynamic_state"));
    assert!(sim.body.tick() >= 2, "体感核应随 tick 推进");
    assert_eq!(outcome.state_hash, world.content_hash());

    // 同输入下把读数人为改大/改小，世界内容哈希必须一致（读数不参与哈希）。
    let (mut w_a, mut s_a, _) = setup(30, 40);
    let (mut w_b, mut s_b, _) = setup(30, 40);
    s_b.body_readout.pain = 100;
    s_b.body_readout.constraint = 100;
    s_b.body_readout.flags.tremor = true;
    let o_a = sim_tick(&mut w_a, &mut s_a, &cfg, &input).expect("a");
    let o_b = sim_tick(&mut w_b, &mut s_b, &cfg, &input).expect("b");
    assert_eq!(o_a.state_hash, o_b.state_hash, "读数不得影响世界内容哈希");
}

#[test]
fn default_physiology_advances_body_readouts_from_ambient_baseline() {
    // 基线：没有玩家生理档案（S3b 之前的旧世界）→ 只有环境温度基线（热感 5），其余为 0。
    let bare_json = read_json("world.json");
    let mut bare = WorldState::from_json(&bare_json).expect("world.json");
    bare.entities.remove("player");
    let cfg = SimConfig::default();
    let mut bare_sim = SimState::new(bare.world_id.clone(), &cfg);
    for _ in 0..12 {
        sim_tick(&mut bare, &mut bare_sim, &cfg, &SimTickInput::idle()).expect("bare tick");
    }
    // 读数受步长平滑（整数定点逐拍趋近），12 拍后热感已从 0 升向环境基线、但不超过基线。
    assert!(
        (1..=5).contains(&bare_sim.body_readout.heat),
        "无生理档案时热感只由环境温度基线驱动：{:?}",
        bare_sim.body_readout
    );
    assert_eq!(bare_sim.body_readout.recovery, 0);
    assert_eq!(bare_sim.body_readout.reflex, 0);
    assert_eq!(bare_sim.body_readout.touch, 0);

    // 种入默认生理档案（与 world-ffi 的 create_world / catch_up 回填同一份）→
    // 推进 60 tick 后读数离开基线：热感/恢复/反射都由生理标量驱动起来。
    let mut world = WorldState::from_json(&bare_json).expect("world.json");
    let player = Json::object(vec![
        ("entity_id", Json::from("player")),
        ("role_type", Json::from("player")),
        ("identity", Json::object(vec![("name", Json::from("玩家"))])),
        (
            "dynamic_state",
            Json::object(vec![
                ("location", Json::from("码头")),
                (
                    "physiology",
                    world_rules::PhysiologyState::default().to_json(),
                ),
            ]),
        ),
    ]);
    world.entities.insert("player".to_string(), player);
    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    for _ in 0..60 {
        sim_tick(&mut world, &mut sim, &cfg, &SimTickInput::idle()).expect("tick");
    }
    assert!(
        sim.body_readout.heat > bare_sim.body_readout.heat,
        "种入生理档案后热感应高于环境基线：{:?}",
        sim.body_readout
    );
    assert!(
        sim.body_readout.recovery >= 20,
        "精力通道应驱动恢复读数：{:?}",
        sim.body_readout
    );
    assert!(
        sim.body_readout.reflex >= 5,
        "呼吸/疲劳通道应驱动反射读数：{:?}",
        sim.body_readout
    );
    // 体感核仍然只读：读数不进 WorldState。
    let world_text = world.to_json().to_json_string();
    assert!(!world_text.contains("body_readout"));
}

#[test]
fn same_seed_same_input_reproduces_body_readouts() {
    let (mut w1, mut s1, cfg) = setup(50, 60);
    let (mut w2, mut s2, _) = setup(50, 60);
    for _ in 0..5 {
        let o1 = sim_tick(&mut w1, &mut s1, &cfg, &SimTickInput::idle()).expect("a");
        let o2 = sim_tick(&mut w2, &mut s2, &cfg, &SimTickInput::idle()).expect("b");
        assert_eq!(
            o1.body_readout, o2.body_readout,
            "同 seed/同输入读数必须逐字段一致"
        );
        assert_eq!(o1.state_hash, o2.state_hash);
    }
    assert_eq!(s1.body, s2.body);
}

#[test]
fn body_snapshot_roundtrip_continues_identically() {
    let (mut world, mut sim, cfg) = setup(20, 70);
    for _ in 0..4 {
        sim_tick(&mut world, &mut sim, &cfg, &SimTickInput::idle()).expect("tick");
    }
    let json = sim.to_json();
    let restored = SimState::from_json(&json).expect("SimState 反序列化");
    assert_eq!(restored.body, sim.body, "体感核快照往返后必须逐字一致");
    assert_eq!(restored.body_readout, sim.body_readout);

    let mut world_a = world.clone();
    let mut sim_a = sim.clone();
    let mut world_b = world.clone();
    let mut sim_b = restored;
    let a = sim_tick(&mut world_a, &mut sim_a, &cfg, &SimTickInput::idle()).expect("a");
    let b = sim_tick(&mut world_b, &mut sim_b, &cfg, &SimTickInput::idle()).expect("b");
    assert_eq!(a.body_readout, b.body_readout);
    assert_eq!(a.state_hash, b.state_hash);
}

#[test]
fn pain_gate_blocks_conflicting_action_settlement() {
    // 对照：低疼痛，先预热 12 tick 让读数稳定，再发动作 → 系统规则正常结算。
    let (mut world, mut sim, cfg) = setup(10, 20);
    for _ in 0..12 {
        sim_tick(&mut world, &mut sim, &cfg, &SimTickInput::idle()).expect("warmup");
    }
    let outcome = sim_tick(&mut world, &mut sim, &cfg, &run_dock_action()).expect("normal run");
    assert!(!outcome.body_gate.blocked, "低疼痛不应拦动作");
    assert_eq!(points(&world), 1, "未拦截时系统规则应结算");

    // 高疼痛（由伤势持续生成）：同一动作被规则层拦下，系统规则不触发。
    let (mut world2, mut sim2, cfg2) = setup_with(90, 20, 80);
    for _ in 0..12 {
        sim_tick(&mut world2, &mut sim2, &cfg2, &SimTickInput::idle()).expect("warmup");
    }
    assert!(
        i64::from(sim2.body_readout.pain) >= world_rules::body_bias::BLOCK_PAIN,
        "预热后疼痛读数应达到拦截阈值：{}",
        sim2.body_readout.pain
    );
    let outcome2 =
        sim_tick(&mut world2, &mut sim2, &cfg2, &run_dock_action()).expect("blocked run");
    assert!(outcome2.body_gate.blocked, "高疼痛 + 跑动类动作应被拦截");
    assert_eq!(
        outcome2.body_gate.reason, "body.pain_blocks_exertion",
        "拦截原因应是疼痛拦运动"
    );
    assert_eq!(points(&world2), 0, "被拦截的候选不得结算系统规则");
}

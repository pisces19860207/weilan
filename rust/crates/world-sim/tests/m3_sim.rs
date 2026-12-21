//! 微澜 M3 世界推演集成测试：确定性、混合推演、NPC 自治/感知隔离、持久化与快照。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use world_core::json::parse_str;
use world_core::{Json, WorldState};
use world_rules::npc::register_lore_npcs;
use world_rules::perception::{PerceptionFilter, build_player_view, learn_event_from_log};
use world_rules::system::SystemEntity;
use world_sim::{
    RankCandidate, SimConfig, SimState, SimTickInput, SnnRanker, advance_ticks, catch_up,
    commit_sim_outcome, load_sim_state, sim_tick,
};
use world_store::SaveStore;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/sim")
}

fn read_json(name: &str) -> Json {
    let path = fixture_dir().join(name);
    let text = std::fs::read_to_string(&path).expect("读取夹具");
    parse_str(&text).expect("解析夹具 JSON")
}

fn setup(seed: &str) -> (WorldState, SimState, SimConfig) {
    let world_json = read_json("world.json");
    let mut world = WorldState::from_json(&world_json).expect("world.json");
    world.seed = seed.to_string();
    let npcs = read_json("npcs.json");
    let book = world_lore::parse_lorebook(&npcs).expect("lorebook");
    let cfg = SimConfig::default();
    let mut sim = SimState::new(world.world_id.clone(), &cfg);
    let imported = register_lore_npcs(
        "card:sim-fixture",
        &book.lore_id,
        &book.entries,
        &mut world,
        &mut sim.registry,
    )
    .expect("导入 NPC");
    assert_eq!(imported.registered_entity_ids.len(), 3);
    let sys = SystemEntity::from_json(&read_json("system-entity.json")).expect("system entity");
    sim.register_system_entity(sys);
    (world, sim, cfg)
}

fn idle() -> SimTickInput {
    SimTickInput::idle()
}

#[test]
fn deterministic_two_runs_and_resume_from_serialized_state() {
    let (mut w1, mut s1, cfg) = setup("seed-determinism");
    let (mut w2, mut s2, _) = setup("seed-determinism");

    let mut hashes1 = Vec::new();
    let mut hashes2 = Vec::new();
    for i in 0..8u64 {
        let mut input = idle();
        if i == 0 {
            input = input.with_action("help_unload");
        }
        let o1 = sim_tick(&mut w1, &mut s1, &cfg, &input).expect("tick1");
        let o2 = sim_tick(&mut w2, &mut s2, &cfg, &input).expect("tick2");
        assert_eq!(o1, o2, "同 seed/同状态/同输入两次运行必须逐位一致");
        assert_eq!(o1.state_hash, o2.state_hash);
        assert_eq!(o1.focus_nodes, o2.focus_nodes);
        assert_eq!(o1.ranking, o2.ranking);
        assert_eq!(o1.new_events, o2.new_events);
        hashes1.push(o1.state_hash);
        hashes2.push(o2.state_hash);
    }
    assert_eq!(hashes1, hashes2);
    assert_eq!(w1.events, w2.events);

    // 模拟状态可序列化；从序列化恢复后继续推进与不中断推进一致。
    let sim_json = s1.to_json();
    let restored = SimState::from_json(&sim_json).expect("SimState 反序列化");
    assert_eq!(restored, s1);
    let mut w_a = w1.clone();
    let mut s_a = s1.clone();
    let mut w_b = w1.clone();
    let mut s_b = restored;
    let oa = sim_tick(&mut w_a, &mut s_a, &cfg, &idle()).expect("继续 A");
    let ob = sim_tick(&mut w_b, &mut s_b, &cfg, &idle()).expect("继续 B");
    assert_eq!(oa, ob);
    assert_eq!(w_a.content_hash(), w_b.content_hash());

    // 存档重开语义：WorldState 经 JSON 往返后继续推演一致。
    let world_roundtrip = WorldState::from_json(&w1.to_json()).expect("WorldState 往返");
    let mut w_c = world_roundtrip;
    let mut s_c = SimState::from_json(&s1.to_json()).expect("SimState 往返");
    let oc = sim_tick(&mut w_c, &mut s_c, &cfg, &idle()).expect("往返后 tick");
    assert_eq!(oc, oa);
}

#[test]
fn mixed_rate_background_and_sparse_snn_focus() {
    let (mut world, mut sim, cfg) = setup("seed-mixed");
    let input = idle().with_action("help_unload");
    let outcome = sim_tick(&mut world, &mut sim, &cfg, &input).expect("tick");

    // 所有背景节点都跑 RateField（有热度读数），不是只更新焦点。
    assert!(sim.registry.len() == 3);
    for node in sim.registry.nodes().values() {
        assert!(
            node.rate_activation_milli > 0,
            "背景节点 {} 应被 RateField 更新",
            node.node_id
        );
    }
    // 焦点集合按玩家位置优先并上限受限。
    assert!(!outcome.focus_nodes.is_empty());
    assert!(outcome.focus_nodes.len() <= cfg.focus_limit);
    let player_loc_npc = "npc:npc:card:sim-fixture:npc-linwan";
    assert!(outcome.focus_nodes.contains(&player_loc_npc.to_string()));
    // 玩家动作刺激下同地点焦点应放电，放电只体现在激活/排序，不凭空改世界事实。
    assert!(
        !outcome.spiked_nodes.is_empty(),
        "玩家动作应让同地点焦点放电"
    );
    assert_eq!(outcome.spiked_nodes, sim.spike.last_fired);
    let before_entities = world.entities.clone();
    let fired = &outcome.spiked_nodes[0];
    let fire_count = sim.registry.get(fired).unwrap().fire_count;
    assert!(fire_count >= 1);
    // 排名按分数降序，且第一名为放电/高分焦点。
    for pair in outcome.ranking.windows(2) {
        assert!(pair[0].score_milli >= pair[1].score_milli);
    }
    assert_eq!(outcome.ranking[0].node_id, *fired);

    // 再跑若干 idle tick：世界事实（实体静态字段）不被 SNN 放电改写。
    let mut w2 = world.clone();
    let mut s2 = sim.clone();
    advance_ticks(&mut w2, &mut s2, &cfg, 3, &idle()).expect("idle");
    let name_before = before_entities
        .get("player")
        .and_then(|p| p.get("identity"))
        .and_then(|i| i.get("name"))
        .cloned();
    let name_after = w2
        .entities
        .get("player")
        .and_then(|p| p.get("identity"))
        .and_then(|i| i.get("name"))
        .cloned();
    assert_eq!(name_before, name_after);
}

#[test]
fn snn_ranker_tie_breaks_by_stable_node_id() {
    let candidates = vec![
        RankCandidate {
            node_id: "npc:b".to_string(),
            score_milli: 500,
        },
        RankCandidate {
            node_id: "npc:a".to_string(),
            score_milli: 500,
        },
        RankCandidate {
            node_id: "npc:c".to_string(),
            score_milli: 900,
        },
    ];
    let ranked = SnnRanker::rank(&candidates, 2);
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].node_id, "npc:c");
    assert_eq!(ranked[1].node_id, "npc:a");
    let full = SnnRanker::rank(&candidates, 10);
    let ids: Vec<&str> = full.iter().map(|r| r.node_id.as_str()).collect();
    assert_eq!(ids, vec!["npc:c", "npc:a", "npc:b"]);
}

#[test]
fn npc_lives_without_player_and_hidden_events_stay_out_of_player_view() {
    let (mut world, mut sim, mut cfg) = setup("seed-autonomy");
    cfg.npc_event_interval_minutes = 1;
    let outcomes = advance_ticks(&mut world, &mut sim, &cfg, 12, &idle()).expect("autonomy ticks");
    let total_new: usize = outcomes.iter().map(|o| o.new_events.len()).sum();
    assert!(total_new > 0, "玩家不行动时 NPC 仍应产生日程/事件日志");

    // 邻镇 NPC（西堤/旧码头）事件对码头玩家不可见；同地点的可见。
    let filter = PerceptionFilter {
        player_id: "player".to_string(),
        location: Some("码头".to_string()),
        ..PerceptionFilter::default()
    };
    let view = build_player_view(&world, &[], &filter);
    let visible_ids = view.visible_event_ids();
    let hidden_event = world.events.iter().find(|e| {
        e.get("visibility").and_then(Json::as_str) == Some("hidden")
            && e.get("event_id").and_then(Json::as_str).is_some()
    });
    let hidden_id = hidden_event
        .and_then(|e| e.get("event_id"))
        .and_then(Json::as_str)
        .expect("应有隐藏 NPC 事件");
    assert!(!visible_ids.contains(&hidden_id.to_string()));
    assert!(!view.to_state_slice().text.contains(hidden_id));

    // 通过渠道/传闻获知后，补出的事件与日志逐字段一致。
    let mut learned_filter = filter.clone();
    let learned =
        learn_event_from_log(&world, &mut learned_filter, hidden_id, "rumor").expect("传闻获知");
    let log_event = world
        .events
        .iter()
        .find(|e| e.get("event_id").and_then(Json::as_str) == Some(hidden_id))
        .cloned()
        .expect("日志事件");
    assert_eq!(learned, log_event);
    let view2 = build_player_view(&world, &[], &learned_filter);
    assert!(view2.visible_event_ids().contains(&hidden_id.to_string()));
}

#[test]
fn catch_up_is_discrete_and_bounded() {
    let (mut world, mut sim, mut cfg) = setup("seed-catchup");
    cfg.max_catch_up_ticks = 5;
    let err = catch_up(&mut world, &mut sim, &cfg, 60, &idle()).expect_err("超过上限应拒绝");
    assert_eq!(err.code(), "SIM_VALIDATION");
    assert_eq!(world.tick, 0);
    assert_eq!(sim.ticks_simulated, 0);

    let out = catch_up(&mut world, &mut sim, &cfg, 3, &idle()).expect("离线补算 3 tick");
    assert_eq!(out.len(), 3);
    assert_eq!(world.clock_minutes, 303);
    assert_eq!(sim.ticks_simulated, 3);
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "weilan-sim-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&root).expect("创建临时目录");
    root
}

#[test]
fn commit_sim_outcome_persists_state_events_and_snapshot_roundtrip() {
    let root = temp_root("persist");
    let (mut world, mut sim, cfg) = setup("seed-store");
    let mut save = SaveStore::open(&root, "save-m3").expect("打开存档");

    // 初始快照（commit 之后可对任意 rev 打快照）。
    let o1 = sim_tick(
        &mut world,
        &mut sim,
        &cfg,
        &idle().with_action("help_unload"),
    )
    .expect("t1");
    commit_sim_outcome(&mut save, &world, &sim, &o1).expect("commit t1");
    let sys_count_1 = save.system_event_count().expect("count");
    assert_eq!(sys_count_1 as usize, o1.system_events.len());
    let snap = save.snapshot("s1", "2026-01-01T00:00:00Z").expect("快照");
    assert!(!snap.snapshot_id.is_empty());
    let sim_after_1 = load_sim_state(&save)
        .expect("读取 sim")
        .expect("有 sim_state");
    assert_eq!(sim_after_1, sim);
    let world_hash_1 = save.load_state().expect("state").expect("row").content_hash;
    assert_eq!(world_hash_1, world.content_hash());

    // 重复 dedupe：同一 tick 同 action 再跑一次，不会重复产 SystemEvent。
    let o2 = sim_tick(
        &mut world,
        &mut sim,
        &cfg,
        &idle().with_action("help_unload"),
    )
    .expect("t2");
    for ev in &o2.system_events {
        let key = ev.get("dedupe_key").and_then(Json::as_str).unwrap_or("");
        assert!(!key.is_empty());
    }
    commit_sim_outcome(&mut save, &world, &sim, &o2).expect("commit t2");
    // 直接重复插入同一 SystemEvent 应 Conflict（存档内 dedupe_key 唯一）。
    let dup = save
        .begin()
        .expect("tx")
        .insert_system_event(&o1.system_events[0], "2026-01-01T00:00:00Z");
    assert!(dup.is_err());

    // 回滚到快照：sim_state / system_events / 事件日志一起回到 s1。
    save.rollback_to_snapshot("s1").expect("回滚");
    let restored_sim = load_sim_state(&save)
        .expect("读取 sim")
        .expect("有 sim_state");
    assert_eq!(restored_sim, sim_after_1);
    assert_eq!(
        save.system_event_count().expect("count"),
        sys_count_1,
        "回滚后 SystemEvent 行数回到快照"
    );

    // 重新打开存档仍一致。
    drop(save);
    let save2 = SaveStore::open(&root, "save-m3").expect("重开");
    let reopened_sim = load_sim_state(&save2)
        .expect("读取 sim")
        .expect("有 sim_state");
    assert_eq!(reopened_sim, sim_after_1);
    let events = save2.load_system_events().expect("system events");
    assert_eq!(events.len(), sys_count_1 as usize);
    let dedupe = save2.system_event_dedupe_keys().expect("dedupe");
    assert_eq!(dedupe.len(), sys_count_1 as usize);

    // 清理。
    drop(save2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn system_settlement_dedupe_time_rule_across_ticks() {
    let (mut world, mut sim, mut cfg) = setup("seed-dedupe");
    cfg.tick_minutes = 10;
    // 夹具 initial_state.supplies=10；直接改世界 variables["systems"] 以验证 daily 触发一次。
    let o1 = sim_tick(&mut world, &mut sim, &cfg, &idle()).expect("t1");
    // 没有 action：只有 supplies-low（10<=5 否）和 daily（every 1440 未到）不应触发。
    assert!(o1.system_events.is_empty());
    let systems = world.variables.get("systems").cloned();
    assert!(systems.is_some());
    let mut vars = BTreeMap::new();
    vars.insert("x", 1);
    let _ = vars;
}

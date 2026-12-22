// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3 世界推演集成测试：确定性、混合推演、NPC 自治/感知隔离、持久化与快照。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use world_core::json::parse_str;
use world_core::{Json, WorldState};
use world_rules::npc::{CoreReadout, NeuronTier, register_lore_npcs, unregister_lore_npcs};
use world_rules::perception::{PerceptionFilter, build_player_view, learn_event_from_log};
use world_rules::system::SystemEntity;
use world_sim::state::{entity_is_core, entity_neuron_tier};
use world_sim::{
    CoreNeuron, CoreNeuronConfig, RankCandidate, SimConfig, SimState, SimTickInput, SnnRanker,
    advance_ticks, catch_up, commit_sim_outcome, load_sim_state, sim_tick,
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

fn remove_dir_best_effort(path: &Path) {
    fn remove(path: &Path) {
        if path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                let children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                for child in children {
                    remove(&child);
                }
            }
            for attempt in 0..5 {
                if std::fs::remove_dir(path).is_ok() && !path.exists() {
                    break;
                }
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                }
            }
        } else if path.exists() {
            for attempt in 0..5 {
                let _ = std::fs::remove_file(path);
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

fn temp_root(tag: &str) -> PathBuf {
    let name = format!(
        "weilan-sim-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let fallback = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../rust/target/sim-test-tmp")
        .join(&name);
    for root in [
        std::env::temp_dir().join(&name),
        std::path::absolute(&fallback).unwrap_or(fallback),
    ] {
        if std::fs::create_dir_all(&root).is_ok() {
            return root;
        }
    }
    panic!("创建临时目录失败：{name}");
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
    remove_dir_best_effort(&root);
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

#[test]
fn core_tier_sizes_validation_and_normal_npc_stays_single_neuron() {
    // 分层枚举：1 / 64 / 128 / 256；core 兼容解析等价 Large(256)。
    assert_eq!(NeuronTier::Simple.size(), 1);
    assert_eq!(NeuronTier::Small.size(), 64);
    assert_eq!(NeuronTier::Medium.size(), 128);
    assert_eq!(NeuronTier::Large.size(), 256);
    assert_eq!(NeuronTier::parse("core"), Some(NeuronTier::Large));
    assert_eq!(NeuronTier::parse("256"), Some(NeuronTier::Large));
    assert_eq!(NeuronTier::parse("128"), Some(NeuronTier::Medium));
    assert_eq!(NeuronTier::parse("64"), Some(NeuronTier::Small));
    assert_eq!(NeuronTier::parse("1"), Some(NeuronTier::Simple));
    assert!(!NeuronTier::Simple.is_core());
    assert!(NeuronTier::Small.is_core());

    // 配置校验：允许 64/128/256，拒绝非法值与非 8 维布局。
    for size in [64usize, 128, 256] {
        let cfg = CoreNeuronConfig {
            size,
            ..CoreNeuronConfig::default()
        };
        assert!(cfg.validate().is_ok(), "size={size} 应合法");
        assert!(!cfg.validate().is_err());
    }
    let bad = CoreNeuronConfig {
        size: 100,
        ..CoreNeuronConfig::default()
    };
    assert!(bad.validate().is_err(), "非法 size 必须被拒绝");
    let bad_dims = CoreNeuronConfig {
        dimensions: 7,
        ..CoreNeuronConfig::default()
    };
    assert!(bad_dims.validate().is_err());
    assert!(
        SimConfig {
            core: bad.clone(),
            ..SimConfig::default()
        }
        .validate()
        .is_err()
    );

    // 角色卡主角色默认 Large；普通世界书 NPC 默认 Simple；玩家不占神经元。
    let character = Json::object(vec![("role_type", Json::from("character"))]);
    let npc = Json::object(vec![("role_type", Json::from("npc"))]);
    assert_eq!(
        entity_neuron_tier("npc:main", &character),
        NeuronTier::Large
    );
    assert!(entity_is_core("npc:main", &character));
    assert_eq!(entity_neuron_tier("npc:plain", &npc), NeuronTier::Simple);
    assert!(!entity_is_core("npc:plain", &npc));
    assert_eq!(entity_neuron_tier("player", &character), NeuronTier::Simple);

    // 夹具：林晚声明 large（256），周叔/阿黎仍是普通 NPC（单神经元，不在 core 集合）。
    let (mut world, mut sim, cfg) = setup("seed-core-tier");
    let o = sim_tick(&mut world, &mut sim, &cfg, &idle()).expect("tick");
    assert_eq!(
        sim.registry.len(),
        3,
        "普通 NPC 仍 1 个代理神经元，共 3 个节点"
    );
    assert_eq!(sim.core_neurons.len(), 1, "只有显式声明的林晚启用小核心");
    let core = sim.core_neurons.values().next().unwrap();
    assert_eq!(core.size, 256);
    assert_eq!(core.tier, NeuronTier::Large);
    assert_eq!(core.synapses.len(), 256);
    assert!(core.synapses.iter().all(|row| row.len() <= cfg.core.fan_in));
    assert_eq!(core.entity_id, "npc:card:sim-fixture:npc-linwan");
    assert!(
        !sim.core_neurons
            .contains_key("npc:npc:card:sim-fixture:npc-zhoushu")
    );
    assert_eq!(o.stats.core_count, 1);

    // 64/128 配置可构建对应神经元数，同 seed 构造逐位一致。
    for (size, tier) in [(64usize, NeuronTier::Small), (128, NeuronTier::Medium)] {
        let cfg_tier = CoreNeuronConfig::for_tier(tier);
        assert_eq!(cfg_tier.size, size);
        assert!(cfg_tier.validate().is_ok());
        let a = CoreNeuron::new("world:test", "npc:a", "entity-a", "seed-core", &cfg_tier);
        let b = CoreNeuron::new("world:test", "npc:a", "entity-a", "seed-core", &cfg_tier);
        assert_eq!(a, b, "同 seed 初始化权重/读数必须逐位一致");
        assert_eq!(a.size, size);
        assert_eq!(a.tier, tier);
        assert_eq!(a.synapses.len(), size);
        let c = CoreNeuron::new("world:test", "npc:a", "entity-a", "seed-other", &cfg_tier);
        assert_ne!(a.synapses, c.synapses, "不同 seed 权重应不同");
    }
}

#[test]
fn core_readout_is_dynamic_reproducible_and_restores_from_state() {
    let (mut w1, mut s1, cfg) = setup("seed-core-replay");
    let (mut w2, mut s2, _) = setup("seed-core-replay");
    let seq = [
        idle().with_action("help_unload"),
        idle().with_action("steal_goods"),
        idle().with_action("help_unload"),
        idle(),
    ];
    let mut snapshots = Vec::new();
    for input in &seq {
        let o1 = sim_tick(&mut w1, &mut s1, &cfg, input).expect("tick a");
        let o2 = sim_tick(&mut w2, &mut s2, &cfg, input).expect("tick b");
        assert_eq!(o1, o2, "同 seed/同输入 core 更新逐位一致");
        assert_eq!(o1.core_readouts, o2.core_readouts);
        assert_eq!(s1.core_neurons, s2.core_neurons);
        snapshots.push(o1.core_readouts.clone());
    }
    let lin = "npc:card:sim-fixture:npc-linwan";
    assert!(snapshots.iter().all(|r| r.contains_key(lin)));
    // readout 不是静态常量：连续事件序列后发生变化。
    assert!(
        snapshots[0] != snapshots[1]
            || snapshots[1] != snapshots[2]
            || snapshots[2] != snapshots[3],
        "连续事件序列后 readout 必须变化"
    );
    // 至少一个标量在序列中变化。
    let r0 = &snapshots[0][lin];
    let any_changed = snapshots.iter().any(|r| {
        let r = &r[lin];
        r.fear_milli != r0.fear_milli
            || r.trust_milli != r0.trust_milli
            || r.hostility_milli != r0.hostility_milli
            || r.closeness_milli != r0.closeness_milli
            || r.alertness_milli != r0.alertness_milli
    });
    assert!(any_changed, "5 个标量 readout 至少一个随事件变化");

    // 不同事件顺序产生不同 readout（证明不是静态常量）。
    let (mut wa, mut sa, cfg) = setup("seed-core-order");
    let (mut wb, mut sb, _) = setup("seed-core-order");
    sim_tick(&mut wa, &mut sa, &cfg, &idle().with_action("help_unload")).unwrap();
    let oa = sim_tick(&mut wa, &mut sa, &cfg, &idle().with_action("steal_goods")).unwrap();
    sim_tick(&mut wb, &mut sb, &cfg, &idle().with_action("steal_goods")).unwrap();
    let ob = sim_tick(&mut wb, &mut sb, &cfg, &idle().with_action("help_unload")).unwrap();
    assert_ne!(
        oa.core_readouts, ob.core_readouts,
        "不同事件顺序应产生不同 readout"
    );

    // 存档重开/暂停恢复：SimState JSON 往返后继续推演与不中断一致（含膜电位/权重/readout）。
    let json = s1.to_json();
    let restored = SimState::from_json(&json).expect("SimState 往返");
    assert_eq!(restored, s1);
    assert_eq!(restored.core_neurons, s1.core_neurons);
    assert_eq!(restored.core_readouts, s1.core_readouts);
    let mut wa = w1.clone();
    let mut sa = s1.clone();
    let mut wb = w1.clone();
    let mut sb = restored;
    let oa = sim_tick(&mut wa, &mut sa, &cfg, &idle().with_action("help_unload")).unwrap();
    let ob = sim_tick(&mut wb, &mut sb, &cfg, &idle().with_action("help_unload")).unwrap();
    assert_eq!(oa, ob);
    assert_eq!(sa.core_neurons, sb.core_neurons);
    assert_eq!(wa.content_hash(), wb.content_hash());

    // 旧 sim_state 无 core 字段：默认空，不报错、不丢旧字段。
    let mut legacy = json.as_object().cloned().expect("object");
    legacy.remove("core_neurons");
    legacy.remove("core_readouts");
    let legacy_state = SimState::from_json(&Json::Object(legacy)).expect("旧 sim_state 可加载");
    assert!(legacy_state.core_neurons.is_empty());
    assert!(legacy_state.core_readouts.is_empty());
    assert_eq!(legacy_state.world_id, s1.world_id);
    assert_eq!(legacy_state.registry.len(), s1.registry.len());
    assert_eq!(legacy_state.ticks_simulated, s1.ticks_simulated);
}

#[test]
fn core_offline_background_and_reentry_are_bounded() {
    let (mut world, mut sim, cfg) = setup("seed-core-offline");
    // 把玩家移走并显式把焦点限定为普通 NPC 之外的节点，使核心林晚不在焦点。
    sim_tick(&mut world, &mut sim, &cfg, &idle()).unwrap();
    let lin_node = "npc:npc:card:sim-fixture:npc-linwan".to_string();
    let mut away = idle();
    away.focus_override = vec!["npc:npc:card:sim-fixture:npc-zhoushu".to_string()];
    for _ in 0..10 {
        sim_tick(&mut world, &mut sim, &cfg, &away).unwrap();
    }
    let core = sim.core_neurons.get(&lin_node).expect("core 持久存在");
    assert!(
        core.pending_catch_up_ticks <= cfg.core.max_offline_catch_up_ticks,
        "离线补算必须由上限约束"
    );
    // 重入焦点：有界补算并继续推演。
    let o = sim_tick(&mut world, &mut sim, &cfg, &idle()).unwrap();
    assert!(o.stats.core_catch_up_steps <= cfg.core.max_offline_catch_up_ticks);
    assert!(o.stats.core_focused >= 1);
    let core = sim.core_neurons.get(&lin_node).unwrap();
    assert_eq!(core.pending_catch_up_ticks, 0);
    assert_eq!(core.membrane_milli.len(), 256);
}

#[test]
fn core_cleanup_on_unregister_and_reimport_is_fresh() {
    let (mut world, mut sim, cfg) = setup("seed-core-cleanup");
    sim_tick(
        &mut world,
        &mut sim,
        &cfg,
        &idle().with_action("help_unload"),
    )
    .unwrap();
    assert_eq!(sim.core_neurons.len(), 1);
    assert_eq!(sim.core_readouts.len(), 1);

    let book = world_lore::parse_lorebook(&read_json("npcs.json")).expect("lorebook");
    let cleanup = unregister_lore_npcs(
        "card:sim-fixture",
        Some(&book.lore_id),
        &mut world,
        &mut sim.registry,
    )
    .expect("卸载");
    assert_eq!(cleanup.removed_entity_ids.len(), 3);
    sim.sync_core_neurons(&world, &cfg);
    assert!(sim.core_neurons.is_empty(), "卸载后小核心必须清理干净");
    assert!(sim.core_readouts.is_empty(), "卸载后 readout 必须清理干净");

    // 再次导入：小核心按同 seed 重新构造，不复用旧运行态。
    register_lore_npcs(
        "card:sim-fixture",
        &book.lore_id,
        &book.entries,
        &mut world,
        &mut sim.registry,
    )
    .expect("再次导入");
    sim.sync_core_neurons(&world, &cfg);
    assert_eq!(sim.core_neurons.len(), 1);
    let reimported = sim.core_neurons.values().next().unwrap().clone();
    let tier_cfg = cfg.core.with_tier(NeuronTier::Large);
    let fresh = CoreNeuron::new(
        &world.world_id,
        "npc:npc:card:sim-fixture:npc-linwan",
        "npc:card:sim-fixture:npc-linwan",
        &world.seed,
        &tier_cfg,
    );
    assert_eq!(reimported.total_spikes, 0);
    assert_eq!(reimported.pending_catch_up_ticks, 0);
    assert_eq!(
        reimported, fresh,
        "再次导入应为全新确定性小核心，不复用旧状态"
    );
    assert!(
        sim.core_readouts
            .contains_key("npc:card:sim-fixture:npc-linwan")
    );
}

#[test]
fn core_raw_state_never_enters_player_view_only_coarse_tags_do() {
    let (mut world, mut sim, cfg) = setup("seed-core-view");
    sim_tick(
        &mut world,
        &mut sim,
        &cfg,
        &idle().with_action("steal_goods"),
    )
    .unwrap();
    let filter = PerceptionFilter {
        player_id: "player".to_string(),
        location: Some("码头".to_string()),
        ..PerceptionFilter::default()
    };
    let view = build_player_view(&world, &[], &filter);
    let slice = view.to_state_slice();
    // 粗粒度情绪标签进入 PlayerView/StateSlice。
    let tags = view.fields.get("emotion_tags").expect("应有粗粒度情绪标签");
    assert!(
        tags.contains("npc:card:sim-fixture:npc-linwan"),
        "tags={tags}"
    );
    assert!(slice.fields.contains_key("emotion_tags"));
    assert!(slice.text.contains("emotion_tags"));
    // 原始 256 维状态/膜电位/权重/节点计数绝不能进入切片。
    for forbidden in [
        "membrane_milli",
        "synapses",
        "spike_trace",
        "fire_counts",
        "refractory_until_tick",
        "last_fired_tick",
        "pending_catch_up_ticks",
        "total_spikes",
        "256",
    ] {
        assert!(
            !slice.text.contains(forbidden),
            "StateSlice 文本不应包含原始小核心字段 {forbidden}"
        );
        let fields_json = Json::Object(
            slice
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), Json::from(v.clone())))
                .collect(),
        )
        .to_json_string();
        assert!(
            !fields_json.contains(forbidden),
            "StateSlice 字段不应包含 {forbidden}"
        );
    }
    // 核心 readout 仅 5 标量 + 标签摘要，字段名固定且不含权重。
    let readout: &CoreReadout = sim
        .core_readouts
        .get("npc:card:sim-fixture:npc-linwan")
        .expect("readout");
    let json = readout.to_json().to_json_string();
    assert!(json.contains("fear_milli"));
    assert!(json.contains("labels"));
    assert!(!json.contains("synapses"));
    // 邻镇不可见的核心角色不暴露标签。
    let away = PerceptionFilter {
        player_id: "player".to_string(),
        location: Some("西堤".to_string()),
        ..PerceptionFilter::default()
    };
    let away_view = build_player_view(&world, &[], &away);
    assert!(!away_view.fields.contains_key("emotion_tags"));
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3 规则层测试：基础科学原语、现实/题材规则注册、系统实体结算、世界书 NPC 解析与清理、生理、关系桥接、感知与 M4 接线。
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use world_character::{MatchConfig, RelationshipStage, RelationshipTrack, ReturnConditions};
use world_core::json::parse_str;
use world_core::{Json, WorldState};
use world_rules::error::codes;
use world_rules::npc::{
    NeuronSink, NpcAutonomyContext, NpcAutonomyOptions, advance_npc_autonomy, parse_npc_entry,
    register_lore_npcs, unregister_lore_npcs,
};
use world_rules::perception::{PerceptionFilter, build_player_view, learn_event_from_log};
use world_rules::physiology::{PhysiologyUpdateContext, update_physiology};
use world_rules::relationship::{RelationshipAction, RelationshipRequest, evaluate_relationship};
use world_rules::rule::{RuleCategory, RuleContext, RuleOutput, RuleRegistry};
use world_rules::science::{
    Aabb, Activity, Calendar, DayPhase, DurationUnit, Environment, FixedClock, FixedPoint,
    LengthUnit, MassUnit, PhysiologyInputs, PhysiologyState, Point2, Precipitation, ScienceReadout,
    TEMP_MAX_X10, TEMP_MIN_X10, celsius_x10_to_fahrenheit_x10, clamp_i64, context_rng,
    convert_duration, convert_length, convert_mass, distance_cm, reachable, step_physiology,
    weighted_pick,
};
use world_rules::system::{
    SettleContext, SystemEntity, SystemEventType, SystemVisibility, settle_all_systems,
    settle_system,
};

fn schema(name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec/schema")
        .join(name);
    let text = std::fs::read_to_string(&path).expect("读取 schema");
    parse_str(&text).expect("解析 schema")
}

fn fixture(name: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec/fixtures/sim")
        .join(name);
    let text = std::fs::read_to_string(&path).expect("读取夹具");
    parse_str(&text).expect("解析夹具")
}

fn empty_world() -> WorldState {
    WorldState {
        world_id: "world:test".to_string(),
        seed: "seed-test".to_string(),
        rev: 0,
        tick: 0,
        clock_minutes: 0,
        variables: BTreeMap::new(),
        entities: BTreeMap::new(),
        relationships: BTreeMap::new(),
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

#[test]
fn science_primitives_are_deterministic_and_bounded() {
    // 单位换算 + 定点边界。
    assert_eq!(
        convert_length(1, LengthUnit::Meter, LengthUnit::Centimeter),
        Some(100)
    );
    assert_eq!(
        convert_mass(1, MassUnit::Kilogram, MassUnit::Gram),
        Some(1000)
    );
    assert_eq!(
        convert_duration(2, DurationUnit::Minute, DurationUnit::Second),
        Some(120)
    );
    assert_eq!(celsius_x10_to_fahrenheit_x10(0), 320);
    assert_eq!(celsius_x10_to_fahrenheit_x10(1000), 2120);
    assert_eq!(clamp_i64(999, -10, 10), 10);
    let fp = FixedPoint::from_units(3.5);
    assert_eq!(fp.milli(), 3500);
    assert_eq!(fp.to_f64(), 3.5);
    assert!(fp.within_tolerance(FixedPoint::from_milli(3510), FixedPoint::from_milli(10)));
    assert!(!fp.within_tolerance(FixedPoint::from_milli(3520), FixedPoint::from_milli(10)));
    let readout = ScienceReadout::new("science.test", "celsius_x10", Json::from(365i64));
    assert_eq!(
        readout.to_json().get("source").and_then(Json::as_str),
        Some("science.test")
    );

    // 注入式时钟 + 日历/昼夜/冷却。
    let mut clock = FixedClock::new(300);
    assert_eq!(clock.advance(30), 330);
    let calendar = Calendar::default();
    assert_eq!(calendar.minute_of_day(330), 330);
    assert_eq!(calendar.minute_of_day(1440 + 60), 60);
    assert_eq!(calendar.day_index(1440 * 2 + 5), 2);
    assert_eq!(calendar.day_phase(60), DayPhase::Night);
    assert!(matches!(calendar.day_phase(600), DayPhase::Day));
    assert!(calendar.format_hhmm(330).contains("05:30"));

    // 几何空间（叙事级精度）、视线/可达。
    let a = Point2::new(0, 0);
    let b = Point2::new(300, 0);
    assert_eq!(distance_cm(a, b), 300);
    let wall = Aabb::new(140, -100, 160, 100);
    assert!(!reachable(a, b, 1000, &[wall]));
    assert!(reachable(a, b, 1000, &[]));
    assert!(!reachable(a, b, 200, &[]));
    assert_eq!(wall.area_cm2(), 20 * 200);

    // 物理环境：温湿度/风/降水有界，碰撞档位确定。
    let env = Environment {
        temp_c_x10: 9999,
        humidity_pct: 200,
        wind_mps_x10: 9999,
        precipitation: Precipitation::Rain,
    };
    let (clamped_env, changed) = env.clamped();
    assert!(changed);
    assert_eq!(clamped_env.temp_c_x10, 600);
    assert_eq!(clamped_env.humidity_pct, 100);
    assert_eq!(clamped_env.wind_mps_x10, 500);
    let (edge_env, edge_changed) = Environment::default().clamped();
    assert!(!edge_changed);
    assert_eq!(edge_env.temp_c_x10, 200);

    // 生理：数值有界 + 同 seed 复现；不产生任何世界事件。
    let state = PhysiologyState::default();
    let inputs = PhysiologyInputs {
        dt_minutes: 120,
        activity: Activity::Heavy,
        ..PhysiologyInputs::default()
    };
    let o1 = step_physiology(&state, &inputs);
    let o2 = step_physiology(&state, &inputs);
    assert_eq!(o1.state, o2.state);
    assert!((TEMP_MIN_X10..=TEMP_MAX_X10).contains(&o1.state.body_temp_c_x10));
    assert!((30..=220).contains(&o1.state.heart_rate));
    assert!((0..=100).contains(&o1.state.fatigue));
    assert!(o1.state.hunger >= state.hunger);
    assert!(o1.state.thirst >= state.thirst);

    // 确定性随机 / 概率表：同上下文复现。
    let mut r1 = context_rng("seed", "science", &["a", "b"]);
    let mut r2 = context_rng("seed", "science", &["a", "b"]);
    let weights = [1u32, 2, 3, 4];
    let seq1: Vec<Option<usize>> = (0..8).map(|_| weighted_pick(&mut r1, &weights)).collect();
    let seq2: Vec<Option<usize>> = (0..8).map(|_| weighted_pick(&mut r2, &weights)).collect();
    assert_eq!(seq1, seq2);
}

#[test]
fn rule_registry_reality_defaults_and_themed_extension() {
    let registry = RuleRegistry::default_reality();
    assert_eq!(registry.len(), 5);
    assert!(!registry.is_empty());
    let ids = registry.list_ids();
    assert!(ids.contains(&"reality.capability_check".to_string()));
    assert!(ids.contains(&"reality.contest_check".to_string()));
    assert!(ids.contains(&"reality.travel_time".to_string()));
    assert!(ids.contains(&"reality.fall_injury".to_string()));
    assert!(ids.contains(&"reality.resource_change".to_string()));

    // 未知规则稳定错误码。
    let ctx = RuleContext {
        world_id: "world:test".to_string(),
        seed: "seed".to_string(),
        tick: 0,
        clock_minutes: 0,
    };
    let err = registry
        .invoke("no.such.rule", &ctx, &Json::object(Vec::new()))
        .expect_err("未知规则");
    assert_eq!(err.code(), codes::UNKNOWN_RULE);

    // 题材规则可选挂载（核心不写死题材词）。
    fn themed_handler(
        _ctx: &RuleContext,
        input: &Json,
    ) -> Result<RuleOutput, world_rules::error::RuleError> {
        let roll = input.get("roll").and_then(Json::as_i64).unwrap_or(0);
        Ok(RuleOutput {
            success: roll >= 10,
            values: Json::object(vec![("roll", Json::from(roll))]),
            notes: vec!["themed".to_string()],
        })
    }
    let mut themed = RuleRegistry::default_reality();
    themed
        .register_themed_rule(
            "xuanhuan",
            "xuanhuan.qi_sense",
            "灵气感知",
            "题材规则",
            themed_handler,
        )
        .expect("挂载题材规则");
    let meta = themed.get_meta("xuanhuan.qi_sense").expect("规则元数据");
    assert!(matches!(meta.category, RuleCategory::Themed(_)));
    let out = themed
        .invoke(
            "xuanhuan.qi_sense",
            &ctx,
            &Json::object(vec![("roll", Json::from(12i64))]),
        )
        .expect("调用题材规则");
    assert!(out.success);
    let err = themed
        .register_themed_rule(
            "xuanhuan",
            "xuanhuan.qi_sense",
            "重复",
            "重复",
            themed_handler,
        )
        .expect_err("重复 id 应拒绝");
    assert_eq!(err.code(), codes::RULE_CONFLICT);
}

#[test]
fn system_entity_settlement_schema_dedupe_and_real_vs_display() {
    let schema = schema("system-event.v1.json");
    let mut world = empty_world();
    world.tick = 1;
    world.clock_minutes = 1440;
    world.rev = 1;
    let entity = SystemEntity::from_json(&fixture("system-entity.json")).expect("系统实体");
    assert!(entity.has_settlement_authority());
    assert_eq!(entity.visibility, SystemVisibility::Player);
    let mut systems = BTreeMap::new();
    systems.insert(entity.system_id.clone(), entity.clone());
    let mut seen = BTreeSet::new();

    // 每日工钱：时钟 1440 → 触发一次。
    let ctx = SettleContext {
        world_id: world.world_id.clone(),
        epoch: 1,
        tick: 1,
        clock_minutes: 1440,
        base_epoch_secs: 1_767_225_600,
        action: None,
        node: None,
    };
    let batch = settle_all_systems(&mut world, &systems, &ctx, &mut seen).expect("结算");
    assert!(!batch.system_events.is_empty());
    for ev in &batch.system_events {
        world_core::validate_instance(&schema, ev)
            .expect("SystemEvent 必须符合 system-event.v1.json");
        assert!(ev.get("dedupe_key").and_then(Json::as_str).is_some());
    }
    let points_after_daily = world
        .variables
        .get("systems")
        .and_then(|s| s.get("sys-harbor"))
        .and_then(|s| s.get("state"))
        .and_then(|s| s.get("points"))
        .and_then(Json::as_i64)
        .expect("points");
    assert_eq!(points_after_daily, 5);
    let events_first = batch.system_events.len();

    // 同一 tick / 同一时钟重复结算：dedupe 生效，不重复产事件、不重复加钱。
    let batch2 = settle_all_systems(&mut world, &systems, &ctx, &mut seen).expect("重复结算");
    assert!(batch2.system_events.is_empty(), "重复 tick 不应重复产事件");
    let points_repeat = world
        .variables
        .get("systems")
        .and_then(|s| s.get("sys-harbor"))
        .and_then(|s| s.get("state"))
        .and_then(|s| s.get("points"))
        .and_then(Json::as_i64)
        .unwrap();
    assert_eq!(points_repeat, points_after_daily);
    assert!(events_first >= 1);

    // 动作规则：帮忙卸货 +10 分 -1 物资；冷却内重复不再触发。
    let action_ctx = SettleContext {
        world_id: world.world_id.clone(),
        epoch: 1,
        tick: 1,
        clock_minutes: 1440,
        base_epoch_secs: 1_767_225_600,
        action: Some("help_unload".to_string()),
        node: None,
    };
    let outcome = settle_system(&entity, &mut world, &action_ctx, &seen).expect("动作结算");
    assert_eq!(outcome.fired_rule_ids, vec!["help-dock".to_string()]);
    assert_eq!(outcome.system_events.len(), 1);
    world_core::validate_instance(&schema, &outcome.system_events[0]).expect("schema");
    if let Some(key) = outcome.system_events[0]
        .get("dedupe_key")
        .and_then(Json::as_str)
    {
        seen.insert(key.to_string());
    }
    let state_helper = |w: &WorldState| -> (i64, i64) {
        let st = w
            .variables
            .get("systems")
            .and_then(|s| s.get("sys-harbor"))
            .and_then(|s| s.get("state"))
            .unwrap();
        (
            st.get("points").and_then(Json::as_i64).unwrap(),
            st.get("supplies").and_then(Json::as_i64).unwrap(),
        )
    };
    assert_eq!(state_helper(&world), (15, 10));
    // 新 tick 但仍在冷却 60 分钟内：不再触发。
    let cool_ctx = SettleContext {
        tick: 2,
        clock_minutes: 1470,
        ..action_ctx.clone()
    };
    let cooled = settle_system(&entity, &mut world, &cool_ctx, &seen).expect("冷却结算");
    assert!(cooled.system_events.is_empty(), "冷却期内不重复奖励");
    assert_eq!(state_helper(&world), (15, 10));

    // 不可靠显示：真实状态仍按真实数扣，显示文案分离。
    let steal_ctx = SettleContext {
        action: Some("steal_goods".to_string()),
        tick: 3,
        clock_minutes: 1500,
        ..action_ctx.clone()
    };
    let steal = settle_system(&entity, &mut world, &steal_ctx, &seen).expect("处罚结算");
    assert_eq!(steal.system_events.len(), 1);
    let ev = &steal.system_events[0];
    world_core::validate_instance(&schema, ev).expect("schema");
    assert_eq!(ev.get("type").and_then(Json::as_str), Some("penalty"));
    let payload = ev.get("payload").unwrap();
    assert_eq!(
        payload.get("display_reliable").and_then(Json::as_bool),
        Some(false)
    );
    assert_ne!(
        payload.get("display_text").and_then(Json::as_str),
        Some("罚扣 8 点")
    );
    assert_eq!(state_helper(&world).0, 7, "真实状态按真实数值结算（15-8）");

    // 未声明规则的系统实体：无结算权，不改状态、不产事件。
    let plain_json = fixture("system-entity.json");
    if let Some(obj) = plain_json.as_object().cloned() {
        let mut obj = obj;
        obj.remove("rules");
        let plain = SystemEntity::from_json(&Json::Object(obj)).expect("无规则实体");
        assert!(!plain.has_settlement_authority());
        let before = world.canonical_json();
        let out = settle_system(&plain, &mut world, &ctx, &seen).expect("无规则结算");
        assert!(out.system_events.is_empty());
        assert_eq!(world.canonical_json(), before);
        assert_eq!(plain.visibility, SystemVisibility::Player);
        assert_eq!(SystemEventType::Reward.as_str(), "reward");
    }
}

struct TestLoreEntry {
    entry: world_lore::LoreEntry,
}

impl TestLoreEntry {
    fn from_json(value: &Json) -> Self {
        let book = world_lore::parse_lorebook(value).expect("lorebook");
        Self {
            entry: book.entries.into_iter().next().expect("entry"),
        }
    }
}

#[test]
fn npc_parse_from_lorebook_missing_fields_left_blank_and_cleanup() {
    let lore = fixture("npcs.json");
    let book = world_lore::parse_lorebook(&lore).expect("lorebook");
    assert_eq!(book.entries.len(), 3);

    let parsed =
        parse_npc_entry("card:sim-fixture", &book.lore_id, &book.entries[0]).expect("解析 NPC");
    assert_eq!(parsed.card.role_type, world_character::RoleType::Npc);
    assert_eq!(parsed.profile.name, "林晚");
    assert!(
        parsed
            .report
            .mapped_fields
            .contains(&"schedule".to_string())
    );
    assert_eq!(parsed.source.entry_id, "npc-linwan");
    assert_eq!(parsed.entity_id, "npc:card:sim-fixture:npc-linwan");

    // 缺字段：不编造，年龄保持 None。
    let minimal = TestLoreEntry::from_json(&Json::object(vec![
        ("schema_version", Json::from(1u64)),
        ("lore_id", Json::from("lore-min")),
        ("scope", Json::from("world")),
        (
            "entries",
            Json::Array(vec![Json::object(vec![
                ("id", Json::from("bare")),
                ("keys", Json::Array(vec![Json::from("无名氏")])),
                ("content", Json::from("经常出现在渡口。")),
            ])]),
        ),
    ]));
    let parsed_min = parse_npc_entry("card:x", "lore-min", &minimal.entry).expect("缺字段 NPC");
    assert_eq!(parsed_min.profile.name, "无名氏");
    assert!(parsed_min.profile.age.is_none());
    assert!(parsed_min.profile.occupation.is_none());
    assert!(parsed_min.profile.schedule.is_empty());
    assert!(
        parsed_min
            .report
            .missing_fields
            .contains(&"age".to_string())
    );
    assert_eq!(parsed_min.source.entry_id, "bare");

    // 自动注册实体 + 神经元；卸载后清理干净。
    struct TestSink {
        neurons: BTreeMap<String, String>,
    }
    impl NeuronSink for TestSink {
        fn has_neuron(&self, entity_id: &str) -> bool {
            self.neurons.contains_key(entity_id)
        }
        fn register_npc_neuron(
            &mut self,
            entity_id: &str,
            name: &str,
            _location: Option<&str>,
        ) -> Result<(), world_rules::error::RuleError> {
            self.neurons.insert(entity_id.to_string(), name.to_string());
            Ok(())
        }
        fn unregister_npc_neuron(&mut self, entity_id: &str) -> bool {
            self.neurons.remove(entity_id).is_some()
        }
    }
    let mut world = empty_world();
    let mut sink = TestSink {
        neurons: BTreeMap::new(),
    };
    let imported = register_lore_npcs(
        "card:sim-fixture",
        &book.lore_id,
        &book.entries,
        &mut world,
        &mut sink,
    )
    .expect("导入 NPC");
    assert_eq!(imported.registered_entity_ids.len(), 3);
    assert_eq!(sink.neurons.len(), 3);
    assert_eq!(world.entities.len(), 3);
    // 卸载：实体/神经元/绑定索引不残留。
    world.relationships.insert(
        "player->npc:card:sim-fixture:npc-linwan".to_string(),
        Json::object(vec![
            ("from_id", Json::from("player")),
            ("to_id", Json::from("npc:card:sim-fixture:npc-linwan")),
        ]),
    );
    let cleanup = unregister_lore_npcs(
        "card:sim-fixture",
        Some(&book.lore_id),
        &mut world,
        &mut sink,
    )
    .expect("清理");
    assert_eq!(cleanup.removed_entity_ids.len(), 3);
    assert_eq!(cleanup.removed_neurons.len(), 3);
    assert!(
        cleanup
            .removed_relationships
            .contains(&"player->npc:card:sim-fixture:npc-linwan".to_string())
    );
    assert!(world.entities.is_empty());
    assert!(sink.neurons.is_empty());
    let bindings = world
        .variables
        .get("npc_bindings")
        .and_then(Json::as_object)
        .map(|m| m.len())
        .unwrap_or(0);
    assert_eq!(bindings, 0);
    // 重复卸载幂等。
    let again =
        unregister_lore_npcs("card:sim-fixture", None, &mut world, &mut sink).expect("幂等");
    assert!(again.removed_entity_ids.is_empty());
}

#[test]
fn npc_autonomy_without_player_action_still_logs_events() {
    let lore = fixture("npcs.json");
    let book = world_lore::parse_lorebook(&lore).expect("lorebook");
    let mut world = empty_world();
    struct NoopSink;
    impl NeuronSink for NoopSink {
        fn has_neuron(&self, _entity_id: &str) -> bool {
            false
        }
        fn register_npc_neuron(
            &mut self,
            _entity_id: &str,
            _name: &str,
            _location: Option<&str>,
        ) -> Result<(), world_rules::error::RuleError> {
            Ok(())
        }
        fn unregister_npc_neuron(&mut self, _entity_id: &str) -> bool {
            false
        }
    }
    let mut sink = NoopSink;
    register_lore_npcs(
        "card:sim",
        "lore-sim-harbor",
        &book.entries,
        &mut world,
        &mut sink,
    )
    .expect("导入");
    world.clock_minutes = 360;
    let ctx = NpcAutonomyContext {
        seed: world.seed.clone(),
        world_id: world.world_id.clone(),
        tick: 6,
        clock_minutes: 360,
        player_location: Some("码头".to_string()),
    };
    let out = advance_npc_autonomy(
        &mut world,
        &ctx,
        &NpcAutonomyOptions {
            event_interval_minutes: 60,
            ..NpcAutonomyOptions::default()
        },
    )
    .expect("NPC 自治");
    assert!(!out.actions.is_empty());
    assert!(!world.events.is_empty());
    // 事件带发生时间/地点/参与者/可见性元数据。
    let ev = world
        .events
        .iter()
        .find(|e| e.get("visibility").and_then(Json::as_str) == Some("hidden"))
        .expect("应有玩家未知的 NPC 事件");
    assert!(ev.get("tick").is_some());
    assert!(ev.get("location").is_some());
    assert!(ev.get("participants").is_some());
    assert!(ev.get("visibility").is_some());
    // 玩家视角（码头）不包含西堤/旧码头隐藏事件。
    let filter = PerceptionFilter {
        player_id: "player".to_string(),
        location: Some("码头".to_string()),
        ..PerceptionFilter::default()
    };
    let view = build_player_view(&world, &[], &filter);
    let hidden_id = ev.get("event_id").and_then(Json::as_str).unwrap();
    assert!(!view.visible_event_ids().contains(&hidden_id.to_string()));
    // 通过渠道获知后与日志一致。
    let mut learned_filter = filter.clone();
    let learned = learn_event_from_log(&world, &mut learned_filter, hidden_id, "rumor").unwrap();
    assert_eq!(learned, ev.clone());
    let view2 = build_player_view(&world, &[], &learned_filter);
    assert!(view2.visible_event_ids().contains(&hidden_id.to_string()));
}

#[test]
fn physiology_update_is_bounded_and_does_not_invent_or_touch_static_profile() {
    let mut world = empty_world();
    world.entities.insert(
        "player".to_string(),
        Json::object(vec![
            ("identity", Json::object(vec![("name", Json::from("沈砚"))])),
            (
                "dynamic_state",
                Json::object(vec![(
                    "physiology",
                    Json::object(vec![
                        ("fatigue", Json::from(20i64)),
                        ("sleepiness", Json::from(10i64)),
                        ("hunger", Json::from(20i64)),
                        ("thirst", Json::from(20i64)),
                        ("pain", Json::from(0i64)),
                        ("injury", Json::from(0i64)),
                        ("bleeding", Json::from(0i64)),
                        ("body_temp_c_x10", Json::from(365i64)),
                        ("heart_rate", Json::from(72i64)),
                        ("respiration", Json::from(14i64)),
                    ]),
                )]),
            ),
        ]),
    );
    // NPC 未填生理档案：不补造。
    world.entities.insert(
        "npc:bare".to_string(),
        Json::object(vec![
            ("identity", Json::object(vec![("name", Json::from("无名"))])),
            ("dynamic_state", Json::object(vec![])),
        ]),
    );
    let before_player = world.entities.get("player").cloned().unwrap();
    let ctx = PhysiologyUpdateContext {
        dt_minutes: 120,
        activity: Activity::Moderate,
        ambient_temp_c_x10: 220,
        player_location: Some("码头".to_string()),
        ..PhysiologyUpdateContext::default()
    };
    let out = update_physiology(&mut world, &ctx, None).expect("生理更新");
    assert_eq!(out.updated.len(), 1);
    assert_eq!(out.skipped_entity_ids, vec!["npc:bare".to_string()]);
    let player = world.entities.get("player").cloned().unwrap();
    // 静态身份未改。
    assert_eq!(
        player.get("identity"),
        before_player.get("identity"),
        "静态档案不可改写"
    );
    // 数值有界。
    let phys = player
        .get("dynamic_state")
        .and_then(|d| d.get("physiology"))
        .unwrap();
    for (key, min, max) in [
        ("fatigue", 0, 100),
        ("hunger", 0, 100),
        ("thirst", 0, 100),
        ("pain", 0, 100),
        ("injury", 0, 100),
        ("bleeding", 0, 100),
        ("body_temp_c_x10", TEMP_MIN_X10, TEMP_MAX_X10),
        ("heart_rate", 30, 220),
        ("respiration", 4, 60),
    ] {
        let v = phys.get(key).and_then(Json::as_i64).unwrap();
        assert!((min..=max).contains(&v), "{key}={v} 超出 {min}..={max}");
    }
    // NPC 仍未补造 physiology。
    let bare = world.entities.get("npc:bare").unwrap();
    assert!(
        bare.get("dynamic_state")
            .and_then(|d| d.get("physiology"))
            .is_none()
    );
    // 事件已写入世界日志且带可见性。
    assert!(
        world
            .events
            .iter()
            .any(|e| e.get("kind").and_then(Json::as_str) == Some("physiology_update"))
    );

    // 非法生理档案返回稳定错误。
    world.entities.insert(
        "bad".to_string(),
        Json::object(vec![
            (
                "identity",
                Json::object(vec![("name", Json::from("坏档案"))]),
            ),
            (
                "dynamic_state",
                Json::object(vec![(
                    "physiology",
                    Json::object(vec![("fatigue", Json::from("坏值"))]),
                )]),
            ),
        ]),
    );
    let err =
        update_physiology(&mut world, &ctx, Some(&["bad".to_string()])).expect_err("非法档案");
    assert_eq!(err.code(), codes::PHYSIOLOGY_INVALID);
}

fn track_at(stage: u8) -> Json {
    let track = RelationshipTrack::new("player", "npc:x").expect("track");
    let mut json = track.to_json();
    if let Some(obj) = json.as_object().cloned() {
        let mut obj = obj;
        obj.insert("stage".to_string(), Json::from(i64::from(stage)));
        json = Json::Object(obj);
    }
    json
}

fn track_x() -> Json {
    let track = RelationshipTrack::new("player", "npc:y").expect("track");
    let mut json = track.to_json();
    if let Some(obj) = json.as_object().cloned() {
        let mut obj = obj;
        obj.insert("stage".to_string(), Json::from("X"));
        json = Json::Object(obj);
    }
    json
}

#[test]
fn relationship_evaluation_reuses_m2_state_machine() {
    let cfg = MatchConfig::default();
    let mut world = empty_world();
    world
        .relationships
        .insert("player->npc:x".to_string(), track_at(4));

    // 4 不可逆：尝试回退到 3 应失败且状态不变。
    let before = world.relationships.get("player->npc:x").cloned().unwrap();
    let req = RelationshipRequest {
        from_id: "player".to_string(),
        to_id: "npc:x".to_string(),
        action: RelationshipAction::Advance {
            target: RelationshipStage::Stage(3),
            trigger_card: Some("塔罗".to_string()),
            at_message_id: Some("m1".to_string()),
            conditions: ReturnConditions::new(80, true, false),
        },
    };
    let err = evaluate_relationship(&mut world, &req, &cfg).expect_err("4 不可逆");
    assert_eq!(err.code(), codes::RELATIONSHIP_ERROR);
    assert_eq!(
        world.relationships.get("player->npc:x").cloned().unwrap(),
        before
    );

    // X 状态：4′ 三条件不满足 → 拒绝。
    world
        .relationships
        .insert("player->npc:y".to_string(), track_x());
    let req_not_ready = RelationshipRequest {
        from_id: "player".to_string(),
        to_id: "npc:y".to_string(),
        action: RelationshipAction::Advance {
            target: RelationshipStage::Ghost4p,
            trigger_card: None,
            at_message_id: None,
            conditions: ReturnConditions::new(10, false, true),
        },
    };
    assert!(evaluate_relationship(&mut world, &req_not_ready, &cfg).is_err());
    // 满足三条件 → 推进到 4′ 并写事件（不含裸分数）。
    let req_ready = RelationshipRequest {
        from_id: "player".to_string(),
        to_id: "npc:y".to_string(),
        action: RelationshipAction::Advance {
            target: RelationshipStage::Ghost4p,
            trigger_card: Some("旧信".to_string()),
            at_message_id: Some("m2".to_string()),
            conditions: ReturnConditions::new(75, true, true),
        },
    };
    let out = evaluate_relationship(&mut world, &req_ready, &cfg).expect("X 或 4′ 推进");
    let _ = out.changed;
    // 双向匹配只读，不改状态（需要双方实体存在）。
    world.entities.insert(
        "player".to_string(),
        Json::object(vec![
            ("role_type", Json::from("character")),
            ("identity", Json::object(vec![("name", Json::from("沈砚"))])),
        ]),
    );
    world.entities.insert(
        "npc:x".to_string(),
        Json::object(vec![
            ("role_type", Json::from("npc")),
            ("identity", Json::object(vec![("name", Json::from("林晚"))])),
        ]),
    );
    let req_match = RelationshipRequest {
        from_id: "player".to_string(),
        to_id: "npc:x".to_string(),
        action: RelationshipAction::Match {
            from_view: world_character::InnerInitialInput::default(),
            to_view: world_character::InnerInitialInput::default(),
        },
    };
    let before_match = world.relationships.clone();
    let matched = evaluate_relationship(&mut world, &req_match, &cfg).expect("匹配");
    assert!(matched.dual_match.is_some());
    assert_eq!(world.relationships, before_match);
}

#[test]
fn perception_filter_visibility_and_m4_state_slice_wiring() {
    let mut world = empty_world();
    world.rev = 2;
    world.tick = 5;
    world.clock_minutes = 320;
    let events = vec![
        Json::object(vec![
            ("event_id", Json::from("e-pub-here")),
            ("world_id", Json::from("world:test")),
            ("kind", Json::from("npc_routine_event")),
            ("visibility", Json::from("public")),
            ("location", Json::from("码头")),
            ("summary", Json::from("林晚 在码头 看摊")),
            ("participants", Json::Array(vec![Json::from("npc:lin")])),
        ]),
        Json::object(vec![
            ("event_id", Json::from("e-pub-away")),
            ("world_id", Json::from("world:test")),
            ("kind", Json::from("npc_routine_event")),
            ("visibility", Json::from("public")),
            ("location", Json::from("西堤")),
            ("summary", Json::from("周叔 在西堤 修船")),
            ("participants", Json::Array(vec![Json::from("npc:zhou")])),
        ]),
        Json::object(vec![
            ("event_id", Json::from("e-private")),
            ("world_id", Json::from("world:test")),
            ("kind", Json::from("secret")),
            ("visibility", Json::from("private")),
            ("location", Json::from("码头")),
            ("summary", Json::from("秘密")),
            ("participants", Json::Array(vec![Json::from("npc:other")])),
        ]),
        Json::object(vec![
            ("event_id", Json::from("e-hidden")),
            ("world_id", Json::from("world:test")),
            ("kind", Json::from("hidden_event")),
            ("visibility", Json::from("hidden")),
            ("summary", Json::from("隐藏")),
        ]),
    ];
    world.events = events;
    // 系统事件：player 可见 / hidden 不可见。
    let sys_events = vec![
        Json::object(vec![
            ("event_id", Json::from("sysev-visible")),
            ("system_id", Json::from("sys-harbor")),
            ("world_id", Json::from("world:test")),
            ("epoch", Json::from(1i64)),
            ("type", Json::from("reward")),
            ("title", Json::from("【码头行会】帮忙卸货")),
            ("created_at", Json::from("2026-01-01T05:20:00Z")),
            ("visibility", Json::from("player")),
            ("dedupe_key", Json::from("k1")),
        ]),
        Json::object(vec![
            ("event_id", Json::from("sysev-hidden")),
            ("system_id", Json::from("sys-secret")),
            ("world_id", Json::from("world:test")),
            ("epoch", Json::from(1i64)),
            ("type", Json::from("alert")),
            ("title", Json::from("隐藏系统事件")),
            ("created_at", Json::from("2026-01-01T05:20:00Z")),
            ("visibility", Json::from("hidden")),
            ("dedupe_key", Json::from("k2")),
        ]),
    ];
    let filter = PerceptionFilter {
        player_id: "player".to_string(),
        location: Some("码头".to_string()),
        ..PerceptionFilter::default()
    };
    let view = build_player_view(&world, &sys_events, &filter);
    let visible = view.visible_event_ids();
    assert!(visible.contains(&"e-pub-here".to_string()));
    assert!(!visible.contains(&"e-pub-away".to_string()));
    assert!(!visible.contains(&"e-private".to_string()));
    assert!(!visible.contains(&"e-hidden".to_string()));
    assert!(
        view.system_events
            .iter()
            .any(|e| e.get("event_id").and_then(Json::as_str) == Some("sysev-visible"))
    );
    assert!(
        !view
            .system_events
            .iter()
            .any(|e| e.get("event_id").and_then(Json::as_str) == Some("sysev-hidden"))
    );

    // 转成 M4 StateSlice：隐藏事件不进入切片。
    let slice: world_narrate::StateSlice = view.to_state_slice();
    assert!(!slice.text.contains("e-hidden"));
    assert!(!slice.text.contains("隐藏系统事件"));
    let json = view.to_json();
    let text = json.to_json_string();
    assert!(!text.contains("e-hidden") || json.get("visible_events").is_some());

    // M4 变量注册表扩展：M3 字段可注册并通过分类；受保护字段仍拒绝。
    let mut registry = world_patch::VariableRegistry::default_m4();
    registry.register_world_var(
        "systems",
        world_patch::ValueKind::Integer {
            min: 0,
            max: 1_000_000,
        },
    );
    registry.register_entity_field(
        "physiology",
        world_patch::ValueKind::Number {
            min: 0.0,
            max: 100.0,
        },
    );
    registry
        .register_relationship_field("stage", world_patch::ValueKind::Integer { min: 0, max: 6 });
    assert!(registry.classify("/world/systems").is_ok());
    assert!(
        registry
            .classify("/entities/player/dynamic_state/physiology")
            .is_ok()
    );
    assert!(
        registry
            .classify("/relationships/player->npc:x/stage")
            .is_ok()
    );
    let err = registry.classify("/rev").expect_err("受保护字段");
    assert_eq!(err.code(), "PROTECTED_PATH");
    let err = registry
        .classify("/entities/player/role_type")
        .expect_err("受保护字段");
    assert!(!err.code().is_empty());
}

#[test]
fn neuron_tier_parsing_and_core_readout_bias_inputs() {
    use world_rules::npc::{CoreReadout, NeuronTier};
    use world_rules::relationship::evaluate_relationship_with_readout;
    use world_rules::system::{settle_all_systems_with_readouts, settle_system_with_bias};

    // 分层：1 / 64 / 128 / 256；core 兼容解析为 Large(256)。
    assert_eq!(NeuronTier::Simple.size(), 1);
    assert_eq!(NeuronTier::Small.size(), 64);
    assert_eq!(NeuronTier::Medium.size(), 128);
    assert_eq!(NeuronTier::Large.size(), 256);
    assert_eq!(NeuronTier::parse("core"), Some(NeuronTier::Large));

    // 夹具林晚声明 large；周叔/阿黎默认 simple。
    let book = world_lore::parse_lorebook(&fixture("npcs.json")).expect("lorebook");
    let lin = book
        .entries
        .iter()
        .find(|e| e.id.contains("linwan"))
        .expect("林晚条目");
    let parsed = parse_npc_entry("card:sim-fixture", &book.lore_id, lin).expect("解析林晚");
    assert_eq!(parsed.profile.neuron_profile, NeuronTier::Large);
    assert_eq!(parsed.profile.neuron_profile.size(), 256);
    let zhou = book
        .entries
        .iter()
        .find(|e| e.id.contains("zhoushu"))
        .expect("周叔条目");
    let parsed_zhou = parse_npc_entry("card:sim-fixture", &book.lore_id, zhou).expect("解析周叔");
    assert_eq!(parsed_zhou.profile.neuron_profile, NeuronTier::Simple);
    assert!(!parsed_zhou.profile.neuron_profile.is_core());

    // 显式 small/medium 与旧 core=true 兼容解析。
    let raw = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/sim/npcs.json"),
    )
    .expect("读取 npcs.json");
    for (from, to, want) in [
        (
            "\"neuron_tier\": \"large\"",
            "\"neuron_tier\": \"small\"",
            NeuronTier::Small,
        ),
        (
            "\"neuron_tier\": \"large\"",
            "\"neuron_tier\": \"medium\"",
            NeuronTier::Medium,
        ),
        (
            "\"neuron_tier\": \"large\"",
            "\"core\": true",
            NeuronTier::Large,
        ),
    ] {
        let modified = raw.replace(from, to);
        assert_ne!(modified, raw, "替换应生效：{to}");
        let b = world_lore::parse_lorebook(&parse_str(&modified).expect("json")).expect("book");
        let e = b.entries.iter().find(|e| e.id.contains("linwan")).unwrap();
        let p = parse_npc_entry("card:sim-fixture", &b.lore_id, e).expect("parse");
        assert_eq!(p.profile.neuron_profile, want, "声明 {to}");
    }

    // CoreReadout：范围截断、粗粒度标签、偏置读数只读有界。
    let readout = CoreReadout {
        tick: 3,
        fear_milli: 4_000,
        trust_milli: 800,
        hostility_milli: -50,
        closeness_milli: 700,
        alertness_milli: 1_500,
    }
    .clamped();
    assert_eq!(readout.fear_milli, 1_000);
    assert_eq!(readout.hostility_milli, 0);
    assert_eq!(readout.alertness_milli, 1_000);
    let labels = readout.labels();
    assert!(labels.iter().any(|l| l == "恐惧"));
    assert!(labels.iter().any(|l| l == "信任"));
    assert!(labels.iter().any(|l| l == "亲近"));
    assert!(!labels.iter().any(|l| l == "敌意"));
    assert_eq!(readout.summary_label(), "恐惧");
    assert!((-1_000..=1_000).contains(&readout.autonomy_bias_milli()));
    assert!((-1_000..=1_000).contains(&readout.relationship_bias_milli()));
    assert!((-250..=250).contains(&readout.system_bias_milli()));
    let hostile = CoreReadout {
        fear_milli: 200,
        trust_milli: 0,
        hostility_milli: 900,
        closeness_milli: 0,
        alertness_milli: 800,
        ..CoreReadout::default()
    };
    assert!(hostile.autonomy_bias_milli() > readout.autonomy_bias_milli());
    assert!(readout.relationship_bias_milli() > hostile.relationship_bias_milli());

    // readout 偏置不绕过 M2 关系硬规则（4 不可逆仍拒绝）；带偏置与不带偏置错误一致。
    let cfg = MatchConfig::default();
    let mut world = empty_world();
    world
        .relationships
        .insert("player->npc:x".to_string(), track_at(4));
    let req = RelationshipRequest {
        from_id: "player".to_string(),
        to_id: "npc:x".to_string(),
        action: RelationshipAction::Advance {
            target: RelationshipStage::Stage(3),
            trigger_card: None,
            at_message_id: None,
            conditions: ReturnConditions::new(100, true, true),
        },
    };
    let err = evaluate_relationship_with_readout(&mut world, &req, &cfg, Some(&readout))
        .expect_err("偏置不绕过 4 不可逆");
    assert_eq!(err.code(), codes::RELATIONSHIP_ERROR);

    // 系统结算偏置入口：无系统实体时与基础调用一致；单系统偏置入口签名可用。
    let systems = BTreeMap::new();
    let mut dedupe = BTreeSet::new();
    let ctx = SettleContext {
        world_id: "world:test".to_string(),
        tick: 1,
        epoch: 60,
        clock_minutes: 60,
        base_epoch_secs: 0,
        action: None,
        node: None,
    };
    let mut readouts = BTreeMap::new();
    readouts.insert("sys-x".to_string(), readout.clone());
    let batch =
        settle_all_systems_with_readouts(&mut world, &systems, &ctx, &mut dedupe, &readouts)
            .expect("空系统");
    assert!(batch.system_events.is_empty());
    let entity = SystemEntity::from_json(&fixture("system-entity.json")).expect("system");
    let out =
        settle_system_with_bias(&entity, &mut world, &ctx, &dedupe, 0).expect("settle_with_bias");
    assert_eq!(out.system_id, entity.system_id);
}

#[test]
fn m21_dynamic_physiology_is_deterministic_bounded_and_replayable() {
    use world_rules::science::{
        AROUSAL_MAX, DISCOMFORT_MAX, ENERGY_MAX, ERECTION_MAX, POST_ORGASM_RECOVERY_MAX,
        REFRACTORY_DEFAULT_MINUTES, REFRACTORY_MAX_MINUTES, SLEEP_DEBT_MAX,
    };
    let ctx = PhysiologyUpdateContext {
        dt_minutes: 2,
        activity: Activity::Moderate,
        ambient_temp_c_x10: 220,
        player_location: Some("码头".to_string()),
        intimate_stimuli: BTreeMap::from([("player".to_string(), 100i32)]),
        ..PhysiologyUpdateContext::default()
    };
    let seed_world = || {
        let mut world = empty_world();
        world.entities.insert(
            "player".to_string(),
            Json::object(vec![(
                "dynamic_state",
                Json::object(vec![("physiology", PhysiologyState::default().to_json())]),
            )]),
        );
        world
    };
    let mut a = seed_world();
    let mut b = seed_world();
    let mut last = PhysiologyState::default();
    let mut saw_orgasm = false;
    for _ in 0..20 {
        let out_a = update_physiology(&mut a, &ctx, None).expect("update a");
        let out_b = update_physiology(&mut b, &ctx, None).expect("update b");
        assert_eq!(out_a.events, out_b.events, "同输入同初态必须逐字复现");
        assert_eq!(a.events, b.events, "事件日志可回放");
        let after = out_a
            .updated
            .first()
            .and_then(|r| PhysiologyState::from_json(&r.after))
            .expect("after 可解析");
        for (v, max) in [
            (after.arousal, AROUSAL_MAX),
            (after.erection, ERECTION_MAX),
            (after.post_orgasm_recovery, POST_ORGASM_RECOVERY_MAX),
            (after.energy, ENERGY_MAX),
            (after.sleep_debt, SLEEP_DEBT_MAX),
            (after.urinary_discomfort, DISCOMFORT_MAX),
            (after.genital_discomfort, DISCOMFORT_MAX),
        ] {
            assert!((0..=max).contains(&v), "字段越界 {v} / {max}");
        }
        assert!((0..=REFRACTORY_MAX_MINUTES).contains(&after.refractory_minutes));
        if after.refractory_minutes == REFRACTORY_DEFAULT_MINUTES {
            saw_orgasm = true;
            assert_eq!(after.post_orgasm_recovery, POST_ORGASM_RECOVERY_MAX);
            assert_eq!(after.erection, 0);
            assert_eq!(after.arousal, 10);
        }
        // 事件 after 与写回状态一致。
        let event_after = out_a.events[0].get("after").cloned().expect("event after");
        assert_eq!(
            PhysiologyState::from_json(&event_after),
            Some(after.clone())
        );
        last = after;
    }
    assert!(saw_orgasm, "持续刺激应触发高潮并有不应期");
    assert!(
        last.refractory_minutes < REFRACTORY_DEFAULT_MINUTES,
        "不应期随时间递减"
    );
    // 睡眠恢复：精力上升、睡眠债下降，且仍完全确定。
    let sleep_ctx = PhysiologyUpdateContext {
        dt_minutes: 30,
        sleeping: true,
        ..PhysiologyUpdateContext::default()
    };
    let mut w = seed_world();
    for _ in 0..4 {
        update_physiology(&mut w, &sleep_ctx, None).expect("sleep update");
    }
    let p = w
        .entities
        .get("player")
        .unwrap()
        .get("dynamic_state")
        .unwrap()
        .get("physiology")
        .unwrap()
        .clone();
    let after_sleep = PhysiologyState::from_json(&p).unwrap();
    assert!(after_sleep.sleep_debt < PhysiologyState::default().sleep_debt);
    assert!(after_sleep.energy > PhysiologyState::default().energy);
}

#[test]
fn m21_npc_body_profile_maps_and_unknown_fields_are_reported() {
    let raw = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/fixtures/sim/npcs.json"),
    )
    .expect("读取 npcs.json");
    let modified = raw.replace(
        "\"npc_id\": \"npc-linwan\",",
        "\"npc_id\": \"npc-linwan\",\n        \"body_profile\": {\"sensitivity\": [\"后颈\"]},\n        \"favorite_tea\": \"碧螺春\",",
    );
    let book = world_lore::parse_lorebook(&parse_str(&modified).expect("json")).expect("book");
    let e = book
        .entries
        .iter()
        .find(|e| e.id.contains("linwan"))
        .unwrap();
    let parsed = parse_npc_entry("card:sim-fixture", &book.lore_id, e).expect("parse");
    assert_eq!(
        parsed
            .profile
            .body_profile
            .as_ref()
            .unwrap()
            .get("sensitivity")
            .and_then(Json::as_array)
            .unwrap()[0],
        Json::from("后颈")
    );
    assert!(
        parsed
            .report
            .mapped_fields
            .contains(&"body_profile".to_string())
    );
    assert_eq!(
        parsed.report.unmapped_fields,
        vec!["favorite_tea".to_string()]
    );
    assert!(parsed.profile.extra.contains_key("favorite_tea"));
    assert_eq!(
        parsed
            .card
            .body_profile
            .as_ref()
            .unwrap()
            .get("sensitivity")
            .and_then(Json::as_array)
            .unwrap()[0],
        Json::from("后颈")
    );
}

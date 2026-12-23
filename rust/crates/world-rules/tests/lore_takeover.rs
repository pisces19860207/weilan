// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4（C3）：首批 20 条防漂移回归（纯数据驱动）。
//!
//! 覆盖：衣物与口袋 10 条（04-玩法 #9/#10/#11/#12/#17/#1、02-下体 #17、01-身体 #9、00-01 #17、
//! 05-互动 #4）+ 几何与落点 10 条（02-下体 #6/#7/#8/#9/#10/#16/#19、05-互动 #2、04-玩法 #14/#13）。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::BodyTopologyParams;
use world_core::garment::{GarmentPosition, GarmentSlot, GarmentState, OpenState};
use world_core::{Json, WorldState};
use world_narrate::StateSlice;
use world_rules::lore_gate::{LoreGateReport, append_lore_slice, gate_candidate};
use world_rules::self_fellatio_reachable;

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

fn body(pain: i64, constraint: i64, inhibition: i64) -> Json {
    Json::object(vec![
        ("pain", Json::from(pain)),
        ("constraint", Json::from(constraint)),
        ("inhibition", Json::from(inhibition)),
        (
            "flags",
            Json::object(vec![("garment_strain", Json::from(false))]),
        ),
    ])
}

fn calm() -> Json {
    body(0, 0, 0)
}

fn world(
    garments: Vec<(&str, Json)>,
    topology: Option<Json>,
    erection: i64,
    relationships: Vec<(&str, &str)>,
    scene: Option<Json>,
) -> WorldState {
    let garments_map: BTreeMap<String, Json> = garments
        .into_iter()
        .map(|(id, v)| (id.to_string(), v))
        .collect();
    let mut entity_entries: Vec<(&str, Json)> = vec![
        ("entity_id", Json::from("player")),
        (
            "dynamic_state",
            Json::object(vec![(
                "physiology",
                Json::object(vec![("erection", Json::from(erection))]),
            )]),
        ),
        ("garments", Json::Object(garments_map)),
    ];
    if let Some(topo) = topology {
        entity_entries.push(("body_topology", topo));
    }
    let mut entities = BTreeMap::new();
    entities.insert("player".to_string(), Json::object(entity_entries));
    let mut rels = BTreeMap::new();
    for (id, stage) in relationships {
        rels.insert(
            id.to_string(),
            Json::object(vec![("stage", Json::from(stage))]),
        );
    }
    let mut variables = BTreeMap::new();
    if let Some(scene) = scene {
        variables.insert("scene".to_string(), scene);
    }
    WorldState {
        world_id: "world:lore-test".to_string(),
        seed: "seed-lore".to_string(),
        rev: 1,
        tick: 0,
        clock_minutes: 0,
        variables,
        entities,
        relationships: rels,
        events: Vec::new(),
        counters: BTreeMap::new(),
    }
}

fn has(report: &LoreGateReport, code: &str) -> bool {
    assert!(
        report.has_code(code),
        "期望冲突 {code}，实际：{:?}",
        report.codes()
    );
    true
}

fn none_of(report: &LoreGateReport, codes: &[&str]) {
    for code in codes {
        assert!(
            !report.has_code(code),
            "不应出现 {code}，实际：{:?}",
            report.codes()
        );
    }
}

/// 04-玩法 #11：半脱卡膝 → 候选写「裤子已脱到脚踝」被拦。
#[test]
fn half_off_knee_blocks_ankles_claim() {
    let w = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::WaistDownKnee,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    let r = gate_candidate(&w, "player", &calm(), "裤子已经脱到脚踝，堆在脚边。");
    has(&r, "garment.half_off_claims_ankles");
    let ok = gate_candidate(&w, "player", &calm(), "裤子卡在膝盖，只褪到腿弯。");
    assert!(ok.allowed, "{:?}", ok.codes());
}

/// 04-玩法 #9 + #12：只开裤缝/拉链（裤腰原位、疲软掏出）；没开缝被前置拦。
#[test]
fn fly_open_extraction_and_soft_state() {
    let closed = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    let r = gate_candidate(&closed, "player", &calm(), "他伸手从裤缝掏出阴茎。");
    has(&r, "garment.fly_not_open");

    let open = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::SeamOpen,
                true,
                1,
            ),
        )],
        None,
        10,
        vec![],
        None,
    );
    let clean = gate_candidate(
        &open,
        "player",
        &calm(),
        "他打开裤缝，仍疲软，从裤缝缓慢把阴茎掏出，裤腰保持原位。",
    );
    assert!(clean.allowed, "{:?}", clean.codes());
    let drift = gate_candidate(
        &open,
        "player",
        &calm(),
        "他拉开裤缝把阴茎掏出，裤腰被下拉到膝盖，已经全勃。",
    );
    has(&drift, "garment.fly_claims_waist_down");
    has(&drift, "garment.soft_extract_claims_full_erect");
}

/// 04-玩法 #10：短裤裤腿口掏出（不能下拉裤腰；长裤不能写裤管口）。
#[test]
fn shorts_hem_extraction_not_waist_pull() {
    let worn = world(
        vec![(
            "shorts",
            garment(
                GarmentSlot::Shorts,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    has(
        &gate_candidate(&worn, "player", &calm(), "短裤下拉裤腰掏出"),
        "garment.shorts_waist_pull",
    );
    has(
        &gate_candidate(&worn, "player", &calm(), "从裤腿口把阴茎掏出"),
        "garment.hem_not_open",
    );
    let open = world(
        vec![(
            "shorts",
            garment(
                GarmentSlot::Shorts,
                GarmentPosition::LegOpen,
                OpenState::HemOpen,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    assert!(
        gate_candidate(&open, "player", &calm(), "从裤腿口把阴茎掏出").allowed,
        "短裤 leg_open+hem_open 应放行"
    );
    let long = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::SeamOpen,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    has(
        &gate_candidate(&long, "player", &calm(), "从裤管口把阴茎掏出"),
        "garment.no_shorts_slot",
    );
}

/// 04-玩法 #17 + #1：裤兜/口袋手交（外观完整）；手在兜里不能写裤子已脱/阴茎在外。
#[test]
fn pocket_hand_keeps_clothes_intact() {
    let in_pocket = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::HandInPocket,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    let clean = gate_candidate(
        &in_pocket,
        "player",
        &calm(),
        "手在裤兜里隔着布料把玩，外观完整。",
    );
    assert!(clean.allowed, "{:?}", clean.codes());
    let drift = gate_candidate(
        &in_pocket,
        "player",
        &calm(),
        "手在裤兜里，裤子已脱，阴茎裸露在外。",
    );
    has(&drift, "garment.pocket_undressed");
    has(&drift, "garment.pocket_blocks_undress");
    has(&drift, "garment.pocket_part_exposed");

    let undressed = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Removed,
                OpenState::None,
                false,
                0,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    has(
        &gate_candidate(&undressed, "player", &calm(), "手伸进裤兜把玩"),
        "garment.no_pocket_garment",
    );
}

/// 02-下体 #17：裆部轮廓 = 面料 × 张力（strain 0–3）× 遮盖。
#[test]
fn crotch_outline_follows_strain_and_cover() {
    let slack = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                0,
            ),
        )],
        None,
        40,
        vec![],
        None,
    );
    has(
        &gate_candidate(&slack, "player", &calm(), "裤裆被高高顶起，撑起帐篷。"),
        "garment.crotch_outline_excessive",
    );
    let tight = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                3,
            ),
        )],
        None,
        90,
        vec![],
        None,
    );
    has(
        &gate_candidate(&tight, "player", &calm(), "裆部完全平坦，毫无痕迹。"),
        "garment.crotch_outline_flat",
    );
    assert!(
        gate_candidate(&tight, "player", &calm(), "裆部被顶出明显轮廓。").allowed,
        "strain=3 写轮廓起伏应放行"
    );
    let shirt_only = world(
        vec![(
            "shirt",
            garment(
                GarmentSlot::Upper,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        80,
        vec![],
        None,
    );
    has(
        &gate_candidate(&shirt_only, "player", &calm(), "裆部撑起帐篷。"),
        "garment.crotch_outline_no_garment",
    );
}

/// 01-身体 #9：内裤/腰带压痕必须有紧勒衣物来源。
#[test]
fn trace_requires_tight_garment_source() {
    let bare = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Removed,
                OpenState::None,
                false,
                0,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    has(
        &gate_candidate(&bare, "player", &calm(), "腰上留着内裤勒痕。"),
        "garment.trace_no_source",
    );
    let tight = world(
        vec![(
            "underwear",
            garment(
                GarmentSlot::Underwear,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                2,
            ),
        )],
        None,
        0,
        vec![],
        None,
    );
    assert!(
        gate_candidate(&tight, "player", &calm(), "腰上留着内裤勒痕。").allowed,
        "紧勒内裤在身时应放行"
    );
}

/// 00-01 #17 边界17：衣物不会自己消失；05-互动 #4：打闹扯裤子不会一扯全掉 + 关系阶段。
#[test]
fn clothes_never_vanish_and_tug_not_all_off() {
    let worn = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![("rel-lin", "1")],
        None,
    );
    has(
        &gate_candidate(&worn, "player", &calm(), "衣物凭空消失，转眼全裸。"),
        "garment.vanished",
    );
    has(
        &gate_candidate(&worn, "player", &calm(), "裤子自己滑落到了脚踝。"),
        "garment.vanished",
    );
    let low = gate_candidate(&worn, "player", &calm(), "两人打闹扯下裤子，裤子全掉。");
    has(&low, "garment.tug_all_off");
    has(&low, "relationship.tug_stage_too_low");
    let close = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::None,
                true,
                1,
            ),
        )],
        None,
        0,
        vec![("rel-lin", "3")],
        None,
    );
    let high = gate_candidate(&close, "player", &calm(), "两人打闹扯下裤子，裤子全掉。");
    has(&high, "garment.tug_all_off");
    assert!(!high.has_code("relationship.tug_stage_too_low"));
}

/// 02-下体 #6：顶端三型 + 冠前过渡；冠/沟顺序错写被拦。
#[test]
fn topology_anchor_order_and_tip_shape() {
    let w = world(
        vec![],
        Some(Json::object(vec![
            ("tip_shape", Json::from("mushroom")),
            ("curvature_dir", Json::from("left")),
            ("curvature_deg", Json::from(20i64)),
        ])),
        80,
        vec![],
        None,
    );
    has(
        &gate_candidate(&w, "player", &calm(), "先冠状沟后龟头冠。"),
        "topology.order_reversed",
    );
    has(
        &gate_candidate(&w, "player", &calm(), "龟头顶端圆钝。"),
        "topology.tip_shape_mismatch",
    );
    let clean = gate_candidate(
        &w,
        "player",
        &calm(),
        "蘑菇型顶端，经冠前过渡区到龟头冠，再到冠状沟与系带。",
    );
    assert!(clean.allowed, "{:?}", clean.codes());
}

/// 02-下体 #7/#8/#9/#10/#19：马眼、冠隆起、沟可卡性、系带、弯曲方向。
#[test]
fn meatus_corona_frenulum_and_curvature() {
    let w = world(
        vec![],
        Some(Json::object(vec![
            ("tip_shape", Json::from("rounded")),
            ("curvature_dir", Json::from("right")),
            ("curvature_deg", Json::from(30i64)),
            ("frenulum_torn", Json::from(true)),
        ])),
        0,
        vec![],
        None,
    );
    has(
        &gate_candidate(&w, "player", &calm(), "疲软时龟头冠依然隆起。"),
        "topology.corona_erection_mismatch",
    );
    has(
        &gate_candidate(&w, "player", &calm(), "马眼瞬间喷出大量前液。"),
        "topology.meatus_spurt",
    );
    has(
        &gate_candidate(&w, "player", &calm(), "锁结扣在冠上。"),
        "topology.lock_on_corona",
    );
    assert!(
        gate_candidate(&w, "player", &calm(), "锁结卡在冠状沟里。").allowed,
        "卡在沟里应放行"
    );
    has(
        &gate_candidate(&w, "player", &calm(), "系带长在背侧。"),
        "topology.frenulum_side",
    );
    has(
        &gate_candidate(&w, "player", &calm(), "系带撕裂后继续剧烈抽插毫无障碍。"),
        "topology.frenulum_torn_limit",
    );
    has(
        &gate_candidate(&w, "player", &calm(), "阴茎向左弯。"),
        "topology.curvature_mismatch",
    );
    assert!(
        gate_candidate(&w, "player", &calm(), "阴茎向右弯。").allowed,
        "弯曲方向与档案一致应放行"
    );
    // 04-玩法 #15（示例回归）：穿孔位置与档案不符 + 穿完即用被拦。
    let pierced = world(
        vec![],
        Some(Json::object(vec![(
            "piercing_site",
            Json::from("frenulum"),
        )])),
        40,
        vec![],
        None,
    );
    has(
        &gate_candidate(&pierced, "player", &calm(), "他的龟头冠穿环被拨弄。"),
        "topology.piercing_site_mismatch",
    );
    has(
        &gate_candidate(&pierced, "player", &calm(), "刚穿完就立刻套弄。"),
        "topology.piercing_healing_period",
    );
    assert!(
        gate_candidate(&pierced, "player", &calm(), "系带环被轻轻拨弄。").allowed,
        "系带环与档案一致应放行"
    );
}

/// 02-下体 #16 + 05-互动 #2：根部覆盖 + 直肠双层括约肌/前列腺位置。
#[test]
fn root_cover_and_rectum_and_prostate() {
    let heavy = world(
        vec![],
        Some(Json::object(vec![("pubic_pad_tier", Json::from(3i64))])),
        50,
        vec![],
        None,
    );
    has(
        &gate_candidate(&heavy, "player", &calm(), "根部完全外露，耻骨平滑无脂肪。"),
        "topology.root_cover_mismatch",
    );
    has(
        &gate_candidate(&heavy, "player", &calm(), "他直接插入，毫无阻力一插到底。"),
        "topology.rectum_no_resistance",
    );
    has(
        &gate_candidate(&heavy, "player", &calm(), "前列腺在直肠后壁。"),
        "topology.prostate_position",
    );
    assert!(
        gate_candidate(&heavy, "player", &calm(), "前列腺位于直肠前壁，约 4–6 cm。").allowed,
        "正确位置应放行"
    );
    let lean = world(
        vec![],
        Some(Json::object(vec![("pubic_pad_tier", Json::from(1i64))])),
        0,
        vec![],
        None,
    );
    assert!(
        gate_candidate(&lean, "player", &calm(), "根部完全外露。").allowed,
        "pubic_pad_tier=1 应放行"
    );
}

/// 04-玩法 #14 自口可达性（science::reachable）+ #13 公共场合遮挡与视线（science::line_of_sight）。
#[test]
fn self_reach_and_visibility_use_science_primitives() {
    let neutral = world(
        vec![],
        Some(Json::object(vec![("tip_shape", Json::from("rounded"))])),
        80,
        vec![],
        None,
    );
    has(
        &gate_candidate(&neutral, "player", &calm(), "身体对折，含到自己的龟头。"),
        "topology.self_reach_failed",
    );
    assert!(!self_fellatio_reachable(&BodyTopologyParams::default(), 45));
    let long = world(
        vec![],
        Some(Json::object(vec![("length_erect_mm", Json::from(180i64))])),
        80,
        vec![],
        None,
    );
    assert!(self_fellatio_reachable(
        &BodyTopologyParams {
            length_erect_mm: 180,
            ..BodyTopologyParams::default()
        },
        45
    ));
    assert!(
        gate_candidate(&long, "player", &calm(), "身体对折，含到自己的龟头。").allowed,
        "可达时应放行"
    );

    // 场景：观察者在 (10,0)，目标在 (20,0)；无遮挡 → 通视；加一堵墙 → 不通视。
    let scene_open = Json::object(vec![
        (
            "target",
            Json::object(vec![
                ("x_cm", Json::from(20i64)),
                ("y_cm", Json::from(0i64)),
            ]),
        ),
        (
            "observers",
            Json::Array(vec![Json::object(vec![
                ("id", Json::from("passerby")),
                ("x_cm", Json::from(10i64)),
                ("y_cm", Json::from(0i64)),
            ])]),
        ),
        ("obstacles", Json::Array(vec![])),
    ]);
    let exposed = world(vec![], None, 0, vec![], Some(scene_open));
    has(
        &gate_candidate(&exposed, "player", &calm(), "公共场合没人看见。"),
        "visibility.concealed_but_seen",
    );
    let scene_blocked = Json::object(vec![
        (
            "target",
            Json::object(vec![
                ("x_cm", Json::from(20i64)),
                ("y_cm", Json::from(0i64)),
            ]),
        ),
        (
            "observers",
            Json::Array(vec![Json::object(vec![
                ("id", Json::from("passerby")),
                ("x_cm", Json::from(10i64)),
                ("y_cm", Json::from(0i64)),
            ])]),
        ),
        (
            "obstacles",
            Json::Array(vec![Json::object(vec![
                ("min_x_cm", Json::from(14i64)),
                ("min_y_cm", Json::from(-5i64)),
                ("max_x_cm", Json::from(16i64)),
                ("max_y_cm", Json::from(5i64)),
            ])]),
        ),
    ]);
    let hidden = world(vec![], None, 0, vec![], Some(scene_blocked));
    assert!(
        gate_candidate(&hidden, "player", &calm(), "公共场合没人看见。").allowed,
        "有遮挡应放行"
    );
    has(
        &gate_candidate(&hidden, "player", &calm(), "他被人看见了。"),
        "visibility.seen_but_blocked",
    );
}

/// 与 S3 gate_action 合成一个入口（阈值/折减不变）+ 同输入逐字一致 + 只读切片。
#[test]
fn gate_merges_body_gate_and_is_deterministic() {
    let w = world(
        vec![(
            "pants",
            garment(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::SeamOpen,
                true,
                1,
            ),
        )],
        Some(Json::object(vec![("tip_shape", Json::from("mushroom"))])),
        20,
        vec![],
        None,
    );
    let hurt = body(30, 0, 0);
    let a = gate_candidate(&w, "player", &hurt, "他忍着痛奔跑，顺手从裤缝掏出。");
    let b = gate_candidate(&w, "player", &hurt, "他忍着痛奔跑，顺手从裤缝掏出。");
    assert_eq!(a.to_json().to_json_string(), b.to_json().to_json_string());
    has(&a, "body.pain_blocks_exertion");
    assert_eq!(a.stimulus_permille, 0);
    assert!(a.body_gate.blocked);

    // S3 原阈值不变：pain 18 只折减 700‰，不拦。
    let mild = body(18, 0, 0);
    let c = gate_candidate(&w, "player", &mild, "他奔跑。");
    assert!(!c.body_gate.blocked);
    assert_eq!(c.stimulus_permille, 700);
    assert!(c.allowed, "{:?}", c.codes());
    // constraint 50 + 「脱下」：S3 约束拦截照旧。
    let constrained = body(0, 50, 0);
    has(
        &gate_candidate(&w, "player", &constrained, "他脱下外套。"),
        "body.constraint_blocks_undress",
    );

    let mut slice = StateSlice::new("时间：初春 08:00");
    append_lore_slice(&mut slice, &w, "player");
    assert!(slice.text.contains("garments：pants=lower/worn/seam_open"));
    assert!(slice.text.contains("body_topology：tip_shape=mushroom"));
    assert!(slice.fields.contains_key("garments"));
    assert!(slice.fields.contains_key("body_topology"));
}

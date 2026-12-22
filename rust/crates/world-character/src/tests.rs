// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! world-character M2 单测：最小创建 / 年龄门禁 / 锚定 / 公式 / 关系轨迹 / Persona。

use crate::anchor::{AnchorProfile, Dimension, Kink, KinkRole};
use crate::entity::{EntityCard, RoleType};
use crate::error::codes;
use crate::l1::{L1_TAGS, is_known_l1_tag, validate_l1_tags};
use crate::matching::{
    BehaviorTendency, FirstBehavior, IdentityFit, InnerEvent, InnerInitialInput, LikingTier,
    MatchConfig, PreMeeting, QualityDefaults, ReactionType, match_pair, match_pair_symmetric_input,
    score_one,
};
use crate::persona::{Persona, PersonaSnapshot};
use crate::preferences::Preferences;
use crate::track::{
    KNOWN_TRIGGER_CARDS, RelationshipQuality, RelationshipStage, RelationshipTrack,
    ReturnConditions, is_known_trigger_card,
};
use std::fs;
use world_core::Json;
use world_core::json::parse_str;

fn fixture(rel: &str) -> Json {
    let path = format!(
        "{}/../../../spec/fixtures/{rel}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取夹具 {path} 失败：{e}"));
    parse_str(&text).unwrap_or_else(|e| panic!("解析夹具 {path} 失败：{e}"))
}

fn anchor_json(
    l1: &[&str],
    kinks: &[(&str, u8, &str)],
    genitals_details: Option<&str>,
) -> AnchorProfile {
    let mut profile = AnchorProfile {
        l1_tags: l1.iter().map(|s| s.to_string()).collect(),
        ..AnchorProfile::default()
    };
    profile.kinks = kinks
        .iter()
        .map(|(name, weight, role)| {
            let mut k = Kink::new(name, *weight, KinkRole::parse(Some(role)).unwrap()).unwrap();
            k.notes = None;
            k
        })
        .collect();
    if let Some(details) = genitals_details {
        profile.genitals = Dimension {
            tags: Vec::new(),
            details: Some(details.to_string()),
            extra: Default::default(),
        };
    }
    profile.validate().unwrap();
    profile
}

fn profile_prefs(want: &[&str], bonus: &[&str], exclude: &[&str]) -> Preferences {
    Preferences {
        want_l1: want.iter().map(|s| s.to_string()).collect(),
        bonus: bonus.iter().map(|s| s.to_string()).collect(),
        exclude: exclude.iter().map(|s| s.to_string()).collect(),
        ..Preferences::default()
    }
}

fn card_with(
    name: &str,
    age: u32,
    l1: &[&str],
    kinks: &[(&str, u8, &str)],
    prefs: Option<Preferences>,
) -> EntityCard {
    let mut card = EntityCard::new_minimal(RoleType::Character, name, age).unwrap();
    let has_anchor = !l1.is_empty() || !kinks.is_empty() || prefs.is_some();
    if has_anchor {
        card.anchor = Some(anchor_json(l1, kinks, None));
    }
    card.preferences = prefs;
    card.validate().unwrap();
    card
}

// ---------- 1. 最小创建与年龄门禁 ----------

#[test]
fn minimal_creation_name_and_age_only() {
    let card = EntityCard::new_minimal(RoleType::Character, "  白露  ", 24).unwrap();
    assert_eq!(card.name(), "白露");
    assert_eq!(card.age(), Some(24));
    assert_eq!(card.role_type(), RoleType::Character);
    assert!(card.sections.is_empty());
    assert!(card.anchor.is_none());
    assert!(card.preferences.is_none());
    assert!(card.tags().is_empty());
    assert!(card.extra.is_empty());
    assert!(card.extra_notes.is_none());
    card.validate().unwrap();

    let persona = Persona::new_minimal("p-1", "旅人甲", 24).unwrap();
    assert_eq!(persona.persona_id, "p-1");
    assert_eq!(persona.card.name(), "旅人甲");
    assert_eq!(persona.card.role_type(), RoleType::Player);
    assert!(persona.private_fields.is_empty());
    assert!(persona.world_overrides.is_empty());
    persona.validate().unwrap();

    // 空姓名拒绝
    let err = EntityCard::new_minimal(RoleType::Npc, "   ", 30).unwrap_err();
    assert_eq!(err.code(), codes::EMPTY_NAME);
    let err = Persona::new_minimal("p-2", "", 30).unwrap_err();
    assert_eq!(err.code(), codes::EMPTY_NAME);
    let err = Persona::new_minimal("  ", "甲", 30).unwrap_err();
    assert_eq!(err.code(), codes::INVALID_PERSONA);
    // 不合理年龄
    let err = EntityCard::new_minimal(RoleType::Player, "甲", 100_001).unwrap_err();
    assert_eq!(err.code(), codes::INVALID_AGE);
}

#[test]
fn default_player_is_minimal_and_non_intimate() {
    let player = EntityCard::default_player();
    assert_eq!(player.role_type(), RoleType::Player);
    assert!(!player.name().is_empty());
    assert_eq!(player.age(), None);
    assert!(!player.has_intimate_content());
    assert!(player.anchor.is_none());
    assert!(player.preferences.is_none());
    player.validate().unwrap();
    let json = player.to_json();
    assert!(json.get("anchor").is_none());
    assert!(json.get("intimate").is_none());
    assert!(json.get("orientation").is_none());
    assert!(json.get("appearance").is_none());
}

#[test]
fn age_is_optional_and_intimate_fields_are_not_gated() {
    // age = null 可解析（历史导入卡）；亲密字段不再被年龄强制拦截。
    let raw = parse_str(
        r#"{"role_type":"character","identity":{"name":"沈砚","age":null},"anchor":{"genitals":{"details":"描述"},"kinks":[{"name":"绑缚","weight":3,"role":"switch"}]}}"#,
    )
    .unwrap();
    let card = EntityCard::from_json(&raw).unwrap();
    assert_eq!(card.age(), None);
    assert!(card.has_intimate_content());
    card.validate().unwrap();

    // age 自填 17 也不做核验/强制拦截（仅保留数值，不做身份判断）。
    let minor = parse_str(
        r#"{"role_type":"character","identity":{"name":"自填年龄样本","age":17},"anchor":{"genitals":{"details":"描述"}}}"#,
    )
    .unwrap();
    let parsed = EntityCard::from_json(&minor).unwrap();
    assert_eq!(parsed.age(), Some(17));
    parsed.validate().unwrap();

    // 旧 intimate 字段：按兼容归一保留，不再因年龄拒绝。
    let legacy = parse_str(
        r#"{"role_type":"player","identity":{"name":"甲","age":15},"intimate":{"details":"x"}}"#,
    )
    .unwrap();
    let legacy_card = EntityCard::from_json(&legacy).unwrap();
    legacy_card.validate().unwrap();
    let legacy_prefs = parse_str(
        r#"{"role_type":"player","identity":{"name":"甲","age":15},"intimacy_preferences":{"boundaries":["不碰触"]}}"#,
    )
    .unwrap();
    EntityCard::from_json(&legacy_prefs)
        .unwrap()
        .validate()
        .unwrap();

    // 成年 + 亲密照常允许。
    let adult = card_with(
        "成年",
        18,
        &["薄肌", "精瘦"],
        &[("绑缚", 3, "switch")],
        None,
    );
    assert!(adult.has_intimate_content());
    adult.validate().unwrap();
}

#[test]
fn body_profile_is_optional_shared_and_roundtrips() {
    let raw = parse_str(
        r#"{"role_type":"character","identity":{"name":"岩","age":null},"body_profile":{"secondary_sex_characteristics":"肩宽、体毛偏多","genital_anatomy":{"length_cm":15},"reproductive_health":"无手术史","urogenital_health":"偶有久坐不适","sensitivity":["腰侧敏感"]}}"#,
    )
    .unwrap();
    let card = EntityCard::from_json(&raw).unwrap();
    let body = card.body_profile().expect("解析 body_profile");
    assert_eq!(
        body.get("reproductive_health").and_then(Json::as_str),
        Some("无手术史")
    );
    let roundtrip = card.to_json();
    assert_eq!(
        EntityCard::from_json(&roundtrip).unwrap().body_profile(),
        card.body_profile()
    );
    // 缺项不编造：没有 body_profile 的旧卡保持 None。
    let old = EntityCard::from_json(
        &parse_str(r#"{"role_type":"npc","identity":{"name":"旧卡","age":null}}"#).unwrap(),
    )
    .unwrap();
    assert!(old.body_profile().is_none());
    let bad = parse_str(
        r#"{"role_type":"npc","identity":{"name":"坏样本","age":null},"body_profile":"not-object"}"#,
    )
    .unwrap();
    assert_eq!(
        EntityCard::from_json(&bad).unwrap_err().code(),
        codes::VALIDATION
    );
}

// ---------- 2. 锚定 ----------

#[test]
fn l1_tags_table_is_15_and_rules_enforced() {
    assert_eq!(L1_TAGS.len(), 15);
    let expected = [
        "薄肌",
        "肉壮",
        "软白",
        "精瘦",
        "露头",
        "包茎",
        "大龟头",
        "细长",
        "早泄",
        "久战",
        "软着流精",
        "一碰就湿",
        "爱玩马眼",
        "穿刺",
        "注射play",
    ];
    assert_eq!(L1_TAGS, expected);
    for tag in expected {
        assert!(is_known_l1_tag(tag));
    }
    assert!(!is_known_l1_tag("未知标签"));

    // 空 = 未设定，合法
    assert_eq!(validate_l1_tags(&[]).unwrap(), Vec::<String>::new());
    // 1 个：数量不足
    assert_eq!(
        validate_l1_tags(&["薄肌".to_string()]).unwrap_err().code(),
        codes::INVALID_L1_TAG_COUNT
    );
    // 2–4 个合法
    let two = validate_l1_tags(&["薄肌".to_string(), "精瘦".to_string()]).unwrap();
    assert_eq!(two, vec!["薄肌".to_string(), "精瘦".to_string()]);
    let four =
        validate_l1_tags(&["薄肌".into(), "精瘦".into(), "露头".into(), "久战".into()]).unwrap();
    assert_eq!(four.len(), 4);
    // 5 个：数量超限
    assert_eq!(
        validate_l1_tags(&[
            "薄肌".into(),
            "精瘦".into(),
            "露头".into(),
            "久战".into(),
            "穿刺".into()
        ])
        .unwrap_err()
        .code(),
        codes::INVALID_L1_TAG_COUNT
    );
    // 重复
    assert_eq!(
        validate_l1_tags(&["薄肌".into(), "薄肌".into()])
            .unwrap_err()
            .code(),
        codes::DUPLICATE_L1_TAG
    );
    // 未知
    assert_eq!(
        validate_l1_tags(&["薄肌".into(), "不存在".into()])
            .unwrap_err()
            .code(),
        codes::UNKNOWN_L1_TAG
    );
}

#[test]
fn anchor_kinks_weight_duplicate_and_roundtrip() {
    // weight 越界
    let bad_weight =
        parse_str(r#"{"l1_tags":["薄肌","精瘦"],"kinks":[{"name":"绑缚","weight":6}]}"#).unwrap();
    assert_eq!(
        AnchorProfile::from_json(&bad_weight).unwrap_err().code(),
        codes::INVALID_KINK
    );
    // 空 name
    let bad_name = parse_str(r#"{"kinks":[{"name":"  ","weight":1}]}"#).unwrap();
    assert_eq!(
        AnchorProfile::from_json(&bad_name).unwrap_err().code(),
        codes::INVALID_KINK
    );
    // 同名重复拒绝
    let dup =
        parse_str(r#"{"kinks":[{"name":"绑缚","weight":1},{"name":"绑缚","weight":2}]}"#).unwrap();
    assert_eq!(
        AnchorProfile::from_json(&dup).unwrap_err().code(),
        codes::INVALID_KINK
    );
    // 缺省 role 归一为 switch
    let defaulted = parse_str(r#"{"kinks":[{"name":"绑缚","weight":3}]}"#).unwrap();
    let parsed = AnchorProfile::from_json(&defaulted).unwrap();
    assert_eq!(parsed.kinks[0].role, KinkRole::Switch);
    let back = parsed.to_json();
    assert_eq!(
        back.get("kinks").and_then(Json::as_array).unwrap()[0]
            .get("role")
            .and_then(Json::as_str),
        Some("switch")
    );
    // 往返不丢未知细项
    let rich = parse_str(
        r#"{
            "schema_version":1,
            "l1_tags":["薄肌","久战"],
            "face":{"tags":["清冷"],"details":"眉骨清晰","extra_note":"手写细项"},
            "body":{"details":"腰线利落"},
            "posture":{"tags":["松弛"]},
            "genitals":{"details":"未设定"},
            "tension":{"details":"压得住"},
            "ability":{"details":"耐力好"},
            "kinks":[{"name":"绑缚","weight":4,"role":"giver","notes":"偏好主导","custom":"保留"}],
            "free_text":"自由补充",
            "custom_top":"顶层未知"
        }"#,
    )
    .unwrap();
    let profile = AnchorProfile::from_json(&rich).unwrap();
    let round = AnchorProfile::from_json(&profile.to_json()).unwrap();
    assert_eq!(profile, round);
    let out = profile.to_json();
    assert!(out.get("orientation").is_none());
    assert_eq!(
        out.get("face")
            .and_then(|f| f.get("extra_note"))
            .and_then(Json::as_str),
        Some("手写细项")
    );
    assert_eq!(
        out.get("custom_top").and_then(Json::as_str),
        Some("顶层未知")
    );
    assert_eq!(
        out.get("kinks").and_then(Json::as_array).unwrap()[0]
            .get("custom")
            .and_then(Json::as_str),
        Some("保留")
    );
}

#[test]
fn m0_anchor_fixture_still_valid_without_l1_tags() {
    let raw = fixture("anchor.v1.json");
    let anchor = AnchorProfile::from_json(&raw).unwrap();
    assert!(anchor.l1_tags.is_empty());
    assert_eq!(anchor.kinks.len(), 2);
    assert!(anchor.kinks.iter().all(|k| k.role == KinkRole::Switch));
    anchor.validate().unwrap();
}

#[test]
fn legacy_fields_normalize_without_silent_loss_and_no_orientation() {
    let raw = parse_str(
        r#"{
            "role_type":"player",
            "identity":{"name":"林夏","age":28,"orientation":"异性偏自由"},
            "intimate":{"genitals":"旧分区原文"},
            "intimacy_preferences":{
                "boundaries":["不碰触颈部"],
                "limits":["全程同意"],
                "kinks":[{"name":"绑缚","role":"receiver","intensity":"high"}],
                "turn_ons":["低沉嗓音"]
            },
            "orientation":"男",
            "extra_notes":"已有备注"
        }"#,
    )
    .unwrap();
    let (card, report) = EntityCard::from_json_with_report(&raw).unwrap();
    // orientation 不进类型/序列化，不转枚举
    let out = card.to_json();
    assert!(out.get("orientation").is_none());
    assert!(out.get("identity").unwrap().get("orientation").is_none());
    assert!(!out.to_json_string().contains("\"orientation\":\"男\""));
    // 原文进自由文本
    let notes = card.extra_notes.clone().unwrap();
    assert!(notes.contains("已有备注"));
    assert!(notes.contains("男"));
    // orientation 文本不参与匹配：偏好与锚定都没有该标签
    let prefs = card.preferences().unwrap();
    assert!(prefs.want_l1.is_empty());
    // intimate 归一到 anchor 且原文保留、按亲密做年龄门禁
    let anchor = card.anchor().unwrap();
    assert!(anchor.extra.contains_key("legacy_intimate_raw"));
    // intimacy_preferences 归一到 preferences
    assert!(prefs.boundaries.contains(&"不碰触颈部".to_string()));
    assert!(prefs.limits.contains(&"全程同意".to_string()));
    assert!(prefs.extra.contains_key("legacy_intimacy_preferences"));
    // kinks 归一：intensity high → 5，role receiver
    let kink = &anchor.kinks[0];
    assert_eq!(kink.name, "绑缚");
    assert_eq!(kink.weight, 5);
    assert_eq!(kink.role, KinkRole::Receiver);
    // 归一报告 code 稳定
    let report_json = report.to_json();
    let codes_found: Vec<&str> = report_json
        .get("notes")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(|n| n.get("code").and_then(Json::as_str))
        .collect();
    assert!(codes_found.contains(&"ORIENTATION_AS_FREE_TEXT"));
    assert!(codes_found.contains(&"LEGACY_INTIMATE_NORMALIZED"));
    assert!(codes_found.contains(&"LEGACY_INTIMACY_PREFERENCES_NORMALIZED"));

    // 往返稳定
    let round = EntityCard::from_json(&card.to_json()).unwrap();
    assert_eq!(round.anchor, card.anchor);
    assert_eq!(round.preferences, card.preferences);
}

#[test]
fn preferences_validate_tags_and_keep_boundaries() {
    let bad = parse_str(r#"{"want_l1":["未知"]}"#).unwrap();
    assert_eq!(
        Preferences::from_json(&bad).unwrap_err().code(),
        codes::UNKNOWN_L1_TAG
    );
    let ok = parse_str(
        r#"{"want_l1":["薄肌","薄肌","久战"],"bonus":["穿刺"],"exclude":["早泄"],"boundaries":["不碰触颈部"],"limits":["全程同意"],"free_text":"备注"}"#,
    )
    .unwrap();
    let prefs = Preferences::from_json(&ok).unwrap();
    assert_eq!(prefs.want_l1, vec!["薄肌".to_string(), "久战".to_string()]);
    assert_eq!(prefs.boundaries, vec!["不碰触颈部".to_string()]);
    assert_eq!(prefs.limits, vec!["全程同意".to_string()]);
    let round = Preferences::from_json(&prefs.to_json()).unwrap();
    assert_eq!(prefs, round);
}

// ---------- 3. 公式与双向匹配 ----------

fn want_counts_case(target_tags: &[&str]) -> u32 {
    let cfg = MatchConfig::default();
    let source = card_with(
        "甲",
        25,
        &[],
        &[],
        Some(profile_prefs(
            &["薄肌", "肉壮", "软白", "精瘦", "露头"],
            &[],
            &[],
        )),
    );
    let target = card_with("乙", 25, target_tags, &[], None);
    score_one(&source, &target, InnerInitialInput::default(), &cfg).body_attraction
}

#[test]
fn want_hits_score_15_30_60_60() {
    // 1 个 want 命中 = 15（目标需 2–4 个合法 L1，所以其余用非 want 标签填充）
    assert_eq!(want_counts_case(&["薄肌", "早泄"]), 15);
    // 2 个命中 = 30
    assert_eq!(want_counts_case(&["薄肌", "肉壮"]), 30);
    // 4 个命中 = 60
    assert_eq!(want_counts_case(&["薄肌", "肉壮", "软白", "精瘦"]), 60);
    // 5 个命中场景：目标 L1 上限 4，直接构造 5 个绕过 validate 验证封顶
    let cfg = MatchConfig::default();
    let source = card_with(
        "甲",
        25,
        &[],
        &[],
        Some(profile_prefs(
            &["薄肌", "肉壮", "软白", "精瘦", "露头"],
            &[],
            &[],
        )),
    );
    let mut target = card_with("乙", 25, &["薄肌", "肉壮", "软白", "精瘦"], &[], None);
    target
        .anchor
        .as_mut()
        .unwrap()
        .l1_tags
        .push("露头".to_string());
    let score = score_one(&source, &target, InnerInitialInput::default(), &cfg);
    assert_eq!(score.body_attraction, 60);
    assert_eq!(score.want_hits.len(), 5);
}

#[test]
fn exclude_zeroes_body_but_keeps_kink_and_inner() {
    let cfg = MatchConfig::default();
    let source = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 4, "giver")],
        Some(profile_prefs(&["薄肌", "久战"], &[], &["久战"])),
    );
    let target = card_with("乙", 25, &["薄肌", "久战"], &[("绑缚", 3, "switch")], None);
    let input = InnerInitialInput {
        pre_meeting: PreMeeting::Know,
        first_behavior: FirstBehavior::Confident,
        identity_fit: IdentityFit::Fit,
    };
    let score = score_one(&source, &target, input, &cfg);
    assert!(score.exclude_hit);
    assert_eq!(score.exclude_hits, vec!["久战".to_string()]);
    assert_eq!(score.body_attraction, 0);
    // 性癖吻合照常：min(4,3)=3 ×5 = 15
    assert_eq!(score.kink_fit, 15);
    // 内在初印象照常：5+5+5 = 15
    assert_eq!(score.inner_initial, 15);
    assert_eq!(score.physical_total, 15);
    assert_eq!(score.inner_score, 15);
    assert_eq!(score.base_liking, 30);
}

#[test]
fn kink_fit_min_weight_and_role_direction() {
    let cfg = MatchConfig::default();
    // 方向相反（giver vs receiver）不计
    let a = card_with("甲", 25, &["薄肌", "久战"], &[("绑缚", 4, "giver")], None);
    let b = card_with(
        "乙",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 5, "receiver")],
        None,
    );
    let s = score_one(&a, &b, InnerInitialInput::default(), &cfg);
    assert_eq!(s.kink_fit, 0);
    // 任一方 switch 兼容：min(4,5)=4 ×5 = 20
    let b2 = card_with("乙", 25, &["薄肌", "久战"], &[("绑缚", 5, "switch")], None);
    let s2 = score_one(&a, &b2, InnerInitialInput::default(), &cfg);
    assert_eq!(s2.kink_fit, 20);
    // 同向兼容：min(3,5)=3 ×5 = 15
    let a3 = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 3, "receiver")],
        None,
    );
    let s3 = score_one(&a3, &b2, InnerInitialInput::default(), &cfg);
    assert_eq!(s3.kink_fit, 15);
    // 多项累加 ×5 封顶 25：min 累加 7 → 35 → 25
    let a4 = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[
            ("绑缚", 4, "switch"),
            ("露出", 3, "switch"),
            ("指令", 2, "switch"),
        ],
        None,
    );
    let b4 = card_with(
        "乙",
        25,
        &["薄肌", "久战"],
        &[
            ("绑缚", 5, "switch"),
            ("露出", 5, "switch"),
            ("指令", 5, "switch"),
        ],
        None,
    );
    let s4 = score_one(&a4, &b4, InnerInitialInput::default(), &cfg);
    assert_eq!(s4.kink_fit, 25);
    // 权重 0 不计
    let a0 = card_with("甲", 25, &["薄肌", "久战"], &[("绑缚", 0, "switch")], None);
    let s0 = score_one(&a0, &b4, InnerInitialInput::default(), &cfg);
    assert_eq!(s0.kink_fit, 0);
    // 缺失 anchor/kinks 为 0 不报错
    let plain = EntityCard::new_minimal(RoleType::Character, "路人", 30).unwrap();
    let s_plain = score_one(&plain, &b4, InnerInitialInput::default(), &cfg);
    assert_eq!(s_plain.kink_fit, 0);
    assert_eq!(s_plain.body_attraction, 0);
}

#[test]
fn inner_initial_tables_and_boundaries() {
    let cfg = MatchConfig::default();
    let source = EntityCard::new_minimal(RoleType::Player, "甲", 25).unwrap();
    let target = EntityCard::new_minimal(RoleType::Character, "乙", 25).unwrap();
    // 最低 0
    let low = InnerInitialInput {
        pre_meeting: PreMeeting::None,
        first_behavior: FirstBehavior::Neutral,
        identity_fit: IdentityFit::Neutral,
    };
    let s_low = score_one(&source, &target, low, &cfg);
    assert_eq!(s_low.inner_initial, 0);
    assert_eq!(s_low.inner_breakdown.pre_meeting, 0);
    // 最高 15
    let high = InnerInitialInput {
        pre_meeting: PreMeeting::Know,
        first_behavior: FirstBehavior::Confident,
        identity_fit: IdentityFit::Fit,
    };
    let s_high = score_one(&source, &target, high, &cfg);
    assert_eq!(s_high.inner_initial, 15);
    assert_eq!(s_high.inner_score, 15);
    assert_eq!(s_high.physical_total, 0);
    assert_eq!(s_high.base_liking, 15);
    // 表里枚举取值
    assert_eq!(cfg.pre_meeting_scores.get("heard_of").copied(), Some(3));
    assert_eq!(cfg.first_behavior_scores.get("polite").copied(), Some(4));
    assert_eq!(cfg.first_behavior_scores.get("rude").copied(), Some(0));
    assert_eq!(cfg.first_behavior_scores.get("awkward").copied(), Some(1));
    assert_eq!(cfg.identity_fit_scores.get("contrast").copied(), Some(3));
    // 非法枚举字符串拒绝
    assert!(PreMeeting::parse("xx").is_err());
    assert!(FirstBehavior::parse("xx").is_err());
    assert!(IdentityFit::parse("xx").is_err());
}

#[test]
fn dual_lines_independent_and_inner_update_bounds() {
    let cfg = MatchConfig::default();
    let source = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 3, "switch")],
        Some(profile_prefs(&["薄肌", "久战"], &[], &[])),
    );
    let target = card_with("乙", 25, &["薄肌", "久战"], &[("绑缚", 3, "switch")], None);
    let input = InnerInitialInput::default();
    let mut score = score_one(&source, &target, input, &cfg);
    // 身体线：30 + 15 = 45；内在线 0
    assert_eq!(score.physical_total, 45);
    assert_eq!(score.inner_score, 0);
    assert_eq!(score.base_liking, 45);
    // 身体分不因内在分升高而改变；内在分不因身体高而自动增加
    assert_eq!(score.update_inner(InnerEvent::SharedExperience, &cfg), 6);
    assert_eq!(score.physical_total, 45);
    assert_eq!(score.inner_score, 6);
    assert_eq!(score.base_liking, 51);
    // 天花板截断 85
    for _ in 0..40 {
        score.update_inner(InnerEvent::ValuesAligned, &cfg);
    }
    assert_eq!(score.inner_score, 85);
    assert_eq!(score.physical_total, 45);
    assert_eq!(score.base_liking, 100);
    // 下限截断 0
    for _ in 0..40 {
        score.update_inner(InnerEvent::LieExposed, &cfg);
    }
    assert_eq!(score.inner_score, 0);
    assert_eq!(score.physical_total, 45);
    assert_eq!(score.base_liking, 45);
    // 事件表方向：套路/当众难堪下降
    let mut s2 = score_one(&source, &target, input, &cfg);
    s2.apply_inner_delta(60, &cfg);
    assert_eq!(s2.inner_score, 60);
    assert_eq!(s2.update_inner(InnerEvent::ManipulationExposed, &cfg), 48);
    assert_eq!(s2.update_inner(InnerEvent::PublicEmbarrassment, &cfg), 40);
    assert_eq!(s2.update_inner(InnerEvent::LieExposed, &cfg), 30);
}

#[test]
fn tiers_boundaries_match_spec() {
    assert_eq!(LikingTier::from_score(0), LikingTier::ExcludedNoInner);
    assert_eq!(LikingTier::from_score(9), LikingTier::ExcludedNoInner);
    assert_eq!(LikingTier::from_score(10), LikingTier::SlightlyAverse);
    assert_eq!(LikingTier::from_score(24), LikingTier::SlightlyAverse);
    assert_eq!(LikingTier::from_score(25), LikingTier::Indifferent);
    assert_eq!(LikingTier::from_score(44), LikingTier::Indifferent);
    assert_eq!(LikingTier::from_score(45), LikingTier::NeutralNoInitiative);
    assert_eq!(LikingTier::from_score(64), LikingTier::NeutralNoInitiative);
    assert_eq!(LikingTier::from_score(65), LikingTier::InterestedReserved);
    assert_eq!(LikingTier::from_score(84), LikingTier::InterestedReserved);
    assert_eq!(LikingTier::from_score(85), LikingTier::WantsImmediately);
    assert_eq!(LikingTier::from_score(100), LikingTier::WantsImmediately);
    assert_eq!(LikingTier::WantsImmediately.label(), "一见就想要");
    assert_eq!(LikingTier::ExcludedNoInner.label(), "排除命中且无内在加分");
}

#[test]
fn reaction_four_types_locked() {
    let cfg = MatchConfig::default();
    // 身体高+内在低 = 工具型
    let tool = ReactionType::classify(true, false);
    assert_eq!(tool, ReactionType::Tool);
    assert_eq!(tool.label(), "工具型");
    // 双高 = 痴迷型
    let obsessive = ReactionType::classify(true, true);
    assert_eq!(obsessive, ReactionType::Obsessive);
    assert_eq!(obsessive.label(), "痴迷型");
    // 双低 = 无视型
    let ignore = ReactionType::classify(false, false);
    assert_eq!(ignore, ReactionType::Ignore);
    assert_eq!(ignore.label(), "无视型");
    // 身体低+内在高 = 慢热型
    let slow = ReactionType::classify(false, true);
    assert_eq!(slow, ReactionType::SlowBurn);
    assert_eq!(slow.label(), "慢热型");

    // 走完整 score 流程验证阈值默认值（physical_high=45, inner_high=30）
    let source = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 3, "switch")],
        Some(profile_prefs(&["薄肌", "久战"], &[], &[])),
    );
    let target = card_with("乙", 25, &["薄肌", "久战"], &[("绑缚", 3, "switch")], None);
    let mut score = score_one(&source, &target, InnerInitialInput::default(), &cfg);
    assert_eq!(score.physical_total, 45);
    assert_eq!(score.inner_score, 0);
    assert_eq!(score.reaction, ReactionType::Tool);
    assert_eq!(score.tendency, BehaviorTendency::Approach);
    // inner 升到 30 → 痴迷型
    score.apply_inner_delta(30, &cfg);
    assert_eq!(score.inner_score, 30);
    assert_eq!(score.reaction, ReactionType::Obsessive);
    // 低身体线 + 高内在 = 慢热型
    let low_source = EntityCard::new_minimal(RoleType::Player, "丙", 25).unwrap();
    let mut slow_score = score_one(&low_source, &target, InnerInitialInput::default(), &cfg);
    slow_score.apply_inner_delta(30, &cfg);
    assert_eq!(slow_score.physical_total, 0);
    assert_eq!(slow_score.reaction, ReactionType::SlowBurn);
    assert_eq!(slow_score.tendency, BehaviorTendency::SlowWarm);
    // 双低 = 无视型
    let low_score = score_one(&low_source, &target, InnerInitialInput::default(), &cfg);
    assert_eq!(low_score.reaction, ReactionType::Ignore);
    assert_eq!(low_score.tendency, BehaviorTendency::Avoid);
}

#[test]
fn bonus_is_independent_and_never_breaks_cap() {
    let cfg = MatchConfig::default();
    let source = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[],
        Some(profile_prefs(
            &["薄肌", "肉壮", "软白", "精瘦"],
            &["久战", "薄肌"],
            &[],
        )),
    );
    let target = card_with("乙", 25, &["薄肌", "肉壮", "软白", "精瘦"], &[], None);
    let _ = &source;
    // 目标需含 bonus 的 久战 才能命中，用 3 个 want + 1 个 bonus 验证
    let target2 = card_with("乙", 25, &["薄肌", "肉壮", "软白", "久战"], &[], None);
    let s = score_one(&source, &target2, InnerInitialInput::default(), &cfg);
    assert_eq!(s.want_hits.len(), 3);
    assert_eq!(s.body_attraction, 45);
    assert_eq!(s.bonus_hits, vec!["薄肌".to_string(), "久战".to_string()]);
    // bonus 命中不进基础公式：body 仍只由 want 决定，且 ≤ 60
    assert!(s.body_attraction <= 60);
    // 4 个 want + bonus 同时命中：body=60 封顶
    let source_full = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[],
        Some(profile_prefs(
            &["薄肌", "肉壮", "软白", "精瘦"],
            &["薄肌", "肉壮", "软白", "精瘦"],
            &[],
        )),
    );
    let s_full = score_one(&source_full, &target, InnerInitialInput::default(), &cfg);
    assert_eq!(s_full.body_attraction, 60);
    assert_eq!(s_full.bonus_hits.len(), 4);
    assert!(s_full.base_liking <= 100);
    // to_json 暴露 bonus_hits 独立信号
    let json = s_full.to_json();
    assert_eq!(
        json.get("bonus_hits")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(4)
    );
}

#[test]
fn dual_match_can_be_asymmetric_and_tolerates_missing_fields() {
    let cfg = MatchConfig::default();
    let a = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[("绑缚", 4, "giver")],
        Some(profile_prefs(&["薄肌", "久战"], &[], &[])),
    );
    let b = card_with(
        "乙",
        25,
        &["早泄", "穿刺"],
        &[("绑缚", 4, "receiver")],
        Some(profile_prefs(&["薄肌"], &[], &[])),
    );
    let view = InnerInitialInput {
        pre_meeting: PreMeeting::Know,
        first_behavior: FirstBehavior::Confident,
        identity_fit: IdentityFit::Fit,
    };
    let dual = match_pair(&a, &b, view, InnerInitialInput::default(), &cfg);
    // a→b：want 命中 0（薄肌/久战 不在目标早泄/穿刺里），kink 方向相反 0，内在 15 → 15
    assert_eq!(dual.a_to_b.body_attraction, 0);
    assert_eq!(dual.a_to_b.kink_fit, 0);
    assert_eq!(dual.a_to_b.inner_initial, 15);
    assert_eq!(dual.a_to_b.base_liking, 15);
    // b→a：want 薄肌 命中 a 的薄肌 → 15，kink 方向相反 0，内在 0 → 15
    assert_eq!(dual.b_to_a.body_attraction, 15);
    assert_eq!(dual.b_to_a.inner_initial, 0);
    assert_eq!(dual.b_to_a.base_liking, 15);
    // 另一组明显不对称
    let c = card_with(
        "丙",
        25,
        &["薄肌", "久战"],
        &[],
        Some(profile_prefs(&["薄肌", "久战"], &[], &[])),
    );
    let d = card_with("丁", 25, &["早泄", "穿刺"], &[], None);
    let dual2 = match_pair_symmetric_input(&c, &d, view, &cfg);
    assert_eq!(dual2.a_to_b.body_attraction, 0);
    assert_eq!(dual2.b_to_a.body_attraction, 0);
    let dual3 = match_pair_symmetric_input(&d, &c, view, &cfg);
    assert_eq!(dual3.a_to_b.inner_initial, 15);

    // 缺失 anchor/preferences 的中性结果不崩溃
    let plain_a = EntityCard::default_player();
    let plain_b = EntityCard::new_minimal(RoleType::Npc, "路人", 40).unwrap();
    let neutral =
        match_pair_symmetric_input(&plain_a, &plain_b, InnerInitialInput::default(), &cfg);
    assert_eq!(neutral.a_to_b.base_liking, 0);
    assert_eq!(neutral.b_to_a.base_liking, 0);
    assert_eq!(neutral.a_to_b.physical_total, 0);
    // 配置可序列化往返
    let cfg_round = MatchConfig::from_json(&cfg.to_json()).unwrap();
    assert_eq!(cfg, cfg_round);
    // 自定义可调
    let custom = MatchConfig {
        per_want_hit: 10,
        ..MatchConfig::default()
    };
    let src = card_with(
        "甲",
        25,
        &["薄肌", "久战"],
        &[],
        Some(profile_prefs(&["薄肌"], &[], &[])),
    );
    let tgt = card_with("乙", 25, &["薄肌", "久战"], &[], None);
    assert_eq!(
        score_one(&src, &tgt, InnerInitialInput::default(), &custom).body_attraction,
        10
    );
}

// ---------- 4. 关系轨迹 ----------

fn track_at(stage: RelationshipStage) -> RelationshipTrack {
    let mut t = RelationshipTrack::new("p-1", "npc-1").unwrap();
    t.stage = stage;
    t
}

fn cond_default() -> ReturnConditions {
    ReturnConditions::default()
}

#[test]
fn linear_progression_writes_history() {
    let cfg = MatchConfig::default();
    let mut t = RelationshipTrack::new("p-1", "npc-1").unwrap();
    let c = cond_default();
    t.advance_to(RelationshipStage::Stage(1), None, Some("m1"), &c, &cfg)
        .unwrap();
    t.advance_to(RelationshipStage::Stage(2), None, Some("m2"), &c, &cfg)
        .unwrap();
    t.advance_to(RelationshipStage::Stage(3), None, None, &c, &cfg)
        .unwrap();
    assert_eq!(t.stage, RelationshipStage::Stage(3));
    assert_eq!(t.event_history.len(), 3);
    assert_eq!(t.event_history[0].from_stage, RelationshipStage::Stage(0));
    assert_eq!(t.event_history[0].to_stage, RelationshipStage::Stage(1));
    assert_eq!(t.event_history[0].at_message_id.as_deref(), Some("m1"));
    // 不允许跳级 0→2
    let err = t
        .advance_to(RelationshipStage::Stage(5), None, None, &c, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::INVALID_STAGE_TRANSITION);
    assert_eq!(t.stage, RelationshipStage::Stage(3));
}

#[test]
fn stage_3_to_4_requires_trigger_card_and_cooldown() {
    let cfg = MatchConfig::default();
    let c = cond_default();
    // 缺触发牌拒绝
    let mut t = track_at(RelationshipStage::Stage(3));
    let err = t
        .advance_to(RelationshipStage::Stage(4), None, None, &c, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::TRIGGER_CARD_REQUIRED);
    assert_eq!(t.stage, RelationshipStage::Stage(3));
    assert!(t.event_history.is_empty());
    let err = t
        .advance_to(RelationshipStage::Stage(4), Some("   "), None, &c, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::TRIGGER_CARD_REQUIRED);
    // 六类已知触发牌常量
    assert_eq!(KNOWN_TRIGGER_CARDS.len(), 6);
    for card in KNOWN_TRIGGER_CARDS {
        assert!(is_known_trigger_card(card));
    }
    assert!(!is_known_trigger_card("自定义牌"));
    // 已知触发牌成功，写 trigger_card、冷却默认 2、历史
    t.advance_to(
        RelationshipStage::Stage(4),
        Some("喝醉"),
        Some("msg-9"),
        &c,
        &cfg,
    )
    .unwrap();
    assert_eq!(t.stage, RelationshipStage::Stage(4));
    assert_eq!(t.trigger_card, "喝醉");
    assert_eq!(t.cooldown, 2);
    assert_eq!(t.event_history.len(), 1);
    assert_eq!(t.event_history[0].trigger, "喝醉");
    // 自定义非空触发牌也允许
    let mut t2 = track_at(RelationshipStage::Stage(3));
    t2.advance_to(
        RelationshipStage::Stage(4),
        Some("雨夜同伞"),
        None,
        &c,
        &cfg,
    )
    .unwrap();
    assert_eq!(t2.stage, RelationshipStage::Stage(4));
    assert_eq!(t2.trigger_card, "雨夜同伞");
    // 冷却拦截：冷却 >0 时 3→4 拒绝
    let mut t3 = track_at(RelationshipStage::Stage(3));
    t3.cooldown = 2;
    let err = t3
        .advance_to(RelationshipStage::Stage(4), Some("喝醉"), None, &c, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::COOLDOWN_ACTIVE);
    assert_eq!(t3.stage, RelationshipStage::Stage(3));
    assert_eq!(t3.cooldown, 2);
    assert!(t3.event_history.is_empty());
    // advance_turn 递减到 0
    assert_eq!(t3.advance_turn(), 1);
    assert_eq!(t3.advance_turn(), 0);
    assert_eq!(t3.advance_turn(), 0);
    t3.advance_to(RelationshipStage::Stage(4), Some("喝醉"), None, &c, &cfg)
        .unwrap();
    assert_eq!(t3.stage, RelationshipStage::Stage(4));
}

#[test]
fn stage_4_is_irreversible() {
    let cfg = MatchConfig::default();
    let c = cond_default();
    for stage in [
        RelationshipStage::Stage(4),
        RelationshipStage::Stage(5),
        RelationshipStage::Stage(6),
        RelationshipStage::Ghost4p,
    ] {
        for target in [
            RelationshipStage::Stage(0),
            RelationshipStage::Stage(1),
            RelationshipStage::Stage(2),
            RelationshipStage::Stage(3),
        ] {
            let mut t = track_at(stage);
            t.event_history.push(crate::track::TrackEvent {
                at_message_id: None,
                from_stage: RelationshipStage::Stage(3),
                to_stage: stage,
                trigger: "x".to_string(),
                extra: Default::default(),
            });
            let before = t.clone();
            let err = t
                .advance_to(target, Some("退回"), Some("m1"), &c, &cfg)
                .unwrap_err();
            assert_eq!(err.code(), codes::IRREVERSIBLE_STAGE_4);
            assert_eq!(t, before, "失败不得改任何字段");
        }
    }
}

#[test]
fn stage_4_5_6_x_transitions() {
    let cfg = MatchConfig::default();
    let c = cond_default();
    // 4→5
    let mut t = track_at(RelationshipStage::Stage(4));
    t.advance_to(
        RelationshipStage::Stage(5),
        Some("尴尬期"),
        Some("m"),
        &c,
        &cfg,
    )
    .unwrap();
    assert_eq!(t.stage, RelationshipStage::Stage(5));
    assert_eq!(t.event_history.len(), 1);
    // 5→6
    t.advance_to(
        RelationshipStage::Stage(6),
        Some("事实伴侣"),
        None,
        &c,
        &cfg,
    )
    .unwrap();
    assert_eq!(t.stage, RelationshipStage::Stage(6));
    // 6→X
    t.advance_to(RelationshipStage::X, Some("崩掉"), None, &c, &cfg)
        .unwrap();
    assert_eq!(t.stage, RelationshipStage::X);
    assert_eq!(t.event_history.len(), 3);
    // 6→5 不合法
    let mut t6 = track_at(RelationshipStage::Stage(6));
    let err = t6
        .advance_to(RelationshipStage::Stage(5), None, None, &c, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::INVALID_STAGE_TRANSITION);
    let before = t6.clone();
    assert_eq!(t6, before);
    // 4→X
    let mut t4 = track_at(RelationshipStage::Stage(4));
    t4.advance_to(RelationshipStage::X, Some("崩掉"), None, &c, &cfg)
        .unwrap();
    assert_eq!(t4.stage, RelationshipStage::X);
    // 5→X
    let mut t5 = track_at(RelationshipStage::Stage(5));
    t5.advance_to(RelationshipStage::X, None, None, &c, &cfg)
        .unwrap();
    assert_eq!(t5.stage, RelationshipStage::X);
}

#[test]
fn x_to_ghost_requires_three_conditions() {
    let cfg = MatchConfig::default();
    // 缺任一条件拒绝
    let cases = [
        ReturnConditions::new(59, true, true),
        ReturnConditions::new(60, false, true),
        ReturnConditions::new(60, true, false),
        ReturnConditions::new(80, false, false),
    ];
    for cond in cases {
        let mut t = track_at(RelationshipStage::X);
        let before = t.clone();
        let err = t
            .advance_to(RelationshipStage::Ghost4p, None, None, &cond, &cfg)
            .unwrap_err();
        assert_eq!(err.code(), codes::RETURN_CONDITIONS_NOT_MET);
        assert_eq!(t, before, "失败不得改任何字段");
    }
    // 三条件全满足通过
    let cond = ReturnConditions::new(60, true, true);
    let mut t = track_at(RelationshipStage::X);
    t.advance_to(RelationshipStage::Ghost4p, None, Some("m7"), &cond, &cfg)
        .unwrap();
    assert_eq!(t.stage, RelationshipStage::Ghost4p);
    assert_eq!(t.cooldown, 2);
    assert_eq!(t.event_history.len(), 1);
    // 冷却 Active 拦截
    t.cooldown = 1;
    let mut t_cool = track_at(RelationshipStage::X);
    t_cool.cooldown = 1;
    let err = t_cool
        .advance_to(RelationshipStage::Ghost4p, None, None, &cond, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::COOLDOWN_ACTIVE);
    // X 不能直接回 5，也不能直接回 4
    let mut tx = track_at(RelationshipStage::X);
    let err = tx
        .advance_to(RelationshipStage::Stage(5), None, None, &cond, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::INVALID_STAGE_TRANSITION);
    let err = tx
        .advance_to(RelationshipStage::Stage(4), None, None, &cond, &cfg)
        .unwrap_err();
    assert_eq!(err.code(), codes::INVALID_STAGE_TRANSITION);
    // 4′→5 合法
    let mut tg = track_at(RelationshipStage::Ghost4p);
    tg.advance_to(RelationshipStage::Stage(5), Some("复联"), None, &cond, &cfg)
        .unwrap();
    assert_eq!(tg.stage, RelationshipStage::Stage(5));
    // 4′ 保持不动
    let mut keep = track_at(RelationshipStage::Ghost4p);
    let before = keep.clone();
    keep.advance_to(RelationshipStage::Ghost4p, None, None, &cond, &cfg)
        .unwrap();
    assert_eq!(keep, before);
    // 展示文案 4′ 与 JSON "4p"
    assert_eq!(RelationshipStage::Ghost4p.label(), "4′");
    assert_eq!(RelationshipStage::Ghost4p.to_json().as_str(), Some("4p"));
    assert_eq!(RelationshipStage::X.to_json().as_str(), Some("X"));
    assert_eq!(
        RelationshipStage::from_json(&RelationshipStage::Stage(4).to_json()).unwrap(),
        RelationshipStage::Stage(4)
    );
    assert!(RelationshipStage::from_json(&Json::from("bad")).is_err());
    assert!(RelationshipStage::from_json(&Json::from(7u64)).is_err());
}

#[test]
fn quality_is_independent_of_stage() {
    let cfg = MatchConfig::default();
    let defaults = QualityDefaults::default();
    assert_eq!(defaults.trust, 20);
    assert_eq!(defaults.intimacy, 0);
    assert_eq!(defaults.power_gap, 50);
    assert_eq!(defaults.dependence, 10);
    assert_eq!(defaults.conflict, 10);

    let mut t = track_at(RelationshipStage::Stage(2));
    t.quality = Some(RelationshipQuality::from_config(&cfg));
    let q_before = t.quality.clone();
    // 跳格不改质量
    t.advance_to(
        RelationshipStage::Stage(3),
        None,
        None,
        &cond_default(),
        &cfg,
    )
    .unwrap();
    assert_eq!(t.quality, q_before);
    // 改质量不跳格
    t.quality_mut().unwrap().trust = 90;
    t.quality_mut().unwrap().intimacy = 70;
    assert_eq!(t.stage, RelationshipStage::Stage(3));
    // 越界拒绝
    let mut bad = RelationshipQuality::from_config(&cfg);
    bad.trust = 101;
    assert_eq!(bad.validate().unwrap_err().code(), codes::VALIDATION);
    let bad_json = parse_str(r#"{"trust":120}"#).unwrap();
    assert!(RelationshipQuality::from_json(&bad_json).is_err());
}

#[test]
fn m0_relationship_track_fixture_roundtrip() {
    let raw = fixture("relationship-track.v1.json");
    let track = RelationshipTrack::from_json(&raw).unwrap();
    assert_eq!(track.stage, RelationshipStage::Stage(4));
    assert_eq!(track.trigger_card, "营地共守长夜");
    assert_eq!(track.cooldown, 2);
    assert_eq!(track.event_history.len(), 1);
    assert_eq!(
        track.event_history[0].from_stage,
        RelationshipStage::Stage(3)
    );
    assert_eq!(track.event_history[0].to_stage, RelationshipStage::Stage(4));
    assert_eq!(
        track.event_history[0].at_message_id.as_deref(),
        Some("msg-0007")
    );
    let round = RelationshipTrack::from_json(&track.to_json()).unwrap();
    assert_eq!(track, round);
}

// ---------- 5. 实体卡 / Persona / 快照 ----------

#[test]
fn m0_entity_card_fixture_and_full_sections_roundtrip() {
    let raw = fixture("entity-card.v1.json");
    let card = EntityCard::from_json(&raw).unwrap();
    assert_eq!(card.role_type(), RoleType::Player);
    assert_eq!(card.name(), "林夏");
    assert_eq!(card.age(), Some(28));
    assert!(card.section("appearance").is_some());
    assert!(card.section("psychology").is_some());
    assert!(card.section("dynamic_state").is_some());
    assert!(!card.extra.contains_key("intimate"));
    assert!(card.to_json().get("orientation").is_none());
}

#[test]
fn unknown_top_level_fields_survive_roundtrip() {
    // world-card 导入产物形状：static_layer / source / assets 等未知字段无损
    let raw = parse_str(
        r#"{
            "schema_version":1,
            "role_type":"character",
            "identity":{"name":"白露","age":24},
            "appearance":{"details":"素色长裙"},
            "psychology":{"description":"镇上的药铺学徒","personality":"寡言","scenario":"雨夜借伞"},
            "anchor":{"l1_tags":["薄肌","精瘦"],"face":{"tags":["清冷"]}},
            "preferences":{"want_l1":["薄肌"],"boundaries":["不碰触颈部"]},
            "tags":["角色卡"],
            "static_layer":{"personality":"寡言"},
            "source":{"format":"ccv3","spec_version":"3.0"},
            "assets":[{"name":"char.png","kind":"icon","sha256":"abc","bytes":3}],
            "group_only_greetings":["群聊问候"]
        }"#,
    )
    .unwrap();
    let (card, report) = EntityCard::from_json_with_report(&raw).unwrap();
    assert!(report.notes.is_empty());
    assert_eq!(card.age(), Some(24));
    assert_eq!(
        card.extra
            .get("source")
            .and_then(|s| s.get("format"))
            .and_then(Json::as_str),
        Some("ccv3")
    );
    assert_eq!(
        card.extra
            .get("group_only_greetings")
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(1)
    );
    let out = card.to_json();
    assert_eq!(out.get("source"), raw.get("source"));
    assert_eq!(out.get("static_layer"), raw.get("static_layer"));
    assert_eq!(out.get("assets"), raw.get("assets"));
    assert_eq!(
        out.get("group_only_greetings"),
        raw.get("group_only_greetings")
    );
    assert!(out.get("orientation").is_none());
    // 性格/描述文本不丢
    assert_eq!(
        out.get("psychology")
            .and_then(|p| p.get("description"))
            .and_then(Json::as_str),
        Some("镇上的药铺学徒")
    );
    // 再次解析等价
    let again = EntityCard::from_json(&out).unwrap();
    assert_eq!(again, card);
    // 注意：group_only_greetings 作为未知顶层原样保留
}

#[test]
fn persona_world_overrides_and_cloud_filter() {
    let mut persona = Persona::new_minimal("p-1", "林夏", 28).unwrap();
    let mut obj = match persona.card.to_json() {
        Json::Object(o) => o,
        _ => unreachable!(),
    };
    obj.insert(
        "appearance".to_string(),
        parse_str(r#"{"details":"细眉"}"#).unwrap(),
    );
    obj.insert(
        "anchor".to_string(),
        parse_str(r#"{"l1_tags":["薄肌","精瘦"],"genitals":{"details":"仅本地"}}"#).unwrap(),
    );
    persona.card = EntityCard::from_json(&Json::Object(obj)).unwrap();
    persona.private_fields = vec![
        "card.anchor.genitals".to_string(),
        "card.appearance.details".to_string(),
    ];
    persona.world_overrides.insert(
        "world-a".to_string(),
        parse_str(r#"{"identity":{"age":30},"appearance":{"details":"世界A中的外貌"}}"#).unwrap(),
    );
    persona.validate().unwrap();

    // 缺少覆盖时返回原副本
    let none = persona.resolve_for_world("world-b").unwrap();
    assert_eq!(none, persona);
    // 应用覆盖：返回副本，不改基础 Persona
    let base_before = persona.clone();
    let resolved = persona.resolve_for_world("world-a").unwrap();
    assert_eq!(resolved.card.age(), Some(30));
    assert_eq!(
        resolved
            .card
            .section("appearance")
            .and_then(|a| a.get("details"))
            .and_then(Json::as_str),
        Some("世界A中的外貌")
    );
    assert_eq!(resolved.card.name(), "林夏");
    assert_eq!(
        resolved.card.anchor().unwrap().l1_tags,
        vec!["薄肌", "精瘦"]
    );
    assert_eq!(persona, base_before);

    // 本地序列化保留私密字段
    let local = persona.local_json();
    assert_eq!(
        local
            .get("card")
            .and_then(|c| c.get("anchor"))
            .and_then(|a| a.get("genitals"))
            .and_then(|g| g.get("details"))
            .and_then(Json::as_str),
        Some("仅本地")
    );
    // 云端导出过滤掉 private 路径
    let cloud = persona.export_for_cloud();
    assert!(
        cloud
            .get("card")
            .and_then(|c| c.get("anchor"))
            .and_then(|a| a.get("genitals"))
            .is_none()
    );
    assert!(
        cloud
            .get("card")
            .and_then(|c| c.get("appearance"))
            .and_then(|a| a.get("details"))
            .is_none()
    );
    // 非私密内容保留（l1_tags 仍在）
    assert_eq!(
        cloud
            .get("card")
            .and_then(|c| c.get("anchor"))
            .and_then(|a| a.get("l1_tags"))
            .and_then(Json::as_array)
            .map(|a| a.len()),
        Some(2)
    );
    let cloud_text = cloud.to_json_string();
    assert!(!cloud_text.contains("仅本地"));
    // local_json 仍含私密
    assert!(local.to_json_string().contains("仅本地"));
    // 往返
    let parsed = Persona::from_json(&persona.local_json()).unwrap();
    assert_eq!(parsed, persona);
    assert_eq!(parsed.content_hash(), persona.content_hash());
    // 非法路径
    let mut bad = persona.clone();
    bad.private_fields = vec!["card..anchor".to_string()];
    assert_eq!(bad.validate().unwrap_err().code(), codes::INVALID_PERSONA);
    // 非 Player 不能做 Persona
    let mut wrong = persona.clone();
    wrong.card.role_type = RoleType::Npc;
    assert_eq!(wrong.validate().unwrap_err().code(), codes::INVALID_PERSONA);
    // Persona 不带开场白/问候语字段
    assert!(persona.extra.is_empty());
    assert!(persona.local_json().get("first_mes").is_none());
    assert!(persona.local_json().get("greeting").is_none());
}

#[test]
fn persona_snapshot_is_immutable_and_hash_locked() {
    let persona = Persona::new_minimal("p-9", "旅人", 24).unwrap();
    let snapshot = PersonaSnapshot::from_persona(&persona).unwrap();
    assert_eq!(snapshot.persona_id(), "p-9");
    assert_eq!(snapshot.source_hash(), persona.content_hash());
    assert_eq!(snapshot.content_hash().len(), 64);
    assert!(
        snapshot
            .content_hash()
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
    );

    // 修改/删除“库中”Persona 不影响既有快照
    let mut changed = persona.clone();
    let mut card_json = changed.card.to_json();
    if let Json::Object(o) = &mut card_json {
        o.insert(
            "identity".to_string(),
            parse_str(r#"{"name":"改名","age":30}"#).unwrap(),
        );
    }
    changed.card = EntityCard::from_json(&card_json).unwrap();
    assert_ne!(changed.content_hash(), snapshot.source_hash());
    assert_eq!(snapshot.card().name(), "旅人");
    assert_eq!(snapshot.card().age(), Some(24));

    // 快照往返：哈希校验
    let json = snapshot.to_json();
    let round = PersonaSnapshot::from_json(&json).unwrap();
    assert_eq!(round, snapshot);

    // 篡改快照内容 → 哈希不匹配拒绝
    let mut tampered = json.clone();
    if let Json::Object(o) = &mut tampered {
        let mut inner = o.get("persona").cloned().unwrap();
        if let Json::Object(po) = &mut inner {
            po.insert(
                "card".to_string(),
                parse_str(r#"{"role_type":"player","identity":{"name":"被改","age":99}}"#).unwrap(),
            );
        }
        o.insert("persona".to_string(), inner);
    }
    assert_eq!(
        PersonaSnapshot::from_json(&tampered).unwrap_err().code(),
        codes::VALIDATION
    );
    // 快照哈希确定性
    let snapshot2 = PersonaSnapshot::from_persona(&persona).unwrap();
    assert_eq!(snapshot2.content_hash(), snapshot.content_hash());
}

#[test]
fn body_profile_fixture_parses_and_matches_schema() {
    let raw = fixture("character/body-profile.json");
    let card = EntityCard::from_json(&raw).expect("脱敏体貌夹具应可解析");
    card.validate().unwrap();
    let body = card.body_profile().expect("body_profile 保留");
    assert_eq!(
        body.get("urogenital_health").and_then(Json::as_str),
        Some("久坐后偶有轻微不适")
    );
    assert_eq!(card.age(), None, "年龄仅可选自填");
    assert!(card.to_json().get("body_profile").is_some());
    let schema_dir = format!("{}/../../../spec/schema", env!("CARGO_MANIFEST_DIR"));
    let schema =
        parse_str(&fs::read_to_string(format!("{schema_dir}/entity-card.v1.json")).unwrap())
            .unwrap();
    world_core::validate_instance(&schema, &raw).expect("body-profile 夹具符合 entity-card.v1");
}

#[test]
fn character_fixtures_parse_and_replay() {
    // 最小 Persona 夹具。
    let minimal_raw = fixture("character/minimal-persona.json");
    let minimal = Persona::from_json(&minimal_raw).unwrap();
    assert_eq!(
        minimal,
        Persona::new_minimal("persona-minimal", "旅人", 24).unwrap()
    );
    assert!(minimal.private_fields.is_empty());

    // 完整档案夹具。
    let full_raw = fixture("character/full-profile.json");
    let full = Persona::from_json(&full_raw).unwrap();
    full.validate().unwrap();
    assert_eq!(full.card.name(), "林夏");
    assert_eq!(full.card.age(), Some(28));
    let anchor = full.card.anchor().unwrap();
    assert_eq!(anchor.l1_tags, vec!["薄肌", "精瘦"]);
    assert_eq!(anchor.kinks.len(), 2);
    assert_eq!(
        full.private_fields,
        vec!["card.anchor.genitals".to_string()]
    );
    // 九个详细分区里出现的都在
    for section in [
        "appearance",
        "physiology",
        "capabilities",
        "psychology",
        "social",
        "possessions",
        "knowledge",
        "dynamic_state",
    ] {
        assert!(full.card.section(section).is_some(), "缺少分区 {section}");
    }
    // 世界覆盖不改基础 Persona。
    let before = full.clone();
    let resolved = full.resolve_for_world("world-a").unwrap();
    assert_eq!(resolved.card.age(), Some(30));
    assert_eq!(full, before);
    // 云端导出过滤私密字段。
    let cloud = full.export_for_cloud().to_json_string();
    assert!(!cloud.contains("仅本地保存的私密描述"));
    assert!(cloud.contains("绑缚"));
    // 序列化往返无损。
    assert_eq!(Persona::from_json(&full.local_json()).unwrap(), full);

    // Schema 校验：补丁后的 anchor.v1.json 接受含 l1_tags/role/notes 的锚定；M0 夹具仍合法。
    let schema_dir = format!("{}/../../../spec/schema", env!("CARGO_MANIFEST_DIR"));
    let anchor_schema =
        parse_str(&fs::read_to_string(format!("{schema_dir}/anchor.v1.json")).unwrap()).unwrap();
    world_core::validate_instance(&anchor_schema, &anchor.to_json())
        .expect("完整锚定符合 anchor.v1");
    world_core::validate_instance(
        &anchor_schema,
        &AnchorProfile::from_json(&fixture("anchor.v1.json"))
            .unwrap()
            .to_json(),
    )
    .expect("M0 锚定夹具仍符合 anchor.v1");
    let entity_schema =
        parse_str(&fs::read_to_string(format!("{schema_dir}/entity-card.v1.json")).unwrap())
            .unwrap();
    world_core::validate_instance(&entity_schema, &full.card.to_json())
        .expect("完整档案符合 entity-card.v1");
    world_core::validate_instance(&entity_schema, &fixture("entity-card.v1.json"))
        .expect("M0 实体夹具仍合法");
    // 非空 l1_tags 只有 1 个时 Schema 拒绝。
    let bad_anchor = parse_str(r#"{"l1_tags":["薄肌"]}"#).unwrap();
    assert!(world_core::validate_instance(&anchor_schema, &bad_anchor).is_err());

    // 关系轨迹夹具：逐场景回放。
    let tracks_raw = fixture("character/relationship-track.json");
    let scenarios = tracks_raw
        .get("scenarios")
        .and_then(Json::as_array)
        .expect("scenarios");
    assert_eq!(scenarios.len(), 3);
    let cfg = MatchConfig::default();
    for scenario in scenarios {
        let name = scenario.get("name").and_then(Json::as_str).unwrap_or("?");
        let mut track = RelationshipTrack::from_json(scenario.get("initial").unwrap())
            .unwrap_or_else(|e| panic!("场景 {name} 初始轨迹解析失败：{e}"));
        let initial_cond = track.return_conditions.clone();
        for step in scenario.get("steps").and_then(Json::as_array).unwrap() {
            for _ in 0..step
                .get("advance_turns")
                .and_then(Json::as_u64)
                .unwrap_or(0)
            {
                track.advance_turn();
            }
            let target = RelationshipStage::from_json(step.get("target").unwrap()).unwrap();
            let trigger = step.get("trigger").and_then(Json::as_str);
            let at = step.get("at_message_id").and_then(Json::as_str);
            track
                .advance_to(target, trigger, at, &initial_cond, &cfg)
                .unwrap_or_else(|e| panic!("场景 {name} 流转失败：{e}"));
        }
        let expected = scenario.get("expected").unwrap();
        let expected_stage = RelationshipStage::from_json(expected.get("stage").unwrap()).unwrap();
        assert_eq!(track.stage, expected_stage, "场景 {name} 终态");
        assert_eq!(
            track.event_history.len() as u64,
            expected.get("event_count").and_then(Json::as_u64).unwrap(),
            "场景 {name} 事件数"
        );
        assert_eq!(
            track.cooldown as u64,
            expected.get("cooldown").and_then(Json::as_u64).unwrap(),
            "场景 {name} 冷却"
        );
        assert_eq!(
            track.trigger_card,
            expected.get("trigger_card").and_then(Json::as_str).unwrap(),
            "场景 {name} 触发牌"
        );
    }
}

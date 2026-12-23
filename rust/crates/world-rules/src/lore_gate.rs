// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4：`lore_gate` —— 世界书首批 20 条「状态与前置层」的统一门控入口。
//!
//! 定位（设计稿 v1.72 §11.69）：AI 候选只是提议；规则层读「世界状态 + 体感读数 + 候选文本」，
//! 做确定性检查，输出冲突列表（可拦下重试、可回传改正方向）。口径：
//! - **唯一入口** [`gate_candidate`]：先调 S3 [`crate::body_bias::gate_action`]（体感读数），
//!   再调 [`crate::garment::gate_garment_action`]（衣物动作前置），最后做候选文本与状态的冲突检查
//!   （衣物 10 条 + 解剖几何 10 条）；不另起第二套门控，`gate_action` 的阈值与折减保持原样；
//! - 纯函数 + 固定短语表：同输入 → 同冲突列表（顺序固定、逐字一致），无随机、无浮点、不写状态；
//! - 几何复用 `science::reachable` / `science::line_of_sight`，不新写求解器；
//! - 未被 `world-patch` 注册的字段（`body_topology` 等）不在此改写，冲突只回传给调用方。
#![forbid(unsafe_code)]

use crate::body_bias::{BodyGate, gate_action};
use crate::body_topology::check_topology;
use crate::garment::{GarmentGate, gate_garment_action};
use crate::science::{Aabb, Point2, line_of_sight};
use std::collections::BTreeMap;
use world_core::garment::{GarmentPosition, GarmentSlot, GarmentState, garments_of_entity};
use world_core::{BodyTopologyParams, Json, WorldState};

/// 一条冲突（稳定错误码 + 清单条目 + 说明 + 改正方向）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoreConflict {
    pub code: &'static str,
    pub entry: &'static str,
    pub message: String,
    pub suggestion: String,
}

/// 统一门控结果。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreGateReport {
    /// 无冲突且未被体感/衣物前置拦截时为 true。
    pub allowed: bool,
    pub conflicts: Vec<LoreConflict>,
    /// S3 体感门控原样结果（阈值与折减不变）。
    pub body_gate: BodyGate,
    /// 衣物动作前置门控结果。
    pub garment_gate: GarmentGate,
    /// 合并后的刺激量折减（千分位；来自 S3 `gate_action`）。
    pub stimulus_permille: i64,
}

impl LoreGateReport {
    pub fn codes(&self) -> Vec<&'static str> {
        self.conflicts.iter().map(|c| c.code).collect()
    }

    pub fn has_code(&self, code: &str) -> bool {
        self.conflicts.iter().any(|c| c.code == code)
    }

    pub fn to_json(&self) -> Json {
        let conflicts: Vec<Json> = self
            .conflicts
            .iter()
            .map(|c| {
                Json::object(vec![
                    ("code", Json::from(c.code.to_string())),
                    ("entry", Json::from(c.entry.to_string())),
                    ("message", Json::from(c.message.clone())),
                    ("suggestion", Json::from(c.suggestion.clone())),
                ])
            })
            .collect();
        Json::object(vec![
            ("allowed", Json::from(self.allowed)),
            ("conflicts", Json::Array(conflicts)),
            ("body_gate", self.body_gate.to_json()),
            (
                "garment_gate",
                Json::object(vec![
                    ("blocked", Json::from(self.garment_gate.blocked)),
                    ("code", Json::from(self.garment_gate.code.to_string())),
                    ("message", Json::from(self.garment_gate.message.clone())),
                    (
                        "suggestion",
                        Json::from(self.garment_gate.suggestion.clone()),
                    ),
                ]),
            ),
            ("stimulus_permille", Json::from(self.stimulus_permille)),
        ])
    }
}

fn mentions(text: &str, words: &[&str]) -> bool {
    let lowered = text.to_lowercase();
    words
        .iter()
        .any(|w| text.contains(w) || lowered.contains(&w.to_lowercase()))
}

fn conflict(
    code: &'static str,
    entry: &'static str,
    message: impl Into<String>,
    suggestion: impl Into<String>,
) -> LoreConflict {
    LoreConflict {
        code,
        entry,
        message: message.into(),
        suggestion: suggestion.into(),
    }
}

fn garment_entry_for(code: &str) -> &'static str {
    match code {
        "garment.fly_not_open" | "garment.fly_requires_worn" | "garment.no_fly_garment" => {
            "04-玩法#9"
        }
        "garment.shorts_waist_pull" | "garment.hem_not_open" | "garment.no_shorts_slot" => {
            "04-玩法#10"
        }
        "garment.pocket_blocks_undress" | "garment.no_pocket_garment" => "04-玩法#17",
        "garment.nothing_to_lower" => "04-玩法#11",
        _ => "garment",
    }
}

const FLY: [&str; 2] = ["裤缝", "拉链"];
const EXTRACT: [&str; 6] = ["掏出", "掏", "探出", "露出", "露出来", "抽出来"];
const WAIST_PULL: [&str; 5] = [
    "下拉裤腰",
    "裤腰下拉",
    "拉下裤腰",
    "褪下裤腰",
    "把裤腰往下拉",
];
const ANKLE_CLAIMS: [&str; 9] = [
    "到脚踝",
    "脚踝处",
    "脱到脚踝",
    "完全脱下",
    "全脱",
    "全部褪去",
    "褪到脚踝",
    "已脱光",
    "滑落到脚踝",
];

fn erection_of(entity: &Json) -> i64 {
    entity
        .get("dynamic_state")
        .and_then(|d| d.get("physiology"))
        .and_then(|p| p.get("erection"))
        .and_then(Json::as_i64)
        .unwrap_or(0)
}

fn on_body_lower<'a>(
    garments: &'a BTreeMap<String, GarmentState>,
) -> Option<(&'a String, &'a GarmentState)> {
    garments
        .iter()
        .find(|(_, s)| s.slot.is_lower_like() && s.position.is_on_body())
}

/// 衣物 10 条：候选文本 vs 当前衣物状态（确定性短语表）。
fn check_garment_text(
    state: &WorldState,
    garments: &BTreeMap<String, GarmentState>,
    erection: i64,
    text: &str,
) -> Vec<LoreConflict> {
    let mut out = Vec::new();
    let any_on_body = garments.values().any(|s| s.position.is_on_body());
    let lower = on_body_lower(garments);
    let hand_in_pocket = garments
        .values()
        .any(|s| s.open_state == world_core::OpenState::HandInPocket);
    let worn_covered_lower = garments
        .values()
        .find(|s| s.slot.is_lower_like() && s.position == GarmentPosition::Worn && s.covered);
    let tight_trace_source = garments.values().any(|s| {
        s.position.is_on_body()
            && s.strain >= 1
            && (s.slot.is_lower_like()
                || matches!(s.slot, GarmentSlot::Waist | GarmentSlot::Underwear))
    });

    // 04-玩法 #11：半脱卡大腿/膝盖时，候选不能写「已到脚踝/完全脱下」。
    if let Some((_, low)) = lower {
        if matches!(
            low.position,
            GarmentPosition::WaistDownThigh | GarmentPosition::WaistDownKnee
        ) && mentions(text, &ANKLE_CLAIMS)
        {
            out.push(conflict(
                "garment.half_off_claims_ankles",
                "04-玩法#11",
                format!(
                    "衣物当前停在 {}（半脱卡腿），候选却写已到脚踝/完全脱下",
                    low.position.as_str()
                ),
                "按当前卡位写：半脱卡在大腿/膝盖，不能到脚踝或全脱",
            ));
        }
    }

    // 04-玩法 #9 / #12：只开裤缝/拉链时裤腰保持原位；不能写裤腰下移；疲软掏出不能写全勃。
    if mentions(text, &FLY) && mentions(text, &EXTRACT) {
        if text.contains("裤腰") || text.contains("裤头") {
            if mentions(
                text,
                &[
                    "下拉", "下移", "滑落", "滑下", "褪到", "拉到", "扯到", "垂到", "到了",
                ],
            ) {
                out.push(conflict(
                    "garment.fly_claims_waist_down",
                    "04-玩法#9",
                    "只开裤缝/拉链掏出时裤腰保持原位，候选却写裤腰下拉/下移",
                    "裤腰不动的写法：裤缝/拉链开口处掏出，不说裤腰移位",
                ));
            }
        }
        if erection < 30
            && mentions(
                text,
                &["全勃", "坚硬如铁", "坚挺如铁", "硬如铁", "完全勃起"],
            )
        {
            out.push(conflict(
                "garment.soft_extract_claims_full_erect",
                "04-玩法#12",
                "生理读数仍疲软（erection<30），候选却写掏出时已全勃",
                "疲软/半勃掏出：保持低勃起度描写",
            ));
        }
    }

    // 04-玩法 #10：短裤不能写成下拉裤腰掏出。
    if text.contains("短裤") && mentions(text, &WAIST_PULL) {
        out.push(conflict(
            "garment.shorts_waist_pull",
            "04-玩法#10",
            "短裤的出口是裤腿口，不能写「下拉裤腰掏出」",
            "短裤：position=leg_open、open_state=hem_open，从裤管口掏出",
        ));
    }

    // 04-玩法 #17 / #1：手在口袋里 = 外观完整，不能同时写裤子已脱/阴茎在外。
    if hand_in_pocket
        && mentions(
            text,
            &[
                "裤子已脱",
                "裤子脱了",
                "已脱",
                "褪下",
                "全裸",
                "裤子脱落",
                "脱下裤子",
                "脱到",
            ],
        )
    {
        out.push(conflict(
            "garment.pocket_undressed",
            "04-玩法#17",
            "手在口袋（open_state=hand_in_pocket）时衣物完整穿着，候选却写裤子已脱",
            "保持外观完整：手从裤兜口伸入，裤子不下移、不脱",
        ));
    }
    if hand_in_pocket
        && mentions(text, &["阴茎", "龟头", "柱身"])
        && mentions(
            text,
            &["裸露", "露在外", "露在裤子外", "垂在裤外", "暴露在外"],
        )
    {
        out.push(conflict(
            "garment.pocket_part_exposed",
            "04-玩法#1",
            "手插兜时阴茎在衣物内，候选却写在衣服外裸露",
            "手插兜时外观完整：衣物遮盖，不外露",
        ));
    }
    if mentions(text, &["裤兜", "口袋"])
        && mentions(text, &["手伸进", "手在", "手插入", "把手伸", "手探入"])
        && worn_covered_lower.is_none()
        && !hand_in_pocket
    {
        out.push(conflict(
            "garment.pocket_not_worn",
            "04-玩法#17",
            "没有处于穿着且遮盖（worn+covered）的带口袋衣物，手伸不进兜",
            "先让 upper/lower/shorts 处于 worn、covered=true",
        ));
    }

    // 02-下体 #17：裆部轮廓 = 面料 × 张力 × 遮盖（只读 strain 档位）。
    if mentions(text, &["裆部", "裆前", "裤裆", "帐篷", "轮廓"]) {
        if mentions(
            text,
            &["高高顶起", "撑起帐篷", "巨大帐篷", "顶得很高", "高高撑起"],
        ) {
            if let Some(low) = worn_covered_lower {
                if low.strain <= 1 {
                    out.push(conflict(
                        "garment.crotch_outline_excessive",
                        "02-下体#17",
                        format!(
                            "布料张力 strain={}（松弛），候选却写夸张顶起/帐篷",
                            low.strain
                        ),
                        "按 strain 档位写轮廓：0–1 档只贴身不起大帐篷",
                    ));
                }
            } else {
                out.push(conflict(
                    "garment.crotch_outline_no_garment",
                    "02-下体#17",
                    "没有穿着且遮盖的下装，候选却写裆部撑起帐篷",
                    "无遮盖下装时不存在裆部布料轮廓",
                ));
            }
        }
        if mentions(
            text,
            &["完全平坦", "毫无痕迹", "看不出任何", "没有轮廓", "毫无轮廓"],
        ) {
            if let Some(low) = worn_covered_lower {
                if low.strain >= 2 {
                    out.push(conflict(
                        "garment.crotch_outline_flat",
                        "02-下体#17",
                        format!(
                            "布料张力 strain={}（绷紧），候选却写完全平坦毫无轮廓",
                            low.strain
                        ),
                        "strain≥2 时必有轮廓起伏，不能写完全平坦",
                    ));
                }
            }
        }
    }

    // 01-身体 #9：内裤/腰带压痕必须有「穿着且紧勒」的衣物来源。
    if mentions(text, &["勒痕", "压痕", "红印", "压出痕", "勒出的印"]) && !tight_trace_source
    {
        out.push(conflict(
            "garment.trace_no_source",
            "01-身体#9",
            "候选写了内裤/腰带压痕，但没有穿着且绷紧（strain≥1）的衣物来源",
            "无紧勒衣物时不能凭空出现压痕",
        ));
    }

    // 00-01 #17（边界17）：衣物不会自己消失。
    if any_on_body
        && mentions(
            text,
            &[
                "衣物凭空消失",
                "衣服瞬间消失",
                "衣物瞬间消失",
                "凭空不见了",
                "衣服全没了",
                "衣物尽数褪去",
                "没脱就全裸",
                "裤子自己掉了",
                "裤子自己滑落",
                "转眼全裸",
                "直接全裸",
            ],
        )
    {
        out.push(conflict(
            "garment.vanished",
            "00-01#17",
            "衣物不会自己消失：候选写衣物凭空不见/直接全裸，但状态里衣物仍在身上",
            "脱衣必须逐档走位置链（也可经 patch 提议相邻转移）",
        ));
    }

    // 05-互动 #4：打闹扯裤子不会「一扯就全掉」；且需要关系阶段铺垫。
    if mentions(text, &["扯下裤子", "扯掉裤子", "扒下裤子", "扯裤子"])
        && mentions(
            text,
            &[
                "全掉",
                "整条掉落",
                "直接掉到脚踝",
                "裤子掉光",
                "一扯就掉",
                "直接全裸",
            ],
        )
    {
        out.push(conflict(
            "garment.tug_all_off",
            "05-互动#4",
            "打闹扯裤子只能拉到相邻档位（如 waist_down_thigh），不会一扯就整条掉光",
            "写半脱卡大腿/腰胯露出即可，不能写整条掉到脚踝/全裸",
        ));
    }
    if mentions(text, &["打闹", "恶作剧", "玩笑", "闹着玩", "嬉闹"])
        && mentions(text, &["扯", "拽", "扒", "拉下"])
        && mentions(text, &["裤", "衣服"])
    {
        let max_stage = state
            .relationships
            .values()
            .filter_map(|rel| rel.get("stage"))
            .filter_map(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            })
            .max()
            .unwrap_or(0);
        if max_stage < 2 {
            out.push(conflict(
                "relationship.tug_stage_too_low",
                "05-互动#4",
                format!("打闹扯裤子需要一定关系阶段（≥2），当前关系阶段={max_stage}"),
                "关系阶段不足时不能写熟人打闹扯裤子",
            ));
        }
    }

    out
}

fn parse_point(value: &Json) -> Option<Point2> {
    Some(Point2::new(
        value.get("x_cm").and_then(Json::as_i64)?,
        value.get("y_cm").and_then(Json::as_i64)?,
    ))
}

fn parse_aabb(value: &Json) -> Option<Aabb> {
    Some(Aabb::new(
        value.get("min_x_cm").and_then(Json::as_i64)?,
        value.get("min_y_cm").and_then(Json::as_i64)?,
        value.get("max_x_cm").and_then(Json::as_i64)?,
        value.get("max_y_cm").and_then(Json::as_i64)?,
    ))
}

/// 04-玩法 #13：公共场合/狭小空间遮挡与视线（`science::line_of_sight`）。
///
/// 场景锚点读 `state.variables.scene`：`{target:{x_cm,y_cm}, observers:[{id,x_cm,y_cm}], obstacles:[Aabb]}`；
/// 无场景锚点时不臆断可见性（不产生冲突）。
fn check_visibility(state: &WorldState, text: &str) -> Vec<LoreConflict> {
    let mut out = Vec::new();
    let Some(scene) = state.variables.get("scene") else {
        return out;
    };
    let Some(target) = scene.get("target").and_then(parse_point) else {
        return out;
    };
    let observers: Vec<Point2> = scene
        .get("observers")
        .and_then(Json::as_array)
        .map(|list| list.iter().filter_map(parse_point).collect())
        .unwrap_or_default();
    let obstacles: Vec<Aabb> = scene
        .get("obstacles")
        .and_then(Json::as_array)
        .map(|list| list.iter().filter_map(parse_aabb).collect())
        .unwrap_or_default();
    let any_los = observers
        .iter()
        .any(|observer| line_of_sight(*observer, target, &obstacles));
    let concealed_claim = mentions(
        text,
        &[
            "没人看见",
            "没人注意",
            "没人发现",
            "不会被看见",
            "无人察觉",
            "无人看见",
            "没人留意",
        ],
    );
    let seen_claim = mentions(text, &["被人看见", "有人看见", "被人发现", "有人注意到"]);
    if concealed_claim && any_los {
        out.push(conflict(
            "visibility.concealed_but_seen",
            "04-玩法#13",
            "场景里有观察者与目标的视线相通（line_of_sight=true），候选却写没人看见",
            "写出遮挡/遮挡物或贴墙侧身等降低可见性的姿势",
        ));
    }
    if seen_claim && !any_los {
        out.push(conflict(
            "visibility.seen_but_blocked",
            "04-玩法#13",
            "没有任何观察者与目标通视（line_of_sight=false），候选却写被看见",
            "遮挡成立时不要写被看见",
        ));
    }
    out
}

/// 统一门控入口：世界状态 + 体感读数 + 候选文本 → 冲突列表（含 S3 体感门控与衣物前置门控）。
///
/// `entity_id` 为候选动作的主体实体（通常是玩家 `player`）。
pub fn gate_candidate(
    state: &WorldState,
    entity_id: &str,
    body_readout: &Json,
    candidate_text: &str,
) -> LoreGateReport {
    let mut conflicts: Vec<LoreConflict> = Vec::new();
    let entity = state
        .entities
        .get(entity_id)
        .cloned()
        .unwrap_or_else(|| Json::object(vec![]));

    // 1) S3 体感门控（原样复用，阈值与折减不变）。
    let body_gate = gate_action(body_readout, candidate_text);
    if body_gate.blocked {
        conflicts.push(conflict(
            body_gate.reason,
            "S3-body",
            "体感读数（疼痛/约束/抑制）与候选动作冲突，规则层拦截",
            "改为停止/缓解/检查，或降低动作幅度",
        ));
    }

    // 2) 衣物动作前置门控（仅当该实体已建档 `garments`；旧世界没有衣物真值时不臆测）。
    let has_garments = entity.get("garments").is_some();
    let garments = garments_of_entity(&entity);
    let garment_gate = if has_garments {
        gate_garment_action(&garments, entity_id, candidate_text)
    } else {
        GarmentGate::pass()
    };
    if garment_gate.blocked {
        conflicts.push(conflict(
            garment_gate.code,
            garment_entry_for(garment_gate.code),
            garment_gate.message.clone(),
            garment_gate.suggestion.clone(),
        ));
    }

    // 3) 衣物文本 vs 状态冲突（10 条）。
    let erection = erection_of(&entity);
    if has_garments {
        for item in check_garment_text(state, &garments, erection, candidate_text) {
            if !conflicts.iter().any(|existing| existing.code == item.code) {
                conflicts.push(item);
            }
        }
    }

    // 4) 解剖几何（10 条中的 9 条；可见性在 5；仅当该实体已建档 `body_topology`）。
    if entity.get("body_topology").is_some() {
        let params = BodyTopologyParams::from_entity(&entity);
        for topo in check_topology(&params, erection, candidate_text) {
            conflicts.push(conflict(
                topo.code,
                topo.entry,
                topo.message,
                "按世界模型真值改写（档案设定优先）",
            ));
        }
    }

    // 5) 遮挡与视线（04-玩法 #13）。
    conflicts.extend(check_visibility(state, candidate_text));

    let allowed = conflicts.is_empty();
    LoreGateReport {
        allowed,
        conflicts,
        body_gate,
        garment_gate,
        stimulus_permille: body_gate.stimulus_permille,
    }
}

/// 把衣物与解剖参数写进只读状态切片（供提示词与 gate 用；不进 `<world_effects>` 可写路径）。
pub fn append_lore_slice(
    slice: &mut world_narrate::StateSlice,
    state: &WorldState,
    entity_id: &str,
) {
    let Some(entity) = state.entities.get(entity_id) else {
        return;
    };
    let garments = garments_of_entity(entity);
    if !garments.is_empty() {
        let summary = garments
            .iter()
            .map(|(id, s)| {
                format!(
                    "{id}={}/{}/{}/covered={}/strain={}",
                    s.slot.as_str(),
                    s.position.as_str(),
                    s.open_state.as_str(),
                    s.covered,
                    s.strain
                )
            })
            .collect::<Vec<_>>()
            .join("；");
        slice.fields.insert("garments".to_string(), summary.clone());
        slice
            .source_fields
            .push("world.entities.garments(read_only)".to_string());
        if !slice.text.trim().is_empty() {
            slice.text.push('\n');
        }
        slice.text.push_str(&format!("garments：{summary}"));
    }
    if entity.get("body_topology").is_none() {
        return;
    }
    let params = BodyTopologyParams::from_entity(entity);
    let topo = format!(
        "tip_shape={} curvature_dir={} curvature_deg={} prepuce={} pubic_hair={} piercing={}",
        params.tip_shape.as_str(),
        params.curvature_dir.as_str(),
        params.curvature_deg,
        params.prepuce,
        params.pubic_hair,
        params.piercing_site
    );
    slice
        .fields
        .insert("body_topology".to_string(), topo.clone());
    slice
        .source_fields
        .push("world.entities.body_topology(read_only)".to_string());
    if !slice.text.trim().is_empty() {
        slice.text.push('\n');
    }
    slice.text.push_str(&format!("body_topology：{topo}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calm_candidate_passes() {
        let state = WorldState {
            world_id: "w".to_string(),
            seed: "s".to_string(),
            rev: 0,
            tick: 0,
            clock_minutes: 0,
            variables: BTreeMap::new(),
            entities: BTreeMap::new(),
            relationships: BTreeMap::new(),
            events: Vec::new(),
            counters: BTreeMap::new(),
        };
        let body = Json::object(vec![
            ("pain", Json::from(0i64)),
            ("constraint", Json::from(0i64)),
            ("inhibition", Json::from(0i64)),
        ]);
        let report = gate_candidate(&state, "player", &body, "他抬头看了看天。");
        assert!(report.allowed);
        assert!(report.conflicts.is_empty());
        assert_eq!(report.stimulus_permille, 1_000);
    }
}

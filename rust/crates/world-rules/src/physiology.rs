// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! `update_physiology`：基于 `world_rules::science` 原语更新 EntityCard.dynamic_state 的生理读数。
//!
//! 边界：数值有界、只改 dynamic_state 内的已知生理字段，不改静态档案；未填生理档案不补造（跳过并记录）；
//! 不直接叙事，不由 LLM 改写。
#![forbid(unsafe_code)]

use crate::error::{RuleError, codes};
use crate::science::{
    self, Activity, EVAPORATION_DEFAULT_HUMIDITY_PCT, EVAPORATION_DEFAULT_WIND_MPS_X10,
    PhysiologyInputs, PhysiologyState, ScienceReadout,
};
use std::collections::BTreeMap;
use world_core::{Json, WorldState};

#[derive(Debug, Clone, PartialEq)]
pub struct PhysiologyUpdateContext {
    pub dt_minutes: u32,
    pub activity: Activity,
    pub ambient_temp_c_x10: i64,
    /// 玩家当前位置（同地点 NPC 的生理变化对玩家可见；否则 hidden）。
    pub player_location: Option<String>,
    /// 是否处于睡眠（日常生理恢复）。
    pub sleeping: bool,
    /// 按实体给出的亲密刺激输入（世界模型事件输入，不由 LLM 直接改状态）。
    pub intimate_stimuli: BTreeMap<String, i32>,
    /// 按实体给出的液体预算注入（G3；世界模型信号/事件输入，不由 LLM 直接写状态）。
    pub fluid_inputs: BTreeMap<String, i32>,
    /// 蒸发结算环境输入（G3）：湿度 % 与风速 0.1 m/s；中性默认 50% / 无风。
    pub humidity_pct: u32,
    pub wind_mps_x10: i64,
}

impl Default for PhysiologyUpdateContext {
    fn default() -> Self {
        Self {
            dt_minutes: 1,
            activity: Activity::Rest,
            ambient_temp_c_x10: 200,
            player_location: None,
            sleeping: false,
            intimate_stimuli: BTreeMap::new(),
            fluid_inputs: BTreeMap::new(),
            humidity_pct: EVAPORATION_DEFAULT_HUMIDITY_PCT,
            wind_mps_x10: EVAPORATION_DEFAULT_WIND_MPS_X10,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhysiologyUpdateRecord {
    pub entity_id: String,
    pub before: Json,
    pub after: Json,
    pub clamped_fields: Vec<String>,
    pub readouts: Vec<ScienceReadout>,
}

impl PhysiologyUpdateRecord {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("entity_id", Json::from(self.entity_id.clone())),
            ("before", self.before.clone()),
            ("after", self.after.clone()),
            (
                "clamped_fields",
                Json::Array(
                    self.clamped_fields
                        .iter()
                        .cloned()
                        .map(Json::from)
                        .collect(),
                ),
            ),
            (
                "readouts",
                Json::Array(self.readouts.iter().map(ScienceReadout::to_json).collect()),
            ),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhysiologyUpdateOutcome {
    pub updated: Vec<PhysiologyUpdateRecord>,
    pub events: Vec<Json>,
    pub skipped_entity_ids: Vec<String>,
}

fn entity_location(entity: &Json) -> Option<String> {
    entity
        .get("dynamic_state")
        .and_then(|d| d.get("location"))
        .and_then(Json::as_str)
        .map(str::to_string)
}

/// 更新给定实体（缺省为状态中全部实体）的生理状态；只处理已填写生理档案的实体。
pub fn update_physiology(
    state: &mut WorldState,
    ctx: &PhysiologyUpdateContext,
    entity_ids: Option<&[String]>,
) -> Result<PhysiologyUpdateOutcome, RuleError> {
    let mut targets: Vec<String> = match entity_ids {
        Some(ids) => {
            let mut v = ids.to_vec();
            v.sort();
            v.dedup();
            v
        }
        None => state.entities.keys().cloned().collect(),
    };
    targets.sort();
    let mut outcome = PhysiologyUpdateOutcome::default();
    let mut events = Vec::new();
    for entity_id in targets {
        let Some(entity) = state.entities.get(&entity_id) else {
            outcome.skipped_entity_ids.push(entity_id);
            continue;
        };
        let Some(physiology_raw) = entity
            .get("dynamic_state")
            .and_then(|d| d.get("physiology"))
            .filter(|v| v.is_object())
        else {
            outcome.skipped_entity_ids.push(entity_id);
            continue;
        };
        let Some(before) = PhysiologyState::from_json(physiology_raw) else {
            return Err(RuleError::new(
                codes::PHYSIOLOGY_INVALID,
                format!("实体 {entity_id} 的 dynamic_state.physiology 字段非法"),
            ));
        };
        // G6：读角色实体的可选 `species_profile`（缺省中性）；设定优先、不纠正不评判。
        let species = world_core::SpeciesProfile::from_entity(entity);
        let inputs = PhysiologyInputs {
            dt_minutes: ctx.dt_minutes,
            activity: ctx.activity,
            ambient_temp_c_x10: ctx.ambient_temp_c_x10,
            sleeping: ctx.sleeping,
            intimate_stimulus: ctx.intimate_stimuli.get(&entity_id).copied().unwrap_or(0),
            fluid_delta: ctx.fluid_inputs.get(&entity_id).copied().unwrap_or(0),
            humidity_pct: ctx.humidity_pct,
            wind_mps_x10: ctx.wind_mps_x10,
            species_cycle_days: species.as_ref().map(|p| p.cycle_days).unwrap_or(0),
            species_estrus: species
                .as_ref()
                .map(|p| p.is_estrus_active())
                .unwrap_or(false),
            species_reflex_flags: species
                .as_ref()
                .map(|p| p.reflex_flags.clone())
                .unwrap_or_default(),
            ..PhysiologyInputs::default()
        };
        let stepped = science::step_physiology(&before, &inputs);
        if stepped.state != before {
            let after_json = stepped.state.to_json();
            let entity_cloned =
                state.entities.get(&entity_id).cloned().ok_or_else(|| {
                    RuleError::new(codes::PHYSIOLOGY_INVALID, "实体在更新期间消失")
                })?;
            let mut entity_obj = entity_cloned
                .as_object()
                .cloned()
                .ok_or_else(|| RuleError::new(codes::PHYSIOLOGY_INVALID, "实体不是对象"))?;
            let mut dynamic = entity_obj
                .get("dynamic_state")
                .and_then(Json::as_object)
                .cloned()
                .ok_or_else(|| RuleError::new(codes::PHYSIOLOGY_INVALID, "dynamic_state 非法"))?;
            dynamic.insert("physiology".to_string(), after_json.clone());
            entity_obj.insert("dynamic_state".to_string(), Json::Object(dynamic));
            let entity_mut = Json::Object(entity_obj);
            let visible = entity_id == "player"
                || (ctx.player_location.is_some()
                    && ctx.player_location == entity_location(&entity_mut));
            state.entities.insert(entity_id.clone(), entity_mut);
            let mut delta = BTreeMap::new();
            for (k, v) in after_json.as_object().into_iter().flatten() {
                let old = before.to_json().get(k).and_then(Json::as_i64).unwrap_or(0);
                if let Some(new) = v.as_i64() {
                    if old != new {
                        delta.insert(k.clone(), Json::from(new - old));
                    }
                }
            }
            let event = Json::object(vec![
                (
                    "event_id",
                    Json::from(format!(
                        "evt-phys-{}",
                        &world_core::sha256_hex(
                            format!(
                                "{}|{}|{}|{}",
                                state.world_id, state.tick, entity_id, state.clock_minutes
                            )
                            .as_bytes()
                        )[..16]
                    )),
                ),
                ("world_id", Json::from(state.world_id.clone())),
                ("rev", Json::from(state.rev)),
                ("kind", Json::from("physiology_update")),
                ("at_minutes", Json::from(state.clock_minutes)),
                ("tick", Json::from(state.tick)),
                ("entity_id", Json::from(entity_id.clone())),
                (
                    "participants",
                    Json::Array(vec![Json::from(entity_id.clone())]),
                ),
                ("before", before.to_json()),
                ("after", after_json.clone()),
                ("delta", Json::Object(delta)),
                (
                    "clamped_fields",
                    Json::Array(
                        stepped
                            .clamped_fields
                            .iter()
                            .cloned()
                            .map(Json::from)
                            .collect(),
                    ),
                ),
                (
                    "visibility",
                    Json::from(if visible { "public" } else { "hidden" }),
                ),
                ("source", Json::from("world-rules.physiology")),
            ]);
            events.push(event);
            outcome.updated.push(PhysiologyUpdateRecord {
                entity_id,
                before: before.to_json(),
                after: after_json,
                clamped_fields: stepped.clamped_fields,
                readouts: stepped.readouts,
            });
        }
    }
    state.events.extend(events.iter().cloned());
    outcome.events = events;
    Ok(outcome)
}

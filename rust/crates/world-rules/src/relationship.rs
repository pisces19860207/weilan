// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 关系推演桥接：复用 M2 `world_character` 的 `RelationshipTrack` 与 `match_pair`，不重复实现公式/状态机。
#![forbid(unsafe_code)]

use crate::error::{RuleError, codes};
use std::collections::BTreeMap;
use world_character::{
    EntityCard, InnerInitialInput, MatchConfig, RelationshipStage, RelationshipTrack,
    ReturnConditions, match_pair,
};
use world_core::{Json, WorldState};

#[derive(Debug, Clone, PartialEq)]
pub enum RelationshipAction {
    /// 推进/校验关系格位（含 3→4 触发牌、4 不可逆、X→4′ 三条件、4′→5 等）。
    Advance {
        target: RelationshipStage,
        trigger_card: Option<String>,
        at_message_id: Option<String>,
        conditions: ReturnConditions,
    },
    /// 每回合冷却递减（由显式调用方决定节奏，不接入世界 tick）。
    AdvanceTurn,
    /// 双向匹配（只读，不改状态；缺失 anchor/preferences 返回中性结果）。
    Match {
        from_view: InnerInitialInput,
        to_view: InnerInitialInput,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipRequest {
    pub from_id: String,
    pub to_id: String,
    pub action: RelationshipAction,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RelationshipOutcome {
    pub changed: bool,
    pub stage_before: Option<String>,
    pub stage_after: Option<String>,
    pub event: Option<Json>,
    pub dual_match: Option<Json>,
    pub relationship_json: Option<Json>,
    pub notes: Vec<String>,
}

impl RelationshipOutcome {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("changed", Json::from(self.changed)),
            (
                "stage_before",
                self.stage_before
                    .as_ref()
                    .map_or(Json::Null, |s| Json::from(s.clone())),
            ),
            (
                "stage_after",
                self.stage_after
                    .as_ref()
                    .map_or(Json::Null, |s| Json::from(s.clone())),
            ),
            ("event", self.event.clone().unwrap_or(Json::Null)),
            ("dual_match", self.dual_match.clone().unwrap_or(Json::Null)),
            (
                "relationship",
                self.relationship_json.clone().unwrap_or(Json::Null),
            ),
            (
                "notes",
                Json::Array(self.notes.iter().cloned().map(Json::from).collect()),
            ),
        ])
    }
}

fn find_relationship_key(state: &WorldState, from_id: &str, to_id: &str) -> Option<String> {
    for (key, rel) in &state.relationships {
        if rel.get("from_id").and_then(Json::as_str) == Some(from_id)
            && rel.get("to_id").and_then(Json::as_str) == Some(to_id)
        {
            return Some(key.clone());
        }
    }
    let direct = format!("{from_id}->{to_id}");
    if state.relationships.contains_key(&direct) {
        return Some(direct);
    }
    None
}

fn relationship_error(err: world_character::CharacterError) -> RuleError {
    RuleError::new(
        codes::RELATIONSHIP_ERROR,
        format!("{}: {}", err.code(), err.message()),
    )
}

/// 评估关系请求；失败时不修改任何状态（先校验/解析，全部通过后才写回）。
pub fn evaluate_relationship(
    state: &mut WorldState,
    request: &RelationshipRequest,
    cfg: &MatchConfig,
) -> Result<RelationshipOutcome, RuleError> {
    evaluate_relationship_with_readout(state, request, cfg, None)
}

/// 带核心角色 readout 偏置的关系判定：readout 只写入 notes 作为输入偏置读数，
/// 不绕过 M2 状态机任何硬规则（4 不可逆、X→4′ 三条件、触发牌与冷却）。
pub fn evaluate_relationship_with_readout(
    state: &mut WorldState,
    request: &RelationshipRequest,
    cfg: &MatchConfig,
    readout: Option<&crate::npc::CoreReadout>,
) -> Result<RelationshipOutcome, RuleError> {
    let mut outcome = evaluate_relationship_core(state, request, cfg)?;
    if let Some(readout) = readout {
        outcome.notes.push(format!(
            "core_readout_bias_milli:{}",
            readout.relationship_bias_milli()
        ));
    }
    Ok(outcome)
}

fn evaluate_relationship_core(
    state: &mut WorldState,
    request: &RelationshipRequest,
    cfg: &MatchConfig,
) -> Result<RelationshipOutcome, RuleError> {
    if request.from_id.trim().is_empty() || request.to_id.trim().is_empty() {
        return Err(RuleError::new(
            codes::RELATIONSHIP_ERROR,
            "from_id / to_id 不能为空",
        ));
    }
    match &request.action {
        RelationshipAction::Match { from_view, to_view } => {
            let from_json = state.entities.get(&request.from_id).ok_or_else(|| {
                RuleError::new(
                    codes::RELATIONSHIP_ERROR,
                    format!("实体不存在：{}", request.from_id),
                )
            })?;
            let to_json = state.entities.get(&request.to_id).ok_or_else(|| {
                RuleError::new(
                    codes::RELATIONSHIP_ERROR,
                    format!("实体不存在：{}", request.to_id),
                )
            })?;
            let a = EntityCard::from_json(from_json).map_err(relationship_error)?;
            let b = EntityCard::from_json(to_json).map_err(relationship_error)?;
            let dual = match_pair(&a, &b, *from_view, *to_view, cfg);
            Ok(RelationshipOutcome {
                changed: false,
                dual_match: Some(dual.to_json()),
                notes: vec!["双向匹配为世界模型结构化读数，不直接交给 LLM 裸分".to_string()],
                ..RelationshipOutcome::default()
            })
        }
        RelationshipAction::AdvanceTurn => {
            let key = find_relationship_key(state, &request.from_id, &request.to_id).ok_or_else(
                || {
                    RuleError::new(
                        codes::RELATIONSHIP_ERROR,
                        format!("关系轨迹不存在：{} → {}", request.from_id, request.to_id),
                    )
                },
            )?;
            let raw = state.relationships.get(&key).cloned().unwrap_or(Json::Null);
            let mut track = RelationshipTrack::from_json(&raw).map_err(relationship_error)?;
            let before = track.cooldown;
            track.advance_turn();
            let json = track.to_json();
            state.relationships.insert(key, json.clone());
            Ok(RelationshipOutcome {
                changed: track.cooldown != before,
                stage_before: Some(track.stage.label()),
                stage_after: Some(track.stage.label()),
                relationship_json: Some(json),
                ..RelationshipOutcome::default()
            })
        }
        RelationshipAction::Advance {
            target,
            trigger_card,
            at_message_id,
            conditions,
        } => {
            let key = find_relationship_key(state, &request.from_id, &request.to_id).ok_or_else(
                || {
                    RuleError::new(
                        codes::RELATIONSHIP_ERROR,
                        format!("关系轨迹不存在：{} → {}", request.from_id, request.to_id),
                    )
                },
            )?;
            let raw = state.relationships.get(&key).cloned().unwrap_or(Json::Null);
            let mut track = RelationshipTrack::from_json(&raw).map_err(relationship_error)?;
            let before = track.stage.label();
            // 失败时 advance_to 不改任何字段；这里不写回 state。
            track
                .advance_to(
                    *target,
                    trigger_card.as_deref(),
                    at_message_id.as_deref(),
                    conditions,
                    cfg,
                )
                .map_err(relationship_error)?;
            let after = track.stage.label();
            let changed = before != after;
            let json = track.to_json();
            state.relationships.insert(key.clone(), json.clone());
            let event = if changed {
                let mut map = BTreeMap::new();
                map.insert(
                    "event_id".to_string(),
                    Json::from(format!(
                        "evt-rel-{}",
                        &world_core::sha256_hex(
                            format!(
                                "{}|{}|{}|{}|{}|{}",
                                state.world_id,
                                state.tick,
                                state.clock_minutes,
                                request.from_id,
                                request.to_id,
                                after
                            )
                            .as_bytes()
                        )[..16]
                    )),
                );
                map.insert("world_id".to_string(), Json::from(state.world_id.clone()));
                map.insert("rev".to_string(), Json::from(state.rev));
                map.insert("kind".to_string(), Json::from("relationship_advance"));
                map.insert("at_minutes".to_string(), Json::from(state.clock_minutes));
                map.insert("tick".to_string(), Json::from(state.tick));
                map.insert(
                    "relationship_key".to_string(),
                    Json::from(format!("{}->{}", request.from_id, request.to_id)),
                );
                map.insert("from_id".to_string(), Json::from(request.from_id.clone()));
                map.insert("to_id".to_string(), Json::from(request.to_id.clone()));
                map.insert("from_stage".to_string(), Json::from(before.clone()));
                map.insert("to_stage".to_string(), Json::from(after.clone()));
                map.insert(
                    "trigger_card".to_string(),
                    Json::from(trigger_card.clone().unwrap_or_default()),
                );
                map.insert(
                    "participants".to_string(),
                    Json::Array(vec![
                        Json::from(request.from_id.clone()),
                        Json::from(request.to_id.clone()),
                    ]),
                );
                map.insert("visibility".to_string(), Json::from("private"));
                map.insert("source".to_string(), Json::from("world-rules.relationship"));
                let event = Json::Object(map);
                state.events.push(event.clone());
                Some(event)
            } else {
                None
            };
            Ok(RelationshipOutcome {
                changed,
                stage_before: Some(before),
                stage_after: Some(after),
                event,
                dual_match: None,
                relationship_json: Some(json),
                notes: vec!["关系格位流转走 M2 状态机，质量与格位互不自动同步".to_string()],
            })
        }
    }
}

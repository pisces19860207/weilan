// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! Patch 解析、lint、只读预览与作者/调试用 apply_patch。
//!
//! 校验/预览/应用/commit_turn 共用 [`apply_ops_to_state`] 这一套校验器。
#![forbid(unsafe_code)]

use crate::error::PatchError;
use crate::registry::{RELATIONSHIP_QUALITY_FIELDS, Target, VariableRegistry};
use std::collections::BTreeMap;
use world_core::records::{EffectOp, WorldEffect};
use world_core::{Json, WorldState, now_iso8601};
use world_store::SaveStore;

/// `patch.v1.json` 对应的 Patch。
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub patch_id: String,
    pub session_id: String,
    pub base_rev: u64,
    pub ops: Vec<WorldEffect>,
}

impl Patch {
    pub fn from_json(value: &Json) -> Result<Self, PatchError> {
        let obj = value
            .as_object()
            .ok_or_else(|| PatchError::validation("INVALID_PATCH", "Patch 必须是对象"))?;
        let patch_id = obj
            .get("patch_id")
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| PatchError::validation("INVALID_PATCH", "patch_id 不能为空"))?
            .to_string();
        let session_id = obj
            .get("session_id")
            .and_then(Json::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| PatchError::validation("INVALID_PATCH", "session_id 不能为空"))?
            .to_string();
        let base_rev = obj
            .get("base_rev")
            .and_then(Json::as_u64)
            .ok_or_else(|| PatchError::validation("INVALID_PATCH", "base_rev 缺失或非法"))?;
        let ops_json = obj
            .get("ops")
            .and_then(Json::as_array)
            .ok_or_else(|| PatchError::validation("INVALID_PATCH", "ops 必须是数组"))?;
        let mut ops = Vec::with_capacity(ops_json.len());
        for item in ops_json {
            let effect = WorldEffect::from_json(item).map_err(|err| {
                PatchError::validation("INVALID_PATCH", format!("ops 非法：{}", err.message))
            })?;
            ops.push(effect);
        }
        Ok(Self {
            patch_id,
            session_id,
            base_rev,
            ops,
        })
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("schema_version", Json::from(1u32)),
            ("patch_id", Json::from(self.patch_id.clone())),
            ("session_id", Json::from(self.session_id.clone())),
            ("base_rev", Json::from(self.base_rev)),
            (
                "ops",
                Json::Array(self.ops.iter().map(WorldEffect::to_json).collect()),
            ),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LintIssue {
    pub op_index: usize,
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LintReport {
    pub patch_id: String,
    pub ok: bool,
    pub checked_ops: usize,
    pub issues: Vec<LintIssue>,
}

/// 结构/注册表层 lint（不依赖世界状态；引用存在性在 preview/apply/commit 检查）。
pub fn lint_patch(patch: &Patch) -> Result<LintReport, PatchError> {
    lint_patch_with_registry(patch, &VariableRegistry::default_m4())
}

pub fn lint_patch_with_registry(
    patch: &Patch,
    registry: &VariableRegistry,
) -> Result<LintReport, PatchError> {
    if patch.patch_id.trim().is_empty() || patch.session_id.trim().is_empty() {
        return Err(PatchError::validation(
            "INVALID_PATCH",
            "patch_id/session_id 不能为空",
        ));
    }
    if patch.ops.is_empty() {
        return Err(PatchError::validation("EMPTY_OPS", "ops 不能为空"));
    }
    let mut issues = Vec::new();
    for (index, op) in patch.ops.iter().enumerate() {
        match registry.classify(&op.path) {
            Ok((_, kind)) => {
                if op.op != EffectOp::Remove {
                    if let Err(err) = kind.validate(&op.value) {
                        issues.push(LintIssue {
                            op_index: index,
                            code: err.code(),
                            path: op.path.clone(),
                            message: err.to_string(),
                        });
                    }
                }
            }
            Err(err) => issues.push(LintIssue {
                op_index: index,
                code: err.code(),
                path: op.path.clone(),
                message: err.to_string(),
            }),
        }
    }
    let ok = issues.is_empty();
    Ok(LintReport {
        patch_id: patch.patch_id.clone(),
        ok,
        checked_ops: patch.ops.len(),
        issues,
    })
}

/// 单条变更的前后值。
#[derive(Debug, Clone, PartialEq)]
pub struct DiffEntry {
    pub op: String,
    pub path: String,
    pub before: Option<Json>,
    pub after: Option<Json>,
}

/// 预览结果（只读，不写状态）。
#[derive(Debug, Clone, PartialEq)]
pub struct PatchPreview {
    pub patch_id: String,
    pub before_rev: u64,
    pub after_rev: u64,
    pub diff: Vec<DiffEntry>,
    pub effects: Vec<WorldEffect>,
}

/// 单字段写入（add/replace/remove）；返回 (before, after)。关系顶层与 quality 子对象共用。
fn write_field_value(
    map: &mut BTreeMap<String, Json>,
    field: &str,
    op: &WorldEffect,
) -> Result<(Option<Json>, Option<Json>), PatchError> {
    let before = map.get(field).cloned();
    let after = match op.op {
        EffectOp::Remove => {
            if map.remove(field).is_none() {
                return Err(PatchError::validation(
                    "INVALID_REMOVE",
                    format!("remove 目标不存在：{field}"),
                ));
            }
            None
        }
        EffectOp::Add | EffectOp::Replace => {
            map.insert(field.to_string(), op.value.clone());
            Some(op.value.clone())
        }
    };
    Ok((before, after))
}

/// 核心校验+应用器：把 ops 应用到 state 的克隆上；任何非法即整体拒绝。
pub fn apply_ops_to_state(
    state: &WorldState,
    base_rev: u64,
    ops: &[WorldEffect],
    registry: &VariableRegistry,
) -> Result<(WorldState, Vec<DiffEntry>), PatchError> {
    if state.rev != base_rev {
        return Err(PatchError::conflict(
            "BASE_REV_MISMATCH",
            format!(
                "patch.base_rev={base_rev} 与当前世界 rev={} 不匹配",
                state.rev
            ),
        ));
    }
    let mut next = state.clone();
    let mut diff = Vec::with_capacity(ops.len());
    for op in ops {
        let (target, kind) = registry.classify(&op.path)?;
        if op.op != EffectOp::Remove {
            kind.validate(&op.value)?;
        }
        match &target {
            Target::WorldVar { key } => {
                let variables = &mut next.variables;
                let entry = variables
                    .entry("world".to_string())
                    .or_insert_with(|| Json::Object(BTreeMap::new()));
                let Json::Object(map) = entry else {
                    return Err(PatchError::validation(
                        "TYPE_MISMATCH",
                        "variables.world 不是对象",
                    ));
                };
                let before = map.get(key).cloned();
                let after = match op.op {
                    EffectOp::Remove => {
                        if map.remove(key).is_none() {
                            return Err(PatchError::validation(
                                "INVALID_REMOVE",
                                format!("remove 目标不存在：{key}"),
                            ));
                        }
                        None
                    }
                    EffectOp::Add | EffectOp::Replace => {
                        map.insert(key.clone(), op.value.clone());
                        Some(op.value.clone())
                    }
                };
                diff.push(DiffEntry {
                    op: op.op.as_str().to_string(),
                    path: op.path.clone(),
                    before,
                    after,
                });
            }
            Target::EntityField { entity_id, field } => {
                if !next.entities.contains_key(entity_id) {
                    return Err(PatchError::validation(
                        "REFERENCE_NOT_FOUND",
                        format!("实体不存在：{entity_id}"),
                    ));
                }
                let Some(entity) = next.entities.get_mut(entity_id) else {
                    return Err(PatchError::validation("REFERENCE_NOT_FOUND", "实体不存在"));
                };
                let Json::Object(entity_map) = entity else {
                    return Err(PatchError::validation("INVALID_OP", "实体记录不是对象"));
                };
                let dynamic = entity_map
                    .entry("dynamic_state".to_string())
                    .or_insert_with(|| Json::Object(BTreeMap::new()));
                let Json::Object(map) = dynamic else {
                    return Err(PatchError::validation(
                        "INVALID_OP",
                        "dynamic_state 不是对象",
                    ));
                };
                let before = map.get(field).cloned();
                let after = match op.op {
                    EffectOp::Remove => {
                        if map.remove(field).is_none() {
                            return Err(PatchError::validation(
                                "INVALID_REMOVE",
                                format!("remove 目标不存在：{field}"),
                            ));
                        }
                        None
                    }
                    EffectOp::Add | EffectOp::Replace => {
                        map.insert(field.clone(), op.value.clone());
                        Some(op.value.clone())
                    }
                };
                diff.push(DiffEntry {
                    op: op.op.as_str().to_string(),
                    path: op.path.clone(),
                    before,
                    after,
                });
            }
            Target::RelationshipField { rel_id, field } => {
                if !next.relationships.contains_key(rel_id) {
                    return Err(PatchError::validation(
                        "REFERENCE_NOT_FOUND",
                        format!("关系不存在：{rel_id}"),
                    ));
                }
                let Some(rel) = next.relationships.get_mut(rel_id) else {
                    return Err(PatchError::validation("REFERENCE_NOT_FOUND", "关系不存在"));
                };
                let Json::Object(map) = rel else {
                    return Err(PatchError::validation("INVALID_OP", "关系记录不是对象"));
                };
                // M3.2-S6（G7）：五变量落在 `relationships.<key>.quality.<field>`（与 RelationshipTrack /
                // S5 turn_delta 读取口径一致）；stage/label 仍在关系顶层。
                let (before, after) = if RELATIONSHIP_QUALITY_FIELDS.contains(&field.as_str()) {
                    let quality = map
                        .entry("quality".to_string())
                        .or_insert_with(|| Json::Object(BTreeMap::new()));
                    let Json::Object(qmap) = quality else {
                        return Err(PatchError::validation(
                            "TYPE_MISMATCH",
                            "关系 quality 不是对象",
                        ));
                    };
                    write_field_value(qmap, field, op)?
                } else {
                    write_field_value(map, field, op)?
                };
                diff.push(DiffEntry {
                    op: op.op.as_str().to_string(),
                    path: op.path.clone(),
                    before,
                    after,
                });
            }
            Target::GarmentField {
                entity_id,
                garment_id,
                field,
            } => {
                if !next.entities.contains_key(entity_id) {
                    return Err(PatchError::validation(
                        "REFERENCE_NOT_FOUND",
                        format!("实体不存在：{entity_id}"),
                    ));
                }
                let Some(entity) = next.entities.get_mut(entity_id) else {
                    return Err(PatchError::validation("REFERENCE_NOT_FOUND", "实体不存在"));
                };
                let Json::Object(entity_map) = entity else {
                    return Err(PatchError::validation("INVALID_OP", "实体记录不是对象"));
                };
                let garments = entity_map
                    .entry("garments".to_string())
                    .or_insert_with(|| Json::Object(BTreeMap::new()));
                let Json::Object(garments_map) = garments else {
                    return Err(PatchError::validation("INVALID_OP", "garments 不是对象"));
                };
                let Some(record) = garments_map.get(garment_id).cloned() else {
                    return Err(PatchError::validation(
                        "REFERENCE_NOT_FOUND",
                        format!("衣物不存在：{garment_id}"),
                    ));
                };
                if op.op == EffectOp::Remove {
                    return Err(PatchError::validation(
                        "GARMENT_FIELD_REQUIRED",
                        "衣物字段不能删除，只能改值（衣物不会凭空消失）",
                    ));
                }
                let before_state = world_core::GarmentState::from_json(&record)
                    .map_err(|err| PatchError::validation(err.code, err.message))?;
                let mut after_state = before_state.clone();
                match field.as_str() {
                    "worn_by" => {
                        after_state.worn_by = op.value.as_str().unwrap_or_default().to_string();
                    }
                    "slot" => {
                        after_state.slot = op
                            .value
                            .as_str()
                            .and_then(world_core::GarmentSlot::parse)
                            .ok_or_else(|| {
                                PatchError::validation("TYPE_MISMATCH", "slot 枚举非法")
                            })?;
                    }
                    "position" => {
                        after_state.position = op
                            .value
                            .as_str()
                            .and_then(world_core::GarmentPosition::parse)
                            .ok_or_else(|| {
                                PatchError::validation("TYPE_MISMATCH", "position 枚举非法")
                            })?;
                    }
                    "open_state" => {
                        after_state.open_state = op
                            .value
                            .as_str()
                            .and_then(world_core::OpenState::parse)
                            .ok_or_else(|| {
                                PatchError::validation("TYPE_MISMATCH", "open_state 枚举非法")
                            })?;
                    }
                    "covered" => {
                        after_state.covered = op.value.as_bool().ok_or_else(|| {
                            PatchError::validation("TYPE_MISMATCH", "covered 需要布尔值")
                        })?;
                    }
                    "strain" => {
                        let raw = op.value.as_i64().ok_or_else(|| {
                            PatchError::validation("TYPE_MISMATCH", "strain 需要整数")
                        })?;
                        if !(0..=3).contains(&raw) {
                            return Err(PatchError::validation(
                                "OUT_OF_RANGE",
                                "strain 必须在 0..=3 档",
                            ));
                        }
                        after_state.strain = raw as u8;
                    }
                    other => {
                        return Err(PatchError::validation(
                            "UNKNOWN_PATH",
                            format!("未注册的衣物字段：{other}"),
                        ));
                    }
                }
                world_core::validate_transition(Some(&before_state), &after_state)
                    .map_err(|err| PatchError::validation(err.code, err.message))?;
                let Some(Json::Object(record_map)) = garments_map.get_mut(garment_id) else {
                    return Err(PatchError::validation("INVALID_OP", "衣物记录不是对象"));
                };
                let before = record_map.get(field).cloned();
                record_map.insert(field.clone(), op.value.clone());
                diff.push(DiffEntry {
                    op: op.op.as_str().to_string(),
                    path: op.path.clone(),
                    before,
                    after: Some(op.value.clone()),
                });
            }
        }
    }
    next.rev = base_rev + 1;
    Ok((next, diff))
}

/// 只读预览（默认注册表）。
pub fn preview_patch(state: &WorldState, patch: &Patch) -> Result<PatchPreview, PatchError> {
    preview_patch_with_registry(state, patch, &VariableRegistry::default_m4())
}

pub fn preview_patch_with_registry(
    state: &WorldState,
    patch: &Patch,
    registry: &VariableRegistry,
) -> Result<PatchPreview, PatchError> {
    if patch.ops.is_empty() {
        return Err(PatchError::validation("EMPTY_OPS", "ops 不能为空"));
    }
    let (after, diff) = apply_ops_to_state(state, patch.base_rev, &patch.ops, registry)?;
    Ok(PatchPreview {
        patch_id: patch.patch_id.clone(),
        before_rev: state.rev,
        after_rev: after.rev,
        diff,
        effects: patch.ops.clone(),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyResult {
    pub patch_id: String,
    pub before_rev: u64,
    pub after_rev: u64,
    pub diff: Vec<DiffEntry>,
    pub event_id: String,
}

fn sanitize_event_part(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// 作者/调试/被允许路径：校验 base_rev 匹配后，经 save store 单事务写回新状态与审计事件。
pub fn apply_patch(save: &mut SaveStore, patch: &Patch) -> Result<ApplyResult, PatchError> {
    apply_patch_with_registry(save, patch, &VariableRegistry::default_m4())
}

pub fn apply_patch_with_registry(
    save: &mut SaveStore,
    patch: &Patch,
    registry: &VariableRegistry,
) -> Result<ApplyResult, PatchError> {
    if patch.patch_id.trim().is_empty() || patch.session_id.trim().is_empty() {
        return Err(PatchError::validation(
            "INVALID_PATCH",
            "patch_id/session_id 不能为空",
        ));
    }
    if patch.ops.is_empty() {
        return Err(PatchError::validation("EMPTY_OPS", "ops 不能为空"));
    }
    let record = save
        .load_state()?
        .ok_or_else(|| PatchError::NotFound("尚无世界状态".to_string()))?;
    let (mut after, diff) =
        apply_ops_to_state(&record.state, patch.base_rev, &patch.ops, registry)?;
    let now = now_iso8601();
    let event_id = format!(
        "evt-patch-{}-rev{}",
        sanitize_event_part(&patch.patch_id),
        after.rev
    );
    let event = Json::object(vec![
        ("event_id", Json::from(event_id.clone())),
        ("world_id", Json::from(after.world_id.clone())),
        ("rev", Json::from(after.rev)),
        ("kind", Json::from("apply_patch")),
        ("session_id", Json::from(patch.session_id.clone())),
        ("patch_id", Json::from(patch.patch_id.clone())),
        (
            "effects",
            Json::Array(patch.ops.iter().map(WorldEffect::to_json).collect()),
        ),
        ("created_at", Json::from(now.clone())),
    ]);
    after.events.push(event.clone());
    let tx = save.begin()?;
    tx.save_state(&after)?;
    tx.append_event(&event, &now)?;
    tx.commit()?;
    Ok(ApplyResult {
        patch_id: patch.patch_id.clone(),
        before_rev: record.rev,
        after_rev: after.rev,
        diff,
        event_id,
    })
}

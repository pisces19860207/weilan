// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜现实通用规则、世界书 NPC 解析/自治、系统实体结算、生理/关系桥接、感知隔离与基础科学最小底座（M3）。
//!
//! 零第三方依赖（仅依赖 workspace 内 crate），保持 `#![forbid(unsafe_code)]`；
//! 不写死题材规则、不碰 LLM、不直连 UI；所有推演确定性、由世界模型显式驱动。
#![forbid(unsafe_code)]

pub mod body_bias;
pub mod body_topology;
pub mod causality;
pub mod error;
pub mod garment;
pub mod lore_gate;
pub mod npc;
pub mod perception;
pub mod physiology;
pub mod relationship;
pub mod rule;
pub mod science;
pub mod science_tables;
pub mod system;
pub mod turn_delta;

/// 供 M0 workspace 冒烟测试引用的 crate 标识。
pub const CRATE_NAME: &str = "world-rules";

pub use body_bias::{BodyGate, gate_action};
pub use body_topology::{
    NEUTRAL_FOLD_REACH_CM, NEUTRAL_TORSO_CM, TopologyConflict, check_topology,
    self_fellatio_reachable,
};
pub use error::{RuleError, codes};
pub use garment::{GarmentGate, gate_garment_action};
pub use lore_gate::{LoreConflict, LoreGateReport, append_lore_slice, gate_candidate};
pub use npc::{
    CoreReadout, NeuronProfile, NeuronSink, NeuronTier, NpcAction, NpcAutonomyContext,
    NpcAutonomyOptions, NpcAutonomyOutcome, NpcCleanupReport, NpcImportOutcome, NpcMappingReport,
    NpcProfile, NpcScheduleSlot, NpcSource, ParsedNpc, advance_npc_autonomy,
    advance_npc_autonomy_with_readouts, is_npc_entry, parse_npc_entry, register_lore_npcs,
    unregister_lore_npcs,
};
pub use perception::{
    PerceptionFilter, PlayerView, append_body_slice, body_labels, build_player_view,
    build_player_view_with_body, learn_event_from_log,
};
pub use physiology::{
    PhysiologyUpdateContext, PhysiologyUpdateOutcome, PhysiologyUpdateRecord, update_physiology,
};
pub use relationship::{
    RelationshipAction, RelationshipOutcome, RelationshipRequest, evaluate_relationship,
    evaluate_relationship_with_readout,
};
pub use rule::{RuleCategory, RuleContext, RuleMeta, RuleOutput, RuleRegistry};
pub use science::{
    Aabb, Activity, Calendar, Clock, CollisionTier, DayPhase, Direction8, DurationUnit,
    Environment, FixedClock, FixedPoint, LengthUnit, MassUnit, PhysiologyInputs, PhysiologyOutcome,
    PhysiologyState, Point2, Precipitation, ScienceReadout, box_volume_cm3,
    celsius_x10_to_fahrenheit_x10, clamp_i64, clamp_unit, context_rng, convert_duration,
    convert_length, convert_mass, decay_cooldown, direction8, distance_cm,
    evaporation_rate_permille, fall_tier, free_fall_speed_cm_s, isqrt_u128, kinematics_1d_cm,
    lerp_milli, line_of_sight, permille, reachable, roll_percent, segment_intersects_aabb,
    segments_intersect, step_physiology, weighted_pick, wind_chill_c_x10, within_radius,
    within_tolerance,
};
pub use system::{
    Effect, EffectOp, SettleContext, SettlementBatch, SettlementOutcome, SettlementTiming,
    SystemAction, SystemEntity, SystemEventType, SystemRule, SystemRuntime, SystemVisibility,
    TriggerKind, TriggerSpec, settle_all_systems, settle_all_systems_with_readouts, settle_system,
    settle_system_with_bias,
};
pub use turn_delta::{
    SLICE_BUDGET_CHARS, TurnDelta, append_feedback_slice, event_expired, relationship_line,
    scene_line,
};

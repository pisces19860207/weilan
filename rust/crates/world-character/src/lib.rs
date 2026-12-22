// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜人物与关系层（M2-CHARACTER 最小闭环）。
//!
//! - `EntityCard` / `RoleType` / 详细档案分区 / 锚定七维 / 偏好卡 / `Persona` / `PersonaSnapshot`；
//! - 基础喜欢值（身体 0–60 + 性癖 0–25 + 内在 0–15，双线独立、四型反应、档位、双向匹配）；
//! - `RelationshipTrack` 关系轨迹状态机（0–6 / X / 4′）。
//!
//! 本 crate 零第三方依赖（仅依赖 workspace 内 `world-core`），保持 `#![forbid(unsafe_code)]`；
//! 不设 orientation 字段、不锚性取向；不接 UI/LLM/世界 tick。
#![forbid(unsafe_code)]

pub mod anchor;
pub mod entity;
pub mod error;
pub mod l1;
pub mod matching;
pub mod persona;
pub mod preferences;
pub mod track;

#[cfg(test)]
mod tests;

pub const CRATE_NAME: &str = "world-character";

pub use anchor::{AnchorProfile, Dimension, Kink, KinkRole, NormalizationNote};
pub use entity::{
    ADULT_AGE, DETAIL_SECTIONS, EntityCard, Identity, MAX_AGE, NormalizationReport, RoleType,
};
pub use error::{CharacterError, codes};
pub use l1::{
    L1_MAX_SELECTED, L1_MIN_SELECTED, L1_TAGS, is_known_l1_tag, validate_l1_tags,
    validate_preference_tags,
};
pub use matching::{
    AttractionScore, BehaviorTendency, DualMatch, FirstBehavior, IdentityFit, InnerEvent,
    InnerInitialBreakdown, InnerInitialInput, LikingTier, MatchConfig, PreMeeting, QualityDefaults,
    ReactionType, match_pair, match_pair_symmetric_input, score_one,
};
pub use persona::{Persona, PersonaSnapshot, strip_private_fields, validate_private_path};
pub use preferences::Preferences;
pub use track::{
    KNOWN_TRIGGER_CARDS, RelationshipQuality, RelationshipStage, RelationshipTrack,
    ReturnConditions, TrackEvent, is_known_trigger_card,
};

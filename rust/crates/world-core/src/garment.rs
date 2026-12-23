// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4：衣物状态机的最小数据载体与合法转移表（清单 §五.1 `garment` 缺口）。
//!
//! 口径：
//! - 衣物按实体挂载在实体记录的 `garments` 对象里：`garments.<garment_id> = GarmentState`；
//! - 只有离散档位（`position` / `open_state` / `slot` 枚举，`strain` 0–3 整数档），不做布料/流体求解；
//! - 转移表只有一份，放在 `world-core`：`world-patch` 写入时直接调用 [`validate_transition`] 拒绝非法转移，
//!   `world-rules` 的动作前置 gate 与冲突描写检查复用同一张表（`world-rules` 的 dev-dependency 是
//!   `world-patch`，因此 `world-patch` 不能反向依赖 `world-rules`；单一来源放这里避免两套规则漂移）；
//! - 旧存档实体没有 `garments` 键时视为空表，不影响加载与序列化。
#![forbid(unsafe_code)]

use crate::json::Json;
use std::collections::BTreeMap;

/// 可经 `world-patch` 写入的衣物字段（白名单）。
pub const GARMENT_FIELDS: [&str; 6] = [
    "worn_by",
    "slot",
    "position",
    "open_state",
    "covered",
    "strain",
];

/// 衣物槽位（离散枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GarmentSlot {
    /// 上身（上衣/外套/内搭）。
    Upper,
    /// 下身长裤（有裤腰、裤缝/拉链）。
    Lower,
    /// 短裤（运动/迷彩/休闲短裤：裤腰 + 裤管口）。
    Shorts,
    /// 内裤（有腰带/压痕）。
    Underwear,
    /// 腰部（腰带/束带/腰带压痕来源）。
    Waist,
    /// 鞋袜类（只允许 穿着 ↔ 脱下）。
    Shoes,
}

impl GarmentSlot {
    pub const ALL: [GarmentSlot; 6] = [
        Self::Upper,
        Self::Lower,
        Self::Shorts,
        Self::Underwear,
        Self::Waist,
        Self::Shoes,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Shorts => "shorts",
            Self::Underwear => "underwear",
            Self::Waist => "waist",
            Self::Shoes => "shoes",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.as_str() == raw)
    }

    /// 是否有「裤腰可下拉 / 半脱」结构（长裤、短裤、内裤）。
    pub fn is_lower_like(self) -> bool {
        matches!(self, Self::Lower | Self::Shorts | Self::Underwear)
    }

    /// 是否有裤缝/拉链开口（长裤、短裤）。
    pub fn has_fly(self) -> bool {
        matches!(self, Self::Lower | Self::Shorts)
    }

    /// 是否有口袋（手可入兜）。
    pub fn has_pocket(self) -> bool {
        matches!(self, Self::Upper | Self::Lower | Self::Shorts)
    }
}

/// 衣物位置档位（相邻档位才可一步转移）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GarmentPosition {
    /// 正常穿着。
    Worn,
    /// 短裤裤管口掀开/裤腿开口（只对 `Shorts`）。
    LegOpen,
    /// 裤腰下拉、卡在大腿。
    WaistDownThigh,
    /// 裤腰下拉、卡在膝盖。
    WaistDownKnee,
    /// 脱到脚踝。
    AtAnkles,
    /// 已脱除（衣物不在身上，但衣物仍在世界状态里，没有消失）。
    Removed,
}

impl GarmentPosition {
    pub const ALL: [GarmentPosition; 6] = [
        Self::Worn,
        Self::LegOpen,
        Self::WaistDownThigh,
        Self::WaistDownKnee,
        Self::AtAnkles,
        Self::Removed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worn => "worn",
            Self::LegOpen => "leg_open",
            Self::WaistDownThigh => "waist_down_thigh",
            Self::WaistDownKnee => "waist_down_knee",
            Self::AtAnkles => "at_ankles",
            Self::Removed => "removed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pos| pos.as_str() == raw)
    }

    /// 裤腰下拉链上的档位秩：worn=0 → 大腿=1 → 膝盖=2 → 脚踝=3 → removed=4。
    /// `LegOpen` 不在链上（单独处理）。
    pub fn chain_rank(self) -> Option<u8> {
        match self {
            Self::Worn => Some(0),
            Self::WaistDownThigh => Some(1),
            Self::WaistDownKnee => Some(2),
            Self::AtAnkles => Some(3),
            Self::Removed => Some(4),
            Self::LegOpen => None,
        }
    }

    /// 是否还（部分）穿在身上。
    pub fn is_on_body(self) -> bool {
        !matches!(self, Self::Removed)
    }
}

/// 衣物开口/手部状态（离散枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OpenState {
    None,
    /// 拉链拉开。
    ZipperOpen,
    /// 裤缝（前缝）敞开。
    SeamOpen,
    /// 短裤裤管口掀开/掀开露出。
    HemOpen,
    /// 手在口袋/裤兜里。
    HandInPocket,
}

impl OpenState {
    pub const ALL: [OpenState; 5] = [
        Self::None,
        Self::ZipperOpen,
        Self::SeamOpen,
        Self::HemOpen,
        Self::HandInPocket,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ZipperOpen => "zipper_open",
            Self::SeamOpen => "seam_open",
            Self::HemOpen => "hem_open",
            Self::HandInPocket => "hand_in_pocket",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == raw)
    }
}

/// 一件衣物的完整状态（6 个白名单字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GarmentState {
    /// 穿着者实体 id（空串视为无人穿，仅 `removed` 允许）。
    pub worn_by: String,
    pub slot: GarmentSlot,
    pub position: GarmentPosition,
    pub open_state: OpenState,
    /// 是否仍在遮盖（`removed` 必为 false；`hand_in_pocket` 必为 true）。
    pub covered: bool,
    /// 布料张力档位 0–3（0 松弛，3 绷紧）。
    pub strain: u8,
}

/// 衣物状态机结构化错误（稳定错误码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GarmentError {
    pub code: &'static str,
    pub message: String,
}

impl GarmentError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for GarmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GarmentError {}

/// 状态机错误码（`world-patch` 会把它们原样作为 Patch 错误码返回）。
pub mod codes {
    pub const ILLEGAL_TRANSITION: &str = "GARMENT_ILLEGAL_TRANSITION";
    pub const INVALID_COMBINATION: &str = "GARMENT_INVALID_COMBINATION";
    pub const SLOT_IMMUTABLE: &str = "GARMENT_SLOT_IMMUTABLE";
    pub const WEARER_LOCKED: &str = "GARMENT_WEARER_LOCKED";
    pub const INITIAL_STATE_INVALID: &str = "GARMENT_INITIAL_STATE_INVALID";
    pub const FIELD_TYPE: &str = "GARMENT_FIELD_TYPE";
    pub const NOT_FOUND: &str = "GARMENT_NOT_FOUND";
    pub const FIELD_REQUIRED: &str = "GARMENT_FIELD_REQUIRED";
}

impl GarmentState {
    /// 从 JSON 解析（缺字段/类型错均返回稳定错误码）。
    pub fn from_json(value: &Json) -> Result<Self, GarmentError> {
        let obj = value
            .as_object()
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "衣物记录必须是对象"))?;
        let worn_by = obj
            .get("worn_by")
            .and_then(Json::as_str)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "worn_by 必须是字符串"))?
            .to_string();
        let slot = obj
            .get("slot")
            .and_then(Json::as_str)
            .and_then(GarmentSlot::parse)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "slot 非法"))?;
        let position = obj
            .get("position")
            .and_then(Json::as_str)
            .and_then(GarmentPosition::parse)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "position 非法"))?;
        let open_state = obj
            .get("open_state")
            .and_then(Json::as_str)
            .and_then(OpenState::parse)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "open_state 非法"))?;
        let covered = obj
            .get("covered")
            .and_then(Json::as_bool)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "covered 必须是布尔值"))?;
        let strain_raw = obj
            .get("strain")
            .and_then(Json::as_i64)
            .ok_or_else(|| GarmentError::new(codes::FIELD_TYPE, "strain 必须是整数"))?;
        if !(0..=3).contains(&strain_raw) {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "strain 必须在 0..=3 档",
            ));
        }
        let state = Self {
            worn_by,
            slot,
            position,
            open_state,
            covered,
            strain: strain_raw as u8,
        };
        state.check_combination()?;
        Ok(state)
    }

    pub fn to_json(&self) -> Json {
        Json::Object(BTreeMap::from([
            ("covered".to_string(), Json::Bool(self.covered)),
            (
                "open_state".to_string(),
                Json::from(self.open_state.as_str().to_string()),
            ),
            (
                "slot".to_string(),
                Json::from(self.slot.as_str().to_string()),
            ),
            ("strain".to_string(), Json::from(self.strain as i64)),
            ("worn_by".to_string(), Json::from(self.worn_by.clone())),
            (
                "position".to_string(),
                Json::from(self.position.as_str().to_string()),
            ),
        ]))
    }

    /// 组合约束（单独一个状态自身就要成立的约束）。
    pub fn check_combination(&self) -> Result<(), GarmentError> {
        if self.worn_by.trim().is_empty() && self.position != GarmentPosition::Removed {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "穿着状态必须指定 worn_by；worn_by 为空只允许 removed",
            ));
        }
        if self.position == GarmentPosition::Removed && self.covered {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "removed 状态 covered 必须为 false",
            ));
        }
        if self.position == GarmentPosition::LegOpen && self.slot != GarmentSlot::Shorts {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "leg_open 只对短裤（shorts）槽位合法",
            ));
        }
        if !self.slot.is_lower_like()
            && !matches!(
                self.position,
                GarmentPosition::Worn | GarmentPosition::Removed
            )
        {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "该槽位只允许 worn 或 removed",
            ));
        }
        let leg_open_hem =
            self.position == GarmentPosition::LegOpen && self.open_state == OpenState::HemOpen;
        if self.position != GarmentPosition::Worn
            && !leg_open_hem
            && self.open_state != OpenState::None
        {
            return Err(GarmentError::new(
                codes::INVALID_COMBINATION,
                "非 worn 状态不能保持开口/手在口袋",
            ));
        }
        match self.open_state {
            OpenState::None => {}
            OpenState::ZipperOpen | OpenState::SeamOpen => {
                if self.position != GarmentPosition::Worn || !self.slot.has_fly() {
                    return Err(GarmentError::new(
                        codes::INVALID_COMBINATION,
                        "拉链/裤缝开口要求 worn 且槽位为长裤或短裤",
                    ));
                }
            }
            OpenState::HemOpen => {
                if self.slot != GarmentSlot::Shorts || self.position != GarmentPosition::LegOpen {
                    return Err(GarmentError::new(
                        codes::INVALID_COMBINATION,
                        "hem_open 要求短裤且 position=leg_open",
                    ));
                }
            }
            OpenState::HandInPocket => {
                if self.position != GarmentPosition::Worn
                    || !self.covered
                    || !self.slot.has_pocket()
                {
                    return Err(GarmentError::new(
                        codes::INVALID_COMBINATION,
                        "hand_in_pocket 要求 position=worn、covered=true 且有口袋的槽位",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// 读取实体记录里的衣物表；旧存档没有 `garments` 键时回落空表，单条非法记录跳过（不中断读取）。
pub fn garments_of_entity(entity: &Json) -> BTreeMap<String, GarmentState> {
    let mut out = BTreeMap::new();
    let Some(map) = entity.get("garments").and_then(Json::as_object) else {
        return out;
    };
    for (id, raw) in map {
        if let Ok(state) = GarmentState::from_json(raw) {
            out.insert(id.clone(), state);
        }
    }
    out
}

/// 校验从 `before` 到 `after` 的一步转移是否合法。
///
/// `before = None` 表示新建衣物：只允许以 `worn` 起始（衣物不会凭空出现在半脱/脱除档）。
pub fn validate_transition(
    before: Option<&GarmentState>,
    after: &GarmentState,
) -> Result<(), GarmentError> {
    after.check_combination()?;
    let Some(before) = before else {
        if after.position != GarmentPosition::Worn {
            return Err(GarmentError::new(
                codes::INITIAL_STATE_INVALID,
                "新建衣物只能以 position=worn 起始（衣物不会凭空处于半脱/脱除状态）",
            ));
        }
        return Ok(());
    };
    if before.slot != after.slot {
        return Err(GarmentError::new(
            codes::SLOT_IMMUTABLE,
            "slot 建档后不可改写",
        ));
    }
    if before.worn_by != after.worn_by
        && !(before.position == GarmentPosition::Removed
            && after.position == GarmentPosition::Removed)
    {
        return Err(GarmentError::new(
            codes::WEARER_LOCKED,
            "worn_by 只能在该衣物已 removed 时转交",
        ));
    }
    if before.position == after.position {
        return Ok(());
    }
    match (before.position, after.position) {
        (GarmentPosition::Worn, GarmentPosition::LegOpen)
        | (GarmentPosition::LegOpen, GarmentPosition::Worn) => {
            if after.slot != GarmentSlot::Shorts {
                return Err(GarmentError::new(
                    codes::ILLEGAL_TRANSITION,
                    "leg_open 只对短裤槽位合法",
                ));
            }
            Ok(())
        }
        (GarmentPosition::LegOpen, _) | (_, GarmentPosition::LegOpen) => Err(GarmentError::new(
            codes::ILLEGAL_TRANSITION,
            "leg_open 只能与 worn 相邻互换",
        )),
        _ => {
            if !before.slot.is_lower_like() {
                let ok = matches!(
                    (before.position, after.position),
                    (GarmentPosition::Worn, GarmentPosition::Removed)
                        | (GarmentPosition::Removed, GarmentPosition::Worn)
                );
                return if ok {
                    Ok(())
                } else {
                    Err(GarmentError::new(
                        codes::ILLEGAL_TRANSITION,
                        "该槽位只允许 worn ↔ removed",
                    ))
                };
            }
            let (Some(a), Some(b)) = (before.position.chain_rank(), after.position.chain_rank())
            else {
                return Err(GarmentError::new(
                    codes::ILLEGAL_TRANSITION,
                    "非法的位置转移",
                ));
            };
            let step = a.abs_diff(b);
            if step != 1 {
                return Err(GarmentError::new(
                    codes::ILLEGAL_TRANSITION,
                    format!(
                        "位置必须逐档转移（{} → {} 跨了 {step} 档）",
                        before.position.as_str(),
                        after.position.as_str()
                    ),
                ));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pants(position: GarmentPosition, open_state: OpenState) -> GarmentState {
        GarmentState {
            worn_by: "player".to_string(),
            slot: GarmentSlot::Lower,
            position,
            open_state,
            covered: position != GarmentPosition::Removed,
            strain: 0,
        }
    }

    fn shorts(position: GarmentPosition, open_state: OpenState) -> GarmentState {
        GarmentState {
            worn_by: "player".to_string(),
            slot: GarmentSlot::Shorts,
            position,
            open_state,
            covered: position != GarmentPosition::Removed,
            strain: 1,
        }
    }

    #[test]
    fn json_roundtrip_and_empty_garments_fallback() {
        let state = pants(GarmentPosition::WaistDownKnee, OpenState::None);
        let parsed = GarmentState::from_json(&state.to_json()).expect("回读");
        assert_eq!(parsed, state);

        // 旧实体没有 garments 键 → 空表（不报错、不改变实体其他字段）。
        let entity = Json::object(vec![
            ("entity_id", Json::from("player")),
            ("dynamic_state", Json::object(vec![])),
        ]);
        let map = entity
            .get("garments")
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        assert!(map.is_empty());
        assert!(entity.get("dynamic_state").is_some());
    }

    #[test]
    fn adjacency_only() {
        for (from, to, ok) in [
            (GarmentPosition::Worn, GarmentPosition::WaistDownThigh, true),
            (
                GarmentPosition::WaistDownThigh,
                GarmentPosition::WaistDownKnee,
                true,
            ),
            (
                GarmentPosition::WaistDownKnee,
                GarmentPosition::AtAnkles,
                true,
            ),
            (GarmentPosition::AtAnkles, GarmentPosition::Removed, true),
            (GarmentPosition::Worn, GarmentPosition::AtAnkles, false),
            (GarmentPosition::Worn, GarmentPosition::Removed, false),
            (
                GarmentPosition::WaistDownKnee,
                GarmentPosition::Removed,
                false,
            ),
            (
                GarmentPosition::Removed,
                GarmentPosition::WaistDownThigh,
                false,
            ),
        ] {
            let before = pants(from, OpenState::None);
            let after = pants(to, OpenState::None);
            let res = validate_transition(Some(&before), &after);
            assert_eq!(res.is_ok(), ok, "{from:?} -> {to:?}: {res:?}");
            if let Err(err) = res {
                assert_eq!(err.code, codes::ILLEGAL_TRANSITION);
            }
        }
    }

    #[test]
    fn shorts_leg_open_rules_and_combinations() {
        // 短裤 worn ↔ leg_open(hem_open) 合法；长裤不允许 leg_open。
        let worn = shorts(GarmentPosition::Worn, OpenState::None);
        let open = shorts(GarmentPosition::LegOpen, OpenState::HemOpen);
        assert!(validate_transition(Some(&worn), &open).is_ok());
        assert!(validate_transition(Some(&open), &worn).is_ok());
        let bad = GarmentState {
            slot: GarmentSlot::Lower,
            ..open.clone()
        };
        assert_eq!(
            bad.check_combination().expect_err("长裤 leg_open").code,
            codes::INVALID_COMBINATION
        );
        // hand_in_pocket 要求 worn + covered + 有口袋。
        let mut pocket = shorts(GarmentPosition::Worn, OpenState::HandInPocket);
        assert!(pocket.check_combination().is_ok());
        pocket.covered = false;
        assert!(pocket.check_combination().is_err());
        let mut shoes_pocket = GarmentState {
            slot: GarmentSlot::Shoes,
            ..shorts(GarmentPosition::Worn, OpenState::HandInPocket)
        };
        shoes_pocket.covered = true;
        assert!(shoes_pocket.check_combination().is_err());
        // 半脱时不能手在口袋。
        let mut down = shorts(GarmentPosition::WaistDownThigh, OpenState::None);
        down.open_state = OpenState::HandInPocket;
        assert!(down.check_combination().is_err());
    }

    #[test]
    fn slot_and_wearer_locks() {
        let worn = pants(GarmentPosition::Worn, OpenState::None);
        let mut changed = worn.clone();
        changed.slot = GarmentSlot::Shorts;
        assert_eq!(
            validate_transition(Some(&worn), &changed)
                .expect_err("slot 锁")
                .code,
            codes::SLOT_IMMUTABLE
        );
        let mut other_wearer = worn.clone();
        other_wearer.worn_by = "npc-1".to_string();
        assert_eq!(
            validate_transition(Some(&worn), &other_wearer)
                .expect_err("穿着中不可转交")
                .code,
            codes::WEARER_LOCKED
        );
        let removed = pants(GarmentPosition::Removed, OpenState::None);
        let mut handed = removed.clone();
        handed.worn_by = "npc-1".to_string();
        assert!(validate_transition(Some(&removed), &handed).is_ok());
    }

    #[test]
    fn upper_and_shoes_only_worn_or_removed() {
        let mut shirt = GarmentState {
            worn_by: "player".to_string(),
            slot: GarmentSlot::Upper,
            position: GarmentPosition::Worn,
            open_state: OpenState::None,
            covered: true,
            strain: 1,
        };
        let removed = GarmentState {
            position: GarmentPosition::Removed,
            covered: false,
            ..shirt.clone()
        };
        assert!(validate_transition(Some(&shirt), &removed).is_ok());
        shirt.position = GarmentPosition::WaistDownThigh;
        assert!(shirt.check_combination().is_err());
    }

    #[test]
    fn creation_only_from_worn() {
        let worn = pants(GarmentPosition::Worn, OpenState::None);
        assert!(validate_transition(None, &worn).is_ok());
        let half = pants(GarmentPosition::WaistDownThigh, OpenState::None);
        assert_eq!(
            validate_transition(None, &half)
                .expect_err("新建不能半脱")
                .code,
            codes::INITIAL_STATE_INVALID
        );
    }
}

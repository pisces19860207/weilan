// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4：衣物动作前置 gate（清单 §五.1 `garment` 的动作前置层）。
//!
//! 口径：
//! - 与 S3 `body_bias::gate_action` 同构：纯函数 + 固定关键词表，同输入同输出，无随机、无浮点；
//! - 只读世界状态里的衣物表（`entity.garments`），**不改状态**；是否允许生效由调用方决定；
//! - 合法转移表不在本文件重写，直接复用 `world_core::garment::validate_transition`；
//! - 每个拦截都回传稳定原因码与一句可展示的「改正建议」。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::garment::{GarmentPosition, GarmentSlot, GarmentState, OpenState};

/// 衣物动作前置 gate 结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GarmentGate {
    pub blocked: bool,
    pub code: &'static str,
    pub message: String,
    /// 规则层给出的改正方向（空串表示无需改写）。
    pub suggestion: String,
}

impl Default for GarmentGate {
    fn default() -> Self {
        Self::pass()
    }
}

impl GarmentGate {
    pub fn pass() -> Self {
        Self {
            blocked: false,
            code: "",
            message: String::new(),
            suggestion: String::new(),
        }
    }

    fn block(
        code: &'static str,
        message: impl Into<String>,
        suggestion: impl Into<String>,
    ) -> Self {
        Self {
            blocked: true,
            code,
            message: message.into(),
            suggestion: suggestion.into(),
        }
    }
}

fn mentions(text: &str, words: &[&str]) -> bool {
    let lowered = text.to_lowercase();
    words
        .iter()
        .any(|w| text.contains(w) || lowered.contains(&w.to_lowercase()))
}

const EXTRACT: [&str; 6] = ["掏出", "掏", "探出", "露出", "露出来", "抽出来"];
const FLY: [&str; 2] = ["裤缝", "拉链"];
const HEM: [&str; 4] = ["裤腿口", "裤管口", "裤管", "裤腿"];
const WAIST_PULL: [&str; 5] = [
    "下拉裤腰",
    "裤腰下拉",
    "拉下裤腰",
    "褪下裤腰",
    "把裤腰往下拉",
];
const POCKET_HAND: [&str; 8] = [
    "手插兜",
    "插兜",
    "手在口袋",
    "手在裤兜",
    "手伸进裤兜",
    "手伸进口袋",
    "手入兜",
    "手插在兜",
];
const UNDRESS: [&str; 8] = [
    "脱下", "脱掉", "脱光", "褪下", "扯下", "解带", "脱去", "脱了",
];
const LOWER_ACTION: [&str; 5] = ["下拉裤腰", "裤腰下拉", "褪下裤", "半脱", "拉下裤"];

fn wearer_garments<'a>(
    garments: &'a BTreeMap<String, GarmentState>,
    wearer: &str,
) -> Vec<(&'a String, &'a GarmentState)> {
    garments
        .iter()
        .filter(|(_, state)| state.worn_by == wearer && state.position.is_on_body())
        .collect()
}

/// 对一个动作候选做衣物前置门控（只读）。
pub fn gate_garment_action(
    garments: &BTreeMap<String, GarmentState>,
    wearer: &str,
    action: &str,
) -> GarmentGate {
    if action.trim().is_empty() {
        return GarmentGate::pass();
    }
    let on_body = wearer_garments(garments, wearer);

    // 1) 手在口袋时不能同时脱裤（外观完整的衣服不会因为手在兜里就脱下来）。
    let hand_in_pocket = on_body
        .iter()
        .any(|(_, s)| s.open_state == OpenState::HandInPocket);
    let undress_claim = mentions(action, &UNDRESS)
        || mentions(
            action,
            &["裤子已脱", "裤子脱了", "已脱", "全裸", "裤子脱落"],
        );
    if hand_in_pocket && undress_claim {
        return GarmentGate::block(
            "garment.pocket_blocks_undress",
            "手还在兜里，衣物处于手在口袋状态，不能同时脱下/褪下",
            "先把手从口袋抽出（open_state=none），再按相邻档位脱下",
        );
    }

    // 2) 短裤不能靠「下拉裤腰」掏出（出口是裤腿口）。
    if mentions(action, &["短裤"]) && mentions(action, &WAIST_PULL) {
        return GarmentGate::block(
            "garment.shorts_waist_pull",
            "短裤的出口是裤腿口，不是下拉裤腰",
            "短裤：position=leg_open 且 open_state=hem_open 后从裤管口掏出",
        );
    }

    // 3) 只开裤缝/拉链掏出：要求长裤或短裤处于 worn 且已开缝/拉开拉链。
    if mentions(action, &FLY) && mentions(action, &EXTRACT) {
        let fly_garments: Vec<&GarmentState> = on_body
            .iter()
            .map(|(_, s)| *s)
            .filter(|s| s.slot.has_fly())
            .collect();
        let Some(fly) = fly_garments.first() else {
            return GarmentGate::block(
                "garment.no_fly_garment",
                "当前没有可开裤缝/拉链的衣物",
                "先确认下装（lower/shorts）处于 worn",
            );
        };
        if fly.position != GarmentPosition::Worn {
            return GarmentGate::block(
                "garment.fly_requires_worn",
                "裤腰已下拉，不能再用「只开裤缝/拉链」描述",
                "裤腰已不在原位：按当前半脱档位描述，或穿回 worn 再开缝",
            );
        }
        if !matches!(fly.open_state, OpenState::SeamOpen | OpenState::ZipperOpen) {
            return GarmentGate::block(
                "garment.fly_not_open",
                "还没拉开拉链/裤缝就想掏出",
                "先把 open_state 设为 zipper_open 或 seam_open",
            );
        }
    }

    // 4) 短裤裤腿口掏出：要求 shorts 处于 leg_open + hem_open。
    if mentions(action, &HEM) && mentions(action, &EXTRACT) {
        let shorts: Vec<&GarmentState> = on_body
            .iter()
            .map(|(_, s)| *s)
            .filter(|s| s.slot == GarmentSlot::Shorts)
            .collect();
        let Some(short) = shorts.first() else {
            return GarmentGate::block(
                "garment.no_shorts_slot",
                "当前没有短裤槽位的衣物，不能写「从裤腿口掏出」",
                "改用短裤（shorts）槽位，或按长裤裤缝/拉链描述",
            );
        };
        if short.position != GarmentPosition::LegOpen || short.open_state != OpenState::HemOpen {
            return GarmentGate::block(
                "garment.hem_not_open",
                "短裤裤管口没有掀开",
                "先设 position=leg_open、open_state=hem_open",
            );
        }
    }

    // 5) 手插兜/手在口袋：要求有口袋的衣物处于 worn 且 covered。
    if mentions(action, &POCKET_HAND) {
        let pocket = on_body.iter().find(|(_, s)| {
            s.slot.has_pocket()
                && s.position == GarmentPosition::Worn
                && s.covered
                && matches!(s.open_state, OpenState::None | OpenState::HandInPocket)
        });
        if pocket.is_none() {
            return GarmentGate::block(
                "garment.no_pocket_garment",
                "没有处于穿着且遮盖的带口袋衣物，手插不进兜",
                "需 upper/lower/shorts 处于 worn、covered=true",
            );
        }
    }

    // 6) 下拉裤腰/半脱：要求有一件下装类衣物仍在身上。
    if mentions(action, &LOWER_ACTION) {
        let has_lower = on_body.iter().any(|(_, s)| s.slot.is_lower_like());
        if !has_lower {
            return GarmentGate::block(
                "garment.nothing_to_lower",
                "没有可下拉的下装类衣物",
                "先确认 lower/shorts/underwear 处于 worn",
            );
        }
    }

    GarmentGate::pass()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pants(slot: GarmentSlot, position: GarmentPosition, open: OpenState) -> GarmentState {
        GarmentState {
            worn_by: "player".to_string(),
            slot,
            position,
            open_state: open,
            covered: position != GarmentPosition::Removed,
            strain: 1,
        }
    }

    fn map(items: [(&str, GarmentState); 1]) -> BTreeMap<String, GarmentState> {
        items
            .into_iter()
            .map(|(id, s)| (id.to_string(), s))
            .collect()
    }

    #[test]
    fn fly_extract_requires_open_fly() {
        let closed = map([(
            "pants",
            pants(GarmentSlot::Lower, GarmentPosition::Worn, OpenState::None),
        )]);
        let gate = gate_garment_action(&closed, "player", "从裤缝掏出");
        assert!(gate.blocked);
        assert_eq!(gate.code, "garment.fly_not_open");
        let open = map([(
            "pants",
            pants(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::SeamOpen,
            ),
        )]);
        assert!(!gate_garment_action(&open, "player", "从裤缝掏出").blocked);
    }

    #[test]
    fn shorts_hem_and_waist_pull() {
        let worn = map([(
            "shorts",
            pants(GarmentSlot::Shorts, GarmentPosition::Worn, OpenState::None),
        )]);
        assert_eq!(
            gate_garment_action(&worn, "player", "短裤下拉裤腰掏出").code,
            "garment.shorts_waist_pull"
        );
        assert_eq!(
            gate_garment_action(&worn, "player", "从裤腿口掏出").code,
            "garment.hem_not_open"
        );
        let open = map([(
            "shorts",
            pants(
                GarmentSlot::Shorts,
                GarmentPosition::LegOpen,
                OpenState::HemOpen,
            ),
        )]);
        assert!(!gate_garment_action(&open, "player", "从裤腿口掏出").blocked);
        let long = map([(
            "pants",
            pants(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::SeamOpen,
            ),
        )]);
        assert_eq!(
            gate_garment_action(&long, "player", "从裤管口掏出").code,
            "garment.no_shorts_slot"
        );
    }

    #[test]
    fn pocket_rules_and_undress_conflict() {
        let pocket = map([(
            "pants",
            pants(
                GarmentSlot::Lower,
                GarmentPosition::Worn,
                OpenState::HandInPocket,
            ),
        )]);
        assert_eq!(
            gate_garment_action(&pocket, "player", "脱下裤子").code,
            "garment.pocket_blocks_undress"
        );
        assert!(!gate_garment_action(&pocket, "player", "手在兜里把玩").blocked);
        let removed = map([(
            "pants",
            pants(
                GarmentSlot::Lower,
                GarmentPosition::Removed,
                OpenState::None,
            ),
        )]);
        assert_eq!(
            gate_garment_action(&removed, "player", "手插兜").code,
            "garment.no_pocket_garment"
        );
        assert!(!gate_garment_action(&pocket, "player", "奔跑").blocked);
    }
}

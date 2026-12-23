// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4：`body_topology` 确定性检查（清单 §五.2：几何锚点、顺序、弯曲、穿环、系带、可达性）。
//!
//! 口径：
//! - 读角色档案的只读参数 `BodyTopologyParams`（`entity.body_topology`；缺省取中性默认，用户设定优先）；
//! - 全部是纯函数 + 固定短语表：同输入 → 同冲突列表（顺序稳定）；
//! - 可达性复用 `world_rules::science::reachable`（不新写求解器）：中性对折模型下
//!   嘴（原点）到勃起顶端（正下方 `torso_cm - length_erect_cm`）的距离 <= `fold_reach_cm` 才判定可达；
//! - 不在这里改状态：冲突只作为 `lore_gate` 的判定输入。
#![forbid(unsafe_code)]

use crate::science::{Point2, reachable};
use world_core::BodyTopologyParams;
use world_core::topology::{CurvatureDir, TipShape};

/// 中性躯干长度（厘米）：嘴到耻骨/阴茎根部的体表距离建模基线。
pub const NEUTRAL_TORSO_CM: i64 = 60;
/// 中性对折可达距离（厘米）：脊柱前屈/抬腿把嘴送到耻骨区的最远可达距离缺省值。
pub const NEUTRAL_FOLD_REACH_CM: i64 = 45;

/// 一条解剖/几何冲突（稳定错误码 + 对应清单条目 + 中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyConflict {
    pub code: &'static str,
    pub entry: &'static str,
    pub message: String,
}

fn mentions(text: &str, words: &[&str]) -> bool {
    let lowered = text.to_lowercase();
    words
        .iter()
        .any(|w| text.contains(w) || lowered.contains(&w.to_lowercase()))
}

/// 中性对折模型的自口可达性（复用 `science::reachable`）。
pub fn self_fellatio_reachable(params: &BodyTopologyParams, fold_reach_cm: i64) -> bool {
    let tip_below_mouth_cm = (NEUTRAL_TORSO_CM - params.length_erect_mm / 10).max(0);
    reachable(
        Point2::new(0, 0),
        Point2::new(0, tip_below_mouth_cm),
        fold_reach_cm,
        &[],
    )
}

fn tip_shape_claim(text: &str) -> Option<TipShape> {
    // 顶端三型：尖锥 / 圆钝 / 蘑菇（固定词表；命中多个取首个，顺序固定）。
    if mentions(text, &["尖锥", "尖顶", "顶端尖细", "尖细型"]) {
        return Some(TipShape::Conical);
    }
    if mentions(text, &["圆钝", "圆顶", "圆润顶端", "顶端圆润"]) {
        return Some(TipShape::Rounded);
    }
    if mentions(text, &["蘑菇", "伞状", "冠缘外翻"]) {
        return Some(TipShape::Mushroom);
    }
    None
}

fn piercing_claim(text: &str) -> Option<&'static str> {
    let table: [(&[&str], &'static str); 4] = [
        (&["系带环", "系带穿孔", "系带穿环"], "frenulum"),
        (&["柱身环", "柱身穿孔", "柱身穿孔"], "shaft"),
        (&["冠环", "冠状沟环", "冠状沟穿孔", "龟头冠穿环"], "corona"),
        (&["龟头穿孔", "龟头穿环", "马眼环"], "glans"),
    ];
    for (words, site) in table {
        if mentions(text, words) {
            return Some(site);
        }
    }
    None
}

fn curvature_claim(text: &str) -> Option<CurvatureDir> {
    let table: [(&[&str], CurvatureDir); 5] = [
        (&["向左弯", "向左偏", "向左弯曲"], CurvatureDir::Left),
        (&["向右弯", "向右偏", "向右弯曲"], CurvatureDir::Right),
        (&["向上翘", "向上弯", "向上弯曲"], CurvatureDir::Up),
        (&["向下弯", "向下弯曲"], CurvatureDir::Down),
        (&["笔直", "毫无弯曲", "没有弯曲"], CurvatureDir::Straight),
    ];
    for (words, dir) in table {
        if mentions(text, words) {
            return Some(dir);
        }
    }
    None
}

/// 对一个候选文本做解剖/几何确定性检查，返回冲突列表（可为空）。
///
/// `erection` 为当前勃起度读数（0–100，来自生理档案；缺省 0）。
pub fn check_topology(
    params: &BodyTopologyParams,
    erection: i64,
    text: &str,
) -> Vec<TopologyConflict> {
    let mut out = Vec::new();
    let mut push = |code: &'static str, entry: &'static str, message: &str| {
        out.push(TopologyConflict {
            code,
            entry,
            message: message.to_string(),
        });
    };

    // 02-下体 #6：顶端 → 冠前过渡 → 冠 → 沟 顺序不能倒写；顶端型必须与档案一致。
    if mentions(
        text,
        &[
            "先冠状沟后龟头冠",
            "先沟后冠",
            "冠状沟在龟头冠前方",
            "冠状沟在龟头冠前面",
            "沟在冠前",
            "冠状沟位于龟头冠前方",
        ],
    ) {
        push(
            "topology.order_reversed",
            "02-下体#6",
            "解剖顺序应为 龟头顶端 → 冠前过渡 → 龟头冠 → 冠状沟 → 系带（沟在冠后，不在冠前）",
        );
    }
    if let Some(claimed) = tip_shape_claim(text) {
        if claimed != params.tip_shape {
            push(
                "topology.tip_shape_mismatch",
                "02-下体#6",
                "候选写的龟头顶端形态与角色档案 body_topology.tip_shape 不符",
            );
        }
    }

    // 02-下体 #7：马眼是缝/开口两态，出液是渗出/缓慢，不是瞬间喷出。
    if mentions(text, &["马眼", "尿道口"])
        && mentions(
            text,
            &["瞬间喷出", "猛地喷出", "喷涌而出", "喷出大量", "喷射而出"],
        )
    {
        push(
            "topology.meatus_spurt",
            "02-下体#7",
            "马眼（尿道口）出液应为渗出/缓慢流出，并写出缝→开口的形态变化，不能瞬间喷出",
        );
    }

    // 02-下体 #8：龟头冠隆起随充血变化；疲软时不能写冠高高隆起。
    if erection < 30
        && mentions(text, &["疲软", "未勃", "松软"])
        && text.contains('冠')
        && mentions(
            text,
            &["高高隆起", "明显隆起", "依然隆起", "仍然隆起", "饱满隆起"],
        )
    {
        push(
            "topology.corona_erection_mismatch",
            "02-下体#8",
            "龟头冠的隆起度随充血变化：疲软时不应写成明显隆起",
        );
    }

    // 02-下体 #9：冠状沟是可卡住的环形凹槽；锁结/卡环只能落在沟里，不能扣在冠上。
    if mentions(
        text,
        &[
            "锁结扣在冠上",
            "卡在冠上",
            "扣在冠上",
            "扣在龟头冠上",
            "卡在龟头冠上",
            "勒在龟头冠上",
            "束缚在冠上",
        ],
    ) {
        push(
            "topology.lock_on_corona",
            "02-下体#9",
            "锁结/卡环只能卡在冠状沟（凹槽）里，不能扣在龟头冠（隆起）上",
        );
    }

    // 02-下体 #10：系带在腹侧正中；过短/撕裂后不能照常剧烈刺激。
    if mentions(
        text,
        &["系带长在背侧", "系带位于背侧", "系带在背侧", "系带在背面"],
    ) {
        push(
            "topology.frenulum_side",
            "02-下体#10",
            "系带位于阴茎腹侧正中，不在背侧",
        );
    }
    if (params.frenulum_torn || text.contains("系带撕裂"))
        && mentions(
            text,
            &[
                "毫无障碍",
                "照常",
                "照样",
                "继续剧烈",
                "继续激烈",
                "不影响继续",
            ],
        )
    {
        push(
            "topology.frenulum_torn_limit",
            "02-下体#10",
            "系带过短/撕裂后活动受限，不能写成毫无障碍地继续剧烈刺激",
        );
    }

    // 02-下体 #16：根部暴露度随耻骨前脂肪垫/体型覆盖变化。
    if params.pubic_pad_tier >= 2
        && mentions(
            text,
            &[
                "根部完全露出",
                "根部完全外露",
                "耻骨平滑无脂肪",
                "没有脂肪垫",
                "耻骨区无脂肪",
            ],
        )
    {
        push(
            "topology.root_cover_mismatch",
            "02-下体#16",
            "角色耻骨前脂肪垫较厚（pubic_pad_tier≥2），根部不会完全外露",
        );
    }

    // 02-下体 #19：弯曲方向是解剖设定，不随剧情改。
    if let Some(claimed) = curvature_claim(text) {
        if claimed != params.curvature_dir {
            push(
                "topology.curvature_mismatch",
                "02-下体#19",
                "候选写的弯曲方向/笔直与角色档案 body_topology.curvature_dir 矛盾",
            );
        }
    }

    // 05-互动 #2：直肠双层括约肌有阻力；前列腺在直肠前壁（距肛门约 4–6 cm）。
    if mentions(text, &["进入", "插入", "后穴", "直肠", "龟头没入"])
        && mentions(
            text,
            &["一插到底", "毫无阻力", "毫无阻碍", "顺畅滑入", "直接滑入"],
        )
    {
        push(
            "topology.rectum_no_resistance",
            "05-互动#2",
            "直肠有外层/内层双层括约肌阻力，不能写成毫无阻力一插到底",
        );
    }
    if mentions(
        text,
        &[
            "前列腺在直肠后壁",
            "前列腺位于直肠后壁",
            "前列腺在肛门入口",
            "前列腺位于肛门入口",
            "前列腺在入口处",
            "前列腺在直肠后",
        ],
    ) {
        push(
            "topology.prostate_position",
            "05-互动#2",
            "前列腺位于直肠前壁、距肛门约 4–6 cm，不在后壁/入口处",
        );
    }

    // 04-玩法 #15：穿孔/穿环位置与档案一致；刚穿完不能立刻使用（愈合期）。
    if let Some(claimed) = piercing_claim(text) {
        if claimed != params.piercing_site {
            push(
                "topology.piercing_site_mismatch",
                "04-玩法#15",
                "候选写的穿环/穿孔位置与角色档案 body_topology.piercing_site 不符（或档案无穿孔）",
            );
        }
    }
    if mentions(
        text,
        &[
            "穿完即用",
            "刚穿完就",
            "刚打完就立刻",
            "穿孔当天就",
            "穿完立刻用",
        ],
    ) && mentions(text, &["用", "插", "套弄", "做", "摩擦"])
    {
        push(
            "topology.piercing_healing_period",
            "04-玩法#15",
            "穿刺有愈合期，刚穿完不能立刻投入使用",
        );
    }

    // 04-玩法 #14：自口可达性由几何决定（science::reachable）。
    if mentions(text, &["含到", "舔到", "含住", "口到", "吃到"])
        && mentions(text, &["自己", "自己的"])
        && mentions(text, &["龟头", "阴茎", "顶端", "柱身"])
        && !self_fellatio_reachable(params, NEUTRAL_FOLD_REACH_CM)
    {
        push(
            "topology.self_reach_failed",
            "04-玩法#14",
            "中性对折模型下嘴到勃起顶端的距离超过可达上限（science::reachable=false），写不出「含到」",
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_reach_is_unreachable_and_longer_profile_reaches() {
        let neutral = BodyTopologyParams::default();
        // 60 - 140/10 = 46 > 45
        assert!(!self_fellatio_reachable(&neutral, NEUTRAL_FOLD_REACH_CM));
        let long = BodyTopologyParams {
            length_erect_mm: 180,
            ..BodyTopologyParams::default()
        };
        // 60 - 180/10 = 42 <= 45
        assert!(self_fellatio_reachable(&long, NEUTRAL_FOLD_REACH_CM));
    }

    #[test]
    fn curvature_and_tip_shape_compare_with_profile() {
        let left = BodyTopologyParams {
            curvature_dir: CurvatureDir::Left,
            tip_shape: TipShape::Mushroom,
            ..BodyTopologyParams::default()
        };
        assert!(
            check_topology(&left, 0, "阴茎向左弯，蘑菇型顶端")
                .iter()
                .all(|c| c.code != "topology.curvature_mismatch"
                    && c.code != "topology.tip_shape_mismatch")
        );
        let codes: Vec<&str> = check_topology(&left, 0, "阴茎笔直，顶端圆钝")
            .iter()
            .map(|c| c.code)
            .collect();
        assert!(codes.contains(&"topology.curvature_mismatch"));
        assert!(codes.contains(&"topology.tip_shape_mismatch"));
    }
}

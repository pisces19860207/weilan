// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3.2-S4：`body_topology` 静态解剖锚点表与每角色几何参数（清单 §五.2 缺口）。
//!
//! 口径：
//! - 锚点顺序/部位名称是静态表，不随状态变化；尺寸/弯曲/包皮型/阴毛/耻骨覆盖是**角色档案真值**
//!   （挂实体 `body_topology` 键），用户设定优先，缺省取中性默认；
//! - 与 `physiology` 同口径：LLM 不能经 `world-patch` 改写这些字段（实体静态字段，`world-patch`
//!   只允许 `dynamic_state` 与 `garments`）；
//! - 这里只放静态表与参数解析，判定逻辑（顺序/弯曲/穿孔/可达/视线）在 `world-rules`。
#![forbid(unsafe_code)]

use crate::json::Json;

/// 阴茎背侧从顶端到系带的解剖顺序（由前到后）：顶端 → 冠前过渡 → 冠 → 沟 → 系带（腹侧正中延续）。
pub const ANCHOR_ORDER: [&str; 5] = ["tip", "transition", "corona", "sulcus", "frenulum"];

/// 龟头顶端三型（清单 02-下体 #6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipShape {
    /// 尖锥型。
    Conical,
    /// 圆钝型（中性默认）。
    Rounded,
    /// 蘑菇型（冠缘明显外翻）。
    Mushroom,
}

impl TipShape {
    pub const ALL: [TipShape; 3] = [Self::Conical, Self::Rounded, Self::Mushroom];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conical => "conical",
            Self::Rounded => "rounded",
            Self::Mushroom => "mushroom",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

/// 弯曲方向（清单 02-下体 #19；弯曲是解剖设定，不随剧情改）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurvatureDir {
    Straight,
    Up,
    Down,
    Left,
    Right,
}

impl CurvatureDir {
    pub const ALL: [CurvatureDir; 5] = [
        Self::Straight,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == raw)
    }
}

/// 穿孔/穿环合法位置（清单 04-玩法 #15）。`None` 表示无穿孔。
pub const PIERCING_SITES: [&str; 5] = ["none", "frenulum", "shaft", "corona", "glans"];

/// 包皮型（清单 02-下体 #11；默认未割，卡面标注才切换）。
pub const PREPUCE_TYPES: [&str; 3] = ["uncut", "uncut_phimosis", "circumcised"];

/// 阴毛形态（清单 02-下体 #13；默认自然未修剪）。
pub const PUBIC_HAIR_TYPES: [&str; 4] = ["natural", "trimmed", "shaved", "stubble"];

/// 直肠解剖锚点（清单 05-互动 #2）：双层括约肌 + 前列腺（直肠前壁，距肛门约 4–6 cm）。
pub const RECTUM_ANCHORS: [(&str, i64, i64); 3] = [
    ("sphincter_outer", 0, 1),
    ("sphincter_inner", 1, 3),
    ("prostate", 4, 6),
];

/// 前列腺相对直肠的方位（前壁）。
pub const PROSTATE_WALL: &str = "anterior";

/// 每角色几何参数（来自角色档案；缺省取中性默认）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyTopologyParams {
    pub tip_shape: TipShape,
    pub curvature_dir: CurvatureDir,
    /// 弯曲角度（度，0..=90）。
    pub curvature_deg: i64,
    pub length_flaccid_mm: i64,
    pub length_erect_mm: i64,
    /// 系带是否撕裂/过短（撕裂后受限）。
    pub frenulum_torn: bool,
    /// 耻骨前脂肪垫/根部覆盖档位 0..=3（越高根部越被脂肪覆盖）。
    pub pubic_pad_tier: i64,
    pub prepuce: String,
    pub pubic_hair: String,
    pub piercing_site: String,
}

impl Default for BodyTopologyParams {
    fn default() -> Self {
        Self {
            tip_shape: TipShape::Rounded,
            curvature_dir: CurvatureDir::Straight,
            curvature_deg: 0,
            length_flaccid_mm: 90,
            length_erect_mm: 140,
            frenulum_torn: false,
            pubic_pad_tier: 1,
            prepuce: "uncut".to_string(),
            pubic_hair: "natural".to_string(),
            piercing_site: "none".to_string(),
        }
    }
}

impl BodyTopologyParams {
    /// 从实体记录读取 `body_topology` 参数；缺字段回落默认，非法枚举忽略该字段。
    pub fn from_entity(entity: &Json) -> Self {
        let Some(raw) = entity.get("body_topology").and_then(Json::as_object) else {
            return Self::default();
        };
        let mut out = Self::default();
        if let Some(shape) = raw.get("tip_shape").and_then(Json::as_str) {
            if let Some(parsed) = TipShape::parse(shape) {
                out.tip_shape = parsed;
            }
        }
        if let Some(dir) = raw.get("curvature_dir").and_then(Json::as_str) {
            if let Some(parsed) = CurvatureDir::parse(dir) {
                out.curvature_dir = parsed;
            }
        }
        if let Some(deg) = raw.get("curvature_deg").and_then(Json::as_i64) {
            out.curvature_deg = deg.clamp(0, 90);
        }
        if let Some(v) = raw.get("length_flaccid_mm").and_then(Json::as_i64) {
            out.length_flaccid_mm = v.clamp(40, 160);
        }
        if let Some(v) = raw.get("length_erect_mm").and_then(Json::as_i64) {
            out.length_erect_mm = v.clamp(60, 200);
        }
        if let Some(v) = raw.get("frenulum_torn").and_then(Json::as_bool) {
            out.frenulum_torn = v;
        }
        if let Some(v) = raw.get("pubic_pad_tier").and_then(Json::as_i64) {
            out.pubic_pad_tier = v.clamp(0, 3);
        }
        if let Some(v) = raw.get("prepuce").and_then(Json::as_str) {
            if PREPUCE_TYPES.contains(&v) {
                out.prepuce = v.to_string();
            }
        }
        if let Some(v) = raw.get("pubic_hair").and_then(Json::as_str) {
            if PUBIC_HAIR_TYPES.contains(&v) {
                out.pubic_hair = v.to_string();
            }
        }
        if let Some(v) = raw.get("piercing_site").and_then(Json::as_str) {
            if PIERCING_SITES.contains(&v) {
                out.piercing_site = v.to_string();
            }
        }
        out
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("curvature_deg", Json::from(self.curvature_deg)),
            (
                "curvature_dir",
                Json::from(self.curvature_dir.as_str().to_string()),
            ),
            ("frenulum_torn", Json::from(self.frenulum_torn)),
            ("length_erect_mm", Json::from(self.length_erect_mm)),
            ("length_flaccid_mm", Json::from(self.length_flaccid_mm)),
            ("piercing_site", Json::from(self.piercing_site.clone())),
            ("prepuce", Json::from(self.prepuce.clone())),
            ("pubic_hair", Json::from(self.pubic_hair.clone())),
            ("pubic_pad_tier", Json::from(self.pubic_pad_tier)),
            ("tip_shape", Json::from(self.tip_shape.as_str().to_string())),
        ])
    }
}

/// 锚点序号（用于顺序校验：序号小的更靠顶端）。
pub fn anchor_index(anchor: &str) -> Option<usize> {
    ANCHOR_ORDER.iter().position(|a| *a == anchor)
}

/// `first` 是否在 `second` 之前（更靠顶端）；未知锚点返回 None。
pub fn anchor_before(first: &str, second: &str) -> Option<bool> {
    let a = anchor_index(first)?;
    let b = anchor_index(second)?;
    Some(a < b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_order_is_stable() {
        assert_eq!(anchor_before("tip", "corona"), Some(true));
        assert_eq!(anchor_before("corona", "sulcus"), Some(true));
        assert_eq!(anchor_before("sulcus", "corona"), Some(false));
        assert_eq!(anchor_before("frenulum", "tip"), Some(false));
        assert_eq!(anchor_before("unknown", "tip"), None);
    }

    #[test]
    fn params_default_and_override() {
        let empty = Json::object(vec![]);
        let defaults = BodyTopologyParams::from_entity(&empty);
        assert_eq!(defaults.tip_shape, TipShape::Rounded);
        assert_eq!(defaults.curvature_dir, CurvatureDir::Straight);
        assert_eq!(defaults.prepuce, "uncut");
        assert_eq!(defaults.pubic_hair, "natural");
        assert_eq!(defaults.piercing_site, "none");

        let entity = Json::object(vec![(
            "body_topology",
            Json::object(vec![
                ("tip_shape", Json::from("mushroom")),
                ("curvature_dir", Json::from("left")),
                ("curvature_deg", Json::from(25i64)),
                ("pubic_pad_tier", Json::from(9i64)),
                ("prepuce", Json::from("bogus")),
            ]),
        )]);
        let parsed = BodyTopologyParams::from_entity(&entity);
        assert_eq!(parsed.tip_shape, TipShape::Mushroom);
        assert_eq!(parsed.curvature_dir, CurvatureDir::Left);
        assert_eq!(parsed.curvature_deg, 25);
        assert_eq!(parsed.pubic_pad_tier, 3);
        assert_eq!(parsed.prepuce, "uncut");
        let round = BodyTopologyParams::from_entity(&Json::object(vec![(
            "body_topology",
            parsed.to_json(),
        )]));
        assert_eq!(round, parsed);
    }
}

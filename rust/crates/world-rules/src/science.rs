// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜基础科学最小底座（确定性原语，只产出读数与校验，不裁决剧情、不写事件、不直接交给 LLM）。
//!
//! 六类原语：
//! 1. 数学 / 单位 / 定点 / 容差：整数单位换算、`FixedPoint`（千分位）、整数百分数/插值；
//! 2. 注入式时钟 + 显式 dt：`Clock` / `FixedClock`、日历昼夜季节、冷却衰减（禁止系统当前时间）；
//! 3. 几何空间：厘米坐标、整数距离、方向、面积体积、AABB、视线/可达性；
//! 4. 物理环境：重力、一维运动、碰撞档位、风寒、简化蒸发（不做 PDE/NS）；
//! 5. 基础生理：疲劳/睡眠/饥渴/疼痛/受伤/出血/体温/心率呼吸（与 `update_physiology` 共用）；
//! 6. 确定性随机与概率表：复用 `world_core::WorldRng`，上下文种子可复现。
//!
//! 本模块不铺全局动作/姿势/道具库，不做完整解剖拓扑/疾病/声学/化学相态；后续内容包可在此基础上扩展。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, WorldRng};

/// 统一读数外壳：带来源、单位、范围与是否被截断。
#[derive(Debug, Clone, PartialEq)]
pub struct ScienceReadout {
    pub source: String,
    pub unit: String,
    pub value: Json,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub clamped: bool,
}

impl ScienceReadout {
    pub fn new(source: impl Into<String>, unit: impl Into<String>, value: Json) -> Self {
        Self {
            source: source.into(),
            unit: unit.into(),
            value,
            min: None,
            max: None,
            clamped: false,
        }
    }

    pub fn with_range(mut self, min: f64, max: f64, clamped: bool) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self.clamped = clamped;
        self
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("source", Json::from(self.source.clone())),
            ("unit", Json::from(self.unit.clone())),
            ("value", self.value.clone()),
            (
                "min",
                self.min.map_or(Json::Null, |v| Json::from(v.to_string())),
            ),
            (
                "max",
                self.max.map_or(Json::Null, |v| Json::from(v.to_string())),
            ),
            ("clamped", Json::from(self.clamped)),
        ])
    }
}

// ---------------------------------------------------------------------------
// 1. 数学 / 单位 / 定点 / 容差
// ---------------------------------------------------------------------------

/// 定点数：内部为千分之一单位的整数（`milli`），边界比较不使用浮点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct FixedPoint {
    milli: i64,
}

impl FixedPoint {
    pub const SCALE: i64 = 1000;

    pub fn from_milli(milli: i64) -> Self {
        Self { milli }
    }

    /// 从十进制数值换算为千分位（四舍五入）；非有限值按 0 处理。
    pub fn from_units(value: f64) -> Self {
        if !value.is_finite() {
            return Self { milli: 0 };
        }
        Self {
            milli: (value * Self::SCALE as f64).round() as i64,
        }
    }

    pub fn milli(self) -> i64 {
        self.milli
    }

    pub fn to_f64(self) -> f64 {
        self.milli as f64 / Self::SCALE as f64
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.milli
            .checked_add(other.milli)
            .map(|m| Self { milli: m })
    }

    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.milli
            .checked_sub(other.milli)
            .map(|m| Self { milli: m })
    }

    /// 定点乘法：`(self * other) / 1`（结果仍为千分位）。
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        let v = i128::from(self.milli) * i128::from(other.milli) / i128::from(Self::SCALE);
        i64::try_from(v).ok().map(|milli| Self { milli })
    }

    /// 定点除法：`self / other`（结果仍为千分位）；除数为 0 返回 None。
    pub fn checked_div(self, other: Self) -> Option<Self> {
        if other.milli == 0 {
            return None;
        }
        let v = i128::from(self.milli) * i128::from(Self::SCALE) / i128::from(other.milli);
        i64::try_from(v).ok().map(|milli| Self { milli })
    }

    pub fn clamp(self, min: Self, max: Self) -> Self {
        Self {
            milli: self.milli.clamp(min.milli, max.milli),
        }
    }

    pub fn within_tolerance(self, other: Self, tolerance: Self) -> bool {
        (i128::from(self.milli) - i128::from(other.milli)).abs() <= i128::from(tolerance.milli)
    }
}

/// 长度单位（换算基准：毫米）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthUnit {
    Millimeter,
    Centimeter,
    Meter,
    Kilometer,
}

impl LengthUnit {
    pub fn to_mm_factor(self) -> i64 {
        match self {
            Self::Millimeter => 1,
            Self::Centimeter => 10,
            Self::Meter => 1_000,
            Self::Kilometer => 1_000_000,
        }
    }
}

/// 质量单位（换算基准：毫克）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MassUnit {
    Milligram,
    Gram,
    Kilogram,
}

impl MassUnit {
    pub fn to_mg_factor(self) -> i64 {
        match self {
            Self::Milligram => 1,
            Self::Gram => 1_000,
            Self::Kilogram => 1_000_000,
        }
    }
}

/// 时间单位（换算基准：毫秒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationUnit {
    Millisecond,
    Second,
    Minute,
    Hour,
}

impl DurationUnit {
    pub fn to_ms_factor(self) -> i64 {
        match self {
            Self::Millisecond => 1,
            Self::Second => 1_000,
            Self::Minute => 60_000,
            Self::Hour => 3_600_000,
        }
    }
}

/// 整数长度换算；溢出/目标换算为 None。
pub fn convert_length(value: i64, from: LengthUnit, to: LengthUnit) -> Option<i64> {
    let mm = i128::from(value).checked_mul(i128::from(from.to_mm_factor()))?;
    let out = mm / i128::from(to.to_mm_factor());
    i64::try_from(out).ok()
}

pub fn convert_mass(value: i64, from: MassUnit, to: MassUnit) -> Option<i64> {
    let mg = i128::from(value).checked_mul(i128::from(from.to_mg_factor()))?;
    let out = mg / i128::from(to.to_mg_factor());
    i64::try_from(out).ok()
}

pub fn convert_duration(value: i64, from: DurationUnit, to: DurationUnit) -> Option<i64> {
    let ms = i128::from(value).checked_mul(i128::from(from.to_ms_factor()))?;
    let out = ms / i128::from(to.to_ms_factor());
    i64::try_from(out).ok()
}

/// 摄氏（十分之一度）转华氏（十分之一度）：`F = C*9/5 + 320`。
pub fn celsius_x10_to_fahrenheit_x10(c_x10: i64) -> i64 {
    (i128::from(c_x10) * 9 / 5 + 320) as i64
}

pub fn clamp_i64(value: i64, min: i64, max: i64) -> i64 {
    value.clamp(min, max)
}

pub fn clamp_unit(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 千分位线性插值 `a + (b-a)*t/1000`（整数、确定性、向下取整）。
pub fn lerp_milli(a: i64, b: i64, t_milli: i64) -> Option<i64> {
    if !(0..=1000).contains(&t_milli) {
        return None;
    }
    let delta = i128::from(b) - i128::from(a);
    let out = i128::from(a) + delta * i128::from(t_milli) / 1000;
    i64::try_from(out).ok()
}

/// 整数百分数：`round_half_up(part * 1000 / whole)`（千分比，whole<=0 返回 None）。
pub fn permille(part: i64, whole: i64) -> Option<i64> {
    if whole <= 0 {
        return None;
    }
    let num = i128::from(part) * 1000;
    let den = i128::from(whole);
    let rounded = if num >= 0 {
        (num * 2 + den) / (den * 2)
    } else {
        (num * 2 - den) / (den * 2)
    };
    i64::try_from(rounded).ok()
}

pub fn within_tolerance(a: i64, b: i64, tolerance: i64) -> bool {
    (i128::from(a) - i128::from(b)).abs() <= i128::from(tolerance.max(0))
}

// ---------------------------------------------------------------------------
// 2. 注入式时钟 + 显式 dt
// ---------------------------------------------------------------------------

/// 注入式时钟：规则与模拟内部只读这个接口，禁止直接调用系统当前时间。
pub trait Clock {
    fn now_minutes(&self) -> u64;
}

/// 固定/可推进时钟（由世界模型显式推进，不受 wall clock 影响）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FixedClock {
    minutes: u64,
}

impl FixedClock {
    pub fn new(minutes: u64) -> Self {
        Self { minutes }
    }

    pub fn advance(&mut self, dt_minutes: u64) -> u64 {
        self.minutes = self.minutes.saturating_add(dt_minutes);
        self.minutes
    }
}

impl Clock for FixedClock {
    fn now_minutes(&self) -> u64 {
        self.minutes
    }
}

/// 昼夜时段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayPhase {
    Night,
    Dawn,
    Day,
    Dusk,
}

impl DayPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Dawn => "dawn",
            Self::Day => "day",
            Self::Dusk => "dusk",
        }
    }
}

/// 日历：一天 1440 分钟，默认一季 30 天。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calendar {
    pub minutes_per_day: u64,
    pub days_per_season: u64,
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            minutes_per_day: 1440,
            days_per_season: 30,
        }
    }
}

impl Calendar {
    pub fn minute_of_day(&self, minutes: u64) -> u64 {
        minutes % self.minutes_per_day.max(1)
    }

    pub fn day_index(&self, minutes: u64) -> u64 {
        minutes / self.minutes_per_day.max(1)
    }

    pub fn season_index(&self, minutes: u64) -> u64 {
        self.day_index(minutes) / self.days_per_season.max(1)
    }

    /// 昼夜时段：夜 [0,300)、晨 [300,420)、昼 [420,1080)、暮 [1080,1200)、夜 [1200,1440)。
    pub fn day_phase(&self, minutes: u64) -> DayPhase {
        let m = self.minute_of_day(minutes);
        if m < 300 {
            DayPhase::Night
        } else if m < 420 {
            DayPhase::Dawn
        } else if m < 1080 {
            DayPhase::Day
        } else if m < 1200 {
            DayPhase::Dusk
        } else {
            DayPhase::Night
        }
    }

    pub fn format_hhmm(&self, minutes: u64) -> String {
        let m = self.minute_of_day(minutes);
        format!("{:02}:{:02}", m / 60, m % 60)
    }

    /// 世界时间 ISO8601（由固定基准 epoch 秒 + 世界分钟推出，确定性）。
    pub fn format_iso8601(&self, base_epoch_secs: u64, minutes: u64) -> String {
        let secs = base_epoch_secs.saturating_add(minutes.saturating_mul(60));
        world_core::state::epoch_to_iso8601(secs)
    }
}

/// 冷却衰减：`dt_minutes` 按 `unit_minutes` 折算回合，剩余冷却截断到 0。
pub fn decay_cooldown(remaining: u32, dt_minutes: u32, unit_minutes: u32) -> u32 {
    if unit_minutes == 0 {
        return remaining;
    }
    remaining.saturating_sub(dt_minutes / unit_minutes)
}

// ---------------------------------------------------------------------------
// 3. 几何空间（厘米坐标，整数运算）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Point2 {
    pub x_cm: i64,
    pub y_cm: i64,
}

impl Point2 {
    pub fn new(x_cm: i64, y_cm: i64) -> Self {
        Self { x_cm, y_cm }
    }
}

/// 轴对齐包围盒（厘米）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aabb {
    pub min_x_cm: i64,
    pub min_y_cm: i64,
    pub max_x_cm: i64,
    pub max_y_cm: i64,
}

impl Aabb {
    pub fn new(min_x_cm: i64, min_y_cm: i64, max_x_cm: i64, max_y_cm: i64) -> Self {
        Self {
            min_x_cm: min_x_cm.min(max_x_cm),
            min_y_cm: min_y_cm.min(max_y_cm),
            max_x_cm: min_x_cm.max(max_x_cm),
            max_y_cm: min_y_cm.max(max_y_cm),
        }
    }

    pub fn width_cm(&self) -> i64 {
        self.max_x_cm.saturating_sub(self.min_x_cm)
    }

    pub fn height_cm(&self) -> i64 {
        self.max_y_cm.saturating_sub(self.min_y_cm)
    }

    pub fn area_cm2(&self) -> i64 {
        let w = i128::from(self.width_cm());
        let h = i128::from(self.height_cm());
        i64::try_from(w * h).unwrap_or(i64::MAX)
    }

    pub fn contains(&self, p: Point2) -> bool {
        p.x_cm >= self.min_x_cm
            && p.x_cm <= self.max_x_cm
            && p.y_cm >= self.min_y_cm
            && p.y_cm <= self.max_y_cm
    }
}

/// 长方体体积（厘米³），溢出饱和到 i64::MAX。
pub fn box_volume_cm3(w_cm: i64, h_cm: i64, d_cm: i64) -> i64 {
    let v = i128::from(w_cm.max(0)) * i128::from(h_cm.max(0)) * i128::from(d_cm.max(0));
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// 整数平方根（向下取整，u128）。
pub fn isqrt_u128(value: u128) -> u128 {
    if value < 2 {
        return value;
    }
    let mut low = 0u128;
    let mut high = 1u128;
    while high <= value / 2 {
        high <<= 1;
    }
    while low <= high {
        let mid = low + (high - low) / 2;
        match mid.checked_mul(mid) {
            Some(sq) if sq == value => return mid,
            Some(sq) if sq < value => low = mid + 1,
            _ => {
                if mid == 0 {
                    break;
                }
                high = mid - 1;
            }
        }
    }
    high
}

/// 欧氏距离（厘米，四舍五入到整数厘米），确定性整数运算。
pub fn distance_cm(a: Point2, b: Point2) -> i64 {
    let dx = i128::from(a.x_cm) - i128::from(b.x_cm);
    let dy = i128::from(a.y_cm) - i128::from(b.y_cm);
    let sq = dx * dx + dy * dy;
    // round(sqrt(sq)) = floor((isqrt(4*sq)+1)/2)
    let sq_u = sq.max(0) as u128;
    let r = isqrt_u128(sq_u.saturating_mul(4)).div_ceil(2);
    i64::try_from(r).unwrap_or(i64::MAX)
}

/// 八方向（叙事级方向）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction8 {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl Direction8 {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::North => "north",
            Self::NorthEast => "north_east",
            Self::East => "east",
            Self::SouthEast => "south_east",
            Self::South => "south",
            Self::SouthWest => "south_west",
            Self::West => "west",
            Self::NorthWest => "north_west",
        }
    }
}

/// 方向：屏幕/地图约定 +y 为南，+x 为东。
pub fn direction8(from: Point2, to: Point2) -> Direction8 {
    let dx = i128::from(to.x_cm) - i128::from(from.x_cm);
    let dy = i128::from(to.y_cm) - i128::from(from.y_cm);
    if dx == 0 && dy == 0 {
        return Direction8::North;
    }
    let ax = dx.abs();
    let ay = dy.abs();
    // 斜率阈值：tan(22.5°)=0.4142 ≈ 414/1000
    if ay * 1000 > ax * 2414 {
        if dy < 0 {
            Direction8::North
        } else {
            Direction8::South
        }
    } else if ax * 1000 > ay * 2414 {
        if dx > 0 {
            Direction8::East
        } else {
            Direction8::West
        }
    } else if dx > 0 {
        if dy < 0 {
            Direction8::NorthEast
        } else {
            Direction8::SouthEast
        }
    } else if dy < 0 {
        Direction8::NorthWest
    } else {
        Direction8::SouthWest
    }
}

fn orientation(a: Point2, b: Point2, c: Point2) -> i128 {
    let abx = i128::from(b.x_cm) - i128::from(a.x_cm);
    let aby = i128::from(b.y_cm) - i128::from(a.y_cm);
    let acx = i128::from(c.x_cm) - i128::from(a.x_cm);
    let acy = i128::from(c.y_cm) - i128::from(a.y_cm);
    abx * acy - aby * acx
}

fn on_segment(a: Point2, b: Point2, p: Point2) -> bool {
    p.x_cm >= a.x_cm.min(b.x_cm)
        && p.x_cm <= a.x_cm.max(b.x_cm)
        && p.y_cm >= a.y_cm.min(b.y_cm)
        && p.y_cm <= a.y_cm.max(b.y_cm)
}

/// 线段相交判定（含端点接触与共线重叠）。
pub fn segments_intersect(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let o1 = orientation(a, b, c);
    let o2 = orientation(a, b, d);
    let o3 = orientation(c, d, a);
    let o4 = orientation(c, d, b);
    if o1 == 0 && on_segment(a, b, c) {
        return true;
    }
    if o2 == 0 && on_segment(a, b, d) {
        return true;
    }
    if o3 == 0 && on_segment(c, d, a) {
        return true;
    }
    if o4 == 0 && on_segment(c, d, b) {
        return true;
    }
    (o1 > 0) != (o2 > 0) && (o3 > 0) != (o4 > 0)
}

/// 线段是否与 AABB 相交（端点在内或与四条边相交）。
pub fn segment_intersects_aabb(a: Point2, b: Point2, rect: &Aabb) -> bool {
    if rect.contains(a) || rect.contains(b) {
        return true;
    }
    let tl = Point2::new(rect.min_x_cm, rect.min_y_cm);
    let tr = Point2::new(rect.max_x_cm, rect.min_y_cm);
    let br = Point2::new(rect.max_x_cm, rect.max_y_cm);
    let bl = Point2::new(rect.min_x_cm, rect.max_y_cm);
    segments_intersect(a, b, tl, tr)
        || segments_intersect(a, b, tr, br)
        || segments_intersect(a, b, br, bl)
        || segments_intersect(a, b, bl, tl)
}

pub fn within_radius(a: Point2, b: Point2, radius_cm: i64) -> bool {
    if radius_cm < 0 {
        return false;
    }
    let r = i128::from(radius_cm);
    distance_cm(a, b) as i128 <= r
}

/// 视线：无障碍物与视线线段相交即通视。
pub fn line_of_sight(origin: Point2, target: Point2, obstacles: &[Aabb]) -> bool {
    obstacles
        .iter()
        .all(|rect| !segment_intersects_aabb(origin, target, rect))
}

/// 可达性：距离不超过最大范围且通视（叙事级，不做路径规划）。
pub fn reachable(origin: Point2, target: Point2, max_range_cm: i64, obstacles: &[Aabb]) -> bool {
    within_radius(origin, target, max_range_cm) && line_of_sight(origin, target, obstacles)
}

// ---------------------------------------------------------------------------
// 4. 物理环境
// ---------------------------------------------------------------------------

/// 重力（0.1 m/s²）：9.8 m/s² → 98。
pub const GRAVITY_MPS2_X10: i64 = 98;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precipitation {
    None,
    Rain,
    Snow,
}

impl Precipitation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Rain => "rain",
            Self::Snow => "snow",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(Self::None),
            "rain" => Some(Self::Rain),
            "snow" => Some(Self::Snow),
            _ => None,
        }
    }
}

/// 环境读数（温度 0.1℃，湿度 0–100%，风速 0.1 m/s）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Environment {
    pub temp_c_x10: i64,
    pub humidity_pct: u32,
    pub wind_mps_x10: i64,
    pub precipitation: Precipitation,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            temp_c_x10: 200,
            humidity_pct: 50,
            wind_mps_x10: 0,
            precipitation: Precipitation::None,
        }
    }
}

impl Environment {
    /// 夹紧到合理范围：温度 -50.0..60.0℃、湿度 0..100、风速 0..500（50 m/s）。
    pub fn clamped(self) -> (Self, bool) {
        let temp = self.temp_c_x10.clamp(-500, 600);
        let humidity = self.humidity_pct.min(100);
        let wind = self.wind_mps_x10.clamp(0, 500);
        let changed =
            temp != self.temp_c_x10 || humidity != self.humidity_pct || wind != self.wind_mps_x10;
        (
            Self {
                temp_c_x10: temp,
                humidity_pct: humidity,
                wind_mps_x10: wind,
                precipitation: self.precipitation,
            },
            changed,
        )
    }
}

/// 跌落碰撞档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CollisionTier {
    None,
    Minor,
    Moderate,
    Severe,
    Lethal,
}

impl CollisionTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Minor => "minor",
            Self::Moderate => "moderate",
            Self::Severe => "severe",
            Self::Lethal => "lethal",
        }
    }
}

/// 跌落档位（叙事级阈值）：<50cm 无，<150cm 轻，<400cm 中，<800cm 重，≥800cm 致命。
pub fn fall_tier(height_cm: i64) -> CollisionTier {
    if height_cm < 50 {
        CollisionTier::None
    } else if height_cm < 150 {
        CollisionTier::Minor
    } else if height_cm < 400 {
        CollisionTier::Moderate
    } else if height_cm < 800 {
        CollisionTier::Severe
    } else {
        CollisionTier::Lethal
    }
}

/// 自由落体末速度（cm/s，整数）：`v = sqrt(2*g*h)`，g=980 cm/s²。
pub fn free_fall_speed_cm_s(height_cm: i64) -> i64 {
    if height_cm <= 0 {
        return 0;
    }
    let sq = 2u128 * 980u128 * height_cm as u128;
    isqrt_u128(sq) as i64
}

/// 一维匀加速运动位移（cm）：
/// `x = x0 + v0*dt_ms/1000 + a*dt_ms^2/(2*1000^2)`（整数截断，确定性）。
pub fn kinematics_1d_cm(x0_cm: i64, v0_cm_s: i64, accel_cm_s2: i64, dt_ms: i64) -> i64 {
    if dt_ms <= 0 {
        return x0_cm;
    }
    let dt = i128::from(dt_ms);
    let linear = i128::from(v0_cm_s) * dt / 1000;
    let quadratic = i128::from(accel_cm_s2) * dt * dt / 2_000_000;
    let out = i128::from(x0_cm) + linear + quadratic;
    i64::try_from(out).unwrap_or(if out > 0 { i64::MAX } else { i64::MIN })
}

/// 风寒体感（0.1℃）：低于 10℃ 且风速 > 0 时按每 1 m/s 降 0.3℃（简化线性，不做完整风寒公式）。
pub fn wind_chill_c_x10(temp_c_x10: i64, wind_mps_x10: i64) -> i64 {
    if temp_c_x10 >= 100 || wind_mps_x10 <= 0 {
        return temp_c_x10;
    }
    let mps = wind_mps_x10 / 10;
    (temp_c_x10 - mps * 3).max(-600)
}

/// 简化蒸发速率读数（0..=1000，千分位相对速率，不做 PDE）：
/// 基底 = 温度超出 10℃ 的部分与风速，再乘干燥度 `(100-humidity)/100`。
pub fn evaporation_rate_permille(temp_c_x10: i64, humidity_pct: u32, wind_mps_x10: i64) -> i64 {
    let warm = (temp_c_x10 - 100).max(0) / 10;
    let wind = wind_mps_x10.max(0) / 10;
    let dry = 100i64 - i64::from(humidity_pct.min(100));
    let raw = (warm + wind) * dry * 10 / 100;
    raw.clamp(0, 1000)
}

// ---------------------------------------------------------------------------
// 5. 基础生理（与 update_physiology 共用读数/边界）
// ---------------------------------------------------------------------------

pub const TEMP_MIN_X10: i64 = 320;
pub const TEMP_MAX_X10: i64 = 430;
pub const TEMP_NORMAL_X10: i64 = 365;
pub const HEART_MIN: i32 = 30;
pub const HEART_MAX: i32 = 220;
pub const RESP_MIN: i32 = 4;
pub const RESP_MAX: i32 = 60;
/// M2.1 亲密/日常生理动态常量（全部为有界整数计时器，单位见名）。
pub const AROUSAL_MAX: i32 = 100;
pub const ERECTION_MAX: i32 = 100;
pub const REFRACTORY_DEFAULT_MINUTES: i64 = 30;
pub const REFRACTORY_MAX_MINUTES: i64 = 240;
pub const POST_ORGASM_RECOVERY_MAX: i32 = 100;
pub const ENERGY_MAX: i32 = 100;
pub const SLEEP_DEBT_MAX: i32 = 100;
pub const DISCOMFORT_MAX: i32 = 100;
/// M3.2-S6（G3 液体预算）：0..=100 的液体/湿润预算标量；0 = 中性未设定/已干。
pub const FLUID_BUDGET_MAX: i32 = 100;
/// 蒸发结算的默认湿度（%）与风速（0.1 m/s）：中性室内基线（50% / 无风），供 `evaporation_rate_permille` 使用。
pub const EVAPORATION_DEFAULT_HUMIDITY_PCT: u32 = 50;
pub const EVAPORATION_DEFAULT_WIND_MPS_X10: i64 = 0;

/// 活动强度档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Rest,
    Light,
    Moderate,
    Heavy,
}

impl Activity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Light => "light",
            Self::Moderate => "moderate",
            Self::Heavy => "heavy",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "rest" => Some(Self::Rest),
            "light" => Some(Self::Light),
            "moderate" => Some(Self::Moderate),
            "heavy" => Some(Self::Heavy),
            _ => None,
        }
    }
}

/// 基础生理状态（数值有界；未知细项保留在 `extra`）。
#[derive(Debug, Clone, PartialEq)]
pub struct PhysiologyState {
    pub fatigue: i32,
    pub sleepiness: i32,
    pub hunger: i32,
    pub thirst: i32,
    pub pain: i32,
    pub injury: i32,
    pub bleeding: i32,
    /// 体温（0.1℃），320..430，正常 365。
    pub body_temp_c_x10: i64,
    pub heart_rate: i32,
    pub respiration: i32,
    /// 亲密生理：唤醒度 0..100、勃起度 0..100、不应期剩余分钟 0..240、高潮后恢复 0..100。
    pub arousal: i32,
    pub erection: i32,
    pub refractory_minutes: i64,
    pub post_orgasm_recovery: i32,
    /// 日常生理：精力 0..100、睡眠债 0..100、泌尿不适 0..100、生殖器不适 0..100。
    pub energy: i32,
    pub sleep_debt: i32,
    pub urinary_discomfort: i32,
    pub genital_discomfort: i32,
    /// 液体预算 0..=100（M3.2-S6 · G3）：默认 0 中性；每 tick 按 `evaporation_rate_permille` 比例蒸发，注入只来自世界模型信号。
    pub fluid_budget: i32,
    pub extra: BTreeMap<String, Json>,
}

impl Default for PhysiologyState {
    fn default() -> Self {
        Self {
            fatigue: 10,
            sleepiness: 10,
            hunger: 15,
            thirst: 15,
            pain: 0,
            injury: 0,
            bleeding: 0,
            body_temp_c_x10: TEMP_NORMAL_X10,
            heart_rate: 72,
            respiration: 14,
            arousal: 0,
            erection: 0,
            refractory_minutes: 0,
            post_orgasm_recovery: 0,
            energy: 80,
            sleep_debt: 10,
            urinary_discomfort: 0,
            genital_discomfort: 0,
            fluid_budget: 0,
            extra: BTreeMap::new(),
        }
    }
}

impl PhysiologyState {
    pub fn clamped(&self) -> (Self, Vec<String>) {
        let mut clamped = Vec::new();
        let clamp_i32 = |name: &str, value: i32, min: i32, max: i32, out: &mut Vec<String>| {
            if value != value.clamp(min, max) {
                out.push(name.to_string());
            }
            value.clamp(min, max)
        };
        let st = Self {
            fatigue: clamp_i32("fatigue", self.fatigue, 0, 100, &mut clamped),
            sleepiness: clamp_i32("sleepiness", self.sleepiness, 0, 100, &mut clamped),
            hunger: clamp_i32("hunger", self.hunger, 0, 100, &mut clamped),
            thirst: clamp_i32("thirst", self.thirst, 0, 100, &mut clamped),
            pain: clamp_i32("pain", self.pain, 0, 100, &mut clamped),
            injury: clamp_i32("injury", self.injury, 0, 100, &mut clamped),
            bleeding: clamp_i32("bleeding", self.bleeding, 0, 100, &mut clamped),
            body_temp_c_x10: {
                let v = self.body_temp_c_x10.clamp(TEMP_MIN_X10, TEMP_MAX_X10);
                if v != self.body_temp_c_x10 {
                    clamped.push("body_temp_c_x10".to_string());
                }
                v
            },
            heart_rate: clamp_i32(
                "heart_rate",
                self.heart_rate,
                HEART_MIN,
                HEART_MAX,
                &mut clamped,
            ),
            respiration: clamp_i32(
                "respiration",
                self.respiration,
                RESP_MIN,
                RESP_MAX,
                &mut clamped,
            ),
            arousal: clamp_i32("arousal", self.arousal, 0, AROUSAL_MAX, &mut clamped),
            erection: clamp_i32("erection", self.erection, 0, ERECTION_MAX, &mut clamped),
            refractory_minutes: {
                let v = self.refractory_minutes.clamp(0, REFRACTORY_MAX_MINUTES);
                if v != self.refractory_minutes {
                    clamped.push("refractory_minutes".to_string());
                }
                v
            },
            post_orgasm_recovery: clamp_i32(
                "post_orgasm_recovery",
                self.post_orgasm_recovery,
                0,
                POST_ORGASM_RECOVERY_MAX,
                &mut clamped,
            ),
            energy: clamp_i32("energy", self.energy, 0, ENERGY_MAX, &mut clamped),
            sleep_debt: clamp_i32(
                "sleep_debt",
                self.sleep_debt,
                0,
                SLEEP_DEBT_MAX,
                &mut clamped,
            ),
            urinary_discomfort: clamp_i32(
                "urinary_discomfort",
                self.urinary_discomfort,
                0,
                DISCOMFORT_MAX,
                &mut clamped,
            ),
            genital_discomfort: clamp_i32(
                "genital_discomfort",
                self.genital_discomfort,
                0,
                DISCOMFORT_MAX,
                &mut clamped,
            ),
            fluid_budget: clamp_i32(
                "fluid_budget",
                self.fluid_budget,
                0,
                FLUID_BUDGET_MAX,
                &mut clamped,
            ),
            extra: self.extra.clone(),
        };
        (st, clamped)
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        for (key, value) in &self.extra {
            obj.insert(key.clone(), value.clone());
        }
        obj.insert("fatigue".to_string(), Json::from(i64::from(self.fatigue)));
        obj.insert(
            "sleepiness".to_string(),
            Json::from(i64::from(self.sleepiness)),
        );
        obj.insert("hunger".to_string(), Json::from(i64::from(self.hunger)));
        obj.insert("thirst".to_string(), Json::from(i64::from(self.thirst)));
        obj.insert("pain".to_string(), Json::from(i64::from(self.pain)));
        obj.insert("injury".to_string(), Json::from(i64::from(self.injury)));
        obj.insert("bleeding".to_string(), Json::from(i64::from(self.bleeding)));
        obj.insert(
            "body_temp_c_x10".to_string(),
            Json::from(self.body_temp_c_x10),
        );
        obj.insert(
            "heart_rate".to_string(),
            Json::from(i64::from(self.heart_rate)),
        );
        obj.insert(
            "respiration".to_string(),
            Json::from(i64::from(self.respiration)),
        );
        obj.insert("arousal".to_string(), Json::from(i64::from(self.arousal)));
        obj.insert("erection".to_string(), Json::from(i64::from(self.erection)));
        obj.insert(
            "refractory_minutes".to_string(),
            Json::from(self.refractory_minutes),
        );
        obj.insert(
            "post_orgasm_recovery".to_string(),
            Json::from(i64::from(self.post_orgasm_recovery)),
        );
        obj.insert("energy".to_string(), Json::from(i64::from(self.energy)));
        obj.insert(
            "sleep_debt".to_string(),
            Json::from(i64::from(self.sleep_debt)),
        );
        obj.insert(
            "urinary_discomfort".to_string(),
            Json::from(i64::from(self.urinary_discomfort)),
        );
        obj.insert(
            "genital_discomfort".to_string(),
            Json::from(i64::from(self.genital_discomfort)),
        );
        obj.insert(
            "fluid_budget".to_string(),
            Json::from(i64::from(self.fluid_budget)),
        );
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        let mut state = Self::default();
        let mut extra = BTreeMap::new();
        for (key, val) in obj {
            let int = val.as_i64().map(|v| v as i32);
            match key.as_str() {
                "fatigue" => state.fatigue = int?,
                "sleepiness" => state.sleepiness = int?,
                "hunger" => state.hunger = int?,
                "thirst" => state.thirst = int?,
                "pain" => state.pain = int?,
                "injury" => state.injury = int?,
                "bleeding" => state.bleeding = int?,
                "body_temp_c_x10" => state.body_temp_c_x10 = val.as_i64()?,
                "heart_rate" => state.heart_rate = int?,
                "respiration" => state.respiration = int?,
                "arousal" => state.arousal = int?,
                "erection" => state.erection = int?,
                "refractory_minutes" => state.refractory_minutes = val.as_i64()?,
                "post_orgasm_recovery" => state.post_orgasm_recovery = int?,
                "energy" => state.energy = int?,
                "sleep_debt" => state.sleep_debt = int?,
                "urinary_discomfort" => state.urinary_discomfort = int?,
                "genital_discomfort" => state.genital_discomfort = int?,
                "fluid_budget" => state.fluid_budget = int?,
                _ => {
                    extra.insert(key.clone(), val.clone());
                }
            }
        }
        state.extra = extra;
        let (clamped, _) = state.clamped();
        Some(clamped)
    }
}

/// 生理推进输入（dt 显式传入）。
#[derive(Debug, Clone, PartialEq)]
pub struct PhysiologyInputs {
    pub dt_minutes: u32,
    pub activity: Activity,
    pub ambient_temp_c_x10: i64,
    pub food_units: i32,
    pub water_units: i32,
    pub injury_delta: i32,
    pub bleeding_delta: i32,
    pub sleeping: bool,
    /// 亲密刺激强度（0..=100；只由世界模型/输入事件给出，不由 LLM 直接写状态）。
    pub intimate_stimulus: i32,
    pub urinary_discomfort_delta: i32,
    pub genital_discomfort_delta: i32,
    /// 液体预算注入（世界模型信号/事件给出，不由 LLM 直接写；有界 0..=100）。
    pub fluid_delta: i32,
    /// 蒸发结算的环境输入（湿度 %、风速 0.1 m/s），中性值见 `EVAPORATION_DEFAULT_*`。
    pub humidity_pct: u32,
    pub wind_mps_x10: i64,
    /// 物种/发情设定（G6）：缺省为未设定/中性；设定优先，不做现实基线校验。
    pub species_cycle_days: u32,
    pub species_estrus: bool,
    pub species_reflex_flags: Vec<String>,
}

impl Default for PhysiologyInputs {
    fn default() -> Self {
        Self {
            dt_minutes: 1,
            activity: Activity::Rest,
            ambient_temp_c_x10: 200,
            food_units: 0,
            water_units: 0,
            injury_delta: 0,
            bleeding_delta: 0,
            sleeping: false,
            intimate_stimulus: 0,
            urinary_discomfort_delta: 0,
            genital_discomfort_delta: 0,
            fluid_delta: 0,
            humidity_pct: EVAPORATION_DEFAULT_HUMIDITY_PCT,
            wind_mps_x10: EVAPORATION_DEFAULT_WIND_MPS_X10,
            species_cycle_days: 0,
            species_estrus: false,
            species_reflex_flags: Vec::new(),
        }
    }
}

/// 生理推进结果（含被截断字段列表）。
#[derive(Debug, Clone, PartialEq)]
pub struct PhysiologyOutcome {
    pub state: PhysiologyState,
    pub clamped_fields: Vec<String>,
    pub readouts: Vec<ScienceReadout>,
}

/// 基础生理推进（确定性整数公式；每项计算后夹紧到边界）。
pub fn step_physiology(current: &PhysiologyState, inputs: &PhysiologyInputs) -> PhysiologyOutcome {
    let dt = i64::from(inputs.dt_minutes);
    let activity_cost = match inputs.activity {
        Activity::Rest => 4,
        Activity::Light => 8,
        Activity::Moderate => 16,
        Activity::Heavy => 28,
    };
    let sleep_rest = if inputs.sleeping { 120 } else { 0 };
    let fatigue = current.fatigue as i64 + dt * activity_cost / 100 - sleep_rest
        + if inputs.sleeping { 0 } else { dt / 20 };
    let sleepiness = current.sleepiness as i64
        + if inputs.sleeping {
            -dt * 4
        } else {
            dt * (activity_cost / 4).max(1) / 10
        };
    let hunger = current.hunger as i64 + dt / 30 - i64::from(inputs.food_units) * 25;
    let thirst = current.thirst as i64 + dt / 20 - i64::from(inputs.water_units) * 30;

    let ambient_shift = if inputs.ambient_temp_c_x10 < 50 {
        -dt / 15
    } else if inputs.ambient_temp_c_x10 > 360 {
        dt / 25
    } else if inputs.ambient_temp_c_x10 < 150 && !inputs.sleeping {
        -dt / 40
    } else {
        0
    };
    let fever = if current.injury >= 60 || current.bleeding >= 50 {
        dt / 20
    } else {
        0
    };
    let temp_target = TEMP_NORMAL_X10 + ambient_shift * 2 + fever * 2;
    let temp_delta = (temp_target - current.body_temp_c_x10).clamp(-dt / 4 - 1, dt / 4 + 1);
    let body_temp = current.body_temp_c_x10 + temp_delta;

    let fatigue_v = i32::try_from(fatigue)
        .unwrap_or(if fatigue > 0 { 100 } else { 0 })
        .clamp(0, 100);
    let sleepiness_v = i32::try_from(sleepiness).unwrap_or(100).clamp(0, 100);
    let hunger_v = i32::try_from(hunger).unwrap_or(100).clamp(0, 100);
    let thirst_v = i32::try_from(thirst).unwrap_or(100).clamp(0, 100);
    let pain_v = current
        .pain
        .saturating_add(inputs.injury_delta / 2)
        .clamp(0, 100);
    let injury_v = current
        .injury
        .saturating_add(inputs.injury_delta)
        .clamp(0, 100);
    let bleeding_v = current
        .bleeding
        .saturating_add(inputs.bleeding_delta)
        .clamp(0, 100);
    let temp_v = body_temp.clamp(TEMP_MIN_X10, TEMP_MAX_X10);

    let activity_hr = match inputs.activity {
        Activity::Rest => 0,
        Activity::Light => 8,
        Activity::Moderate => 28,
        Activity::Heavy => 60,
    };
    let heart = 68 + activity_hr + (temp_v - TEMP_NORMAL_X10) as i32 * 3 + bleeding_v / 5
        - if inputs.sleeping { 10 } else { 0 };
    let respiration = 14 + activity_hr / 6 + (fatigue_v / 40) + pain_v / 30;
    let heart_v = heart.clamp(HEART_MIN, HEART_MAX);
    let resp_v = respiration.clamp(RESP_MIN, RESP_MAX);

    // M2.1 亲密生理（确定性有界计时器）：刺激来自世界模型输入，非 LLM 直接改状态。
    let stimulus = inputs.intimate_stimulus.clamp(0, 100);
    let refractory_next = (current.refractory_minutes - dt).max(0);
    // G6：发情期设定只加一个确定性的小基线偏置（设定优先、不评判）；未设定/中性为 0。
    let estrus_bias = if inputs.species_estrus {
        (dt / 10).max(1)
    } else {
        0
    };
    let mut arousal_raw =
        i64::from(current.arousal) + i64::from(stimulus) / 2 + estrus_bias - dt / 5;
    let mut erection_raw = i64::from(current.erection);
    let mut orgasm = false;
    if refractory_next > 0 {
        erection_raw = 0;
        arousal_raw = arousal_raw.min(40);
    } else if stimulus > 0 && arousal_raw > 20 {
        erection_raw += i64::from(stimulus) / 2;
    } else {
        erection_raw -= dt / 4;
    }
    if refractory_next == 0 && stimulus >= 80 && arousal_raw >= 90 {
        orgasm = true;
        arousal_raw = 10;
        erection_raw = 0;
    }
    let arousal_v = i32::try_from(arousal_raw)
        .unwrap_or(AROUSAL_MAX)
        .clamp(0, AROUSAL_MAX);
    let erection_v = i32::try_from(erection_raw)
        .unwrap_or(ERECTION_MAX)
        .clamp(0, ERECTION_MAX);
    let refractory_v = if orgasm {
        REFRACTORY_DEFAULT_MINUTES
    } else {
        refractory_next
    };
    let recovery_v = if orgasm {
        POST_ORGASM_RECOVERY_MAX
    } else {
        (current.post_orgasm_recovery - i32::try_from(dt / 2).unwrap_or(i32::MAX))
            .clamp(0, POST_ORGASM_RECOVERY_MAX)
    };

    // 日常生理：精力跟随疲劳、睡眠债随清醒累积/睡眠偿还、不适按输入与脱水缓慢变化。
    let energy_target = 100 - fatigue_v;
    let energy_v = (current.energy + (energy_target - current.energy) / 10).clamp(0, ENERGY_MAX);
    let sleep_debt_raw = if inputs.sleeping {
        current.sleep_debt - i32::try_from(dt * 2).unwrap_or(i32::MAX)
    } else {
        current.sleep_debt + i32::try_from(dt / 10).unwrap_or(0)
    };
    let sleep_debt_v = sleep_debt_raw.clamp(0, SLEEP_DEBT_MAX);
    let thirst_factor = if thirst_v >= 70 { dt / 10 } else { 0 };
    let urinary_v = (current.urinary_discomfort
        + inputs.urinary_discomfort_delta
        + i32::try_from(thirst_factor).unwrap_or(0)
        - i32::try_from(dt / 10).unwrap_or(0))
    .clamp(0, DISCOMFORT_MAX);
    let genital_v = (current.genital_discomfort + inputs.genital_discomfort_delta
        - i32::try_from(dt / 10).unwrap_or(0))
    .clamp(0, DISCOMFORT_MAX);
    // G3 液体预算与蒸发：先叠加世界模型注入（0..=100 有界），再按既有 `evaporation_rate_permille`
    // （温度/湿度/风速）比例扣减；有预算时至少扣 1（保证单调衰减到 0、不饱和、不负数）。
    let fluid_injected = current
        .fluid_budget
        .saturating_add(inputs.fluid_delta)
        .clamp(0, FLUID_BUDGET_MAX);
    let evap_rate = evaporation_rate_permille(
        inputs.ambient_temp_c_x10,
        inputs.humidity_pct,
        inputs.wind_mps_x10,
    )
    .clamp(0, 1000);
    let fluid_v = if fluid_injected > 0 && evap_rate > 0 {
        let cut = (i64::from(fluid_injected) * evap_rate / 1000).max(1);
        (i64::from(fluid_injected) - cut).clamp(0, i64::from(FLUID_BUDGET_MAX)) as i32
    } else {
        fluid_injected
    };

    let next = PhysiologyState {
        fatigue: fatigue_v,
        sleepiness: sleepiness_v,
        hunger: hunger_v,
        thirst: thirst_v,
        pain: pain_v,
        injury: injury_v,
        bleeding: bleeding_v,
        body_temp_c_x10: temp_v,
        heart_rate: heart_v,
        respiration: resp_v,
        arousal: arousal_v,
        erection: erection_v,
        refractory_minutes: refractory_v,
        post_orgasm_recovery: recovery_v,
        energy: energy_v,
        sleep_debt: sleep_debt_v,
        urinary_discomfort: urinary_v,
        genital_discomfort: genital_v,
        fluid_budget: fluid_v,
        extra: current.extra.clone(),
    };
    let (state, clamped_fields) = next.clamped();
    let readouts = vec![
        ScienceReadout::new(
            "science.physiology.fatigue",
            "0-100",
            Json::from(i64::from(state.fatigue)),
        )
        .with_range(0.0, 100.0, clamped_fields.iter().any(|f| f == "fatigue")),
        ScienceReadout::new(
            "science.physiology.body_temp",
            "celsius_x10",
            Json::from(state.body_temp_c_x10),
        )
        .with_range(
            TEMP_MIN_X10 as f64,
            TEMP_MAX_X10 as f64,
            clamped_fields.iter().any(|f| f == "body_temp_c_x10"),
        ),
        ScienceReadout::new(
            "science.physiology.heart_rate",
            "bpm",
            Json::from(i64::from(state.heart_rate)),
        )
        .with_range(
            HEART_MIN as f64,
            HEART_MAX as f64,
            clamped_fields.iter().any(|f| f == "heart_rate"),
        ),
        ScienceReadout::new(
            "science.physiology.arousal",
            "0-100",
            Json::from(i64::from(state.arousal)),
        )
        .with_range(0.0, 100.0, clamped_fields.iter().any(|f| f == "arousal")),
        ScienceReadout::new(
            "science.physiology.erection",
            "0-100",
            Json::from(i64::from(state.erection)),
        )
        .with_range(0.0, 100.0, clamped_fields.iter().any(|f| f == "erection")),
        ScienceReadout::new(
            "science.physiology.energy",
            "0-100",
            Json::from(i64::from(state.energy)),
        )
        .with_range(0.0, 100.0, clamped_fields.iter().any(|f| f == "energy")),
        ScienceReadout::new(
            "science.physiology.fluid_budget",
            "0-100",
            Json::from(i64::from(state.fluid_budget)),
        )
        .with_range(
            0.0,
            f64::from(FLUID_BUDGET_MAX),
            clamped_fields.iter().any(|f| f == "fluid_budget"),
        ),
    ];
    PhysiologyOutcome {
        state,
        clamped_fields,
        readouts,
    }
}

// ---------------------------------------------------------------------------
// 6. 确定性随机与概率表（复用 WorldRng）
// ---------------------------------------------------------------------------

/// 用上下文派生确定性 RNG：`seed + domain + parts`。
pub fn context_rng(seed: &str, domain: &str, parts: &[&str]) -> WorldRng {
    let ctx = parts.join("|");
    WorldRng::from_context(seed, domain, &ctx)
}

/// 按权重表确定性选一个下标；总权重为 0 返回 None。
pub fn weighted_pick(rng: &mut WorldRng, weights: &[u32]) -> Option<usize> {
    let total: u64 = weights.iter().map(|w| u64::from(*w)).sum();
    if total == 0 {
        return None;
    }
    let roll = rng.next_u64() % total;
    let mut acc = 0u64;
    for (idx, weight) in weights.iter().enumerate() {
        acc += u64::from(*weight);
        if roll < acc {
            return Some(idx);
        }
    }
    Some(weights.len().saturating_sub(1))
}

/// 百分比判定（0..=100），确定性。
pub fn roll_percent(rng: &mut WorldRng, percent: u32) -> bool {
    if percent == 0 {
        return false;
    }
    if percent >= 100 {
        return true;
    }
    (rng.next_u64() % 100) < u64::from(percent)
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M3.1-SCI：基础科学「十张表」的确定性查表原语（§11.30）。
//!
//! 口径：只要常量表 + 加减乘除，不解 PDE / Navier–Stokes，不引第三方；所有结果有界、同输入同输出。
//! 十表：物理常数、太阳几何、大气与温度、水文、生物代谢、农业、疫病 SIR、材料、化学布尔、确定性随机。
#![forbid(unsafe_code)]

use world_core::WorldRng;

// ---------------------------------------------------------------------------
// 1. 物理常数表
// ---------------------------------------------------------------------------
pub const GRAVITY_M_S2_X10: i64 = 98;
pub const AIR_DENSITY_KG_M3_X1000: i64 = 1225;
pub const WATER_FREEZE_C_X10: i64 = 0;
pub const WATER_BOILING_C_X10: i64 = 1000;
pub const SOUND_SPEED_M_S: i64 = 343;

/// 风压（Pa × 100）：q = ½ ρ v²。
pub fn wind_pressure_pa_x100(speed_mps_x10: i64, air_density_x1000: i64) -> i64 {
    let v = speed_mps_x10.max(0);
    let rho = air_density_x1000.max(0);
    // 0.5 * rho/1000 * (v/10)^2 = rho * v^2 / 200000 (Pa) → ×100 = rho * v^2 / 2000
    (rho.saturating_mul(v).saturating_mul(v) / 2_000).clamp(0, 10_000_000)
}

/// 落物时间（毫秒）：t = sqrt(2h/g)，h 单位厘米。
pub fn fall_time_ms(height_cm: i64) -> i64 {
    let h = height_cm.max(0);
    // t^2 = 2h / 100 / (9.8/10) = 2h/98 秒² → 毫秒² = 2h/98*1e6 = h*2000000/98
    let t2 = (h as u128).saturating_mul(2_000_000) / 98;
    crate::science::isqrt_u128(t2) as i64
}

// ---------------------------------------------------------------------------
// 2. 太阳几何表
// ---------------------------------------------------------------------------
pub const SOLAR_DECLINATION_X10: [i64; 12] = [
    -232, -180, -60, 110, 255, 320, 305, 215, 90, -60, -190, -240,
];

/// 月首近似太阳赤纬（0.1°），按月份长度粗略插值到日。
pub fn solar_declination_deg_x10(day_of_year: i32) -> i64 {
    let day = day_of_year.clamp(1, 365) - 1;
    let idx = ((day as usize) * 12 / 365).min(11);
    SOLAR_DECLINATION_X10[idx]
}

/// 正午太阳高度（0.1°）：h = 90° − |φ − δ|，夜间/极夜夹到 0。
pub fn noon_solar_altitude_deg_x10(lat_deg_x10: i64, day_of_year: i32) -> i64 {
    let dec = solar_declination_deg_x10(day_of_year);
    (900 - (lat_deg_x10 - dec).abs()).clamp(0, 900)
}

/// 昼长（分钟，24h 制，整数近似）。
pub fn daylight_minutes(lat_deg_x10: i64, day_of_year: i32) -> i64 {
    let dec = solar_declination_deg_x10(day_of_year);
    // 简化查表近似：tan φ tan δ 的整数化，极昼/极夜夹紧。
    let lat = lat_deg_x10.clamp(-900, 900);
    let polar = lat.abs() > 660;
    if polar {
        let same_sign = lat.signum() == dec.signum() && dec != 0;
        return if same_sign { 1440 } else { 0 };
    }
    let h0 = (720 - lat.abs() * dec.abs() / 900).clamp(0, 1440);
    // 同半球夏季更长、冬季更短。
    if lat.signum() == dec.signum() {
        h0
    } else {
        1440 - h0
    }
}

// ---------------------------------------------------------------------------
// 3. 大气与温度表
// ---------------------------------------------------------------------------
/// 气温直减：6.5℃/km = 每米 0.065℃（×10 后每米 65/100）。
pub fn temperature_lapse_c_x10(altitude_m: i64) -> i64 {
    -(altitude_m.max(0).saturating_mul(65) / 1000)
}

/// 纬度每差 1° 的基准温度：赤道带 30℃，极地 -20℃，线性查表；叠加太阳赤纬与海拔修正。
pub fn latitude_base_temp_c_x10(lat_deg_x10: i64, day_of_year: i32, altitude_m: i64) -> i64 {
    let lat_abs = lat_deg_x10.abs().clamp(0, 900);
    let base = 300 - lat_abs * 500 / 900; // 300..200 (30℃..-20℃)
    let seasonal =
        solar_declination_deg_x10(day_of_year).saturating_mul(lat_deg_x10.clamp(-900, 900)) / 900; // 同半球夏季正、冬季负
    (base + seasonal / 4 + temperature_lapse_c_x10(altitude_m)).clamp(-500, 500)
}

// ---------------------------------------------------------------------------
// 4. 水文表
// ---------------------------------------------------------------------------
/// 蒸发量（mm × 10）：温度越高、湿度越低、风越大蒸发越快。
pub fn evaporation_mm_x10(temp_c_x10: i64, humidity_pct: u32, wind_mps_x10: i64) -> i64 {
    let warm = (temp_c_x10 - 50).max(0);
    let dry = 100 - i64::from(humidity_pct.min(100));
    let wind = (wind_mps_x10 / 10).clamp(1, 30);
    (warm * dry * wind / 10_000).clamp(0, 500)
}

/// 汇流流量（升/秒 × 100）：降水(mm×10) × 集水面积(km²×10) × 径流系数(‰)。
pub fn runoff_flow_lps_x100(precip_mm_x10: i64, area_km2_x10: i64, runoff_permille: i64) -> i64 {
    let p = precip_mm_x10.max(0);
    let area = area_km2_x10.max(0);
    let c = runoff_permille.clamp(0, 1000);
    // mm × km² = 1000 m³；每 10 分钟步长近似 → 升/秒简化查表。
    p.saturating_mul(area).saturating_mul(c) / 600_000
}

/// 雨季降水分配（‰，按季节 4 档：春 250 / 夏 350 / 秋 250 / 冬 150）。
pub fn seasonal_precip_permille(day_of_year: i32) -> i64 {
    match ((day_of_year.clamp(1, 365) - 1) / 91) % 4 {
        0 => 250,
        1 => 350,
        2 => 250,
        _ => 150,
    }
}

// ---------------------------------------------------------------------------
// 5. 生物代谢表（克莱伯定律）
// ---------------------------------------------------------------------------
/// 代谢率（毫 kcal/日）：基准锚点 0.59 g ≈ 0.33 kcal/日（按 体重^0.75 缩放）。
pub fn kleiber_kcal_per_day_milli(weight_g_milli: i64) -> i64 {
    let w = weight_g_milli.max(0) as f64 / 1000.0; // g
    if w <= 0.0 {
        return 0;
    }
    let v = 330.0 * (w / 0.59).powf(0.75);
    if v.is_finite() {
        (v.round() as i64).clamp(0, i64::MAX / 2)
    } else {
        i64::MAX / 2
    }
}

// ---------------------------------------------------------------------------
// 6. 农业表
// ---------------------------------------------------------------------------
pub const GDD_BASE_C_X10: i64 = 100;
pub const GDD_SEASON_TARGET_X10: i64 = 18_000; // 约 ≥10℃ 积温 1800℃·d

/// 当日积温增量（℃·d × 10）：低于 10℃ 不计。
pub fn gdd_delta_x10(mean_temp_c_x10: i64) -> i64 {
    (mean_temp_c_x10 - GDD_BASE_C_X10).max(0)
}

/// 亩产（kg/亩 × 10）：积温达标率 × 水分满足率 × 地力。
pub fn grain_yield_kg_per_mu_x10(gdd_x10: i64, water_mm: i64, fertility_pct: u32) -> i64 {
    let gdd_ratio =
        (gdd_x10.min(GDD_SEASON_TARGET_X10) * 1000 / GDD_SEASON_TARGET_X10).clamp(0, 1000);
    let water_ratio = match water_mm {
        w if w < 200 => (w.max(0) * 5).clamp(0, 1000),
        w if w > 1200 => (1000 - ((w - 1200).min(800) * 5) / 8).clamp(0, 1000),
        _ => 1000,
    };
    let fert = i64::from(fertility_pct.min(100));
    // 基准 300 kg/亩 ×10 = 3000。
    (3000 * gdd_ratio / 1000 * water_ratio / 1000 * fert / 100).clamp(0, 5000)
}

// ---------------------------------------------------------------------------
// 7. 疫病表：简易确定性 SIR（千分比整数）
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SirState {
    pub susceptible_permille: i64,
    pub infected_permille: i64,
    pub recovered_permille: i64,
}

impl Default for SirState {
    fn default() -> Self {
        Self {
            susceptible_permille: 999,
            infected_permille: 1,
            recovered_permille: 0,
        }
    }
}

impl SirState {
    pub fn step(&self, contact_permille: i64, recovery_permille: i64) -> Self {
        let total = self.susceptible_permille + self.infected_permille + self.recovered_permille;
        let beta = contact_permille.clamp(0, 1000);
        let gamma = recovery_permille.clamp(1, 1000);
        let infection =
            (self.susceptible_permille * self.infected_permille / 1000 * beta / 1000).max(0);
        let recovered = (self.infected_permille * gamma / 1000).max(0);
        let mut s = self.susceptible_permille - infection;
        let mut i = self.infected_permille + infection - recovered;
        let mut r = self.recovered_permille + recovered;
        // 守恒与有界。
        let sum = s + i + r;
        if sum > total && sum > 0 {
            s = s * total / sum;
            i = i * total / sum;
            r = total - s - i;
        }
        Self {
            susceptible_permille: s.clamp(0, 1000),
            infected_permille: i.clamp(0, 1000),
            recovered_permille: r.clamp(0, 1000),
        }
    }
}

// ---------------------------------------------------------------------------
// 8. 材料表
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialProperty {
    pub name: &'static str,
    /// 抗压/承重强度（kPa）。
    pub strength_kpa: i64,
    /// 熔点（℃）。
    pub melt_c: i64,
}

pub const MATERIALS: &[MaterialProperty] = &[
    MaterialProperty {
        name: "wood",
        strength_kpa: 8_000,
        melt_c: 300,
    },
    MaterialProperty {
        name: "brick",
        strength_kpa: 10_000,
        melt_c: 1_200,
    },
    MaterialProperty {
        name: "stone",
        strength_kpa: 60_000,
        melt_c: 1_250,
    },
    MaterialProperty {
        name: "iron",
        strength_kpa: 200_000,
        melt_c: 1_538,
    },
    MaterialProperty {
        name: "bronze",
        strength_kpa: 150_000,
        melt_c: 950,
    },
];

pub fn material_property(name: &str) -> Option<MaterialProperty> {
    MATERIALS
        .iter()
        .copied()
        .find(|m| m.name.eq_ignore_ascii_case(name))
}

/// 承重校核：载荷（kg）压在截面（cm²）上的近似压强（kPa）是否小于材料强度。
pub fn load_within_strength(material: &str, load_kg: i64, area_cm2: i64) -> bool {
    let Some(prop) = material_property(material) else {
        return false;
    };
    if area_cm2 <= 0 || load_kg < 0 {
        return false;
    }
    // kPa = kg * 9.8 / (area_cm2 / 10000) / 1000 ≈ kg * 98 / area_cm2
    let pressure_kpa = load_kg.saturating_mul(98) / area_cm2;
    pressure_kpa <= prop.strength_kpa
}

// ---------------------------------------------------------------------------
// 9. 化学布尔表
// ---------------------------------------------------------------------------
pub fn can_burn(substance: &str) -> bool {
    matches!(
        substance.to_ascii_lowercase().as_str(),
        "wood" | "paper" | "cloth" | "oil" | "coal" | "charcoal" | "straw" | "alcohol"
    )
}

pub fn can_smelt(ore: &str, fuel: &str) -> bool {
    let ore_ok = matches!(
        ore.to_ascii_lowercase().as_str(),
        "iron" | "copper" | "bronze" | "tin" | "gold" | "silver"
    );
    let fuel_ok = matches!(
        fuel.to_ascii_lowercase().as_str(),
        "coal" | "charcoal" | "wood"
    );
    ore_ok && fuel_ok
}

pub fn is_toxic(substance: &str) -> bool {
    matches!(
        substance.to_ascii_lowercase().as_str(),
        "lead" | "mercury" | "arsenic" | "nightshade" | "cyanide"
    )
}

// ---------------------------------------------------------------------------
// 10. 随机数表：复用 WorldRng，补泊松噪声（均值 milli）
// ---------------------------------------------------------------------------
/// 确定性泊松近似（均值 milli，返回整数样本 ≥ 0）：用 Knuth 乘积法，k 上限 64。
pub fn poisson_sample(rng: &mut WorldRng, mean_milli: i64) -> i64 {
    if mean_milli <= 0 {
        return 0;
    }
    let mean = mean_milli as f64 / 1000.0;
    if mean > 64.0 {
        // 大均值用正态近似，避免长循环。
        let u = (rng.next_u64() % 1_000_000_000) as f64 / 1_000_000_000.0;
        return ((mean + (mean.sqrt() * (u - 0.5) * 2.0)).round()).max(0.0) as i64;
    }
    let l = (-mean).exp();
    let mut k = 0i64;
    let mut p = 1.0f64;
    loop {
        k += 1;
        let u = (rng.next_u64() % 1_000_000_000) as f64 / 1_000_000_000.0;
        p *= u.max(1e-12);
        if p <= l || k > 64 {
            break;
        }
    }
    (k - 1).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_tables_are_deterministic_and_bounded() {
        assert_eq!(wind_pressure_pa_x100(100, AIR_DENSITY_KG_M3_X1000), 6125);
        assert!(fall_time_ms(200) > 0);
        assert_eq!(solar_declination_deg_x10(1), -232);
        assert_eq!(noon_solar_altitude_deg_x10(300, 172), 880);
        assert!((0..=1440).contains(&daylight_minutes(300, 172)));
        assert_eq!(temperature_lapse_c_x10(2500), -162);
        assert!(latitude_base_temp_c_x10(300, 172, 0) > latitude_base_temp_c_x10(300, 1, 0));
        assert!(evaporation_mm_x10(300, 30, 50) > evaporation_mm_x10(100, 90, 0));
        assert!(runoff_flow_lps_x100(500, 10, 400) >= 0);
        assert_eq!(
            seasonal_precip_permille(1)
                + seasonal_precip_permille(100)
                + seasonal_precip_permille(200)
                + seasonal_precip_permille(300),
            1000
        );
        assert_eq!(kleiber_kcal_per_day_milli(590), 330);
        assert!(grain_yield_kg_per_mu_x10(GDD_SEASON_TARGET_X10, 600, 80) > 0);
        let s0 = SirState::default();
        let s1 = s0.step(300, 100);
        let s2 = s0.step(300, 100);
        assert_eq!(s1, s2);
        assert_eq!(
            s1.susceptible_permille + s1.infected_permille + s1.recovered_permille,
            1000
        );
        assert!(
            material_property("iron").unwrap().melt_c > material_property("wood").unwrap().melt_c
        );
        assert!(load_within_strength("iron", 1000, 10));
        assert!(!load_within_strength("wood", 100000, 1));
        assert!(can_burn("wood") && !can_burn("stone"));
        assert!(can_smelt("iron", "charcoal") && !can_smelt("stone", "charcoal"));
        assert!(is_toxic("lead") && !is_toxic("water"));
        let mut r1 = WorldRng::from_context("seed", "poisson", "a");
        let mut r2 = WorldRng::from_context("seed", "poisson", "a");
        assert_eq!(poisson_sample(&mut r1, 3000), poisson_sample(&mut r2, 3000));
    }
}

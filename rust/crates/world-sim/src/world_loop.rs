// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M3.1-WORLD：确定性世界运转（天气序列 / 水文 / 农时粮产 / 人口 / SIR / 物价贸易民心）。
//!
//! 口径：只查 `world_rules::science_tables` 十表 + 整数增减，不调用 LLM、不解方程、不引第三方；
//! 同一 seed + 初始参数逐位可复现；状态全部有界，可序列化供无头推演与存档摘要。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, WorldRng};
use world_rules::science_tables::{
    GDD_SEASON_TARGET_X10, SirState, evaporation_mm_x10, gdd_delta_x10, grain_yield_kg_per_mu_x10,
    latitude_base_temp_c_x10, runoff_flow_lps_x100, seasonal_precip_permille,
};

#[derive(Debug, Clone, PartialEq)]
pub struct WorldLoopConfig {
    pub lat_deg_x10: i64,
    pub altitude_m: i64,
    pub initial_population: i64,
    /// 耕地面积（亩 × 10），随人口开垦但设上限。
    pub farmland_mu_x10: i64,
    pub farmers_permille: i64,
}

impl Default for WorldLoopConfig {
    fn default() -> Self {
        Self {
            lat_deg_x10: 300,
            altitude_m: 50,
            initial_population: 1200,
            farmland_mu_x10: 12_000,
            farmers_permille: 700,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorldLoopState {
    pub day: u64,
    pub year: i64,
    pub temp_c_x10: i64,
    pub precip_mm_x10: i64,
    pub soil_moisture_mm_x10: i64,
    pub river_flow_lps_x100: i64,
    pub gdd_x10: i64,
    pub grain_store_kg_x10: i64,
    pub last_harvest_kg_x10: i64,
    pub population: i64,
    pub farmers: i64,
    pub sir: SirState,
    pub price_index_x1000: i64,
    pub trade_volume_x100: i64,
    pub morale_permille: i64,
}

impl WorldLoopState {
    pub fn new(cfg: &WorldLoopConfig) -> Self {
        let population = cfg.initial_population.max(1);
        let farmers = population * cfg.farmers_permille.clamp(0, 1000) / 1000;
        Self {
            day: 0,
            year: 0,
            temp_c_x10: 150,
            precip_mm_x10: 0,
            soil_moisture_mm_x10: 3_000,
            river_flow_lps_x100: 0,
            gdd_x10: 0,
            // 初始存粮够 60 天。
            grain_store_kg_x10: population * 3_000,
            last_harvest_kg_x10: 0,
            population,
            farmers,
            sir: SirState::default(),
            price_index_x1000: 1_000,
            trade_volume_x100: 1_000,
            morale_permille: 600,
        }
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("day".to_string(), Json::from_u64(self.day));
        obj.insert("year".to_string(), Json::from(self.year));
        obj.insert("temp_c_x10".to_string(), Json::from(self.temp_c_x10));
        obj.insert("precip_mm_x10".to_string(), Json::from(self.precip_mm_x10));
        obj.insert(
            "soil_moisture_mm_x10".to_string(),
            Json::from(self.soil_moisture_mm_x10),
        );
        obj.insert(
            "river_flow_lps_x100".to_string(),
            Json::from(self.river_flow_lps_x100),
        );
        obj.insert("gdd_x10".to_string(), Json::from(self.gdd_x10));
        obj.insert(
            "grain_store_kg_x10".to_string(),
            Json::from(self.grain_store_kg_x10),
        );
        obj.insert(
            "last_harvest_kg_x10".to_string(),
            Json::from(self.last_harvest_kg_x10),
        );
        obj.insert("population".to_string(), Json::from(self.population));
        obj.insert("farmers".to_string(), Json::from(self.farmers));
        obj.insert(
            "sir".to_string(),
            Json::object(vec![
                (
                    "susceptible_permille",
                    Json::from(self.sir.susceptible_permille),
                ),
                ("infected_permille", Json::from(self.sir.infected_permille)),
                (
                    "recovered_permille",
                    Json::from(self.sir.recovered_permille),
                ),
            ]),
        );
        obj.insert(
            "price_index_x1000".to_string(),
            Json::from(self.price_index_x1000),
        );
        obj.insert(
            "trade_volume_x100".to_string(),
            Json::from(self.trade_volume_x100),
        );
        obj.insert(
            "morale_permille".to_string(),
            Json::from(self.morale_permille),
        );
        Json::Object(obj)
    }
}

/// 推进一天：天气 → 水文 → 积温/农时 → 收成 → 人口/SIR → 物价/贸易/民心。
pub fn step_world_day(state: &mut WorldLoopState, seed: &str, cfg: &WorldLoopConfig) {
    state.day = state.day.saturating_add(1);
    let doy = ((state.day - 1) % 365 + 1) as i32;
    if doy == 1 {
        state.year += 1;
        state.gdd_x10 = 0;
    }
    let mut rng =
        WorldRng::from_context(seed, "world-loop", &format!("{}:{}", state.day, state.year));
    let noise = (rng.next_u64() % 61) as i64 - 30;
    state.temp_c_x10 =
        (latitude_base_temp_c_x10(cfg.lat_deg_x10, doy, cfg.altitude_m) + noise).clamp(-500, 500);

    // 天气序列：季节分配 + 确定性泊松近似噪声。
    let seasonal = seasonal_precip_permille(doy);
    let wet_day = (rng.next_u64() % 1000) as i64;
    let rain_noise = (rng.next_u64() % 200) as i64;
    state.precip_mm_x10 = if wet_day < seasonal * 2 {
        seasonal * 4 / 10 + rain_noise
    } else {
        rain_noise / 10
    }
    .clamp(0, 3_000);

    // 水文：土壤湿度、蒸发、汇流。
    let evap = evaporation_mm_x10(state.temp_c_x10, (rng.next_u64() % 101) as u32, 20);
    state.soil_moisture_mm_x10 =
        (state.soil_moisture_mm_x10 + state.precip_mm_x10 - evap).clamp(0, 10_000);
    let catchment_km2_x10 = 100 + cfg.farmland_mu_x10 / 100;
    state.river_flow_lps_x100 = runoff_flow_lps_x100(
        state.precip_mm_x10 + state.soil_moisture_mm_x10 / 20,
        catchment_km2_x10,
        450,
    );

    // 农时：≥10℃ 积温累积。
    state.gdd_x10 = state
        .gdd_x10
        .saturating_add(gdd_delta_x10(state.temp_c_x10))
        .clamp(0, GDD_SEASON_TARGET_X10 * 2);
    let mut harvest = 0i64;
    if doy == 270 {
        let water_mm = state.soil_moisture_mm_x10 / 10 + state.precip_mm_x10 / 10;
        let fertility = (40 + state.soil_moisture_mm_x10 / 250).clamp(0, 100) as u32;
        let yield_x10 = grain_yield_kg_per_mu_x10(state.gdd_x10, water_mm, fertility);
        harvest = yield_x10 * cfg.farmland_mu_x10 / 10;
        state.last_harvest_kg_x10 = harvest;
        state.grain_store_kg_x10 = state.grain_store_kg_x10.saturating_add(harvest);
    }

    // 人口：口粮消耗与存粮约束。
    let daily_need = (state.population * 5).max(1); // kg ×10 / 日（约 0.5kg/人/日）
    let ate = state.grain_store_kg_x10.min(daily_need);
    state.grain_store_kg_x10 -= ate;
    let starving = ate < daily_need;
    let growth_permille = if starving {
        -8
    } else if state.grain_store_kg_x10 > daily_need * 120 {
        1
    } else {
        0
    };
    let growth = state.population * growth_permille / 1000;
    state.population = (state.population + growth).clamp(1, 10_000_000);
    state.farmers = state.population * cfg.farmers_permille.clamp(0, 1000) / 1000;

    // 疫病 SIR：每 30 天结算一次，人口稠密/灾年更易传播。
    if state.day % 30 == 0 {
        let contact = if starving { 420 } else { 180 } + (state.population / 10_000).min(200);
        state.sir = state.sir.step(contact, 60);
    }

    // 物价 / 贸易 / 民心：粮价与存粮负相关，贸易量随价格与收成波动，民心受粮价与瘟疫拖累。
    let target_price = (1_500_000 / (state.grain_store_kg_x10 / 100 + 100)).clamp(300, 3_000);
    state.price_index_x1000 = (state.price_index_x1000 * 9 + target_price) / 10;
    let trade_noise = (rng.next_u64() % 201) as i64 - 100;
    state.trade_volume_x100 =
        (state.trade_volume_x100 * 4 + (2_000 + harvest / 2_000) + trade_noise * 3) / 5;
    state.trade_volume_x100 = state.trade_volume_x100.clamp(0, 100_000);
    let food_morale = if starving {
        -120
    } else if state.grain_store_kg_x10 > daily_need * 90 {
        15
    } else {
        0
    };
    let health_morale = -state.sir.infected_permille * 3;
    let target_morale =
        (820 + food_morale + health_morale - state.price_index_x1000 / 30).clamp(0, 1000);
    state.morale_permille = (state.morale_permille * 4 + target_morale) / 5;
}

/// 无头推演：返回 `(最终状态, 实际天数)`。
pub fn run_world_loop(seed: &str, cfg: &WorldLoopConfig, years: u32) -> (WorldLoopState, u64) {
    let mut state = WorldLoopState::new(cfg);
    let days = u64::from(years) * 365;
    for _ in 0..days {
        step_world_day(&mut state, seed, cfg);
    }
    (state, days)
}

/// 将百年推演浓缩为概览 JSON（供 CLI 输出与文档回填）。
pub fn summarize_loop(
    seed: &str,
    years: u32,
    cfg: &WorldLoopConfig,
    state: &WorldLoopState,
) -> Json {
    Json::object(vec![
        ("seed", Json::from(seed.to_string())),
        ("years", Json::from_u64(u64::from(years))),
        ("days", Json::from_u64(state.day)),
        ("lat_deg_x10", Json::from(cfg.lat_deg_x10)),
        ("population", Json::from(state.population)),
        ("farmers", Json::from(state.farmers)),
        ("grain_store_kg_x10", Json::from(state.grain_store_kg_x10)),
        ("last_harvest_kg_x10", Json::from(state.last_harvest_kg_x10)),
        ("price_index_x1000", Json::from(state.price_index_x1000)),
        ("trade_volume_x100", Json::from(state.trade_volume_x100)),
        ("morale_permille", Json::from(state.morale_permille)),
        ("final_state", state.to_json()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn century_loop_is_deterministic_and_bounded() {
        let cfg = WorldLoopConfig::default();
        let start = std::time::Instant::now();
        let (a, days) = run_world_loop("seed-century", &cfg, 100);
        let elapsed = start.elapsed();
        let (b, _) = run_world_loop("seed-century", &cfg, 100);
        assert_eq!(days, 36_500);
        assert_eq!(a, b, "同 seed 百年推演必须逐位一致");
        assert_eq!(a.to_json().to_json_string(), b.to_json().to_json_string());
        assert!(
            elapsed.as_secs_f64() < 5.0,
            "百年推演耗时超预算：{elapsed:?}"
        );
        assert!(a.population > 0);
        assert!((0..=10_000).contains(&a.soil_moisture_mm_x10));
        assert!((0..=1000).contains(&a.morale_permille));
        assert!((0..=1000).contains(&a.price_index_x1000));
        assert!((0..=1000).contains(&a.sir.infected_permille));
        assert_eq!(
            a.sir.susceptible_permille + a.sir.infected_permille + a.sir.recovered_permille,
            1000
        );
        // 不同 seed 产生不同气象序列。
        let (c, _) = run_world_loop("other-seed", &cfg, 1);
        let (d, _) = run_world_loop("seed-century", &cfg, 1);
        assert_ne!(c.final_state_json(), d.final_state_json());
        let s = summarize_loop("seed-century", 100, &cfg, &a);
        assert_eq!(s.get("days").and_then(Json::as_u64), Some(36_500));
    }

    impl WorldLoopState {
        fn final_state_json(&self) -> String {
            self.to_json().to_json_string()
        }
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 世界推演配置：所有步进单位、SNN 参数、焦点与冷却都有默认值且可序列化调整。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;

/// 集中配置：RateField 全量背景 + 稀疏 LIF SNN 焦点的唯一默认推演路径。
#[derive(Debug, Clone, PartialEq)]
pub struct SimConfig {
    /// 每 tick 推进的世界分钟数（默认 1）。
    pub tick_minutes: u64,
    /// 背景步进 N：每 N 个 tick 做一次全量 RateField 步进（默认 1，即每 tick 全量背景）。
    pub background_stride_ticks: u64,
    /// 焦点半径（厘米），默认 300_000（3 公里，叙事级）。
    pub focus_radius_cm: i64,
    /// 焦点集合上限（默认 8）。
    pub focus_limit: usize,
    /// 焦点事件回看窗口（tick，默认 30）。
    pub focus_event_window_ticks: u64,
    /// 接触频率窗口（tick，默认 120）。
    pub contact_window_ticks: u64,
    /// SNN 放电阈值（千分位，默认 1000）。
    pub snn_threshold_milli: i64,
    /// SNN 每 tick 泄漏（千分位，默认 120）。
    pub snn_leak_milli: i64,
    /// SNN 静息膜电位（千分位，默认 0）。
    pub snn_rest_milli: i64,
    /// SNN 不应期 tick 数（默认 3）。
    pub snn_refractory_ticks: u64,
    /// 每个焦点节点的 fan-in 上限（默认 8）。
    pub fan_in_limit: usize,
    /// 一次焦点放电向 RateField 回灌的延迟兴奋量（千分位，默认 160）。
    pub spike_feedback_milli: i64,
    /// RateField 每 tick 泄漏率（千分位，默认 60）。
    pub rate_leak_milli: i64,
    /// RateField 慢自兴奋增益（千分位，默认 90）。
    pub rate_self_excitation_milli: i64,
    /// RateField 慢自兴奋启动下限（千分位，默认 300）。
    pub rate_self_excitation_floor_milli: i64,
    /// 延迟自连/回灌的延迟 tick 数（默认 2）。
    pub rate_delay_ticks: u64,
    /// 外部刺激经由焦点进入 SNN 的注入量（千分位，默认 420）。
    pub stimulus_gain_milli: i64,
    /// 冷却 tick（默认 0，按规则/系统各自冷却为主）。
    pub cooldown_ticks: u64,
    /// 模拟纪元起点（UTC 秒；默认 2026-01-01T00:00:00Z）。
    pub base_epoch_secs: u64,
    /// NPC 自治日常事件最小间隔（世界分钟，默认 60）。
    pub npc_event_interval_minutes: u64,
    /// 离线补算单次最多推进 tick 数（默认 10_000，防止误调用）。
    pub max_catch_up_ticks: u64,
    /// 核心角色分层小核心配置（四档 1/64/128/256，默认值见 `CoreNeuronConfig`）。
    pub core: crate::core::CoreNeuronConfig,
    /// 焦点集合内同时步进的小核心神经元预算（默认 4096 = 16 个 Large 256）。
    /// 这是焦点调度预算，不是低端降级开关；超出时按档位从高到低、同档 node_id 升序取舍。
    pub max_active_core_neurons: usize,
    /// M3.1-NEURON / M7-PERF-05：每 tick 活跃 NPC 自治上限（默认 64；其余 NPC 留作背景 LOD，不参与本轮日程推进）。
    pub max_active_npcs: usize,
    /// M3.2-S3：体感核参数（与 `PerfParams.body` 同默认值；运行时由调用方显式覆盖）。
    pub body: crate::body_reflex::BodyParams,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            tick_minutes: 1,
            background_stride_ticks: 1,
            focus_radius_cm: 300_000,
            focus_limit: 8,
            focus_event_window_ticks: 30,
            contact_window_ticks: 120,
            snn_threshold_milli: 1_000,
            snn_leak_milli: 120,
            snn_rest_milli: 0,
            snn_refractory_ticks: 3,
            fan_in_limit: 8,
            spike_feedback_milli: 160,
            rate_leak_milli: 60,
            rate_self_excitation_milli: 90,
            rate_self_excitation_floor_milli: 300,
            rate_delay_ticks: 2,
            stimulus_gain_milli: 420,
            cooldown_ticks: 0,
            base_epoch_secs: 1_767_225_600,
            npc_event_interval_minutes: 60,
            max_catch_up_ticks: 10_000,
            core: crate::core::CoreNeuronConfig::default(),
            max_active_core_neurons: 4_096,
            max_active_npcs: 64,
            body: crate::body_reflex::BodyParams::default(),
        }
    }
}

impl SimConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.tick_minutes == 0 {
            return Err("tick_minutes 必须 >= 1".to_string());
        }
        if self.background_stride_ticks == 0 {
            return Err("background_stride_ticks 必须 >= 1".to_string());
        }
        if self.focus_limit == 0 {
            return Err("focus_limit 必须 >= 1".to_string());
        }
        if self.focus_radius_cm <= 0 {
            return Err("focus_radius_cm 必须 > 0".to_string());
        }
        if self.snn_threshold_milli <= self.snn_rest_milli {
            return Err("snn_threshold_milli 必须大于 snn_rest_milli".to_string());
        }
        if self.snn_leak_milli < 0 || self.rate_leak_milli < 0 || self.rate_leak_milli > 1_000 {
            return Err("泄漏率必须在 0..=1000".to_string());
        }
        if self.fan_in_limit == 0 {
            return Err("fan_in_limit 必须 >= 1".to_string());
        }
        if self.max_active_core_neurons == 0 {
            return Err("max_active_core_neurons 必须 >= 1".to_string());
        }
        if self.max_active_npcs == 0 {
            return Err("max_active_npcs 必须 >= 1".to_string());
        }
        self.core.validate()?;
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "tick_minutes".to_string(),
            Json::from_u64(self.tick_minutes),
        );
        obj.insert(
            "background_stride_ticks".to_string(),
            Json::from_u64(self.background_stride_ticks),
        );
        obj.insert(
            "focus_radius_cm".to_string(),
            Json::from(self.focus_radius_cm),
        );
        obj.insert(
            "focus_limit".to_string(),
            Json::from_u64(self.focus_limit as u64),
        );
        obj.insert(
            "focus_event_window_ticks".to_string(),
            Json::from_u64(self.focus_event_window_ticks),
        );
        obj.insert(
            "contact_window_ticks".to_string(),
            Json::from_u64(self.contact_window_ticks),
        );
        obj.insert(
            "snn_threshold_milli".to_string(),
            Json::from(self.snn_threshold_milli),
        );
        obj.insert(
            "snn_leak_milli".to_string(),
            Json::from(self.snn_leak_milli),
        );
        obj.insert(
            "snn_rest_milli".to_string(),
            Json::from(self.snn_rest_milli),
        );
        obj.insert(
            "snn_refractory_ticks".to_string(),
            Json::from_u64(self.snn_refractory_ticks),
        );
        obj.insert(
            "fan_in_limit".to_string(),
            Json::from_u64(self.fan_in_limit as u64),
        );
        obj.insert(
            "spike_feedback_milli".to_string(),
            Json::from(self.spike_feedback_milli),
        );
        obj.insert(
            "rate_leak_milli".to_string(),
            Json::from(self.rate_leak_milli),
        );
        obj.insert(
            "rate_self_excitation_milli".to_string(),
            Json::from(self.rate_self_excitation_milli),
        );
        obj.insert(
            "rate_self_excitation_floor_milli".to_string(),
            Json::from(self.rate_self_excitation_floor_milli),
        );
        obj.insert(
            "rate_delay_ticks".to_string(),
            Json::from_u64(self.rate_delay_ticks),
        );
        obj.insert(
            "stimulus_gain_milli".to_string(),
            Json::from(self.stimulus_gain_milli),
        );
        obj.insert(
            "cooldown_ticks".to_string(),
            Json::from_u64(self.cooldown_ticks),
        );
        obj.insert(
            "base_epoch_secs".to_string(),
            Json::from_u64(self.base_epoch_secs),
        );
        obj.insert(
            "npc_event_interval_minutes".to_string(),
            Json::from_u64(self.npc_event_interval_minutes),
        );
        obj.insert(
            "max_catch_up_ticks".to_string(),
            Json::from_u64(self.max_catch_up_ticks),
        );
        obj.insert(
            "max_active_core_neurons".to_string(),
            Json::from_u64(self.max_active_core_neurons as u64),
        );
        obj.insert(
            "max_active_npcs".to_string(),
            Json::from_u64(self.max_active_npcs as u64),
        );
        obj.insert("core".to_string(), self.core.to_json());
        obj.insert("body".to_string(), self.body.to_json());
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Self {
        let mut cfg = Self::default();
        let Some(obj) = value.as_object() else {
            return cfg;
        };
        let u = |k: &str, d: u64| obj.get(k).and_then(Json::as_u64).unwrap_or(d);
        let i = |k: &str, d: i64| obj.get(k).and_then(Json::as_i64).unwrap_or(d);
        cfg.tick_minutes = u("tick_minutes", cfg.tick_minutes);
        cfg.background_stride_ticks = u("background_stride_ticks", cfg.background_stride_ticks);
        cfg.focus_radius_cm = i("focus_radius_cm", cfg.focus_radius_cm);
        cfg.focus_limit = u("focus_limit", cfg.focus_limit as u64) as usize;
        cfg.focus_event_window_ticks = u("focus_event_window_ticks", cfg.focus_event_window_ticks);
        cfg.contact_window_ticks = u("contact_window_ticks", cfg.contact_window_ticks);
        cfg.snn_threshold_milli = i("snn_threshold_milli", cfg.snn_threshold_milli);
        cfg.snn_leak_milli = i("snn_leak_milli", cfg.snn_leak_milli);
        cfg.snn_rest_milli = i("snn_rest_milli", cfg.snn_rest_milli);
        cfg.snn_refractory_ticks = u("snn_refractory_ticks", cfg.snn_refractory_ticks);
        cfg.fan_in_limit = u("fan_in_limit", cfg.fan_in_limit as u64) as usize;
        cfg.spike_feedback_milli = i("spike_feedback_milli", cfg.spike_feedback_milli);
        cfg.rate_leak_milli = i("rate_leak_milli", cfg.rate_leak_milli);
        cfg.rate_self_excitation_milli =
            i("rate_self_excitation_milli", cfg.rate_self_excitation_milli);
        cfg.rate_self_excitation_floor_milli = i(
            "rate_self_excitation_floor_milli",
            cfg.rate_self_excitation_floor_milli,
        );
        cfg.rate_delay_ticks = u("rate_delay_ticks", cfg.rate_delay_ticks);
        cfg.stimulus_gain_milli = i("stimulus_gain_milli", cfg.stimulus_gain_milli);
        cfg.cooldown_ticks = u("cooldown_ticks", cfg.cooldown_ticks);
        cfg.base_epoch_secs = u("base_epoch_secs", cfg.base_epoch_secs);
        cfg.npc_event_interval_minutes =
            u("npc_event_interval_minutes", cfg.npc_event_interval_minutes);
        cfg.max_catch_up_ticks = u("max_catch_up_ticks", cfg.max_catch_up_ticks);
        cfg.max_active_core_neurons = u(
            "max_active_core_neurons",
            cfg.max_active_core_neurons as u64,
        ) as usize;
        cfg.max_active_npcs = u("max_active_npcs", cfg.max_active_npcs as u64) as usize;
        if let Some(core) = obj.get("core") {
            cfg.core = crate::core::CoreNeuronConfig::from_json(core);
        }
        if let Some(body) = obj.get("body") {
            cfg.body = crate::body_reflex::BodyParams::from_json(body);
        }
        cfg
    }
}

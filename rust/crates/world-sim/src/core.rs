// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 核心角色小核心（256 神经元，可配 64/128/256）：8 个情绪/认知维 × (size/8) 个神经元。
//!
//! 口径：
//! - 普通 NPC 仍是 1 个 `NeuronNode`；只有显式声明 `core` 的角色才启用小核心，未声明按普通 NPC；
//! - 全定点整数、稀疏 fan-in 连接、确定性种子生成、最小局部可塑性（STDP 近似）；
//! - 只在焦点集合内更新；不在焦点时按平均场/背景衰减，不逐 256 节点全跑，重入焦点时有界补算；
//! - 输出 5 个标量 `CoreReadout`（恐惧/信任/敌意/亲近/警觉），只作为规则/NPC 自治/关系/系统结算的输入偏置
//!   与玩家可见粗粒度标签来源；不是世界事实，不由神经元直接改世界状态，不把膜电位/权重交给 LLM。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;
use world_rules::npc::{CoreReadout, NeuronTier};

/// 8 个情绪/认知维名称（固定顺序，不随配置改）。
pub const CORE_DIMENSIONS: [&str; 8] = [
    "fear",
    "trust",
    "hostility",
    "closeness",
    "alertness",
    "calm",
    "curiosity",
    "stress",
];

/// 小核心配置（全部有默认值、可序列化、可校验）。
#[derive(Debug, Clone, PartialEq)]
pub struct CoreNeuronConfig {
    /// 神经元总数：默认 256，允许 64 / 128 / 256。
    pub size: usize,
    /// 维度数：固定 8（8 维 × size/8 个神经元）。
    pub dimensions: usize,
    /// 每个神经元稀疏 fan-in 上限（默认 8）。
    pub fan_in: usize,
    /// 放电阈值（千分位，默认 1000）。
    pub threshold_milli: i64,
    /// 每 tick 泄漏率（千分位，默认 120）。
    pub leak_milli: i64,
    /// 静息膜电位（千分位，默认 0）。
    pub rest_milli: i64,
    /// 不应期 tick 数（默认 3）。
    pub refractory_ticks: u64,
    /// 概念/事件输入增益（千分位，默认 420）。
    pub input_gain_milli: i64,
    /// 突触权重下限（千分位，默认 -200）。
    pub weight_min_milli: i64,
    /// 突触权重上限（千分位，默认 600）。
    pub weight_max_milli: i64,
    /// 最小局部可塑性步长（千分位，默认 12；0 关闭可塑性）。
    pub plasticity_eta_milli: i64,
    /// STDP 时间窗（tick，默认 4）。
    pub stdp_window_ticks: u64,
    /// 小核心膜电位上限倍数（相对阈值，默认 3）。
    pub membrane_cap_factor: i64,
    /// 平均场背景衰减率（千分位/每 tick，默认 60）。
    pub background_decay_milli: i64,
    /// 重新进入焦点时允许的有界补算 tick 上限（默认 64）。
    pub max_offline_catch_up_ticks: u64,
    /// 一次小核心放电回灌 RateField 的显著性量（千分位，默认 80）。
    pub spike_feedback_milli: i64,
}

impl Default for CoreNeuronConfig {
    fn default() -> Self {
        Self {
            size: 256,
            dimensions: 8,
            fan_in: 8,
            threshold_milli: 1_000,
            leak_milli: 120,
            rest_milli: 0,
            refractory_ticks: 3,
            input_gain_milli: 420,
            weight_min_milli: -200,
            weight_max_milli: 600,
            plasticity_eta_milli: 12,
            stdp_window_ticks: 4,
            membrane_cap_factor: 3,
            background_decay_milli: 60,
            max_offline_catch_up_ticks: 64,
            spike_feedback_milli: 80,
        }
    }
}

impl CoreNeuronConfig {
    /// 按分层生成配置：Small=64 / Medium=128 / Large=256；Simple 不可建小核心（返回默认 256 配置由调用方校验）。
    pub fn for_tier(tier: NeuronTier) -> Self {
        let mut cfg = Self::default();
        if tier.is_core() {
            cfg.size = tier.size();
        }
        cfg
    }

    /// 以当前配置为模板、只改分层大小（保留阈值/权重/可塑性等作者可调参数）。
    pub fn with_tier(&self, tier: NeuronTier) -> Self {
        let mut cfg = self.clone();
        if tier.is_core() {
            cfg.size = tier.size();
        }
        cfg
    }

    pub fn tier(&self) -> Option<NeuronTier> {
        NeuronTier::from_size(self.size).filter(|t| t.is_core())
    }

    pub fn neurons_per_dimension(&self) -> usize {
        self.size.checked_div(self.dimensions).unwrap_or(0)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.size, 64 | 128 | 256) {
            return Err(format!("core.size 只允许 64/128/256，收到 {}", self.size));
        }
        if self.dimensions != 8 {
            return Err(format!(
                "core.dimensions 固定为 8（8 维布局），收到 {}",
                self.dimensions
            ));
        }
        if self.size % self.dimensions != 0 {
            return Err("core.size 必须能被 8 整除".to_string());
        }
        if self.fan_in == 0 || self.fan_in > self.size.saturating_sub(1) {
            return Err(format!(
                "core.fan_in 必须在 1..={} 之间",
                self.size.saturating_sub(1)
            ));
        }
        if self.threshold_milli <= self.rest_milli {
            return Err("core.threshold_milli 必须大于 core.rest_milli".to_string());
        }
        if !(0..=1_000).contains(&self.leak_milli) {
            return Err("core.leak_milli 必须在 0..=1000".to_string());
        }
        if self.weight_min_milli > self.weight_max_milli {
            return Err("core.weight_min_milli 不能大于 weight_max_milli".to_string());
        }
        if self.plasticity_eta_milli < 0 {
            return Err("core.plasticity_eta_milli 必须 >= 0".to_string());
        }
        if !(0..=1_000).contains(&self.background_decay_milli) {
            return Err("core.background_decay_milli 必须在 0..=1000".to_string());
        }
        if self.membrane_cap_factor < 1 {
            return Err("core.membrane_cap_factor 必须 >= 1".to_string());
        }
        if self.max_offline_catch_up_ticks == 0 {
            return Err("core.max_offline_catch_up_ticks 必须 >= 1".to_string());
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("size", Json::from_u64(self.size as u64)),
            ("dimensions", Json::from_u64(self.dimensions as u64)),
            ("fan_in", Json::from_u64(self.fan_in as u64)),
            ("threshold_milli", Json::from(self.threshold_milli)),
            ("leak_milli", Json::from(self.leak_milli)),
            ("rest_milli", Json::from(self.rest_milli)),
            ("refractory_ticks", Json::from_u64(self.refractory_ticks)),
            ("input_gain_milli", Json::from(self.input_gain_milli)),
            ("weight_min_milli", Json::from(self.weight_min_milli)),
            ("weight_max_milli", Json::from(self.weight_max_milli)),
            (
                "plasticity_eta_milli",
                Json::from(self.plasticity_eta_milli),
            ),
            ("stdp_window_ticks", Json::from_u64(self.stdp_window_ticks)),
            ("membrane_cap_factor", Json::from(self.membrane_cap_factor)),
            (
                "background_decay_milli",
                Json::from(self.background_decay_milli),
            ),
            (
                "max_offline_catch_up_ticks",
                Json::from_u64(self.max_offline_catch_up_ticks),
            ),
            (
                "spike_feedback_milli",
                Json::from(self.spike_feedback_milli),
            ),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        let mut cfg = Self::default();
        let Some(obj) = value.as_object() else {
            return cfg;
        };
        let u = |k: &str, d: u64| obj.get(k).and_then(Json::as_u64).unwrap_or(d);
        let i = |k: &str, d: i64| obj.get(k).and_then(Json::as_i64).unwrap_or(d);
        cfg.size = u("size", cfg.size as u64) as usize;
        cfg.dimensions = u("dimensions", cfg.dimensions as u64) as usize;
        cfg.fan_in = u("fan_in", cfg.fan_in as u64) as usize;
        cfg.threshold_milli = i("threshold_milli", cfg.threshold_milli);
        cfg.leak_milli = i("leak_milli", cfg.leak_milli);
        cfg.rest_milli = i("rest_milli", cfg.rest_milli);
        cfg.refractory_ticks = u("refractory_ticks", cfg.refractory_ticks);
        cfg.input_gain_milli = i("input_gain_milli", cfg.input_gain_milli);
        cfg.weight_min_milli = i("weight_min_milli", cfg.weight_min_milli);
        cfg.weight_max_milli = i("weight_max_milli", cfg.weight_max_milli);
        cfg.plasticity_eta_milli = i("plasticity_eta_milli", cfg.plasticity_eta_milli);
        cfg.stdp_window_ticks = u("stdp_window_ticks", cfg.stdp_window_ticks);
        cfg.membrane_cap_factor = i("membrane_cap_factor", cfg.membrane_cap_factor);
        cfg.background_decay_milli = i("background_decay_milli", cfg.background_decay_milli);
        cfg.max_offline_catch_up_ticks =
            u("max_offline_catch_up_ticks", cfg.max_offline_catch_up_ticks);
        cfg.spike_feedback_milli = i("spike_feedback_milli", cfg.spike_feedback_milli);
        cfg
    }
}

/// 单步小核心输出。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CoreStepResult {
    pub spikes: u64,
    pub readout: CoreReadout,
}

/// 一个核心角色的小核心运行态（可序列化，随 `sim_state` 持久化）。
#[derive(Debug, Clone, PartialEq)]
pub struct CoreNeuron {
    /// 稳定节点 id（与普通代理神经元一致：`npc:<entity_id>`）。
    pub node_id: String,
    /// 对应实体 id。
    pub entity_id: String,
    /// 神经元总数（Small=64 / Medium=128 / Large=256）。
    pub size: usize,
    /// 分层（Small / Medium / Large，与 size 对应）。
    pub tier: NeuronTier,
    /// 维度数（8）。
    pub dimensions: usize,
    pub membrane_milli: Vec<i64>,
    pub refractory_until_tick: Vec<u64>,
    pub last_fired_tick: Vec<Option<u64>>,
    pub fire_counts: Vec<u64>,
    /// 放电痕迹（千分位，每 tick 衰减；用于突触前输入与读出）。
    pub spike_trace_milli: Vec<i64>,
    /// 稀疏突触：`synapses[post] = Vec<(pre, weight_milli)>`，长度 ≤ fan_in。
    pub synapses: Vec<Vec<(usize, i64)>>,
    pub last_updated_tick: u64,
    pub total_spikes: u64,
    /// 不在焦点期间累计的有界补算 tick。
    pub pending_catch_up_ticks: u64,
    pub readout: CoreReadout,
}

impl CoreNeuron {
    /// 确定性构造：同 `(world_id, node_id, entity_id, seed_context, cfg)` 得到逐位相同的权重与初态。
    pub fn new(
        world_id: &str,
        node_id: &str,
        entity_id: &str,
        seed_context: &str,
        cfg: &CoreNeuronConfig,
    ) -> Self {
        let size = cfg.size;
        let tier = cfg.tier().unwrap_or(NeuronTier::Large);
        let size_s = size.to_string();
        let ctx = format!("{world_id}|{node_id}|{entity_id}|{size_s}");
        let mut rng = world_core::WorldRng::from_context(seed_context, "core-neuron-init", &ctx);
        let mut synapses = Vec::with_capacity(size);
        for post in 0..size {
            let mut pre_list: Vec<usize> = Vec::new();
            let mut attempts = 0usize;
            while pre_list.len() < cfg.fan_in && attempts < cfg.fan_in * 16 + 64 {
                attempts += 1;
                let pre = (rng.next_u64() as usize) % size;
                if pre == post || pre_list.contains(&pre) {
                    continue;
                }
                pre_list.push(pre);
            }
            pre_list.sort_unstable();
            let span = (cfg.weight_max_milli - cfg.weight_min_milli + 1).max(1) as u64;
            let row = pre_list
                .into_iter()
                .map(|pre| {
                    let weight = cfg.weight_min_milli + (rng.next_u64() % span) as i64;
                    (pre, weight)
                })
                .collect();
            synapses.push(row);
        }
        // 初始膜电位取确定性的静息偏置（-20..=40 千分位），避免全零对称。
        let membrane_milli = (0..size)
            .map(|_| cfg.rest_milli + (rng.next_u64() % 61) as i64 - 20)
            .collect();
        Self {
            node_id: node_id.to_string(),
            entity_id: entity_id.to_string(),
            size,
            tier,
            dimensions: cfg.dimensions,
            membrane_milli,
            refractory_until_tick: vec![0; size],
            last_fired_tick: vec![None; size],
            fire_counts: vec![0; size],
            spike_trace_milli: vec![0; size],
            synapses,
            last_updated_tick: 0,
            total_spikes: 0,
            pending_catch_up_ticks: 0,
            readout: CoreReadout::default(),
        }
    }

    /// 先处理重入焦点时的有界离线补算（无外部驱动，仅维持背景动力学），返回补算步数。
    pub fn catch_up_offline(&mut self, cfg: &CoreNeuronConfig, tick: u64) -> u64 {
        let steps = self
            .pending_catch_up_ticks
            .min(cfg.max_offline_catch_up_ticks);
        self.pending_catch_up_ticks = 0;
        if steps > 0 {
            for step_idx in 0..steps {
                let ambient = self.ambient_drive(cfg, tick.saturating_add(step_idx));
                self.step(cfg, tick, &ambient);
            }
        }
        steps
    }

    fn ambient_drive(&self, cfg: &CoreNeuronConfig, tick: u64) -> [i64; 8] {
        let ctx = format!("{}:{tick}", self.node_id);
        let mut rng = world_core::WorldRng::from_context(&ctx, "core-ambient", &self.entity_id);
        let gain = cfg.input_gain_milli.max(1);
        // 每个通道各抽一次随机数，不能合并为 fill（Rust 1.101 clippy manual_slice_fill 误报）。
        std::array::from_fn(|_| (rng.next_u64() % 240) as i64 * gain / 8_000)
    }

    /// 未在焦点时的平均场/背景更新：只衰减读出并累计有界补算 tick，不逐 256 节点全跑。
    pub fn apply_background(&mut self, cfg: &CoreNeuronConfig, tick: u64) {
        let decay = cfg.background_decay_milli.clamp(0, 1_000);
        let apply = |v: i64| v.saturating_mul(1_000 - decay) / 1_000;
        self.readout = CoreReadout {
            tick,
            fear_milli: apply(self.readout.fear_milli),
            trust_milli: apply(self.readout.trust_milli),
            hostility_milli: apply(self.readout.hostility_milli),
            closeness_milli: apply(self.readout.closeness_milli),
            alertness_milli: apply(self.readout.alertness_milli),
        }
        .clamped();
        self.pending_catch_up_ticks = self
            .pending_catch_up_ticks
            .saturating_add(1)
            .min(cfg.max_offline_catch_up_ticks);
        self.last_updated_tick = tick;
    }

    /// 稀疏 LIF 步进 + 最小局部可塑性（STDP 近似）；`drives` 为 8 维概念/事件输入（千分位）。
    pub fn step(&mut self, cfg: &CoreNeuronConfig, tick: u64, drives: &[i64; 8]) -> CoreStepResult {
        let size = self.size.min(self.membrane_milli.len());
        let npd = cfg.neurons_per_dimension().max(1);
        let leak_keep = 1_000 - cfg.leak_milli.clamp(0, 1_000);
        let cap = cfg
            .threshold_milli
            .saturating_mul(cfg.membrane_cap_factor.max(1));

        // 1) 痕迹衰减。
        for t in &mut self.spike_trace_milli {
            *t = t.saturating_mul(leak_keep) / 1_000;
        }

        // 2) 两阶段积分：先算全部新膜电位与放电标记（顺序无关）。
        let mut fired_now = vec![false; size];
        let mut spikes: u64 = 0;
        for (i, fired) in fired_now.iter_mut().enumerate() {
            if tick < self.refractory_until_tick[i] {
                self.membrane_milli[i] = cfg.rest_milli;
                continue;
            }
            let rest = cfg.rest_milli;
            if self.membrane_milli[i] > rest {
                self.membrane_milli[i] =
                    rest + (self.membrane_milli[i] - rest).saturating_mul(leak_keep) / 1_000;
            } else {
                self.membrane_milli[i] = rest;
            }
            let dim = (i / npd) % 8;
            let drive = drives[dim].saturating_mul(cfg.input_gain_milli.max(0)) / 1_000;
            let per_neuron = drive / npd as i64;
            let mut synaptic: i64 = 0;
            for &(pre, weight) in &self.synapses[i] {
                if pre < size {
                    synaptic = synaptic
                        .saturating_add(weight.saturating_mul(self.spike_trace_milli[pre]) / 1_000);
                }
            }
            let input = per_neuron.saturating_add(synaptic).max(0);
            let membrane = self.membrane_milli[i].saturating_add(input).min(cap);
            if membrane >= cfg.threshold_milli {
                self.membrane_milli[i] = rest;
                self.refractory_until_tick[i] = tick.saturating_add(cfg.refractory_ticks);
                self.last_fired_tick[i] = Some(tick);
                self.fire_counts[i] = self.fire_counts[i].saturating_add(1);
                self.spike_trace_milli[i] = 1_000;
                *fired = true;
                spikes = spikes.saturating_add(1);
            } else {
                self.membrane_milli[i] = membrane;
            }
        }

        // 3) 最小局部可塑性（STDP 近似）：同 tick 只更新与本次放电相关的突触，权重截断。
        if cfg.plasticity_eta_milli > 0 && spikes > 0 {
            let eta = cfg.plasticity_eta_milli;
            let window = cfg.stdp_window_ticks;
            for post in 0..size {
                if fired_now[post] {
                    for (pre, weight) in &mut self.synapses[post] {
                        if *pre >= size || *pre == post {
                            continue;
                        }
                        let pre_recent = self.last_fired_tick[*pre]
                            .map(|t| tick >= t && tick - t <= window)
                            .unwrap_or(false)
                            || fired_now[*pre];
                        if pre_recent {
                            *weight = weight
                                .saturating_add(eta)
                                .clamp(cfg.weight_min_milli, cfg.weight_max_milli);
                        } else {
                            *weight = weight
                                .saturating_sub(eta / 2)
                                .clamp(cfg.weight_min_milli, cfg.weight_max_milli);
                        }
                    }
                }
            }
            // 本次突触前放电但突触后未放电：轻微 LTD。
            for (pre, pre_fired) in fired_now.iter().copied().enumerate() {
                if !pre_fired {
                    continue;
                }
                for (post, post_fired) in fired_now.iter().copied().enumerate() {
                    if post_fired {
                        continue;
                    }
                    for (syn_pre, weight) in &mut self.synapses[post] {
                        if *syn_pre == pre {
                            *weight = weight
                                .saturating_sub(eta / 2)
                                .clamp(cfg.weight_min_milli, cfg.weight_max_milli);
                        }
                    }
                }
            }
        }

        self.total_spikes = self.total_spikes.saturating_add(spikes);
        self.last_updated_tick = tick;

        // 4) 读出：前 5 维（fear/trust/hostility/closeness/alertness）的膜电位+放电痕迹均值 → 0..=1000 千分位。
        let readout = self.compute_readout(cfg, tick);
        self.readout = readout.clone();
        CoreStepResult { spikes, readout }
    }

    fn compute_readout(&self, cfg: &CoreNeuronConfig, tick: u64) -> CoreReadout {
        let npd = cfg.neurons_per_dimension().max(1);
        let threshold = cfg.threshold_milli.max(1);
        let dim_value = |dim: usize| -> i64 {
            let start = dim * npd;
            let end = (start + npd)
                .min(self.membrane_milli.len())
                .min(self.spike_trace_milli.len());
            if start >= end {
                return 0;
            }
            let mut sum: i64 = 0;
            for i in start..end {
                let rest = cfg.rest_milli;
                let m = (self.membrane_milli[i] - rest).max(0);
                let m_part = m.clamp(0, threshold) * 500 / threshold;
                let t_part = self.spike_trace_milli[i].clamp(0, 1_000) / 2;
                sum = sum.saturating_add((m_part + t_part).clamp(0, 1_000));
            }
            (sum / (end - start) as i64).clamp(0, 1_000)
        };
        CoreReadout {
            tick,
            fear_milli: dim_value(0),
            trust_milli: dim_value(1),
            hostility_milli: dim_value(2),
            closeness_milli: dim_value(3),
            alertness_milli: dim_value(4),
        }
        .clamped()
    }

    pub fn to_json(&self) -> Json {
        let synapses = Json::Array(
            self.synapses
                .iter()
                .map(|row| {
                    Json::Array(
                        row.iter()
                            .map(|(pre, w)| {
                                Json::Array(vec![Json::from_u64(*pre as u64), Json::from(*w)])
                            })
                            .collect(),
                    )
                })
                .collect(),
        );
        Json::object(vec![
            ("node_id", Json::from(self.node_id.clone())),
            ("entity_id", Json::from(self.entity_id.clone())),
            ("size", Json::from_u64(self.size as u64)),
            ("tier", Json::from(self.tier.as_str())),
            ("dimensions", Json::from_u64(self.dimensions as u64)),
            (
                "membrane_milli",
                Json::Array(self.membrane_milli.iter().map(|v| Json::from(*v)).collect()),
            ),
            (
                "refractory_until_tick",
                Json::Array(
                    self.refractory_until_tick
                        .iter()
                        .map(|v| Json::from_u64(*v))
                        .collect(),
                ),
            ),
            (
                "last_fired_tick",
                Json::Array(
                    self.last_fired_tick
                        .iter()
                        .map(|v| v.map(Json::from_u64).unwrap_or(Json::Null))
                        .collect(),
                ),
            ),
            (
                "fire_counts",
                Json::Array(
                    self.fire_counts
                        .iter()
                        .map(|v| Json::from_u64(*v))
                        .collect(),
                ),
            ),
            (
                "spike_trace_milli",
                Json::Array(
                    self.spike_trace_milli
                        .iter()
                        .map(|v| Json::from(*v))
                        .collect(),
                ),
            ),
            ("synapses", synapses),
            ("last_updated_tick", Json::from_u64(self.last_updated_tick)),
            ("total_spikes", Json::from_u64(self.total_spikes)),
            (
                "pending_catch_up_ticks",
                Json::from_u64(self.pending_catch_up_ticks),
            ),
            ("readout", self.readout.to_json()),
        ])
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        let node_id = obj.get("node_id").and_then(Json::as_str)?.to_string();
        let entity_id = obj.get("entity_id").and_then(Json::as_str)?.to_string();
        let size = obj.get("size").and_then(Json::as_u64)? as usize;
        let tier = obj
            .get("tier")
            .and_then(Json::as_str)
            .and_then(NeuronTier::parse)
            .or_else(|| NeuronTier::from_size(size))
            .filter(|t| t.is_core())
            .unwrap_or(NeuronTier::Large);
        let dimensions = obj.get("dimensions").and_then(Json::as_u64).unwrap_or(8) as usize;
        let i_vec = |key: &str| -> Option<Vec<i64>> {
            let Json::Array(items) = obj.get(key)? else {
                return None;
            };
            Some(items.iter().filter_map(Json::as_i64).collect())
        };
        let u_vec = |key: &str| -> Option<Vec<u64>> {
            let Json::Array(items) = obj.get(key)? else {
                return None;
            };
            Some(items.iter().filter_map(Json::as_u64).collect())
        };
        let membrane_milli = i_vec("membrane_milli")?;
        if membrane_milli.len() != size {
            return None;
        }
        let mut refractory_until_tick = u_vec("refractory_until_tick").unwrap_or_default();
        refractory_until_tick.resize(size, 0);
        let mut fire_counts = u_vec("fire_counts").unwrap_or_default();
        fire_counts.resize(size, 0);
        let mut spike_trace_milli = i_vec("spike_trace_milli").unwrap_or_default();
        spike_trace_milli.resize(size, 0);
        let mut last_fired_tick: Vec<Option<u64>> = obj
            .get("last_fired_tick")
            .and_then(Json::as_array)
            .map(|items| items.iter().map(Json::as_u64).collect())
            .unwrap_or_default();
        last_fired_tick.resize(size, None);
        let mut synapses: Vec<Vec<(usize, i64)>> = Vec::with_capacity(size);
        if let Some(Json::Array(rows)) = obj.get("synapses") {
            for row in rows {
                let mut parsed = Vec::new();
                if let Json::Array(items) = row {
                    for item in items {
                        if let Json::Array(pair) = item {
                            if pair.len() >= 2 {
                                if let (Some(pre), Some(w)) = (pair[0].as_u64(), pair[1].as_i64()) {
                                    if (pre as usize) < size {
                                        parsed.push((pre as usize, w));
                                    }
                                }
                            }
                        }
                    }
                }
                synapses.push(parsed);
            }
        }
        while synapses.len() < size {
            synapses.push(Vec::new());
        }
        synapses.truncate(size);
        let readout = obj
            .get("readout")
            .and_then(CoreReadout::from_json)
            .unwrap_or_default();
        Some(Self {
            node_id,
            entity_id,
            size,
            tier,
            dimensions,
            membrane_milli,
            refractory_until_tick,
            last_fired_tick,
            fire_counts,
            spike_trace_milli,
            synapses,
            last_updated_tick: obj
                .get("last_updated_tick")
                .and_then(Json::as_u64)
                .unwrap_or(0),
            total_spikes: obj.get("total_spikes").and_then(Json::as_u64).unwrap_or(0),
            pending_catch_up_ticks: obj
                .get("pending_catch_up_ticks")
                .and_then(Json::as_u64)
                .unwrap_or(0),
            readout,
        })
    }
}

/// 把世界事件/关系/地点/人物概念确定性编码为 8 维概念输入（千分位，非负）。
pub fn encode_core_drive(
    state: &world_core::WorldState,
    entity_id: &str,
    cfg: &CoreNeuronConfig,
) -> [i64; 8] {
    let entity = state.entities.get(entity_id);
    let location = entity
        .and_then(|e| e.get("dynamic_state"))
        .and_then(|d| d.get("location"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let player_location = state
        .variables
        .get("sim")
        .and_then(|s| s.get("player_location"))
        .and_then(Json::as_str)
        .map(str::to_string)
        .or_else(|| {
            state
                .entities
                .get("player")
                .and_then(|p| p.get("dynamic_state"))
                .and_then(|d| d.get("location"))
                .and_then(Json::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    let action = state
        .variables
        .get("sim")
        .and_then(|s| s.get("last_player_action"))
        .and_then(Json::as_str)
        .unwrap_or("");
    let mut drive = [0i64; 8];

    // 1) 事件/人物/地点概念哈希：确定性 8 维基础驱动（0..=1600）。
    let concept = format!(
        "{}|{}|{}|{}|{}|{}|{}",
        state.seed, state.world_id, state.tick, entity_id, location, player_location, action
    );
    let digest = world_core::sha256_hex(concept.as_bytes());
    let bytes = digest.as_bytes();
    for (dim, slot) in drive.iter_mut().enumerate() {
        let i = dim * 2;
        let v = ((bytes[i] as i64) << 8) | (bytes[i + 1] as i64);
        let scale = v % 1_601; // 0..=1600
        *slot = scale;
    }

    // 2) 玩家动作语义偏置（规则表，确定性；不写剧情）。
    let lower = action.to_ascii_lowercase();
    let contains_any = |keys: &[&str]| keys.iter().any(|k| lower.contains(k));
    if contains_any(&[
        "help", "heal", "give", "share", "gift", "calm", "安抚", "帮",
    ]) {
        drive[1] = drive[1].saturating_add(900); // trust
        drive[3] = drive[3].saturating_add(800); // closeness
        drive[5] = drive[5].saturating_add(600); // calm
    }
    if contains_any(&[
        "steal", "attack", "hurt", "threat", "kill", "偷", "攻击", "威胁",
    ]) {
        drive[0] = drive[0].saturating_add(1_200); // fear
        drive[2] = drive[2].saturating_add(1_100); // hostility
        drive[4] = drive[4].saturating_add(1_000); // alertness
        drive[7] = drive[7].saturating_add(900); // stress
    }

    // 3) 关系状态（玩家↔该角色）偏置：格位 0..=6 提升信任/亲近；X/4′ 提升警觉/恐惧。
    for rel in state.relationships.values() {
        let from = rel.get("from_id").and_then(Json::as_str).unwrap_or("");
        let to = rel.get("to_id").and_then(Json::as_str).unwrap_or("");
        let involves =
            (from == "player" && to == entity_id) || (from == entity_id && to == "player");
        if !involves {
            continue;
        }
        let stage = rel.get("stage").map(|s| match s {
            Json::String(text) => text.clone(),
            other => other.to_json_string(),
        });
        match stage.as_deref() {
            Some("X") => {
                drive[0] = drive[0].saturating_add(700);
                drive[4] = drive[4].saturating_add(700);
                drive[7] = drive[7].saturating_add(600);
            }
            Some("4p") => {
                drive[0] = drive[0].saturating_add(400);
                drive[3] = drive[3].saturating_add(300);
            }
            Some(n) => {
                if let Ok(v) = n.parse::<i64>() {
                    drive[1] = drive[1].saturating_add((v * 140).clamp(0, 900));
                    drive[3] = drive[3].saturating_add((v * 120).clamp(0, 800));
                }
            }
            None => {}
        }
    }

    // 4) 同地点警觉偏置。
    if !location.is_empty() && location == player_location {
        drive[3] = drive[3].saturating_add(300);
        drive[4] = drive[4].saturating_add(250);
    }

    for d in &mut drive {
        *d = (*d)
            .clamp(0, 2_000)
            .saturating_mul(cfg.input_gain_milli.max(1))
            / 1_000;
    }
    drive
}

/// 小核心注册表视图（按稳定 node_id 排序；序列化辅助）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CoreNeuronRegistry {
    pub cores: BTreeMap<String, CoreNeuron>,
}

impl CoreNeuronRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, node_id: &str) -> Option<&CoreNeuron> {
        self.cores.get(node_id)
    }

    pub fn get_mut(&mut self, node_id: &str) -> Option<&mut CoreNeuron> {
        self.cores.get_mut(node_id)
    }

    pub fn len(&self) -> usize {
        self.cores.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cores.is_empty()
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        for (id, core) in &self.cores {
            obj.insert(id.clone(), core.to_json());
        }
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Self {
        let mut registry = Self::default();
        if let Some(obj) = value.as_object() {
            for (id, val) in obj {
                if let Some(core) = CoreNeuron::from_json(val) {
                    registry.cores.insert(id.clone(), core);
                }
            }
        }
        registry
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 混合脉冲场：RateField（全量 NPC 连续热度背景）与 SpikeField（稀疏 LIF SNN 焦点）。
//!
//! 口径：
//! - RateField 对全部 NPC 每 tick 做泄漏 + 慢自兴奋 + 延迟自连/回灌；背景节点只跑这一层；
//! - SpikeField 只在焦点集合上做 LIF 更新，不做全量锁步；fan-in 有上限；
//! - 放电只表示激活/显著性/注意力，不改变任何世界事实（状态/物品/关系/任务）。
#![forbid(unsafe_code)]

use crate::config::SimConfig;
use crate::neuron::{NeuronNode, NeuronRegistry};
use std::collections::{BTreeMap, BTreeSet};

/// RateField 激活上限（千分位）。
pub const RATE_MAX_MILLI: i64 = 2_000;

/// 脉冲场统一接口：不同场实现不同粒度的步进。
pub trait PulseField {
    /// 场名（稳定标识）。
    fn name(&self) -> &'static str;
    /// 推进一 tick；返回本 tick 放电的稳定节点 id 列表（RateField 不放电，返回空）。
    fn step(
        &mut self,
        registry: &mut NeuronRegistry,
        focus: &BTreeSet<String>,
        stimuli: &BTreeMap<String, i64>,
        tick: u64,
        cfg: &SimConfig,
    ) -> Vec<String>;
}

/// 全量背景连续激活/热度场。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RateField {
    pub step_count: u64,
    pub last_step_tick: u64,
    /// 最近一次步进后全局平均热度（千分位，统计读数）。
    pub mean_activation_milli: i64,
}

impl RateField {
    pub fn new() -> Self {
        Self::default()
    }

    fn step_node(&self, node: &mut NeuronNode, stimulus_milli: i64, tick: u64, cfg: &SimConfig) {
        let leak = cfg.rate_leak_milli.clamp(0, 900);
        let mut rate = node.rate_activation_milli;
        // 1) 泄漏（定点整数，确定性）。
        rate = rate.saturating_mul(1_000 - leak) / 1_000;
        // 2) 慢自兴奋：高于下限时按比例自增，否则自然衰减到 0。
        if rate > cfg.rate_self_excitation_floor_milli {
            let above = rate - cfg.rate_self_excitation_floor_milli;
            rate = rate.saturating_add(
                above.saturating_mul(cfg.rate_self_excitation_milli.max(0)) / 1_000,
            );
        } else if rate > 0 && rate < 8 {
            rate = 0;
        }
        // 3) 延迟自连/回灌：到期队列按 (tick, amount) 稳定顺序取出。
        node.delayed_excitation.retain(|(due, _)| *due > tick);
        let due: i64 = node
            .delayed_excitation
            .iter()
            .filter(|(due, _)| *due <= tick)
            .map(|(_, amount)| *amount)
            .sum();
        if due > 0 {
            rate = rate.saturating_add(due);
        }
        // 4) 外部刺激（玩家互动/事件/焦点进入的显著性），按一半注入背景热度。
        if stimulus_milli > 0 {
            rate = rate.saturating_add(stimulus_milli / 2);
        }
        node.rate_activation_milli = rate.clamp(0, RATE_MAX_MILLI);
        // 慢自兴奋读数保留（供观察与序列化）。
        node.slow_excitation_milli =
            (node.rate_activation_milli - cfg.rate_self_excitation_floor_milli).max(0);
    }

    /// 向节点的延迟队列追加一条兴奋（由 SpikeField 放电回灌调用）。
    pub fn schedule_excitation(node: &mut NeuronNode, due_tick: u64, amount_milli: i64) {
        if amount_milli <= 0 {
            return;
        }
        node.delayed_excitation.push((due_tick, amount_milli));
        node.delayed_excitation
            .sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    }
}

impl PulseField for RateField {
    fn name(&self) -> &'static str {
        "rate"
    }

    fn step(
        &mut self,
        registry: &mut NeuronRegistry,
        _focus: &BTreeSet<String>,
        stimuli: &BTreeMap<String, i64>,
        tick: u64,
        cfg: &SimConfig,
    ) -> Vec<String> {
        let ids: Vec<String> = registry.nodes().keys().cloned().collect();
        let mut total: i64 = 0;
        for id in &ids {
            let stim = stimuli.get(id).copied().unwrap_or(0);
            if let Some(node) = registry.get_mut(id) {
                self.step_node(node, stim, tick, cfg);
                total = total.saturating_add(node.rate_activation_milli);
            }
        }
        self.step_count = self.step_count.saturating_add(1);
        self.last_step_tick = tick;
        self.mean_activation_milli = if ids.is_empty() {
            0
        } else {
            total / ids.len() as i64
        };
        Vec::new()
    }
}

/// 稀疏 LIF SNN 焦点场。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpikeField {
    pub step_count: u64,
    pub last_step_tick: u64,
    /// 最近一次放电节点（稳定排序）。
    pub last_fired: Vec<String>,
    pub total_fires: u64,
}

impl SpikeField {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PulseField for SpikeField {
    fn name(&self) -> &'static str {
        "spike"
    }

    fn step(
        &mut self,
        registry: &mut NeuronRegistry,
        focus: &BTreeSet<String>,
        stimuli: &BTreeMap<String, i64>,
        tick: u64,
        cfg: &SimConfig,
    ) -> Vec<String> {
        if focus.is_empty() {
            self.last_step_tick = tick;
            self.last_fired.clear();
            return Vec::new();
        }
        // 焦点按稳定 id 排序；fan-in 取前 fan_in_limit 个参与节点。
        let focus_ordered: Vec<String> = focus.iter().cloned().collect();
        let contributors: Vec<String> = focus_ordered
            .iter()
            .take(cfg.fan_in_limit.max(1))
            .cloned()
            .collect();
        // 预取贡献者当前热度（同 tick 不再互读膜电位，避免顺序依赖）。
        let base_input: i64 = contributors
            .iter()
            .filter_map(|id| registry.get(id))
            .map(|n| n.rate_activation_milli / 8)
            .sum::<i64>()
            .min(600);
        let mut fired: Vec<String> = Vec::new();
        for id in &focus_ordered {
            let stim = stimuli.get(id).copied().unwrap_or(0);
            let node = match registry.get_mut(id) {
                Some(n) => n,
                None => continue,
            };
            let rest = node.params.rest_milli;
            // 不应期：不积分、不泄漏，保持静息。
            if tick < node.refractory_until_tick {
                node.membrane_milli = rest;
                continue;
            }
            // 泄漏。
            let leak = node.params.leak_milli.clamp(0, 1_000);
            if node.membrane_milli > rest {
                node.membrane_milli =
                    rest + (node.membrane_milli - rest).saturating_mul(1_000 - leak) / 1_000;
            } else {
                node.membrane_milli = rest;
            }
            // 积分：背景热度贡献 + 外部刺激（经 gain 缩放），fan-in 上限已在 base_input 约束。
            let input = base_input.min(node.params.fan_in_limit.max(1) as i64 * 100)
                + stim.saturating_mul(cfg.stimulus_gain_milli) / 1_000;
            node.membrane_milli = node
                .membrane_milli
                .saturating_add(input)
                .min(node.params.threshold_milli.saturating_mul(3));
            // 达到阈值 → 放电，复位并进入不应期。
            if node.membrane_milli >= node.params.threshold_milli {
                node.membrane_milli = rest;
                node.refractory_until_tick = tick.saturating_add(node.params.refractory_ticks);
                node.last_fired_tick = Some(tick);
                node.fire_count = node.fire_count.saturating_add(1);
                fired.push(id.clone());
            }
        }
        // 放电回灌 RateField：调度延迟兴奋（不改变任何世界状态）。
        let due_tick = tick.saturating_add(cfg.rate_delay_ticks);
        for id in &fired {
            if let Some(node) = registry.get_mut(id) {
                RateField::schedule_excitation(node, due_tick, cfg.spike_feedback_milli);
            }
        }
        fired.sort();
        self.step_count = self.step_count.saturating_add(1);
        self.last_step_tick = tick;
        self.total_fires = self.total_fires.saturating_add(fired.len() as u64);
        self.last_fired = fired.clone();
        fired
    }
}

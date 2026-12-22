// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 神经元注册表：一个 NPC = 一个居民代理神经元；只保存节点/参数/膜电位/放电状态，不承担完整人格。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;
use world_rules::error::RuleError;

/// 单个神经元的可调参数（默认取 SimConfig 的 SNN 口径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeuronParams {
    pub threshold_milli: i64,
    pub leak_milli: i64,
    pub rest_milli: i64,
    pub refractory_ticks: u64,
    pub fan_in_limit: usize,
}

impl Default for NeuronParams {
    fn default() -> Self {
        Self {
            threshold_milli: 1_000,
            leak_milli: 120,
            rest_milli: 0,
            refractory_ticks: 3,
            fan_in_limit: 8,
        }
    }
}

impl NeuronParams {
    pub fn from_sim_config(cfg: &crate::SimConfig) -> Self {
        Self {
            threshold_milli: cfg.snn_threshold_milli,
            leak_milli: cfg.snn_leak_milli,
            rest_milli: cfg.snn_rest_milli,
            refractory_ticks: cfg.snn_refractory_ticks,
            fan_in_limit: cfg.fan_in_limit,
        }
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "threshold_milli".to_string(),
            Json::from(self.threshold_milli),
        );
        obj.insert("leak_milli".to_string(), Json::from(self.leak_milli));
        obj.insert("rest_milli".to_string(), Json::from(self.rest_milli));
        obj.insert(
            "refractory_ticks".to_string(),
            Json::from_u64(self.refractory_ticks),
        );
        obj.insert(
            "fan_in_limit".to_string(),
            Json::from_u64(self.fan_in_limit as u64),
        );
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Self {
        let mut p = Self::default();
        let Some(obj) = value.as_object() else {
            return p;
        };
        if let Some(v) = obj.get("threshold_milli").and_then(Json::as_i64) {
            p.threshold_milli = v;
        }
        if let Some(v) = obj.get("leak_milli").and_then(Json::as_i64) {
            p.leak_milli = v;
        }
        if let Some(v) = obj.get("rest_milli").and_then(Json::as_i64) {
            p.rest_milli = v;
        }
        if let Some(v) = obj.get("refractory_ticks").and_then(Json::as_u64) {
            p.refractory_ticks = v;
        }
        if let Some(v) = obj.get("fan_in_limit").and_then(Json::as_u64) {
            p.fan_in_limit = (v as usize).max(1);
        }
        p
    }
}

/// 一个 NPC 神经元的运行态。
#[derive(Debug, Clone, PartialEq)]
pub struct NeuronNode {
    /// 稳定节点 id：`npc:<card_id>:<entry_id>`。
    pub node_id: String,
    /// 对应 NPC 实体持久化 id。
    pub entity_id: String,
    pub name: String,
    pub location: Option<String>,
    pub params: NeuronParams,
    /// RateField 连续激活/热度（千分位，0..2000）。
    pub rate_activation_milli: i64,
    /// 慢自兴奋状态（千分位）。
    pub slow_excitation_milli: i64,
    /// 膜电位（千分位）。
    pub membrane_milli: i64,
    /// 不应期截止 tick（含）。
    pub refractory_until_tick: u64,
    /// 上次放电 tick。
    pub last_fired_tick: Option<u64>,
    /// 累计放电次数（只表示显著性/注意力，不是世界事实）。
    pub fire_count: u64,
    /// RateField 延迟兴奋队列（到期 tick → 注入量），确定性排序。
    pub delayed_excitation: Vec<(u64, i64)>,
}

impl NeuronNode {
    pub fn new(
        node_id: impl Into<String>,
        entity_id: impl Into<String>,
        name: impl Into<String>,
        location: Option<&str>,
        params: NeuronParams,
    ) -> Self {
        let rest = params.rest_milli;
        Self {
            node_id: node_id.into(),
            entity_id: entity_id.into(),
            name: name.into(),
            location: location.map(str::to_string),
            params,
            rate_activation_milli: 0,
            slow_excitation_milli: 0,
            membrane_milli: rest,
            refractory_until_tick: 0,
            last_fired_tick: None,
            fire_count: 0,
            delayed_excitation: Vec::new(),
        }
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("node_id".to_string(), Json::from(self.node_id.clone()));
        obj.insert("entity_id".to_string(), Json::from(self.entity_id.clone()));
        obj.insert("name".to_string(), Json::from(self.name.clone()));
        obj.insert(
            "location".to_string(),
            self.location.clone().map(Json::from).unwrap_or(Json::Null),
        );
        obj.insert("params".to_string(), self.params.to_json());
        obj.insert(
            "rate_activation_milli".to_string(),
            Json::from(self.rate_activation_milli),
        );
        obj.insert(
            "slow_excitation_milli".to_string(),
            Json::from(self.slow_excitation_milli),
        );
        obj.insert(
            "membrane_milli".to_string(),
            Json::from(self.membrane_milli),
        );
        obj.insert(
            "refractory_until_tick".to_string(),
            Json::from_u64(self.refractory_until_tick),
        );
        obj.insert(
            "last_fired_tick".to_string(),
            self.last_fired_tick
                .map(Json::from_u64)
                .unwrap_or(Json::Null),
        );
        obj.insert("fire_count".to_string(), Json::from_u64(self.fire_count));
        obj.insert(
            "delayed_excitation".to_string(),
            Json::Array(
                self.delayed_excitation
                    .iter()
                    .map(|(tick, amount)| {
                        Json::Array(vec![Json::from_u64(*tick), Json::from(*amount)])
                    })
                    .collect(),
            ),
        );
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        let node_id = obj.get("node_id").and_then(Json::as_str)?.to_string();
        let entity_id = obj.get("entity_id").and_then(Json::as_str)?.to_string();
        let name = obj
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or(&entity_id)
            .to_string();
        let location = obj
            .get("location")
            .and_then(Json::as_str)
            .map(str::to_string);
        let params = obj
            .get("params")
            .map(NeuronParams::from_json)
            .unwrap_or_default();
        let mut node = Self::new(node_id, entity_id, name, location.as_deref(), params);
        if let Some(v) = obj.get("rate_activation_milli").and_then(Json::as_i64) {
            node.rate_activation_milli = v;
        }
        if let Some(v) = obj.get("slow_excitation_milli").and_then(Json::as_i64) {
            node.slow_excitation_milli = v;
        }
        if let Some(v) = obj.get("membrane_milli").and_then(Json::as_i64) {
            node.membrane_milli = v;
        }
        if let Some(v) = obj.get("refractory_until_tick").and_then(Json::as_u64) {
            node.refractory_until_tick = v;
        }
        node.last_fired_tick = obj.get("last_fired_tick").and_then(Json::as_u64);
        if let Some(v) = obj.get("fire_count").and_then(Json::as_u64) {
            node.fire_count = v;
        }
        if let Some(Json::Array(items)) = obj.get("delayed_excitation") {
            node.delayed_excitation = items
                .iter()
                .filter_map(|item| {
                    let arr = match item {
                        Json::Array(a) if a.len() >= 2 => a,
                        _ => return None,
                    };
                    Some((arr[0].as_u64()?, arr[1].as_i64()?))
                })
                .collect();
        }
        Some(node)
    }
}

/// 居民代理神经元注册表：BTreeMap 保证稳定遍历顺序与确定性序列化。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NeuronRegistry {
    nodes: BTreeMap<String, NeuronNode>,
    by_entity: BTreeMap<String, String>,
    default_params: NeuronParams,
}

impl NeuronRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_params(params: NeuronParams) -> Self {
        Self {
            nodes: BTreeMap::new(),
            by_entity: BTreeMap::new(),
            default_params: params,
        }
    }

    /// 同步默认参数（新注册节点使用；已有节点参数保持）。
    pub fn set_default_params(&mut self, params: NeuronParams) {
        self.default_params = params;
    }

    /// 注册节点；返回 node_id。同 entity 已注册则更新名称/位置并保留运行态。
    pub fn register_node(&mut self, entity_id: &str, name: &str, location: Option<&str>) -> String {
        if let Some(node_id) = self.by_entity.get(entity_id).cloned() {
            if let Some(node) = self.nodes.get_mut(&node_id) {
                node.name = name.to_string();
                if let Some(loc) = location {
                    node.location = Some(loc.to_string());
                }
            }
            return node_id;
        }
        let node_id = format!("npc:{entity_id}");
        let node = NeuronNode::new(
            node_id.clone(),
            entity_id,
            name,
            location,
            self.default_params.clone(),
        );
        self.nodes.insert(node_id.clone(), node);
        self.by_entity
            .insert(entity_id.to_string(), node_id.clone());
        node_id
    }

    /// 按实体 id 注销；返回是否移除。
    pub fn unregister_by_entity(&mut self, entity_id: &str) -> bool {
        let Some(node_id) = self.by_entity.remove(entity_id) else {
            return false;
        };
        self.nodes.remove(&node_id).is_some()
    }

    pub fn get(&self, node_id: &str) -> Option<&NeuronNode> {
        self.nodes.get(node_id)
    }

    pub fn get_by_entity(&self, entity_id: &str) -> Option<&NeuronNode> {
        let node_id = self.by_entity.get(entity_id)?;
        self.nodes.get(node_id)
    }

    pub fn get_mut(&mut self, node_id: &str) -> Option<&mut NeuronNode> {
        self.nodes.get_mut(node_id)
    }

    pub fn nodes(&self) -> &BTreeMap<String, NeuronNode> {
        &self.nodes
    }

    pub fn nodes_mut(&mut self) -> &mut BTreeMap<String, NeuronNode> {
        &mut self.nodes
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// 按稳定 node_id 顺序取子集（焦点集合）。
    pub fn subset(&self, node_ids: &[String]) -> Vec<&NeuronNode> {
        let mut ordered: Vec<&String> = node_ids.iter().collect();
        ordered.sort();
        ordered.dedup();
        ordered
            .into_iter()
            .filter_map(|id| self.nodes.get(id))
            .collect()
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        let mut nodes = BTreeMap::new();
        for (id, node) in &self.nodes {
            nodes.insert(id.clone(), node.to_json());
        }
        obj.insert("nodes".to_string(), Json::Object(nodes));
        obj.insert("default_params".to_string(), self.default_params.to_json());
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Self {
        let mut registry = Self::default();
        let Some(obj) = value.as_object() else {
            return registry;
        };
        if let Some(params) = obj.get("default_params") {
            registry.default_params = NeuronParams::from_json(params);
        }
        if let Some(Json::Object(nodes)) = obj.get("nodes") {
            for node_val in nodes.values() {
                if let Some(node) = NeuronNode::from_json(node_val) {
                    registry
                        .by_entity
                        .insert(node.entity_id.clone(), node.node_id.clone());
                    registry.nodes.insert(node.node_id.clone(), node);
                }
            }
        }
        registry
    }
}

impl world_rules::npc::NeuronSink for NeuronRegistry {
    fn has_neuron(&self, entity_id: &str) -> bool {
        self.by_entity.contains_key(entity_id)
    }

    fn register_npc_neuron(
        &mut self,
        entity_id: &str,
        name: &str,
        location: Option<&str>,
    ) -> Result<(), RuleError> {
        self.register_node(entity_id, name, location);
        Ok(())
    }

    fn unregister_npc_neuron(&mut self, entity_id: &str) -> bool {
        self.unregister_by_entity(entity_id)
    }
}

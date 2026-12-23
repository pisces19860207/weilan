// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 可序列化模拟运行态：神经元、场、调度器、系统实体、去重键与 RNG 计数随存档持久化。
#![forbid(unsafe_code)]

use crate::config::SimConfig;
use crate::core::CoreNeuron;
use crate::field::{RateField, SpikeField};
use crate::neuron::NeuronRegistry;
use crate::ranker::RankedNode;
use crate::scheduler::FocusScheduler;
use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, WorldState};
use world_rules::npc::{CoreReadout, NeuronTier};
use world_rules::system::SystemEntity;

/// 实体神经元分层：作者显式声明（`neuron_tier` / `neuron_profile` / `tier` / `neurons` / `core`）优先；
/// 未声明时角色卡主角色（`role_type == "character"`）默认 `Large`（256），普通世界书 NPC 默认 `Simple`（1）。
/// 玩家实体（`player`）不占神经元，永不进入小核心。
pub fn entity_neuron_tier(entity_id: &str, entity: &Json) -> NeuronTier {
    if entity_id == "player" {
        return NeuronTier::Simple;
    }
    let extra = entity.get("extra");
    let containers: Vec<&Json> = [Some(entity), extra].into_iter().flatten().collect();
    for container in &containers {
        let binding = container.get("npc_binding");
        let read_str = |key: &str| -> Option<NeuronTier> {
            let from_binding = binding
                .and_then(|b| b.get(key))
                .and_then(Json::as_str)
                .and_then(NeuronTier::parse);
            let from_self = container
                .get(key)
                .and_then(Json::as_str)
                .and_then(NeuronTier::parse);
            from_binding.or(from_self)
        };
        for key in ["neuron_tier", "neuron_profile", "tier"] {
            if let Some(tier) = read_str(key) {
                return tier;
            }
        }
        for key in ["neuron_size", "size", "neurons", "neuron_count"] {
            let from_binding = binding.and_then(|b| b.get(key)).and_then(Json::as_u64);
            let from_self = container.get(key).and_then(Json::as_u64);
            if let Some(size) = from_binding.or(from_self) {
                if let Some(tier) = NeuronTier::from_size(size as usize) {
                    return tier;
                }
            }
        }
        let core_flag = binding
            .and_then(|b| b.get("core"))
            .or_else(|| container.get("core"))
            .and_then(Json::as_bool);
        if let Some(flag) = core_flag {
            return if flag {
                NeuronTier::Large
            } else {
                NeuronTier::Simple
            };
        }
    }
    let role = entity
        .get("role_type")
        .and_then(Json::as_str)
        .unwrap_or("npc");
    if role == "character" {
        NeuronTier::Large
    } else {
        NeuronTier::Simple
    }
}

/// 实体是否启用小核心（Small/Medium/Large）。
pub fn entity_is_core(entity_id: &str, entity: &Json) -> bool {
    entity_neuron_tier(entity_id, entity).is_core()
}

/// 模拟运行态（随 `save_<id>.db` 的 `sim_state` 行保存/恢复）。
#[derive(Debug, Clone, PartialEq)]
pub struct SimState {
    pub world_id: String,
    pub registry: NeuronRegistry,
    pub rate: RateField,
    pub spike: SpikeField,
    pub scheduler: FocusScheduler,
    pub system_entities: BTreeMap<String, SystemEntity>,
    pub known_dedupe: BTreeSet<String>,
    pub last_focus: Vec<String>,
    pub ranking: Vec<RankedNode>,
    /// 模拟 RNG 消耗计数（用于上下文种子派生与可重放）。
    pub rng_counter: u64,
    /// 已推演 tick 总数（含离线补算）。
    pub ticks_simulated: u64,
    /// 上次 NPC 自治事件分钟（用于事件间隔）。
    pub last_autonomy_minute: u64,
    /// 当前玩家所在地点（供焦点/自治/感知使用）。
    pub player_location: Option<String>,
    /// 事件序号（确定性 event_id 后缀）。
    pub event_seq: u64,
    /// 核心角色小核心（key = 稳定 node_id）；普通 NPC 不在其中，仍只用上面 `registry` 的单神经元。
    pub core_neurons: BTreeMap<String, CoreNeuron>,
    /// 核心角色最新标量读出（key = entity_id，供 world-rules 偏置消费与玩家可见粗粒度标签）。
    pub core_readouts: BTreeMap<String, CoreReadout>,
    /// M3.2-S3：按会话挂载的局部体感小核（设计稿 §11.67「同一 tick 最多一份」）。
    /// 只读输出、不写世界真值；随 `sim_state` 行一起存档（快照约 578 B）。
    pub body: crate::body_reflex::BodyReflex,
    /// 体感核最新一步读数（只给规则偏置、提示词切片与世界页用）。
    pub body_readout: crate::body_reflex::BodyReadout,
    /// M3.2-S5：上一回合/离线补算的只读 Δ（`world_rules::TurnDelta::to_json()`）；旧存档缺键为 None。
    pub last_delta: Option<Json>,
}

impl Default for SimState {
    fn default() -> Self {
        Self::new(String::new(), &SimConfig::default())
    }
}

impl SimState {
    pub fn new(world_id: impl Into<String>, cfg: &SimConfig) -> Self {
        Self {
            world_id: world_id.into(),
            registry: NeuronRegistry::with_params(crate::neuron::NeuronParams::from_sim_config(
                cfg,
            )),
            rate: RateField::new(),
            spike: SpikeField::new(),
            scheduler: FocusScheduler::new(),
            system_entities: BTreeMap::new(),
            known_dedupe: BTreeSet::new(),
            last_focus: Vec::new(),
            ranking: Vec::new(),
            rng_counter: 0,
            ticks_simulated: 0,
            last_autonomy_minute: 0,
            player_location: None,
            event_seq: 0,
            core_neurons: BTreeMap::new(),
            core_readouts: BTreeMap::new(),
            body: crate::body_reflex::BodyReflex::new(),
            body_readout: crate::body_reflex::BodyReadout::default(),
            last_delta: None,
        }
    }

    /// 同步核心角色小核心：清理已卸载/取消 core 标记的实体；为新的 core 实体确定性创建小核心。
    /// 普通 NPC 不创建小核心；旧的 sim_state 缺 core 字段时也能正常补齐。
    pub fn sync_core_neurons(&mut self, world: &WorldState, cfg: &SimConfig) {
        let mut desired: BTreeMap<String, (String, String, NeuronTier)> = BTreeMap::new();
        for (entity_id, entity) in &world.entities {
            let tier = entity_neuron_tier(entity_id, entity);
            if !tier.is_core() {
                continue;
            }
            let node_id = self
                .registry
                .get_by_entity(entity_id)
                .filter(|n| n.entity_id != "player")
                .map(|n| n.node_id.clone())
                .unwrap_or_else(|| format!("npc:{entity_id}"));
            desired.insert(node_id, (entity_id.to_string(), world.seed.clone(), tier));
        }
        // 清理：实体已删除、取消 core 标记或 node 不再需要的 core 状态与 readout。
        let stale_nodes: Vec<String> = self
            .core_neurons
            .keys()
            .filter(|id| !desired.contains_key(*id))
            .cloned()
            .collect();
        for id in stale_nodes {
            if let Some(core) = self.core_neurons.remove(&id) {
                self.core_readouts.remove(&core.entity_id);
            }
        }
        let valid_entities: BTreeSet<&String> = desired
            .values()
            .map(|(entity_id, _, _)| entity_id)
            .collect();
        let stale_readouts: Vec<String> = self
            .core_readouts
            .keys()
            .filter(|id| !valid_entities.contains(*id))
            .cloned()
            .collect();
        for id in stale_readouts {
            self.core_readouts.remove(&id);
        }
        // 创建缺失的核心小核心（确定性种子来自 world.seed + world_id + node_id/entity_id）。
        // 分层改变（如 64→256）时重建为对应神经元数量，旧运行态不残留。
        for (node_id, (entity_id, seed, tier)) in desired {
            let needs_recreate = self
                .core_neurons
                .get(&node_id)
                .is_some_and(|core| core.size != tier.size() || core.tier != tier);
            if needs_recreate {
                self.core_neurons.remove(&node_id);
            }
            if !self.core_neurons.contains_key(&node_id) {
                let tier_cfg = cfg.core.with_tier(tier);
                let core = CoreNeuron::new(&self.world_id, &node_id, &entity_id, &seed, &tier_cfg);
                self.core_readouts
                    .insert(entity_id.clone(), core.readout.clone());
                self.core_neurons.insert(node_id, core);
            }
        }
    }

    /// 按实体 id 清理核心小核心与 readout（卸载/删除核心角色时调用）。
    pub fn remove_core_by_entity(&mut self, entity_id: &str) -> bool {
        let key = self
            .core_neurons
            .iter()
            .find(|(_, core)| core.entity_id == entity_id)
            .map(|(k, _)| k.clone());
        let removed = key.and_then(|k| self.core_neurons.remove(&k)).is_some();
        let removed_readout = self.core_readouts.remove(entity_id).is_some();
        removed || removed_readout
    }

    /// 从世界卡/规则模块 JSON 注册一个系统实体（必须先通过结构校验）。
    pub fn register_system_entity(&mut self, entity: SystemEntity) {
        self.system_entities
            .insert(entity.system_id.clone(), entity);
    }

    pub fn next_event_id(&mut self, prefix: &str, context: &str) -> String {
        let seq = self.event_seq;
        self.event_seq = self.event_seq.saturating_add(1);
        let hash = world_core::sha256_hex(
            format!("{world}:{prefix}:{context}:{seq}", world = self.world_id).as_bytes(),
        );
        format!("{prefix}-{}", &hash[..16])
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("world_id".to_string(), Json::from(self.world_id.clone()));
        obj.insert("registry".to_string(), self.registry.to_json());
        {
            let mut rate = BTreeMap::new();
            rate.insert(
                "step_count".to_string(),
                Json::from_u64(self.rate.step_count),
            );
            rate.insert(
                "last_step_tick".to_string(),
                Json::from_u64(self.rate.last_step_tick),
            );
            rate.insert(
                "mean_activation_milli".to_string(),
                Json::from(self.rate.mean_activation_milli),
            );
            obj.insert("rate".to_string(), Json::Object(rate));
        }
        {
            let mut spike = BTreeMap::new();
            spike.insert(
                "step_count".to_string(),
                Json::from_u64(self.spike.step_count),
            );
            spike.insert(
                "last_step_tick".to_string(),
                Json::from_u64(self.spike.last_step_tick),
            );
            spike.insert(
                "last_fired".to_string(),
                Json::Array(
                    self.spike
                        .last_fired
                        .iter()
                        .cloned()
                        .map(Json::from)
                        .collect(),
                ),
            );
            spike.insert(
                "total_fires".to_string(),
                Json::from_u64(self.spike.total_fires),
            );
            obj.insert("spike".to_string(), Json::Object(spike));
        }
        obj.insert("scheduler".to_string(), self.scheduler.to_json());
        {
            let mut systems = BTreeMap::new();
            for (id, entity) in &self.system_entities {
                systems.insert(id.clone(), entity.to_json());
            }
            obj.insert("system_entities".to_string(), Json::Object(systems));
        }
        obj.insert(
            "known_dedupe".to_string(),
            Json::Array(self.known_dedupe.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "last_focus".to_string(),
            Json::Array(self.last_focus.iter().cloned().map(Json::from).collect()),
        );
        obj.insert(
            "ranking".to_string(),
            Json::Array(self.ranking.iter().map(RankedNode::to_json).collect()),
        );
        obj.insert("rng_counter".to_string(), Json::from_u64(self.rng_counter));
        obj.insert(
            "ticks_simulated".to_string(),
            Json::from_u64(self.ticks_simulated),
        );
        obj.insert(
            "last_autonomy_minute".to_string(),
            Json::from_u64(self.last_autonomy_minute),
        );
        obj.insert(
            "player_location".to_string(),
            self.player_location
                .clone()
                .map(Json::from)
                .unwrap_or(Json::Null),
        );
        obj.insert("event_seq".to_string(), Json::from_u64(self.event_seq));
        {
            let mut cores = BTreeMap::new();
            for (id, core) in &self.core_neurons {
                cores.insert(id.clone(), core.to_json());
            }
            obj.insert("core_neurons".to_string(), Json::Object(cores));
        }
        {
            let mut readouts = BTreeMap::new();
            for (id, readout) in &self.core_readouts {
                readouts.insert(id.clone(), readout.to_json());
            }
            obj.insert("core_readouts".to_string(), Json::Object(readouts));
        }
        // M3.2-S3：体感核快照与最新读数（只读派生量，不进 content_hash）。
        obj.insert("body".to_string(), self.body.to_json());
        obj.insert("body_readout".to_string(), self.body_readout.to_json());
        // M3.2-S5：上一回合 Δ（只读派生量，不进 content_hash；None 时不写键）。
        if let Some(delta) = &self.last_delta {
            obj.insert("last_delta".to_string(), delta.clone());
        }
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "SimState JSON 必须是对象".to_string())?;
        let mut state = Self {
            world_id: obj
                .get("world_id")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            ..Self::default()
        };
        if let Some(v) = obj.get("registry") {
            state.registry = NeuronRegistry::from_json(v);
        }
        if let Some(rate) = obj.get("rate").and_then(Json::as_object) {
            state.rate.step_count = rate.get("step_count").and_then(Json::as_u64).unwrap_or(0);
            state.rate.last_step_tick = rate
                .get("last_step_tick")
                .and_then(Json::as_u64)
                .unwrap_or(0);
            state.rate.mean_activation_milli = rate
                .get("mean_activation_milli")
                .and_then(Json::as_i64)
                .unwrap_or(0);
        }
        if let Some(spike) = obj.get("spike").and_then(Json::as_object) {
            state.spike.step_count = spike.get("step_count").and_then(Json::as_u64).unwrap_or(0);
            state.spike.last_step_tick = spike
                .get("last_step_tick")
                .and_then(Json::as_u64)
                .unwrap_or(0);
            state.spike.total_fires = spike.get("total_fires").and_then(Json::as_u64).unwrap_or(0);
            if let Some(Json::Array(items)) = spike.get("last_fired") {
                state.spike.last_fired = items
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::to_string)
                    .collect();
            }
        }
        if let Some(v) = obj.get("scheduler") {
            state.scheduler = FocusScheduler::from_json(v);
        }
        if let Some(Json::Object(systems)) = obj.get("system_entities") {
            for (id, val) in systems {
                let entity = SystemEntity::from_json(val)
                    .map_err(|err| format!("系统实体 {id} 非法：{err}"))?;
                state.system_entities.insert(id.clone(), entity);
            }
        }
        if let Some(Json::Array(items)) = obj.get("known_dedupe") {
            state.known_dedupe = items
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect();
        }
        if let Some(Json::Array(items)) = obj.get("last_focus") {
            state.last_focus = items
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect();
        }
        if let Some(Json::Array(items)) = obj.get("ranking") {
            state.ranking = items
                .iter()
                .filter_map(|item| {
                    let o = item.as_object()?;
                    Some(RankedNode {
                        node_id: o.get("node_id").and_then(Json::as_str)?.to_string(),
                        score_milli: o.get("score_milli").and_then(Json::as_i64)?,
                    })
                })
                .collect();
        }
        state.rng_counter = obj.get("rng_counter").and_then(Json::as_u64).unwrap_or(0);
        state.ticks_simulated = obj
            .get("ticks_simulated")
            .and_then(Json::as_u64)
            .unwrap_or(0);
        state.last_autonomy_minute = obj
            .get("last_autonomy_minute")
            .and_then(Json::as_u64)
            .unwrap_or(0);
        state.player_location = obj
            .get("player_location")
            .and_then(Json::as_str)
            .map(str::to_string);
        state.event_seq = obj.get("event_seq").and_then(Json::as_u64).unwrap_or(0);
        // 旧 sim_state 无 core 字段：默认空，不报错、不丢旧字段。
        if let Some(Json::Object(cores)) = obj.get("core_neurons") {
            for (id, val) in cores {
                if let Some(core) = CoreNeuron::from_json(val) {
                    state.core_neurons.insert(id.clone(), core);
                }
            }
        }
        if let Some(Json::Object(readouts)) = obj.get("core_readouts") {
            for (id, val) in readouts {
                if let Some(readout) = CoreReadout::from_json(val) {
                    state.core_readouts.insert(id.clone(), readout);
                }
            }
        }
        // M3.2-S3：体感核快照（旧 sim_state 无该字段 → 用默认新核，进度从 0 起）。
        if let Some(value) = obj.get("body") {
            state.body = crate::body_reflex::BodyReflex::from_json(value);
        }
        if let Some(value) = obj.get("body_readout") {
            state.body_readout = crate::body_reflex::BodyReadout::from_json(value);
        }
        // M3.2-S5：旧 sim_state 无 last_delta → None，不报错、不臆造。
        if let Some(value) = obj.get("last_delta") {
            if !matches!(value, Json::Null) {
                state.last_delta = Some(value.clone());
            }
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M3.2-S5：last_delta 随 sim_state 存档往返；旧存档缺键 → None（不报错、不臆造）。
    #[test]
    fn last_delta_roundtrip_and_old_save_defaults_none() {
        let sim = SimState::new("world:s5", &SimConfig::default());
        let json = sim.to_json();
        assert!(json.get("last_delta").is_none(), "无 Δ 时不写键");
        assert!(SimState::from_json(&json).unwrap().last_delta.is_none());

        let mut with_delta = sim.clone();
        with_delta.last_delta = Some(Json::object(vec![(
            "body",
            Json::Array(vec![Json::object(vec![
                ("channel", Json::from("heat")),
                ("before", Json::from(5i64)),
                ("after", Json::from(14i64)),
            ])]),
        )]));
        let restored = SimState::from_json(&with_delta.to_json()).unwrap();
        assert_eq!(restored.last_delta, with_delta.last_delta);
    }
}

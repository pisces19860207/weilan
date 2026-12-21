//! 微澜 可序列化模拟运行态：神经元、场、调度器、系统实体、去重键与 RNG 计数随存档持久化。
#![forbid(unsafe_code)]

use crate::config::SimConfig;
use crate::field::{RateField, SpikeField};
use crate::neuron::NeuronRegistry;
use crate::ranker::RankedNode;
use crate::scheduler::FocusScheduler;
use std::collections::{BTreeMap, BTreeSet};
use world_core::Json;
use world_rules::system::SystemEntity;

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
        }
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
        Ok(state)
    }
}

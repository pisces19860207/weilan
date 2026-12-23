// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M3 世界推演内核：RateField 全量背景 + 稀疏 LIF SNN 焦点 + SnnRanker + FocusScheduler。
//!
//! 口径：
//! - 混合世界模型运行时是唯一默认路径（RateField 全量背景 + 稀疏 LIF SNN 焦点），不提供低端关闭 SNN 的降级分支；
//! - 事件发生 ≠ 玩家知道；隐藏事件只写世界状态/事件日志，玩家视角见 `world_rules::perception`；
//! - 同一 seed/初始状态/输入序列可逐位复现；模拟状态可序列化并随存档持久化；
//! - 推演不调用 LLM、不做提示词拼装；玩家回合提交仍走 M4 `world_patch::commit_turn`。
#![forbid(unsafe_code)]

pub mod body_input;
pub mod body_reflex;
pub mod config;
pub mod core;
pub mod field;
pub mod higher;
pub mod neuron;
pub mod params;
pub mod ranker;
pub mod scheduler;
pub mod state;
pub mod world_loop;

pub use body_input::{assemble_body_input, player_physiology};
pub use body_reflex::{
    BODY_NEURONS, BodyFlags, BodyParams, BodyReadout, BodyReflex, CHANNELS as BODY_CHANNELS,
    ChannelSpec, GROUPS as BODY_GROUPS, PER_GROUP as BODY_PER_GROUP,
};
pub use config::SimConfig;
pub use core::{
    CORE_DIMENSIONS, CoreNeuron, CoreNeuronConfig, CoreNeuronRegistry, CoreStepResult,
    encode_core_drive,
};
pub use field::{PulseField, RateField, SpikeField};
pub use higher::{
    EmotionCell, EmotionField, LodPolicy, NeuronHint, NpcCandidate, RelationshipGraph,
    WorkingMemory, neuron_tick_hint, page_slice, select_active_npcs,
};
pub use neuron::{NeuronNode, NeuronParams, NeuronRegistry};
pub use params::{PERF_PARAMS_SCHEMA_VERSION, PerfParams};
pub use ranker::{RankCandidate, RankedNode, SnnRanker};
pub use scheduler::{FocusScheduler, ScheduleEntry};
pub use state::SimState;
pub use world_loop::{
    WorldLoopConfig, WorldLoopState, run_world_loop, step_world_day, summarize_loop,
};
pub use world_rules::npc::{CoreReadout, NeuronProfile, NeuronTier};

use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, WorldState};
use world_rules::error::RuleError;
use world_rules::npc::{
    NeuronSink, NpcAutonomyContext, NpcAutonomyOptions, advance_npc_autonomy_with_readouts,
};
use world_rules::physiology::{PhysiologyUpdateContext, update_physiology};
use world_rules::science::{Activity, Calendar};
use world_rules::system::{SettleContext, settle_all_systems_with_readouts};

/// 推演错误（稳定 code + 脱敏 Display）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimError {
    Validation(String),
    Rule(String),
    Store(String),
}

impl SimError {
    pub fn code(&self) -> &'static str {
        match self {
            SimError::Validation(_) => "SIM_VALIDATION",
            SimError::Rule(_) => "SIM_RULE",
            SimError::Store(_) => "SIM_STORE",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            SimError::Validation(m) | SimError::Rule(m) | SimError::Store(m) => m,
        }
    }
}

impl std::fmt::Display for SimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for SimError {}

impl From<RuleError> for SimError {
    fn from(err: RuleError) -> Self {
        SimError::Rule(format!("{}: {}", err.code(), err.message()))
    }
}

impl From<world_store::StoreError> for SimError {
    fn from(err: world_store::StoreError) -> Self {
        SimError::Store(format!("{}: {}", err.code(), err.kind()))
    }
}

/// 单 tick 输入（玩家动作/位置/焦点覆盖/刺激）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SimTickInput {
    /// 玩家本 tick 的动作 id（用于系统规则 Action 触发）；None 表示玩家不行动。
    pub player_action: Option<String>,
    /// 玩家所在地点；None 时沿用 SimState.player_location。
    pub player_location: Option<String>,
    /// 到达节点（系统规则 OnNode 触发）。
    pub node: Option<String>,
    /// 显式焦点覆盖（节点 id 或实体 id）。
    pub focus_override: Vec<String>,
    /// 外部显著性刺激：key 为 node_id 或 entity_id，value 为千分位刺激量。
    pub stimuli: BTreeMap<String, i64>,
    /// 是否运行 NPC 自治（默认 true）。
    pub run_npc_autonomy: bool,
    /// 是否运行系统实体结算（默认 true）。
    pub settle_systems: bool,
    /// 是否运行生理更新（默认 true）。
    pub update_physiology: bool,
}

impl SimTickInput {
    pub fn idle() -> Self {
        Self {
            run_npc_autonomy: true,
            settle_systems: true,
            update_physiology: true,
            ..Self::default()
        }
    }

    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.player_action = Some(action.into());
        self
    }

    pub fn with_location(mut self, location: impl Into<String>) -> Self {
        self.player_location = Some(location.into());
        self
    }
}

/// 单 tick 统计读数。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SimStats {
    pub events_produced: usize,
    pub system_events: usize,
    pub npc_actions: usize,
    pub fired_rules: usize,
    pub physiology_updates: usize,
    pub focus_count: usize,
    pub snn_fires: usize,
    pub rate_mean_milli: i64,
    pub due_scheduled_events: usize,
    pub rate_stepped: bool,
    /// 已注册的核心角色小核心数量（Small/Medium/Large）。
    pub core_count: usize,
    /// 本 tick 在焦点内更新小核心的数量。
    pub core_focused: usize,
    /// 本 tick 小核心总放电数（只表示激活/显著性，不是世界事实）。
    pub core_spikes: u64,
    /// 本 tick 不在焦点、只做平均场/背景衰减的小核心数量。
    pub core_background_updates: usize,
    /// 本 tick 重入焦点时的有界离线补算步数合计。
    pub core_catch_up_steps: u64,
}

impl SimStats {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            (
                "events_produced",
                Json::from_u64(self.events_produced as u64),
            ),
            ("system_events", Json::from_u64(self.system_events as u64)),
            ("npc_actions", Json::from_u64(self.npc_actions as u64)),
            ("fired_rules", Json::from_u64(self.fired_rules as u64)),
            (
                "physiology_updates",
                Json::from_u64(self.physiology_updates as u64),
            ),
            ("focus_count", Json::from_u64(self.focus_count as u64)),
            ("snn_fires", Json::from_u64(self.snn_fires as u64)),
            ("rate_mean_milli", Json::from(self.rate_mean_milli)),
            (
                "due_scheduled_events",
                Json::from_u64(self.due_scheduled_events as u64),
            ),
            ("rate_stepped", Json::from(self.rate_stepped)),
            ("core_count", Json::from_u64(self.core_count as u64)),
            ("core_focused", Json::from_u64(self.core_focused as u64)),
            ("core_spikes", Json::from_u64(self.core_spikes)),
            (
                "core_background_updates",
                Json::from_u64(self.core_background_updates as u64),
            ),
            (
                "core_catch_up_steps",
                Json::from_u64(self.core_catch_up_steps),
            ),
        ])
    }
}

/// 单 tick 推演产物：状态增量已在 `WorldState`/`SimState` 内，本结构给出可核验读数与事件切片。
#[derive(Debug, Clone, PartialEq)]
pub struct SimOutcome {
    pub world_id: String,
    pub tick: u64,
    pub clock_minutes: u64,
    pub rev: u64,
    pub time_text: String,
    pub state_hash: String,
    pub player_location: Option<String>,
    /// 本 tick 焦点节点（稳定顺序）。
    pub focus_nodes: Vec<String>,
    /// 本 tick 放电节点（只表示显著性）。
    pub spiked_nodes: Vec<String>,
    /// SnnRanker 输出（分数降序、同分 node_id 升序）。
    pub ranking: Vec<RankedNode>,
    /// 本 tick 新写入世界事件日志的事件（含隐藏事件）。
    pub new_events: Vec<Json>,
    /// 本 tick SystemEvent（合法 system-event.v1.json）。
    pub system_events: Vec<Json>,
    /// 核心角色 5 标量读出摘要（key = entity_id；只给规则偏置与粗粒度标签，不是世界事实）。
    pub core_readouts: BTreeMap<String, CoreReadout>,
    /// M3.2-S3：本 tick 体感核只读读数（不是世界事实；不进 `content_hash`）。
    pub body_readout: crate::body_reflex::BodyReadout,
    /// M3.2-S3：体感门控结果（规则层是否拦下本 tick 的动作触发与刺激量折减）。
    pub body_gate: world_rules::BodyGate,
    pub stats: SimStats,
}

impl SimOutcome {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("world_id", Json::from(self.world_id.clone())),
            ("tick", Json::from_u64(self.tick)),
            ("clock_minutes", Json::from_u64(self.clock_minutes)),
            ("rev", Json::from_u64(self.rev)),
            ("time_text", Json::from(self.time_text.clone())),
            ("state_hash", Json::from(self.state_hash.clone())),
            (
                "player_location",
                self.player_location
                    .clone()
                    .map(Json::from)
                    .unwrap_or(Json::Null),
            ),
            (
                "focus_nodes",
                Json::Array(self.focus_nodes.iter().cloned().map(Json::from).collect()),
            ),
            (
                "spiked_nodes",
                Json::Array(self.spiked_nodes.iter().cloned().map(Json::from).collect()),
            ),
            (
                "ranking",
                Json::Array(self.ranking.iter().map(RankedNode::to_json).collect()),
            ),
            ("new_events", Json::Array(self.new_events.clone())),
            ("system_events", Json::Array(self.system_events.clone())),
            (
                "core_readouts",
                Json::Object(
                    self.core_readouts
                        .iter()
                        .map(|(k, v)| (k.clone(), v.to_json()))
                        .collect(),
                ),
            ),
            ("stats", self.stats.to_json()),
            ("body_readout", self.body_readout.to_json()),
            ("body_gate", self.body_gate.to_json()),
        ])
    }
}

fn player_entity_location(world: &WorldState) -> Option<String> {
    let entity = world.entities.get("player")?;
    let dynamic = entity.get("dynamic_state")?;
    dynamic
        .get("location")
        .and_then(Json::as_str)
        .map(str::to_string)
        .or_else(|| {
            entity
                .get("identity")
                .and_then(|id| id.get("location"))
                .and_then(Json::as_str)
                .map(str::to_string)
        })
}

fn world_time_text(cfg: &SimConfig, clock_minutes: u64) -> String {
    let secs = cfg
        .base_epoch_secs
        .saturating_add(clock_minutes.saturating_mul(60));
    world_core::state::epoch_to_iso8601(secs)
}

fn write_world_clock(world: &mut WorldState, cfg: &SimConfig, tick: u64, clock_minutes: u64) {
    let mut world_obj = world
        .variables
        .get("world")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    let calendar = Calendar::default();
    world_obj.insert("time_minutes".to_string(), Json::from_u64(clock_minutes));
    world_obj.insert("tick".to_string(), Json::from_u64(tick));
    world_obj.insert(
        "time_text".to_string(),
        Json::from(world_time_text(cfg, clock_minutes)),
    );
    world_obj.insert(
        "minute_of_day".to_string(),
        Json::from_u64(calendar.minute_of_day(clock_minutes)),
    );
    world_obj.insert(
        "season_index".to_string(),
        Json::from_u64(calendar.season_index(clock_minutes)),
    );
    world
        .variables
        .insert("world".to_string(), Json::Object(world_obj));
}

fn sync_registry_from_entities(world: &WorldState, sim: &mut SimState, cfg: &SimConfig) {
    sim.registry
        .set_default_params(NeuronParams::from_sim_config(cfg));
    for (entity_id, entity) in &world.entities {
        let has_binding = entity
            .get("extra")
            .and_then(|e| e.get("npc_binding"))
            .is_some();
        let is_core = state::entity_neuron_tier(entity_id, entity).is_core();
        if !has_binding && !is_core && !sim.registry.has_neuron(entity_id) {
            continue;
        }
        if entity_id == "player" {
            continue;
        }
        let name = entity
            .get("identity")
            .and_then(|id| id.get("name"))
            .and_then(Json::as_str)
            .unwrap_or(entity_id);
        let location = entity
            .get("dynamic_state")
            .and_then(|d| d.get("location"))
            .and_then(Json::as_str)
            .map(str::to_string);
        let node_id = sim
            .registry
            .register_node(entity_id, name, location.as_deref());
        if let Some(node) = sim.registry.get_mut(&node_id) {
            if let Some(loc) = location {
                node.location = Some(loc);
            }
        }
    }
}

fn apply_system_supported_vars(world: &mut WorldState) {
    // 变量注册表由调用方（M4 VariableRegistry）负责类型校验；这里只保证世界时间变量存在。
    let _ = world;
}

/// 推演一个 tick：推进时钟与 tick、更新 RateField 全量背景、更新焦点 SNN 与 SnnRanker、
/// 调用 world-rules 的 NPC 自治/系统结算/生理判定，产出结构化 SimOutcome。
///
/// 失败时 `world`/`sim` 保持调用前状态（内部克隆工作副本，成功末尾统一写回）。
pub fn sim_tick(
    world: &mut WorldState,
    sim: &mut SimState,
    cfg: &SimConfig,
    input: &SimTickInput,
) -> Result<SimOutcome, SimError> {
    cfg.validate().map_err(SimError::Validation)?;
    let mut work_world = world.clone();
    let mut work_sim = sim.clone();
    if work_sim.world_id.is_empty() {
        work_sim.world_id = work_world.world_id.clone();
    }
    let events_before = work_world.events.len();
    let tick = work_world.tick.saturating_add(1);
    let clock_minutes = work_world.clock_minutes.saturating_add(cfg.tick_minutes);
    work_world.tick = tick;
    work_world.clock_minutes = clock_minutes;
    work_world.rev = work_world.rev.saturating_add(1);
    work_sim.rng_counter = work_sim.rng_counter.saturating_add(1);

    let player_location = input
        .player_location
        .clone()
        .or_else(|| work_sim.player_location.clone())
        .or_else(|| player_entity_location(&work_world));
    work_sim.player_location = player_location.clone();
    write_world_clock(&mut work_world, cfg, tick, clock_minutes);
    apply_system_supported_vars(&mut work_world);
    sync_registry_from_entities(&work_world, &mut work_sim, cfg);
    work_sim.sync_core_neurons(&work_world, cfg);
    // 概念输入编码读取本 tick 的玩家位置/动作（只写入 sim 摘要，不改变任何世界事实）。
    {
        let mut sim_vars = work_world
            .variables
            .get("sim")
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        sim_vars.insert(
            "player_location".to_string(),
            player_location.clone().map_or(Json::Null, Json::from),
        );
        sim_vars.insert(
            "last_player_action".to_string(),
            input.player_action.clone().map_or(Json::Null, Json::from),
        );
        work_world
            .variables
            .insert("sim".to_string(), Json::Object(sim_vars));
    }

    let mut stats = SimStats::default();

    // 1) 玩家动作的显著性刺激：同地点 NPC 获得额外刺激；系统规则通过 action 触发。
    let mut stimuli_by_node: BTreeMap<String, i64> = BTreeMap::new();
    for (key, amount) in &input.stimuli {
        let node_id = work_sim
            .registry
            .get_by_entity(key)
            .map(|n| n.node_id.clone())
            .unwrap_or_else(|| key.clone());
        *stimuli_by_node.entry(node_id).or_insert(0) += *amount;
    }
    if let Some(action) = &input.player_action {
        for (node_id, node) in work_sim.registry.nodes() {
            if let (Some(pl), Some(nl)) = (player_location.as_deref(), node.location.as_deref()) {
                if pl == nl {
                    *stimuli_by_node.entry(node_id.clone()).or_insert(0) += 2_500;
                }
            }
        }
        let payload = Json::object(vec![
            ("action", Json::from(action.clone())),
            (
                "location",
                player_location.clone().map_or(Json::Null, Json::from),
            ),
        ]);
        work_sim
            .scheduler
            .push_event(tick.saturating_add(1), "player_action", payload);
    }

    // 2) NPC 自治（玩家不行动也照常生活，写日志；隐藏事件不进玩家视角）。
    if input.run_npc_autonomy {
        let interval = cfg.npc_event_interval_minutes.max(1);
        let due = work_sim.last_autonomy_minute == 0
            || clock_minutes >= work_sim.last_autonomy_minute.saturating_add(interval);
        if due {
            let ctx = NpcAutonomyContext {
                seed: work_world.seed.clone(),
                world_id: work_world.world_id.clone(),
                tick,
                clock_minutes,
                player_location: player_location.clone(),
            };
            let options = NpcAutonomyOptions {
                event_interval_minutes: interval,
                max_active_npcs: cfg.max_active_npcs,
            };
            let npc_outcome = advance_npc_autonomy_with_readouts(
                &mut work_world,
                &ctx,
                &options,
                &work_sim.core_readouts,
            )?;
            stats.npc_actions = npc_outcome.actions.len();
            // advance_npc_autonomy 已把事件写入 state.events 并返回同一批事件；此处不再重复追加。
            work_sim.last_autonomy_minute = clock_minutes;
            // NPC 活动给节点带来背景显著性。
            for action in &npc_outcome.actions {
                if let Some(node) = work_sim.registry.get_by_entity(&action.entity_id) {
                    *stimuli_by_node.entry(node.node_id.clone()).or_insert(0) += 120;
                }
            }
        }
    }

    // 3) 生理更新（有生理档案才更新；不改静态档案）。
    // 体感核的输入取**本 tick 结算前**的生理快照：即时量会被 `step_physiology` 在同 tick 内衰减，
    // 读数要反映「本 tick 发生的刺激」而不是衰减后的残值。
    let physiology_before = crate::body_input::player_physiology(&work_world);
    if input.update_physiology {
        // 玩家刺激量按 10:1 折成生理唤起刺激（0–100 标量），只走世界模型自己的结算路径。
        let mut intimate_stimuli: BTreeMap<String, i32> = BTreeMap::new();
        if let Some(raw) = input.stimuli.get("player") {
            intimate_stimuli.insert(
                "player".to_string(),
                (raw / 10).clamp(0, 100).min(i64::from(i32::MAX)) as i32,
            );
        }
        let ctx = PhysiologyUpdateContext {
            dt_minutes: cfg.tick_minutes.min(u32::MAX as u64) as u32,
            activity: Activity::Light,
            ambient_temp_c_x10: 220,
            player_location: player_location.clone(),
            intimate_stimuli,
            ..PhysiologyUpdateContext::default()
        };
        let phys = update_physiology(&mut work_world, &ctx, None)?;
        stats.physiology_updates = phys.updated.len();
        // update_physiology 已把事件写入 state.events；此处不再重复追加。
    }

    // 3.5) 局部体感小核（M3.2-S3）：输入只来自世界模型已结算量（**结算前**的 physiology 快照 +
    //      本 tick 刺激量），读数只读：不写 WorldState、不进 world-patch、不进 content_hash、不参与焦点排序。
    {
        let player_stimulus = input.stimuli.get("player").copied().unwrap_or(0);
        let body_input = crate::body_input::assemble_from_physiology(
            physiology_before.as_ref(),
            work_sim.body.channels(),
            player_stimulus,
        );
        work_sim.body_readout = work_sim.body.step(&cfg.body, &body_input);
    }

    // 3.6) 体感门控（world-rules 只读偏置）：疼痛/约束/抑制与动作候选冲突时，规则层拦下本 tick 的动作触发。
    let body_gate = match (&input.player_action, work_sim.body_readout.to_json()) {
        (Some(action), readout) => world_rules::gate_action(&readout, action),
        (None, _) => world_rules::BodyGate::default(),
    };
    let action_for_settle = if body_gate.blocked {
        None
    } else {
        input.player_action.clone()
    };

    // 4) 系统实体结算（与状态变更同事务语义；dedupe_key 存档内唯一）。
    let mut system_events: Vec<Json> = Vec::new();
    if input.settle_systems && !work_sim.system_entities.is_empty() {
        let ctx = SettleContext {
            world_id: work_world.world_id.clone(),
            epoch: work_world.rev.max(1),
            tick,
            clock_minutes,
            base_epoch_secs: cfg.base_epoch_secs,
            action: action_for_settle,
            node: input.node.clone(),
        };
        let batch = settle_all_systems_with_readouts(
            &mut work_world,
            &work_sim.system_entities,
            &ctx,
            &mut work_sim.known_dedupe,
            &work_sim.core_readouts,
        )?;
        stats.fired_rules = batch.outcomes.iter().map(|o| o.fired_rule_ids.len()).sum();
        system_events = batch.system_events.clone();
        stats.system_events = system_events.len();
        for event in &batch.event_log {
            work_world.events.push(event.clone());
        }
        // 系统事件视为高显著性，刺激相关系统状态的焦点节点（若有对应实体神经元）。
        for event in &system_events {
            if let Some(system_id) = event.get("system_id").and_then(Json::as_str) {
                if let Some(node) = work_sim.registry.get_by_entity(system_id) {
                    *stimuli_by_node.entry(node.node_id.clone()).or_insert(0) += 300;
                }
            }
        }
    }

    // 5) RateField 全量背景步进（唯一背景层，对所有 NPC 每 stride tick 更新）。
    let background_due = tick % cfg.background_stride_ticks.max(1) == 0;
    if background_due {
        let empty_focus: BTreeSet<String> = BTreeSet::new();
        work_sim.rate.step(
            &mut work_sim.registry,
            &empty_focus,
            &stimuli_by_node,
            tick,
            cfg,
        );
        stats.rate_stepped = true;
    }
    stats.rate_mean_milli = work_sim.rate.mean_activation_milli;

    // 6) 焦点集合（玩家位置/在场 NPC/近期事件/热度）+ 稀疏 LIF SNN 细步进。
    let focus_vec = work_sim.scheduler.select_focus(
        &work_world,
        &work_sim.registry,
        player_location.as_deref(),
        &input.focus_override,
        cfg,
        tick,
    );
    let focus_set: BTreeSet<String> = focus_vec.iter().cloned().collect();
    let spiked_nodes = work_sim.spike.step(
        &mut work_sim.registry,
        &focus_set,
        &stimuli_by_node,
        tick,
        cfg,
    );
    stats.focus_count = focus_vec.len();
    stats.snn_fires = spiked_nodes.len();

    // 7) SnnRanker：焦点候选确定性排序（分数降序、同分 node_id 升序）。
    let spiked_set: BTreeSet<&str> = spiked_nodes.iter().map(String::as_str).collect();
    let mut candidates: Vec<RankCandidate> = Vec::new();
    for node_id in &focus_vec {
        if let Some(node) = work_sim.registry.get(node_id) {
            let mut score = node
                .rate_activation_milli
                .saturating_add(node.membrane_milli);
            if spiked_set.contains(node_id.as_str()) {
                score += 5_000;
            }
            candidates.push(RankCandidate {
                node_id: node_id.clone(),
                score_milli: score,
            });
        }
    }
    let ranking = SnnRanker::rank(&candidates, cfg.focus_limit.max(1));

    // 7.5) 核心角色小核心（1 / 64 / 128 / 256 分层）：只更新焦点内小核心；
    //      不在焦点时只做平均场/背景衰减（不逐 256 节点全跑）；重入焦点时有界补算。
    let core_keys: Vec<String> = work_sim.core_neurons.keys().cloned().collect();
    // 焦点预算：按档位从高到低、同档 node_id 升序确定性取用；未入选的按背景平均场更新。
    let mut budget_candidates: Vec<(NeuronTier, String)> = core_keys
        .iter()
        .filter(|id| focus_set.contains(*id))
        .filter_map(|id| {
            work_sim
                .core_neurons
                .get(id)
                .map(|core| (core.tier, id.clone()))
        })
        .collect();
    budget_candidates.sort_by(|a, b| b.0.size().cmp(&a.0.size()).then(a.1.cmp(&b.1)));
    let mut active_core_budget: usize = 0;
    let mut core_budget_focused: BTreeSet<String> = BTreeSet::new();
    for (tier, id) in budget_candidates {
        let need = tier.size();
        if active_core_budget.saturating_add(need) <= cfg.max_active_core_neurons {
            active_core_budget = active_core_budget.saturating_add(need);
            core_budget_focused.insert(id);
        }
    }
    let mut updated_readouts: Vec<(String, CoreReadout, bool)> = Vec::new();
    let mut spiked_core_stimuli: Vec<(String, i64)> = Vec::new();
    for node_id in core_keys {
        let Some(core) = work_sim.core_neurons.get_mut(&node_id) else {
            continue;
        };
        let entity_id = core.entity_id.clone();
        let core_tick_cfg = cfg.core.with_tier(core.tier);
        if core_budget_focused.contains(&node_id) {
            let catch_up = core.catch_up_offline(&core_tick_cfg, tick);
            stats.core_catch_up_steps = stats.core_catch_up_steps.saturating_add(catch_up);
            let mut drive = encode_core_drive(&work_world, &entity_id, &core_tick_cfg);
            if let Some(stim) = stimuli_by_node.get(&node_id) {
                let boost = (stim / 4).clamp(0, 2_000);
                for d in &mut drive {
                    *d = d.saturating_add(boost);
                }
            }
            let result = core.step(&core_tick_cfg, tick, &drive);
            stats.core_focused += 1;
            stats.core_spikes = stats.core_spikes.saturating_add(result.spikes);
            if result.spikes > 0 {
                let feedback = (result.spikes as i64)
                    .saturating_mul(cfg.core.spike_feedback_milli.max(0))
                    .clamp(0, 2_000);
                spiked_core_stimuli.push((node_id.clone(), feedback));
            }
            updated_readouts.push((entity_id, result.readout, true));
        } else {
            core.apply_background(&core_tick_cfg, tick);
            stats.core_background_updates += 1;
            updated_readouts.push((entity_id, core.readout.clone(), false));
        }
    }
    let mut core_emotion_tags: BTreeMap<String, Json> = BTreeMap::new();
    for (entity_id, readout, focused) in updated_readouts {
        if focused || !work_sim.core_readouts.contains_key(&entity_id) {
            work_sim
                .core_readouts
                .insert(entity_id.clone(), readout.clone());
        }
        core_emotion_tags.insert(
            entity_id,
            Json::Array(readout.labels().into_iter().map(Json::from).collect()),
        );
    }
    for (node_id, feedback) in spiked_core_stimuli {
        if let Some(node) = work_sim.registry.get_mut(&node_id) {
            RateField::schedule_excitation(
                node,
                tick.saturating_add(cfg.rate_delay_ticks),
                feedback,
            );
        }
    }
    stats.core_count = work_sim.core_neurons.len();

    // 8) 到期的离散调度事件。
    let due_scheduled = work_sim.scheduler.pop_due(tick);
    stats.due_scheduled_events = due_scheduled.len();

    // 9) 写回模拟状态与统计。
    work_sim.last_focus = focus_vec.clone();
    work_sim.ranking = ranking.clone();
    work_sim.ticks_simulated = work_sim.ticks_simulated.saturating_add(1);
    work_sim
        .registry
        .set_default_params(NeuronParams::from_sim_config(cfg));

    let mut sim_summary = work_world
        .variables
        .get("sim")
        .and_then(Json::as_object)
        .cloned()
        .unwrap_or_default();
    sim_summary.insert(
        "ticks_simulated".to_string(),
        Json::from_u64(work_sim.ticks_simulated),
    );
    sim_summary.insert(
        "last_focus".to_string(),
        Json::Array(focus_vec.iter().cloned().map(Json::from).collect()),
    );
    sim_summary.insert(
        "core_count".to_string(),
        Json::from_u64(stats.core_count as u64),
    );
    sim_summary.insert(
        "core_emotion_tags".to_string(),
        Json::Object(core_emotion_tags),
    );
    work_world
        .variables
        .insert("sim".to_string(), Json::Object(sim_summary));

    let new_events: Vec<Json> = work_world.events[events_before..].to_vec();
    stats.events_produced = new_events.len();
    let state_hash = work_world.content_hash();
    let time_text = world_time_text(cfg, clock_minutes);

    // 成功末尾统一写回，保证失败无半写。
    *world = work_world;
    *sim = work_sim;

    Ok(SimOutcome {
        world_id: world.world_id.clone(),
        tick,
        clock_minutes,
        rev: world.rev,
        time_text,
        state_hash,
        player_location,
        focus_nodes: focus_vec,
        spiked_nodes,
        ranking,
        new_events,
        system_events,
        core_readouts: sim.core_readouts.clone(),
        body_readout: sim.body_readout.clone(),
        body_gate,
        stats,
    })
}

/// 连续推进 `n` 个 tick（离线/自转，不依赖真实 wall clock，不调用 LLM）。
pub fn advance_ticks(
    world: &mut WorldState,
    sim: &mut SimState,
    cfg: &SimConfig,
    n: u64,
    input: &SimTickInput,
) -> Result<Vec<SimOutcome>, SimError> {
    let mut outcomes = Vec::new();
    for _ in 0..n {
        outcomes.push(sim_tick(world, sim, cfg, input)?);
    }
    Ok(outcomes)
}

/// 玩家离线补算：按经过的世界分钟数换算 tick 后离散推进（离线不生成 AI 回复）。
pub fn catch_up(
    world: &mut WorldState,
    sim: &mut SimState,
    cfg: &SimConfig,
    elapsed_world_minutes: u64,
    input: &SimTickInput,
) -> Result<Vec<SimOutcome>, SimError> {
    cfg.validate().map_err(SimError::Validation)?;
    let ticks = elapsed_world_minutes / cfg.tick_minutes.max(1);
    if ticks > cfg.max_catch_up_ticks {
        return Err(SimError::Validation(format!(
            "离线补算 {} tick 超过上限 {}",
            ticks, cfg.max_catch_up_ticks
        )));
    }
    advance_ticks(world, sim, cfg, ticks, input)
}

/// 模拟/结算独立事务提交：状态 + 事件日志 + SystemEvent + sim 运行态同一事务；失败全回滚。
///
/// 不冒充 M4 `commit_turn`，不写玩家聊天消息，不改 base_rev 冲突检测。
pub fn commit_sim_outcome(
    save: &mut world_store::SaveStore,
    world: &WorldState,
    sim: &SimState,
    outcome: &SimOutcome,
) -> Result<(), SimError> {
    let tx = save.begin()?;
    tx.save_state(world)
        .map_err(|err| SimError::Store(format!("save_state 冲突：{}", err.code())))?;
    let created_at = world_core::now_iso8601();
    for event in &outcome.new_events {
        let Some(event_id) = event.get("event_id").and_then(Json::as_str) else {
            return Err(SimError::Validation(
                "新事件缺少 event_id，无法写入事件日志".to_string(),
            ));
        };
        tx.append_event(event, &created_at).map_err(|err| {
            SimError::Store(format!("append_event({event_id}) 冲突：{}", err.code()))
        })?;
    }
    for sys_event in &outcome.system_events {
        let ev_created = sys_event
            .get("created_at")
            .and_then(Json::as_str)
            .unwrap_or(&created_at);
        tx.insert_system_event(sys_event, ev_created)
            .map_err(|err| SimError::Store(format!("insert_system_event 冲突：{}", err.code())))?;
    }
    tx.save_sim_state(
        &sim.world_id,
        sim.ticks_simulated,
        &sim.to_json().to_json_string(),
    )?;
    tx.commit()?;
    Ok(())
}

/// 从存档读取模拟运行态（未保存过返回 None）。
pub fn load_sim_state(save: &world_store::SaveStore) -> Result<Option<SimState>, SimError> {
    let Some(raw) = save.load_sim_state_json()? else {
        return Ok(None);
    };
    let parsed = world_core::json::parse_str(&raw)
        .map_err(|err| SimError::Validation(format!("sim_state JSON 损坏：{err}")))?;
    SimState::from_json(&parsed)
        .map(Some)
        .map_err(SimError::Validation)
}

/// 供 M0 workspace 冒烟测试引用的 crate 标识。
pub const CRATE_NAME: &str = "world-sim";

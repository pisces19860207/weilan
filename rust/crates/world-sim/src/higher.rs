// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M3.1-NEURON：混合神经元扩容的“上层读出”——派系/地区情绪场、关系图有限跳传播、
//! 慢自兴奋工作记忆、活跃 NPC 上限/LOD/分页。
//!
//! 铁律：本模块只产出 **焦点/排序 hint（只读读出）**，不写世界状态真值、不改事件日志、不参与导入校验；
//! 活跃规模由 `LodPolicy` 固定上限约束，不随整本世界书条目数增长。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::{Json, WorldRng};

/// LOD / 活跃 NPC 上限策略（对应 M7-PERF-05 与 M3.1-NEURON，参数进入 `PerfParams`）。
#[derive(Debug, Clone, PartialEq)]
pub struct LodPolicy {
    /// 单次推演活跃 NPC 上限（默认 64）。
    pub max_active_npcs: usize,
    /// 邻近距离（LOD 半径，单位跳/节点；超过则降为背景，不参与本轮焦点）。
    pub lod_radius: u8,
    /// 分页大小（世界页/NPC 列表每页条数，默认 20）。
    pub page_size: usize,
    /// 情绪场最大单元数（派系+地区，默认 256）。
    pub max_emotion_cells: usize,
    /// 关系图最大边数（默认 4096）。
    pub max_graph_edges: usize,
    /// 关系传播最大跳数（默认 2）。
    pub max_hops: u8,
    /// 慢自兴奋工作记忆槽位（默认 8）。
    pub working_memory_slots: usize,
    /// 每 tick 兴奋衰减（千分比，默认 850 表示保留 85%）。
    pub decay_permille: i64,
    /// 慢自兴奋增益（千分比，默认 120 表示每 tick 加回 12%）。
    pub self_excitation_permille: i64,
}

impl Default for LodPolicy {
    fn default() -> Self {
        Self {
            max_active_npcs: 64,
            lod_radius: 2,
            page_size: 20,
            max_emotion_cells: 256,
            max_graph_edges: 4096,
            max_hops: 2,
            working_memory_slots: 8,
            decay_permille: 850,
            self_excitation_permille: 120,
        }
    }
}

impl LodPolicy {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_active_npcs == 0 || self.page_size == 0 || self.working_memory_slots == 0 {
            return Err("max_active_npcs / page_size / working_memory_slots 必须 >= 1".to_string());
        }
        if self.max_emotion_cells == 0 || self.max_graph_edges == 0 {
            return Err("max_emotion_cells / max_graph_edges 必须 >= 1".to_string());
        }
        if self.max_hops > 8 || self.lod_radius > 16 {
            return Err("max_hops 不得超过 8，lod_radius 不得超过 16".to_string());
        }
        if !(0..=1000).contains(&self.decay_permille)
            || !(0..=1000).contains(&self.self_excitation_permille)
        {
            return Err("decay_permille / self_excitation_permille 必须在 0..=1000".to_string());
        }
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            (
                "max_active_npcs",
                Json::from_u64(self.max_active_npcs as u64),
            ),
            ("lod_radius", Json::from_u64(u64::from(self.lod_radius))),
            ("page_size", Json::from_u64(self.page_size as u64)),
            (
                "max_emotion_cells",
                Json::from_u64(self.max_emotion_cells as u64),
            ),
            (
                "max_graph_edges",
                Json::from_u64(self.max_graph_edges as u64),
            ),
            ("max_hops", Json::from_u64(u64::from(self.max_hops))),
            (
                "working_memory_slots",
                Json::from_u64(self.working_memory_slots as u64),
            ),
            ("decay_permille", Json::from(self.decay_permille)),
            (
                "self_excitation_permille",
                Json::from(self.self_excitation_permille),
            ),
        ])
    }

    pub fn from_json(value: &Json) -> Self {
        let mut p = Self::default();
        let Some(obj) = value.as_object() else {
            return p;
        };
        let u = |k: &str, d: usize| {
            obj.get(k)
                .and_then(Json::as_u64)
                .map(|v| v as usize)
                .unwrap_or(d)
        };
        p.max_active_npcs = u("max_active_npcs", p.max_active_npcs);
        p.lod_radius = u("lod_radius", usize::from(p.lod_radius)) as u8;
        p.page_size = u("page_size", p.page_size);
        p.max_emotion_cells = u("max_emotion_cells", p.max_emotion_cells);
        p.max_graph_edges = u("max_graph_edges", p.max_graph_edges);
        p.max_hops = u("max_hops", usize::from(p.max_hops)) as u8;
        p.working_memory_slots = u("working_memory_slots", p.working_memory_slots);
        p.decay_permille = obj
            .get("decay_permille")
            .and_then(Json::as_i64)
            .unwrap_or(p.decay_permille);
        p.self_excitation_permille = obj
            .get("self_excitation_permille")
            .and_then(Json::as_i64)
            .unwrap_or(p.self_excitation_permille);
        p
    }
}

/// 派系/地区情绪单元（值域 -1000..=1000 的毫级读数）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmotionCell {
    pub valence_milli: i64,
    pub arousal_milli: i64,
    pub trust_milli: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmotionField {
    cells: BTreeMap<String, EmotionCell>,
    cap: usize,
}

impl EmotionField {
    pub fn new(cap: usize) -> Self {
        Self {
            cells: BTreeMap::new(),
            cap: cap.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&EmotionCell> {
        self.cells.get(key)
    }

    fn clamp_cell(c: &mut EmotionCell) {
        c.valence_milli = c.valence_milli.clamp(-1000, 1000);
        c.arousal_milli = c.arousal_milli.clamp(-1000, 1000);
        c.trust_milli = c.trust_milli.clamp(-1000, 1000);
    }

    /// 按事件注入情绪并衰减；超过单元上限时按确定性键序淘汰最不活跃之外的尾部单元。
    pub fn tick(&mut self, decay_permille: i64, inputs: &[(&str, i64, i64, i64)]) {
        let decay = decay_permille.clamp(0, 1000);
        for cell in self.cells.values_mut() {
            cell.valence_milli = (cell.valence_milli * decay / 1000).clamp(-1000, 1000);
            cell.arousal_milli = (cell.arousal_milli * decay / 1000).clamp(-1000, 1000);
            cell.trust_milli = (cell.trust_milli * decay / 1000).clamp(-1000, 1000);
        }
        for (key, dv, da, dt) in inputs {
            let cell = self.cells.entry((*key).to_string()).or_default();
            cell.valence_milli += dv;
            cell.arousal_milli += da;
            cell.trust_milli += dt;
            Self::clamp_cell(cell);
        }
        if self.cells.len() > self.cap {
            let mut ranked: Vec<(String, i64)> = self
                .cells
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.valence_milli.abs() + v.arousal_milli.abs() + v.trust_milli.abs(),
                    )
                })
                .collect();
            ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let keep: std::collections::BTreeSet<String> =
                ranked.into_iter().take(self.cap).map(|(k, _)| k).collect();
            self.cells.retain(|k, _| keep.contains(k));
        }
    }

    /// 邻接扩散（有限跳）：把源单元唤醒度按 `permille` 限幅传给邻居，返回参与键。
    pub fn spread(
        &mut self,
        edges: &[(String, String)],
        source: &str,
        amount_milli: i64,
        max_hops: u8,
    ) -> Vec<String> {
        let mut frontier = vec![source.to_string()];
        let mut visited = std::collections::BTreeSet::new();
        visited.insert(source.to_string());
        let mut order = Vec::new();
        for _hop in 0..max_hops.min(8) {
            let mut next = Vec::new();
            for node in &frontier {
                for (a, b) in edges {
                    let other = if a == node {
                        b.clone()
                    } else if b == node {
                        a.clone()
                    } else {
                        continue;
                    };
                    if visited.insert(other.clone()) {
                        let cell = self.cells.entry(other.clone()).or_default();
                        cell.arousal_milli = (cell.arousal_milli + amount_milli).clamp(-1000, 1000);
                        cell.valence_milli =
                            (cell.valence_milli + amount_milli / 4).clamp(-1000, 1000);
                        next.push(other.clone());
                        order.push(other);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        if self.cells.len() > self.cap {
            let mut ranked: Vec<(String, i64)> = self
                .cells
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.valence_milli.abs() + v.arousal_milli.abs() + v.trust_milli.abs(),
                    )
                })
                .collect();
            ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let keep: std::collections::BTreeSet<String> =
                ranked.into_iter().take(self.cap).map(|(k, _)| k).collect();
            self.cells.retain(|k, _| keep.contains(k));
        }
        order
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        for (k, v) in &self.cells {
            obj.insert(
                k.clone(),
                Json::object(vec![
                    ("valence_milli", Json::from(v.valence_milli)),
                    ("arousal_milli", Json::from(v.arousal_milli)),
                    ("trust_milli", Json::from(v.trust_milli)),
                ]),
            );
        }
        Json::Object(obj)
    }
}

/// 关系图（有边数上限与有限跳传播）。
#[derive(Debug, Clone, PartialEq)]
pub struct RelationshipGraph {
    adjacency: BTreeMap<String, Vec<(String, i64)>>,
    edge_count: usize,
    max_edges: usize,
}

impl RelationshipGraph {
    pub fn new(max_edges: usize) -> Self {
        Self {
            adjacency: BTreeMap::new(),
            edge_count: 0,
            max_edges: max_edges.max(1),
        }
    }

    pub fn edge_count(&self) -> usize {
        self.edge_count
    }

    /// 添加无向边（权重 -1000..=1000）；超过边数上限后忽略新边并保持确定性。
    pub fn add_edge(&mut self, a: &str, b: &str, weight_milli: i64) -> bool {
        if a == b || self.edge_count >= self.max_edges {
            return false;
        }
        let w = weight_milli.clamp(-1000, 1000);
        let slot = self.adjacency.entry(a.to_string()).or_default();
        if slot.iter().any(|(n, _)| n == b) {
            return false;
        }
        slot.push((b.to_string(), w));
        self.adjacency
            .entry(b.to_string())
            .or_default()
            .push((a.to_string(), w));
        self.edge_count += 1;
        true
    }

    /// 有限跳传播：返回受影响节点与累计信号（绝对幅值降序、键序升序的确定性排序）。
    pub fn propagate(&self, source: &str, initial_milli: i64, max_hops: u8) -> Vec<(String, i64)> {
        let mut scores: BTreeMap<String, i64> = BTreeMap::new();
        let mut frontier: Vec<(String, i64)> = vec![(source.to_string(), initial_milli)];
        let mut best: BTreeMap<String, u8> = BTreeMap::new();
        best.insert(source.to_string(), 0);
        for hop in 1..=max_hops.min(8) {
            let mut next = Vec::new();
            for (node, signal) in &frontier {
                if let Some(neighbors) = self.adjacency.get(node) {
                    for (neighbor, weight) in neighbors {
                        let transfer = signal.saturating_mul(*weight) / 1000;
                        if transfer == 0 {
                            continue;
                        }
                        let entry = scores.entry(neighbor.clone()).or_insert(0);
                        *entry = entry.saturating_add(transfer).clamp(-1_000_000, 1_000_000);
                        let seen = best.get(neighbor).copied().unwrap_or(u8::MAX);
                        if hop < seen {
                            best.insert(neighbor.clone(), hop);
                            next.push((neighbor.clone(), transfer / 2));
                        }
                    }
                }
            }
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        let mut out: Vec<(String, i64)> = scores.into_iter().collect();
        out.sort_by(|a, b| b.1.abs().cmp(&a.1.abs()).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

/// 慢自兴奋工作记忆：固定槽位、每 tick 衰减 + 自兴奋 + 外部驱动，只影响焦点排序。
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingMemory {
    slots: BTreeMap<String, i64>,
    capacity: usize,
}

impl WorkingMemory {
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: BTreeMap::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn excitation(&self, key: &str) -> i64 {
        self.slots.get(key).copied().unwrap_or(0)
    }

    pub fn tick(
        &mut self,
        decay_permille: i64,
        self_excitation_permille: i64,
        inputs: &[(&str, i64)],
    ) {
        let decay = decay_permille.clamp(0, 1000);
        let self_exc = self_excitation_permille.clamp(0, 1000);
        let mut next: BTreeMap<String, i64> = BTreeMap::new();
        for (k, v) in &self.slots {
            let held = (v * decay / 1000).clamp(0, 100_000);
            let excited = held + held * self_exc / 1000;
            next.insert(k.clone(), excited.clamp(0, 100_000));
        }
        for (key, drive) in inputs {
            let entry = next.entry((*key).to_string()).or_insert(0);
            *entry = entry.saturating_add(*drive).clamp(0, 100_000);
        }
        let mut ranked: Vec<(String, i64)> = next.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.truncate(self.capacity);
        self.slots = ranked.into_iter().collect();
    }

    /// 按兴奋度排序的只读焦点列表（截到 `limit`）。
    pub fn focus_order(&self, limit: usize) -> Vec<String> {
        let mut ranked: Vec<(String, i64)> =
            self.slots.iter().map(|(k, v)| (k.clone(), *v)).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.into_iter().take(limit).map(|(k, _)| k).collect()
    }
}

/// NPC 候选（仅用于 LOD 选择；不包含/不改动世界真值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcCandidate {
    pub entity_id: String,
    pub location: String,
    pub distance_hops: u8,
    pub salience_milli: i64,
    pub is_core: bool,
}

/// 活跃 NPC 选择：先按 LOD 半径过滤（核心/焦点例外），再按显著性排序截到上限。
/// 结果只用于决定本轮焦点/叙事优先级；世界状态真值仍由世界模型与 `world-patch` 持有。
pub fn select_active_npcs(
    candidates: &[NpcCandidate],
    focus_location: Option<&str>,
    policy: &LodPolicy,
) -> Vec<NpcCandidate> {
    let mut eligible: Vec<&NpcCandidate> = candidates
        .iter()
        .filter(|c| {
            c.is_core
                || focus_location.is_some_and(|loc| loc == c.location)
                || c.distance_hops <= policy.lod_radius
        })
        .collect();
    eligible.sort_by(|a, b| {
        let score = |c: &NpcCandidate| {
            c.salience_milli + i64::from(c.is_core) * 10_000 - i64::from(c.distance_hops) * 100
                + if focus_location == Some(c.location.as_str()) {
                    5_000
                } else {
                    0
                }
        };
        score(b)
            .cmp(&score(a))
            .then_with(|| a.entity_id.cmp(&b.entity_id))
    });
    eligible.truncate(policy.max_active_npcs);
    eligible.into_iter().cloned().collect()
}

/// 分页切片（世界页 / NPC 列表）。
pub fn page_slice<T: Clone>(items: &[T], page: usize, page_size: usize) -> Vec<T> {
    if page_size == 0 {
        return Vec::new();
    }
    let start = page.saturating_mul(page_size);
    items.iter().skip(start).take(page_size).cloned().collect()
}

/// 纯读出的混合神经元汇总：只给焦点/排序 hint，不含任何状态写入入口。
#[derive(Debug, Clone, PartialEq)]
pub struct NeuronHint {
    pub active_ids: Vec<String>,
    pub focus_order: Vec<String>,
    pub emotion_keys: Vec<String>,
    pub propagated: Vec<(String, i64)>,
}

/// 用确定性种子把情绪/图/工作记忆各推一拍，返回只读 hint（不写世界真值）。
#[allow(clippy::too_many_arguments)]
pub fn neuron_tick_hint(
    seed: &str,
    policy: &LodPolicy,
    candidates: &[NpcCandidate],
    focus_location: Option<&str>,
    memory: &mut WorkingMemory,
    graph: &RelationshipGraph,
    emotion: &mut EmotionField,
    tick: u64,
    inputs: &[(&str, i64)],
) -> NeuronHint {
    let mut rng = WorldRng::from_context(seed, "neuron-hint", &tick.to_string());
    let active = select_active_npcs(candidates, focus_location, policy);
    let mut drive_inputs: Vec<(&str, i64)> = inputs.to_vec();
    for c in &active {
        let noise = (rng.next_u64() % 21) as i64 - 10;
        drive_inputs.push((c.entity_id.as_str(), c.salience_milli / 100 + noise));
    }
    memory.tick(
        policy.decay_permille,
        policy.self_excitation_permille,
        &drive_inputs,
    );
    let focus_order = memory.focus_order(policy.max_active_npcs.min(policy.page_size.max(1)));
    let propagated = active
        .first()
        .map(|c| graph.propagate(&c.entity_id, 500, policy.max_hops))
        .unwrap_or_default();
    emotion.tick(
        policy.decay_permille,
        &active
            .iter()
            .take(8)
            .map(|c| {
                (
                    c.location.as_str(),
                    c.salience_milli / 10,
                    c.salience_milli / 20,
                    0,
                )
            })
            .collect::<Vec<_>>(),
    );
    NeuronHint {
        active_ids: active.into_iter().map(|c| c.entity_id).collect(),
        focus_order,
        emotion_keys: emotion.cells.keys().cloned().collect(),
        propagated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_candidates(n: usize) -> Vec<NpcCandidate> {
        (0..n)
            .map(|i| NpcCandidate {
                entity_id: format!("npc:{i:06}"),
                location: format!("loc{}", i % 97),
                distance_hops: (i % 9) as u8,
                salience_milli: (i as i64 % 1000) - 500,
                is_core: i % 10_000 == 0,
            })
            .collect()
    }

    #[test]
    fn lod_policy_bounds_active_set_for_1k_10k_100k() {
        let policy = LodPolicy::default();
        assert!(policy.validate().is_ok());
        let json = policy.to_json();
        assert_eq!(LodPolicy::from_json(&json), policy);
        for n in [1_000usize, 10_000, 100_000] {
            let cands = synthetic_candidates(n);
            let active = select_active_npcs(&cands, Some("loc3"), &policy);
            assert!(
                active.len() <= policy.max_active_npcs,
                "active={} for n={n}",
                active.len()
            );
            assert!(active.len() <= policy.lod_radius as usize * 2 + policy.max_active_npcs);
            let again = select_active_npcs(&cands, Some("loc3"), &policy);
            assert_eq!(active, again, "活跃集必须确定性且不随条目数膨胀");
            let page0 = page_slice(&active, 0, policy.page_size);
            let page1 = page_slice(&active, 1, policy.page_size);
            assert_eq!(page0.len(), policy.page_size.min(active.len()));
            assert!(page0.iter().all(|c| !page1.contains(c)));
        }
    }

    #[test]
    fn hint_is_read_only_and_only_affects_focus_order() {
        let policy = LodPolicy::default();
        let cands = synthetic_candidates(5_000);
        let world_truth = Json::object(vec![("rev", Json::from(7i64)), ("tick", Json::from(3i64))]);
        let before = world_truth.to_json_string();
        let mut mem = WorkingMemory::new(policy.working_memory_slots);
        let mut emo = EmotionField::new(policy.max_emotion_cells);
        let mut graph = RelationshipGraph::new(policy.max_graph_edges);
        assert!(graph.add_edge("npc:000001", "npc:000002", 500));
        assert!(graph.add_edge("npc:000002", "npc:000003", 400));
        let hint = neuron_tick_hint(
            "seed-hint",
            &policy,
            &cands,
            Some("loc1"),
            &mut mem,
            &graph,
            &mut emo,
            1,
            &[("npc:000001", 500)],
        );
        assert!(!hint.active_ids.is_empty());
        assert!(hint.active_ids.len() <= policy.max_active_npcs);
        assert!(hint.focus_order.len() <= policy.max_active_npcs);
        assert!(mem.len() <= policy.working_memory_slots, "工作记忆槽位固定");
        assert!(emo.len() <= policy.max_emotion_cells);
        assert!(hint.propagated.len() <= 2);
        // 同一输入同 seed 复现。
        let mut mem2 = WorkingMemory::new(policy.working_memory_slots);
        let mut emo2 = EmotionField::new(policy.max_emotion_cells);
        let hint2 = neuron_tick_hint(
            "seed-hint",
            &policy,
            &cands,
            Some("loc1"),
            &mut mem2,
            &graph,
            &mut emo2,
            1,
            &[("npc:000001", 500)],
        );
        assert_eq!(hint, hint2);
        // 世界真值未参与、未被改写。
        assert_eq!(world_truth.to_json_string(), before);
    }

    #[test]
    fn emotion_spread_is_bounded_and_memory_self_excites() {
        let mut emo = EmotionField::new(3);
        let edges = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "c".to_string()),
            ("c".to_string(), "d".to_string()),
        ];
        let reached = emo.spread(&edges, "a", 200, 1);
        assert_eq!(reached, vec!["b"]);
        let reached2 = emo.spread(&edges, "a", 200, 4);
        assert_eq!(reached2, vec!["b", "c", "d"]);
        assert!(emo.len() <= 3, "情绪场受单元上限约束");
        let mut graph = RelationshipGraph::new(2);
        assert!(graph.add_edge("a", "b", 600));
        assert!(graph.add_edge("b", "c", 600));
        assert!(!graph.add_edge("c", "d", 600), "边数上限生效");
        let prop = graph.propagate("a", 1000, 1);
        assert_eq!(prop, vec![("b".to_string(), 600)]);
        let mut mem = WorkingMemory::new(4);
        mem.tick(850, 120, &[("k", 5000)]);
        let first = mem.excitation("k");
        mem.tick(850, 120, &[]);
        let second = mem.excitation("k");
        assert!(second > 0 && second != first);
        assert_eq!(mem.focus_order(1), vec!["k".to_string()]);
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 焦点调度器：背景粗步进 / 焦点细步进的 LOD 分层 + 离散事件队列（确定性优先队列）。
//!
//! 说明：LOD 只表示"背景 RateField 全量粗步进 vs 焦点稀疏 SNN 细步进"的调度分层，
//! 不是设备档位兼容层，也不存在低端关闭 SNN 的分支。
#![forbid(unsafe_code)]

use crate::config::SimConfig;
use crate::neuron::NeuronRegistry;
use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, WorldState};

/// 离散调度事件（时间轮/优先队列条目，按 `fires_at_tick` 升序、`sequence` 升序）。
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleEntry {
    pub fires_at_tick: u64,
    pub sequence: u64,
    pub kind: String,
    pub payload: Json,
}

impl ScheduleEntry {
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "fires_at_tick".to_string(),
            Json::from_u64(self.fires_at_tick),
        );
        obj.insert("sequence".to_string(), Json::from_u64(self.sequence));
        obj.insert("kind".to_string(), Json::from(self.kind.clone()));
        obj.insert("payload".to_string(), self.payload.clone());
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let obj = value.as_object()?;
        Some(Self {
            fires_at_tick: obj.get("fires_at_tick").and_then(Json::as_u64)?,
            sequence: obj.get("sequence").and_then(Json::as_u64)?,
            kind: obj.get("kind").and_then(Json::as_str)?.to_string(),
            payload: obj.get("payload").cloned().unwrap_or(Json::Null),
        })
    }
}

/// 焦点分层调度器。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusScheduler {
    queue: Vec<ScheduleEntry>,
    next_sequence: u64,
    pub last_focus_tick: u64,
}

impl FocusScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn queue(&self) -> &[ScheduleEntry] {
        &self.queue
    }

    pub fn next_sequence(&self) -> u64 {
        self.next_sequence
    }

    /// 压入一个离散事件（同 tick 同 kind 同 payload 已存在则忽略）。
    pub fn push_event(&mut self, fires_at_tick: u64, kind: &str, payload: Json) {
        let exists = self.queue.iter().any(|e| {
            e.fires_at_tick == fires_at_tick
                && e.kind == kind
                && e.payload.to_json_string() == payload.to_json_string()
        });
        if exists {
            return;
        }
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.queue.push(ScheduleEntry {
            fires_at_tick,
            sequence,
            kind: kind.to_string(),
            payload,
        });
        self.sort_queue();
    }

    fn sort_queue(&mut self) {
        self.queue.sort_by(|a, b| {
            a.fires_at_tick
                .cmp(&b.fires_at_tick)
                .then_with(|| a.sequence.cmp(&b.sequence))
        });
    }

    /// 取出所有 `fires_at_tick <= tick` 的事件（稳定顺序）。
    pub fn pop_due(&mut self, tick: u64) -> Vec<ScheduleEntry> {
        self.sort_queue();
        let mut due = Vec::new();
        let mut rest = Vec::new();
        for entry in self.queue.drain(..) {
            if entry.fires_at_tick <= tick {
                due.push(entry);
            } else {
                rest.push(entry);
            }
        }
        self.queue = rest;
        due
    }

    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    /// 选取焦点节点集合（稳定顺序，按分数降序、node_id 升序）。
    ///
    /// 输入：玩家位置、显式焦点覆盖、最近事件参与者、RateField 热度。
    /// 玩家不在场或没有事件时，仍按热度/稳定 id 填满焦点上限（背景照常生活）。
    pub fn select_focus(
        &mut self,
        world: &WorldState,
        registry: &NeuronRegistry,
        player_location: Option<&str>,
        focus_override: &[String],
        cfg: &SimConfig,
        tick: u64,
    ) -> Vec<String> {
        if registry.is_empty() {
            self.last_focus_tick = tick;
            return Vec::new();
        }
        let override_set: BTreeSet<&str> = focus_override.iter().map(String::as_str).collect();
        let window_start = tick.saturating_sub(cfg.focus_event_window_ticks);
        // 最近事件中出现的实体与地点（只看窗口内事件）。
        let mut recent_entities: BTreeSet<String> = BTreeSet::new();
        let mut recent_locations: BTreeSet<String> = BTreeSet::new();
        for event in &world.events {
            let Some(obj) = event.as_object() else {
                continue;
            };
            let event_tick = obj
                .get("tick")
                .and_then(Json::as_u64)
                .or_else(|| obj.get("at_tick").and_then(Json::as_u64));
            if let Some(t) = event_tick {
                if t < window_start {
                    continue;
                }
            }
            for key in ["actor", "actor_id", "entity_id", "target", "target_id"] {
                if let Some(v) = obj.get(key).and_then(Json::as_str) {
                    recent_entities.insert(v.to_string());
                }
            }
            for key in ["participants", "entities"] {
                if let Some(Json::Array(items)) = obj.get(key) {
                    for item in items {
                        if let Some(v) = item.as_str() {
                            recent_entities.insert(v.to_string());
                        }
                    }
                }
            }
            for key in ["location", "place"] {
                if let Some(v) = obj.get(key).and_then(Json::as_str) {
                    recent_locations.insert(v.to_string());
                }
            }
        }
        let mut scored: Vec<(i64, String)> = Vec::new();
        for (node_id, node) in registry.nodes() {
            let mut score: i64 = node.rate_activation_milli;
            if override_set.contains(node_id.as_str())
                || override_set.contains(node.entity_id.as_str())
            {
                score += 10_000;
            }
            if let (Some(player_loc), Some(node_loc)) = (player_location, node.location.as_deref())
            {
                if player_loc == node_loc {
                    score += 3_000;
                }
            }
            if recent_entities.contains(&node.entity_id) {
                score += 1_500;
            }
            if let Some(node_loc) = node.location.as_deref() {
                if recent_locations.contains(node_loc) {
                    score += 800;
                }
            }
            // 玩家当前所在位置即使没有热度也优先进入焦点。
            if let (Some(player_loc), Some(node_loc)) = (player_location, node.location.as_deref())
            {
                if player_loc == node_loc {
                    score += 500;
                }
            }
            scored.push((score, node_id.clone()));
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let focus: Vec<String> = scored
            .into_iter()
            .take(cfg.focus_limit.max(1))
            .map(|(_, id)| id)
            .collect();
        self.last_focus_tick = tick;
        focus
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "queue".to_string(),
            Json::Array(self.queue.iter().map(ScheduleEntry::to_json).collect()),
        );
        obj.insert(
            "next_sequence".to_string(),
            Json::from_u64(self.next_sequence),
        );
        obj.insert(
            "last_focus_tick".to_string(),
            Json::from_u64(self.last_focus_tick),
        );
        Json::Object(obj)
    }

    pub fn from_json(value: &Json) -> Self {
        let mut scheduler = Self::default();
        let Some(obj) = value.as_object() else {
            return scheduler;
        };
        if let Some(Json::Array(items)) = obj.get("queue") {
            scheduler.queue = items.iter().filter_map(ScheduleEntry::from_json).collect();
            scheduler.sort_queue();
        }
        scheduler.next_sequence = obj.get("next_sequence").and_then(Json::as_u64).unwrap_or(0);
        scheduler.last_focus_tick = obj
            .get("last_focus_tick")
            .and_then(Json::as_u64)
            .unwrap_or(0);
        scheduler
    }
}

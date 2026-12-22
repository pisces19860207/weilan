// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 最小 `WorldState` / `Snapshot` 模型、规范化 JSON 与确定性回放骨架（M1）。
//!
//! 规范口径：
//! - `WorldState::to_json()` 经 `world_core::Json`（对象键按字典序）输出，即“规范化 JSON”；
//! - `content_hash` = SHA-256(规范化 JSON UTF-8)，64 位小写 hex；
//! - 同 seed + 同输入重复初始化/回放 → 同一 `content_hash`；换 seed → 哈希不同；
//! - `Snapshot::hash` 等于其捕获状态的 `content_hash`（不含 `created_at` 等易变字段）。
#![forbid(unsafe_code)]

use crate::json::Json;
use crate::rng::WorldRng;
use crate::sha256::sha256_hex;
use std::collections::BTreeMap;

/// 时钟步进：每个输入确定性推进 15–59 世界分钟（由该回合 RNG 决定）。
pub const TURN_TICK_MINUTES_BASE: u64 = 15;
pub const TURN_TICK_MINUTES_SPAN: u64 = 45;

/// 最小世界状态（M1 只承载持久化/快照/回放所需字段；业务规则留给后续里程碑）。
#[derive(Debug, Clone, PartialEq)]
pub struct WorldState {
    pub world_id: String,
    pub seed: String,
    pub rev: u64,
    pub tick: u64,
    pub clock_minutes: u64,
    pub variables: BTreeMap<String, Json>,
    pub entities: BTreeMap<String, Json>,
    pub relationships: BTreeMap<String, Json>,
    pub events: Vec<Json>,
    pub counters: BTreeMap<String, i64>,
}

impl WorldState {
    /// 规范化 JSON：对象键由 `Json` 的 `BTreeMap` 保证字典序。
    pub fn to_json(&self) -> Json {
        let variables = self
            .variables
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        let entities = self
            .entities
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        let relationships = self
            .relationships
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<BTreeMap<_, _>>();
        let counters = self
            .counters
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(*v)))
            .collect::<BTreeMap<_, _>>();
        Json::Object(BTreeMap::from([
            (
                "clock_minutes".to_string(),
                Json::from_u64(self.clock_minutes),
            ),
            ("counters".to_string(), Json::Object(counters)),
            ("entities".to_string(), Json::Object(entities)),
            ("events".to_string(), Json::Array(self.events.clone())),
            ("relationships".to_string(), Json::Object(relationships)),
            ("rev".to_string(), Json::from_u64(self.rev)),
            ("seed".to_string(), Json::from(self.seed.clone())),
            ("tick".to_string(), Json::from_u64(self.tick)),
            ("variables".to_string(), Json::Object(variables)),
            ("world_id".to_string(), Json::from(self.world_id.clone())),
        ]))
    }

    /// 规范化 JSON 文本。
    pub fn canonical_json(&self) -> String {
        self.to_json().to_json_string()
    }

    /// 内容哈希：SHA-256(规范化 JSON)，64 位小写 hex。
    pub fn content_hash(&self) -> String {
        sha256_hex(self.canonical_json().as_bytes())
    }

    pub fn from_json(value: &Json) -> Result<Self, String> {
        let world_id = value
            .get("world_id")
            .and_then(Json::as_str)
            .ok_or_else(|| "WorldState 缺少 world_id".to_string())?
            .to_string();
        let seed = value
            .get("seed")
            .and_then(Json::as_str)
            .ok_or_else(|| "WorldState 缺少 seed".to_string())?
            .to_string();
        let rev = value
            .get("rev")
            .and_then(Json::as_u64)
            .ok_or_else(|| "WorldState 缺少 rev".to_string())?;
        let tick = value
            .get("tick")
            .and_then(Json::as_u64)
            .ok_or_else(|| "WorldState 缺少 tick".to_string())?;
        let clock_minutes = value
            .get("clock_minutes")
            .and_then(Json::as_u64)
            .ok_or_else(|| "WorldState 缺少 clock_minutes".to_string())?;
        Ok(Self {
            world_id,
            seed,
            rev,
            tick,
            clock_minutes,
            variables: parse_object_map(value.get("variables"))?,
            entities: parse_object_map(value.get("entities"))?,
            relationships: parse_object_map(value.get("relationships"))?,
            events: value
                .get("events")
                .and_then(Json::as_array)
                .cloned()
                .ok_or_else(|| "WorldState 缺少 events 数组".to_string())?,
            counters: parse_counters(value.get("counters"))?,
        })
    }
}

fn parse_object_map(value: Option<&Json>) -> Result<BTreeMap<String, Json>, String> {
    match value {
        Some(Json::Object(map)) => Ok(map.clone()),
        _ => Err("WorldState 字段应为对象".to_string()),
    }
}

fn parse_counters(value: Option<&Json>) -> Result<BTreeMap<String, i64>, String> {
    let map = match value {
        Some(Json::Object(map)) => map,
        _ => return Err("WorldState.counters 应为对象".to_string()),
    };
    let mut out = BTreeMap::new();
    for (key, item) in map {
        let number = item
            .as_i64()
            .ok_or_else(|| format!("WorldState.counters.{key} 应为整数"))?;
        out.insert(key.clone(), number);
    }
    Ok(out)
}

/// 世界快照：捕获时刻的完整状态 + 内容哈希。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub snapshot_id: String,
    pub created_at: String,
    pub state: WorldState,
    pub content_hash: String,
}

impl Snapshot {
    /// 捕获当前状态作为快照；`content_hash` 只取决于状态本身，不含时间戳。
    pub fn capture(snapshot_id: &str, created_at: &str, state: &WorldState) -> Self {
        Self {
            snapshot_id: snapshot_id.to_string(),
            created_at: created_at.to_string(),
            state: state.clone(),
            content_hash: state.content_hash(),
        }
    }

    /// 快照哈希口径 = 捕获状态的 `content_hash`。
    pub fn hash(&self) -> &str {
        &self.content_hash
    }

    /// 校验快照内的状态与记录的哈希一致。
    pub fn verify(&self) -> bool {
        self.state.content_hash() == self.content_hash
    }

    pub fn to_json(&self) -> Json {
        Json::Object(BTreeMap::from([
            (
                "content_hash".to_string(),
                Json::from(self.content_hash.clone()),
            ),
            (
                "created_at".to_string(),
                Json::from(self.created_at.clone()),
            ),
            (
                "snapshot_id".to_string(),
                Json::from(self.snapshot_id.clone()),
            ),
            ("state".to_string(), self.state.to_json()),
        ]))
    }

    pub fn from_json(value: &Json) -> Result<Self, String> {
        let snapshot_id = value
            .get("snapshot_id")
            .and_then(Json::as_str)
            .ok_or_else(|| "Snapshot 缺少 snapshot_id".to_string())?
            .to_string();
        let created_at = value
            .get("created_at")
            .and_then(Json::as_str)
            .ok_or_else(|| "Snapshot 缺少 created_at".to_string())?
            .to_string();
        let content_hash = value
            .get("content_hash")
            .and_then(Json::as_str)
            .ok_or_else(|| "Snapshot 缺少 content_hash".to_string())?
            .to_string();
        let state = WorldState::from_json(
            value
                .get("state")
                .ok_or_else(|| "Snapshot 缺少 state".to_string())?,
        )?;
        Ok(Self {
            snapshot_id,
            created_at,
            state,
            content_hash,
        })
    }
}

/// 最少引擎骨架：确定性初始化 + 单步推演 + 回放（M1 只用于验证可复现哈希）。
pub struct WorldEngine;

impl WorldEngine {
    /// 以 seed + world_id 初始化世界；初始化变量由 `WorldRng::from_context(seed, "init", world_id)` 决定。
    pub fn init(seed: &str, world_id: &str) -> WorldState {
        let mut rng = WorldRng::from_context(seed, "init", world_id);
        let mut variables = BTreeMap::new();
        variables.insert("init_roll".to_string(), Json::from_u64(rng.next_u64()));
        variables.insert("init_roll_2".to_string(), Json::from_u64(rng.next_u64()));
        let mut counters = BTreeMap::new();
        counters.insert("turn".to_string(), 0);
        WorldState {
            world_id: world_id.to_string(),
            seed: seed.to_string(),
            rev: 0,
            tick: 0,
            clock_minutes: 0,
            variables,
            entities: BTreeMap::new(),
            relationships: BTreeMap::new(),
            events: Vec::new(),
            counters,
        }
    }

    /// 应用一条输入：推进 rev/tick/时钟，写入确定性事件（M1 骨架，不含业务规则）。
    pub fn apply_input(state: &mut WorldState, input: &str) -> Json {
        let turn = state.rev + 1;
        let turn_id = format!("turn-{turn:06}");
        let mut rng = WorldRng::from_context(&state.seed, &turn_id, &state.world_id);
        let roll = rng.next_u64();
        let roll_2 = rng.next_u64();
        let delta = TURN_TICK_MINUTES_BASE + (roll % TURN_TICK_MINUTES_SPAN);
        state.rev = turn;
        state.tick = state.tick.saturating_add(1);
        state.clock_minutes = state.clock_minutes.saturating_add(delta);
        state.counters.insert("turn".to_string(), turn as i64);
        state
            .variables
            .insert("last_roll".to_string(), Json::from_u64(roll));
        state
            .variables
            .insert("last_turn_id".to_string(), Json::from(turn_id.clone()));
        state.variables.insert(
            "last_input_chars".to_string(),
            Json::from(input.chars().count()),
        );
        let event = Json::Object(BTreeMap::from([
            (
                "clock_minutes".to_string(),
                Json::from_u64(state.clock_minutes),
            ),
            ("event_id".to_string(), Json::from(format!("evt-{turn:06}"))),
            ("input".to_string(), Json::from(input)),
            ("kind".to_string(), Json::from("player_input")),
            ("rev".to_string(), Json::from_u64(turn)),
            ("roll".to_string(), Json::from_u64(roll)),
            ("roll_2".to_string(), Json::from_u64(roll_2)),
            ("turn_id".to_string(), Json::from(turn_id)),
            ("world_id".to_string(), Json::from(state.world_id.clone())),
        ]));
        state.events.push(event.clone());
        event
    }

    /// 从零初始化并按顺序回放输入。
    pub fn replay(seed: &str, world_id: &str, inputs: &[&str]) -> WorldState {
        let mut state = Self::init(seed, world_id);
        for input in inputs {
            Self::apply_input(&mut state, input);
        }
        state
    }

    /// 回放后的规范化快照哈希（= 最终状态 `content_hash`）。
    pub fn replay_hash(seed: &str, world_id: &str, inputs: &[&str]) -> String {
        Self::replay(seed, world_id, inputs).content_hash()
    }
}

/// 把 Unix 秒（UTC）格式化为 ISO-8601 `YYYY-MM-DDTHH:MM:SSZ`。
pub fn epoch_to_iso8601(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant 的 civil_from_days 算法（1970-01-01 起的天数 → 公历年月日）。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

/// 当前 UTC 时间（ISO-8601）；系统时钟早于 1970 时回退到 0。
pub fn now_iso8601() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    epoch_to_iso8601(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_matches_schema_pattern() {
        let hash = WorldEngine::init("seed", "world:1").content_hash();
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    #[test]
    fn same_seed_and_inputs_replay_to_same_hash() {
        let inputs = ["观察潮水", "点燃火堆", "向领路人问路"];
        let a = WorldEngine::replay("seed-m1", "world:fixture", &inputs);
        let b = WorldEngine::replay("seed-m1", "world:fixture", &inputs);
        assert_eq!(a.content_hash(), b.content_hash());
        assert_eq!(a.rev, 3);
        assert_eq!(a.events.len(), 3);
        assert_eq!(a.canonical_json(), b.canonical_json());
        // 重复初始化同 seed 也一致。
        let init_a = WorldEngine::init("seed-m1", "world:fixture");
        let init_b = WorldEngine::init("seed-m1", "world:fixture");
        assert_eq!(init_a.content_hash(), init_b.content_hash());
    }

    #[test]
    fn different_seed_changes_hash() {
        let inputs = ["观察潮水"];
        let a = WorldEngine::replay_hash("seed-A", "world:fixture", &inputs);
        let b = WorldEngine::replay_hash("seed-B", "world:fixture", &inputs);
        assert_ne!(a, b);
        let init_a = WorldEngine::init("seed-A", "world:fixture").content_hash();
        let init_b = WorldEngine::init("seed-B", "world:fixture").content_hash();
        assert_ne!(init_a, init_b);
    }

    #[test]
    fn snapshot_roundtrip_and_verify() {
        let state = WorldEngine::replay("seed-s", "world:s", &["a", "b"]);
        let snapshot = Snapshot::capture("snap-1", "2026-12-21T00:00:00Z", &state);
        assert!(snapshot.verify());
        assert_eq!(snapshot.hash(), state.content_hash());
        let restored = Snapshot::from_json(&snapshot.to_json()).expect("快照回读");
        assert_eq!(restored.state, state);
        assert_eq!(restored.hash(), snapshot.hash());

        let state2 = WorldState::from_json(&state.to_json()).expect("状态回读");
        assert_eq!(state2.canonical_json(), state.canonical_json());
        assert_eq!(state2.content_hash(), state.content_hash());
    }

    #[test]
    fn iso8601_formats_known_timestamps() {
        assert_eq!(epoch_to_iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(epoch_to_iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
        let now = now_iso8601();
        assert_eq!(now.len(), 20);
        assert!(now.ends_with('Z'));
    }
}

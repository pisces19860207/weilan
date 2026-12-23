// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M3.2-S5：世界模型 → AI 的每轮反馈切片（设计稿 §11.71）。
//!
//! - `TurnDelta`：两次真实快照（before/after 的 `WorldState` + 体感读数）的机械对比，只列变化项；
//! - `append_feedback_slice`：按固定顺序把 scene / relationships / garments / body_topology / body / Δ / events
//!   写入只读 `StateSlice`，守字符预算（超预算从低优先级截断并记条数）。
//! - 全部为只读派生量：不进 `content_hash`、不进 `world-patch` 可写路径、不改世界状态。
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use world_core::Json;
use world_core::WorldState;
use world_narrate::StateSlice;

use crate::lore_gate;
use crate::perception;
use crate::science::line_of_sight;
use world_core::garments_of_entity;

/// 反馈切片字符预算（与 §11.71「切片要短」口径对齐；含原有 world_state 字段行）。
pub const SLICE_BUDGET_CHARS: usize = 1200;
/// 事件行最多条数（去重后取最近 N 条）。
pub const MAX_EVENTS: usize = 3;
/// 单条事件摘要最大字符数。
pub const EVENT_SUMMARY_CHARS: usize = 32;
/// 关系行最多条数。
pub const MAX_RELATIONSHIPS: usize = 4;
/// 单条衣物变更的实体/槽描述上限不另设（garment_id 本身很短）。
pub const BODY_CHANNELS: [&str; 9] = [
    "touch",
    "heat",
    "arousal",
    "inhibition",
    "recovery",
    "pain",
    "itch",
    "constraint",
    "reflex",
];

/// 体感单通道变化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelDelta {
    pub channel: String,
    pub before: i64,
    pub after: i64,
}

/// 衣物 / 关系单字段变化（`name` 为实体或关系键，`field` 为字段名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldDelta {
    pub name: String,
    pub field: String,
    pub before: String,
    pub after: String,
}

/// 本轮新增事件摘要（按 `dedupe_key`（无则 `event_id`）去重）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDelta {
    pub key: String,
    pub summary: String,
}

/// 本轮 Δ：两次快照的机械对比结果（只读派生量）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TurnDelta {
    pub body: Vec<ChannelDelta>,
    pub garments: Vec<FieldDelta>,
    pub relationships: Vec<FieldDelta>,
    pub events: Vec<EventDelta>,
}

fn value_text(value: Option<&Json>) -> String {
    match value {
        None | Some(Json::Null) => "-".to_string(),
        Some(Json::String(s)) => s.clone(),
        Some(other) => other.to_json_string(),
    }
}

fn channel_value(body: &Json, key: &str) -> i64 {
    body.get(key).and_then(Json::as_i64).unwrap_or(0)
}

fn is_bookkeeping_kind(kind: &str) -> bool {
    matches!(kind, "player_input" | "commit_turn" | "apply_patch")
}

/// 玩家视角是否可见（与 `perception` 同口径的简化版：private 需参与含 player）。
fn event_visible(event: &Json) -> bool {
    if let Some(sys) = event.get("system_event") {
        let vis = sys
            .get("visibility")
            .and_then(Json::as_str)
            .unwrap_or("hidden");
        return vis == "player";
    }
    let visibility = event
        .get("visibility")
        .and_then(Json::as_str)
        .unwrap_or("hidden");
    match visibility {
        "player" | "public" => true,
        "private" => event
            .get("participants")
            .and_then(Json::as_array)
            .map(|arr| arr.iter().filter_map(Json::as_str).any(|id| id == "player"))
            .unwrap_or(false),
        _ => false,
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.chars().enumerate() {
        if i >= max {
            break;
        }
        out.push(ch);
    }
    out
}

fn event_summary(event: &Json) -> String {
    if let Some(sys) = event.get("system_event") {
        if let Some(title) = sys.get("title").and_then(Json::as_str) {
            return truncate_chars(title, EVENT_SUMMARY_CHARS);
        }
    }
    if let Some(title) = event.get("title").and_then(Json::as_str) {
        return truncate_chars(title, EVENT_SUMMARY_CHARS);
    }
    if let Some(summary) = event.get("summary").and_then(Json::as_str) {
        return truncate_chars(summary, EVENT_SUMMARY_CHARS);
    }
    if event.get("kind").and_then(Json::as_str) == Some("relationship_advance") {
        let key = event
            .get("relationship_key")
            .and_then(Json::as_str)
            .unwrap_or("relationship");
        let from = event
            .get("from_stage")
            .and_then(Json::as_str)
            .unwrap_or("-");
        let to = event.get("to_stage").and_then(Json::as_str).unwrap_or("-");
        return truncate_chars(&format!("{key} {from}→{to}"), EVENT_SUMMARY_CHARS);
    }
    if let Some(activity) = event.get("activity").and_then(Json::as_str) {
        return truncate_chars(activity, EVENT_SUMMARY_CHARS);
    }
    let kind = event.get("kind").and_then(Json::as_str).unwrap_or("event");
    truncate_chars(kind, EVENT_SUMMARY_CHARS)
}

/// 事件时效（M3.2-S6 · G8）：事件可带 `ttl_minutes`（≥0），起点取 `at_minutes`（缺则 `clock_minutes`）；
/// 当 `clock_minutes > 起点 + ttl_minutes` 即过期（过期当 tick 仍有效）。无 ttl 或无起点 → 永不过期（不臆造）。
/// 只做只读判定，不删除 events 原文。
pub fn event_expired(event: &Json, clock_minutes: u64) -> bool {
    let Some(ttl) = event.get("ttl_minutes").and_then(Json::as_u64) else {
        return false;
    };
    let start = event
        .get("at_minutes")
        .and_then(Json::as_u64)
        .or_else(|| event.get("clock_minutes").and_then(Json::as_u64));
    match start {
        Some(start) => clock_minutes > start.saturating_add(ttl),
        None => false,
    }
}

fn event_key(event: &Json) -> Option<String> {
    event
        .get("dedupe_key")
        .and_then(Json::as_str)
        .or_else(|| event.get("event_id").and_then(Json::as_str))
        .map(str::to_string)
}

impl TurnDelta {
    /// 两次真实快照的机械对比（同输入 → 结果逐字一致）。
    pub fn compute(
        before_state: &WorldState,
        before_body: &Json,
        after_state: &WorldState,
        after_body: &Json,
    ) -> Self {
        let mut delta = Self::default();

        // 1) 体感 9 通道（来自 sim.body_readout）。
        for channel in BODY_CHANNELS {
            let before = channel_value(before_body, channel);
            let after = channel_value(after_body, channel);
            if before != after {
                delta.body.push(ChannelDelta {
                    channel: channel.to_string(),
                    before,
                    after,
                });
            }
        }

        // 2) 衣物 position / open_state / covered / strain（按实体 → 衣物 id 字典序）。
        let entity_ids: BTreeSet<&String> = before_state
            .entities
            .keys()
            .chain(after_state.entities.keys())
            .collect();
        for entity_id in entity_ids {
            let before_garments = before_state
                .entities
                .get(entity_id)
                .map(garments_of_entity)
                .unwrap_or_default();
            let after_garments = after_state
                .entities
                .get(entity_id)
                .map(garments_of_entity)
                .unwrap_or_default();
            let garment_ids: BTreeSet<&String> = before_garments
                .keys()
                .chain(after_garments.keys())
                .collect();
            for garment_id in garment_ids {
                let b = before_garments.get(garment_id);
                let a = after_garments.get(garment_id);
                let fields = [
                    (
                        "position",
                        b.map(|g| g.position.as_str()).unwrap_or("-").to_string(),
                        a.map(|g| g.position.as_str()).unwrap_or("-").to_string(),
                    ),
                    (
                        "open_state",
                        b.map(|g| g.open_state.as_str()).unwrap_or("-").to_string(),
                        a.map(|g| g.open_state.as_str()).unwrap_or("-").to_string(),
                    ),
                    (
                        "covered",
                        b.map(|g| g.covered.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                        a.map(|g| g.covered.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                    ),
                    (
                        "strain",
                        b.map(|g| g.strain.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                        a.map(|g| g.strain.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                    ),
                ];
                for (field, before, after) in fields {
                    if before != after {
                        delta.garments.push(FieldDelta {
                            name: garment_id.clone(),
                            field: field.to_string(),
                            before,
                            after,
                        });
                    }
                }
            }
        }

        // 3) 关系：stage 与 quality 五变量（只记已有字段的变化）。
        let rel_keys: BTreeSet<&String> = before_state
            .relationships
            .keys()
            .chain(after_state.relationships.keys())
            .collect();
        for key in rel_keys {
            let b = before_state.relationships.get(key);
            let a = after_state.relationships.get(key);
            for field in [
                "stage",
                "trust",
                "intimacy",
                "power_gap",
                "dependence",
                "conflict",
            ] {
                let pick = |rel: Option<&Json>| -> Option<String> {
                    let rel = rel?;
                    let value = if matches!(
                        field,
                        "trust" | "intimacy" | "power_gap" | "dependence" | "conflict"
                    ) {
                        rel.get("quality").and_then(|q| q.get(field))
                    } else {
                        rel.get(field)
                    }?;
                    if matches!(value, Json::Null) {
                        return None;
                    }
                    Some(value_text(Some(value)))
                };
                let before = pick(b);
                let after = pick(a);
                if before.is_none() && after.is_none() {
                    continue;
                }
                let before_text = before.clone().unwrap_or_else(|| "-".to_string());
                let after_text = after.clone().unwrap_or_else(|| "-".to_string());
                if before_text != after_text {
                    delta.relationships.push(FieldDelta {
                        name: key.clone(),
                        field: field.to_string(),
                        before: before_text,
                        after: after_text,
                    });
                }
            }
        }

        // 4) 事件：after 中新增、玩家可见、非记账类；按 dedupe_key（无则 event_id）去重，只留最近 MAX_EVENTS 条。
        let before_ids: BTreeSet<&str> = before_state
            .events
            .iter()
            .filter_map(|e| e.get("event_id").and_then(Json::as_str))
            .collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut events: Vec<EventDelta> = Vec::new();
        for event in &after_state.events {
            let Some(event_id) = event.get("event_id").and_then(Json::as_str) else {
                continue;
            };
            if before_ids.contains(event_id) {
                continue;
            }
            let kind = event.get("kind").and_then(Json::as_str).unwrap_or("");
            if is_bookkeeping_kind(kind) || !event_visible(event) {
                continue;
            }
            // G8：过期事件不进 events 行（原文仍在 world.events，不改不删）。
            if event_expired(event, after_state.clock_minutes) {
                continue;
            }
            let Some(key) = event_key(event) else {
                continue;
            };
            if !seen.insert(key.clone()) {
                continue;
            }
            events.push(EventDelta {
                key,
                summary: event_summary(event),
            });
        }
        if events.len() > MAX_EVENTS {
            let skip = events.len() - MAX_EVENTS;
            events.drain(0..skip);
        }
        delta.events = events;

        delta
    }

    pub fn is_empty(&self) -> bool {
        self.body.is_empty()
            && self.garments.is_empty()
            && self.relationships.is_empty()
            && self.events.is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            (
                "body",
                Json::Array(
                    self.body
                        .iter()
                        .map(|c| {
                            Json::object(vec![
                                ("channel", Json::from(c.channel.clone())),
                                ("before", Json::from(c.before)),
                                ("after", Json::from(c.after)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "garments",
                Json::Array(self.garments.iter().map(field_delta_to_json).collect()),
            ),
            (
                "relationships",
                Json::Array(self.relationships.iter().map(field_delta_to_json).collect()),
            ),
            (
                "events",
                Json::Array(
                    self.events
                        .iter()
                        .map(|e| {
                            Json::object(vec![
                                ("key", Json::from(e.key.clone())),
                                ("summary", Json::from(e.summary.clone())),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }

    /// 宽松解析（旧存档/缺字段 → 空列表，不报错、不臆造）。
    pub fn from_json(value: &Json) -> Self {
        let mut delta = Self::default();
        if let Some(items) = value.get("body").and_then(Json::as_array) {
            for item in items {
                let (Some(channel), Some(before), Some(after)) = (
                    item.get("channel").and_then(Json::as_str),
                    item.get("before").and_then(Json::as_i64),
                    item.get("after").and_then(Json::as_i64),
                ) else {
                    continue;
                };
                delta.body.push(ChannelDelta {
                    channel: channel.to_string(),
                    before,
                    after,
                });
            }
        }
        delta.garments = parse_field_deltas(value.get("garments"));
        delta.relationships = parse_field_deltas(value.get("relationships"));
        if let Some(items) = value.get("events").and_then(Json::as_array) {
            for item in items {
                let (Some(key), Some(summary)) = (
                    item.get("key").and_then(Json::as_str),
                    item.get("summary").and_then(Json::as_str),
                ) else {
                    continue;
                };
                delta.events.push(EventDelta {
                    key: key.to_string(),
                    summary: summary.to_string(),
                });
            }
        }
        delta
    }

    /// 渲染统一「本轮 Δ」行：只列变化项；无变化返回 None（整行不出）。
    pub fn render_delta_line(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if !self.body.is_empty() {
            let items = self
                .body
                .iter()
                .map(|c| format!("{} {}→{}", c.channel, c.before, c.after))
                .collect::<Vec<_>>()
                .join(", ");
            parts.push(format!("body：{items}"));
        }
        if !self.garments.is_empty() {
            let mut items: Vec<String> = Vec::new();
            let mut last_name = "";
            for d in &self.garments {
                if d.name == last_name {
                    items.push(format!("{} {}→{}", d.field, d.before, d.after));
                } else {
                    items.push(format!("{} {} {}→{}", d.name, d.field, d.before, d.after));
                    last_name = &d.name;
                }
            }
            parts.push(format!("garments：{}", items.join(", ")));
        }
        if !self.relationships.is_empty() {
            let items = self
                .relationships
                .iter()
                .map(|d| format!("{} {} {}→{}", d.name, d.field, d.before, d.after))
                .collect::<Vec<_>>()
                .join(", ");
            parts.push(format!("relationships：{items}"));
        }
        if parts.is_empty() {
            None
        } else {
            Some(format!("Δ {}", parts.join("；")))
        }
    }

    /// 渲染事件行：最近事件（已去重），无事件返回 None。
    pub fn render_events_line(&self) -> Option<String> {
        if self.events.is_empty() {
            return None;
        }
        let items = self
            .events
            .iter()
            .map(|e| e.summary.clone())
            .collect::<Vec<_>>()
            .join("；");
        Some(format!("events：{items}"))
    }
}

fn field_delta_to_json(d: &FieldDelta) -> Json {
    Json::object(vec![
        ("name", Json::from(d.name.clone())),
        ("field", Json::from(d.field.clone())),
        ("before", Json::from(d.before.clone())),
        ("after", Json::from(d.after.clone())),
    ])
}

fn parse_field_deltas(value: Option<&Json>) -> Vec<FieldDelta> {
    let mut out = Vec::new();
    let Some(items) = value.and_then(Json::as_array) else {
        return out;
    };
    for item in items {
        let (Some(name), Some(field), Some(before), Some(after)) = (
            item.get("name").and_then(Json::as_str),
            item.get("field").and_then(Json::as_str),
            item.get("before").and_then(Json::as_str),
            item.get("after").and_then(Json::as_str),
        ) else {
            continue;
        };
        out.push(FieldDelta {
            name: name.to_string(),
            field: field.to_string(),
            before: before.to_string(),
            after: after.to_string(),
        });
    }
    out
}

/// 关系行：玩家相关关系（from 或 to 为 player）的当前 stage 与 quality 五变量；无关系返回 None。
pub fn relationship_line(state: &WorldState, player_id: &str) -> Option<String> {
    let mut items: Vec<String> = Vec::new();
    for (key, rel) in &state.relationships {
        let from = rel.get("from_id").and_then(Json::as_str).unwrap_or("");
        let to = rel.get("to_id").and_then(Json::as_str).unwrap_or("");
        if from != player_id && to != player_id {
            continue;
        }
        let stage = value_text(rel.get("stage"));
        let mut item = format!("{key} stage={stage}");
        if let Some(quality) = rel.get("quality") {
            for field in ["trust", "intimacy", "power_gap", "dependence", "conflict"] {
                if let Some(v) = quality.get(field).and_then(Json::as_i64) {
                    item.push_str(&format!(" {field}={v}"));
                }
            }
        }
        items.push(item);
        if items.len() >= MAX_RELATIONSHIPS {
            break;
        }
    }
    if items.is_empty() {
        None
    } else {
        Some(items.join("；"))
    }
}

/// 场景行：`state.variables.scene` 的观察者/遮挡与通视（复用 `science::line_of_sight`）；无场景返回 None。
pub fn scene_line(state: &WorldState) -> Option<String> {
    let scene = state.variables.get("scene")?;
    let target = scene.get("target").and_then(parse_point)?;
    let observers: Vec<(String, crate::science::Point2)> = scene
        .get("observers")
        .and_then(Json::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|item| {
                    let id = item
                        .get("id")
                        .and_then(Json::as_str)
                        .unwrap_or("observer")
                        .to_string();
                    Some((id, parse_point(item)?))
                })
                .collect()
        })
        .unwrap_or_default();
    let obstacles: Vec<crate::science::Aabb> = scene
        .get("obstacles")
        .and_then(Json::as_array)
        .map(|list| list.iter().filter_map(parse_aabb).collect())
        .unwrap_or_default();
    let los_count = observers
        .iter()
        .filter(|(_, point)| line_of_sight(*point, target, &obstacles))
        .count();
    let mut text = format!(
        "target=({},{}) observers={} los={} obstacles={}",
        target.x_cm,
        target.y_cm,
        observers.len(),
        los_count,
        obstacles.len()
    );
    if !observers.is_empty() {
        let ids = observers
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>()
            .join(",");
        text.push_str(&format!(" ids={ids}"));
    }
    // G8：同时读世界变量 scene_anchor（`variables.world.scene_anchor`，兼容 `variables.scene_anchor`）。
    // 只有 scene_anchor 没有 scene 时仍不输出（上方 `?` 已提前返回）。
    if let Some(anchor) = scene_anchor_text(state) {
        text.push_str(&format!(" anchor={anchor}"));
    }
    Some(text)
}

/// 场景锚点紧凑文本（有界）：字符串 ≤32 字符；对象按 material/light/acoustics 固定顺序、每值 ≤16 字符。
fn scene_anchor_text(state: &WorldState) -> Option<String> {
    let raw = state
        .variables
        .get("scene_anchor")
        .or_else(|| {
            state
                .variables
                .get("world")
                .and_then(|world| world.get("scene_anchor"))
        })
        .filter(|v| !matches!(v, Json::Null))?;
    match raw {
        Json::String(s) => {
            let s = s.trim();
            if s.is_empty() {
                None
            } else {
                Some(truncate_chars(s, 32))
            }
        }
        Json::Object(map) => {
            let mut parts: Vec<String> = Vec::new();
            for key in ["material", "light", "acoustics"] {
                if let Some(value) = map.get(key).and_then(Json::as_str) {
                    let value = value.trim();
                    if !value.is_empty() {
                        parts.push(format!("{key}:{}", truncate_chars(value, 16)));
                    }
                }
            }
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(","))
            }
        }
        _ => None,
    }
}

fn parse_point(value: &Json) -> Option<crate::science::Point2> {
    Some(crate::science::Point2::new(
        value.get("x_cm").and_then(Json::as_i64)?,
        value.get("y_cm").and_then(Json::as_i64)?,
    ))
}

fn parse_aabb(value: &Json) -> Option<crate::science::Aabb> {
    Some(crate::science::Aabb::new(
        value.get("min_x_cm").and_then(Json::as_i64)?,
        value.get("min_y_cm").and_then(Json::as_i64)?,
        value.get("max_x_cm").and_then(Json::as_i64)?,
        value.get("max_y_cm").and_then(Json::as_i64)?,
    ))
}

/// 切片断面的固定顺序与优先级（高 → 低）：原 world_state 字段（已在 slice 里）→ scene → relationships
/// → garments → body_topology → body → Δ → events。超预算从低到高截断。
struct Segment {
    line: String,
    fields: Vec<(String, String)>,
    sources: Vec<String>,
}

fn push_segment_text(slice: &mut StateSlice, seg: &Segment) {
    for (key, value) in &seg.fields {
        slice.fields.insert(key.clone(), value.clone());
    }
    for source in &seg.sources {
        slice.source_fields.push(source.clone());
    }
    if !slice.text.trim().is_empty() {
        slice.text.push('\n');
    }
    slice.text.push_str(&seg.line);
}

/// 装配完整反馈切片（只读）：按固定顺序写入，守 `SLICE_BUDGET_CHARS` 字符预算，超预算从低优先级截断并记条数。
///
/// 返回被截断的段数（0 = 全部保留）。
pub fn append_feedback_slice(
    slice: &mut StateSlice,
    state: &WorldState,
    entity_id: &str,
    body: &Json,
    last_delta: Option<&Json>,
) -> usize {
    let mut segments: Vec<Segment> = Vec::new();

    // 1) scene
    if let Some(content) = scene_line(state) {
        segments.push(Segment {
            line: format!("scene：{content}"),
            fields: vec![("scene".to_string(), content)],
            sources: vec!["variables.scene(read_only)".to_string()],
        });
    }

    // 2) relationships
    if let Some(content) = relationship_line(state, entity_id) {
        segments.push(Segment {
            line: format!("relationships：{content}"),
            fields: vec![("relationships".to_string(), content)],
            sources: vec!["world.relationships(read_only)".to_string()],
        });
    }

    // 3) garments / 4) body_topology（复用 S4 渲染）
    let mut lore_scratch = StateSlice::default();
    lore_gate::append_lore_slice(&mut lore_scratch, state, entity_id);
    if let Some(content) = lore_scratch.fields.get("garments") {
        segments.push(Segment {
            line: format!("garments：{content}"),
            fields: vec![("garments".to_string(), content.clone())],
            sources: vec!["world.entities.garments(read_only)".to_string()],
        });
    }
    if let Some(content) = lore_scratch.fields.get("body_topology") {
        segments.push(Segment {
            line: format!("body_topology：{content}"),
            fields: vec![("body_topology".to_string(), content.clone())],
            sources: vec!["world.entities.body_topology(read_only)".to_string()],
        });
    }

    // 5) body（复用 S3 渲染）
    let mut body_scratch = StateSlice::default();
    perception::append_body_slice(&mut body_scratch, body);
    if let Some(line) = body_scratch.text.lines().next() {
        let mut fields = Vec::new();
        for key in ["body_readout", "body_labels"] {
            if let Some(value) = body_scratch.fields.get(key) {
                fields.push((key.to_string(), value.clone()));
            }
        }
        segments.push(Segment {
            line: line.to_string(),
            fields,
            sources: vec!["sim.body_readout(read_only)".to_string()],
        });
    }

    // 6) Δ（统一本轮变化行；无变化整行不出）
    let parsed_delta = last_delta.map(TurnDelta::from_json);
    if let Some(delta) = &parsed_delta {
        if let Some(line) = delta.render_delta_line() {
            segments.push(Segment {
                line: line.clone(),
                fields: vec![("turn_delta".to_string(), line)],
                sources: vec!["sim.last_delta(read_only)".to_string()],
            });
        }
    }

    // 7) events（最近事件，已去重）
    if let Some(delta) = &parsed_delta {
        if let Some(line) = delta.render_events_line() {
            let content = line
                .strip_prefix("events：")
                .unwrap_or(line.as_str())
                .to_string();
            segments.push(Segment {
                line,
                fields: vec![("events".to_string(), content)],
                sources: vec!["world.events(read_only)".to_string()],
            });
        }
    }

    // 预算：逐段按优先级尝试加入；超预算的段丢弃并计数，不静默。
    let mut total_chars = slice.text.chars().count();
    let mut dropped: usize = 0;
    let mut accepted: Vec<Segment> = Vec::new();
    for segment in segments {
        let added = 1 + segment.line.chars().count();
        if total_chars + added <= SLICE_BUDGET_CHARS {
            total_chars += added;
            accepted.push(segment);
        } else {
            dropped += 1;
        }
    }
    // 截断标记本身也占预算：优先挤掉已接收的最低优先级段，直到放得下。
    if dropped > 0 {
        loop {
            let marker = format!("…（已截断 {dropped} 段）");
            if total_chars + 1 + marker.chars().count() <= SLICE_BUDGET_CHARS || accepted.is_empty()
            {
                break;
            }
            if let Some(removed) = accepted.pop() {
                total_chars -= 1 + removed.line.chars().count();
                dropped += 1;
            }
        }
    }
    for segment in &accepted {
        push_segment_text(slice, segment);
    }
    if dropped > 0 {
        slice
            .fields
            .insert("slice_truncated".to_string(), dropped.to_string());
        if !slice.text.trim().is_empty() {
            slice.text.push('\n');
        }
        slice.text.push_str(&format!("…（已截断 {dropped} 段）"));
    }
    dropped
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 感知与信息隔离：`PerceptionFilter` / `PlayerView`（事件发生 ≠ 玩家知道；隐藏事件不进玩家视角切片）。
//!
//! `PlayerView` 可转成 M4 `world_narrate::StateSlice`（复用其类型，不重写 M4）；只暴露玩家可见字段，
//! 不导出全局隐藏事实、裸匹配分数或隐藏事件 id。
#![forbid(unsafe_code)]

use crate::error::RuleError;
use std::collections::{BTreeMap, BTreeSet};
use world_core::{Json, WorldState};
use world_narrate::StateSlice;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerceptionFilter {
    pub player_id: String,
    pub location: Option<String>,
    pub companions: BTreeSet<String>,
    pub factions: BTreeSet<String>,
    pub channels: BTreeSet<String>,
    /// 已通过传闻/渠道获知的事件 id（获知后补出的事件与事件日志逐字段一致）。
    pub known_event_ids: BTreeSet<String>,
    pub max_events: usize,
}

impl Default for PerceptionFilter {
    fn default() -> Self {
        Self {
            player_id: "player".to_string(),
            location: None,
            companions: BTreeSet::new(),
            factions: BTreeSet::new(),
            channels: BTreeSet::new(),
            known_event_ids: BTreeSet::new(),
            max_events: 64,
        }
    }
}

impl PerceptionFilter {
    pub fn new(location: Option<&str>) -> Self {
        Self {
            location: location.map(str::to_string),
            ..Self::default()
        }
    }

    pub fn with_companion(mut self, entity_id: &str) -> Self {
        self.companions.insert(entity_id.to_string());
        self
    }

    pub fn with_channel(mut self, channel: &str) -> Self {
        self.channels.insert(channel.to_string());
        self
    }

    pub fn is_visible(&self, event: &Json) -> bool {
        let Some(event_id) = event.get("event_id").and_then(Json::as_str) else {
            return false;
        };
        if self.known_event_ids.contains(event_id) {
            return true;
        }
        // SystemEvent 包装：按内层 visibility 判定（player 才可见）。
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
            "player" => true,
            "public" => {
                let event_loc = event.get("location").and_then(Json::as_str);
                let loc_match = match (event_loc, self.location.as_deref()) {
                    (Some(a), Some(b)) => a == b,
                    _ => false,
                };
                let channel = event.get("channel").and_then(Json::as_str).unwrap_or("");
                loc_match || channel == "broadcast" || self.channels.contains("broadcast")
            }
            "private" => {
                let has_player = |key: &str| {
                    event.get(key).and_then(Json::as_array).is_some_and(|arr| {
                        arr.iter()
                            .filter_map(Json::as_str)
                            .any(|id| id == self.player_id || self.companions.contains(id))
                    })
                };
                has_player("participants") || has_player("witnesses")
            }
            "character" => false,
            _ => false,
        }
    }
}

/// 玩家视角切片（只包含可见事件/同地点实体/系统通知）。
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerView {
    pub world_id: String,
    pub rev: u64,
    pub tick: u64,
    pub clock_minutes: u64,
    pub time_text: String,
    pub location: Option<String>,
    /// 玩家可见天气（来自 `variables.world.weather`；世界卡初始状态会写入）。
    pub weather: Option<String>,
    pub visible_events: Vec<Json>,
    pub visible_entities: Vec<Json>,
    pub system_events: Vec<Json>,
    pub relationship_stages: BTreeMap<String, String>,
    pub fields: BTreeMap<String, String>,
    pub text: String,
    pub source_fields: Vec<String>,
    /// M3.2-S3：玩家**自身**体感读数（`body_reflex::BodyReadout::to_json`）。
    /// 只读派生量：不是世界事实，LLM 只能读、不能写（`world-patch` 无此路径）。
    pub body: Option<Json>,
}

impl PlayerView {
    pub fn visible_event_ids(&self) -> Vec<String> {
        self.visible_events
            .iter()
            .filter_map(|e| e.get("event_id").and_then(Json::as_str))
            .map(str::to_string)
            .collect()
    }

    pub fn visible_event_count(&self) -> usize {
        self.visible_events
            .iter()
            .filter(|e| e.get("system_event").is_none())
            .count()
    }

    /// 转成 M4 `StateSlice`（复用其类型与字段约定；隐藏事件不在其中）。
    pub fn to_state_slice(&self) -> StateSlice {
        StateSlice {
            text: self.text.clone(),
            fields: self.fields.clone(),
            source_fields: self.source_fields.clone(),
        }
    }

    /// 供 `StateSlice::from_json` 反序列化的 JSON（字段/来源/Slice 文本）。
    pub fn to_json(&self) -> Json {
        let fields = self
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), Json::from(v.clone())))
            .collect();
        Json::object(vec![
            ("world_id", Json::from(self.world_id.clone())),
            ("rev", Json::from(self.rev)),
            ("tick", Json::from(self.tick)),
            ("clock_minutes", Json::from(self.clock_minutes)),
            ("time", Json::from(self.time_text.clone())),
            (
                "location",
                self.location
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            (
                "weather",
                self.weather
                    .as_ref()
                    .map_or(Json::Null, |v| Json::from(v.clone())),
            ),
            ("fields", Json::Object(fields)),
            ("text", Json::from(self.text.clone())),
            (
                "source_fields",
                Json::Array(self.source_fields.iter().cloned().map(Json::from).collect()),
            ),
            ("visible_events", Json::Array(self.visible_events.clone())),
            (
                "visible_entities",
                Json::Array(self.visible_entities.clone()),
            ),
            ("system_events", Json::Array(self.system_events.clone())),
            ("body", self.body.clone().unwrap_or(Json::Null)),
        ])
    }
}

/// 体感读数的粗粒度标签（只给标签，不给神经元级细节）。
///
/// 阈值与 `world-sim::body_reflex::BodyReadout::labels` 同口径（S3 校准：≥45 强、20–44 中）。
pub fn body_labels(body: &Json) -> Vec<String> {
    const ITEMS: [(&str, &str, &str); 9] = [
        ("touch", "触觉", "触觉"),
        ("heat", "热感", "热感"),
        ("arousal", "唤起", "唤起"),
        ("inhibition", "抑制", "抑制"),
        ("recovery", "恢复", "恢复"),
        ("pain", "疼痛", "疼痛"),
        ("itch", "刺痒", "刺痒"),
        ("constraint", "约束", "约束"),
        ("reflex", "反射", "反射"),
    ];
    let mut out = Vec::new();
    for (key, strong, medium) in ITEMS {
        let value = body.get(key).and_then(Json::as_i64).unwrap_or(0);
        if value >= 45 {
            out.push(format!("{strong}强"));
        } else if value >= 20 {
            out.push(format!("{medium}中"));
        }
    }
    if let Some(flags) = body.get("flags").and_then(Json::as_object) {
        if flags.get("tremor").and_then(Json::as_bool).unwrap_or(false) {
            out.push("发抖".to_string());
        }
        if flags
            .get("holding_breath")
            .and_then(Json::as_bool)
            .unwrap_or(false)
        {
            out.push("屏息".to_string());
        }
        if flags
            .get("garment_strain")
            .and_then(Json::as_bool)
            .unwrap_or(false)
        {
            out.push("衣料绷紧".to_string());
        }
    }
    out
}

/// 把体感读数写进状态切片：`fields.body_readout` / `fields.body_labels` + 文本里的 `body` 行。
///
/// 口径（设计稿 §11.67 二）：切片只给**粗粒度标签 + 数值**；读数进 `<world_state>` 只读区，
/// 不出现在 `<world_effects>` 可写路径上。
pub fn append_body_slice(slice: &mut StateSlice, body: &Json) {
    let labels = body_labels(body);
    let numbers = [
        "touch",
        "heat",
        "arousal",
        "inhibition",
        "recovery",
        "pain",
        "itch",
        "constraint",
        "reflex",
    ]
    .iter()
    .filter_map(|key| {
        body.get(key)
            .and_then(Json::as_i64)
            .map(|v| format!("{key}={v}"))
    })
    .collect::<Vec<_>>()
    .join(",");
    if numbers.is_empty() {
        return;
    }
    let label_text = if labels.is_empty() {
        "无显著体感".to_string()
    } else {
        labels.join("、")
    };
    slice
        .fields
        .insert("body_readout".to_string(), numbers.clone());
    slice
        .fields
        .insert("body_labels".to_string(), label_text.clone());
    slice
        .source_fields
        .push("sim.body_readout(read_only)".to_string());
    if !slice.text.trim().is_empty() {
        slice.text.push('\n');
    }
    slice
        .text
        .push_str(&format!("body：{label_text}（{numbers}）"));
}

fn entity_location(entity: &Json) -> Option<String> {
    entity
        .get("dynamic_state")
        .and_then(|d| d.get("location"))
        .and_then(Json::as_str)
        .map(str::to_string)
}

fn entity_summary(entity_id: &str, entity: &Json) -> Json {
    let name = entity
        .get("identity")
        .and_then(|i| i.get("name"))
        .and_then(Json::as_str)
        .unwrap_or("未命名");
    let role = entity
        .get("role_type")
        .and_then(Json::as_str)
        .unwrap_or("npc");
    let location = entity_location(entity);
    let mut obj = BTreeMap::new();
    obj.insert("entity_id".to_string(), Json::from(entity_id.to_string()));
    obj.insert("name".to_string(), Json::from(name.to_string()));
    obj.insert("role_type".to_string(), Json::from(role.to_string()));
    if let Some(loc) = location {
        obj.insert("location".to_string(), Json::from(loc));
    }
    Json::Object(obj)
}

/// 构建玩家视角切片：只纳入可见事件、同地点实体、玩家自身关系格位与可见 SystemEvent。
pub fn build_player_view(
    state: &WorldState,
    system_events: &[Json],
    filter: &PerceptionFilter,
) -> PlayerView {
    build_player_view_with_body(state, system_events, filter, None)
}

/// 与 `build_player_view` 相同，额外带上玩家自身**体感读数**（`body_readout` 的 JSON）。
///
/// 读数只读：进 `fields` / `text` / `body`，不进任何可写路径；None 时行为与旧接口完全一致。
pub fn build_player_view_with_body(
    state: &WorldState,
    system_events: &[Json],
    filter: &PerceptionFilter,
    body: Option<&Json>,
) -> PlayerView {
    let location = filter.location.clone().or_else(|| {
        state
            .variables
            .get("world")
            .and_then(|w| w.get("location"))
            .and_then(Json::as_str)
            .map(str::to_string)
    });
    let weather = state
        .variables
        .get("world")
        .and_then(|w| w.get("weather"))
        .and_then(Json::as_str)
        .map(str::to_string);
    let time_text = state
        .variables
        .get("world")
        .and_then(|w| w.get("time"))
        .and_then(Json::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            world_core::state::epoch_to_iso8601(state.clock_minutes.saturating_mul(60)).to_string()
        });

    let mut visible_events: Vec<Json> = Vec::new();
    for event in &state.events {
        if filter.is_visible(event) {
            if let Some(sys) = event.get("system_event") {
                if let Some(event_id) = sys.get("event_id").and_then(Json::as_str) {
                    if visible_events.iter().any(|e| {
                        e.get("system_event")
                            .and_then(|s| s.get("event_id"))
                            .and_then(Json::as_str)
                            == Some(event_id)
                    }) {
                        continue;
                    }
                }
            }
            visible_events.push(event.clone());
        }
    }
    // 独立的 SystemEvent（尚未写入 state.events 的新事件）按 visibility=player 纳入。
    for sys in system_events {
        if sys.get("visibility").and_then(Json::as_str) != Some("player") {
            continue;
        }
        let Some(event_id) = sys.get("event_id").and_then(Json::as_str) else {
            continue;
        };
        if visible_events.iter().any(|e| {
            e.get("system_event")
                .and_then(|s| s.get("event_id"))
                .and_then(Json::as_str)
                == Some(event_id)
        }) {
            continue;
        }
        visible_events.push(sys.clone());
    }
    if filter.max_events > 0 && visible_events.len() > filter.max_events {
        let start = visible_events.len() - filter.max_events;
        visible_events = visible_events[start..].to_vec();
    }

    let mut visible_entities: Vec<Json> = Vec::new();
    let mut visible_entity_ids: BTreeSet<String> = BTreeSet::new();
    visible_entity_ids.insert(filter.player_id.clone());
    for (entity_id, entity) in &state.entities {
        if entity_id == &filter.player_id
            || (location.is_some() && entity_location(entity) == location)
        {
            visible_entity_ids.insert(entity_id.clone());
            visible_entities.push(entity_summary(entity_id, entity));
        }
    }

    let mut system_visible: Vec<Json> = Vec::new();
    for event in &visible_events {
        if let Some(sys) = event.get("system_event") {
            system_visible.push(sys.clone());
        } else if event.get("kind").and_then(Json::as_str) == Some("system_event") {
            system_visible.push(event.clone());
        }
    }
    for sys in system_events {
        if sys.get("visibility").and_then(Json::as_str) == Some("player") {
            let id = sys.get("event_id").and_then(Json::as_str).unwrap_or("");
            if !system_visible
                .iter()
                .any(|s| s.get("event_id").and_then(Json::as_str) == Some(id))
            {
                system_visible.push(sys.clone());
            }
        }
    }

    let mut relationship_stages = BTreeMap::new();
    for (key, rel) in &state.relationships {
        let from = rel.get("from_id").and_then(Json::as_str).unwrap_or("");
        let to = rel.get("to_id").and_then(Json::as_str).unwrap_or("");
        if from == filter.player_id || to == filter.player_id {
            let stage = rel
                .get("stage")
                .map(|s| match s {
                    Json::String(text) => text.clone(),
                    other => other.to_json_string(),
                })
                .unwrap_or_else(|| "0".to_string());
            relationship_stages.insert(key.clone(), stage);
        }
    }

    // 核心角色粗粒度情绪标签：只暴露当前可见实体（玩家+同地点）的标签，不含原始神经元/256 维/膜电位/权重。
    let mut emotion_tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(tags_obj) = state
        .variables
        .get("sim")
        .and_then(|s| s.get("core_emotion_tags"))
        .and_then(Json::as_object)
    {
        for entity_id in &visible_entity_ids {
            if let Some(Json::Array(items)) = tags_obj.get(entity_id) {
                let tags: Vec<String> = items
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::to_string)
                    .collect();
                if !tags.is_empty() {
                    emotion_tags.insert(entity_id.clone(), tags);
                }
            }
        }
    }

    let mut fields = BTreeMap::new();
    fields.insert("time".to_string(), time_text.clone());
    if let Some(loc) = &location {
        fields.insert("location".to_string(), loc.clone());
    }
    if !relationship_stages.is_empty() {
        fields.insert(
            "relationship_stage".to_string(),
            relationship_stages
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(","),
        );
    }
    fields.insert(
        "visible_event_count".to_string(),
        visible_events
            .iter()
            .filter(|e| e.get("system_event").is_none())
            .count()
            .to_string(),
    );
    let mut source_fields = vec!["variables.world.time".to_string()];
    if location.is_some() {
        source_fields.push("variables.world.location".to_string());
    }
    if !relationship_stages.is_empty() {
        source_fields.push("relationships[player].stage".to_string());
    }
    source_fields.push("events(visible_only)".to_string());
    if !emotion_tags.is_empty() {
        let joined = emotion_tags
            .iter()
            .map(|(k, v)| format!("{k}={}", v.join("/")))
            .collect::<Vec<_>>()
            .join(",");
        fields.insert("emotion_tags".to_string(), joined);
        source_fields.push("variables.sim.core_emotion_tags(visible_only)".to_string());
    }
    if !system_visible.is_empty() {
        fields.insert(
            "system_notifications".to_string(),
            system_visible
                .iter()
                .filter_map(|s| s.get("title").and_then(Json::as_str))
                .collect::<Vec<_>>()
                .join("；"),
        );
        source_fields.push("system_events(visibility=player)".to_string());
    }
    let mut lines = vec![format!("time：{time_text}")];
    if let Some(loc) = &location {
        lines.push(format!("location：{loc}"));
    }
    for (k, v) in &relationship_stages {
        lines.push(format!("relationship_stage[{k}]：{v}"));
    }
    lines.push(format!(
        "visible_event_count：{}",
        fields
            .get("visible_event_count")
            .cloned()
            .unwrap_or_default()
    ));
    if let Some(note) = fields.get("system_notifications") {
        lines.push(format!("system_notifications：{note}"));
    }
    if let Some(tags) = fields.get("emotion_tags") {
        lines.push(format!("emotion_tags：{tags}"));
    }
    // M3.2-S3：玩家自身体感读数（只读，粗粒度标签 + 数值）。
    if let Some(readout) = body {
        let mut body_slice = StateSlice {
            text: String::new(),
            fields: BTreeMap::new(),
            source_fields: Vec::new(),
        };
        append_body_slice(&mut body_slice, readout);
        if let Some(line) = body_slice.text.split('\n').next_back() {
            if !line.trim().is_empty() {
                lines.push(line.to_string());
            }
        }
        for (key, value) in body_slice.fields {
            fields.insert(key, value);
        }
        source_fields.extend(body_slice.source_fields);
    }
    let text = lines.join("\n");

    PlayerView {
        world_id: state.world_id.clone(),
        rev: state.rev,
        tick: state.tick,
        clock_minutes: state.clock_minutes,
        time_text,
        location,
        weather,
        visible_events,
        visible_entities,
        system_events: system_visible,
        relationship_stages,
        fields,
        text,
        source_fields,
        body: body.cloned(),
    }
}

/// 通过传闻/渠道获知一个事件：把 event_id 记入 filter，并返回与事件日志逐字段一致的事件副本。
pub fn learn_event_from_log(
    state: &WorldState,
    filter: &mut PerceptionFilter,
    event_id: &str,
    channel: &str,
) -> Result<Json, RuleError> {
    let Some(entry) = state
        .events
        .iter()
        .find(|e| {
            e.get("event_id").and_then(Json::as_str) == Some(event_id)
                || e.get("system_event")
                    .and_then(|s| s.get("event_id"))
                    .and_then(Json::as_str)
                    == Some(event_id)
        })
        .cloned()
    else {
        return Err(RuleError::validation(format!(
            "事件日志中不存在 event_id={event_id}"
        )));
    };
    if channel.trim().is_empty() {
        return Err(RuleError::validation("获知渠道不能为空"));
    }
    let canonical_id = entry
        .get("event_id")
        .and_then(Json::as_str)
        .unwrap_or(event_id)
        .to_string();
    filter.known_event_ids.insert(canonical_id);
    Ok(entry)
}

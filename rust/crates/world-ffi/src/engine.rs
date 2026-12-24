// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜（Weilan / ZG Kernel）第一方代码
//! 手写 FFI 引擎：所有写入经 Rust 内核与 world-store 事务；JNI 层只做参数转发。
#![deny(unsafe_op_in_unsafe_fn)]

use crate::{ErrorDetail, FfiError, FfiSystemEvent};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use world_card::{decode_base64, encode_base64};
use world_character::{Persona, PersonaSnapshot};
use world_core::json::parse_str;
use world_core::{
    ChatMessage, ConnectionProfile, Json, MessageRole, PromptProfile, WorldState, now_iso8601,
};
use world_narrate::transport::CancelFlag;
use world_narrate::{CardStatic, MockLlmBackend, TurnContext};
use world_rules::{PerceptionFilter, build_player_view_with_body};
use world_store::{SaveStore, Store};
use world_theme::{ThemePack, ThemeRegistry};

#[derive(Debug, Clone, Default)]
struct SessionMeta {
    session_id: String,
    world_id: String,
    save_id: String,
    epoch: u64,
    title: String,
    card_id: String,
    card_kind: String,
    persona_id: String,
    lorebooks: Vec<String>,
    sim_enabled: bool,
    system_enabled: bool,
    map_enabled: bool,
    profile_id: Option<String>,
    prompt_profile_id: Option<String>,
    theme_id: Option<String>,
    parent_session_id: Option<String>,
    parent_world_id: Option<String>,
    checkpoint_message_id: Option<String>,
    acked_events: Vec<String>,
    subscribers: Vec<String>,
    created_at: String,
}

impl SessionMeta {
    fn to_json(&self) -> Json {
        let mut o = BTreeMap::new();
        o.insert("session_id".into(), Json::from(self.session_id.clone()));
        o.insert("world_id".into(), Json::from(self.world_id.clone()));
        o.insert("save_id".into(), Json::from(self.save_id.clone()));
        o.insert("epoch".into(), Json::from(self.epoch));
        o.insert("title".into(), Json::from(self.title.clone()));
        o.insert("card_id".into(), Json::from(self.card_id.clone()));
        o.insert("card_kind".into(), Json::from(self.card_kind.clone()));
        o.insert("persona_id".into(), Json::from(self.persona_id.clone()));
        o.insert(
            "lorebooks".into(),
            Json::Array(self.lorebooks.iter().cloned().map(Json::from).collect()),
        );
        o.insert("sim_enabled".into(), Json::from(self.sim_enabled));
        o.insert("system_enabled".into(), Json::from(self.system_enabled));
        o.insert("map_enabled".into(), Json::from(self.map_enabled));
        if let Some(v) = &self.profile_id {
            o.insert("profile_id".into(), Json::from(v.clone()));
        }
        if let Some(v) = &self.prompt_profile_id {
            o.insert("prompt_profile_id".into(), Json::from(v.clone()));
        }
        if let Some(v) = &self.theme_id {
            o.insert("theme_id".into(), Json::from(v.clone()));
        }
        if let Some(v) = &self.parent_session_id {
            o.insert("parent_session_id".into(), Json::from(v.clone()));
        }
        if let Some(v) = &self.parent_world_id {
            o.insert("parent_world_id".into(), Json::from(v.clone()));
        }
        if let Some(v) = &self.checkpoint_message_id {
            o.insert("checkpoint_message_id".into(), Json::from(v.clone()));
        }
        o.insert(
            "acked_events".into(),
            Json::Array(self.acked_events.iter().cloned().map(Json::from).collect()),
        );
        o.insert(
            "subscribers".into(),
            Json::Array(self.subscribers.iter().cloned().map(Json::from).collect()),
        );
        o.insert("created_at".into(), Json::from(self.created_at.clone()));
        Json::Object(o)
    }

    fn from_json(v: &Json) -> Option<Self> {
        let o = v.as_object()?;
        let s = |k: &str| o.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        let list = |k: &str| {
            o.get(k)
                .and_then(Json::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Json::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        Some(Self {
            session_id: s("session_id"),
            world_id: s("world_id"),
            save_id: s("save_id"),
            epoch: o.get("epoch").and_then(Json::as_u64).unwrap_or(1),
            title: s("title"),
            card_id: s("card_id"),
            card_kind: s("card_kind"),
            persona_id: s("persona_id"),
            lorebooks: list("lorebooks"),
            sim_enabled: o
                .get("sim_enabled")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            system_enabled: o
                .get("system_enabled")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            map_enabled: o
                .get("map_enabled")
                .and_then(Json::as_bool)
                .unwrap_or(false),
            profile_id: o
                .get("profile_id")
                .and_then(Json::as_str)
                .map(str::to_string),
            prompt_profile_id: o
                .get("prompt_profile_id")
                .and_then(Json::as_str)
                .map(str::to_string),
            theme_id: o.get("theme_id").and_then(Json::as_str).map(str::to_string),
            parent_session_id: o
                .get("parent_session_id")
                .and_then(Json::as_str)
                .map(str::to_string),
            parent_world_id: o
                .get("parent_world_id")
                .and_then(Json::as_str)
                .map(str::to_string),
            checkpoint_message_id: o
                .get("checkpoint_message_id")
                .and_then(Json::as_str)
                .map(str::to_string),
            acked_events: list("acked_events"),
            subscribers: list("subscribers"),
            created_at: s("created_at"),
        })
    }
}

#[derive(Debug, Clone)]
struct BranchRecord {
    branch_id: String,
    session_id: String,
    world_id: String,
    parent_session_id: String,
    parent_world_id: String,
    message_id: String,
    kind: String,
    created_at: String,
}

impl BranchRecord {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("branch_id", Json::from(self.branch_id.clone())),
            ("session_id", Json::from(self.session_id.clone())),
            ("world_id", Json::from(self.world_id.clone())),
            (
                "parent_session_id",
                Json::from(self.parent_session_id.clone()),
            ),
            ("parent_world_id", Json::from(self.parent_world_id.clone())),
            ("message_id", Json::from(self.message_id.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("created_at", Json::from(self.created_at.clone())),
        ])
    }

    fn from_json(v: &Json) -> Option<Self> {
        let o = v.as_object()?;
        let s = |k: &str| o.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        Some(Self {
            branch_id: s("branch_id"),
            session_id: s("session_id"),
            world_id: s("world_id"),
            parent_session_id: s("parent_session_id"),
            parent_world_id: s("parent_world_id"),
            message_id: s("message_id"),
            kind: s("kind"),
            created_at: s("created_at"),
        })
    }
}

pub struct Engine {
    root: PathBuf,
    sessions: BTreeMap<String, SessionMeta>,
    branches: Vec<BranchRecord>,
    current: Option<String>,
    active_theme: Option<String>,
}

fn verr(code: &str, message: impl Into<String>) -> FfiError {
    FfiError::Validation(ErrorDetail {
        code: code.to_string(),
        message: message.into(),
        path: None,
    })
}
/// M3.2-S4：对候选文本跑统一规则门控（S3 体感 + 衣物 + 解剖几何 + 可见性）。
fn lore_gate_for_save(
    save: &world_store::SaveStore,
    text: &str,
) -> Option<world_rules::LoreGateReport> {
    let rec = save.load_state().ok()??;
    let body = world_sim::load_sim_state(save)
        .ok()
        .flatten()
        .map(|sim| sim.body_readout.to_json())
        .unwrap_or_else(|| Json::object(vec![]));
    Some(world_rules::gate_candidate(
        &rec.state, "player", &body, text,
    ))
}

/// 冲突回执：稳定错误码 `LORE_CONFLICT` + 冲突码列表 + 每条冲突说明（可重试，不落库）。
fn lore_conflict_err(report: &world_rules::LoreGateReport, prefix: &str) -> FfiError {
    let codes = report.codes().join(", ");
    let detail = report
        .conflicts
        .iter()
        .map(|c| format!("{}（{}）：{}", c.code, c.entry, c.message))
        .collect::<Vec<_>>()
        .join("；");
    verr("LORE_CONFLICT", format!("{prefix}（{codes}）：{detail}"))
}

/// M3.2-S5：commit_turn 落库前后抓真实快照，算本轮 Δ 并存进 `sim_state.last_delta`（只读派生量）。
fn record_turn_delta(
    save: &mut world_store::SaveStore,
    before_state: Option<&world_core::WorldState>,
    before_body: Option<&Json>,
) {
    let (Some(before_state), Some(before_body)) = (before_state, before_body) else {
        return;
    };
    let Ok(Some(after_rec)) = save.load_state() else {
        return;
    };
    let Ok(Some(mut sim)) = world_sim::load_sim_state(save) else {
        return;
    };
    let delta = world_rules::turn_delta::TurnDelta::compute(
        before_state,
        before_body,
        &after_rec.state,
        &sim.body_readout.to_json(),
    );
    sim.last_delta = Some(delta.to_json());
    if let Ok(tx) = save.begin() {
        let saved = tx.save_sim_state(
            &sim.world_id,
            sim.ticks_simulated,
            &sim.to_json().to_json_string(),
        );
        if saved.is_ok() {
            let _ = tx.commit();
        }
    }
}

fn opt_str<'a>(req: &'a Json, key: &str) -> Option<&'a str> {
    req.get(key).and_then(Json::as_str)
}
fn req_str<'a>(req: &'a Json, key: &str) -> Result<&'a str, FfiError> {
    opt_str(req, key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| verr("MISSING_FIELD", format!("缺少字段：{key}")))
}
fn safe_id(id: &str) -> Result<(), FfiError> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(verr("INVALID_ID", "标识只允许字母数字、- 与 _（≤64）"));
    }
    Ok(())
}
fn store_err(err: world_store::StoreError) -> FfiError {
    let text = err.to_string();
    if text.contains("不存在") || text.contains("找不到") {
        FfiError::NotFound("对象不存在".into())
    } else if text.contains("冲突") || text.contains("已存在") || text.contains("已提交") {
        FfiError::Conflict("状态冲突".into())
    } else if text.contains("校验") || text.contains("非法") || text.contains("禁止") {
        verr("STORE_VALIDATION", "输入校验失败")
    } else {
        FfiError::Io("本地存储读写失败".into())
    }
}
fn card_err(err: world_card::CardError) -> FfiError {
    match err {
        world_card::CardError::UnsupportedFormat { kind, reason } => {
            FfiError::UnsupportedFormat { kind, reason }
        }
        world_card::CardError::Conflict(_) => FfiError::Conflict("导入冲突".into()),
        world_card::CardError::Io(_) => FfiError::Io("导入读写失败".into()),
        world_card::CardError::Validation(_) => verr("IMPORT_VALIDATION", "导入校验失败"),
    }
}
fn narrate_err(err: world_narrate::NarrateError) -> FfiError {
    match err {
        world_narrate::NarrateError::NotFound(_) => FfiError::NotFound("对象不存在".into()),
        world_narrate::NarrateError::Conflict { .. } => FfiError::Conflict("状态已变化".into()),
        world_narrate::NarrateError::Busy(_) => FfiError::Busy,
        world_narrate::NarrateError::EpochMismatch { expected, actual } => {
            FfiError::EpochMismatch { expected, actual }
        }
        world_narrate::NarrateError::Validation { code, message } => {
            FfiError::Validation(crate::ErrorDetail {
                code: code.to_string(),
                message,
                path: None,
            })
        }
        world_narrate::NarrateError::Store(_) => FfiError::Io("本地存储读写失败".into()),
        world_narrate::NarrateError::Llm(_) => verr("NARRATE", "模型调用失败"),
    }
}
fn patch_err(err: world_patch::PatchError) -> FfiError {
    let text = err.to_string();
    if text.contains("不存在") {
        FfiError::NotFound("对象不存在".into())
    } else if text.contains("冲突") || text.contains("已提交") || text.contains("rev") {
        FfiError::Conflict("状态已变化，请刷新后重试".into())
    } else {
        verr("PATCH", "提交校验失败")
    }
}

/// M3.2-S3b：给世界种入玩家实体与默认生理档案（`entities["player"].dynamic_state.physiology`）。
///
/// 口径：
/// - 只在玩家实体缺失（新世界 / S3b 之前的旧会话回填）时种入，不覆盖已有 `player` 实体；
/// - 生理档案取 `world_rules::PhysiologyState::default()`（普通成人基线），之后只由
///   `sim_tick` → `world_rules::physiology::update_physiology` 推进；
/// - LLM 写不进来：`world-patch` 注册表的实体字段白名单只有 `location/health/mood/status`，
///   `physiology` 不在可写路径里（`world-rules/tests/body_slice.rs` 断言拒绝）。
fn ensure_player_physiology(world: &mut WorldState) -> bool {
    if world.entities.contains_key("player") {
        return false;
    }
    let location = world
        .variables
        .get("world")
        .and_then(|w| w.get("location"))
        .and_then(Json::as_str)
        .filter(|text| !text.trim().is_empty())
        .unwrap_or("起点")
        .to_string();
    let physiology = world_rules::PhysiologyState::default().to_json();
    let entity = Json::object(vec![
        ("entity_id", Json::from("player".to_string())),
        ("role_type", Json::from("player".to_string())),
        (
            "identity",
            Json::object(vec![("name", Json::from("玩家".to_string()))]),
        ),
        (
            "dynamic_state",
            Json::object(vec![
                ("location", Json::from(location)),
                ("physiology", physiology),
            ]),
        ),
    ]);
    world.entities.insert("player".to_string(), entity);
    true
}

/// V02-FIX-03：世界页最小只读可观察区（S6 四缺口 + 最近一次 Δ 行）。
/// 只读世界状态/模拟派生量；不改任何可写路径，不暴露隐藏字段。
fn build_s6_observability(state: &WorldState, sim: Option<&world_sim::SimState>) -> Json {
    let physiology = world_sim::player_physiology(state);
    let fluid_budget = physiology
        .as_ref()
        .and_then(|p| p.get("fluid_budget"))
        .and_then(Json::as_i64);

    let mut relationships = Vec::new();
    for (key, rel) in &state.relationships {
        let from = rel.get("from_id").and_then(Json::as_str).unwrap_or("");
        let to = rel.get("to_id").and_then(Json::as_str).unwrap_or("");
        if from != "player" && to != "player" {
            continue;
        }
        let mut quality_obj = BTreeMap::new();
        if let Some(quality) = rel.get("quality").and_then(Json::as_object) {
            for field in ["trust", "intimacy", "power_gap", "dependence", "conflict"] {
                let value = quality
                    .get(field)
                    .and_then(Json::as_i64)
                    .map(Json::from)
                    .unwrap_or(Json::Null);
                quality_obj.insert(field.to_string(), value);
            }
        }
        let stage = rel
            .get("stage")
            .map(|v| match v {
                Json::String(s) => s.clone(),
                other => other.to_json_string(),
            })
            .unwrap_or_default();
        relationships.push(Json::object(vec![
            ("relationship_id", Json::from(key.clone())),
            ("stage", Json::from(stage)),
            ("quality", Json::Object(quality_obj)),
        ]));
    }

    let scene_anchor = state
        .variables
        .get("scene_anchor")
        .or_else(|| {
            state
                .variables
                .get("world")
                .and_then(|w| w.get("scene_anchor"))
        })
        .cloned()
        .unwrap_or(Json::Null);

    let mut events_with_ttl = 0u64;
    let mut events_active = 0u64;
    let mut events_expired = 0u64;
    for event in &state.events {
        if event.get("ttl_minutes").and_then(Json::as_u64).is_some() {
            events_with_ttl += 1;
            if world_rules::turn_delta::event_expired(event, state.clock_minutes) {
                events_expired += 1;
            } else {
                events_active += 1;
            }
        }
    }

    let mut species_profiles = Vec::new();
    for (entity_id, entity) in &state.entities {
        let Some(profile) = world_core::SpeciesProfile::from_entity(entity) else {
            continue;
        };
        species_profiles.push(Json::object(vec![
            ("entity_id", Json::from(entity_id.clone())),
            ("cycle_days", Json::from(profile.cycle_days)),
            ("estrus_phase", Json::from(profile.estrus_phase)),
            (
                "reflex_flags",
                Json::Array(profile.reflex_flags.into_iter().map(Json::from).collect()),
            ),
        ]));
        if species_profiles.len() >= 8 {
            break;
        }
    }

    let last_delta_line = sim
        .and_then(|s| s.last_delta.as_ref())
        .map(world_rules::turn_delta::TurnDelta::from_json)
        .and_then(|delta| delta.render_delta_line());

    Json::object(vec![
        (
            "fluid_budget",
            fluid_budget.map(Json::from).unwrap_or(Json::Null),
        ),
        ("relationships", Json::Array(relationships)),
        ("scene_anchor", scene_anchor),
        (
            "event_ttl",
            Json::object(vec![
                ("clock_minutes", Json::from(state.clock_minutes)),
                ("total", Json::from(state.events.len() as u64)),
                ("with_ttl", Json::from(events_with_ttl)),
                ("active", Json::from(events_active)),
                ("expired", Json::from(events_expired)),
            ]),
        ),
        ("species_profiles", Json::Array(species_profiles)),
        (
            "last_delta_line",
            last_delta_line.map(Json::from).unwrap_or(Json::Null),
        ),
    ])
}

impl Engine {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, FfiError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root).map_err(|_| FfiError::Io("无法创建数据目录".into()))?;
        let mut engine = Self {
            root,
            sessions: BTreeMap::new(),
            branches: Vec::new(),
            current: None,
            active_theme: None,
        };
        engine.reload_index();
        Ok(engine)
    }

    fn index_path(&self) -> PathBuf {
        self.root.join("sessions.json")
    }
    fn themes_path(&self) -> PathBuf {
        self.root.join("themes.json")
    }
    fn reload_index(&mut self) {
        self.sessions.clear();
        self.branches.clear();
        self.current = None;
        self.active_theme = None;
        if let Ok(text) = fs::read_to_string(self.index_path()) {
            if let Ok(v) = parse_str(&text) {
                if let Some(sessions) = v.get("sessions").and_then(Json::as_array) {
                    for item in sessions {
                        if let Some(m) = SessionMeta::from_json(item) {
                            self.sessions.insert(m.session_id.clone(), m);
                        }
                    }
                }
                if let Some(branches) = v.get("branches").and_then(Json::as_array) {
                    for item in branches {
                        if let Some(r) = BranchRecord::from_json(item) {
                            self.branches.push(r);
                        }
                    }
                }
                self.current = v.get("current").and_then(Json::as_str).map(str::to_string);
                self.active_theme = v
                    .get("active_theme")
                    .and_then(Json::as_str)
                    .map(str::to_string);
            }
        }
    }
    fn save_index(&self) -> Result<(), FfiError> {
        let mut o = BTreeMap::new();
        o.insert(
            "sessions".into(),
            Json::Array(self.sessions.values().map(SessionMeta::to_json).collect()),
        );
        o.insert(
            "branches".into(),
            Json::Array(self.branches.iter().map(BranchRecord::to_json).collect()),
        );
        if let Some(c) = &self.current {
            o.insert("current".into(), Json::from(c.clone()));
        }
        if let Some(t) = &self.active_theme {
            o.insert("active_theme".into(), Json::from(t.clone()));
        }
        fs::write(self.index_path(), Json::Object(o).to_json_string())
            .map_err(|_| FfiError::Io("写入会话索引失败".into()))
    }
    fn store(&self) -> Result<Store, FfiError> {
        Store::open(&self.root).map_err(store_err)
    }
    fn session(&self, req: &Json) -> Result<SessionMeta, FfiError> {
        let id = opt_str(req, "session_id")
            .or(self.current.as_deref())
            .ok_or_else(|| FfiError::NotFound("未打开任何会话".into()))?;
        self.sessions
            .get(id)
            .cloned()
            .ok_or_else(|| FfiError::NotFound("会话不存在".into()))
    }
    fn check_epoch(&self, s: &SessionMeta, req: &Json) -> Result<(), FfiError> {
        if let Some(ep) = req.get("epoch").and_then(Json::as_u64) {
            if ep != s.epoch {
                return Err(FfiError::EpochMismatch {
                    expected: s.epoch,
                    actual: ep,
                });
            }
        }
        Ok(())
    }
    fn save_of(&self, s: &SessionMeta) -> Result<SaveStore, FfiError> {
        SaveStore::open(&self.root, &s.save_id).map_err(store_err)
    }
    fn session_json(&self, s: &SessionMeta) -> Json {
        Json::object(vec![
            ("session", s.to_json()),
            (
                "branches",
                Json::Array(
                    self.branches
                        .iter()
                        .filter(|b| {
                            b.session_id == s.session_id || b.parent_session_id == s.session_id
                        })
                        .map(BranchRecord::to_json)
                        .collect(),
                ),
            ),
        ])
    }
    fn load_themes(&self) -> ThemeRegistry {
        let mut reg = ThemeRegistry::new();
        if let Ok(text) = fs::read_to_string(self.themes_path()) {
            if let Ok(v) = parse_str(&text) {
                if let Some(arr) = v.as_array() {
                    for item in arr {
                        if let Ok(p) = ThemePack::from_json(item) {
                            let _ = reg.insert(p);
                        }
                    }
                }
            }
        }
        reg
    }
    fn save_themes(&self, reg: &ThemeRegistry) -> Result<(), FfiError> {
        fs::write(self.themes_path(), reg.to_json().to_json_string())
            .map_err(|_| FfiError::Io("写入主题库失败".into()))
    }
    fn prompt_profile(&self, store: &Store, id: Option<&str>) -> Result<PromptProfile, FfiError> {
        if let Some(pid) = id {
            if let Some(p) = store.content().get_prompt_profile(pid).map_err(store_err)? {
                return Ok(p);
            }
        }
        if let Some(p) = store
            .content()
            .get_prompt_profile("default")
            .map_err(store_err)?
        {
            return Ok(p);
        }
        Ok(PromptProfile::new("default"))
    }
    fn connection_profile(
        &self,
        store: &Store,
        id: Option<&str>,
    ) -> Result<ConnectionProfile, FfiError> {
        if let Some(pid) = id {
            if let Some(p) = store
                .content()
                .get_connection_profile(pid)
                .map_err(store_err)?
            {
                return Ok(p);
            }
        }
        let raw = parse_str(
            r#"{"profile_id":"unconfigured","name":"未配置","api_base":"http://127.0.0.1:9/v1","model":"local","context_window":8192}"#,
        )
        .map_err(|_| FfiError::Io("默认连接档案不可用".into()))?;
        ConnectionProfile::from_json(&raw).map_err(|_| FfiError::Io("默认连接档案不可用".into()))
    }
    fn card_static(&self, s: &SessionMeta, save: &SaveStore) -> Result<CardStatic, FfiError> {
        // 角色卡的静态字段以内容库里的当前 payload 为准，保存微调后下一回合即可生效。
        if !s.card_id.is_empty() {
            if let Ok(store) = self.store() {
                if let Ok(detail) = store.content().load_card_detail(&s.card_id) {
                    if let Some(payload) = detail.get("payload") {
                        let normalized = world_character::EntityCard::from_json(payload)
                            .map(|card| card.to_json())
                            .unwrap_or_else(|_| payload.clone());
                        let card = CardStatic::from_imported_card(&normalized);
                        if !card.name.is_empty() {
                            return Ok(card);
                        }
                    }
                }
            }
        }
        let mut name = if s.title.is_empty() {
            "角色".to_string()
        } else {
            s.title.clone()
        };
        if let Ok(Some(state)) = save.load_state() {
            if let Some(card) = state.state.variables.get("card").and_then(Json::as_object) {
                if let Some(n) = card.get("name").and_then(Json::as_str) {
                    if !n.is_empty() {
                        name = n.to_string();
                    }
                }
            }
        }
        CardStatic::from_json(&Json::object(vec![
            (
                "card_id",
                Json::from(if s.card_id.is_empty() {
                    "card-local".to_string()
                } else {
                    s.card_id.clone()
                }),
            ),
            ("name", Json::from(name)),
            ("description", Json::from("")),
        ]))
        .map_err(narrate_err)
    }

    /// 世界书来源：与 query_lore_preview 同一口径；卡未绑定时扫全卡。
    fn lore_sources_for_session(
        &self,
        s: &SessionMeta,
    ) -> Result<Vec<world_lore::LoreSource>, FfiError> {
        let store = self.store()?;
        let mut sources: Vec<world_lore::LoreSource> = Vec::new();
        if s.card_id.is_empty() {
            for card in store.list_cards().map_err(store_err)? {
                for (_, payload) in store.load_lorebooks(&card.card_id).map_err(store_err)? {
                    if let Ok(book) = world_lore::parse_lorebook(&payload) {
                        sources.push(world_lore::LoreSource {
                            card_id: card.card_id.clone(),
                            book,
                        });
                    }
                }
            }
        } else {
            for (_, payload) in store.load_lorebooks(&s.card_id).map_err(store_err)? {
                if let Ok(book) = world_lore::parse_lorebook(&payload) {
                    sources.push(world_lore::LoreSource {
                        card_id: s.card_id.clone(),
                        book,
                    });
                }
            }
        }
        Ok(sources)
    }

    /// 从提示词档案 root extra 读取世界书可配项（V02-FIX-07）：扫描深度 1–20、预算 64–8000 字符。
    fn lore_settings_from_prompt(prompt: &PromptProfile) -> (usize, usize) {
        let budget = prompt
            .extra
            .get("lore_budget_chars")
            .and_then(Json::as_u64)
            .map(|v| v as usize)
            .unwrap_or(1200)
            .clamp(64, 8000);
        let scan = prompt
            .extra
            .get("lore_scan_messages")
            .and_then(Json::as_u64)
            .map(|v| v as usize)
            .unwrap_or(6)
            .clamp(1, world_lore::MAX_SCAN_MESSAGES);
        (budget, scan)
    }

    /// 生成与提示词预览共用的只读上下文：卡片/提示词档案/连接/状态切片/世界书源。
    fn turn_context_for(
        &self,
        s: &SessionMeta,
        save: &SaveStore,
        req: &Json,
    ) -> Result<TurnContext, FfiError> {
        let card = self.card_static(s, save)?;
        let store = self.store()?;
        let prompt = self.prompt_profile(&store, s.prompt_profile_id.as_deref())?;
        let conn = self.connection_profile(&store, s.profile_id.as_deref())?;
        let (lore_budget_chars, lore_scan_messages) = Self::lore_settings_from_prompt(&prompt);
        let mut ctx = TurnContext::new(s.session_id.clone(), s.epoch, card, prompt, conn)
            .with_user_name(opt_str(req, "user_name").unwrap_or("玩家"))
            .with_lore_budget_chars(lore_budget_chars)
            .with_lore_scan_messages(lore_scan_messages)
            .with_lore_sources(self.lore_sources_for_session(s)?)
            .with_retry_bad_effects(false);
        // M3.2-S3/S5：把玩家自身体感读数与统一反馈切片带进 <world_state>（只读，不进 content_hash）。
        if let Ok(Some(rec)) = save.load_state() {
            if let Ok(Some(sim)) = world_sim::load_sim_state(save) {
                let mut slice = world_narrate::StateSlice::from_world_state(&rec.state);
                world_rules::append_feedback_slice(
                    &mut slice,
                    &rec.state,
                    "player",
                    &sim.body_readout.to_json(),
                    sim.last_delta.as_ref(),
                );
                ctx.state_slice = Some(slice);
            }
        }
        Ok(ctx)
    }

    pub fn call(&mut self, method: &str, req: &Json) -> Result<Json, FfiError> {
        match method {
            "get_profile" => Ok(Json::object(vec![
                ("kernel_name", Json::from("微澜内核（ZG Kernel）")),
                ("contract_version", Json::from(crate::FFI_CONTRACT_VERSION)),
                ("storage", Json::from("world-store-sqlite")),
            ])),
            "create_world" => self.create_world(req),
            "open_world" | "load_world" => self.open_world(req),
            "switch_world" => self.switch_world(req),
            "save_world" => {
                self.save_index()?;
                Ok(Json::object(vec![("saved", Json::from(true))]))
            }
            "list_sessions" => Ok(Json::object(vec![
                (
                    "sessions",
                    Json::Array(self.sessions.values().map(SessionMeta::to_json).collect()),
                ),
                (
                    "current",
                    self.current.clone().map(Json::from).unwrap_or(Json::Null),
                ),
            ])),
            "delete_session" => {
                let s = self.session(req)?;
                let save_id = s.save_id.clone();
                self.sessions.remove(&s.session_id);
                if self.current.as_deref() == Some(s.session_id.as_str()) {
                    self.current = None;
                }
                self.save_index()?;
                // M7-PERF-10：删除会话时回收其独占的动态存档，避免 UI 删除故事后留下孤儿 save_s_*.db。
                let mut removed_files = Vec::new();
                let mut cleanup_errors = Vec::new();
                if !self.sessions.values().any(|x| x.save_id == save_id) {
                    if let Ok(store) = self.store() {
                        match store.remove_save_files(&save_id) {
                            Ok(files) => {
                                removed_files =
                                    files.into_iter().map(Json::from).collect::<Vec<_>>();
                            }
                            Err(err) => cleanup_errors.push(Json::from(err.code().to_string())),
                        }
                    }
                }
                Ok(Json::object(vec![
                    ("session_id", Json::from(s.session_id)),
                    ("deleted", Json::from(true)),
                    ("session_save_files_removed", Json::Array(removed_files)),
                    ("session_save_cleanup_errors", Json::Array(cleanup_errors)),
                ]))
            }
            "checkpoint_from_message" => self.checkpoint(req),
            "branch_from_message" => self.branch(req),
            "rollback" => self.rollback(req),
            "begin_turn" => self.begin_turn(req),
            "generate_variant" | "continue_message" => self.generate_variant(req),
            "list_variants" => self.list_variants(req),
            "get_active_draft" => self.get_active_draft(req),
            "commit_turn" => self.commit_turn(req),
            "discard_draft" => self.discard_draft(req),
            "cancel_generation" => self.cancel_generation(req),
            "impersonate_user" => self.impersonate(req),
            "edit_message" => self.edit_message(req),
            "set_message_inclusion" => self.set_message_inclusion(req),
            "delete_message" => self.delete_message(req),
            "list_messages" => self.list_messages(req),
            "get_state_slice" | "get_world_view" => self.get_state_slice(req),
            "catch_up" | "sim_tick" => self.catch_up(req),
            "get_relationship" => self.get_relationship(req),
            "attach_lorebook" => self.attach_lorebook(req),
            "detach_lorebook" => self.detach_lorebook(req),
            "list_personas" => self.list_personas(),
            "upsert_persona" => self.upsert_persona(req),
            "bind_persona" => self.bind_persona(req),
            "recast_persona" => self.recast_persona(req),
            "get_entity_profile" => self.get_entity_profile(req),
            "list_system_events" => self.list_system_events(req),
            "ack_event" => self.ack_event(req),
            "click_system_action" => self.click_system_action(req),
            "subscribe_events" => self.subscribe(req, true),
            "unsubscribe_events" => self.subscribe(req, false),
            "list_connection_profiles" => self.list_connection_profiles(),
            "upsert_connection_profile" => self.upsert_connection_profile(req),
            "delete_connection_profile" => self.delete_connection_profile(req),
            "set_session_profile" => self.set_session_profile(req),
            "get_prompt_profile" => self.get_prompt_profile(req),
            "set_prompt_profile" => self.set_prompt_profile(req),
            "import_package" => self.import_package(req, true),
            "inspect_package" => self.import_package(req, false),
            "export_card" => self.export_card_forge(req),
            "export_lorebook" => self.export_lorebook_forge(req),
            "check_web_vars" => self.check_web_vars_forge(req),
            "import_web_configurator" => self.import_web_configurator_forge(req),
            "remove_card" => self.remove_card(req),
            "list_cards" => self.list_cards(),
            "get_card" => self.get_card(req),
            "update_card" => self.update_card(req),
            "list_lorebooks" => self.list_lorebooks(req),
            "update_lore_entry" => self.update_lore_entry(req),
            "create_lore_entry" => self.create_lore_entry(req),
            "delete_lore_entry" => self.delete_lore_entry(req),
            "query_lore_preview" => self.query_lore_preview(req),
            "preview_prompt" => self.preview_prompt(req),
            "list_themes" => self.list_themes(),
            "import_theme" => self.import_theme(req),
            "apply_theme" => self.apply_theme(req),
            "remove_theme" => self.remove_theme(req),
            "export_chat" => self.export_chat(req),
            "export_backup" => self.export_backup(),
            "import_backup" => self.import_backup(req),
            _ => Err(FfiError::UnsupportedFormat {
                kind: "method".into(),
                reason: format!("未知 FFI 方法：{method}"),
            }),
        }
    }

    fn card_greeting(&self, card_id: &str) -> Option<String> {
        if card_id.is_empty() {
            return None;
        }
        let store = self.store().ok()?;
        let detail = store.content().load_card_detail(card_id).ok()?;
        let payload = detail.get("payload")?;
        let text = payload
            .get("static_layer")
            .and_then(|v| v.get("first_mes"))
            .and_then(Json::as_str)
            .or_else(|| payload.get("first_mes").and_then(Json::as_str))
            .unwrap_or("");
        if text.trim().is_empty() {
            None
        } else {
            Some(text.to_string())
        }
    }

    fn card_payload(&self, card_id: &str) -> Option<Json> {
        if card_id.is_empty() {
            return None;
        }
        self.store()
            .ok()?
            .content()
            .load_card_detail(card_id)
            .ok()?
            .get("payload")
            .cloned()
    }

    /// 从微澜世界卡读取可运行系统实体：保留 `rules` 对象（规则模块声明）时，
    /// 允许用扩展字段 `system_rules` 提供 `world-rules` 规则数组；无法解析的条目跳过。
    fn world_card_system_entities(&self, card_id: &str) -> Vec<world_rules::SystemEntity> {
        let Some(payload) = self.card_payload(card_id) else {
            return Vec::new();
        };
        let Some(items) = payload.get("system_entities").and_then(Json::as_array) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let mut candidate = obj.clone();
            if !matches!(candidate.get("rules"), Some(Json::Array(_))) {
                if let Some(raw) = candidate.remove("system_rules") {
                    if matches!(raw, Json::Array(_)) {
                        candidate.insert("rules".to_string(), raw);
                    }
                }
            }
            if !candidate.contains_key("display_name") {
                if let Some(name) = candidate.get("name").and_then(Json::as_str) {
                    if !name.trim().is_empty() {
                        candidate.insert("display_name".to_string(), Json::from(name.to_string()));
                    }
                }
            }
            if let Ok(entity) = world_rules::SystemEntity::from_json(&Json::Object(candidate)) {
                out.push(entity);
            }
        }
        out
    }

    fn create_world(&mut self, req: &Json) -> Result<Json, FfiError> {
        let world_id = req_str(req, "world_id")?.to_string();
        safe_id(&world_id)?;
        let session_id = opt_str(req, "session_id").unwrap_or(&world_id).to_string();
        safe_id(&session_id)?;
        if self
            .sessions
            .values()
            .any(|s| s.world_id == world_id || s.session_id == session_id)
        {
            return Err(FfiError::Conflict("world_id 或 session_id 已存在".into()));
        }
        let save_id = format!("s_{world_id}");
        let seed = opt_str(req, "seed").unwrap_or("weilan-seed").to_string();
        let title = opt_str(req, "title").unwrap_or("新会话").to_string();
        let card_id = opt_str(req, "card_id").unwrap_or("").to_string();
        let card_detail = if card_id.is_empty() {
            None
        } else {
            self.store()
                .ok()
                .and_then(|store| store.content().load_card_detail(&card_id).ok())
        };
        let card_payload = card_detail
            .as_ref()
            .and_then(|detail| detail.get("payload"))
            .cloned();
        let mut card_kind = opt_str(req, "card_kind").unwrap_or("").to_string();
        if card_kind.is_empty() {
            card_kind = card_detail
                .as_ref()
                .and_then(|detail| detail.get("kind"))
                .and_then(Json::as_str)
                .unwrap_or("character")
                .to_string();
        }
        let persona_id = opt_str(req, "persona_id").unwrap_or("").to_string();
        let lorebooks: Vec<String> = req
            .get("lorebooks")
            .and_then(Json::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Json::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let sim_enabled = req
            .get("sim_enabled")
            .and_then(Json::as_bool)
            .unwrap_or(card_kind == "world");
        let system_enabled = req
            .get("system_enabled")
            .and_then(Json::as_bool)
            .unwrap_or(card_kind == "world");
        let map_enabled = req
            .get("map_enabled")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let mut variables = BTreeMap::new();
        let world_initial = if card_kind == "world" {
            card_payload
                .as_ref()
                .and_then(|payload| payload.get("initial_state"))
                .and_then(Json::as_object)
        } else {
            None
        };
        let initial_location = opt_str(req, "location")
            .map(str::to_string)
            .or_else(|| {
                world_initial
                    .and_then(|map| map.get("location").or_else(|| map.get("place")))
                    .and_then(Json::as_str)
                    .filter(|text| !text.trim().is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "起点".to_string());
        let initial_time = world_initial
            .and_then(|map| map.get("time"))
            .and_then(Json::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(now_iso8601);
        let initial_weather = world_initial
            .and_then(|map| map.get("weather"))
            .and_then(Json::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "晴".to_string());
        variables.insert(
            "world".to_string(),
            Json::object(vec![
                ("location", Json::from(initial_location)),
                ("time", Json::from(initial_time)),
                ("weather", Json::from(initial_weather)),
            ]),
        );
        variables.insert(
            "session".to_string(),
            Json::object(vec![
                ("session_id", Json::from(session_id.clone())),
                ("title", Json::from(title.clone())),
                ("card_kind", Json::from(card_kind.clone())),
            ]),
        );
        let mut state = WorldState {
            world_id: world_id.clone(),
            seed: seed.clone(),
            rev: 0,
            tick: 0,
            clock_minutes: 0,
            variables,
            entities: BTreeMap::new(),
            relationships: BTreeMap::new(),
            events: Vec::new(),
            counters: BTreeMap::new(),
        };
        // M3.2-S3b：新世界种入玩家生理档案（否则体感核没有 physiology 来源，读数恒为环境基线）。
        ensure_player_physiology(&mut state);
        let state_hash = state.content_hash();
        let mut save = SaveStore::open(&self.root, &save_id).map_err(store_err)?;
        save.save_state(&state).map_err(store_err)?;
        save.set_meta_value("world_id", &world_id)
            .map_err(store_err)?;
        save.set_meta_value("card_id", &card_id)
            .map_err(store_err)?;
        save.set_meta_value("seed", &seed).map_err(store_err)?;
        save.set_meta_value("created_at", &now_iso8601())
            .map_err(store_err)?;
        let _ = save.init_or_get_epoch(1).map_err(store_err)?;
        // 与 SillyTavern/TauriTavern 一致：新聊天以角色卡开场白作为第一条角色消息，
        // 而不是让聊天页空着或把开场白塞进系统提示词。
        if let Some(greeting) = self.card_greeting(&card_id) {
            let now = now_iso8601();
            let tx = save.begin().map_err(store_err)?;
            tx.set_counter("msg_seq", 1).map_err(store_err)?;
            tx.insert_message(&ChatMessage {
                message_id: "msg-000001".to_string(),
                session_id: session_id.clone(),
                role: MessageRole::Assistant,
                speaker_id: if card_id.is_empty() {
                    None
                } else {
                    Some(card_id.clone())
                },
                text: greeting.clone(),
                raw_text: greeting,
                included_in_context: true,
                turn_id: None,
                variant_id: None,
                created_at: now,
            })
            .map_err(store_err)?;
            tx.commit().map_err(store_err)?;
        }
        let meta = SessionMeta {
            session_id: session_id.clone(),
            world_id: world_id.clone(),
            save_id: save_id.clone(),
            epoch: 1,
            title,
            card_id,
            card_kind,
            persona_id,
            lorebooks,
            sim_enabled,
            system_enabled,
            map_enabled,
            profile_id: opt_str(req, "profile_id").map(str::to_string),
            prompt_profile_id: opt_str(req, "prompt_profile_id").map(str::to_string),
            theme_id: None,
            parent_session_id: opt_str(req, "parent_session_id").map(str::to_string),
            parent_world_id: None,
            checkpoint_message_id: None,
            acked_events: Vec::new(),
            subscribers: Vec::new(),
            created_at: now_iso8601(),
        };
        self.sessions.insert(session_id.clone(), meta.clone());
        self.current = Some(session_id);
        self.save_index()?;
        Ok(Json::object(vec![
            ("session_id", Json::from(meta.session_id)),
            ("world_id", Json::from(meta.world_id)),
            ("save_id", Json::from(meta.save_id)),
            ("epoch", Json::from(meta.epoch)),
            ("revision", Json::from(0u64)),
            ("state_hash", Json::from(state_hash)),
        ]))
    }

    fn open_world(&mut self, req: &Json) -> Result<Json, FfiError> {
        let id = opt_str(req, "session_id")
            .or(opt_str(req, "world_id"))
            .ok_or_else(|| verr("MISSING_FIELD", "缺少 session_id"))?;
        self.reload_index();
        let meta = self
            .sessions
            .get(id)
            .or_else(|| self.sessions.values().find(|s| s.world_id == id))
            .cloned()
            .ok_or_else(|| FfiError::NotFound("会话不存在".into()))?;
        self.current = Some(meta.session_id.clone());
        self.save_index()?;
        let mut out = self.session_json(&meta);
        if let Ok(Some(rec)) = self.save_of(&meta)?.load_state() {
            if let Some(o) = out.as_object().cloned() {
                let mut o = o;
                o.insert("rev".into(), Json::from(rec.rev));
                o.insert("state_hash".into(), Json::from(rec.content_hash));
                o.insert("world".into(), rec.state.to_json());
                out = Json::Object(o);
            }
        }
        Ok(out)
    }

    fn switch_world(&mut self, req: &Json) -> Result<Json, FfiError> {
        let id = req_str(req, "session_id")?;
        let next = self
            .sessions
            .get(id)
            .cloned()
            .ok_or_else(|| FfiError::NotFound("会话不存在".into()))?;
        let prev_epoch = self
            .current
            .as_ref()
            .and_then(|c| self.sessions.get(c))
            .map(|s| s.epoch)
            .unwrap_or(0);
        self.current = Some(id.to_string());
        self.save_index()?;
        Ok(Json::object(vec![
            ("session_id", Json::from(next.session_id)),
            ("world_id", Json::from(next.world_id)),
            ("epoch", Json::from(next.epoch)),
            ("previous_epoch", Json::from(prev_epoch)),
            ("cancelled_inflight", Json::from(true)),
        ]))
    }

    fn checkpoint(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let message_id = req_str(req, "message_id")?.to_string();
        let mut save = self.save_of(&s)?;
        let hash = world_core::sha256_hex(
            format!("{}:{}:{}", s.session_id, message_id, now_iso8601()).as_bytes(),
        );
        let snapshot_id = format!("cp_{}", &hash[..12]);
        let info = save
            .snapshot(&snapshot_id, &now_iso8601())
            .map_err(store_err)?;
        let branch_id = format!("{}_cp_{}", s.session_id, snapshot_id);
        self.branches.push(BranchRecord {
            branch_id: branch_id.clone(),
            session_id: s.session_id.clone(),
            world_id: s.world_id.clone(),
            parent_session_id: s.session_id.clone(),
            parent_world_id: s.world_id.clone(),
            message_id: message_id.clone(),
            kind: "checkpoint".into(),
            created_at: now_iso8601(),
        });
        self.save_index()?;
        Ok(Json::object(vec![
            ("branch_id", Json::from(branch_id)),
            ("session_id", Json::from(s.session_id)),
            ("world_id", Json::from(s.world_id)),
            ("message_id", Json::from(message_id)),
            ("snapshot_id", Json::from(info.snapshot_id)),
            ("epoch", Json::from(s.epoch)),
        ]))
    }

    fn branch(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let message_id = req_str(req, "message_id")?.to_string();
        let n = self.branches.len() + 1;
        let new_session = format!("{}-b{}", s.session_id, n);
        let new_world = format!("{}-b{}", s.world_id, n);
        safe_id(&new_world)?;
        let new_save_id = format!("s_{new_world}");
        let mut parent_save = self.save_of(&s)?;
        let mut child = parent_save
            .branch_copy_to(&new_save_id)
            .map_err(store_err)?;
        if let Some(rec) = parent_save.load_state().map_err(store_err)? {
            let mut st = rec.state;
            st.world_id = new_world.clone();
            st.rev = st.rev.saturating_add(1);
            child.save_state(&st).map_err(store_err)?;
        }
        child
            .set_meta_value("world_id", &new_world)
            .map_err(store_err)?;
        let new_epoch = s.epoch.saturating_add(1);
        child.init_or_get_epoch(new_epoch).map_err(store_err)?;
        let mut child_meta = s.clone();
        child_meta.session_id = new_session.clone();
        child_meta.world_id = new_world.clone();
        child_meta.save_id = new_save_id.clone();
        child_meta.epoch = new_epoch;
        child_meta.title = format!("{}（分支）", s.title);
        child_meta.parent_session_id = Some(s.session_id.clone());
        child_meta.parent_world_id = Some(s.world_id.clone());
        child_meta.checkpoint_message_id = Some(message_id.clone());
        child_meta.acked_events.clear();
        child_meta.subscribers.clear();
        child_meta.created_at = now_iso8601();
        // 仅在子副本中把消息归属到新会话，并截断指定消息之后的聊天；父存档保持不变。
        child
            .reassign_session_messages(&s.session_id, &new_session)
            .map_err(store_err)?;
        if child.get_message(&message_id).map_err(store_err)?.is_some() {
            let msgs = child.list_messages(&new_session).map_err(store_err)?;
            let mut after = false;
            for m in msgs {
                if m.message_id == message_id {
                    after = true;
                    continue;
                }
                if after {
                    let _ = child.delete_message(&m.message_id);
                }
            }
        }
        let branch_id = format!("{new_session}_from_{message_id}");
        self.branches.push(BranchRecord {
            branch_id: branch_id.clone(),
            session_id: new_session.clone(),
            world_id: new_world.clone(),
            parent_session_id: s.session_id.clone(),
            parent_world_id: s.world_id.clone(),
            message_id: message_id.clone(),
            kind: "branch".into(),
            created_at: now_iso8601(),
        });
        self.sessions.insert(new_session.clone(), child_meta);
        self.current = Some(new_session.clone());
        self.save_index()?;
        Ok(Json::object(vec![
            ("session_id", Json::from(new_session)),
            ("world_id", Json::from(new_world)),
            ("parent_session_id", Json::from(s.session_id)),
            ("parent_world_id", Json::from(s.world_id)),
            ("epoch", Json::from(new_epoch)),
            ("branch_id", Json::from(branch_id)),
            ("message_id", Json::from(message_id)),
            ("save_id", Json::from(new_save_id)),
        ]))
    }

    fn rollback(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let snapshot_id = req_str(req, "snapshot_id")?;
        let mut save = self.save_of(&s)?;
        let outcome = save.rollback_to_snapshot(snapshot_id).map_err(store_err)?;
        Ok(Json::object(vec![
            ("snapshot_id", Json::from(outcome.snapshot_id)),
            ("world_id", Json::from(outcome.world_id)),
            ("rev", Json::from(outcome.rev)),
            ("content_hash", Json::from(outcome.content_hash)),
        ]))
    }

    fn begin_turn(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let input = req_str(req, "player_input")?.to_string();
        let continues = opt_str(req, "continues_message_id");
        let chat_session = opt_str(req, "chat_session").unwrap_or(&s.session_id);
        let mut save = self.save_of(&s)?;
        let draft = world_narrate::begin_turn(&mut save, chat_session, s.epoch, &input, continues)
            .map_err(narrate_err)?;
        Ok(draft.to_json())
    }

    fn list_variants(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let draft_id = req_str(req, "draft_id")?;
        let save = self.save_of(&s)?;
        let variants: Vec<Json> = save
            .list_variants(draft_id)
            .map_err(store_err)?
            .iter()
            .map(|v| v.to_json())
            .collect();
        Ok(Json::object(vec![
            ("draft_id", Json::from(draft_id.to_string())),
            ("variants", Json::Array(variants)),
        ]))
    }

    fn get_active_draft(&self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let draft = save.active_draft(&s.session_id).map_err(store_err)?;
        let (draft_json, variants_json) = match draft {
            Some(d) => {
                let variants: Vec<Json> = save
                    .list_variants(&d.draft_id)
                    .map_err(store_err)?
                    .iter()
                    .map(|v| v.to_json())
                    .collect();
                (d.to_json(), variants)
            }
            None => (Json::Null, Vec::new()),
        };
        Ok(Json::object(vec![
            ("draft", draft_json),
            ("variants", Json::Array(variants_json)),
        ]))
    }

    fn preview_prompt(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let draft_id = req_str(req, "draft_id")?.to_string();
        let save = self.save_of(&s)?;
        let mut ctx = self.turn_context_for(&s, &save, req)?;
        if let Some(draft) = save.load_draft(&draft_id).map_err(store_err)? {
            ctx.session_id = draft.session_id;
        }
        let preview = world_narrate::preview_variant(
            &save,
            &ctx,
            &draft_id,
            opt_str(req, "continue_variant_id"),
        )
        .map_err(narrate_err)?;
        let messages: Vec<Json> = preview
            .request_messages()
            .into_iter()
            .map(|(role, content)| {
                Json::object(vec![
                    ("role", Json::from(role)),
                    ("content", Json::from(content)),
                ])
            })
            .collect();
        let activations: Vec<Json> = preview
            .activations
            .iter()
            .map(|a| {
                Json::object(vec![
                    ("card_id", Json::from(a.card_id.clone())),
                    ("lore_id", Json::from(a.lore_id.clone())),
                    ("entry_id", Json::from(a.entry_id.clone())),
                    ("sticky", Json::from(a.sticky)),
                    ("cooldown", Json::from(a.cooldown)),
                ])
            })
            .collect();
        Ok(Json::object(vec![
            ("messages", Json::Array(messages)),
            ("activations", Json::Array(activations)),
            ("total_tokens", Json::from(preview.total_tokens as u64)),
            ("budget_tokens", Json::from(preview.budget_tokens as u64)),
            ("over_budget", Json::from(preview.over_budget)),
            (
                "lore_dropped_count",
                Json::from(preview.lore_dropped.len() as u64),
            ),
        ]))
    }

    fn generate_variant(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let draft_id = req_str(req, "draft_id")?.to_string();
        let raw = req_str(req, "raw_response")?.to_string();
        let chat_session = opt_str(req, "chat_session")
            .unwrap_or(&s.session_id)
            .to_string();
        let mut save = self.save_of(&s)?;
        let draft = save
            .load_draft(&draft_id)
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("草稿不存在".into()))?;
        if draft.session_id != chat_session {
            return Err(FfiError::Conflict("草稿不属于当前会话".into()));
        }
        let params = world_sim::PerfParams::default();
        let existing_variants = save.list_variants(&draft_id).map_err(store_err)?;
        if existing_variants.len() >= params.max_variants_per_draft {
            return Err(verr(
                "VARIANT_LIMIT",
                format!(
                    "单草稿最多保留 {} 个候选，请先采用或放弃当前草稿",
                    params.max_variants_per_draft
                ),
            ));
        }
        let mut ctx = self.turn_context_for(&s, &save, req)?;
        ctx.session_id = draft.session_id.clone();
        // M3.2-S4：候选生成前先过统一门控（纯规则）；有冲突即拦下并回执，不落库、可重试。
        let candidate_parsed = world_narrate::parse_model_output(&raw);
        if let Some(report) = lore_gate_for_save(&save, &candidate_parsed.text_display) {
            if !report.allowed {
                return Err(lore_conflict_err(&report, "候选与当前世界状态冲突，请重试"));
            }
        }
        let backend = MockLlmBackend::new(vec![Ok(raw)]);
        let cancel = CancelFlag::new();
        let variant = if let Some(parent) = opt_str(req, "continue_variant_id") {
            world_narrate::generate_continue_variant(
                &mut save, &backend, &ctx, &draft_id, parent, &cancel,
            )
            .map_err(narrate_err)?
        } else {
            world_narrate::generate_variant(&mut save, &backend, &ctx, &draft_id, &cancel)
                .map_err(narrate_err)?
        };
        Ok(variant.to_json())
    }

    fn commit_turn(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let draft_id = req_str(req, "draft_id")?;
        let variant_id = req_str(req, "variant_id")?;
        let mut save = self.save_of(&s)?;
        // M3.2-S4：带冲突标记的候选不得直接落库（提交前再过同一门控入口）。
        if let Ok(Some(draft)) = save.load_draft(draft_id) {
            if let Some(variant) = draft.variants.iter().find(|v| v.variant_id == variant_id) {
                if let Some(report) = lore_gate_for_save(&save, &variant.text_display) {
                    if !report.allowed {
                        return Err(lore_conflict_err(&report, "候选带规则冲突，拒绝落库"));
                    }
                }
            }
        }
        // M3.2-S5：落库前抓 before 快照（真实状态 + 体感读数），落库后与 after 对比算本轮 Δ。
        let before_state = save.load_state().ok().flatten().map(|rec| rec.state);
        let before_body = world_sim::load_sim_state(&save)
            .ok()
            .flatten()
            .map(|sim| sim.body_readout.to_json());
        let res = world_patch::commit_turn(&mut save, draft_id, variant_id).map_err(patch_err)?;
        record_turn_delta(&mut save, before_state.as_ref(), before_body.as_ref());
        // M7-PERF-03：提交后按 §15.5 的 30 条阈值自动更新确定性摘要；任何摘要失败都不阻塞回合。
        let params = world_sim::PerfParams::default();
        let usable_messages = save
            .list_messages(&s.session_id)
            .map(|messages| {
                messages
                    .into_iter()
                    .filter(|m| {
                        m.included_in_context && m.role != world_core::records::MessageRole::System
                    })
                    .count()
            })
            .unwrap_or(0);
        let summary_status = if usable_messages > params.summary_trigger_messages {
            let compactor = world_narrate::DeterministicCompactor::default();
            match world_narrate::try_update_summary(
                &mut save,
                &compactor,
                &s.session_id,
                res.new_rev,
                params.summary_keep_recent,
            ) {
                world_narrate::SummaryUpdateOutcome::Updated(_) => "updated",
                world_narrate::SummaryUpdateOutcome::Skipped(reason) => {
                    let _ = reason;
                    "skipped"
                }
                world_narrate::SummaryUpdateOutcome::Failed(_) => "failed",
            }
        } else {
            "not_due"
        };
        Ok(Json::object(vec![
            ("world_id", Json::from(s.world_id)),
            ("session_id", Json::from(s.session_id)),
            ("epoch", Json::from(s.epoch)),
            ("rev", Json::from(res.new_rev)),
            ("draft_id", Json::from(res.draft_id)),
            ("variant_id", Json::from(res.variant_id)),
            ("turn_id", Json::from(res.turn_id)),
            ("event_id", Json::from(res.event_id)),
            (
                "message_ids",
                Json::Array(res.message_ids.into_iter().map(Json::from).collect()),
            ),
            ("parse_status", Json::from(res.parse_status.as_str())),
            ("effects_applied", Json::from(res.effects_applied as u64)),
            ("summary_status", Json::from(summary_status)),
        ]))
    }

    fn discard_draft(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let draft_id = req_str(req, "draft_id")?;
        let mut save = self.save_of(&s)?;
        let d = world_narrate::discard_draft(&mut save, draft_id).map_err(narrate_err)?;
        Ok(d.to_json())
    }

    fn cancel_generation(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let mut save = self.save_of(&s)?;
        if let Some(draft_id) = opt_str(req, "draft_id") {
            if save.load_draft(draft_id).map_err(store_err)?.is_some() {
                let _ = world_narrate::discard_draft(&mut save, draft_id);
            }
        }
        Ok(Json::object(vec![
            ("cancelled", Json::from(true)),
            ("world_id", Json::from(s.world_id)),
            ("epoch", Json::from(s.epoch)),
        ]))
    }

    fn impersonate(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let raw = req_str(req, "raw_response")?.to_string();
        let mut save = self.save_of(&s)?;
        let card = self.card_static(&s, &save)?;
        let store = self.store()?;
        let prompt = self.prompt_profile(&store, s.prompt_profile_id.as_deref())?;
        let conn = self.connection_profile(&store, s.profile_id.as_deref())?;
        let ctx = TurnContext::new(s.session_id.clone(), s.epoch, card, prompt, conn);
        let backend = MockLlmBackend::new(vec![Ok(raw)]);
        let cancel = CancelFlag::new();
        let suggestion =
            world_narrate::impersonate(&mut save, &backend, &ctx, &cancel).map_err(narrate_err)?;
        Ok(Json::object(vec![
            ("suggestion", Json::from(suggestion)),
            ("writes_state", Json::from(false)),
        ]))
    }

    fn edit_message(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let mut save = self.save_of(&s)?;
        if let Some(did) = opt_str(req, "draft_id") {
            let d = world_narrate::edit_player_input(&mut save, did, req_str(req, "text")?)
                .map_err(narrate_err)?;
            Ok(d.to_json())
        } else {
            let m = world_narrate::edit_message_text(
                &mut save,
                req_str(req, "message_id")?,
                req_str(req, "text")?,
            )
            .map_err(narrate_err)?;
            Ok(m.to_json())
        }
    }

    fn set_message_inclusion(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let mut save = self.save_of(&s)?;
        let included = req.get("included").and_then(Json::as_bool).unwrap_or(true);
        let m =
            world_narrate::set_message_included(&mut save, req_str(req, "message_id")?, included)
                .map_err(narrate_err)?;
        Ok(m.to_json())
    }

    fn delete_message(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let mut save = self.save_of(&s)?;
        world_narrate::delete_message(&mut save, req_str(req, "message_id")?)
            .map_err(narrate_err)?;
        Ok(Json::object(vec![("deleted", Json::from(true))]))
    }

    fn list_messages(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let session_id = opt_str(req, "chat_session").unwrap_or(&s.session_id);
        let msgs: Vec<Json> = save
            .list_messages(session_id)
            .map_err(store_err)?
            .iter()
            .map(|m| m.to_json())
            .collect();
        Ok(Json::object(vec![("messages", Json::Array(msgs))]))
    }

    fn get_state_slice(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let rec = save
            .load_state()
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("世界状态不存在".into()))?;
        let events = save.load_system_events().map_err(store_err)?;
        // M3.2-S3：体感读数是玩家自身派生量，随状态切片一起下发（只读，不进世界真值）。
        let sim_state =
            world_sim::load_sim_state(&save).map_err(|e| verr(e.code(), e.message()))?;
        let body = sim_state.as_ref().map(|sim| sim.body_readout.to_json());
        let view = build_player_view_with_body(
            &rec.state,
            &events,
            &PerceptionFilter::default(),
            body.as_ref(),
        );
        let mut out = view.to_json();
        if let Json::Object(map) = &mut out {
            map.insert(
                "s6_observability".to_string(),
                build_s6_observability(&rec.state, sim_state.as_ref()),
            );
        }
        Ok(out)
    }

    fn catch_up(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        if !s.sim_enabled {
            return Err(verr("SIM_DISABLED", "当前会话未启用世界模拟，无法离线补算"));
        }
        self.check_epoch(&s, req)?;
        let minutes = req
            .get("elapsed_minutes")
            .and_then(Json::as_u64)
            .unwrap_or(1)
            .min(1440);
        let mut save = self.save_of(&s)?;
        let rec = save
            .load_state()
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("世界状态不存在".into()))?;
        let mut world = rec.state;
        // M3.2-S3b：旧会话（S3b 之前创建）没有玩家实体时补种生理档案，随本次补算一起落盘。
        ensure_player_physiology(&mut world);
        let mut sim = world_sim::load_sim_state(&save)
            .map_err(|e| verr(e.code(), e.message()))?
            .unwrap_or_else(|| {
                world_sim::SimState::new(world.world_id.clone(), &world_sim::SimConfig::default())
            });
        if sim.system_entities.is_empty() {
            for entity in self.world_card_system_entities(&s.card_id) {
                sim.register_system_entity(entity);
            }
        }
        let cfg = world_sim::SimConfig::default();
        // 离线补算启用空闲推演：NPC 自治、系统结算、生理更新都参与（Default 全为 false 只适合裸步进）。
        let input = world_sim::SimTickInput::idle();
        // M3.2-S5：离线补算同样以 before/after 真实快照覆盖「离线补算以来」的本轮 Δ。
        let before_state = world.clone();
        let before_body = sim.body_readout.to_json();
        let outcomes = world_sim::catch_up(&mut world, &mut sim, &cfg, minutes, &input)
            .map_err(|e| verr(e.code(), e.message()))?;
        if let Some(last) = outcomes.last() {
            // 离线补算可能横跨多个 tick；汇总整段的事件，避免只落最后一个 tick 的系统事件。
            let mut merged = last.clone();
            merged.new_events = outcomes
                .iter()
                .flat_map(|outcome| outcome.new_events.iter().cloned())
                .collect();
            merged.system_events = outcomes
                .iter()
                .flat_map(|outcome| outcome.system_events.iter().cloned())
                .collect();
            let delta = world_rules::turn_delta::TurnDelta::compute(
                &before_state,
                &before_body,
                &world,
                &sim.body_readout.to_json(),
            );
            sim.last_delta = Some(delta.to_json());
            world_sim::commit_sim_outcome(&mut save, &world, &sim, &merged)
                .map_err(|e| verr(e.code(), e.message()))?;
        }
        let core_count = sim.core_neurons.len();
        let readouts: Vec<Json> = sim
            .core_readouts
            .iter()
            .map(|(k, r)| {
                Json::object(vec![
                    ("entity_id", Json::from(k.clone())),
                    ("labels", Json::from(r.labels().join("、"))),
                    ("values", r.to_json()),
                ])
            })
            .collect();
        Ok(Json::object(vec![
            ("world_id", Json::from(s.world_id)),
            ("epoch", Json::from(s.epoch)),
            ("tick", Json::from(world.tick)),
            ("clock_minutes", Json::from(world.clock_minutes)),
            ("ticks_run", Json::from(outcomes.len() as u64)),
            ("core_count", Json::from(core_count as u64)),
            ("readouts", Json::Array(readouts)),
        ]))
    }

    fn get_relationship(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let rec = save
            .load_state()
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("世界状态不存在".into()))?;
        let key = opt_str(req, "relationship_id")
            .or(opt_str(req, "id"))
            .ok_or_else(|| verr("MISSING_FIELD", "缺少 relationship_id"))?;
        Ok(Json::object(vec![
            ("relationship_id", Json::from(key.to_string())),
            (
                "relationship",
                rec.state
                    .relationships
                    .get(key)
                    .cloned()
                    .unwrap_or(Json::Null),
            ),
        ]))
    }

    fn attach_lorebook(&mut self, req: &Json) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let lore_id = req_str(req, "lore_id")?.to_string();
        let bytes = if let Some(b64) = opt_str(req, "content_base64") {
            decode_base64(b64).map_err(|_| verr("INVALID_BASE64", "内容编码非法"))?
        } else if let Some(path) = opt_str(req, "path") {
            fs::read(path).map_err(|_| FfiError::Io("读取世界书失败".into()))?
        } else {
            return Err(verr("MISSING_FIELD", "缺少世界书内容"));
        };
        let pkg = world_card::import_lorebook_bytes(&bytes).map_err(card_err)?;
        self.store()?
            .import_lorebook(Some(&s.card_id), &pkg)
            .map_err(store_err)?;
        if !s.lorebooks.contains(&lore_id) {
            s.lorebooks.push(lore_id.clone());
        }
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("lore_id", Json::from(lore_id)),
            ("attached", Json::from(true)),
        ]))
    }

    fn detach_lorebook(&mut self, req: &Json) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        let lore_id = req_str(req, "lore_id")?;
        s.lorebooks.retain(|x| x != lore_id);
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("lore_id", Json::from(lore_id.to_string())),
            ("attached", Json::from(false)),
        ]))
    }

    fn list_personas(&mut self) -> Result<Json, FfiError> {
        let store = self.store()?;
        let items: Vec<Json> = store
            .list_personas()
            .map_err(store_err)?
            .iter()
            .map(|r| r.to_json())
            .collect();
        Ok(Json::object(vec![("personas", Json::Array(items))]))
    }

    fn upsert_persona(&mut self, req: &Json) -> Result<Json, FfiError> {
        let store = self.store()?;
        let persona = if let Some(raw) = req.get("persona") {
            Persona::from_json(raw).map_err(|_| verr("INVALID_PERSONA", "Persona 校验失败"))?
        } else {
            let pid = req_str(req, "persona_id")?;
            let name = opt_str(req, "name").unwrap_or("旅人");
            let age = req.get("age").and_then(Json::as_u64).unwrap_or(18) as u32;
            Persona::new_minimal(pid, name, age)
                .map_err(|_| verr("INVALID_PERSONA", "姓名或年龄非法"))?
        };
        persona
            .validate()
            .map_err(|_| verr("INVALID_PERSONA", "Persona 校验失败"))?;
        let rec = if store
            .load_persona(&persona.persona_id)
            .map_err(store_err)?
            .is_some()
        {
            store.update_persona(&persona).map_err(store_err)?
        } else {
            store.create_persona(&persona).map_err(store_err)?
        };
        Ok(rec.to_json())
    }

    fn bind_persona(&mut self, req: &Json) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        let persona_id = req_str(req, "persona_id")?;
        let store = self.store()?;
        let rec = store
            .load_persona(persona_id)
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("Persona 不存在".into()))?;
        let snap = PersonaSnapshot::from_persona(&rec.persona)
            .map_err(|_| verr("INVALID_PERSONA", "Persona 快照失败"))?;
        let mut save = self.save_of(&s)?;
        save.bind_persona_snapshot(&snap, Some(&now_iso8601()))
            .map_err(store_err)?;
        s.persona_id = persona_id.to_string();
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("persona_id", Json::from(persona_id.to_string())),
            ("bound", Json::from(true)),
        ]))
    }

    fn recast_persona(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let persona_id = req_str(req, "persona_id")?.to_string();
        let mode = req_str(req, "mode")?;
        if mode != "migrate" && mode != "branch" {
            return Err(verr("INVALID_RECAST_MODE", "重铸需选择 migrate 或 branch"));
        }
        if mode == "branch" {
            let msg = opt_str(req, "message_id").unwrap_or("").to_string();
            let mut branch_req = req.clone();
            if let Some(o) = branch_req.as_object().cloned() {
                let mut o = o;
                o.insert("message_id".into(), Json::from(msg));
                branch_req = Json::Object(o);
            }
            let out = self.branch(&branch_req)?;
            let new_id = out
                .get("session_id")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(mut m) = self.sessions.get(&new_id).cloned() {
                m.persona_id = persona_id.clone();
                self.sessions.insert(new_id, m);
                self.save_index()?;
                let mut o = out.as_object().cloned().unwrap_or_default();
                o.insert("persona_id".into(), Json::from(persona_id));
                o.insert("mode".into(), Json::from("branch"));
                return Ok(Json::Object(o));
            }
        }
        let mut s2 = s.clone();
        s2.persona_id = persona_id.clone();
        let store = self.store()?;
        if let Some(rec) = store.load_persona(&persona_id).map_err(store_err)? {
            let snap = PersonaSnapshot::from_persona(&rec.persona)
                .map_err(|_| verr("INVALID_PERSONA", "Persona 快照失败"))?;
            // migrate：在事务中替换存档 Persona 快照指针后绑定新快照。
            let save = self.save_of(&s2)?;
            let mut save = save;
            save.delete_meta_value("persona_snapshot_id")
                .map_err(store_err)?;
            let _ = save.bind_persona_snapshot(&snap, Some(&now_iso8601()));
        }
        self.sessions.insert(s2.session_id.clone(), s2);
        self.save_index()?;
        Ok(Json::object(vec![
            ("session_id", Json::from(s.session_id)),
            ("persona_id", Json::from(persona_id)),
            ("mode", Json::from("migrate")),
        ]))
    }

    fn get_entity_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let id = req_str(req, "entity_id")?;
        if let Ok(s) = self.session(req) {
            if let Ok(Some(rec)) = self.save_of(&s)?.load_state() {
                if let Some(e) = rec.state.entities.get(id) {
                    return Ok(e.clone());
                }
            }
        }
        let store = self.store()?;
        if let Some(rec) = store.load_persona(id).map_err(store_err)? {
            return Ok(rec.to_json());
        }
        Err(FfiError::NotFound("实体不存在".into()))
    }

    fn list_system_events(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let events = save.load_system_events().map_err(store_err)?;
        let mut seen = BTreeSet::new();
        let mut list: Vec<FfiSystemEvent> = Vec::new();
        for e in &events {
            let event_id = e
                .get("event_id")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if event_id.is_empty() || !seen.insert(event_id.clone()) {
                continue;
            }
            let visibility = e
                .get("visibility")
                .and_then(Json::as_str)
                .unwrap_or("player")
                .to_string();
            if visibility != "player" {
                continue;
            }
            list.push(FfiSystemEvent {
                event_id,
                system_id: e
                    .get("system_id")
                    .and_then(Json::as_str)
                    .unwrap_or("system")
                    .to_string(),
                world_id: s.world_id.clone(),
                epoch: s.epoch,
                event_type: e
                    .get("kind")
                    .and_then(Json::as_str)
                    .unwrap_or("system_event")
                    .to_string(),
                title: e
                    .get("title")
                    .and_then(Json::as_str)
                    .unwrap_or("系统事件")
                    .to_string(),
                created_at: e
                    .get("created_at")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                dedupe_key: e
                    .get("dedupe_key")
                    .and_then(Json::as_str)
                    .map(str::to_string),
                visibility,
            });
        }
        list.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.event_id.cmp(&b.event_id))
        });
        let items: Vec<Json> = list
            .iter()
            .map(|e| {
                Json::object(vec![
                    ("event_id", Json::from(e.event_id.clone())),
                    ("system_id", Json::from(e.system_id.clone())),
                    ("world_id", Json::from(e.world_id.clone())),
                    ("epoch", Json::from(e.epoch)),
                    ("event_type", Json::from(e.event_type.clone())),
                    ("title", Json::from(e.title.clone())),
                    ("created_at", Json::from(e.created_at.clone())),
                    (
                        "dedupe_key",
                        e.dedupe_key.clone().map(Json::from).unwrap_or(Json::Null),
                    ),
                    ("visibility", Json::from(e.visibility.clone())),
                ])
            })
            .collect();
        Ok(Json::object(vec![
            ("events", Json::Array(items)),
            ("world_id", Json::from(s.world_id)),
            ("epoch", Json::from(s.epoch)),
        ]))
    }

    fn ack_event(&mut self, req: &Json) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        let event_id = req_str(req, "event_id")?.to_string();
        if !s.acked_events.contains(&event_id) {
            s.acked_events.push(event_id.clone());
        }
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("event_id", Json::from(event_id)),
            ("acked", Json::from(true)),
        ]))
    }

    fn click_system_action(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        self.check_epoch(&s, req)?;
        let event_id = req_str(req, "event_id")?.to_string();
        let action = req_str(req, "action")?.to_string();
        let events = self.list_system_events(&Json::object(vec![(
            "session_id",
            Json::from(s.session_id.clone()),
        )]))?;
        let exists = events
            .get("events")
            .and_then(Json::as_array)
            .map(|a| {
                a.iter()
                    .any(|e| e.get("event_id").and_then(Json::as_str) == Some(event_id.as_str()))
            })
            .unwrap_or(false);
        if !exists {
            return Err(FfiError::NotFound("系统事件不存在".into()));
        }
        // 挂件动作只登记待结算；世界事实只能由规则/系统结算写入，此接口不改世界状态。
        Ok(Json::object(vec![
            ("event_id", Json::from(event_id)),
            ("action", Json::from(action)),
            ("accepted", Json::from(true)),
            ("pending_settlement", Json::from(true)),
            ("world_state_changed", Json::from(false)),
        ]))
    }

    fn subscribe(&mut self, req: &Json, on: bool) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        let sub = opt_str(req, "subscriber_id").unwrap_or("ui").to_string();
        if on {
            if !s.subscribers.contains(&sub) {
                s.subscribers.push(sub.clone());
            }
        } else {
            s.subscribers.retain(|x| x != &sub);
        }
        let count = s.subscribers.len() as u64;
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("subscriber_id", Json::from(sub)),
            ("subscribed", Json::from(on)),
            ("count", Json::from(count)),
        ]))
    }

    fn list_connection_profiles(&mut self) -> Result<Json, FfiError> {
        let store = self.store()?;
        let items: Vec<Json> = store
            .content()
            .list_connection_profiles()
            .map_err(store_err)?
            .iter()
            .map(|p| p.to_json())
            .collect();
        Ok(Json::object(vec![("profiles", Json::Array(items))]))
    }

    fn upsert_connection_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let store = self.store()?;
        let value = req.get("profile").unwrap_or(req);
        let p = store
            .content()
            .upsert_connection_profile_json(value)
            .map_err(store_err)?;
        Ok(p.to_json())
    }

    fn delete_connection_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let store = self.store()?;
        store
            .content()
            .delete_connection_profile(req_str(req, "profile_id")?)
            .map_err(store_err)?;
        Ok(Json::object(vec![("deleted", Json::from(true))]))
    }

    fn set_session_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let mut s = self.session(req)?;
        let pid = req_str(req, "profile_id")?.to_string();
        let store = self.store()?;
        if store
            .content()
            .get_connection_profile(&pid)
            .map_err(store_err)?
            .is_none()
        {
            return Err(FfiError::NotFound("连接档案不存在".into()));
        }
        s.profile_id = Some(pid.clone());
        let mut save = self.save_of(&s)?;
        save.set_bound_profile_id(Some(&pid)).map_err(store_err)?;
        self.sessions.insert(s.session_id.clone(), s);
        self.save_index()?;
        Ok(Json::object(vec![
            ("profile_id", Json::from(pid)),
            ("applies_to", Json::from("next_turn")),
        ]))
    }

    fn get_prompt_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let store = self.store()?;
        let id = opt_str(req, "profile_id").unwrap_or("default");
        let p = self.prompt_profile(&store, Some(id))?;
        Ok(p.to_json())
    }

    fn set_prompt_profile(&mut self, req: &Json) -> Result<Json, FfiError> {
        let store = self.store()?;
        let value = req.get("profile").unwrap_or(req);
        let p = store
            .content()
            .upsert_prompt_profile_json(value)
            .map_err(store_err)?;
        if let Ok(mut s) = self.session(req) {
            s.prompt_profile_id = Some(p.profile_id.clone());
            self.sessions.insert(s.session_id.clone(), s);
            self.save_index()?;
        }
        Ok(p.to_json())
    }

    fn import_package(&mut self, req: &Json, store_it: bool) -> Result<Json, FfiError> {
        let bytes = if let Some(b64) = opt_str(req, "content_base64") {
            decode_base64(b64).map_err(|_| verr("INVALID_BASE64", "内容编码非法"))?
        } else if let Some(path) = opt_str(req, "path") {
            fs::read(path).map_err(|_| FfiError::Io("读取文件失败".into()))?
        } else {
            return Err(verr("MISSING_FIELD", "缺少导入内容"));
        };
        let pkg = match world_card::import_package(&bytes) {
            Ok(pkg) => pkg,
            Err(card_error) => match world_card::import_lorebook_bytes(&bytes) {
                Ok(pkg) => pkg,
                Err(_) => return Err(card_err(card_error)),
            },
        };
        let mut report = pkg.report.to_json();
        let requires_confirm = !pkg.report.conflicts.is_empty();
        if let Some(o) = report.as_object().cloned() {
            let mut o = o;
            o.insert("card_id".into(), Json::from(pkg.card_id.clone()));
            o.insert("kind".into(), Json::from(pkg.kind.clone()));
            o.insert("requires_confirm".into(), Json::from(requires_confirm));
            o.insert("stored".into(), Json::from(store_it));
            if store_it {
                let store = self.store()?;
                if pkg.kind == "lorebook" {
                    let outcome = store.import_lorebook(None, &pkg).map_err(store_err)?;
                    o.insert("lore_id".into(), Json::from(outcome.lore_id.clone()));
                    o.insert("lore_books".into(), Json::from(outcome.lore_books as u64));
                    o.insert(
                        "lore_entries".into(),
                        Json::from(outcome.lore_entries as u64),
                    );
                    o.insert(
                        "created_placeholder_card".into(),
                        Json::from(outcome.created_placeholder_card),
                    );
                } else {
                    let result = store.import_card(&pkg).map_err(store_err)?;
                    o.insert("card".into(), result.to_json());
                }
            }
            report = Json::Object(o);
        }
        Ok(report)
    }

    fn export_card_forge(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let format = opt_str(req, "format").unwrap_or("weilan");
        let store = self.store()?;
        let detail = store
            .content()
            .load_card_detail(card_id)
            .map_err(store_err)?;
        if detail.get("kind").and_then(Json::as_str) == Some("lorebook") {
            return Err(verr(
                "UNSUPPORTED_FORMAT",
                "独立世界书请使用世界书导出，而不是卡片导出",
            ));
        }
        let payload = detail
            .get("payload")
            .cloned()
            .ok_or_else(|| verr("STORAGE_CORRUPT", "卡片内容结构损坏"))?;
        let books: Vec<Json> = store
            .load_lorebooks(card_id)
            .map_err(store_err)?
            .into_iter()
            .map(|(_, book)| book)
            .collect();
        let artifact =
            world_card::card_export::export_card(&payload, &books, format).map_err(card_err)?;
        Ok(artifact.to_json())
    }

    fn export_lorebook_forge(&mut self, req: &Json) -> Result<Json, FfiError> {
        use world_card::card_export::{
            export_tavo_lorebook, export_web_platform_lorebook, export_weilan_lorebook,
        };
        use world_card::web_platform::{
            DEFAULT_MAX_ENTRIES, DEFAULT_MAX_VALUE_CHARS, WebPlatformBookError, WebPlatformProfile,
        };
        let card_id = req_str(req, "card_id")?;
        let lore_id = req_str(req, "lore_id")?;
        let format = opt_str(req, "format").unwrap_or("web_platform");
        let whole_package = req
            .get("whole_package")
            .and_then(Json::as_bool)
            .unwrap_or(false);
        let store = self.store()?;
        let books = store.load_lorebooks(card_id).map_err(store_err)?;
        let (_, book) = books
            .into_iter()
            .find(|(id, _)| id == lore_id)
            .ok_or_else(|| FfiError::NotFound("世界书不存在".into()))?;
        let artifact = match format {
            "weilan" => export_weilan_lorebook(&book).map_err(card_err)?,
            "tavo" => export_tavo_lorebook(&book).map_err(card_err)?,
            "web_platform" => {
                let max_entries = req
                    .get("max_entries")
                    .and_then(Json::as_u64)
                    .map(|value| value as usize)
                    .unwrap_or(DEFAULT_MAX_ENTRIES);
                let max_value_chars = req
                    .get("max_value_chars")
                    .and_then(Json::as_u64)
                    .map(|value| value as usize)
                    .unwrap_or(DEFAULT_MAX_VALUE_CHARS);
                let profile = WebPlatformProfile::new(max_entries, max_value_chars)
                    .map_err(|err| verr("INVALID_LIMIT", err.to_string()))?;
                export_web_platform_lorebook(&book, whole_package, &profile).map_err(|err| {
                    match err {
                        WebPlatformBookError::Precheck(limit) => {
                            FfiError::Validation(ErrorDetail {
                                code: "LIMIT_EXCEEDED".to_string(),
                                message: format!(
                                    "{}（超限：条数 +{}，字数 +{}）",
                                    limit.message, limit.over_entries, limit.over_chars
                                ),
                                path: None,
                            })
                        }
                        WebPlatformBookError::InvalidLimit { message, .. } => {
                            verr("INVALID_LIMIT", message)
                        }
                        other => verr("EXPORT_FAILED", other.to_string()),
                    }
                })?
            }
            other => {
                return Err(FfiError::UnsupportedFormat {
                    kind: "export_lorebook".to_string(),
                    reason: format!("不支持的世界书导出格式：{other}"),
                });
            }
        };
        Ok(artifact.to_json())
    }

    fn check_web_vars_forge(&mut self, req: &Json) -> Result<Json, FfiError> {
        use world_card::web_platform::{
            KEY_ENABLED, KEY_JSON, KEY_PROMPT, KEY_TEMPLATE, VarsDetection, WebPlatformVars,
        };
        let skeleton = match req.get(KEY_JSON) {
            Some(Json::String(text)) => text.clone(),
            Some(value) if value.is_object() => value.to_json_string(),
            Some(Json::Null) | None => {
                return Err(verr(
                    "MISSING_FIELD",
                    "变量校验需要 ai_variable_json（JSON 骨架）",
                ));
            }
            Some(_) => return Err(verr("INVALID_FIELD", "ai_variable_json 必须是字符串或对象")),
        };
        let template = match req.get(KEY_TEMPLATE) {
            Some(Json::String(text)) => Some(text.clone()),
            Some(Json::Null) | None => None,
            Some(_) => return Err(verr("INVALID_FIELD", "ai_variable_template 必须是字符串")),
        };
        let prompt = match req.get(KEY_PROMPT) {
            Some(Json::String(text)) => text.clone(),
            Some(Json::Null) | None => String::new(),
            Some(_) => return Err(verr("INVALID_FIELD", "ai_variable_prompt 必须是字符串")),
        };
        let enabled_value = req.get("enabled").or_else(|| req.get(KEY_ENABLED));
        let enabled = match enabled_value {
            Some(Json::Bool(value)) => Some(*value),
            Some(Json::Null) | None => None,
            Some(_) => return Err(verr("INVALID_FIELD", "enabled 必须是布尔值")),
        };
        let detection = VarsDetection {
            has_json: true,
            has_template: template.is_some(),
            has_prompt: !prompt.is_empty(),
            enabled,
        };
        let exported = WebPlatformVars::export(&skeleton, template.as_deref(), &prompt, enabled)
            .map_err(|err| verr("WEB_VARS_INVALID", err.message))?;
        Ok(Json::object(vec![
            ("ok", Json::from(true)),
            ("valid", Json::from(true)),
            ("source", Json::from("fields")),
            ("detection", detection.to_json()),
            ("model_config", exported.model_config),
            (
                "notices",
                Json::Array(exported.notices.into_iter().map(Json::from).collect()),
            ),
        ]))
    }

    fn import_web_configurator_forge(&mut self, req: &Json) -> Result<Json, FfiError> {
        let html = if let Some(text) = opt_str(req, "html") {
            text.to_string()
        } else if let Some(b64) = opt_str(req, "content_base64") {
            let bytes = decode_base64(b64).map_err(|_| verr("INVALID_BASE64", "内容编码非法"))?;
            String::from_utf8(bytes)
                .map_err(|_| verr("INVALID_TEXT", "HTML 配置器内容不是合法 UTF-8"))?
        } else {
            return Err(verr("MISSING_FIELD", "需要 html 或 content_base64"));
        };
        let report = world_card::web_configurator::import_html(&html, None)
            .map_err(|err| verr("WEB_CONFIGURATOR_INVALID", err.to_string()))?;
        let mut out = match report {
            Json::Object(map) => map,
            _ => BTreeMap::new(),
        };
        out.insert("stored".to_string(), Json::from(false));
        Ok(Json::Object(out))
    }

    fn remove_card(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let store = self.store()?;
        let report = store.remove_card(card_id).map_err(store_err)?;
        // 清理引用该卡的会话索引，避免卸载后残留会话指向已删除存档。
        let removed_worlds: BTreeSet<String> = self
            .sessions
            .values()
            .filter(|s| s.card_id == card_id)
            .map(|s| s.world_id.clone())
            .collect();
        let removed_save_ids: Vec<String> = self
            .sessions
            .values()
            .filter(|s| s.card_id == card_id || removed_worlds.contains(&s.world_id))
            .map(|s| s.save_id.clone())
            .collect();
        self.sessions
            .retain(|_, s| s.card_id != card_id && !removed_worlds.contains(&s.world_id));
        self.branches
            .retain(|b| !removed_worlds.contains(&b.world_id));
        if let Some(cur) = &self.current {
            if !self.sessions.contains_key(cur) {
                self.current = None;
            }
        }
        self.save_index()?;

        // M7-PERF-02：同时回收被卸载会话的动态存档文件，保留仍被其他会话引用的存档。
        let mut removed_save_ids = removed_save_ids;
        removed_save_ids.sort();
        removed_save_ids.dedup();
        let still_used: BTreeSet<&str> =
            self.sessions.values().map(|s| s.save_id.as_str()).collect();
        let mut removed_session_save_ids = Vec::new();
        let mut removed_session_save_files = Vec::new();
        let mut cleanup_errors = Vec::new();
        for save_id in removed_save_ids {
            if still_used.contains(save_id.as_str()) {
                continue;
            }
            match store.remove_save_files(&save_id) {
                Ok(files) => {
                    removed_session_save_ids.push(Json::from(save_id));
                    removed_session_save_files.extend(files.into_iter().map(Json::from));
                }
                Err(err) => {
                    cleanup_errors.push(Json::from(format!("{save_id}:{}", err.code())));
                }
            }
        }

        let mut out = match report.to_json() {
            Json::Object(map) => map,
            _ => BTreeMap::new(),
        };
        out.insert(
            "session_save_ids_removed".to_string(),
            Json::Array(removed_session_save_ids),
        );
        out.insert(
            "session_save_files_removed".to_string(),
            Json::Array(removed_session_save_files),
        );
        out.insert(
            "session_save_cleanup_errors".to_string(),
            Json::Array(cleanup_errors),
        );
        Ok(Json::Object(out))
    }

    fn list_cards(&mut self) -> Result<Json, FfiError> {
        let store = self.store()?;
        let cards: Vec<Json> = store
            .list_cards()
            .map_err(store_err)?
            .iter()
            .map(|c| c.to_json())
            .collect();
        Ok(Json::object(vec![("cards", Json::Array(cards))]))
    }

    fn get_card(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let store = self.store()?;
        store.content().load_card_detail(card_id).map_err(store_err)
    }

    fn update_card(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let patch = req
            .get("patch")
            .ok_or_else(|| verr("MISSING_FIELD", "缺少 patch"))?;
        let store = self.store()?;
        store
            .content()
            .update_card_fields(card_id, patch)
            .map_err(store_err)
    }

    fn list_lorebooks(&mut self, req: &Json) -> Result<Json, FfiError> {
        let filter = opt_str(req, "card_id").map(str::to_string);
        let store = self.store()?;
        let mut books = Vec::new();
        for card in store.list_cards().map_err(store_err)? {
            if filter
                .as_deref()
                .is_some_and(|wanted| wanted != card.card_id)
            {
                continue;
            }
            for (lore_id, payload) in store.load_lorebooks(&card.card_id).map_err(store_err)? {
                let entries = payload
                    .get("entries")
                    .and_then(Json::as_array)
                    .cloned()
                    .unwrap_or_default();
                let scope = payload
                    .get("scope")
                    .and_then(Json::as_str)
                    .unwrap_or("character")
                    .to_string();
                books.push(Json::object(vec![
                    ("card_id", Json::from(card.card_id.clone())),
                    ("card_name", Json::from(card.name.clone())),
                    ("lore_id", Json::from(lore_id)),
                    ("scope", Json::from(scope)),
                    ("entries", Json::Array(entries)),
                ]));
            }
        }
        Ok(Json::object(vec![("books", Json::Array(books))]))
    }

    fn update_lore_entry(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let lore_id = req_str(req, "lore_id")?;
        let entry_id = req_str(req, "entry_id")?;
        let patch = req
            .get("patch")
            .ok_or_else(|| verr("MISSING_FIELD", "缺少 patch"))?;
        let store = self.store()?;
        store
            .content()
            .update_lore_entry(card_id, lore_id, entry_id, patch)
            .map_err(store_err)
    }

    fn create_lore_entry(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let lore_id = req_str(req, "lore_id")?;
        let entry = req
            .get("entry")
            .ok_or_else(|| verr("MISSING_FIELD", "缺少 entry"))?;
        let store = self.store()?;
        store
            .content()
            .create_lore_entry(card_id, lore_id, entry)
            .map_err(store_err)
    }

    fn delete_lore_entry(&mut self, req: &Json) -> Result<Json, FfiError> {
        let card_id = req_str(req, "card_id")?;
        let lore_id = req_str(req, "lore_id")?;
        let entry_id = req_str(req, "entry_id")?;
        let store = self.store()?;
        store
            .content()
            .delete_lore_entry(card_id, lore_id, entry_id)
            .map_err(store_err)
    }

    /// 由微澜内核统一挑选要进入提示词的世界书条目：
    /// 读取当前存档的世界书状态与已提交消息计数，调用 world-lore 的完整裁决
    /// （关键词/常驻、递归、包含组、概率、Sticky/Cooldown/Delay、优先级与预算）。
    /// UI 与模型客户端不再自行拼装或理解世界书规则，只使用内核返回的正文。
    fn query_lore_preview(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let world = save
            .load_state()
            .map_err(store_err)?
            .ok_or_else(|| FfiError::NotFound("世界状态不存在".into()))?;
        let state = save.lore_state().map_err(store_err)?;
        let message_index = save.committed_message_count().map_err(store_err)? as i64;
        let text = opt_str(req, "text").unwrap_or("").to_string();
        let store = self.store()?;
        let prompt = self.prompt_profile(&store, s.prompt_profile_id.as_deref())?;
        let (default_budget, default_scan) = Self::lore_settings_from_prompt(&prompt);
        let budget_chars = req
            .get("budget_chars")
            .and_then(Json::as_u64)
            .map(|v| v as usize)
            .unwrap_or(default_budget)
            .clamp(64, 8000);
        let scan_messages = req
            .get("scan_messages")
            .and_then(Json::as_u64)
            .map(|v| v as usize)
            .unwrap_or(default_scan)
            .clamp(1, world_lore::MAX_SCAN_MESSAGES);
        let turn_id = opt_str(req, "turn_id").unwrap_or("preview").to_string();
        let sources = self.lore_sources_for_session(&s)?;
        let query = world_lore::LoreQuery {
            card_id: if s.card_id.is_empty() {
                None
            } else {
                Some(s.card_id.clone())
            },
            text,
            seed: format!("{}:{}", world.state.world_id, world.state.seed),
            turn_id,
            message_index,
            budget_chars,
            scan_messages,
            state_terms: world_lore::state_recall_terms(&world.state),
            ..world_lore::LoreQuery::default()
        };
        let slice = world_lore::query_lore(&sources, &query, Some(&state));
        let hits: Vec<Json> = slice
            .hits
            .iter()
            .map(|hit| {
                Json::object(vec![
                    ("card_id", Json::from(hit.card_id.clone())),
                    ("lore_id", Json::from(hit.lore_id.clone())),
                    ("entry_id", Json::from(hit.entry_id.clone())),
                    ("priority", Json::from(hit.priority)),
                    ("content", Json::from(hit.content.clone())),
                ])
            })
            .collect();
        let activations: Vec<Json> = slice
            .hits
            .iter()
            .filter_map(|hit| {
                let entry = sources
                    .iter()
                    .find(|source| {
                        source.card_id == hit.card_id && source.book.lore_id == hit.lore_id
                    })?
                    .book
                    .entries
                    .iter()
                    .find(|entry| entry.id == hit.entry_id)?;
                let timed = entry.timed.as_ref()?;
                if timed.sticky <= 0 && timed.cooldown <= 0 {
                    return None;
                }
                Some(Json::object(vec![
                    ("card_id", Json::from(hit.card_id.clone())),
                    ("lore_id", Json::from(hit.lore_id.clone())),
                    ("entry_id", Json::from(hit.entry_id.clone())),
                    ("sticky", Json::from(timed.sticky)),
                    ("cooldown", Json::from(timed.cooldown)),
                ]))
            })
            .collect();
        let rendered = slice
            .hits
            .iter()
            .map(|hit| format!("[lore:{}] {}", hit.entry_id, hit.content.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Json::object(vec![
            ("text", Json::from(rendered)),
            ("hits", Json::Array(hits)),
            ("activations", Json::Array(activations)),
            ("scan_messages", Json::from(scan_messages as u64)),
            ("message_index", Json::from(message_index)),
        ]))
    }

    fn list_themes(&mut self) -> Result<Json, FfiError> {
        let reg = self.load_themes();
        Ok(Json::object(vec![
            ("themes", reg.to_json()),
            (
                "active",
                self.active_theme
                    .clone()
                    .map(Json::from)
                    .unwrap_or(Json::Null),
            ),
        ]))
    }

    fn import_theme(&mut self, req: &Json) -> Result<Json, FfiError> {
        let pack_json = req.get("theme").cloned().unwrap_or_else(|| req.clone());
        let pack =
            ThemePack::from_json(&pack_json).map_err(|e| verr("THEME_INVALID", e.message))?;
        let mut reg = self.load_themes();
        reg.insert(pack.clone())
            .map_err(|e| verr("THEME_INVALID", e.message))?;
        self.save_themes(&reg)?;
        Ok(pack.to_json())
    }

    fn apply_theme(&mut self, req: &Json) -> Result<Json, FfiError> {
        let id = req_str(req, "theme_id")?.to_string();
        let reg = self.load_themes();
        let resolved = reg
            .resolve(&id)
            .map_err(|e| verr("THEME_INVALID", e.message))?;
        self.active_theme = Some(id.clone());
        if let Ok(mut s) = self.session(req) {
            s.theme_id = Some(id.clone());
            self.sessions.insert(s.session_id.clone(), s);
        }
        self.save_index()?;
        Ok(Json::object(vec![
            ("theme_id", Json::from(id)),
            ("resolved", resolved.to_json()),
        ]))
    }

    fn remove_theme(&mut self, req: &Json) -> Result<Json, FfiError> {
        let id = req_str(req, "theme_id")?.to_string();
        let mut reg = self.load_themes();
        if !reg.remove(&id) {
            return Err(FfiError::NotFound("主题不存在".into()));
        }
        self.save_themes(&reg)?;
        if self.active_theme.as_deref() == Some(id.as_str()) {
            self.active_theme = None;
        }
        let mut changed = false;
        for s in self.sessions.values_mut() {
            if s.theme_id.as_deref() == Some(id.as_str()) {
                s.theme_id = None;
                changed = true;
            }
        }
        if changed || self.active_theme.is_none() {
            self.save_index()?;
        }
        Ok(Json::object(vec![
            ("theme_id", Json::from(id)),
            ("removed", Json::from(true)),
        ]))
    }

    fn export_chat(&mut self, req: &Json) -> Result<Json, FfiError> {
        let s = self.session(req)?;
        let save = self.save_of(&s)?;
        let fmt = opt_str(req, "format").unwrap_or("jsonl");
        let msgs = save
            .list_messages(opt_str(req, "chat_session").unwrap_or(&s.session_id))
            .map_err(store_err)?;
        let text = if fmt == "txt" {
            msgs.iter()
                .map(|m| format!("【{}】{}\n", m.role.as_str(), m.text))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            msgs.iter()
                .map(|m| m.to_json().to_json_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(Json::object(vec![
            ("format", Json::from(fmt)),
            ("filename", Json::from(format!("{}.{}", s.session_id, fmt))),
            ("content", Json::from(text)),
        ]))
    }

    fn export_backup(&mut self) -> Result<Json, FfiError> {
        let mut files: Vec<Json> = Vec::new();
        collect_backup_files(&self.root, &self.root, &mut files)?;
        let backup = Json::object(vec![
            ("format", Json::from("weilan-backup-v1")),
            ("created_at", Json::from(now_iso8601())),
            ("contains_keys", Json::from(false)),
            ("files", Json::Array(files)),
        ]);
        Ok(Json::object(vec![
            ("backup", backup.clone()),
            ("content", Json::from(backup.to_json_string())),
        ]))
    }

    fn import_backup(&mut self, req: &Json) -> Result<Json, FfiError> {
        let value = if let Some(s) = opt_str(req, "content") {
            parse_str(s).map_err(|_| verr("INVALID_BACKUP", "备份格式非法"))?
        } else if let Some(v) = req.get("backup") {
            v.clone()
        } else {
            return Err(verr("MISSING_FIELD", "缺少备份内容"));
        };
        if value.get("format").and_then(Json::as_str) != Some("weilan-backup-v1") {
            return Err(verr("INVALID_BACKUP", "备份格式版本不支持"));
        }
        if value.get("contains_keys").and_then(Json::as_bool) != Some(false) {
            return Err(verr("BACKUP_HAS_KEYS", "备份含密钥标记，拒绝导入"));
        }
        let files = value
            .get("files")
            .and_then(Json::as_array)
            .ok_or_else(|| verr("INVALID_BACKUP", "备份缺少文件清单"))?;
        let mut staged: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        for f in files {
            let rel = f.get("path").and_then(Json::as_str).unwrap_or("");
            if rel.is_empty()
                || rel.contains("..")
                || rel.starts_with('/')
                || rel.contains('\\')
                || rel.contains("secret")
            {
                return Err(verr("INVALID_BACKUP_PATH", "备份路径非法"));
            }
            let data = f.get("data").and_then(Json::as_str).unwrap_or("");
            let bytes =
                decode_base64(data).map_err(|_| verr("INVALID_BACKUP", "备份文件编码非法"))?;
            staged.push((self.root.join(rel), bytes));
        }
        for (path, bytes) in staged {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|_| FfiError::Io("恢复目录失败".into()))?;
            }
            fs::write(&path, &bytes).map_err(|_| FfiError::Io("恢复文件失败".into()))?;
        }
        self.reload_index();
        Ok(Json::object(vec![
            ("restored", Json::from(true)),
            ("contains_keys", Json::from(false)),
            ("files", Json::from(files.len() as u64)),
        ]))
    }
}

fn collect_backup_files(root: &Path, dir: &Path, out: &mut Vec<Json>) -> Result<(), FfiError> {
    let entries = fs::read_dir(dir).map_err(|_| FfiError::Io("读取数据目录失败".into()))?;
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "backups" || name.starts_with("secret") || name.contains("keychain") {
            continue;
        }
        if p.is_dir() {
            collect_backup_files(root, &p, out)?;
        } else if p.is_file() {
            let bytes = fs::read(&p).map_err(|_| FfiError::Io("读取备份文件失败".into()))?;
            if let Ok(rel) = p.strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                out.push(Json::object(vec![
                    ("path", Json::from(rel)),
                    ("data", Json::from(encode_base64(&bytes))),
                ]));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod v02_s6_tests {
    use super::*;

    #[test]
    fn s6_observability_renders_integer_relationship_stage() {
        let mut relationships = BTreeMap::new();
        relationships.insert(
            "player->npc".to_string(),
            Json::object(vec![
                ("from_id", Json::from("player")),
                ("to_id", Json::from("npc")),
                ("stage", Json::from(2i64)),
                ("quality", Json::object(vec![("trust", Json::from(40i64))])),
            ]),
        );
        let state = WorldState {
            world_id: "w-s6".to_string(),
            seed: "seed".to_string(),
            rev: 1,
            tick: 0,
            clock_minutes: 0,
            variables: BTreeMap::new(),
            entities: BTreeMap::new(),
            relationships,
            events: Vec::new(),
            counters: BTreeMap::new(),
        };
        let obs = build_s6_observability(&state, None);
        let rels = obs
            .get("relationships")
            .and_then(Json::as_array)
            .expect("relationships 数组");
        assert_eq!(
            rels[0].get("stage").and_then(Json::as_str),
            Some("2"),
            "整数阶段应转成可读字符串"
        );
    }
}

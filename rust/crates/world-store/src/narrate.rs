// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M4 持久化：草稿/候选/消息/摘要/档案（content.db v3 与 save_<id>.db v3）。
//!
//! 全部走类型化接口；`commit_turn` 所需的写操作都在 [`Tx`] 上提供，保证单事务提交。
#![forbid(unsafe_code)]

use crate::Tx;
use crate::content::ContentStore;
use crate::error::StoreError;
use crate::save::SaveStore;
use crate::sqlite_ffi::Step;
use std::collections::BTreeMap;
use world_core::json::parse_str;
use world_core::records::{
    ChatMessage, ConnectionProfile, DraftStatus, MemorySummary, MessageRole, ParseStatus,
    PromptProfile, ReplyVariant, TurnDraft,
};
use world_core::{Json, now_iso8601};
use world_lore::LoreState;

const META_LORE_STATE: &str = "lore_state";
const META_EPOCH: &str = "epoch";
const META_BUSY_DRAFT: &str = "busy_draft";
const META_BOUND_PROFILE: &str = "bound_profile_id";

fn parse_json(raw: &str, context: &str) -> Result<Json, StoreError> {
    parse_str(raw).map_err(|err| StoreError::io(format!("{context} JSON 损坏：{err}")))
}

// ---------------------------------------------------------------------------
// content.db：连接档案 / 提示词档案
// ---------------------------------------------------------------------------

impl ContentStore {
    /// 写入（或更新）连接档案：先校验，拒绝明文 `api_key`/`apiKey`/`password`；只存 `secret_ref`。
    pub fn upsert_connection_profile(&self, profile: &ConnectionProfile) -> Result<(), StoreError> {
        profile
            .validate()
            .map_err(|err| StoreError::validation(format!("{}：{}", err.code, err.message)))?;
        let tx = Tx::begin_immediate(&self.conn)?;
        tx.upsert_connection_profile(profile)?;
        tx.commit()
    }

    /// 直接按 JSON 校验并写入连接档案（用于导入/配置页入口）。
    pub fn upsert_connection_profile_json(
        &self,
        value: &Json,
    ) -> Result<ConnectionProfile, StoreError> {
        let profile = ConnectionProfile::from_json(value)
            .map_err(|err| StoreError::validation(format!("{}：{}", err.code, err.message)))?;
        self.upsert_connection_profile(&profile)?;
        Ok(profile)
    }

    pub fn get_connection_profile(
        &self,
        profile_id: &str,
    ) -> Result<Option<ConnectionProfile>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT profile_json FROM connection_profiles WHERE profile_id = ?1")?;
        stmt.bind_text(1, profile_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        let raw = stmt.column_text(0);
        let value = parse_json(&raw, "连接档案")?;
        let profile = ConnectionProfile::from_json(&value)
            .map_err(|err| StoreError::io(format!("连接档案校验失败：{}", err.code)))?;
        Ok(Some(profile))
    }

    pub fn list_connection_profiles(&self) -> Result<Vec<ConnectionProfile>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT profile_json FROM connection_profiles ORDER BY profile_id ASC")?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            let raw = stmt.column_text(0);
            let value = parse_json(&raw, "连接档案")?;
            let profile = ConnectionProfile::from_json(&value)
                .map_err(|err| StoreError::io(format!("连接档案校验失败：{}", err.code)))?;
            out.push(profile);
        }
        Ok(out)
    }

    pub fn delete_connection_profile(&self, profile_id: &str) -> Result<(), StoreError> {
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare("DELETE FROM connection_profiles WHERE profile_id = ?1")?;
            stmt.bind_text(1, profile_id)?;
            stmt.execute()?;
        }
        if tx.changes() == 0 {
            return Err(StoreError::not_found("连接档案不存在"));
        }
        tx.commit()
    }

    /// 写入（或更新）提示词档案：只允许四个受控槽位。
    pub fn upsert_prompt_profile(&self, profile: &PromptProfile) -> Result<(), StoreError> {
        profile
            .validate()
            .map_err(|err| StoreError::validation(format!("{}：{}", err.code, err.message)))?;
        let tx = Tx::begin_immediate(&self.conn)?;
        tx.upsert_prompt_profile(profile)?;
        tx.commit()
    }

    pub fn upsert_prompt_profile_json(&self, value: &Json) -> Result<PromptProfile, StoreError> {
        let profile = PromptProfile::from_json(value)
            .map_err(|err| StoreError::validation(format!("{}：{}", err.code, err.message)))?;
        self.upsert_prompt_profile(&profile)?;
        Ok(profile)
    }

    pub fn get_prompt_profile(
        &self,
        profile_id: &str,
    ) -> Result<Option<PromptProfile>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT profile_json FROM prompt_profiles WHERE profile_id = ?1")?;
        stmt.bind_text(1, profile_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        let raw = stmt.column_text(0);
        let value = parse_json(&raw, "提示词档案")?;
        let profile = PromptProfile::from_json(&value)
            .map_err(|err| StoreError::io(format!("提示词档案校验失败：{}", err.code)))?;
        Ok(Some(profile))
    }

    pub fn list_prompt_profiles(&self) -> Result<Vec<PromptProfile>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT profile_json FROM prompt_profiles ORDER BY profile_id ASC")?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            let raw = stmt.column_text(0);
            let value = parse_json(&raw, "提示词档案")?;
            let profile = PromptProfile::from_json(&value)
                .map_err(|err| StoreError::io(format!("提示词档案校验失败：{}", err.code)))?;
            out.push(profile);
        }
        Ok(out)
    }

    pub fn delete_prompt_profile(&self, profile_id: &str) -> Result<(), StoreError> {
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare("DELETE FROM prompt_profiles WHERE profile_id = ?1")?;
            stmt.bind_text(1, profile_id)?;
            stmt.execute()?;
        }
        if tx.changes() == 0 {
            return Err(StoreError::not_found("提示词档案不存在"));
        }
        tx.commit()
    }
}

// ---------------------------------------------------------------------------
// save_<id>.db：SaveStore 读写入口
// ---------------------------------------------------------------------------

impl SaveStore {
    fn connection_ref(&self) -> Result<&crate::sqlite_ffi::Connection, StoreError> {
        self.conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))
    }

    pub fn insert_draft(&mut self, draft: &TurnDraft) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.insert_draft(draft)?;
        tx.commit()
    }

    pub fn load_draft(&self, draft_id: &str) -> Result<Option<TurnDraft>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT draft_id, session_id, epoch, base_rev, player_input, continues_message_id, \
             selected_variant_id, status, created_at, updated_at \
             FROM turn_drafts WHERE draft_id = ?1",
        )?;
        stmt.bind_text(1, draft_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        let Some(mut draft) = row_to_draft(&stmt)? else {
            return Err(StoreError::io("草稿状态字段损坏"));
        };
        drop(stmt);
        draft.variants = self.list_variants(draft_id)?;
        Ok(Some(draft))
    }

    pub fn list_drafts(&self, session_id: &str) -> Result<Vec<TurnDraft>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT draft_id, session_id, epoch, base_rev, player_input, continues_message_id, \
             selected_variant_id, status, created_at, updated_at \
             FROM turn_drafts WHERE session_id = ?1 ORDER BY created_at ASC, draft_id ASC",
        )?;
        stmt.bind_text(1, session_id)?;
        let mut drafts = Vec::new();
        while stmt.step()? == Step::Row {
            if let Some(draft) = row_to_draft(&stmt)? {
                drafts.push(draft);
            }
        }
        drop(stmt);
        for draft in &mut drafts {
            draft.variants = self.list_variants(&draft.draft_id)?;
        }
        Ok(drafts)
    }

    /// 当前未提交的草稿（`draft` / `ready`），用于忙碌判定。
    pub fn active_draft(&self, session_id: &str) -> Result<Option<TurnDraft>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT draft_id FROM turn_drafts WHERE session_id = ?1 AND status IN ('draft','ready') \
             ORDER BY created_at ASC, draft_id ASC LIMIT 1",
        )?;
        stmt.bind_text(1, session_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        let draft_id = stmt.column_text(0);
        drop(stmt);
        self.load_draft(&draft_id)
    }

    pub fn list_variants(&self, draft_id: &str) -> Result<Vec<ReplyVariant>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT variant_id, draft_id, text_raw, text_display, world_effects_json, parse_status, \
             profile_id, seed, continues_variant_id, lore_activations_json, attempts, note, created_at \
             FROM reply_variants WHERE draft_id = ?1 ORDER BY ordinal ASC, variant_id ASC",
        )?;
        stmt.bind_text(1, draft_id)?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            out.push(row_to_variant(&stmt)?);
        }
        Ok(out)
    }

    pub fn get_variant(&self, variant_id: &str) -> Result<Option<ReplyVariant>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT variant_id, draft_id, text_raw, text_display, world_effects_json, parse_status, \
             profile_id, seed, continues_variant_id, lore_activations_json, attempts, note, created_at \
             FROM reply_variants WHERE variant_id = ?1",
        )?;
        stmt.bind_text(1, variant_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        Ok(Some(row_to_variant(&stmt)?))
    }

    pub fn insert_variant(&mut self, variant: &ReplyVariant) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.insert_variant(variant)?;
        tx.commit()
    }

    pub fn set_draft_status(
        &mut self,
        draft_id: &str,
        status: DraftStatus,
        selected_variant_id: Option<&str>,
    ) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.set_draft_status(draft_id, status, selected_variant_id)?;
        tx.commit()
    }

    /// 草稿阶段编辑玩家输入：更新输入并清空旧候选（旧 variants 失效）。
    pub fn update_draft_input_and_clear_variants(
        &mut self,
        draft_id: &str,
        player_input: &str,
    ) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.update_draft_input(draft_id, player_input)?;
        tx.delete_variants(draft_id)?;
        tx.set_draft_status(draft_id, DraftStatus::Draft, None)?;
        tx.commit()
    }

    pub fn insert_message(&mut self, message: &ChatMessage) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.insert_message(message)?;
        tx.commit()
    }

    pub fn list_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT message_id, session_id, role, speaker_id, text, raw_text, included_in_context, \
             turn_id, variant_id, created_at FROM chat_messages WHERE session_id = ?1 \
             ORDER BY seq ASC, message_id ASC",
        )?;
        stmt.bind_text(1, session_id)?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            out.push(row_to_message(&stmt)?);
        }
        Ok(out)
    }

    pub fn get_message(&self, message_id: &str) -> Result<Option<ChatMessage>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT message_id, session_id, role, speaker_id, text, raw_text, included_in_context, \
             turn_id, variant_id, created_at FROM chat_messages WHERE message_id = ?1",
        )?;
        stmt.bind_text(1, message_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        Ok(Some(row_to_message(&stmt)?))
    }

    /// 提交后编辑正文：只改显示文本 `text`，不动 `raw_text`、提议与世界状态。
    pub fn update_message_display(
        &mut self,
        message_id: &str,
        text: &str,
    ) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.update_message_display(message_id, text)?;
        tx.commit()
    }

    pub fn set_message_included(
        &mut self,
        message_id: &str,
        included: bool,
    ) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.set_message_included(message_id, included)?;
        tx.commit()
    }

    pub fn delete_message(&mut self, message_id: &str) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.delete_message(message_id)?;
        tx.commit()
    }

    pub fn insert_summary(&mut self, summary: &MemorySummary) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.insert_summary(summary)?;
        tx.commit()
    }

    pub fn list_summaries(&self, session_id: &str) -> Result<Vec<MemorySummary>, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare(
            "SELECT summary_id, session_id, covers_json, text, source_rev, created_at, generator \
             FROM memory_summaries WHERE session_id = ?1 ORDER BY created_at ASC, summary_id ASC",
        )?;
        stmt.bind_text(1, session_id)?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            out.push(row_to_summary(&stmt)?);
        }
        Ok(out)
    }

    pub fn latest_summary(&self, session_id: &str) -> Result<Option<MemorySummary>, StoreError> {
        let mut all = self.list_summaries(session_id)?;
        Ok(all.pop())
    }

    /// 读取 Sticky/Cooldown 窗口状态（只读；仅 commit_turn 会写）。
    pub fn lore_state(&self) -> Result<LoreState, StoreError> {
        let Some(raw) = self.meta(META_LORE_STATE)? else {
            return Ok(LoreState::default());
        };
        let value = parse_json(&raw, "LoreState")?;
        Ok(lore_state_from_json(&value))
    }

    pub fn get_counter(&self, name: &str) -> Result<u64, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt = conn.prepare("SELECT value FROM state_counters WHERE name = ?1")?;
        stmt.bind_text(1, name)?;
        if stmt.step()? == Step::Row {
            Ok(stmt.column_i64(0).max(0) as u64)
        } else {
            Ok(0)
        }
    }

    /// 已提交消息计数（世界书 Sticky/Cooldown 按它推进；草稿/Swipe 不推进）。
    pub fn committed_message_count(&self) -> Result<u64, StoreError> {
        self.get_counter("committed_messages")
    }

    /// 初始化或读取会话 epoch：首次写入并返回传入值；已存在则返回原值供调用方比对。
    pub fn init_or_get_epoch(&mut self, epoch: u64) -> Result<u64, StoreError> {
        if let Some(existing) = self.meta(META_EPOCH)? {
            return existing
                .parse::<u64>()
                .map_err(|_| StoreError::io("epoch 元数据损坏"));
        }
        let tx = self.begin()?;
        tx.set_meta(META_EPOCH, &epoch.to_string())?;
        tx.commit()?;
        Ok(epoch)
    }

    pub fn busy_draft(&self) -> Result<Option<String>, StoreError> {
        self.meta(META_BUSY_DRAFT)
    }

    pub fn set_busy_draft(&mut self, draft_id: Option<&str>) -> Result<(), StoreError> {
        let tx = self.begin()?;
        match draft_id {
            Some(id) => tx.set_meta(META_BUSY_DRAFT, id)?,
            None => tx.delete_meta(META_BUSY_DRAFT)?,
        }
        tx.commit()
    }

    pub fn bound_profile_id(&self) -> Result<Option<String>, StoreError> {
        self.meta(META_BOUND_PROFILE)
    }

    /// 绑定会话连接档案：只影响下一回合/下一 variant，不打断在途请求。
    pub fn set_bound_profile_id(&mut self, profile_id: Option<&str>) -> Result<(), StoreError> {
        let tx = self.begin()?;
        match profile_id {
            Some(id) => tx.set_meta(META_BOUND_PROFILE, id)?,
            None => tx.delete_meta(META_BOUND_PROFILE)?,
        }
        tx.commit()
    }

    /// 分支复制后把聊天消息归属到子会话（只改子副本；返回迁移行数）。
    pub fn reassign_session_messages(
        &self,
        old_session_id: &str,
        new_session_id: &str,
    ) -> Result<u64, StoreError> {
        let conn = self.connection_ref()?;
        let mut stmt =
            conn.prepare("UPDATE chat_messages SET session_id = ?2 WHERE session_id = ?1")?;
        stmt.bind_text(1, old_session_id)?;
        stmt.bind_text(2, new_session_id)?;
        stmt.execute()?;
        Ok(conn.changes().max(0) as u64)
    }
}

fn row_to_draft(stmt: &crate::sqlite_ffi::Statement<'_>) -> Result<Option<TurnDraft>, StoreError> {
    let status_raw = stmt.column_text(7);
    let Some(status) = DraftStatus::parse(&status_raw) else {
        return Ok(None);
    };
    Ok(Some(TurnDraft {
        draft_id: stmt.column_text(0),
        session_id: stmt.column_text(1),
        epoch: stmt.column_i64(2).max(0) as u64,
        base_rev: stmt.column_i64(3).max(0) as u64,
        player_input: stmt.column_text(4),
        continues_message_id: stmt.column_opt_text(5),
        selected_variant_id: stmt.column_opt_text(6),
        status,
        variants: Vec::new(),
        created_at: stmt.column_text(8),
        updated_at: stmt.column_text(9),
    }))
}

fn row_to_variant(stmt: &crate::sqlite_ffi::Statement<'_>) -> Result<ReplyVariant, StoreError> {
    let effects_json = parse_json(&stmt.column_text(4), "world_effects")?;
    let effects_arr = effects_json
        .as_array()
        .ok_or_else(|| StoreError::io("world_effects 不是数组"))?;
    let mut world_effects = Vec::new();
    for item in effects_arr {
        world_effects.push(
            world_core::WorldEffect::from_json(item)
                .map_err(|err| StoreError::io(format!("world_effects 损坏：{}", err.code)))?,
        );
    }
    let status_raw = stmt.column_text(5);
    let parse_status =
        ParseStatus::parse(&status_raw).ok_or_else(|| StoreError::io("parse_status 损坏"))?;
    let activations_json = parse_json(&stmt.column_text(9), "lore_activations")?;
    let mut lore_activations = Vec::new();
    if let Some(items) = activations_json.as_array() {
        for item in items {
            lore_activations.push(
                world_core::LoreActivation::from_json(item).map_err(|err| {
                    StoreError::io(format!("lore_activations 损坏：{}", err.code))
                })?,
            );
        }
    }
    Ok(ReplyVariant {
        variant_id: stmt.column_text(0),
        draft_id: stmt.column_text(1),
        text_raw: stmt.column_text(2),
        text_display: stmt.column_text(3),
        world_effects,
        parse_status,
        profile_id: stmt.column_opt_text(6),
        seed: if stmt.column_is_null(7) {
            None
        } else {
            Some(stmt.column_i64(7))
        },
        continues_variant_id: stmt.column_opt_text(8),
        lore_activations,
        attempts: stmt.column_i64(10).max(1) as u32,
        note: stmt.column_opt_text(11),
        created_at: stmt.column_text(12),
    })
}

fn row_to_message(stmt: &crate::sqlite_ffi::Statement<'_>) -> Result<ChatMessage, StoreError> {
    let role_raw = stmt.column_text(2);
    let role = MessageRole::parse(&role_raw).ok_or_else(|| StoreError::io("消息 role 损坏"))?;
    Ok(ChatMessage {
        message_id: stmt.column_text(0),
        session_id: stmt.column_text(1),
        role,
        speaker_id: stmt.column_opt_text(3),
        text: stmt.column_text(4),
        raw_text: stmt.column_text(5),
        included_in_context: stmt.column_i64(6) != 0,
        turn_id: stmt.column_opt_text(7),
        variant_id: stmt.column_opt_text(8),
        created_at: stmt.column_text(9),
    })
}

fn row_to_summary(stmt: &crate::sqlite_ffi::Statement<'_>) -> Result<MemorySummary, StoreError> {
    let covers_json = parse_json(&stmt.column_text(2), "covers_message_ids")?;
    let covers = covers_json
        .as_array()
        .ok_or_else(|| StoreError::io("covers_message_ids 损坏"))?
        .iter()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect::<Vec<_>>();
    Ok(MemorySummary {
        summary_id: stmt.column_text(0),
        session_id: stmt.column_text(1),
        covers_message_ids: covers,
        text: stmt.column_text(3),
        source_rev: if stmt.column_is_null(4) {
            None
        } else {
            Some(stmt.column_i64(4).max(0) as u64)
        },
        created_at: stmt.column_text(5),
        generator: stmt.column_text(6),
    })
}

pub(crate) fn lore_state_to_json(state: &LoreState) -> Json {
    let mut windows = BTreeMap::new();
    for (key, window) in &state.windows {
        windows.insert(
            key.clone(),
            Json::object(vec![
                ("active_until", Json::from(window.active_until)),
                ("ready_at", Json::from(window.ready_at)),
            ]),
        );
    }
    Json::object(vec![("windows", Json::Object(windows))])
}

pub(crate) fn lore_state_from_json(value: &Json) -> LoreState {
    let mut state = LoreState::default();
    if let Some(windows) = value.get("windows").and_then(Json::as_object) {
        for (key, item) in windows {
            let active_until = item.get("active_until").and_then(Json::as_i64).unwrap_or(0);
            let ready_at = item.get("ready_at").and_then(Json::as_i64).unwrap_or(0);
            state.windows.insert(
                key.clone(),
                world_lore::TimedWindow {
                    active_until,
                    ready_at,
                },
            );
        }
    }
    state
}

// ---------------------------------------------------------------------------
// Tx：单事务写操作（commit_turn 全部走这里）
// ---------------------------------------------------------------------------

impl<'a> Tx<'a> {
    pub fn upsert_connection_profile(&self, profile: &ConnectionProfile) -> Result<(), StoreError> {
        let json = profile.to_json().to_json_string();
        let mut stmt = self.prepare(
            "INSERT INTO connection_profiles(profile_id, name, profile_json, updated_at) \
             VALUES(?1, ?2, ?3, ?4) \
             ON CONFLICT(profile_id) DO UPDATE SET name = excluded.name, \
             profile_json = excluded.profile_json, updated_at = excluded.updated_at",
        )?;
        stmt.bind_text(1, &profile.profile_id)?;
        stmt.bind_text(2, &profile.name)?;
        stmt.bind_text(3, &json)?;
        stmt.bind_text(4, &now_iso8601())?;
        stmt.execute()
    }

    pub fn upsert_prompt_profile(&self, profile: &PromptProfile) -> Result<(), StoreError> {
        let json = profile.to_json().to_json_string();
        let mut stmt = self.prepare(
            "INSERT INTO prompt_profiles(profile_id, profile_json, updated_at) VALUES(?1, ?2, ?3) \
             ON CONFLICT(profile_id) DO UPDATE SET profile_json = excluded.profile_json, \
             updated_at = excluded.updated_at",
        )?;
        stmt.bind_text(1, &profile.profile_id)?;
        stmt.bind_text(2, &json)?;
        stmt.bind_text(3, &now_iso8601())?;
        stmt.execute()
    }

    pub fn insert_draft(&self, draft: &TurnDraft) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "INSERT INTO turn_drafts(draft_id, session_id, epoch, base_rev, player_input, \
             continues_message_id, selected_variant_id, status, created_at, updated_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        stmt.bind_text(1, &draft.draft_id)?;
        stmt.bind_text(2, &draft.session_id)?;
        stmt.bind_i64(3, draft.epoch as i64)?;
        stmt.bind_i64(4, draft.base_rev as i64)?;
        stmt.bind_text(5, &draft.player_input)?;
        stmt.bind_opt_text(6, draft.continues_message_id.as_deref())?;
        stmt.bind_opt_text(7, draft.selected_variant_id.as_deref())?;
        stmt.bind_text(8, draft.status.as_str())?;
        stmt.bind_text(9, &draft.created_at)?;
        stmt.bind_text(10, &draft.updated_at)?;
        stmt.execute()
    }

    pub fn set_draft_status(
        &self,
        draft_id: &str,
        status: DraftStatus,
        selected_variant_id: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "UPDATE turn_drafts SET status = ?2, selected_variant_id = COALESCE(?3, selected_variant_id), \
             updated_at = ?4 WHERE draft_id = ?1",
        )?;
        stmt.bind_text(1, draft_id)?;
        stmt.bind_text(2, status.as_str())?;
        stmt.bind_opt_text(3, selected_variant_id)?;
        stmt.bind_text(4, &now_iso8601())?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("草稿不存在"));
        }
        Ok(())
    }

    pub fn update_draft_input(&self, draft_id: &str, player_input: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "UPDATE turn_drafts SET player_input = ?2, updated_at = ?3 WHERE draft_id = ?1",
        )?;
        stmt.bind_text(1, draft_id)?;
        stmt.bind_text(2, player_input)?;
        stmt.bind_text(3, &now_iso8601())?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("草稿不存在"));
        }
        Ok(())
    }

    pub fn delete_variants(&self, draft_id: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare("DELETE FROM reply_variants WHERE draft_id = ?1")?;
        stmt.bind_text(1, draft_id)?;
        stmt.execute()
    }

    pub fn insert_variant(&self, variant: &ReplyVariant) -> Result<(), StoreError> {
        let ordinal = {
            let mut stmt = self.prepare(
                "SELECT COALESCE(MAX(ordinal), 0) + 1 FROM reply_variants WHERE draft_id = ?1",
            )?;
            stmt.bind_text(1, &variant.draft_id)?;
            if stmt.step()? == Step::Row {
                stmt.column_i64(0)
            } else {
                1
            }
        };
        let effects_json = Json::Array(variant.world_effects.iter().map(|e| e.to_json()).collect())
            .to_json_string();
        let activations_json = Json::Array(
            variant
                .lore_activations
                .iter()
                .map(|a| a.to_json())
                .collect(),
        )
        .to_json_string();
        let mut stmt = self.prepare(
            "INSERT INTO reply_variants(variant_id, draft_id, ordinal, text_raw, text_display, \
             world_effects_json, parse_status, profile_id, seed, continues_variant_id, \
             lore_activations_json, attempts, note, created_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?;
        stmt.bind_text(1, &variant.variant_id)?;
        stmt.bind_text(2, &variant.draft_id)?;
        stmt.bind_i64(3, ordinal)?;
        stmt.bind_text(4, &variant.text_raw)?;
        stmt.bind_text(5, &variant.text_display)?;
        stmt.bind_text(6, &effects_json)?;
        stmt.bind_text(7, variant.parse_status.as_str())?;
        stmt.bind_opt_text(8, variant.profile_id.as_deref())?;
        match variant.seed {
            Some(seed) => stmt.bind_i64(9, seed)?,
            None => stmt.bind_null(9)?,
        }
        stmt.bind_opt_text(10, variant.continues_variant_id.as_deref())?;
        stmt.bind_text(11, &activations_json)?;
        stmt.bind_i64(12, i64::from(variant.attempts))?;
        stmt.bind_opt_text(13, variant.note.as_deref())?;
        stmt.bind_text(14, &variant.created_at)?;
        stmt.execute()
    }

    pub fn insert_message(&self, message: &ChatMessage) -> Result<(), StoreError> {
        let seq = {
            let mut stmt = self.prepare(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM chat_messages WHERE session_id = ?1",
            )?;
            stmt.bind_text(1, &message.session_id)?;
            if stmt.step()? == Step::Row {
                stmt.column_i64(0)
            } else {
                1
            }
        };
        let mut stmt = self.prepare(
            "INSERT INTO chat_messages(message_id, session_id, seq, role, speaker_id, text, \
             raw_text, included_in_context, turn_id, variant_id, created_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )?;
        stmt.bind_text(1, &message.message_id)?;
        stmt.bind_text(2, &message.session_id)?;
        stmt.bind_i64(3, seq)?;
        stmt.bind_text(4, message.role.as_str())?;
        stmt.bind_opt_text(5, message.speaker_id.as_deref())?;
        stmt.bind_text(6, &message.text)?;
        stmt.bind_text(7, &message.raw_text)?;
        stmt.bind_i64(8, if message.included_in_context { 1 } else { 0 })?;
        stmt.bind_opt_text(9, message.turn_id.as_deref())?;
        stmt.bind_opt_text(10, message.variant_id.as_deref())?;
        stmt.bind_text(11, &message.created_at)?;
        stmt.execute()
    }

    pub fn update_message_display(&self, message_id: &str, text: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare("UPDATE chat_messages SET text = ?2 WHERE message_id = ?1")?;
        stmt.bind_text(1, message_id)?;
        stmt.bind_text(2, text)?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("消息不存在"));
        }
        Ok(())
    }

    /// 提交后 Continue：把续写文本追加到既有消息（不新增消息行、不重复计数）。
    pub fn append_message_continuation(
        &self,
        message_id: &str,
        suffix_display: &str,
        suffix_raw: &str,
    ) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "UPDATE chat_messages SET text = text || ?2, raw_text = raw_text || ?3 \
             WHERE message_id = ?1",
        )?;
        stmt.bind_text(1, message_id)?;
        stmt.bind_text(2, suffix_display)?;
        stmt.bind_text(3, suffix_raw)?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("消息不存在"));
        }
        Ok(())
    }

    pub fn set_message_included(&self, message_id: &str, included: bool) -> Result<(), StoreError> {
        let mut stmt = self
            .prepare("UPDATE chat_messages SET included_in_context = ?2 WHERE message_id = ?1")?;
        stmt.bind_text(1, message_id)?;
        stmt.bind_i64(2, if included { 1 } else { 0 })?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("消息不存在"));
        }
        Ok(())
    }

    pub fn delete_message(&self, message_id: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare("DELETE FROM chat_messages WHERE message_id = ?1")?;
        stmt.bind_text(1, message_id)?;
        stmt.execute()?;
        if self.changes() == 0 {
            return Err(StoreError::not_found("消息不存在"));
        }
        Ok(())
    }

    /// 分支复制后把聊天消息归属到子会话（只改子副本；返回迁移行数）。
    pub fn insert_summary(&self, summary: &MemorySummary) -> Result<(), StoreError> {
        let covers = Json::Array(
            summary
                .covers_message_ids
                .iter()
                .cloned()
                .map(Json::from)
                .collect(),
        )
        .to_json_string();
        let mut stmt = self.prepare(
            "INSERT INTO memory_summaries(summary_id, session_id, covers_json, text, source_rev, \
             created_at, generator) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        stmt.bind_text(1, &summary.summary_id)?;
        stmt.bind_text(2, &summary.session_id)?;
        stmt.bind_text(3, &covers)?;
        stmt.bind_text(4, &summary.text)?;
        match summary.source_rev {
            Some(rev) => stmt.bind_i64(5, rev as i64)?,
            None => stmt.bind_null(5)?,
        }
        stmt.bind_text(6, &summary.created_at)?;
        stmt.bind_text(7, &summary.generator)?;
        stmt.execute()
    }

    /// 事务内自增并返回计数器新值。
    pub fn next_counter(&self, name: &str) -> Result<u64, StoreError> {
        let current = {
            let mut stmt = self.prepare("SELECT value FROM state_counters WHERE name = ?1")?;
            stmt.bind_text(1, name)?;
            if stmt.step()? == Step::Row {
                stmt.column_i64(0).max(0) as u64
            } else {
                0
            }
        };
        let next = current.saturating_add(1);
        self.set_counter(name, next)?;
        Ok(next)
    }

    /// 事务内读取计数器（不自增）。
    pub fn get_counter(&self, name: &str) -> Result<u64, StoreError> {
        let mut stmt = self.prepare("SELECT value FROM state_counters WHERE name = ?1")?;
        stmt.bind_text(1, name)?;
        if stmt.step()? == Step::Row {
            Ok(stmt.column_i64(0).max(0) as u64)
        } else {
            Ok(0)
        }
    }

    pub fn set_counter(&self, name: &str, value: u64) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "INSERT INTO state_counters(name, value) VALUES(?1, ?2) \
             ON CONFLICT(name) DO UPDATE SET value = excluded.value",
        )?;
        stmt.bind_text(1, name)?;
        stmt.bind_i64(2, value as i64)?;
        stmt.execute()
    }

    pub fn set_lore_state(&self, state: &LoreState) -> Result<(), StoreError> {
        self.set_meta(META_LORE_STATE, &lore_state_to_json(state).to_json_string())
    }

    pub fn delete_meta(&self, key: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare("DELETE FROM save_meta WHERE key = ?1")?;
        stmt.bind_text(1, key)?;
        stmt.execute()
    }
}

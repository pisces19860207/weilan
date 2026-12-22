// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! Persona 库（content.db v2）与存档 Persona 快照绑定（save_<id>.db v2）。
//!
//! - Persona 库与角色卡/世界卡卸载（`remove_card`）隔离：卸载卡不删除 Persona 库；
//! - Persona 删除为彻底删除（无软删、含 private 字段），删除后不可检索；
//! - 存档快照不可变：绑定后记录快照全文与内容哈希，保存时复核；重复绑定返回 Conflict
//!   （TODO：M3+ 再实现玩家中途更换 Persona 的 UI/迁移/分支语义）；
//! - `private_fields` 原样存入本地库；云端导出由 `world_character::Persona::export_for_cloud` 负责。
#![forbid(unsafe_code)]

use crate::error::StoreError;
use crate::sqlite_ffi::{Connection, Step};
use crate::{ContentStore, SaveStore, Tx};
use world_character::{Persona, PersonaSnapshot};
use world_core::json::parse_str;
use world_core::{Json, now_iso8601};

const SAVE_META_PERSONA_SNAPSHOT_ID: &str = "persona_snapshot_id";
const SAVE_META_PERSONA_SNAPSHOT_HASH: &str = "persona_snapshot_hash";
const SAVE_META_PERSONA_ID: &str = "persona_id";

/// Persona 库记录（内容库 `personas` 表一行）。
#[derive(Debug, Clone, PartialEq)]
pub struct PersonaRecord {
    pub persona: Persona,
    pub content_hash: String,
    pub created_at: String,
    pub updated_at: String,
}

impl PersonaRecord {
    pub fn persona_id(&self) -> &str {
        &self.persona.persona_id
    }

    pub fn name(&self) -> &str {
        self.persona.card.name()
    }

    /// 诊断/CLI 输出 JSON（本地完整数据，含 private 字段；不要拿去上云）。
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("persona_id", Json::from(self.persona.persona_id.clone())),
            ("name", Json::from(self.persona.card.name().to_string())),
            ("content_hash", Json::from(self.content_hash.clone())),
            ("created_at", Json::from(self.created_at.clone())),
            ("updated_at", Json::from(self.updated_at.clone())),
            ("persona", self.persona.local_json()),
        ])
    }
}

/// 存档绑定的 Persona 快照（只读视图）。
#[derive(Debug, Clone, PartialEq)]
pub struct BoundPersonaSnapshot {
    /// 存档内自增快照行号。
    pub snapshot_id: i64,
    pub snapshot: PersonaSnapshot,
    pub bound_at: String,
}

impl BoundPersonaSnapshot {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("snapshot_id", Json::from(self.snapshot_id)),
            (
                "persona_id",
                Json::from(self.snapshot.persona_id().to_string()),
            ),
            (
                "source_hash",
                Json::from(self.snapshot.source_hash().to_string()),
            ),
            (
                "content_hash",
                Json::from(self.snapshot.content_hash().to_string()),
            ),
            ("bound_at", Json::from(self.bound_at.clone())),
            ("snapshot", self.snapshot.to_json()),
        ])
    }
}

fn persona_error(err: world_character::CharacterError) -> StoreError {
    StoreError::validation(format!("Persona 校验失败：{}", err.message()))
}

fn encode_record(
    persona: &Persona,
) -> Result<(String, String, String, String, String), StoreError> {
    persona.validate().map_err(persona_error)?;
    let content_hash = persona.content_hash();
    let name = persona.card.name().to_string();
    let persona_json = persona.local_json().to_json_string();
    let overrides_json = Json::Object(persona.world_overrides.clone()).to_json_string();
    let private_json = Json::Array(
        persona
            .private_fields
            .iter()
            .cloned()
            .map(Json::from)
            .collect(),
    )
    .to_json_string();
    Ok((
        name,
        content_hash,
        persona_json,
        overrides_json,
        private_json,
    ))
}

fn read_persona_row(
    stmt: &mut crate::sqlite_ffi::Statement<'_>,
) -> Result<PersonaRecord, StoreError> {
    let persona_id = stmt.column_text(0);
    let name = stmt.column_text(1);
    let content_hash = stmt.column_text(2);
    let persona_json = stmt.column_text(3);
    let created_at = stmt.column_text(4);
    let updated_at = stmt.column_text(5);
    let parsed = parse_str(&persona_json)
        .map_err(|err| StoreError::io(format!("人物库 JSON 损坏：{err}")))?;
    let persona = Persona::from_json(&parsed)
        .map_err(|err| StoreError::io(format!("人物库记录结构损坏：{}", err.message())))?;
    if persona.persona_id != persona_id || persona.card.name() != name {
        return Err(StoreError::io("人物库记录索引列与正文不一致"));
    }
    if persona.content_hash() != content_hash {
        return Err(StoreError::io("人物库内容哈希校验失败"));
    }
    Ok(PersonaRecord {
        persona,
        content_hash,
        created_at,
        updated_at,
    })
}

fn insert_persona_tx(
    tx: &Tx<'_>,
    persona: &Persona,
    created_at: &str,
) -> Result<PersonaRecord, StoreError> {
    let (name, content_hash, persona_json, overrides_json, private_json) = encode_record(persona)?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO personas(persona_id, name, content_hash, persona_json, world_overrides_json, private_fields_json, created_at, updated_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        stmt.bind_text(1, &persona.persona_id)?;
        stmt.bind_text(2, &name)?;
        stmt.bind_text(3, &content_hash)?;
        stmt.bind_text(4, &persona_json)?;
        stmt.bind_text(5, &overrides_json)?;
        stmt.bind_text(6, &private_json)?;
        stmt.bind_text(7, created_at)?;
        stmt.bind_text(8, created_at)?;
        stmt.execute()?;
    }
    Ok(PersonaRecord {
        persona: persona.clone(),
        content_hash,
        created_at: created_at.to_string(),
        updated_at: created_at.to_string(),
    })
}

impl ContentStore {
    /// 创建 Persona；重复 `persona_id` 返回 Conflict（不静默覆盖）。
    pub fn create_persona(&self, persona: &Persona) -> Result<PersonaRecord, StoreError> {
        persona.validate().map_err(persona_error)?;
        if self.persona_exists(&persona.persona_id)? {
            return Err(StoreError::conflict("persona_id 已存在，拒绝覆盖"));
        }
        let now = now_iso8601();
        let tx = Tx::begin_immediate(&self.conn)?;
        let record = insert_persona_tx(&tx, persona, &now)?;
        tx.commit()?;
        Ok(record)
    }

    /// 更新已存在的 Persona；缺失返回 NotFound；校验失败不写入。
    pub fn update_persona(&self, persona: &Persona) -> Result<PersonaRecord, StoreError> {
        persona.validate().map_err(persona_error)?;
        let existing = self
            .load_persona(&persona.persona_id)?
            .ok_or_else(|| StoreError::not_found("Persona 不存在"))?;
        let (name, content_hash, persona_json, overrides_json, private_json) =
            encode_record(persona)?;
        let now = now_iso8601();
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE personas SET name = ?1, content_hash = ?2, persona_json = ?3, \
                 world_overrides_json = ?4, private_fields_json = ?5, updated_at = ?6 \
                 WHERE persona_id = ?7",
            )?;
            stmt.bind_text(1, &name)?;
            stmt.bind_text(2, &content_hash)?;
            stmt.bind_text(3, &persona_json)?;
            stmt.bind_text(4, &overrides_json)?;
            stmt.bind_text(5, &private_json)?;
            stmt.bind_text(6, &now)?;
            stmt.bind_text(7, &persona.persona_id)?;
            stmt.execute()?;
        }
        if tx.changes() == 0 {
            return Err(StoreError::not_found("Persona 不存在"));
        }
        tx.commit()?;
        Ok(PersonaRecord {
            persona: persona.clone(),
            content_hash,
            created_at: existing.created_at,
            updated_at: now,
        })
    }

    /// 读取 Persona（不存在返回 `None`）。
    pub fn load_persona(&self, persona_id: &str) -> Result<Option<PersonaRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT persona_id, name, content_hash, persona_json, created_at, updated_at \
             FROM personas WHERE persona_id = ?1",
        )?;
        stmt.bind_text(1, persona_id)?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        Ok(Some(read_persona_row(&mut stmt)?))
    }

    /// 列出全部 Persona（按 persona_id 排序）。
    pub fn list_personas(&self) -> Result<Vec<PersonaRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT persona_id, name, content_hash, persona_json, created_at, updated_at \
             FROM personas ORDER BY persona_id ASC",
        )?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            out.push(read_persona_row(&mut stmt)?);
        }
        Ok(out)
    }

    /// 彻底删除 Persona（含 private 字段；无软删）；不存在返回 NotFound。
    pub fn delete_persona(&self, persona_id: &str) -> Result<PersonaRecord, StoreError> {
        let existing = self
            .load_persona(persona_id)?
            .ok_or_else(|| StoreError::not_found("Persona 不存在"))?;
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare("DELETE FROM personas WHERE persona_id = ?1")?;
            stmt.bind_text(1, persona_id)?;
            stmt.execute()?;
        }
        if tx.changes() == 0 {
            return Err(StoreError::not_found("Persona 不存在"));
        }
        tx.commit()?;
        Ok(existing)
    }

    /// Persona 是否存在。
    pub fn persona_exists(&self, persona_id: &str) -> Result<bool, StoreError> {
        Ok(self.load_persona(persona_id)?.is_some())
    }

    /// 库内 Persona 行数（测试与诊断用）。
    pub fn persona_count(&self) -> Result<u64, StoreError> {
        count_rows(&self.conn, "SELECT COUNT(*) FROM personas")
    }

    #[cfg(test)]
    pub(crate) fn insert_persona_tx_for_test(
        &self,
        tx: &Tx<'_>,
        persona: &Persona,
    ) -> Result<PersonaRecord, StoreError> {
        insert_persona_tx(tx, persona, &now_iso8601())
    }
}

impl SaveStore {
    /// 把 Persona 快照绑定到当前存档（单事务，`BEGIN IMMEDIATE`）。
    ///
    /// 绑定后不可变：重复绑定返回 Conflict（TODO：M3+ 再实现中途更换 Persona 的迁移/分支语义）。
    pub fn bind_persona_snapshot(
        &mut self,
        snapshot: &PersonaSnapshot,
        bound_at: Option<&str>,
    ) -> Result<BoundPersonaSnapshot, StoreError> {
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))?;
        if self.meta(SAVE_META_PERSONA_SNAPSHOT_ID)?.is_some() {
            return Err(StoreError::conflict(
                "存档已绑定 Persona 快照；M2 不支持中途更换 Persona",
            ));
        }
        let bound_at = bound_at.map(str::to_string).unwrap_or_else(now_iso8601);
        let snapshot_json = snapshot.to_json().to_json_string();
        let tx = Tx::begin_immediate(conn)?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO persona_snapshots(persona_id, source_hash, content_hash, snapshot_json, bound_at) \
                 VALUES(?1, ?2, ?3, ?4, ?5)",
            )?;
            stmt.bind_text(1, snapshot.persona_id())?;
            stmt.bind_text(2, snapshot.source_hash())?;
            stmt.bind_text(3, snapshot.content_hash())?;
            stmt.bind_text(4, &snapshot_json)?;
            stmt.bind_text(5, &bound_at)?;
            stmt.execute()?;
        }
        let snapshot_id = {
            let mut stmt = tx.prepare("SELECT last_insert_rowid()")?;
            if stmt.step()? == Step::Row {
                stmt.column_i64(0)
            } else {
                0
            }
        };
        tx.set_meta(SAVE_META_PERSONA_SNAPSHOT_ID, &snapshot_id.to_string())?;
        tx.set_meta(SAVE_META_PERSONA_SNAPSHOT_HASH, snapshot.content_hash())?;
        tx.set_meta(SAVE_META_PERSONA_ID, snapshot.persona_id())?;
        tx.commit()?;
        Ok(BoundPersonaSnapshot {
            snapshot_id,
            snapshot: snapshot.clone(),
            bound_at,
        })
    }

    /// 读取当前存档绑定的 Persona 快照（未绑定返回 `None`）；读取时复核内容哈希。
    pub fn load_persona_snapshot(&self) -> Result<Option<BoundPersonaSnapshot>, StoreError> {
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))?;
        let Some(raw_id) = self.meta(SAVE_META_PERSONA_SNAPSHOT_ID)? else {
            return Ok(None);
        };
        let snapshot_id: i64 = raw_id
            .parse()
            .map_err(|_| StoreError::io("存档 Persona 快照指针损坏"))?;
        let recorded_hash = self.meta(SAVE_META_PERSONA_SNAPSHOT_HASH)?;
        let mut stmt = conn.prepare(
            "SELECT content_hash, snapshot_json, bound_at FROM persona_snapshots WHERE snapshot_id = ?1",
        )?;
        stmt.bind_i64(1, snapshot_id)?;
        if stmt.step()? != Step::Row {
            return Err(StoreError::io("存档 Persona 快照记录缺失"));
        }
        let content_hash = stmt.column_text(0);
        let snapshot_json = stmt.column_text(1);
        let bound_at = stmt.column_text(2);
        drop(stmt);
        let parsed = parse_str(&snapshot_json)
            .map_err(|err| StoreError::io(format!("Persona 快照 JSON 损坏：{err}")))?;
        let snapshot = PersonaSnapshot::from_json(&parsed)
            .map_err(|err| StoreError::io(format!("Persona 快照损坏：{}", err.message())))?;
        if snapshot.content_hash() != content_hash
            || recorded_hash.as_deref() != Some(snapshot.content_hash())
        {
            return Err(StoreError::io("Persona 快照内容哈希校验失败"));
        }
        Ok(Some(BoundPersonaSnapshot {
            snapshot_id,
            snapshot,
            bound_at,
        }))
    }

    /// 存档内 Persona 快照行数（测试与诊断用）。
    pub fn persona_snapshot_rows(&self) -> Result<u64, StoreError> {
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))?;
        count_rows(conn, "SELECT COUNT(*) FROM persona_snapshots")
    }
}

fn count_rows(conn: &Connection, sql: &str) -> Result<u64, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    if stmt.step()? == Step::Row {
        Ok(stmt.column_i64(0) as u64)
    } else {
        Ok(0)
    }
}

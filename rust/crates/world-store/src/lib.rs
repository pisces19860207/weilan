// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜最小持久层（M1，B 路线：手写 C ABI 动态加载系统 SQLite，零第三方 crate）。
//!
//! 对外只暴露类型化接口：`Store` / `ContentStore` / `SaveStore` / `Tx` / `Migration` /
//! `CascadeDeletePlan`；不暴露裸 SQL 或裸数据库句柄（见 ADR-0003）。
//!
//! `unsafe` 边界：仅 `sqlite_loader.rs`（动态库加载）与 `sqlite_ffi.rs`（C ABI 最小声明与包装）
//! 允许 `unsafe`；其余模块文件顶部保持 `#![forbid(unsafe_code)]`。
#![deny(unsafe_op_in_unsafe_fn)]

mod content;
mod error;
mod migration;
mod narrate;
mod persona;
mod save;
mod sqlite_ffi;
mod sqlite_loader;
#[cfg(test)]
mod tests;

pub use content::{
    CardImportResult, CardStats, CardSummary, CascadeDeletePlan, CascadeDeleteReport, ContentStore,
    LoreImportOutcome,
};
pub use error::StoreError;
pub use migration::Migration;
pub use persona::{BoundPersonaSnapshot, PersonaRecord};
pub use save::{RollbackOutcome, SaveCounts, SaveStateRecord, SaveStore, SnapshotInfo};
pub use sqlite_loader::{SQLITE_LIB_ENV, SqliteRuntimeInfo, sqlite_runtime_info};

use sqlite_ffi::{Connection, Statement};
use std::fs;
use std::path::{Path, PathBuf};
use world_card::ImportedPackage;

/// 单个数据库连接上的写事务（`BEGIN IMMEDIATE`；未 `commit` 即 `Drop` 时自动 `ROLLBACK`）。
pub struct Tx<'a> {
    conn: &'a Connection,
    active: bool,
}

impl<'a> Tx<'a> {
    pub(crate) fn begin_immediate(conn: &'a Connection) -> Result<Self, StoreError> {
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        Ok(Self { conn, active: true })
    }

    pub(crate) fn execute_batch(&self, sql: &str) -> Result<(), StoreError> {
        self.conn.execute_batch(sql)
    }

    pub(crate) fn prepare(&self, sql: &str) -> Result<Statement<'_>, StoreError> {
        self.conn.prepare(sql)
    }

    pub(crate) fn changes(&self) -> i32 {
        self.conn.changes()
    }

    /// 提交事务；之后 Drop 不再回滚。
    pub fn commit(mut self) -> Result<(), StoreError> {
        if self.active {
            self.conn.execute_batch("COMMIT;")?;
            self.active = false;
        }
        Ok(())
    }

    /// 显式回滚事务。
    pub fn rollback(mut self) -> Result<(), StoreError> {
        if self.active {
            self.conn.execute_batch("ROLLBACK;")?;
            self.active = false;
        }
        Ok(())
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.conn.execute_batch("ROLLBACK;");
            self.active = false;
        }
    }
}

/// 存储根目录入口：`content.db`（内容包）+ `save_<id>.db`（动态存档）隔离落地。
pub struct Store {
    pub(crate) root: PathBuf,
    pub(crate) content: ContentStore,
}

impl Store {
    /// 打开（或初始化）存储根目录：创建目录、打开 `content.db` 并应用迁移。
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(root)
            .map_err(|err| StoreError::io(format!("创建存储目录失败：{err}")))?;
        let content = ContentStore::open(root)?;
        Ok(Self {
            root: root.to_path_buf(),
            content,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn content(&self) -> &ContentStore {
        &self.content
    }

    /// 当前动态加载的系统 SQLite 版本（诊断用）。
    pub fn sqlite_version(&self) -> &str {
        self.content.connection().version()
    }

    /// 当前动态加载的系统 SQLite 库来源（诊断用）。
    pub fn sqlite_loaded_from(&self) -> &str {
        self.content.connection().loaded_from()
    }

    /// 打开一个动态存档 `save_<save_id>.db`（不存在则按迁移创建）。
    pub fn open_save(&self, save_id: &str) -> Result<SaveStore, StoreError> {
        SaveStore::open(&self.root, save_id)
    }

    /// 导入角色卡（V2/V3 JSON/PNG 归一化产物）：内容库 + 资产目录 + 初始动态存档。
    pub fn import_card(&self, package: &ImportedPackage) -> Result<CardImportResult, StoreError> {
        content::import_card_into_store(self, package)
    }

    /// 导入独立世界书（`package` 来自 `world_card::import_lorebook_*`）。
    pub fn import_lorebook(
        &self,
        card_id: Option<&str>,
        package: &ImportedPackage,
    ) -> Result<LoreImportOutcome, StoreError> {
        self.content.import_lorebook(card_id, package)
    }

    pub fn list_cards(&self) -> Result<Vec<CardSummary>, StoreError> {
        self.content.list_cards()
    }

    pub fn card_stats(&self, card_id: &str) -> Result<CardStats, StoreError> {
        self.content.card_stats(card_id)
    }

    /// 生成卸载计划（只读，不改动任何数据）。
    pub fn plan_remove_card(&self, card_id: &str) -> Result<CascadeDeletePlan, StoreError> {
        self.content.plan_remove_card(card_id)
    }

    /// 执行卸载计划（单事务级联清理 + 文件暂存后删除，失败不留半删状态）。
    pub fn execute_remove_card(
        &self,
        plan: CascadeDeletePlan,
    ) -> Result<CascadeDeleteReport, StoreError> {
        self.content.execute_remove_card(plan)
    }

    /// 卸载角色卡并返回清理报告。
    pub fn remove_card(&self, card_id: &str) -> Result<CascadeDeleteReport, StoreError> {
        let plan = self.plan_remove_card(card_id)?;
        self.execute_remove_card(plan)
    }

    /// 清理某个会话动态存档（`save_<save_id>.db*` 与快照目录），返回已删文件相对路径。
    /// 供上层在卸载卡、删除会话时回收会话存档；不触碰 `content.db` / `sessions.json`。
    pub fn remove_save_files(&self, save_id: &str) -> Result<Vec<String>, StoreError> {
        crate::content::remove_save_artifacts(&self.root, save_id)
    }

    /// 当前世界指针（`meta.current_world`）。
    pub fn current_world(&self) -> Result<Option<String>, StoreError> {
        self.content.get_meta("current_world")
    }

    /// 设置当前世界指针；传 `None` 清除。
    pub fn set_current_world(&self, world_id: Option<&str>) -> Result<(), StoreError> {
        self.content.set_meta("current_world", world_id)
    }

    /// 写入缓存记录（用于 M1 清理断言与后续里程碑）。
    pub fn put_cache(
        &self,
        card_id: &str,
        cache_key: &str,
        value: &world_core::Json,
    ) -> Result<(), StoreError> {
        self.content.put_cache(card_id, cache_key, value)
    }

    /// 写入一条系统事件（用于 M1 清理断言与后续里程碑）。
    #[allow(clippy::too_many_arguments)]
    pub fn record_system_event(
        &self,
        card_id: &str,
        world_id: &str,
        epoch: i64,
        kind: &str,
        title: &str,
        dedupe_key: Option<&str>,
        visibility: &str,
        payload: &world_core::Json,
    ) -> Result<(), StoreError> {
        self.content.record_system_event(
            card_id, world_id, epoch, kind, title, dedupe_key, visibility, payload,
        )
    }

    /// 读取某分区下全部世界书（归一化 JSON）。
    pub fn load_lorebooks(
        &self,
        card_id: &str,
    ) -> Result<Vec<(String, world_core::Json)>, StoreError> {
        self.content.load_lorebooks(card_id)
    }

    // ----- M2：Persona 库（content.db v2），与角色卡/世界卡卸载隔离 -----

    /// 创建 Persona（重复 `persona_id` → Conflict）。
    pub fn create_persona(
        &self,
        persona: &world_character::Persona,
    ) -> Result<PersonaRecord, StoreError> {
        self.content.create_persona(persona)
    }

    /// 更新已存在的 Persona（缺失 → NotFound）。
    pub fn update_persona(
        &self,
        persona: &world_character::Persona,
    ) -> Result<PersonaRecord, StoreError> {
        self.content.update_persona(persona)
    }

    /// 读取 Persona（不存在 → `None`）。
    pub fn load_persona(&self, persona_id: &str) -> Result<Option<PersonaRecord>, StoreError> {
        self.content.load_persona(persona_id)
    }

    /// 列出全部 Persona（按 persona_id 排序）。
    pub fn list_personas(&self) -> Result<Vec<PersonaRecord>, StoreError> {
        self.content.list_personas()
    }

    /// 彻底删除 Persona（含 private 字段；不存在 → NotFound）。
    pub fn delete_persona(&self, persona_id: &str) -> Result<PersonaRecord, StoreError> {
        self.content.delete_persona(persona_id)
    }
}

// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 动态存档 `save_<save_id>.db`：单事务提交、失败回滚、状态持久化、快照（`VACUUM INTO`）
//! 与按快照回滚（替换主库 + 清理 WAL/SHM + 失败恢复）。
#![forbid(unsafe_code)]

use crate::Tx;
use crate::error::StoreError;
use crate::migration::{apply_migrations, save_migrations};
use crate::sqlite_ffi::{Connection, Step};
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use world_core::json::parse_str;
use world_core::{Json, WorldState, now_iso8601};

/// 校验 `save_id` 只含安全字符（避免路径穿越）。
pub(crate) fn validate_save_id(save_id: &str) -> Result<(), StoreError> {
    let ok = !save_id.is_empty()
        && save_id.len() <= 64
        && save_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(StoreError::validation("save_id 非法"))
    }
}

/// 校验快照 id 只含安全字符。
fn validate_snapshot_id(snapshot_id: &str) -> Result<(), StoreError> {
    let ok = !snapshot_id.is_empty()
        && snapshot_id.len() <= 64
        && snapshot_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(StoreError::validation("snapshot_id 非法"))
    }
}

pub(crate) fn save_db_path(root: &Path, save_id: &str) -> PathBuf {
    root.join(format!("save_{save_id}.db"))
}

pub(crate) fn snapshots_dir(root: &Path, save_id: &str) -> PathBuf {
    root.join("snapshots").join(save_id)
}

/// 已持久化的世界状态记录。
#[derive(Debug, Clone, PartialEq)]
pub struct SaveStateRecord {
    pub world_id: String,
    pub rev: u64,
    pub state: WorldState,
    pub content_hash: String,
    pub updated_at: String,
}

/// 快照元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub snapshot_id: String,
    pub world_id: String,
    pub rev: u64,
    pub content_hash: String,
    /// 相对存储根目录的路径：`snapshots/<save_id>/snap_<snapshot_id>.db`
    pub file_name: String,
    pub byte_size: u64,
    pub created_at: String,
}

/// 快照回滚结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RollbackOutcome {
    pub snapshot_id: String,
    pub world_id: String,
    pub rev: u64,
    pub content_hash: String,
    pub wal_removed: bool,
    pub shm_removed: bool,
    pub integrity_ok: bool,
}

/// 存档库行数读数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveCounts {
    pub world_state_rows: u64,
    pub snapshot_rows: u64,
    pub event_rows: u64,
}

/// 动态存档句柄（持有 `save_<save_id>.db` 连接）。
pub struct SaveStore {
    pub(crate) root: PathBuf,
    pub(crate) save_id: String,
    path: PathBuf,
    pub(crate) conn: Option<Connection>,
}

impl std::fmt::Debug for SaveStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveStore")
            .field("save_id", &self.save_id)
            .field("connected", &self.conn.is_some())
            .finish()
    }
}

impl SaveStore {
    /// 打开（或按迁移创建）动态存档 `save_<save_id>.db`。
    pub fn open(root: &Path, save_id: &str) -> Result<Self, StoreError> {
        validate_save_id(save_id)?;
        fs::create_dir_all(root)
            .map_err(|err| StoreError::io(format!("创建存档根目录失败：{err}")))?;
        let path = save_db_path(root, save_id);
        let conn = Connection::open(&path)?;
        apply_migrations(&conn, save_migrations())?;
        Ok(Self {
            root: root.to_path_buf(),
            save_id: save_id.to_string(),
            path,
            conn: Some(conn),
        })
    }

    /// 创建并按初始世界状态初始化存档（供 `Store::import_card` 调用）。
    pub(crate) fn create_initialized(
        root: &Path,
        save_id: &str,
        world_id: &str,
        card_id: &str,
        seed: &str,
        state: &WorldState,
        created_at: &str,
    ) -> Result<Self, StoreError> {
        let store = Self::open(root, save_id)?;
        let conn = store
            .conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))?;
        let tx = Tx::begin_immediate(conn)?;
        tx.set_meta("world_id", world_id)?;
        tx.set_meta("card_id", card_id)?;
        tx.set_meta("seed", seed)?;
        tx.set_meta("created_at", created_at)?;
        tx.save_state(state)?;
        tx.commit()?;
        Ok(store)
    }

    pub fn save_id(&self) -> &str {
        &self.save_id
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn conn(&self) -> Result<&Connection, StoreError> {
        self.conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))
    }

    /// 开启 `BEGIN IMMEDIATE` 写事务；未提交即 Drop 自动回滚。
    pub fn begin(&mut self) -> Result<Tx<'_>, StoreError> {
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| StoreError::io("存档连接未打开"))?;
        Tx::begin_immediate(conn)
    }

    /// 单事务提交世界状态（失败自动回滚）。
    pub fn save_state(&mut self, state: &WorldState) -> Result<u64, StoreError> {
        let tx = self.begin()?;
        let rev = tx.save_state(state)?;
        tx.commit()?;
        Ok(rev)
    }

    /// 读取最近提交的世界状态并校验内容哈希。
    pub fn load_state(&self) -> Result<Option<SaveStateRecord>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT world_id, rev, state_json, content_hash, updated_at \
             FROM world_state ORDER BY rev DESC, world_id ASC LIMIT 1",
        )?;
        if stmt.step()? != Step::Row {
            return Ok(None);
        }
        let world_id = stmt.column_text(0);
        let rev = stmt.column_i64(1) as u64;
        let state_json = stmt.column_text(2);
        let content_hash = stmt.column_text(3);
        let updated_at = stmt.column_text(4);
        let parsed = parse_str(&state_json)
            .map_err(|err| StoreError::io(format!("状态 JSON 损坏：{err}")))?;
        let state = WorldState::from_json(&parsed)
            .map_err(|err| StoreError::io(format!("状态结构损坏：{err}")))?;
        if state.content_hash() != content_hash {
            return Err(StoreError::io("状态内容哈希校验失败"));
        }
        Ok(Some(SaveStateRecord {
            world_id,
            rev,
            state,
            content_hash,
            updated_at,
        }))
    }

    /// 单事务追加事件日志（重复 `event_id` → Conflict）。
    pub fn append_event(&mut self, event: &Json, created_at: &str) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.append_event(event, created_at)?;
        tx.commit()
    }

    /// 读取存档内元数据（如 `world_id` / `card_id` / `seed`）。
    pub fn meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT value FROM save_meta WHERE key = ?1")?;
        stmt.bind_text(1, key)?;
        if stmt.step()? == Step::Row {
            Ok(Some(stmt.column_text(0)))
        } else {
            Ok(None)
        }
    }

    /// FFI/M5 最小元数据写入口：单事务写 `save_meta`（不暴露裸 SQL）。
    pub fn set_meta_value(&mut self, key: &str, value: &str) -> Result<(), StoreError> {
        let tx = self.begin()?;
        tx.set_meta(key, value)?;
        tx.commit()
    }

    /// FFI/M5 最小元数据删除入口：单事务删除指定 `save_meta` 键。
    pub fn delete_meta_value(&mut self, key: &str) -> Result<(), StoreError> {
        let tx = self.begin()?;
        {
            let mut stmt = tx.prepare("DELETE FROM save_meta WHERE key = ?1")?;
            stmt.bind_text(1, key)?;
            stmt.execute()?;
        }
        tx.commit()
    }

    /// 分支复制：用 `VACUUM INTO` 生成独立存档库（含世界状态、聊天、草稿、Persona 快照与挂载元数据）。
    /// 目标已存在 → Conflict；失败清理半成品；父存档保持不变。
    pub fn branch_copy_to(&mut self, new_save_id: &str) -> Result<SaveStore, StoreError> {
        validate_save_id(new_save_id)?;
        let target = save_db_path(&self.root, new_save_id);
        if target.exists() {
            return Err(StoreError::conflict("目标分支存档已存在"));
        }
        let parent = self.meta("branch_parent_save_id")?.unwrap_or_default();
        let escaped = target.to_string_lossy().replace('\'', "''");
        let sql = format!("VACUUM INTO '{escaped}';");
        let result = self.conn()?.execute_batch(&sql);
        if let Err(err) = result {
            let _ = fs::remove_file(&target);
            return Err(err);
        }
        let child = SaveStore::open(&self.root, new_save_id)?;
        {
            let conn = child.conn()?;
            let tx = Tx::begin_immediate(conn)?;
            tx.set_meta("branch_parent_save_id", &self.save_id)?;
            tx.set_meta(
                "branch_from_save_id",
                if parent.is_empty() {
                    &self.save_id
                } else {
                    &parent
                },
            )?;
            tx.commit()?;
        }
        Ok(child)
    }
    /// 生成快照：先登记元数据，再用 `VACUUM INTO` 生成独立库文件（失败清理，不留半写）。
    pub fn snapshot(
        &mut self,
        snapshot_id: &str,
        created_at: &str,
    ) -> Result<SnapshotInfo, StoreError> {
        validate_snapshot_id(snapshot_id)?;
        let current = {
            let conn = self.conn()?;
            let mut stmt = conn.prepare(
                "SELECT world_id, rev, state_json, content_hash FROM world_state \
                 ORDER BY rev DESC, world_id ASC LIMIT 1",
            )?;
            if stmt.step()? != Step::Row {
                return Err(StoreError::not_found("没有可快照的世界状态"));
            }
            (
                stmt.column_text(0),
                stmt.column_i64(1) as u64,
                stmt.column_text(2),
                stmt.column_text(3),
            )
        };
        let (world_id, rev, state_json, content_hash) = current;
        let dir = snapshots_dir(&self.root, &self.save_id);
        fs::create_dir_all(&dir)
            .map_err(|err| StoreError::io(format!("创建快照目录失败：{err}")))?;
        let file_name = format!("snap_{snapshot_id}.db");
        let snapshot_path = dir.join(&file_name);
        if snapshot_path.exists() {
            return Err(StoreError::conflict("快照文件已存在"));
        }
        let rel_path = format!("snapshots/{}/{}", self.save_id, file_name);
        {
            let conn = self.conn()?;
            let tx = Tx::begin_immediate(conn)?;
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO snapshots(snapshot_id, world_id, rev, content_hash, state_json, file_name, created_at) \
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?;
                stmt.bind_text(1, snapshot_id)?;
                stmt.bind_text(2, &world_id)?;
                stmt.bind_i64(3, rev as i64)?;
                stmt.bind_text(4, &content_hash)?;
                stmt.bind_text(5, &state_json)?;
                stmt.bind_text(6, &file_name)?;
                stmt.bind_text(7, created_at)?;
                stmt.execute()?;
            }
            tx.commit()?;
        }
        let path_str = snapshot_path
            .to_str()
            .ok_or_else(|| StoreError::io("快照路径不是合法 UTF-8"))?;
        let vacuum_result = (|| -> Result<(), StoreError> {
            let conn = self.conn()?;
            let mut stmt = conn.prepare("VACUUM INTO ?1")?;
            stmt.bind_text(1, path_str)?;
            // VACUUM INTO 必须 step 到 DONE，否则目标库事务未收尾，快照文件会被句柄占用而无法删除。
            while stmt.step()? == Step::Row {}
            Ok(())
        })();
        if let Err(err) = vacuum_result {
            let _ = fs::remove_file(&snapshot_path);
            let conn = self.conn()?;
            if let Ok(tx) = Tx::begin_immediate(conn) {
                if let Ok(mut stmt) = tx.prepare("DELETE FROM snapshots WHERE snapshot_id = ?1") {
                    let _ = stmt.bind_text(1, snapshot_id);
                    let _ = stmt.execute();
                }
                let _ = tx.commit();
            }
            return Err(StoreError::io(format!(
                "快照生成失败（VACUUM INTO）：{}",
                err.detail()
            )));
        }
        let byte_size = fs::metadata(&snapshot_path)
            .map(|meta| meta.len())
            .map_err(|err| StoreError::io(format!("读取快照大小失败：{err}")))?;
        Ok(SnapshotInfo {
            snapshot_id: snapshot_id.to_string(),
            world_id,
            rev,
            content_hash,
            file_name: rel_path,
            byte_size,
            created_at: created_at.to_string(),
        })
    }

    /// 列出快照元数据（按创建时间、id 排序）。
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotInfo>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT snapshot_id, world_id, rev, content_hash, file_name, created_at \
             FROM snapshots ORDER BY created_at ASC, snapshot_id ASC",
        )?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            let snapshot_id = stmt.column_text(0);
            let world_id = stmt.column_text(1);
            let rev = stmt.column_i64(2) as u64;
            let content_hash = stmt.column_text(3);
            let file_name_db = stmt.column_text(4);
            let created_at = stmt.column_text(5);
            let file_name = format!("snapshots/{}/{}", self.save_id, file_name_db);
            let byte_size = fs::metadata(self.root.join(&file_name))
                .map(|meta| meta.len())
                .unwrap_or(0);
            out.push(SnapshotInfo {
                snapshot_id,
                world_id,
                rev,
                content_hash,
                file_name,
                byte_size,
                created_at,
            });
        }
        Ok(out)
    }

    /// 按快照回滚：关闭连接 → 用快照副本替换主库 → 清理 `-wal`/`-shm` → 重新打开并复核。
    /// 任一步失败都尽量恢复原库并返回错误，不留半写状态。
    pub fn rollback_to_snapshot(
        &mut self,
        snapshot_id: &str,
    ) -> Result<RollbackOutcome, StoreError> {
        validate_snapshot_id(snapshot_id)?;
        let (world_id, rev, content_hash, file_name) = {
            let conn = self.conn()?;
            let mut stmt = conn.prepare(
                "SELECT world_id, rev, content_hash, file_name FROM snapshots WHERE snapshot_id = ?1",
            )?;
            stmt.bind_text(1, snapshot_id)?;
            if stmt.step()? != Step::Row {
                return Err(StoreError::not_found("快照不存在"));
            }
            (
                stmt.column_text(0),
                stmt.column_i64(1) as u64,
                stmt.column_text(2),
                stmt.column_text(3),
            )
        };
        let snapshot_path = snapshots_dir(&self.root, &self.save_id).join(&file_name);
        if !snapshot_path.is_file() {
            return Err(StoreError::not_found("快照文件不存在"));
        }
        // 关闭当前连接，避免文件被占用与 WAL 句柄残留。
        self.conn = None;

        let restore_tmp = tmp_path(&self.path, ".restore.tmp");
        let backup_tmp = tmp_path(&self.path, ".pre_restore.tmp");
        let _ = fs::remove_file(&restore_tmp);
        let _ = fs::remove_file(&backup_tmp);

        let copy_result = (|| -> Result<(), StoreError> {
            fs::copy(&snapshot_path, &restore_tmp)
                .map_err(|err| StoreError::io(format!("复制快照文件失败：{err}")))?;
            if let Ok(mut file) = fs::OpenOptions::new().append(true).open(&restore_tmp) {
                let _ = file.flush();
                let _ = file.sync_all();
            }
            Ok(())
        })();
        if let Err(err) = copy_result {
            let _ = fs::remove_file(&restore_tmp);
            self.reopen_after_failure()?;
            return Err(err);
        }

        if self.path.exists() {
            if let Err(err) = fs::rename(&self.path, &backup_tmp) {
                let _ = fs::remove_file(&restore_tmp);
                self.reopen_after_failure()?;
                return Err(StoreError::io(format!("备份当前存档失败：{err}")));
            }
        }
        if let Err(err) = fs::rename(&restore_tmp, &self.path) {
            // 恢复原库。
            if backup_tmp.exists() {
                let _ = fs::remove_file(&self.path);
                let _ = fs::rename(&backup_tmp, &self.path);
            }
            let _ = fs::remove_file(&restore_tmp);
            self.reopen_after_failure()?;
            return Err(StoreError::io(format!("替换存档文件失败：{err}")));
        }

        // 清理主库对应的 WAL / SHM（保留原 file 句柄之外的旧日志会让状态不一致）。
        let wal_path = sidecar_path(&self.path, "-wal");
        let shm_path = sidecar_path(&self.path, "-shm");
        let wal_removed = wal_path.exists();
        let shm_removed = shm_path.exists();
        let cleanup = (|| -> Result<(), StoreError> {
            remove_if_exists(&wal_path)?;
            remove_if_exists(&shm_path)?;
            Ok(())
        })();
        if let Err(err) = cleanup {
            let _ = fs::remove_file(&self.path);
            if backup_tmp.exists() {
                let _ = fs::rename(&backup_tmp, &self.path);
            }
            self.reopen_after_failure()?;
            return Err(err);
        }

        // 重新打开并复核快照状态。
        match Connection::open(&self.path) {
            Ok(conn) => {
                self.conn = Some(conn);
            }
            Err(err) => {
                let _ = fs::remove_file(&self.path);
                if backup_tmp.exists() {
                    let _ = fs::rename(&backup_tmp, &self.path);
                }
                let _ = remove_if_exists(&wal_path);
                let _ = remove_if_exists(&shm_path);
                self.reopen_after_failure()?;
                return Err(err);
            }
        }
        let verified = self.verify_restored(&world_id, rev, &content_hash);
        if !verified {
            // 校验失败：回退到原库。
            self.conn = None;
            let _ = fs::remove_file(&self.path);
            let _ = remove_if_exists(&wal_path);
            let _ = remove_if_exists(&shm_path);
            if backup_tmp.exists() {
                let _ = fs::rename(&backup_tmp, &self.path);
            }
            self.reopen_after_failure()?;
            return Err(StoreError::io("快照回滚后状态校验失败，已恢复原存档"));
        }
        let _ = fs::remove_file(&backup_tmp);
        Ok(RollbackOutcome {
            snapshot_id: snapshot_id.to_string(),
            world_id,
            rev,
            content_hash,
            wal_removed,
            shm_removed,
            integrity_ok: true,
        })
    }

    fn verify_restored(&self, world_id: &str, rev: u64, content_hash: &str) -> bool {
        let Ok(record) = self.load_state() else {
            return false;
        };
        let Some(record) = record else {
            return false;
        };
        if record.world_id != world_id || record.rev != rev || record.content_hash != content_hash {
            return false;
        }
        self.integrity_check().unwrap_or(false)
    }

    fn reopen_after_failure(&mut self) -> Result<(), StoreError> {
        let conn = Connection::open(&self.path)?;
        self.conn = Some(conn);
        Ok(())
    }

    /// `PRAGMA integrity_check` 是否返回 `ok`。
    pub fn integrity_check(&self) -> Result<bool, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("PRAGMA integrity_check")?;
        if stmt.step()? == Step::Row {
            Ok(stmt.column_text(0).eq_ignore_ascii_case("ok"))
        } else {
            Ok(false)
        }
    }

    /// 存档库当前行数读数。
    pub fn counts(&self) -> Result<SaveCounts, StoreError> {
        let conn = self.conn()?;
        let count = |sql: &str| -> Result<u64, StoreError> {
            let mut stmt = conn.prepare(sql)?;
            if stmt.step()? == Step::Row {
                Ok(stmt.column_i64(0) as u64)
            } else {
                Ok(0)
            }
        };
        Ok(SaveCounts {
            world_state_rows: count("SELECT COUNT(*) FROM world_state")?,
            snapshot_rows: count("SELECT COUNT(*) FROM snapshots")?,
            event_rows: count("SELECT COUNT(*) FROM event_log")?,
        })
    }

    /// 读取 M3 模拟运行态 JSON（未落盘返回 None）。
    pub fn load_sim_state_json(&self) -> Result<Option<String>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT state_json FROM sim_state WHERE id = 1")?;
        if stmt.step()? == Step::Row {
            Ok(Some(stmt.column_text(0)))
        } else {
            Ok(None)
        }
    }

    /// 读取全部 SystemEvent（按写入顺序 event_id 稳定排序）。
    pub fn load_system_events(&self) -> Result<Vec<Json>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT payload_json FROM system_events ORDER BY created_at ASC, event_id ASC",
        )?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            let raw = stmt.column_text(0);
            let parsed = parse_str(&raw)
                .map_err(|err| StoreError::io(format!("SystemEvent JSON 损坏：{err}")))?;
            out.push(parsed);
        }
        Ok(out)
    }

    /// 读取已落盘的 dedupe_key 集合（存档内唯一）。
    pub fn system_event_dedupe_keys(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        let conn = self.conn()?;
        let mut stmt =
            conn.prepare("SELECT dedupe_key FROM system_events WHERE dedupe_key IS NOT NULL")?;
        let mut out = std::collections::BTreeSet::new();
        while stmt.step()? == Step::Row {
            out.insert(stmt.column_text(0));
        }
        Ok(out)
    }

    /// SystemEvent 行数读数。
    pub fn system_event_count(&self) -> Result<u64, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT COUNT(*) FROM system_events")?;
        if stmt.step()? == Step::Row {
            Ok(stmt.column_i64(0).max(0) as u64)
        } else {
            Ok(0)
        }
    }
}

impl<'a> Tx<'a> {
    /// 在事务内写入世界状态（单事务提交、失败随事务回滚）。
    pub fn save_state(&self, state: &WorldState) -> Result<u64, StoreError> {
        let state_json = state.to_json().to_json_string();
        let content_hash = state.content_hash();
        let updated_at = now_iso8601();
        {
            let mut stmt = self.prepare(
                "INSERT INTO world_state(world_id, rev, state_json, content_hash, updated_at) \
                 VALUES(?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(world_id) DO UPDATE SET \
                 rev = excluded.rev, state_json = excluded.state_json, \
                 content_hash = excluded.content_hash, updated_at = excluded.updated_at",
            )?;
            stmt.bind_text(1, &state.world_id)?;
            stmt.bind_i64(2, state.rev as i64)?;
            stmt.bind_text(3, &state_json)?;
            stmt.bind_text(4, &content_hash)?;
            stmt.bind_text(5, &updated_at)?;
            stmt.execute()?;
        }
        self.set_meta("current_rev", &state.rev.to_string())?;
        Ok(state.rev)
    }

    /// 在事务内追加事件日志。
    pub fn append_event(&self, event: &Json, created_at: &str) -> Result<(), StoreError> {
        let event_id = event
            .get("event_id")
            .and_then(Json::as_str)
            .ok_or_else(|| StoreError::validation("事件缺少 event_id"))?;
        let world_id = event
            .get("world_id")
            .and_then(Json::as_str)
            .ok_or_else(|| StoreError::validation("事件缺少 world_id"))?;
        let rev = event.get("rev").and_then(Json::as_i64).unwrap_or(0);
        let kind = event.get("kind").and_then(Json::as_str).unwrap_or("event");
        let mut stmt = self.prepare(
            "INSERT INTO event_log(event_id, world_id, rev, kind, payload_json, created_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        stmt.bind_text(1, event_id)?;
        stmt.bind_text(2, world_id)?;
        stmt.bind_i64(3, rev)?;
        stmt.bind_text(4, kind)?;
        stmt.bind_text(5, &event.to_json_string())?;
        stmt.bind_text(6, created_at)?;
        stmt.execute()
    }

    /// 在事务内写 `save_meta`。
    pub(crate) fn set_meta(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "INSERT INTO save_meta(key, value) VALUES(?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        stmt.bind_text(1, key)?;
        stmt.bind_text(2, value)?;
        stmt.execute()
    }

    /// 事务内写入 M3 模拟运行态（单行快照；供快照/回滚/重开复原）。
    pub fn save_sim_state(
        &self,
        world_id: &str,
        tick: u64,
        state_json: &str,
    ) -> Result<(), StoreError> {
        let mut stmt = self.prepare(
            "INSERT INTO sim_state(id, world_id, tick, state_json, updated_at) \
             VALUES(1, ?1, ?2, ?3, ?4) \
             ON CONFLICT(id) DO UPDATE SET world_id = excluded.world_id, \
             tick = excluded.tick, state_json = excluded.state_json, updated_at = excluded.updated_at",
        )?;
        stmt.bind_text(1, world_id)?;
        stmt.bind_i64(2, tick as i64)?;
        stmt.bind_text(3, state_json)?;
        stmt.bind_text(4, &now_iso8601())?;
        stmt.execute()
    }

    /// 事务内写入 SystemEvent（符合 system-event.v1.json；dedupe_key 存档内唯一，重复返回 Conflict）。
    pub fn insert_system_event(&self, event: &Json, created_at: &str) -> Result<(), StoreError> {
        let event_id = event
            .get("event_id")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| StoreError::validation("SystemEvent 缺少 event_id"))?;
        let system_id = event
            .get("system_id")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| StoreError::validation("SystemEvent 缺少 system_id"))?;
        let world_id = event
            .get("world_id")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| StoreError::validation("SystemEvent 缺少 world_id"))?;
        let epoch = event
            .get("epoch")
            .and_then(Json::as_u64)
            .filter(|e| *e >= 1)
            .ok_or_else(|| StoreError::validation("SystemEvent epoch 必须是 >=1 的整数"))?;
        let event_type = event
            .get("type")
            .and_then(Json::as_str)
            .filter(|s| {
                matches!(
                    *s,
                    "settlement" | "task_update" | "reward" | "penalty" | "alert" | "system"
                )
            })
            .ok_or_else(|| StoreError::validation("SystemEvent type 非法"))?;
        let title = event
            .get("title")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| StoreError::validation("SystemEvent 缺少 title"))?;
        let visibility = event
            .get("visibility")
            .and_then(Json::as_str)
            .filter(|s| matches!(*s, "player" | "character" | "hidden"))
            .ok_or_else(|| StoreError::validation("SystemEvent visibility 非法"))?;
        let dedupe_key = event.get("dedupe_key").and_then(Json::as_str);
        // 应用层先查重，返回稳定 Conflict（不泄露 SQL）。
        {
            let mut stmt = self.prepare("SELECT 1 FROM system_events WHERE event_id = ?1")?;
            stmt.bind_text(1, event_id)?;
            if stmt.step()? == Step::Row {
                return Err(StoreError::conflict("SystemEvent event_id 重复"));
            }
        }
        if let Some(key) = dedupe_key {
            let mut stmt = self.prepare("SELECT 1 FROM system_events WHERE dedupe_key = ?1")?;
            stmt.bind_text(1, key)?;
            if stmt.step()? == Step::Row {
                return Err(StoreError::conflict("SystemEvent dedupe_key 已存在"));
            }
        }
        let mut stmt = self.prepare(
            "INSERT INTO system_events(event_id, system_id, world_id, epoch, event_type, title, \
             visibility, dedupe_key, created_at, payload_json) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?;
        stmt.bind_text(1, event_id)?;
        stmt.bind_text(2, system_id)?;
        stmt.bind_text(3, world_id)?;
        stmt.bind_i64(4, epoch as i64)?;
        stmt.bind_text(5, event_type)?;
        stmt.bind_text(6, title)?;
        stmt.bind_text(7, visibility)?;
        match dedupe_key {
            Some(key) => stmt.bind_text(8, key)?,
            None => stmt.bind_null(8)?,
        }
        stmt.bind_text(9, created_at)?;
        stmt.bind_text(10, &event.to_json_string())?;
        stmt.execute()
    }
}

fn tmp_path(main: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = main.file_name().map(OsString::from).unwrap_or_default();
    name.push(suffix);
    main.with_file_name(name)
}

fn sidecar_path(main: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = main.file_name().map(OsString::from).unwrap_or_default();
    name.push(suffix);
    main.with_file_name(name)
}

fn remove_if_exists(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(StoreError::io(format!("清理 WAL/SHM 失败：{err}"))),
    }
}

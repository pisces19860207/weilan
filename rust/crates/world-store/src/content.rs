// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 内容库 `content.db`：卡片/实体/世界/事件/世界书/索引/缓存/资产/最近使用，以及卸载级联清理。
//! 不实现业务规则；所有写入在 `BEGIN IMMEDIATE` 事务内完成。
#![forbid(unsafe_code)]

use crate::error::StoreError;
use crate::migration::{apply_migrations, content_migrations};
use crate::save::{save_db_path, snapshots_dir, validate_save_id};
use crate::sqlite_ffi::{Connection, Step};
use crate::{SaveStore, Store, Tx};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use world_card::ImportedPackage;
use world_core::json::parse_str;
use world_core::{Json, WorldEngine, now_iso8601, sha256_hex};
use world_lore::{compat_mapping_report, parse_lorebook};

/// 角色卡摘要（`list-cards` 输出项）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSummary {
    pub card_id: String,
    pub kind: String,
    pub format_version: String,
    pub source: String,
    pub name: String,
    pub world_id: String,
    pub save_id: String,
    pub content_hash: String,
    pub imported_at: String,
}

impl CardSummary {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("kind", Json::from(self.kind.clone())),
            ("format_version", Json::from(self.format_version.clone())),
            ("source", Json::from(self.source.clone())),
            ("name", Json::from(self.name.clone())),
            ("world_id", Json::from(self.world_id.clone())),
            ("save_id", Json::from(self.save_id.clone())),
            ("content_hash", Json::from(self.content_hash.clone())),
            ("imported_at", Json::from(self.imported_at.clone())),
        ])
    }
}

/// 某张卡在内容库中的行数读数（卸载后应全部为 0 且当前世界指针不再指向它）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardStats {
    pub card_rows: u64,
    pub entity_rows: u64,
    pub world_rows: u64,
    pub event_rows: u64,
    pub lore_book_rows: u64,
    pub lore_entry_rows: u64,
    pub lore_index_rows: u64,
    pub cache_rows: u64,
    pub asset_rows: u64,
    pub recent_rows: u64,
    pub current_world_points_to_card: bool,
}

impl CardStats {
    /// 是否“零残留”：所有内容表/世界表/事件表/索引/缓存/最近使用为 0，且当前世界指针不指向它。
    pub fn is_clean(&self) -> bool {
        self.card_rows == 0
            && self.entity_rows == 0
            && self.world_rows == 0
            && self.event_rows == 0
            && self.lore_book_rows == 0
            && self.lore_entry_rows == 0
            && self.lore_index_rows == 0
            && self.cache_rows == 0
            && self.asset_rows == 0
            && self.recent_rows == 0
            && !self.current_world_points_to_card
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_rows", Json::from(self.card_rows)),
            ("entity_rows", Json::from(self.entity_rows)),
            ("world_rows", Json::from(self.world_rows)),
            ("event_rows", Json::from(self.event_rows)),
            ("lore_book_rows", Json::from(self.lore_book_rows)),
            ("lore_entry_rows", Json::from(self.lore_entry_rows)),
            ("lore_index_rows", Json::from(self.lore_index_rows)),
            ("cache_rows", Json::from(self.cache_rows)),
            ("asset_rows", Json::from(self.asset_rows)),
            ("recent_rows", Json::from(self.recent_rows)),
            (
                "current_world_points_to_card",
                Json::from(self.current_world_points_to_card),
            ),
        ])
    }
}

/// 角色卡导入结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardImportResult {
    pub card_id: String,
    pub world_id: String,
    pub save_id: String,
    /// 相对存储根目录：`save_<save_id>.db`
    pub save_db: String,
    pub content_hash: String,
    pub state_hash: String,
    pub assets: u64,
    pub lore_books: u64,
    pub lore_entries: u64,
    pub lore_index_terms: u64,
    /// 相对存储根目录：`assets/<card_dir>`
    pub assets_dir: String,
    pub warnings: u64,
}

impl CardImportResult {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("world_id", Json::from(self.world_id.clone())),
            ("save_id", Json::from(self.save_id.clone())),
            ("save_db", Json::from(self.save_db.clone())),
            ("content_hash", Json::from(self.content_hash.clone())),
            ("state_hash", Json::from(self.state_hash.clone())),
            ("assets", Json::from(self.assets)),
            ("lore_books", Json::from(self.lore_books)),
            ("lore_entries", Json::from(self.lore_entries)),
            ("lore_index_terms", Json::from(self.lore_index_terms)),
            ("assets_dir", Json::from(self.assets_dir.clone())),
            ("warnings", Json::from(self.warnings)),
        ])
    }
}

/// 独立世界书导入结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoreImportOutcome {
    pub card_id: String,
    pub lore_id: String,
    pub lore_books: u64,
    pub lore_entries: u64,
    pub lore_index_terms: u64,
    pub created_placeholder_card: bool,
}

impl LoreImportOutcome {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("lore_id", Json::from(self.lore_id.clone())),
            ("lore_books", Json::from(self.lore_books)),
            ("lore_entries", Json::from(self.lore_entries)),
            ("lore_index_terms", Json::from(self.lore_index_terms)),
            (
                "created_placeholder_card",
                Json::from(self.created_placeholder_card),
            ),
        ])
    }
}

/// 卸载计划（只读收集；交给 `execute_remove_card` 执行）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadeDeletePlan {
    pub card_id: String,
    pub world_ids: Vec<String>,
    pub save_ids: Vec<String>,
    pub counts: CardStats,
    /// 存在的存档库相关文件（相对存储根目录，含 -wal/-shm）。
    pub save_db_files: Vec<String>,
    /// 存在的快照文件（相对存储根目录）。
    pub snapshot_files: Vec<String>,
    pub assets_dir: Option<String>,
    pub cache_dir: Option<String>,
    pub current_world: Option<String>,
    pub current_world_cleared: bool,
}

impl CascadeDeletePlan {
    pub fn to_json(&self) -> Json {
        let strings =
            |items: &[String]| Json::Array(items.iter().cloned().map(Json::from).collect());
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("world_ids", strings(&self.world_ids)),
            ("save_ids", strings(&self.save_ids)),
            ("counts", self.counts.to_json()),
            ("save_db_files", strings(&self.save_db_files)),
            ("snapshot_files", strings(&self.snapshot_files)),
            (
                "assets_dir",
                self.assets_dir.clone().map_or(Json::Null, Json::from),
            ),
            (
                "cache_dir",
                self.cache_dir.clone().map_or(Json::Null, Json::from),
            ),
            (
                "current_world",
                self.current_world.clone().map_or(Json::Null, Json::from),
            ),
            (
                "current_world_cleared",
                Json::from(self.current_world_cleared),
            ),
        ])
    }
}

/// 卸载清理报告（`remove_card` 返回值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadeDeleteReport {
    pub card_id: String,
    pub deleted: CardStats,
    pub save_dbs_removed: Vec<String>,
    pub snapshot_files_removed: u64,
    pub snapshots_dir_removed: bool,
    pub assets_dir_removed: bool,
    pub cache_dir_removed: bool,
    pub recent_rows_removed: u64,
    pub current_world_cleared: bool,
    pub previous_current_world: Option<String>,
    /// 提交后回收站清理是否延后（仅当回收站删除失败时为 true；原路径已全部移走）。
    pub trash_cleanup_deferred: bool,
}

impl CascadeDeleteReport {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("card_id", Json::from(self.card_id.clone())),
            ("deleted", self.deleted.to_json()),
            (
                "save_dbs_removed",
                Json::Array(
                    self.save_dbs_removed
                        .iter()
                        .cloned()
                        .map(Json::from)
                        .collect(),
                ),
            ),
            (
                "snapshot_files_removed",
                Json::from(self.snapshot_files_removed),
            ),
            (
                "snapshots_dir_removed",
                Json::from(self.snapshots_dir_removed),
            ),
            ("assets_dir_removed", Json::from(self.assets_dir_removed)),
            ("cache_dir_removed", Json::from(self.cache_dir_removed)),
            ("recent_rows_removed", Json::from(self.recent_rows_removed)),
            (
                "current_world_cleared",
                Json::from(self.current_world_cleared),
            ),
            (
                "previous_current_world",
                self.previous_current_world
                    .clone()
                    .map_or(Json::Null, Json::from),
            ),
            (
                "trash_cleanup_deferred",
                Json::from(self.trash_cleanup_deferred),
            ),
        ])
    }
}

/// 内容库句柄（`content.db`）。
pub struct ContentStore {
    pub(crate) root: PathBuf,
    pub(crate) conn: Connection,
}

impl ContentStore {
    /// 打开或创建 `<root>/content.db` 并应用迁移。
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(root)
            .map_err(|err| StoreError::io(format!("创建内容库目录失败：{err}")))?;
        let conn = Connection::open(&root.join("content.db"))?;
        apply_migrations(&conn, content_migrations())?;
        Ok(Self {
            root: root.to_path_buf(),
            conn,
        })
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn card_exists(&self, card_id: &str) -> Result<bool, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM cards WHERE card_id = ?1 LIMIT 1")?;
        stmt.bind_text(1, card_id)?;
        Ok(stmt.step()? == Step::Row)
    }

    /// 列出全部角色卡/世界书占位记录。
    pub fn list_cards(&self) -> Result<Vec<CardSummary>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT card_id, kind, format_version, source, name, world_id, save_id, content_hash, imported_at \
             FROM cards ORDER BY imported_at ASC, card_id ASC",
        )?;
        let mut out = Vec::new();
        while stmt.step()? == Step::Row {
            out.push(CardSummary {
                card_id: stmt.column_text(0),
                kind: stmt.column_text(1),
                format_version: stmt.column_text(2),
                source: stmt.column_text(3),
                name: stmt.column_text(4),
                world_id: stmt.column_text(5),
                save_id: stmt.column_text(6),
                content_hash: stmt.column_text(7),
                imported_at: stmt.column_text(8),
            });
        }
        Ok(out)
    }

    /// 读取单张卡的完整内容（摘要字段 + 归一化 payload），供 Android 高频微调使用。
    pub fn load_card_detail(&self, card_id: &str) -> Result<Json, StoreError> {
        let summary = self
            .list_cards()?
            .into_iter()
            .find(|card| card.card_id == card_id)
            .ok_or_else(|| StoreError::not_found("角色卡不存在"))?;
        let mut detail = match summary.to_json() {
            Json::Object(map) => map,
            _ => BTreeMap::new(),
        };
        let mut stmt = self
            .conn
            .prepare("SELECT payload_json FROM cards WHERE card_id = ?1")?;
        stmt.bind_text(1, card_id)?;
        if stmt.step()? != Step::Row {
            return Err(StoreError::not_found("角色卡不存在"));
        }
        let raw = stmt.column_text(0);
        let payload =
            parse_str(&raw).map_err(|err| StoreError::io(format!("卡片 JSON 损坏：{err}")))?;
        detail.insert("payload".to_string(), payload);
        Ok(Json::Object(detail))
    }

    /// 就地修改角色卡的常用字段；只改内容库与实体快照，不回溯已提交存档。
    pub fn update_card_fields(&self, card_id: &str, patch: &Json) -> Result<Json, StoreError> {
        let patch_obj = patch
            .as_object()
            .ok_or_else(|| StoreError::validation("卡片修改内容必须是对象"))?;
        let current = self.load_card_detail(card_id)?;
        let mut root = current
            .get("payload")
            .and_then(Json::as_object)
            .cloned()
            .ok_or_else(|| StoreError::io("卡片 payload 结构损坏"))?;

        let mut new_name = current
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_string();
        if let Some(name) = patch_obj.get("name").and_then(Json::as_str) {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err(StoreError::validation("角色名不能为空"));
            }
            new_name = trimmed.to_string();
            ensure_object(&mut root, "identity")
                .insert("name".to_string(), Json::from(trimmed.to_string()));
        }
        if let Some(age) = patch_obj.get("age") {
            let value = if age.is_null() {
                Json::Null
            } else if let Some(number) = age.as_u64() {
                Json::from(number)
            } else {
                return Err(StoreError::validation("年龄必须是整数或留空"));
            };
            ensure_object(&mut root, "identity").insert("age".to_string(), value);
        }

        for field in ["description", "personality", "scenario"] {
            if let Some(value) = patch_obj.get(field).and_then(Json::as_str) {
                ensure_object(&mut root, "psychology")
                    .insert(field.to_string(), Json::from(value.to_string()));
                if let Some(Json::Object(sections)) = root.get_mut("sections") {
                    if let Some(Json::Object(psychology)) = sections.get_mut("psychology") {
                        psychology.insert(field.to_string(), Json::from(value.to_string()));
                    }
                }
            }
        }
        for field in [
            "first_mes",
            "mes_example",
            "system_prompt",
            "post_history_instructions",
        ] {
            if let Some(value) = patch_obj.get(field).and_then(Json::as_str) {
                ensure_object(&mut root, "static_layer")
                    .insert(field.to_string(), Json::from(value.to_string()));
            }
        }
        if let Some(tags) = patch_obj.get("tags") {
            let items = tags
                .as_array()
                .ok_or_else(|| StoreError::validation("标签必须是字符串数组"))?;
            let mut parsed = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| StoreError::validation("标签必须是字符串数组"))?
                    .trim();
                if !text.is_empty() {
                    parsed.push(Json::from(text.to_string()));
                }
            }
            root.insert("tags".to_string(), Json::Array(parsed));
        }
        // 角色卡里高频微调的备注/备用开场白/版本字段，同时写入顶层与 static_layer，
        // 让导入的 SillyTavern 卡在微澜里也能完整改回去。
        for field in ["creator_notes", "character_version"] {
            if let Some(Json::String(text)) = patch_obj.get(field) {
                root.insert(field.to_string(), Json::from(text.clone()));
                ensure_object(&mut root, "static_layer")
                    .insert(field.to_string(), Json::from(text.clone()));
            }
        }
        if let Some(value) = patch_obj.get("alternate_greetings") {
            let items = value
                .as_array()
                .ok_or_else(|| StoreError::validation("备用开场白必须是字符串数组"))?;
            let mut greetings = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| StoreError::validation("备用开场白必须是字符串数组"))?
                    .trim();
                if !text.is_empty() {
                    greetings.push(Json::from(text.to_string()));
                }
            }
            root.insert(
                "alternate_greetings".to_string(),
                Json::Array(greetings.clone()),
            );
            ensure_object(&mut root, "static_layer")
                .insert("alternate_greetings".to_string(), Json::Array(greetings));
        }

        let updated = Json::Object(root);
        world_character::EntityCard::from_json(&updated)
            .map_err(|err| StoreError::validation(format!("卡片字段校验失败：{err}")))?;
        let payload_json = updated.to_json_string();
        let content_hash = sha256_hex(payload_json.as_bytes());
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE cards SET name = ?1, payload_json = ?2, content_hash = ?3 WHERE card_id = ?4",
            )?;
            stmt.bind_text(1, &new_name)?;
            stmt.bind_text(2, &payload_json)?;
            stmt.bind_text(3, &content_hash)?;
            stmt.bind_text(4, card_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt =
                tx.prepare("UPDATE entities SET payload_json = ?1 WHERE card_id = ?2")?;
            stmt.bind_text(1, &payload_json)?;
            stmt.bind_text(2, card_id)?;
            stmt.execute()?;
        }
        tx.commit()?;
        self.load_card_detail(card_id)
    }

    /// 展开编辑一条世界书条目：校验后同步 lore_books / lore_entries / lore_index。
    pub fn update_lore_entry(
        &self,
        card_id: &str,
        lore_id: &str,
        entry_id: &str,
        patch: &Json,
    ) -> Result<Json, StoreError> {
        let patch_obj = patch
            .as_object()
            .ok_or_else(|| StoreError::validation("世界书条目修改内容必须是对象"))?;
        let book_json = self
            .load_lorebook_json(card_id, lore_id)?
            .ok_or_else(|| StoreError::not_found("世界书不存在"))?;
        let mut book = book_json
            .as_object()
            .cloned()
            .ok_or_else(|| StoreError::io("世界书 payload 结构损坏"))?;
        let mut entries = book
            .get("entries")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        let position = entries
            .iter()
            .position(|entry| entry.get("id").and_then(Json::as_str) == Some(entry_id))
            .ok_or_else(|| StoreError::not_found("世界书条目不存在"))?;
        let mut entry = entries[position]
            .as_object()
            .cloned()
            .ok_or_else(|| StoreError::io("世界书条目不合法"))?;

        if let Some(title) = patch_obj.get("title").and_then(Json::as_str) {
            let trimmed = title.trim();
            if trimmed.is_empty() {
                entry.remove("title");
            } else {
                entry.insert("title".to_string(), Json::from(trimmed.to_string()));
            }
        }
        // 评论/备注、命名空间：空值表示移除，保持与导入归一化后的形状一致。
        for field in ["comment", "namespace"] {
            if let Some(value) = patch_obj.get(field) {
                if value.is_null() {
                    entry.remove(field);
                } else if let Some(text) = value.as_str() {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        entry.remove(field);
                    } else {
                        entry.insert(field.to_string(), Json::from(trimmed.to_string()));
                    }
                } else {
                    return Err(StoreError::validation(format!(
                        "{field} 必须是字符串或留空"
                    )));
                }
            }
        }
        if let Some(recursion) = patch_obj.get("recursion") {
            if recursion.is_null() {
                entry.remove("recursion");
            } else if recursion.is_object() {
                entry.insert("recursion".to_string(), recursion.clone());
            } else {
                return Err(StoreError::validation("recursion 必须是对象或留空"));
            }
        }
        if let Some(timed) = patch_obj.get("timed") {
            if timed.is_null() {
                entry.remove("timed");
            } else if timed.is_object() {
                entry.insert("timed".to_string(), timed.clone());
            } else {
                return Err(StoreError::validation("timed 必须是对象或留空"));
            }
        }
        // group 仅展示分组；inclusion_group 才是运行期互斥组，两者分开保存。
        for field in ["group", "inclusion_group", "position"] {
            if let Some(value) = patch_obj.get(field) {
                if value.is_null() {
                    entry.remove(field);
                } else if let Some(text) = value.as_str() {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        entry.remove(field);
                    } else {
                        entry.insert(field.to_string(), Json::from(trimmed.to_string()));
                    }
                } else {
                    return Err(StoreError::validation(format!(
                        "{field} 必须是字符串或留空"
                    )));
                }
            }
        }
        if let Some(depth) = patch_obj.get("depth") {
            if depth.is_null() {
                entry.remove("depth");
            } else if let Some(value) = depth.as_i64() {
                if value < 0 {
                    return Err(StoreError::validation("depth 必须是非负整数"));
                }
                entry.insert("depth".to_string(), Json::from(value));
            } else {
                return Err(StoreError::validation("depth 必须是非负整数或留空"));
            }
        }
        if let Some(regex_keys) = patch_obj.get("regex_keys") {
            if regex_keys.is_null() {
                entry.remove("regex_keys");
            } else if let Some(value) = regex_keys.as_bool() {
                if value {
                    entry.insert("regex_keys".to_string(), Json::Bool(true));
                } else {
                    entry.remove("regex_keys");
                }
            } else {
                return Err(StoreError::validation("regex_keys 必须是布尔值"));
            }
        }
        for field in ["keys", "aliases", "keysecondary"] {
            if let Some(value) = patch_obj.get(field) {
                let items = value
                    .as_array()
                    .ok_or_else(|| StoreError::validation(format!("{field} 必须是字符串数组")))?;
                let mut parsed = Vec::with_capacity(items.len());
                for item in items {
                    let text = item
                        .as_str()
                        .ok_or_else(|| StoreError::validation(format!("{field} 必须是字符串数组")))?
                        .trim();
                    if !text.is_empty() {
                        parsed.push(Json::from(text.to_string()));
                    }
                }
                entry.insert(field.to_string(), Json::Array(parsed));
            }
        }
        if let Some(logic) = patch_obj.get("logic") {
            if logic.is_null() {
                entry.remove("logic");
            } else if let Some(text) = logic.as_str() {
                let normalized = text.trim().to_ascii_uppercase();
                if !matches!(normalized.as_str(), "AND_ALL" | "AND_ANY" | "NOT_ANY") {
                    return Err(StoreError::validation(
                        "logic 必须是 AND_ALL / AND_ANY / NOT_ANY 之一",
                    ));
                }
                entry.insert("logic".to_string(), Json::from(normalized));
            } else {
                return Err(StoreError::validation(
                    "logic 必须是 AND_ALL / AND_ANY / NOT_ANY 之一",
                ));
            }
        }
        if let Some(content) = patch_obj.get("content").and_then(Json::as_str) {
            entry.insert("content".to_string(), Json::from(content.to_string()));
        }
        if let Some(priority) = patch_obj.get("priority") {
            let value = priority
                .as_i64()
                .ok_or_else(|| StoreError::validation("优先级必须是整数"))?;
            if !(-1000..=1000).contains(&value) {
                return Err(StoreError::validation("优先级范围是 -1000..=1000"));
            }
            entry.insert("priority".to_string(), Json::from(value));
        }
        if let Some(probability) = patch_obj.get("probability") {
            if probability.is_null() {
                entry.remove("probability");
            } else {
                let value = probability
                    .as_f64()
                    .ok_or_else(|| StoreError::validation("触发概率必须是数字"))?;
                if !(0.0..=1.0).contains(&value) {
                    return Err(StoreError::validation("触发概率必须在 0%–100% 之间"));
                }
                let number =
                    Json::from_f64(value).ok_or_else(|| StoreError::validation("触发概率非法"))?;
                entry.insert("probability".to_string(), number);
            }
        }
        let mut conditions = entry
            .get("conditions")
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(enabled) = patch_obj.get("enabled").and_then(Json::as_bool) {
            if enabled {
                conditions.remove("enabled");
            } else {
                conditions.insert("enabled".to_string(), Json::Bool(false));
            }
        }
        if let Some(constant) = patch_obj.get("constant").and_then(Json::as_bool) {
            if constant {
                conditions.insert("constant".to_string(), Json::Bool(true));
            } else {
                conditions.remove("constant");
            }
        }
        entry.insert("conditions".to_string(), Json::Object(conditions));

        let updated_entry = Json::Object(entry);
        entries[position] = updated_entry.clone();
        book.insert("entries".to_string(), Json::Array(entries));
        let updated_book = Json::Object(book);
        let parsed = parse_lorebook(&updated_book).map_err(|errs| {
            StoreError::validation(format!("世界书校验失败：{}", errs.join("；")))
        })?;
        let priority = updated_entry
            .get("priority")
            .and_then(Json::as_i64)
            .unwrap_or(0);
        let group = updated_entry
            .get("inclusion_group")
            .and_then(Json::as_str)
            .map(str::to_string);
        let book_payload = updated_book.to_json_string();
        let entry_payload = updated_entry.to_json_string();
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE lore_books SET payload_json = ?1 WHERE card_id = ?2 AND lore_id = ?3",
            )?;
            stmt.bind_text(1, &book_payload)?;
            stmt.bind_text(2, card_id)?;
            stmt.bind_text(3, lore_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt = tx.prepare(
                "UPDATE lore_entries SET scope = ?1, priority = ?2, inclusion_group = ?3, payload_json = ?4 \
                 WHERE card_id = ?5 AND lore_id = ?6 AND entry_id = ?7",
            )?;
            stmt.bind_text(1, parsed.scope.as_str())?;
            stmt.bind_i64(2, priority)?;
            stmt.bind_opt_text(3, group.as_deref())?;
            stmt.bind_text(4, &entry_payload)?;
            stmt.bind_text(5, card_id)?;
            stmt.bind_text(6, lore_id)?;
            stmt.bind_text(7, entry_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt = tx.prepare(
                "DELETE FROM lore_index WHERE card_id = ?1 AND lore_id = ?2 AND entry_id = ?3",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, lore_id)?;
            stmt.bind_text(3, entry_id)?;
            stmt.execute()?;
        }
        for (kind, field) in [("key", "keys"), ("alias", "aliases")] {
            if let Some(items) = updated_entry.get(field).and_then(Json::as_array) {
                for item in items {
                    let term = item.as_str().unwrap_or_default().trim().to_lowercase();
                    if term.is_empty() {
                        continue;
                    }
                    let mut stmt = tx.prepare(
                        "INSERT OR IGNORE INTO lore_index(card_id, term, lore_id, entry_id, kind) \
                         VALUES(?1, ?2, ?3, ?4, ?5)",
                    )?;
                    stmt.bind_text(1, card_id)?;
                    stmt.bind_text(2, &term)?;
                    stmt.bind_text(3, lore_id)?;
                    stmt.bind_text(4, entry_id)?;
                    stmt.bind_text(5, kind)?;
                    stmt.execute()?;
                }
            }
        }
        tx.commit()?;
        Ok(Json::object(vec![
            ("card_id", Json::from(card_id.to_string())),
            ("lore_id", Json::from(lore_id.to_string())),
            ("entry", updated_entry),
        ]))
    }

    /// 向世界书追加一条条目：校验整本世界书后同步 lore_books / lore_entries / lore_index。
    pub fn create_lore_entry(
        &self,
        card_id: &str,
        lore_id: &str,
        entry: &Json,
    ) -> Result<Json, StoreError> {
        let entry_obj = entry
            .as_object()
            .ok_or_else(|| StoreError::validation("新条目必须是对象"))?;
        let entry_id = entry_obj
            .get("id")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| StoreError::validation("新条目必须填写 id"))?
            .to_string();
        let book_json = self
            .load_lorebook_json(card_id, lore_id)?
            .ok_or_else(|| StoreError::not_found("世界书不存在"))?;
        let mut book = book_json
            .as_object()
            .cloned()
            .ok_or_else(|| StoreError::io("世界书 payload 结构损坏"))?;
        let mut entries = book
            .get("entries")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        if entries
            .iter()
            .any(|item| item.get("id").and_then(Json::as_str) == Some(entry_id.as_str()))
        {
            return Err(StoreError::validation("条目 id 已存在"));
        }
        entries.push(entry.clone());
        book.insert("entries".to_string(), Json::Array(entries));
        let updated_book = Json::Object(book);
        let parsed = parse_lorebook(&updated_book).map_err(|errs| {
            StoreError::validation(format!("世界书校验失败：{}", errs.join("；")))
        })?;
        let normalized = parsed.to_json();
        let entry_payload = normalized
            .get("entries")
            .and_then(Json::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item.get("id").and_then(Json::as_str) == Some(entry_id.as_str()))
            })
            .cloned()
            .ok_or_else(|| StoreError::io("新条目归一化后丢失"))?;
        let priority = entry_payload
            .get("priority")
            .and_then(Json::as_i64)
            .unwrap_or(0);
        let group = entry_payload
            .get("inclusion_group")
            .and_then(Json::as_str)
            .map(str::to_string);

        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE lore_books SET payload_json = ?1, scope = ?2 WHERE card_id = ?3 AND lore_id = ?4",
            )?;
            stmt.bind_text(1, &normalized.to_json_string())?;
            stmt.bind_text(2, parsed.scope.as_str())?;
            stmt.bind_text(3, card_id)?;
            stmt.bind_text(4, lore_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt = tx.prepare(
                "INSERT INTO lore_entries(card_id, lore_id, entry_id, scope, priority, inclusion_group, payload_json) \
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, lore_id)?;
            stmt.bind_text(3, &entry_id)?;
            stmt.bind_text(4, parsed.scope.as_str())?;
            stmt.bind_i64(5, priority)?;
            stmt.bind_opt_text(6, group.as_deref())?;
            stmt.bind_text(7, &entry_payload.to_json_string())?;
            stmt.execute()?;
        }
        for (kind, field) in [("key", "keys"), ("alias", "aliases")] {
            if let Some(items) = entry_payload.get(field).and_then(Json::as_array) {
                for item in items {
                    let term = item.as_str().unwrap_or_default().trim().to_lowercase();
                    if term.is_empty() {
                        continue;
                    }
                    let mut stmt = tx.prepare(
                        "INSERT OR IGNORE INTO lore_index(card_id, term, lore_id, entry_id, kind) \
                         VALUES(?1, ?2, ?3, ?4, ?5)",
                    )?;
                    stmt.bind_text(1, card_id)?;
                    stmt.bind_text(2, &term)?;
                    stmt.bind_text(3, lore_id)?;
                    stmt.bind_text(4, &entry_id)?;
                    stmt.bind_text(5, kind)?;
                    stmt.execute()?;
                }
            }
        }
        tx.commit()?;
        Ok(Json::object(vec![
            ("card_id", Json::from(card_id.to_string())),
            ("lore_id", Json::from(lore_id.to_string())),
            ("entry", entry_payload),
        ]))
    }

    /// 删除一条世界书条目；世界书至少保留一条条目（清空整本请卸载整张卡）。
    pub fn delete_lore_entry(
        &self,
        card_id: &str,
        lore_id: &str,
        entry_id: &str,
    ) -> Result<Json, StoreError> {
        let book_json = self
            .load_lorebook_json(card_id, lore_id)?
            .ok_or_else(|| StoreError::not_found("世界书不存在"))?;
        let mut book = book_json
            .as_object()
            .cloned()
            .ok_or_else(|| StoreError::io("世界书 payload 结构损坏"))?;
        let entries = book
            .get("entries")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        let position = entries
            .iter()
            .position(|entry| entry.get("id").and_then(Json::as_str) == Some(entry_id))
            .ok_or_else(|| StoreError::not_found("世界书条目不存在"))?;
        if entries.len() <= 1 {
            return Err(StoreError::validation("世界书至少保留一条条目"));
        }
        let mut kept = entries;
        kept.remove(position);
        book.insert("entries".to_string(), Json::Array(kept));
        let updated_book = Json::Object(book);
        let parsed = parse_lorebook(&updated_book).map_err(|errs| {
            StoreError::validation(format!("世界书校验失败：{}", errs.join("；")))
        })?;
        let normalized = parsed.to_json();
        let tx = Tx::begin_immediate(&self.conn)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE lore_books SET payload_json = ?1 WHERE card_id = ?2 AND lore_id = ?3",
            )?;
            stmt.bind_text(1, &normalized.to_json_string())?;
            stmt.bind_text(2, card_id)?;
            stmt.bind_text(3, lore_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt = tx.prepare(
                "DELETE FROM lore_entries WHERE card_id = ?1 AND lore_id = ?2 AND entry_id = ?3",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, lore_id)?;
            stmt.bind_text(3, entry_id)?;
            stmt.execute()?;
        }
        {
            let mut stmt = tx.prepare(
                "DELETE FROM lore_index WHERE card_id = ?1 AND lore_id = ?2 AND entry_id = ?3",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, lore_id)?;
            stmt.bind_text(3, entry_id)?;
            stmt.execute()?;
        }
        tx.commit()?;
        Ok(Json::object(vec![
            ("card_id", Json::from(card_id.to_string())),
            ("lore_id", Json::from(lore_id.to_string())),
            ("deleted", Json::from(entry_id.to_string())),
        ]))
    }

    /// 某张卡的行数读数（卡不存在时返回全 0）。
    pub fn card_stats(&self, card_id: &str) -> Result<CardStats, StoreError> {
        let count = |table: &str| -> Result<u64, StoreError> {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE card_id = ?1");
            let mut stmt = self.conn.prepare(&sql)?;
            stmt.bind_text(1, card_id)?;
            if stmt.step()? == Step::Row {
                Ok(stmt.column_i64(0) as u64)
            } else {
                Ok(0)
            }
        };
        let card_rows = count("cards")?;
        let world_rows = count("worlds")?;
        let mut points = false;
        if let Some(current) = self.get_meta("current_world")? {
            let mut stmt = self
                .conn
                .prepare("SELECT 1 FROM worlds WHERE world_id = ?1 AND card_id = ?2 LIMIT 1")?;
            stmt.bind_text(1, &current)?;
            stmt.bind_text(2, card_id)?;
            points = stmt.step()? == Step::Row;
        }
        Ok(CardStats {
            card_rows,
            entity_rows: count("entities")?,
            world_rows,
            event_rows: count("system_events")?,
            lore_book_rows: count("lore_books")?,
            lore_entry_rows: count("lore_entries")?,
            lore_index_rows: count("lore_index")?,
            cache_rows: count("cache_entries")?,
            asset_rows: count("assets")?,
            recent_rows: count("recent_cards")?,
            current_world_points_to_card: points,
        })
    }

    /// 读 `meta`。
    pub fn get_meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT value FROM meta WHERE key = ?1")?;
        stmt.bind_text(1, key)?;
        if stmt.step()? == Step::Row {
            Ok(Some(stmt.column_text(0)))
        } else {
            Ok(None)
        }
    }

    /// 写/清 `meta`（`None` 表示删除该键）。
    pub fn set_meta(&self, key: &str, value: Option<&str>) -> Result<(), StoreError> {
        match value {
            Some(value) => {
                let mut stmt = self.conn.prepare(
                    "INSERT INTO meta(key, value) VALUES(?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )?;
                stmt.bind_text(1, key)?;
                stmt.bind_text(2, value)?;
                stmt.execute()
            }
            None => {
                let mut stmt = self.conn.prepare("DELETE FROM meta WHERE key = ?1")?;
                stmt.bind_text(1, key)?;
                stmt.execute()
            }
        }
    }

    /// 写入缓存记录（单事务）。
    pub fn put_cache(
        &self,
        card_id: &str,
        cache_key: &str,
        value: &Json,
    ) -> Result<(), StoreError> {
        let tx = Tx::begin_immediate(&self.conn)?;
        tx.put_cache(card_id, cache_key, value)?;
        tx.commit()
    }

    /// 写入一条系统事件（单事务）。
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
        payload: &Json,
    ) -> Result<(), StoreError> {
        let event_id = format!(
            "sev:{}",
            &sha256_hex(
                format!("{card_id}|{world_id}|{epoch}|{kind}|{title}|{dedupe_key:?}").as_bytes()
            )[..16]
        );
        let created_at = now_iso8601();
        let mut stmt = self.conn.prepare(
            "INSERT INTO system_events(event_id, card_id, world_id, epoch, kind, title, dedupe_key, visibility, created_at, payload_json) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
             ON CONFLICT(event_id) DO UPDATE SET payload_json = excluded.payload_json",
        )?;
        stmt.bind_text(1, &event_id)?;
        stmt.bind_text(2, card_id)?;
        stmt.bind_text(3, world_id)?;
        stmt.bind_i64(4, epoch)?;
        stmt.bind_text(5, kind)?;
        stmt.bind_text(6, title)?;
        stmt.bind_opt_text(7, dedupe_key)?;
        stmt.bind_text(8, visibility)?;
        stmt.bind_text(9, &created_at)?;
        stmt.bind_text(10, &payload.to_json_string())?;
        stmt.execute()
    }

    /// 从 `lore_books` 元数据与 `lore_entries` 行重建世界书 JSON。
    ///
    /// 10k 条目世界书的整本 `payload_json` 在 Android SQLite CursorWindow 上会超过单行上限
    /// （`Row too big to fit into CursorWindow`），因此所有读路径都走拆分后的条目行。
    fn load_lorebook_json(&self, card_id: &str, lore_id: &str) -> Result<Option<Json>, StoreError> {
        let scope = {
            let mut stmt = self.conn.prepare(
                "SELECT scope FROM lore_books WHERE card_id = ?1 AND lore_id = ?2 LIMIT 1",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, lore_id)?;
            if stmt.step()? != Step::Row {
                return Ok(None);
            }
            stmt.column_text(0)
        };
        let mut entries = Vec::new();
        let mut stmt = self.conn.prepare(
            "SELECT payload_json FROM lore_entries WHERE card_id = ?1 AND lore_id = ?2 ORDER BY rowid ASC",
        )?;
        stmt.bind_text(1, card_id)?;
        stmt.bind_text(2, lore_id)?;
        while stmt.step()? == Step::Row {
            let raw = stmt.column_text(0);
            let value = parse_str(&raw)
                .map_err(|err| StoreError::io(format!("世界书条目 JSON 损坏：{err}")))?;
            entries.push(value);
        }
        Ok(Some(Json::object(vec![
            ("lore_id", Json::from(lore_id.to_string())),
            ("scope", Json::from(scope)),
            ("entries", Json::Array(entries)),
        ])))
    }

    /// 读取某分区下全部世界书（归一化 JSON，按 lore_id 排序）。
    pub fn load_lorebooks(&self, card_id: &str) -> Result<Vec<(String, Json)>, StoreError> {
        let lore_ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT lore_id FROM lore_books WHERE card_id = ?1 ORDER BY lore_id ASC",
            )?;
            stmt.bind_text(1, card_id)?;
            let mut ids = Vec::new();
            while stmt.step()? == Step::Row {
                ids.push(stmt.column_text(0));
            }
            ids
        };
        let mut out = Vec::new();
        for lore_id in lore_ids {
            if let Some(value) = self.load_lorebook_json(card_id, &lore_id)? {
                out.push((lore_id, value));
            }
        }
        Ok(out)
    }

    /// 导入独立世界书：按 `card_id` 分区保存；`card_id=None` 时建占位分区 `lorebook:<lore_id>`。
    pub fn import_lorebook(
        &self,
        card_id: Option<&str>,
        package: &ImportedPackage,
    ) -> Result<LoreImportOutcome, StoreError> {
        let normalized = package
            .lorebooks
            .first()
            .ok_or_else(|| StoreError::validation("导入包不含世界书"))?;
        let book = parse_lorebook(normalized).map_err(|errs| {
            StoreError::validation(format!("世界书校验失败：{}", errs.join("；")))
        })?;
        let (partition, create_placeholder) = match card_id.map(str::trim).filter(|s| !s.is_empty())
        {
            Some(id) => {
                if !self.card_exists(id)? {
                    return Err(StoreError::not_found("目标角色卡不存在"));
                }
                (id.to_string(), false)
            }
            None => {
                let id = format!("lorebook:{}", book.lore_id);
                let exists = self.card_exists(&id)?;
                (id, !exists)
            }
        };
        if pair_exists(
            &self.conn,
            "SELECT 1 FROM lore_books WHERE card_id = ?1 AND lore_id = ?2 LIMIT 1",
            &partition,
            &book.lore_id,
        )? {
            return Err(StoreError::conflict("世界书已存在于该分区"));
        }
        let created_at = now_iso8601();
        let tx = Tx::begin_immediate(&self.conn)?;
        if create_placeholder {
            let payload_json = package.card.to_json_string();
            let content_hash = sha256_hex(normalized.to_json_string().as_bytes());
            let mut stmt = tx.prepare(
                "INSERT INTO cards(card_id, kind, format_version, source, name, save_id, world_id, payload_json, report_json, content_hash, imported_at) \
                 VALUES(?1, ?2, ?3, ?4, ?5, '', '', ?6, ?7, ?8, ?9)",
            )?;
            stmt.bind_text(1, &partition)?;
            stmt.bind_text(2, "lorebook")?;
            stmt.bind_text(3, &package.format_version)?;
            stmt.bind_text(4, &package.source)?;
            stmt.bind_text(5, &book.lore_id)?;
            stmt.bind_text(6, &payload_json)?;
            stmt.bind_text(7, &package.report.to_json().to_json_string())?;
            stmt.bind_text(8, &content_hash)?;
            stmt.bind_text(9, &created_at)?;
            stmt.execute()?;
        }
        let (lore_books, lore_entries, lore_index_terms) =
            insert_lorebook_tx(&tx, &partition, &book, normalized, &created_at)?;
        tx.commit()?;
        Ok(LoreImportOutcome {
            card_id: partition,
            lore_id: book.lore_id,
            lore_books,
            lore_entries,
            lore_index_terms,
            created_placeholder_card: create_placeholder,
        })
    }

    /// 只读生成卸载计划。
    pub fn plan_remove_card(&self, card_id: &str) -> Result<CascadeDeletePlan, StoreError> {
        let mut card_stmt = self
            .conn
            .prepare("SELECT world_id, save_id FROM cards WHERE card_id = ?1")?;
        card_stmt.bind_text(1, card_id)?;
        if card_stmt.step()? != Step::Row {
            return Err(StoreError::not_found("角色卡不存在"));
        }
        let card_world_id = card_stmt.column_text(0);
        let card_save_id = card_stmt.column_text(1);
        drop(card_stmt);

        let mut world_ids = Vec::new();
        let mut save_ids = BTreeSet::new();
        if !card_world_id.is_empty() {
            world_ids.push(card_world_id.clone());
        }
        if !card_save_id.is_empty() && validate_save_id(&card_save_id).is_ok() {
            save_ids.insert(card_save_id);
        }
        {
            let mut stmt = self.conn.prepare(
                "SELECT world_id, save_id FROM worlds WHERE card_id = ?1 ORDER BY world_id ASC",
            )?;
            stmt.bind_text(1, card_id)?;
            while stmt.step()? == Step::Row {
                let world_id = stmt.column_text(0);
                let save_id = stmt.column_text(1);
                if !world_ids.contains(&world_id) {
                    world_ids.push(world_id);
                }
                if !save_id.is_empty() && validate_save_id(&save_id).is_ok() {
                    save_ids.insert(save_id);
                }
            }
        }

        let counts = self.card_stats(card_id)?;
        let current_world = self.get_meta("current_world")?;
        let current_world_cleared = current_world
            .as_ref()
            .is_some_and(|current| world_ids.iter().any(|id| id == current));

        let mut save_db_files = Vec::new();
        let mut snapshot_files = Vec::new();
        for save_id in &save_ids {
            for (path, rel) in save_sidecar_files(&self.root, save_id) {
                if path.is_file() {
                    save_db_files.push(rel);
                }
            }
            let snap_dir = snapshots_dir(&self.root, save_id);
            collect_files(&snap_dir, &self.root, &mut snapshot_files)?;
        }
        snapshot_files.sort();

        let card_dir = card_dir_name(card_id);
        let assets_path = self.root.join("assets").join(&card_dir);
        let cache_path = self.root.join("cache").join(&card_dir);
        Ok(CascadeDeletePlan {
            card_id: card_id.to_string(),
            world_ids,
            save_ids: save_ids.into_iter().collect(),
            counts,
            save_db_files,
            snapshot_files,
            assets_dir: assets_path.exists().then(|| format!("assets/{card_dir}")),
            cache_dir: cache_path.exists().then(|| format!("cache/{card_dir}")),
            current_world,
            current_world_cleared,
        })
    }

    /// 执行卸载计划。
    pub fn execute_remove_card(
        &self,
        plan: CascadeDeletePlan,
    ) -> Result<CascadeDeleteReport, StoreError> {
        self.remove_card_with_fault(plan, FaultPoint::None)
    }

    fn remove_card_with_fault(
        &self,
        plan: CascadeDeletePlan,
        fault: FaultPoint,
    ) -> Result<CascadeDeleteReport, StoreError> {
        if !self.card_exists(&plan.card_id)? {
            return Err(StoreError::not_found("角色卡不存在"));
        }
        let tx = Tx::begin_immediate(&self.conn)?;
        let mut deleted = CardStats::default();
        let deletes: [(&str, &str); 10] = [
            ("lore_index", "DELETE FROM lore_index WHERE card_id = ?1"),
            (
                "lore_entries",
                "DELETE FROM lore_entries WHERE card_id = ?1",
            ),
            ("lore_books", "DELETE FROM lore_books WHERE card_id = ?1"),
            (
                "cache_entries",
                "DELETE FROM cache_entries WHERE card_id = ?1",
            ),
            (
                "system_events",
                "DELETE FROM system_events WHERE card_id = ?1",
            ),
            ("entities", "DELETE FROM entities WHERE card_id = ?1"),
            ("worlds", "DELETE FROM worlds WHERE card_id = ?1"),
            ("assets", "DELETE FROM assets WHERE card_id = ?1"),
            (
                "recent_cards",
                "DELETE FROM recent_cards WHERE card_id = ?1",
            ),
            ("cards", "DELETE FROM cards WHERE card_id = ?1"),
        ];
        for (index, (table, sql)) in deletes.iter().enumerate() {
            let removed = {
                let mut stmt = tx.prepare(sql)?;
                stmt.bind_text(1, &plan.card_id)?;
                stmt.execute()?;
                tx.changes() as u64
            };
            match *table {
                "lore_index" => deleted.lore_index_rows = removed,
                "lore_entries" => deleted.lore_entry_rows = removed,
                "lore_books" => deleted.lore_book_rows = removed,
                "cache_entries" => deleted.cache_rows = removed,
                "system_events" => deleted.event_rows = removed,
                "entities" => deleted.entity_rows = removed,
                "worlds" => deleted.world_rows = removed,
                "assets" => deleted.asset_rows = removed,
                "recent_cards" => deleted.recent_rows = removed,
                "cards" => deleted.card_rows = removed,
                _ => {}
            }
            if fault == FaultPoint::DuringDbDelete && index == 3 {
                // 事务未提交即返回：Tx Drop 自动 ROLLBACK，不留半删状态。
                return Err(StoreError::io("故障注入：数据库删除中途失败"));
            }
        }
        if plan.current_world_cleared {
            let mut stmt = tx.prepare("DELETE FROM meta WHERE key = 'current_world'")?;
            stmt.execute()?;
        }
        if fault == FaultPoint::BeforeStage {
            return Err(StoreError::io("故障注入：文件暂存前失败"));
        }

        // 文件两阶段删除：先移入回收站（可逆），事务提交后再真正删除。
        let trash_parent = self.root.join(".trash");
        let trash_dir = trash_parent.join(format!(
            "{}-{}",
            card_dir_name(&plan.card_id),
            &sha256_hex(
                format!("{}|{}|{}", plan.card_id, now_iso8601(), std::process::id()).as_bytes()
            )[..12]
        ));
        let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();

        let stage_result = (|| -> Result<(), StoreError> {
            fs::create_dir_all(&trash_dir)
                .map_err(|err| StoreError::io(format!("创建回收站目录失败：{err}")))?;
            for rel in &plan.save_db_files {
                let from = self.root.join(rel);
                if from.exists() {
                    stage_item(&from, &trash_dir.join(rel), &mut staged, fault)?;
                }
            }
            for save_id in &plan.save_ids {
                let snap_dir = snapshots_dir(&self.root, save_id);
                if snap_dir.exists() {
                    let to = trash_dir.join("snapshots").join(save_id);
                    stage_item(&snap_dir, &to, &mut staged, fault)?;
                }
            }
            if let Some(rel) = &plan.assets_dir {
                let from = self.root.join(rel);
                if from.exists() {
                    stage_item(&from, &trash_dir.join(rel), &mut staged, fault)?;
                }
            }
            if let Some(rel) = &plan.cache_dir {
                let from = self.root.join(rel);
                if from.exists() {
                    stage_item(&from, &trash_dir.join(rel), &mut staged, fault)?;
                }
            }
            if fault == FaultPoint::MidStage {
                return Err(StoreError::io("故障注入：文件暂存中途失败"));
            }
            Ok(())
        })();

        if let Err(err) = stage_result {
            restore_staged(&staged);
            let _ = remove_dir_best_effort(&trash_dir);
            let _ = fs::remove_dir(&trash_parent);
            return Err(err);
        }
        if fault == FaultPoint::BeforeCommit {
            restore_staged(&staged);
            let _ = remove_dir_best_effort(&trash_dir);
            let _ = fs::remove_dir(&trash_parent);
            return Err(StoreError::io("故障注入：事务提交前失败"));
        }
        if let Err(err) = tx.commit() {
            restore_staged(&staged);
            let _ = remove_dir_best_effort(&trash_dir);
            let _ = fs::remove_dir(&trash_parent);
            return Err(err);
        }

        // 提交后再清理回收站；失败则标记延后（原路径已全部移走，不属于半删）。
        let mut trash_cleanup_deferred = false;
        if fault == FaultPoint::AfterCommit || !remove_dir_best_effort(&trash_dir) {
            trash_cleanup_deferred = true;
        }
        if !trash_cleanup_deferred {
            let _ = fs::remove_dir(&trash_parent);
        }

        let card_dir = card_dir_name(&plan.card_id);
        let snapshots_gone = plan
            .save_ids
            .iter()
            .all(|save_id| !snapshots_dir(&self.root, save_id).exists());
        deleted.current_world_points_to_card = false;
        Ok(CascadeDeleteReport {
            card_id: plan.card_id.clone(),
            deleted,
            save_dbs_removed: plan
                .save_db_files
                .iter()
                .filter(|rel| rel.ends_with(".db"))
                .cloned()
                .collect(),
            snapshot_files_removed: plan.snapshot_files.len() as u64,
            snapshots_dir_removed: snapshots_gone,
            assets_dir_removed: !self.root.join("assets").join(&card_dir).exists(),
            cache_dir_removed: !self.root.join("cache").join(&card_dir).exists(),
            recent_rows_removed: plan.counts.recent_rows,
            current_world_cleared: plan.current_world_cleared,
            previous_current_world: plan.current_world.clone(),
            trash_cleanup_deferred,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn import_card(
        &self,
        package: &ImportedPackage,
        name: &str,
        world_id: &str,
        save_id: &str,
        seed: &str,
        content_hash: &str,
        state_hash: &str,
        created_at: &str,
    ) -> Result<(u64, u64, u64, u64), StoreError> {
        if self.card_exists(&package.card_id)? {
            return Err(StoreError::conflict("card_id 已存在，拒绝重复导入"));
        }
        let card_dir = card_dir_name(&package.card_id);
        let assets_parent = self.root.join("assets");
        let target_assets = assets_parent.join(&card_dir);
        if target_assets.exists() {
            return Err(StoreError::conflict("对应资产目录已存在，拒绝覆盖"));
        }
        let staging = self.root.join(".staging").join(format!(
            "{}-{}",
            card_dir,
            &sha256_hex(
                format!(
                    "{}|{}|{}",
                    package.card_id,
                    now_iso8601(),
                    std::process::id()
                )
                .as_bytes()
            )[..12]
        ));
        let stage_result = (|| -> Result<(), StoreError> {
            fs::create_dir_all(&staging)
                .map_err(|err| StoreError::io(format!("创建导入暂存目录失败：{err}")))?;
            for asset in &package.assets {
                if asset.name.contains('/') || asset.name.contains('\\') {
                    return Err(StoreError::validation("资产文件名非法"));
                }
                let path = staging.join(&asset.name);
                fs::write(&path, &asset.bytes)
                    .map_err(|err| StoreError::io(format!("写入资产文件失败：{err}")))?;
            }
            fs::create_dir_all(&assets_parent)
                .map_err(|err| StoreError::io(format!("创建资产目录失败：{err}")))?;
            fs::rename(&staging, &target_assets)
                .map_err(|err| StoreError::io(format!("落盘资产目录失败：{err}")))?;
            Ok(())
        })();
        if let Err(err) = stage_result {
            let _ = remove_dir_best_effort(&staging);
            let _ = remove_dir_best_effort(&target_assets);
            return Err(err);
        }

        let write_result = (|| -> Result<(u64, u64, u64, u64), StoreError> {
            let tx = Tx::begin_immediate(&self.conn)?;
            {
                let payload_json = package.card.to_json_string();
                let report_json = package.report.to_json().to_json_string();
                let mut stmt = tx.prepare(
                    "INSERT INTO cards(card_id, kind, format_version, source, name, save_id, world_id, payload_json, report_json, content_hash, imported_at) \
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )?;
                stmt.bind_text(1, &package.card_id)?;
                stmt.bind_text(2, &package.kind)?;
                stmt.bind_text(3, &package.format_version)?;
                stmt.bind_text(4, &package.source)?;
                stmt.bind_text(5, name)?;
                stmt.bind_text(6, save_id)?;
                stmt.bind_text(7, world_id)?;
                stmt.bind_text(8, &payload_json)?;
                stmt.bind_text(9, &report_json)?;
                stmt.bind_text(10, content_hash)?;
                stmt.bind_text(11, created_at)?;
                stmt.execute()?;
            }
            {
                let entity_id = format!("entity:{}", package.card_id);
                let role_type = package
                    .card
                    .get("role_type")
                    .and_then(Json::as_str)
                    .unwrap_or("character");
                let mut stmt = tx.prepare(
                    "INSERT INTO entities(card_id, entity_id, role_type, payload_json) VALUES(?1, ?2, ?3, ?4)",
                )?;
                stmt.bind_text(1, &package.card_id)?;
                stmt.bind_text(2, &entity_id)?;
                stmt.bind_text(3, role_type)?;
                stmt.bind_text(4, &package.card.to_json_string())?;
                stmt.execute()?;
            }
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO worlds(world_id, card_id, save_id, seed, state_hash, created_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                )?;
                stmt.bind_text(1, world_id)?;
                stmt.bind_text(2, &package.card_id)?;
                stmt.bind_text(3, save_id)?;
                stmt.bind_text(4, seed)?;
                stmt.bind_text(5, state_hash)?;
                stmt.bind_text(6, created_at)?;
                stmt.execute()?;
            }
            let mut lore_books = 0u64;
            let mut lore_entries = 0u64;
            let mut lore_index_terms = 0u64;
            for lore_json in &package.lorebooks {
                let book = parse_lorebook(lore_json).map_err(|errs| {
                    StoreError::validation(format!("世界书校验失败：{}", errs.join("；")))
                })?;
                let (books, entries, terms) =
                    insert_lorebook_tx(&tx, &package.card_id, &book, lore_json, created_at)?;
                lore_books += books;
                lore_entries += entries;
                lore_index_terms += terms;
            }
            for asset in &package.assets {
                let rel_path = format!("assets/{card_dir}/{}", asset.name);
                let mut stmt = tx.prepare(
                    "INSERT INTO assets(card_id, name, kind, source, rel_path, bytes, sha256) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?;
                stmt.bind_text(1, &package.card_id)?;
                stmt.bind_text(2, &asset.name)?;
                stmt.bind_text(3, &asset.kind)?;
                stmt.bind_text(4, &asset.source)?;
                stmt.bind_text(5, &rel_path)?;
                stmt.bind_i64(6, asset.bytes.len() as i64)?;
                stmt.bind_text(7, &asset.sha256)?;
                stmt.execute()?;
            }
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO meta(key, value) VALUES('current_world', ?1) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                )?;
                stmt.bind_text(1, world_id)?;
                stmt.execute()?;
            }
            {
                let next_seq: i64 = {
                    let mut stmt =
                        tx.prepare("SELECT COALESCE(MAX(seq), 0) + 1 FROM recent_cards")?;
                    if stmt.step()? == Step::Row {
                        stmt.column_i64(0)
                    } else {
                        1
                    }
                };
                let mut stmt = tx.prepare(
                    "INSERT INTO recent_cards(card_id, last_used_at, seq) VALUES(?1, ?2, ?3) \
                     ON CONFLICT(card_id) DO UPDATE SET last_used_at = excluded.last_used_at, seq = excluded.seq",
                )?;
                stmt.bind_text(1, &package.card_id)?;
                stmt.bind_text(2, created_at)?;
                stmt.bind_i64(3, next_seq)?;
                stmt.execute()?;
            }
            tx.commit()?;
            Ok((
                package.assets.len() as u64,
                lore_books,
                lore_entries,
                lore_index_terms,
            ))
        })();

        match write_result {
            Ok(counts) => Ok(counts),
            Err(err) => {
                let _ = remove_dir_best_effort(&target_assets);
                let _ = fs::remove_dir(self.root.join(".staging"));
                Err(err)
            }
        }
    }
}

impl<'a> Tx<'a> {
    /// 在事务内写入缓存记录。
    pub fn put_cache(
        &self,
        card_id: &str,
        cache_key: &str,
        value: &Json,
    ) -> Result<(), StoreError> {
        let created_at = now_iso8601();
        let mut stmt = self.prepare(
            "INSERT INTO cache_entries(card_id, cache_key, value_json, created_at) VALUES(?1, ?2, ?3, ?4) \
             ON CONFLICT(card_id, cache_key) DO UPDATE SET value_json = excluded.value_json, created_at = excluded.created_at",
        )?;
        stmt.bind_text(1, card_id)?;
        stmt.bind_text(2, cache_key)?;
        stmt.bind_text(3, &value.to_json_string())?;
        stmt.bind_text(4, &created_at)?;
        stmt.execute()
    }
}

/// 卸载失败注入点（仅测试使用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaultPoint {
    None,
    DuringDbDelete,
    BeforeStage,
    MidStage,
    BeforeCommit,
    AfterCommit,
}

impl ContentStore {
    #[cfg(test)]
    pub(crate) fn remove_card_with_fault_for_test(
        &self,
        plan: CascadeDeletePlan,
        fault: FaultPoint,
    ) -> Result<CascadeDeleteReport, StoreError> {
        self.remove_card_with_fault(plan, fault)
    }
}

/// 资产目录名：ASCII 安全前缀 + card_id 哈希后缀（跨平台、防路径穿越）。
pub fn card_dir_name(card_id: &str) -> String {
    let hash = sha256_hex(card_id.as_bytes());
    let mut slug = String::new();
    for ch in card_id.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch.to_ascii_lowercase());
        } else {
            slug.push('_');
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let trimmed = slug.trim_matches('_');
    let prefix = if trimmed.is_empty() { "card" } else { trimmed };
    format!("{prefix}_{}", &hash[..8])
}

fn save_id_for(card_id: &str) -> String {
    sha256_hex(card_id.as_bytes())[..16].to_string()
}

fn save_sidecar_files(root: &Path, save_id: &str) -> Vec<(PathBuf, String)> {
    let main = save_db_path(root, save_id);
    let base = format!("save_{save_id}.db");
    vec![
        (main.clone(), base.clone()),
        (sidecar(&main, "-wal"), format!("{base}-wal")),
        (sidecar(&main, "-shm"), format!("{base}-shm")),
        (sidecar(&main, "-journal"), format!("{base}-journal")),
    ]
}

fn sidecar(main: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = main.file_name().map(OsString::from).unwrap_or_default();
    name.push(suffix);
    main.with_file_name(name)
}

fn collect_files(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<(), StoreError> {
    if !dir.exists() {
        return Ok(());
    }
    let entries =
        fs::read_dir(dir).map_err(|err| StoreError::io(format!("读取快照目录失败：{err}")))?;
    for entry in entries {
        let path = entry
            .map_err(|err| StoreError::io(format!("读取快照目录项失败：{err}")))?
            .path();
        if path.is_dir() {
            collect_files(&path, root, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn remove_stale_save(root: &Path, save_id: &str) -> Result<(), StoreError> {
    remove_save_artifacts(root, save_id).map(|_| ())
}

/// 删除一个动态存档的 DB / sidecar / 快照目录，并返回相对根目录的已删文件清单。
/// 只清理 `save_<save_id>.db*` 与 `snapshots/<save_id>/`，不触碰内容库与存档索引。
pub(crate) fn remove_save_artifacts(root: &Path, save_id: &str) -> Result<Vec<String>, StoreError> {
    if validate_save_id(save_id).is_err() {
        return Err(StoreError::validation("save_id 非法"));
    }
    let mut removed = Vec::new();
    for (path, rel) in save_sidecar_files(root, save_id) {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(rel),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StoreError::io(format!("清理旧存档失败：{err}"))),
        }
    }
    let snap_dir = snapshots_dir(root, save_id);
    if snap_dir.exists() {
        collect_files(&snap_dir, root, &mut removed)?;
        if !remove_dir_best_effort(&snap_dir) {
            return Err(StoreError::io("清理旧快照失败"));
        }
    }
    Ok(removed)
}

/// `Store::import_card` 的实现：动态存档 + 内容库 + 资产目录，任一步失败回收已落盘文件。
pub(crate) fn import_card_into_store(
    store: &Store,
    package: &ImportedPackage,
) -> Result<CardImportResult, StoreError> {
    let root = &store.root;
    let content = &store.content;
    let name = package
        .card
        .get("identity")
        .and_then(|identity| identity.get("name"))
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| StoreError::validation("导入包缺少实体名称 identity.name"))?
        .to_string();
    if content.card_exists(&package.card_id)? {
        return Err(StoreError::conflict("card_id 已存在，拒绝重复导入"));
    }
    let payload_json = package.card.to_json_string();
    let content_hash = sha256_hex(payload_json.as_bytes());
    let world_id = format!("world:{}", package.card_id);
    let save_id = save_id_for(&package.card_id);
    let seed =
        sha256_hex(format!("weilan-world-seed-v1:{}:{}", package.card_id, content_hash).as_bytes());
    let created_at = now_iso8601();
    let initial_state = WorldEngine::init(&seed, &world_id);
    let state_hash = initial_state.content_hash();

    remove_stale_save(root, &save_id)?;
    let save = SaveStore::create_initialized(
        root,
        &save_id,
        &world_id,
        &package.card_id,
        &seed,
        &initial_state,
        &created_at,
    )
    .inspect_err(|_| {
        let _ = remove_stale_save(root, &save_id);
    })?;
    drop(save);

    match content.import_card(
        package,
        &name,
        &world_id,
        &save_id,
        &seed,
        &content_hash,
        &state_hash,
        &created_at,
    ) {
        Ok((assets, lore_books, lore_entries, lore_index_terms)) => {
            let card_dir = card_dir_name(&package.card_id);
            Ok(CardImportResult {
                card_id: package.card_id.clone(),
                world_id,
                save_db: format!("save_{save_id}.db"),
                save_id,
                content_hash,
                state_hash,
                assets,
                lore_books,
                lore_entries,
                lore_index_terms,
                assets_dir: format!("assets/{card_dir}"),
                warnings: package.report.warnings.len() as u64,
            })
        }
        Err(err) => {
            let _ = remove_stale_save(root, &save_id);
            Err(err)
        }
    }
}

fn pair_exists(conn: &Connection, sql: &str, a: &str, b: &str) -> Result<bool, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    stmt.bind_text(1, a)?;
    stmt.bind_text(2, b)?;
    Ok(stmt.step()? == Step::Row)
}

fn notes_to_json(notes: &[world_lore::CompatNote]) -> String {
    Json::Array(
        notes
            .iter()
            .map(|note| {
                Json::object(vec![
                    ("entry_id", Json::from(note.entry_id.clone())),
                    ("field", Json::from(note.field.clone())),
                    (
                        "mapped_to",
                        note.mapped_to.clone().map_or(Json::Null, Json::from),
                    ),
                    ("ignored", Json::from(note.ignored)),
                    ("reason", Json::from(note.reason.clone())),
                ])
            })
            .collect(),
    )
    .to_json_string()
}

fn ensure_object<'a>(
    map: &'a mut BTreeMap<String, Json>,
    key: &str,
) -> &'a mut BTreeMap<String, Json> {
    if !matches!(map.get(key), Some(Json::Object(_))) {
        map.insert(key.to_string(), Json::Object(BTreeMap::new()));
    }
    match map.get_mut(key) {
        Some(Json::Object(value)) => value,
        _ => unreachable!("刚写入的 Json::Object 必定存在"),
    }
}

fn insert_lorebook_tx(
    tx: &Tx<'_>,
    card_id: &str,
    book: &world_lore::LoreBook,
    raw_json: &Json,
    created_at: &str,
) -> Result<(u64, u64, u64), StoreError> {
    let notes = if book.compat_notes.is_empty() {
        compat_mapping_report(raw_json)
    } else {
        book.compat_notes.clone()
    };
    {
        let mut stmt = tx.prepare(
            "INSERT INTO lore_books(card_id, lore_id, scope, payload_json, compat_json, imported_at) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        stmt.bind_text(1, card_id)?;
        stmt.bind_text(2, &book.lore_id)?;
        stmt.bind_text(3, book.scope.as_str())?;
        stmt.bind_text(4, &book.to_json().to_json_string())?;
        stmt.bind_text(5, &notes_to_json(&notes))?;
        stmt.bind_text(6, created_at)?;
        stmt.execute()?;
    }
    let mut index_terms = 0u64;
    for entry in &book.entries {
        {
            let mut stmt = tx.prepare(
                "INSERT INTO lore_entries(card_id, lore_id, entry_id, scope, priority, inclusion_group, payload_json) \
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            stmt.bind_text(1, card_id)?;
            stmt.bind_text(2, &book.lore_id)?;
            stmt.bind_text(3, &entry.id)?;
            stmt.bind_text(4, book.scope.as_str())?;
            stmt.bind_i64(5, entry.priority)?;
            stmt.bind_opt_text(6, entry.inclusion_group.as_deref())?;
            let entry_json = book
                .to_json()
                .get("entries")
                .and_then(Json::as_array)
                .and_then(|entries| {
                    entries
                        .iter()
                        .find(|e| e.get("id").and_then(Json::as_str) == Some(entry.id.as_str()))
                })
                .cloned()
                .unwrap_or(Json::Null);
            stmt.bind_text(7, &entry_json.to_json_string())?;
            stmt.execute()?;
        }
        for (kind, terms) in [("key", &entry.keys), ("alias", &entry.aliases)] {
            for term in terms {
                let normalized = term.trim().to_lowercase();
                if normalized.is_empty() {
                    continue;
                }
                let mut stmt = tx.prepare(
                    "INSERT OR IGNORE INTO lore_index(card_id, term, lore_id, entry_id, kind) \
                     VALUES(?1, ?2, ?3, ?4, ?5)",
                )?;
                stmt.bind_text(1, card_id)?;
                stmt.bind_text(2, &normalized)?;
                stmt.bind_text(3, &book.lore_id)?;
                stmt.bind_text(4, &entry.id)?;
                stmt.bind_text(5, kind)?;
                stmt.execute()?;
                if tx.changes() > 0 {
                    index_terms += 1;
                }
            }
        }
    }
    Ok((1, book.entries.len() as u64, index_terms))
}

fn stage_item(
    from: &Path,
    to: &Path,
    staged: &mut Vec<(PathBuf, PathBuf)>,
    fault: FaultPoint,
) -> Result<(), StoreError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| StoreError::io(format!("创建回收站子目录失败：{err}")))?;
    }
    fs::rename(from, to).map_err(|err| StoreError::io(format!("暂存待删文件失败：{err}")))?;
    staged.push((from.to_path_buf(), to.to_path_buf()));
    if fault == FaultPoint::MidStage && !staged.is_empty() {
        return Err(StoreError::io("故障注入：文件暂存中途失败"));
    }
    Ok(())
}

/// 尽力递归删除目录：Windows 上 `fs::remove_dir_all` 在文件句柄尚未释放时可能卡住/失败，
/// 改为逐项删除文件再删目录，返回是否彻底清空。
pub(crate) fn remove_dir_best_effort(path: &Path) -> bool {
    fn remove(path: &Path) -> bool {
        if !path.exists() {
            return true;
        }
        if path.is_dir() {
            let mut ok = true;
            if let Ok(entries) = fs::read_dir(path) {
                let children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                for child in children {
                    ok &= remove(&child);
                }
            }
            for attempt in 0..5 {
                if fs::remove_dir(path).is_ok() && !path.exists() {
                    return ok;
                }
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                }
            }
            false
        } else {
            for attempt in 0..5 {
                let _ = fs::remove_file(path);
                if !path.exists() {
                    return true;
                }
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
                }
            }
            false
        }
    }
    remove(path)
}
fn restore_staged(staged: &[(PathBuf, PathBuf)]) {
    for (from, to) in staged.iter().rev() {
        if to.exists() {
            if let Some(parent) = from.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::rename(to, from);
        }
    }
}

/// 让外部也能拿到 `card_dir_name` 的结果用于断言。
#[cfg(test)]
pub fn card_assets_rel_dir(card_id: &str) -> String {
    format!("assets/{}", card_dir_name(card_id))
}

/// 让外部也能拿到 `card_dir_name` 的结果用于缓存目录断言。
#[cfg(test)]
pub fn card_cache_rel_dir(card_id: &str) -> String {
    format!("cache/{}", card_dir_name(card_id))
}

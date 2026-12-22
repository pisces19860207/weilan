// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 数据库迁移（content.db 与 save_<id>.db 各自的版本链；幂等、逐条事务）。
#![forbid(unsafe_code)]

use crate::error::StoreError;
use crate::sqlite_ffi::Connection;
use world_core::now_iso8601;

/// 一条迁移：`version` 单调递增，`sql` 为内部固定 DDL/DML（不接受外部输入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

const CONTENT_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "content_schema_v1",
        sql: "
CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cards (
  card_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  format_version TEXT NOT NULL,
  source TEXT NOT NULL,
  name TEXT NOT NULL,
  save_id TEXT NOT NULL,
  world_id TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  report_json TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  imported_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS entities (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  entity_id TEXT NOT NULL,
  role_type TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  PRIMARY KEY (card_id, entity_id)
);
CREATE TABLE IF NOT EXISTS worlds (
  world_id TEXT PRIMARY KEY,
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  save_id TEXT NOT NULL,
  seed TEXT NOT NULL,
  state_hash TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS system_events (
  event_id TEXT PRIMARY KEY,
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  world_id TEXT NOT NULL,
  epoch INTEGER NOT NULL,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  dedupe_key TEXT,
  visibility TEXT NOT NULL,
  created_at TEXT NOT NULL,
  payload_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS lore_books (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  lore_id TEXT NOT NULL,
  scope TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  compat_json TEXT NOT NULL,
  imported_at TEXT NOT NULL,
  PRIMARY KEY (card_id, lore_id)
);
CREATE TABLE IF NOT EXISTS lore_entries (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  lore_id TEXT NOT NULL,
  entry_id TEXT NOT NULL,
  scope TEXT NOT NULL,
  priority INTEGER NOT NULL,
  inclusion_group TEXT,
  payload_json TEXT NOT NULL,
  PRIMARY KEY (card_id, lore_id, entry_id)
);
CREATE TABLE IF NOT EXISTS lore_index (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  term TEXT NOT NULL,
  lore_id TEXT NOT NULL,
  entry_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  PRIMARY KEY (card_id, term, lore_id, entry_id, kind)
);
CREATE TABLE IF NOT EXISTS cache_entries (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  cache_key TEXT NOT NULL,
  value_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (card_id, cache_key)
);
CREATE TABLE IF NOT EXISTS assets (
  card_id TEXT NOT NULL REFERENCES cards(card_id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  source TEXT NOT NULL,
  rel_path TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  sha256 TEXT NOT NULL,
  PRIMARY KEY (card_id, name)
);
CREATE TABLE IF NOT EXISTS recent_cards (
  card_id TEXT PRIMARY KEY REFERENCES cards(card_id) ON DELETE CASCADE,
  last_used_at TEXT NOT NULL,
  seq INTEGER NOT NULL
);
INSERT OR IGNORE INTO meta(key, value) VALUES ('schema_version', '1');
",
    },
    Migration {
        version: 2,
        name: "content_persona_v2",
        sql: "
CREATE TABLE IF NOT EXISTS personas (
  persona_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  persona_json TEXT NOT NULL,
  world_overrides_json TEXT NOT NULL,
  private_fields_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO meta(key, value) VALUES ('schema_version', '2')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
",
    },
    Migration {
        version: 3,
        name: "content_profiles_v3",
        sql: "
CREATE TABLE IF NOT EXISTS connection_profiles (
  profile_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  profile_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS prompt_profiles (
  profile_id TEXT PRIMARY KEY,
  profile_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO meta(key, value) VALUES ('schema_version', '3')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
",
    },
];

const SAVE_MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "save_schema_v1",
        sql: "
CREATE TABLE IF NOT EXISTS save_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS world_state (
  world_id TEXT PRIMARY KEY,
  rev INTEGER NOT NULL,
  state_json TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS snapshots (
  snapshot_id TEXT PRIMARY KEY,
  world_id TEXT NOT NULL,
  rev INTEGER NOT NULL,
  content_hash TEXT NOT NULL,
  state_json TEXT NOT NULL,
  file_name TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS event_log (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  event_id TEXT NOT NULL UNIQUE,
  world_id TEXT NOT NULL,
  rev INTEGER NOT NULL,
  kind TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);
INSERT OR IGNORE INTO save_meta(key, value) VALUES ('schema_version', '1');
",
    },
    Migration {
        version: 2,
        name: "save_persona_snapshot_v2",
        sql: "
CREATE TABLE IF NOT EXISTS persona_snapshots (
  snapshot_id INTEGER PRIMARY KEY AUTOINCREMENT,
  persona_id TEXT NOT NULL,
  source_hash TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  snapshot_json TEXT NOT NULL,
  bound_at TEXT NOT NULL
);
INSERT INTO save_meta(key, value) VALUES ('schema_version', '2')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
",
    },
    Migration {
        version: 3,
        name: "save_narrate_turn_v3",
        sql: "
CREATE TABLE IF NOT EXISTS chat_messages (
  message_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  role TEXT NOT NULL,
  speaker_id TEXT,
  text TEXT NOT NULL,
  raw_text TEXT NOT NULL,
  included_in_context INTEGER NOT NULL,
  turn_id TEXT,
  variant_id TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_messages_session ON chat_messages(session_id, seq);
CREATE TABLE IF NOT EXISTS turn_drafts (
  draft_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  epoch INTEGER NOT NULL,
  base_rev INTEGER NOT NULL,
  player_input TEXT NOT NULL,
  continues_message_id TEXT,
  selected_variant_id TEXT,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_turn_drafts_session ON turn_drafts(session_id, status);
CREATE TABLE IF NOT EXISTS reply_variants (
  variant_id TEXT PRIMARY KEY,
  draft_id TEXT NOT NULL REFERENCES turn_drafts(draft_id) ON DELETE CASCADE,
  ordinal INTEGER NOT NULL,
  text_raw TEXT NOT NULL,
  text_display TEXT NOT NULL,
  world_effects_json TEXT NOT NULL,
  parse_status TEXT NOT NULL,
  profile_id TEXT,
  seed INTEGER,
  continues_variant_id TEXT,
  lore_activations_json TEXT NOT NULL,
  attempts INTEGER NOT NULL,
  note TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_reply_variants_draft ON reply_variants(draft_id, ordinal);
CREATE TABLE IF NOT EXISTS memory_summaries (
  summary_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  covers_json TEXT NOT NULL,
  text TEXT NOT NULL,
  source_rev INTEGER,
  created_at TEXT NOT NULL,
  generator TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_memory_summaries_session ON memory_summaries(session_id, created_at);
CREATE TABLE IF NOT EXISTS state_counters (
  name TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);
INSERT INTO save_meta(key, value) VALUES ('schema_version', '3')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
",
    },
    Migration {
        version: 4,
        name: "save_sim_rules_v4",
        sql: "
CREATE TABLE IF NOT EXISTS sim_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  world_id TEXT NOT NULL,
  tick INTEGER NOT NULL,
  state_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS system_events (
  event_id TEXT PRIMARY KEY,
  system_id TEXT NOT NULL,
  world_id TEXT NOT NULL,
  epoch INTEGER NOT NULL,
  event_type TEXT NOT NULL,
  title TEXT NOT NULL,
  visibility TEXT NOT NULL,
  dedupe_key TEXT UNIQUE,
  created_at TEXT NOT NULL,
  payload_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_system_events_system ON system_events(system_id, dedupe_key);
INSERT INTO save_meta(key, value) VALUES ('schema_version', '4')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
",
    },
];

/// content.db 的迁移列表。
pub(crate) fn content_migrations() -> &'static [Migration] {
    CONTENT_MIGRATIONS
}

/// save_<id>.db 的迁移列表。
pub(crate) fn save_migrations() -> &'static [Migration] {
    SAVE_MIGRATIONS
}

/// 应用迁移：已应用的版本跳过；每条迁移在 `BEGIN IMMEDIATE` 事务内执行并登记。
/// 返回当前最高已应用版本号。
pub(crate) fn apply_migrations(
    conn: &Connection,
    migrations: &[Migration],
) -> Result<u32, StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (\
         version INTEGER PRIMARY KEY,\
         name TEXT NOT NULL,\
         applied_at TEXT NOT NULL\
         );",
    )?;
    let mut sorted: Vec<&Migration> = migrations.iter().collect();
    sorted.sort_by_key(|m| m.version);
    let mut applied: Vec<u32> = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT version FROM schema_migrations ORDER BY version")?;
        while stmt.step()? == crate::sqlite_ffi::Step::Row {
            applied.push(stmt.column_i64(0) as u32);
        }
    }
    let mut max_version = applied.iter().copied().max().unwrap_or(0);
    for migration in sorted {
        if applied.contains(&migration.version) {
            continue;
        }
        let tx = crate::Tx::begin_immediate(conn)?;
        tx.execute_batch(migration.sql)?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO schema_migrations(version, name, applied_at) VALUES(?1, ?2, ?3)",
            )?;
            stmt.bind_i64(1, i64::from(migration.version))?;
            stmt.bind_text(2, migration.name)?;
            stmt.bind_text(3, &now_iso8601())?;
            stmt.execute()?;
        }
        tx.commit()?;
        max_version = max_version.max(migration.version);
    }
    Ok(max_version)
}

/// 只读查询当前已应用的最高迁移版本（单测断言用）。
#[cfg(test)]
pub(crate) fn schema_version(conn: &Connection) -> Result<u32, StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (\
         version INTEGER PRIMARY KEY,\
         name TEXT NOT NULL,\
         applied_at TEXT NOT NULL\
         );",
    )?;
    let mut stmt = conn.prepare("SELECT COALESCE(MAX(version), 0) FROM schema_migrations")?;
    if stmt.step()? == crate::sqlite_ffi::Step::Row {
        Ok(stmt.column_i64(0) as u32)
    } else {
        Ok(0)
    }
}

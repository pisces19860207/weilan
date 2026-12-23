// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜世界书兼容映射、校验、索引查询与预算切片（M1 最小闭环，全自研零第三方依赖）。
//!
//! 口径（设计稿 §11.63.5 / §15.4）：
//! - `LoreEntry` 按 `spec/schema/lore-entry.v1.json` 校验；
//! - 按 `card_id` 分区存放在 `world-store`（content.db），本 crate 只做解析/查询/预算切片；
//! - 递归为有界图扩展，默认最多 2 跳（每跳写入 `LoreTrace`，visited 去重防环）；
//! - 包含组按「优先级 → 场景相关分 → world_rng 种子 → entry_id」确定性裁决，每组每回合最多 1 条；
//! - 概率用 `world_rng(seed + turn_id + lore_id/entry_id)` 确定性掷骰；
//! - Sticky / Cooldown / Delay 映射到计数窗口（只由已提交消息推进，见 `LoreState`）；
//! - `position` / `depth` 忽略并保留在映射记录/导入报告中；不执行任何脚本或变量宏。
//! - `group` 仅作界面展示分组保存，不参与检索、递归、概率与包含组；运行期互斥组只认 `inclusion_group`。
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use world_core::{Json, WorldRng, WorldState};

/// 世界书默认递归上限（设计稿 §11.63.5）。
pub const DEFAULT_MAX_HOPS: u8 = 2;
/// 扫描最近已提交消息窗口默认值。
pub const DEFAULT_SCAN_MESSAGES: usize = 6;
/// 扫描窗口上限。
pub const MAX_SCAN_MESSAGES: usize = 20;
/// 默认内容预算（字符数）。
pub const DEFAULT_BUDGET_CHARS: usize = 4000;

/// 一条兼容字段映射记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatNote {
    pub entry_id: String,
    pub field: String,
    pub mapped_to: Option<String>,
    pub ignored: bool,
    pub reason: String,
}

/// 按设计稿 11.63.5 检查世界书条目的高级字段，返回映射/忽略报告。
pub fn compat_mapping_report(lorebook: &Json) -> Vec<CompatNote> {
    let mut notes = Vec::new();
    let Some(entries) = lorebook.get("entries").and_then(Json::as_array) else {
        return notes;
    };

    for (index, entry) in entries.iter().enumerate() {
        let entry_id = entry
            .get("id")
            .and_then(Json::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("entry#{index}"));

        if entry.get("recursion").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "recursion".to_string(),
                mapped_to: Some(
                    "world-lore 有界图扩展（M0 上限 2 跳，记入 LoreTrace）".to_string(),
                ),
                ignored: false,
                reason: "按设计稿 11.63.5 映射为有界递归，不执行无界循环".to_string(),
            });
        }
        if entry.get("timed").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "timed".to_string(),
                mapped_to: Some("world-core StateCounters（仅 commit_turn 推进）".to_string()),
                ignored: false,
                reason: "Sticky/Cooldown/Delay 存会话计数，草稿与 Swipe 不推进".to_string(),
            });
        }
        if entry.get("inclusion_group").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "inclusion_group".to_string(),
                mapped_to: Some("world-lore 确定性包含组（每组每回合最多 1 条）".to_string()),
                ignored: false,
                reason: "按优先级与 world_rng 种子确定性裁决".to_string(),
            });
        }
        if entry.get("probability").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "probability".to_string(),
                mapped_to: Some("world_rng(seed + turn_id + lore_id) 确定性掷骰".to_string()),
                ignored: false,
                reason: "不在 UI 层随机，保证同 seed 可复现".to_string(),
            });
        }
        if entry.get("position").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "position".to_string(),
                mapped_to: None,
                ignored: true,
                reason:
                    "v1 世界书统一进 world_lore 槽；条目 position 忽略，仅 author_note 支持深度 0-4"
                        .to_string(),
            });
        }
        if entry.get("depth").is_some() {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "depth".to_string(),
                mapped_to: None,
                ignored: true,
                reason: "v1 条目 depth 忽略并记入导入报告；仅 author_note 支持深度 0-4".to_string(),
            });
        }
        if entry.get("regex_keys").and_then(Json::as_bool) == Some(true) {
            notes.push(CompatNote {
                entry_id: entry_id.clone(),
                field: "regex_keys".to_string(),
                mapped_to: None,
                ignored: true,
                reason: "v1 不支持正则关键词；该条目不参与匹配，也不会被静默当作普通关键词"
                    .to_string(),
            });
        }
    }
    notes
}

/// 世界书挂载范围（设计稿 §15.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoreScope {
    Global,
    World,
    Character,
    Persona,
    Session,
}

impl LoreScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::World => "world",
            Self::Character => "character",
            Self::Persona => "persona",
            Self::Session => "session",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "global" => Some(Self::Global),
            "world" => Some(Self::World),
            "character" => Some(Self::Character),
            "persona" => Some(Self::Persona),
            "session" => Some(Self::Session),
            _ => None,
        }
    }
}

/// 有界递归配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recursion {
    pub enabled: bool,
    pub max_hops: u8,
}

/// Sticky / Cooldown / Delay 计数窗口（按已提交消息计数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timed {
    pub sticky: i64,
    pub cooldown: i64,
    pub delay: i64,
}

/// 次级关键词（`keysecondary`）的判定逻辑（P1 最简集合）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecondaryLogic {
    /// 全部次级词都命中。
    AndAll,
    /// 任一一次级词命中（默认）。
    #[default]
    AndAny,
    /// 所有次级词都不得命中（排除词）。
    NotAny,
}

impl SecondaryLogic {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AndAll => "AND_ALL",
            Self::AndAny => "AND_ANY",
            Self::NotAny => "NOT_ANY",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_uppercase().as_str() {
            "AND_ALL" => Some(Self::AndAll),
            "AND_ANY" => Some(Self::AndAny),
            "NOT_ANY" => Some(Self::NotAny),
            _ => None,
        }
    }
}

/// 归一化后的世界书条目。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreEntry {
    pub id: String,
    pub keys: Vec<String>,
    pub aliases: Vec<String>,
    pub keysecondary: Vec<String>,
    pub logic: SecondaryLogic,
    pub conditions: Json,
    pub priority: i64,
    pub content: String,
    pub namespace: Option<String>,
    /// 界面展示分组（仅展示/编辑/导入映射；不参与运行期逻辑）。
    pub group: Option<String>,
    pub recursion: Option<Recursion>,
    pub timed: Option<Timed>,
    pub inclusion_group: Option<String>,
    pub probability: Option<f64>,
    pub position: Option<String>,
    pub depth: Option<i64>,
    pub regex_keys: bool,
    pub extra: BTreeMap<String, Json>,
}

impl LoreEntry {
    /// 条目标识：`card_id::lore_id::entry_id`（不在条目内部拼 card_id）。
    pub fn qualified_key(&self) -> String {
        self.id.clone()
    }

    pub fn is_constant(&self) -> bool {
        match self.conditions.get("constant") {
            Some(Json::Bool(true)) => true,
            Some(Json::Number(n)) => n.as_i64() == Some(1),
            _ => false,
        }
    }

    pub fn disabled(&self) -> bool {
        matches!(self.conditions.get("enabled"), Some(Json::Bool(false)))
    }
}

/// 归一化后的世界书（一本）。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreBook {
    pub lore_id: String,
    pub scope: LoreScope,
    pub entries: Vec<LoreEntry>,
    pub extra: BTreeMap<String, Json>,
    pub compat_notes: Vec<CompatNote>,
}

impl LoreBook {
    pub fn to_json(&self) -> Json {
        let mut root = self.extra.clone();
        root.insert("lore_id".to_string(), Json::from(self.lore_id.clone()));
        root.insert(
            "scope".to_string(),
            Json::from(self.scope.as_str().to_string()),
        );
        root.insert(
            "entries".to_string(),
            Json::Array(self.entries.iter().map(entry_to_json).collect()),
        );
        Json::Object(root)
    }
}

fn entry_to_json(entry: &LoreEntry) -> Json {
    let mut map = entry.extra.clone();
    map.insert("id".to_string(), Json::from(entry.id.clone()));
    map.insert(
        "keys".to_string(),
        Json::Array(entry.keys.iter().cloned().map(Json::from).collect()),
    );
    map.insert(
        "aliases".to_string(),
        Json::Array(entry.aliases.iter().cloned().map(Json::from).collect()),
    );
    if !entry.keysecondary.is_empty() {
        map.insert(
            "keysecondary".to_string(),
            Json::Array(entry.keysecondary.iter().cloned().map(Json::from).collect()),
        );
    }
    if entry.logic != SecondaryLogic::default() {
        map.insert("logic".to_string(), Json::from(entry.logic.as_str()));
    }
    map.insert("conditions".to_string(), entry.conditions.clone());
    map.insert("priority".to_string(), Json::from(entry.priority));
    map.insert("content".to_string(), Json::from(entry.content.clone()));
    if let Some(namespace) = &entry.namespace {
        map.insert("namespace".to_string(), Json::from(namespace.clone()));
    }
    if let Some(group) = &entry.group {
        map.insert("group".to_string(), Json::from(group.clone()));
    }
    if let Some(recursion) = &entry.recursion {
        map.insert(
            "recursion".to_string(),
            Json::object(vec![
                ("enabled", Json::from(recursion.enabled)),
                ("max_hops", Json::from(u64::from(recursion.max_hops))),
            ]),
        );
    }
    if let Some(timed) = &entry.timed {
        map.insert(
            "timed".to_string(),
            Json::object(vec![
                ("sticky", Json::from(timed.sticky)),
                ("cooldown", Json::from(timed.cooldown)),
                ("delay", Json::from(timed.delay)),
            ]),
        );
    }
    if let Some(group) = &entry.inclusion_group {
        map.insert("inclusion_group".to_string(), Json::from(group.clone()));
    }
    if let Some(probability) = entry.probability {
        if let Some(number) = Json::from_f64(probability) {
            map.insert("probability".to_string(), number);
        }
    }
    if let Some(position) = &entry.position {
        map.insert("position".to_string(), Json::from(position.clone()));
    }
    if let Some(depth) = entry.depth {
        map.insert("depth".to_string(), Json::from(depth));
    }
    if entry.regex_keys {
        map.insert("regex_keys".to_string(), Json::Bool(true));
    }
    Json::Object(map)
}

/// 按 `lore-entry.v1.json` 的字段约束做结构化校验并归一化（不依赖 Schema 文件即可运行）。
///
/// 另在 CLI/测试中用 `validate_with_schema` 叠加 Draft 2020-12 子集校验。
pub fn parse_lorebook(value: &Json) -> Result<LoreBook, Vec<String>> {
    let mut errors = Vec::new();
    let Some(root) = value.as_object() else {
        return Err(vec!["LoreEntry 根节点应为对象".to_string()]);
    };

    if let Some(version) = root.get("schema_version") {
        if version.as_i64() != Some(1) {
            errors.push("schema_version 必须为 1".to_string());
        }
    }
    let lore_id = match root.get("lore_id").and_then(Json::as_str) {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => {
            errors.push("lore_id 必须是非空字符串".to_string());
            String::new()
        }
    };
    let scope = match root
        .get("scope")
        .and_then(Json::as_str)
        .and_then(LoreScope::parse)
    {
        Some(scope) => scope,
        None => {
            errors.push("scope 必须是 global|world|character|persona|session 之一".to_string());
            LoreScope::World
        }
    };
    let entries_json = match root.get("entries").and_then(Json::as_array) {
        Some(entries) if !entries.is_empty() => entries,
        _ => {
            errors.push("entries 必须是非空数组".to_string());
            &Vec::new()
        }
    };
    let mut entries = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for (index, entry) in entries_json.iter().enumerate() {
        let prefix = format!("entries[{index}]");
        let Some(obj) = entry.as_object() else {
            errors.push(format!("{prefix} 必须是对象"));
            continue;
        };
        let id = match obj.get("id").and_then(Json::as_str) {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => {
                errors.push(format!("{prefix}.id 必须是非空字符串"));
                continue;
            }
        };
        if !seen_ids.insert(id.clone()) {
            errors.push(format!("{prefix}.id 重复：{id}"));
        }
        let keys = match parse_string_array(obj.get("keys")) {
            Ok(keys) => keys,
            Err(err) => {
                errors.push(format!("{prefix}.keys {err}"));
                Vec::new()
            }
        };
        let aliases = match obj.get("aliases") {
            None => Vec::new(),
            Some(value) => match parse_string_array(Some(value)) {
                Ok(list) => list,
                Err(err) => {
                    errors.push(format!("{prefix}.aliases {err}"));
                    Vec::new()
                }
            },
        };
        let keysecondary = match obj.get("keysecondary") {
            None => Vec::new(),
            Some(value) => match parse_string_array(Some(value)) {
                Ok(list) => list,
                Err(err) => {
                    errors.push(format!("{prefix}.keysecondary {err}"));
                    Vec::new()
                }
            },
        };
        let logic = match obj.get("logic") {
            None => SecondaryLogic::default(),
            Some(Json::String(text)) => match SecondaryLogic::parse(text) {
                Some(logic) => logic,
                None => {
                    errors.push(format!(
                        "{prefix}.logic 必须是 AND_ALL|AND_ANY|NOT_ANY 之一"
                    ));
                    SecondaryLogic::default()
                }
            },
            Some(_) => {
                errors.push(format!(
                    "{prefix}.logic 必须是 AND_ALL|AND_ANY|NOT_ANY 之一"
                ));
                SecondaryLogic::default()
            }
        };
        let conditions = match obj.get("conditions") {
            None => Json::object(Vec::new()),
            Some(value) if value.is_object() => value.clone(),
            Some(_) => {
                errors.push(format!("{prefix}.conditions 必须是对象"));
                Json::object(Vec::new())
            }
        };
        let priority = match obj.get("priority") {
            None => 0,
            Some(value) => match value.as_i64() {
                Some(p) if (-1000..=1000).contains(&p) => p,
                _ => {
                    errors.push(format!("{prefix}.priority 必须是 -1000..=1000 的整数"));
                    0
                }
            },
        };
        let content = match obj.get("content").and_then(Json::as_str) {
            Some(text) => text.to_string(),
            None => {
                errors.push(format!("{prefix}.content 必须是字符串"));
                String::new()
            }
        };
        let namespace = match obj.get("namespace") {
            None => None,
            Some(Json::String(s)) => Some(s.clone()),
            Some(_) => {
                errors.push(format!("{prefix}.namespace 必须是字符串"));
                None
            }
        };
        let group = match obj.get("group") {
            None | Some(Json::Null) => None,
            Some(Json::String(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            Some(_) => {
                errors.push(format!("{prefix}.group 必须是字符串或 null"));
                None
            }
        };
        let recursion = match obj.get("recursion") {
            None => None,
            Some(value) => parse_recursion(value, &prefix, &mut errors),
        };
        let timed = match obj.get("timed") {
            None => None,
            Some(value) => parse_timed(value, &prefix, &mut errors),
        };
        let inclusion_group = match obj.get("inclusion_group") {
            None => None,
            Some(Json::String(s)) => Some(s.clone()),
            Some(_) => {
                errors.push(format!("{prefix}.inclusion_group 必须是字符串"));
                None
            }
        };
        let probability = match obj.get("probability") {
            None => None,
            Some(value) => match value.as_f64() {
                Some(p) if (0.0..=1.0).contains(&p) => Some(p),
                _ => {
                    errors.push(format!("{prefix}.probability 必须是 0..=1 的数字"));
                    None
                }
            },
        };
        let position = match obj.get("position") {
            None => None,
            Some(Json::String(s)) => Some(s.clone()),
            Some(_) => {
                errors.push(format!("{prefix}.position 必须是字符串"));
                None
            }
        };
        let depth = match obj.get("depth") {
            None => None,
            Some(value) => match value.as_i64() {
                Some(d) if d >= 0 => Some(d),
                _ => {
                    errors.push(format!("{prefix}.depth 必须是非负整数"));
                    None
                }
            },
        };
        let regex_keys = match obj.get("regex_keys") {
            None => false,
            Some(Json::Bool(b)) => *b,
            Some(_) => {
                errors.push(format!("{prefix}.regex_keys 必须是布尔值"));
                false
            }
        };
        let known = [
            "id",
            "keys",
            "aliases",
            "keysecondary",
            "logic",
            "conditions",
            "priority",
            "content",
            "namespace",
            "group",
            "recursion",
            "timed",
            "inclusion_group",
            "probability",
            "position",
            "depth",
            "regex_keys",
        ];
        let mut extra = BTreeMap::new();
        for (key, value) in obj {
            if !known.contains(&key.as_str()) {
                extra.insert(key.clone(), value.clone());
            }
        }
        entries.push(LoreEntry {
            id,
            keys,
            aliases,
            keysecondary,
            logic,
            conditions,
            priority,
            content,
            namespace,
            group,
            recursion,
            timed,
            inclusion_group,
            probability,
            position,
            depth,
            regex_keys,
            extra,
        });
    }

    let known_root = ["schema_version", "lore_id", "scope", "entries"];
    let mut extra_root = BTreeMap::new();
    for (key, value) in root {
        if !known_root.contains(&key.as_str()) {
            extra_root.insert(key.clone(), value.clone());
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(LoreBook {
        lore_id,
        scope,
        entries,
        extra: extra_root,
        compat_notes: compat_mapping_report(value),
    })
}

fn parse_string_array(value: Option<&Json>) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err("必须是字符串数组".to_string());
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err("必须是字符串数组".to_string());
        };
        out.push(text.to_string());
    }
    Ok(out)
}

fn parse_recursion(value: &Json, prefix: &str, errors: &mut Vec<String>) -> Option<Recursion> {
    let Some(obj) = value.as_object() else {
        errors.push(format!("{prefix}.recursion 必须是对象"));
        return None;
    };
    let enabled = match obj.get("enabled") {
        None => true,
        Some(Json::Bool(b)) => *b,
        Some(_) => {
            errors.push(format!("{prefix}.recursion.enabled 必须是布尔值"));
            true
        }
    };
    let max_hops = match obj.get("max_hops") {
        None => DEFAULT_MAX_HOPS,
        Some(value) => match value.as_i64() {
            Some(h) if (0..=2).contains(&h) => h as u8,
            _ => {
                errors.push(format!("{prefix}.recursion.max_hops 必须是 0..=2 的整数"));
                DEFAULT_MAX_HOPS
            }
        },
    };
    Some(Recursion { enabled, max_hops })
}

fn parse_timed(value: &Json, prefix: &str, errors: &mut Vec<String>) -> Option<Timed> {
    let Some(obj) = value.as_object() else {
        errors.push(format!("{prefix}.timed 必须是对象"));
        return None;
    };
    let mut read = |name: &str| -> i64 {
        match obj.get(name) {
            None => 0,
            Some(value) => match value.as_i64() {
                Some(n) if n >= 0 => n,
                _ => {
                    errors.push(format!("{prefix}.timed.{name} 必须是非负整数"));
                    0
                }
            },
        }
    };
    let sticky = read("sticky");
    let cooldown = read("cooldown");
    let delay = read("delay");
    Some(Timed {
        sticky,
        cooldown,
        delay,
    })
}

/// 用 `spec/schema/lore-entry.v1.json` 叠加 Draft 2020-12 子集校验。
pub fn validate_with_schema(value: &Json, schema: &Json) -> Result<(), Vec<String>> {
    world_core::validate_instance(schema, value)
}

/// 带 card_id 分区的世界书来源（查询输入）。
#[derive(Debug, Clone)]
pub struct LoreSource {
    pub card_id: String,
    pub book: LoreBook,
}

/// 查询参数。
#[derive(Debug, Clone)]
pub struct LoreQuery {
    /// 为空表示不过滤范围。
    pub scopes: Vec<LoreScope>,
    /// 为空表示不过滤 card_id 分区。
    pub card_id: Option<String>,
    /// 扫描文本：当前输入 + 最近 `scan_messages` 条已提交消息。
    pub text: String,
    pub seed: String,
    pub turn_id: String,
    /// 递归最大跳数（0..=2，默认 2）。
    pub max_hops: u8,
    /// 内容预算（字符数）。
    pub budget_chars: usize,
    /// 已提交消息扫描窗口（默认 6，上限 20）。
    pub scan_messages: usize,
    /// 世界模型状态词法召回词（地点/在场人物/事件标签/实体词）；只读，不进 content_hash。
    pub state_terms: Vec<String>,
    pub case_sensitive: bool,
    /// 已提交消息计数（用于 Sticky/Cooldown/Delay 门控；草稿/Swipe 不推进）。
    pub message_index: i64,
}

impl Default for LoreQuery {
    fn default() -> Self {
        Self {
            scopes: Vec::new(),
            card_id: None,
            text: String::new(),
            seed: String::new(),
            turn_id: String::new(),
            max_hops: DEFAULT_MAX_HOPS,
            budget_chars: DEFAULT_BUDGET_CHARS,
            scan_messages: DEFAULT_SCAN_MESSAGES,
            state_terms: Vec::new(),
            case_sensitive: false,
            message_index: 0,
        }
    }
}

/// 概率掷骰记录。
#[derive(Debug, Clone, PartialEq)]
pub struct ProbabilityRoll {
    pub roll: f64,
    pub threshold: f64,
    pub passed: bool,
}

/// 查询轨迹（每跳/每次裁决都可追溯）。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreTrace {
    pub hop: u8,
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
    pub stage: String,
    pub matched_keys: Vec<String>,
    pub probability: Option<ProbabilityRoll>,
    pub reason: String,
}

/// 命中条目。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreHit {
    pub card_id: String,
    pub lore_id: String,
    pub scope: LoreScope,
    pub entry_id: String,
    pub namespace: Option<String>,
    pub priority: i64,
    pub content: String,
    pub hop: u8,
    pub matched_keys: Vec<String>,
    pub inclusion_group: Option<String>,
    pub probability_roll: Option<f64>,
    pub timed_active: bool,
}

/// 被预算/裁决丢弃的条目记录。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreDrop {
    pub card_id: String,
    pub lore_id: String,
    pub entry_id: String,
    pub reason: String,
}

/// 预算切片结果。
#[derive(Debug, Clone, PartialEq)]
pub struct LoreSlice {
    pub hits: Vec<LoreHit>,
    pub trace: Vec<LoreTrace>,
    pub dropped: Vec<LoreDrop>,
    pub used_chars: usize,
    pub budget_chars: usize,
    pub max_hops: u8,
    pub scan_messages: usize,
}

/// Sticky / Cooldown 计数窗口（按已提交消息计数；草稿/Swipe 不推进）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoreState {
    /// key = `card_id::lore_id::entry_id`
    pub windows: BTreeMap<String, TimedWindow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimedWindow {
    /// Sticky：在 `message_index <= active_until` 期间继续生效。
    pub active_until: i64,
    /// Cooldown：`message_index < ready_at` 期间不再激活。
    pub ready_at: i64,
}

impl LoreState {
    /// 显式推进某个条目的窗口（仅在提交回合后调用；草稿、Swipe、取消不得调用）。
    pub fn record_activation(
        &mut self,
        card_id: &str,
        lore_id: &str,
        entry_id: &str,
        timed: &Timed,
        committed_message_index: i64,
    ) {
        let key = format!("{card_id}::{lore_id}::{entry_id}");
        let window = self.windows.entry(key).or_default();
        if timed.sticky > 0 {
            window.active_until = window
                .active_until
                .max(committed_message_index + timed.sticky);
        }
        if timed.cooldown > 0 {
            window.ready_at = window
                .ready_at
                .max(committed_message_index + timed.cooldown);
        }
    }

    fn window(&self, card_id: &str, lore_id: &str, entry_id: &str) -> Option<&TimedWindow> {
        self.windows
            .get(&format!("{card_id}::{lore_id}::{entry_id}"))
    }
}

fn push_recall_term(terms: &mut Vec<String>, seen: &mut BTreeSet<String>, raw: &str) {
    if terms.len() >= 64 {
        return;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let clipped: String = trimmed.chars().take(64).collect();
    if seen.insert(clipped.clone()) {
        terms.push(clipped);
    }
}

fn collect_recall_term(
    value: &Json,
    depth: usize,
    terms: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) {
    if terms.len() >= 64 || depth > 2 {
        return;
    }
    match value {
        Json::String(text) => push_recall_term(terms, seen, text),
        Json::Array(items) => {
            for item in items {
                collect_recall_term(item, depth + 1, terms, seen);
            }
        }
        Json::Object(map) => {
            for (key, item) in map {
                // 只收值；键名（如 location/material）不是世界名词，避免误触发。
                let _ = key;
                collect_recall_term(item, depth + 1, terms, seen);
            }
        }
        _ => {}
    }
}

/// V02-FIX-08：把世界模型状态里**玩家可见/已结算**的地点、实体、事件词整理成只读召回词。
///
/// 只读取传入的 `WorldState`，不修改、不落库、不参与 `content_hash`。
pub fn state_recall_terms(state: &WorldState) -> Vec<String> {
    let mut terms = Vec::new();
    let mut seen = BTreeSet::new();

    for key in ["location", "scene_anchor", "scene"] {
        if let Some(value) = state.variables.get(key) {
            collect_recall_term(value, 0, &mut terms, &mut seen);
        }
    }
    if let Some(world) = state.variables.get("world").and_then(Json::as_object) {
        for key in ["location", "scene", "scene_anchor", "region", "place"] {
            if let Some(value) = world.get(key) {
                collect_recall_term(value, 0, &mut terms, &mut seen);
            }
        }
    }

    for (entity_id, entity) in state.entities.iter().take(64) {
        push_recall_term(&mut terms, &mut seen, entity_id);
        for key in ["name", "title"] {
            if let Some(value) = entity.get(key) {
                collect_recall_term(value, 0, &mut terms, &mut seen);
            }
        }
        if let Some(aliases) = entity.get("aliases") {
            collect_recall_term(aliases, 0, &mut terms, &mut seen);
        }
    }

    for event in state.events.iter().rev().take(16) {
        for key in ["title", "summary", "kind", "dedupe_key", "tags"] {
            if let Some(value) = event.get(key) {
                collect_recall_term(value, 0, &mut terms, &mut seen);
            }
        }
    }

    terms.truncate(64);
    terms
}

#[derive(Debug, Clone)]
struct Candidate {
    card_id: String,
    lore_id: String,
    scope: LoreScope,
    entry: LoreEntry,
    hop: u8,
    matched_keys: Vec<String>,
    relevance: u32,
    constant: bool,
    sticky_auto: bool,
    probability_roll: Option<f64>,
}

/// 世界书查询：scope/card_id 过滤 → 关键词/Constant 激活 → 有界递归（≤ max_hops 跳）→
/// 包含组裁决 → 概率掷骰 → 时效门控 → 优先级确定性排序 → 预算切片。
pub fn query_lore(
    sources: &[LoreSource],
    query: &LoreQuery,
    state: Option<&LoreState>,
) -> LoreSlice {
    let max_hops = query.max_hops.min(DEFAULT_MAX_HOPS);
    let scan_messages = query.scan_messages.min(MAX_SCAN_MESSAGES);
    let haystack = if query.case_sensitive {
        query.text.clone()
    } else {
        query.text.to_lowercase()
    };
    let state_raw = query.state_terms.join("\n");
    let state_haystack = if query.case_sensitive {
        state_raw.clone()
    } else {
        state_raw.to_lowercase()
    };
    let combined_text = format!("{}\n{}", query.text, state_raw);
    let combined_haystack = format!("{haystack}\n{state_haystack}");

    let mut trace = Vec::new();
    let mut dropped = Vec::new();

    // 候选条目按确定性顺序（优先级 desc、entry_id asc）建立索引。
    let mut order: Vec<(String, String, usize)> = Vec::new();
    for (source_index, source) in sources.iter().enumerate() {
        if let Some(card) = &query.card_id {
            if &source.card_id != card {
                continue;
            }
        }
        if !query.scopes.is_empty() && !query.scopes.contains(&source.book.scope) {
            continue;
        }
        for (entry_index, entry) in source.book.entries.iter().enumerate() {
            order.push((source.card_id.clone(), entry.id.clone(), source_index));
            let _ = entry_index;
        }
    }
    order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    // M7 性能修复（仅内部索引，不改语义）：按 source 建 id→条目 与 id→(原键, 小写键) 索引，
    // 避免每次查找都线性扫描整本书；结果与逐条 `entries.iter().find(...)` 完全一致（重复 id 取首个）。
    let mut index: Vec<HashMap<&str, &LoreEntry>> = Vec::with_capacity(sources.len());
    let mut lowered_keys: Vec<HashMap<&str, Vec<(String, String)>>> =
        Vec::with_capacity(sources.len());
    for source in sources {
        let mut by_id: HashMap<&str, &LoreEntry> = HashMap::new();
        let mut keys_by_id: HashMap<&str, Vec<(String, String)>> = HashMap::new();
        for entry in &source.book.entries {
            by_id.entry(entry.id.as_str()).or_insert(entry);
            if keys_by_id.contains_key(entry.id.as_str()) {
                // 重复 id：与 `find(...)` 一致，只认书内首个同名条目。
                continue;
            }
            let pairs = keys_by_id.entry(entry.id.as_str()).or_default();
            for key in entry.keys.iter().chain(entry.aliases.iter()) {
                if key.is_empty() {
                    continue;
                }
                let lowered = key.to_lowercase();
                if !lowered.is_empty() && !pairs.iter().any(|(orig, _)| orig == key) {
                    pairs.push((key.clone(), lowered));
                }
            }
        }
        index.push(by_id);
        lowered_keys.push(keys_by_id);
    }

    let find_entry = |source_index: usize, entry_id: &str| -> Option<&LoreEntry> {
        index
            .get(source_index)
            .and_then(|map| map.get(entry_id))
            .copied()
    };

    // 次级词逻辑：主关键词命中后再按 AND_ALL / AND_ANY / NOT_ANY 裁决。
    let matches_secondary = |entry: &LoreEntry, text: &str, raw: &str| -> bool {
        let mut total = 0usize;
        let mut hit = 0usize;
        for key in &entry.keysecondary {
            if key.is_empty() {
                continue;
            }
            total += 1;
            let found = if query.case_sensitive {
                text.contains(key.as_str())
            } else {
                raw.contains(key.to_lowercase().as_str())
            };
            if found {
                hit += 1;
            }
        }
        if total == 0 {
            return true;
        }
        match entry.logic {
            SecondaryLogic::AndAll => hit == total,
            SecondaryLogic::AndAny => hit > 0,
            SecondaryLogic::NotAny => hit == 0,
        }
    };

    // 等价于逐键 `key.is_empty()` / `text.contains(key)` / `raw.contains(&key.to_lowercase())`。
    let match_keys = |source_index: usize, entry_id: &str, text: &str, raw: &str| -> Vec<String> {
        let Some(pairs) = lowered_keys
            .get(source_index)
            .and_then(|map| map.get(entry_id))
        else {
            return Vec::new();
        };
        let mut matched = Vec::new();
        for (original, lowered) in pairs {
            let found = if query.case_sensitive {
                text.contains(original.as_str())
            } else {
                raw.contains(lowered.as_str())
            };
            if found && !matched.contains(original) {
                matched.push(original.clone());
            }
        }
        matched
    };

    let mut activated: BTreeMap<(String, String, String), Candidate> = BTreeMap::new();
    // 与 `activated` 同步的轻量集合：避免递归内层每对 (父候选, 条目) 都分配三元组 String。
    let mut activated_ids: HashSet<(usize, &str)> = HashSet::new();
    // M7-PERF-04（无损优化）：相同正文的父条目在递归中命中的候选集合完全一致；
    // 首个父条目已将全部命中激活，后续同正文父条目不可能再新增激活，跳过不改变结果与轨迹。
    let mut recursed_parent_contents: HashSet<String> = HashSet::new();

    // 第 0 跳：关键词命中 / Constant / Sticky 继续生效。
    for (card_id, entry_id, source_index) in &order {
        let source = &sources[*source_index];
        let Some(entry) = find_entry(*source_index, entry_id) else {
            continue;
        };
        if entry.disabled() {
            dropped.push(LoreDrop {
                card_id: card_id.clone(),
                lore_id: source.book.lore_id.clone(),
                entry_id: entry_id.clone(),
                reason: "entry_disabled".to_string(),
            });
            continue;
        }
        if entry.regex_keys {
            dropped.push(LoreDrop {
                card_id: card_id.clone(),
                lore_id: source.book.lore_id.clone(),
                entry_id: entry_id.clone(),
                reason: "regex_keys_unsupported".to_string(),
            });
            continue;
        }
        let primary_keys = match_keys(*source_index, entry_id, &query.text, &haystack);
        let state_keys = if state_haystack.is_empty() {
            Vec::new()
        } else {
            match_keys(*source_index, entry_id, &state_raw, &state_haystack)
        };
        let state_only = state_keys
            .iter()
            .filter(|key| !primary_keys.contains(key))
            .count() as u32;
        let mut matched_keys = primary_keys.clone();
        for key in &state_keys {
            if !matched_keys.contains(key) {
                matched_keys.push(key.clone());
            }
        }
        let constant = entry.is_constant();
        let window = state.and_then(|s| s.window(card_id, &source.book.lore_id, entry_id));
        let sticky_auto = window.is_some_and(|w| w.active_until >= query.message_index)
            && entry.timed.as_ref().is_some_and(|t| t.sticky > 0);
        let secondary_ok = matches_secondary(entry, &combined_text, &combined_haystack);
        let relevance = primary_keys.len() as u32 * 2 + state_only;
        if constant || sticky_auto || (!matched_keys.is_empty() && secondary_ok) {
            let reasoned = if constant {
                "constant"
            } else if sticky_auto && matched_keys.is_empty() {
                "timed_sticky"
            } else if primary_keys.is_empty() && !state_keys.is_empty() {
                "state"
            } else {
                "keyword"
            };
            trace.push(LoreTrace {
                hop: 0,
                card_id: card_id.clone(),
                lore_id: source.book.lore_id.clone(),
                entry_id: entry_id.clone(),
                stage: "activation".to_string(),
                matched_keys: matched_keys.clone(),
                probability: None,
                reason: reasoned.to_string(),
            });
            activated_ids.insert((*source_index, entry_id.as_str()));
            activated.insert(
                (
                    card_id.clone(),
                    source.book.lore_id.clone(),
                    entry_id.clone(),
                ),
                Candidate {
                    card_id: card_id.clone(),
                    lore_id: source.book.lore_id.clone(),
                    scope: source.book.scope,
                    entry: entry.clone(),
                    hop: 0,
                    matched_keys,
                    relevance,
                    constant,
                    sticky_auto,
                    probability_roll: None,
                },
            );
        }
    }

    // 有界递归：由已激活条目内容提到其他条目键触发下一跳，最多 max_hops 跳。
    for hop in 1..=max_hops {
        let frontier: Vec<Candidate> = activated
            .values()
            .filter(|candidate| candidate.hop == hop - 1)
            .cloned()
            .collect();
        if frontier.is_empty() {
            break;
        }
        let mut frontier = frontier;
        frontier.sort_by(|a, b| {
            b.entry
                .priority
                .cmp(&a.entry.priority)
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        for parent in frontier {
            let allowed = match &parent.entry.recursion {
                Some(recursion) => recursion.enabled && recursion.max_hops >= hop,
                None => true,
            };
            if !allowed {
                continue;
            }
            if !recursed_parent_contents.insert(parent.entry.content.clone()) {
                continue;
            }
            // M7 性能修复：父条目内容的小写化提到内层循环之外（原先对每个候选条目重算一次）。
            let parent_lower = parent.entry.content.to_lowercase();
            for (card_id, entry_id, source_index) in &order {
                if activated_ids.contains(&(*source_index, entry_id.as_str())) {
                    continue;
                }
                let Some(entry) = find_entry(*source_index, entry_id) else {
                    continue;
                };
                if entry.disabled() || entry.is_constant() || entry.regex_keys {
                    continue;
                }
                let matched = match_keys(
                    *source_index,
                    entry_id,
                    &parent.entry.content,
                    &parent_lower,
                );
                if matched.is_empty()
                    || !matches_secondary(entry, &parent.entry.content, &parent_lower)
                {
                    continue;
                }
                trace.push(LoreTrace {
                    hop,
                    card_id: card_id.clone(),
                    lore_id: sources[*source_index].book.lore_id.clone(),
                    entry_id: entry_id.clone(),
                    stage: "recursion".to_string(),
                    matched_keys: matched.clone(),
                    probability: None,
                    reason: format!("recursion_from:{}", parent.entry.id),
                });
                activated_ids.insert((*source_index, entry_id.as_str()));
                let key = (
                    card_id.clone(),
                    sources[*source_index].book.lore_id.clone(),
                    entry_id.clone(),
                );
                activated.insert(
                    key,
                    Candidate {
                        card_id: card_id.clone(),
                        lore_id: sources[*source_index].book.lore_id.clone(),
                        scope: sources[*source_index].book.scope,
                        entry: entry.clone(),
                        hop,
                        matched_keys: matched.clone(),
                        relevance: matched.len() as u32,
                        constant: false,
                        sticky_auto: false,
                        probability_roll: None,
                    },
                );
            }
        }
    }

    // 概率掷骰：world_rng(seed + turn_id + lore_id + entry_id)。
    let mut candidates: Vec<Candidate> = Vec::new();
    for (_, mut candidate) in activated {
        if let Some(threshold) = candidate.entry.probability {
            let rng_key = format!("{}:{}", candidate.lore_id, candidate.entry.id);
            let mut rng = WorldRng::from_context(&query.seed, &query.turn_id, &rng_key);
            let roll = rng.next_unit_f64();
            let passed = roll < threshold;
            trace.push(LoreTrace {
                hop: candidate.hop,
                card_id: candidate.card_id.clone(),
                lore_id: candidate.lore_id.clone(),
                entry_id: candidate.entry.id.clone(),
                stage: "probability".to_string(),
                matched_keys: Vec::new(),
                probability: Some(ProbabilityRoll {
                    roll,
                    threshold,
                    passed,
                }),
                reason: if passed {
                    "probability_passed".to_string()
                } else {
                    "probability_failed".to_string()
                },
            });
            if !passed {
                dropped.push(LoreDrop {
                    card_id: candidate.card_id.clone(),
                    lore_id: candidate.lore_id.clone(),
                    entry_id: candidate.entry.id.clone(),
                    reason: "probability_failed".to_string(),
                });
                continue;
            }
            candidate.probability_roll = Some(roll);
        }
        candidates.push(candidate);
    }

    // 时效门控：Delay / Cooldown / Sticky 按已提交消息计数。
    let mut timed_candidates = Vec::new();
    for candidate in candidates {
        if let Some(timed) = &candidate.entry.timed {
            if query.message_index < timed.delay {
                trace.push(LoreTrace {
                    hop: candidate.hop,
                    card_id: candidate.card_id.clone(),
                    lore_id: candidate.lore_id.clone(),
                    entry_id: candidate.entry.id.clone(),
                    stage: "timed".to_string(),
                    matched_keys: Vec::new(),
                    probability: None,
                    reason: "timed_delay".to_string(),
                });
                dropped.push(LoreDrop {
                    card_id: candidate.card_id.clone(),
                    lore_id: candidate.lore_id.clone(),
                    entry_id: candidate.entry.id.clone(),
                    reason: "timed_delay".to_string(),
                });
                continue;
            }
            if let Some(window) = state
                .and_then(|s| s.window(&candidate.card_id, &candidate.lore_id, &candidate.entry.id))
            {
                if window.ready_at > query.message_index && !candidate.sticky_auto {
                    trace.push(LoreTrace {
                        hop: candidate.hop,
                        card_id: candidate.card_id.clone(),
                        lore_id: candidate.lore_id.clone(),
                        entry_id: candidate.entry.id.clone(),
                        stage: "timed".to_string(),
                        matched_keys: Vec::new(),
                        probability: None,
                        reason: "timed_cooldown".to_string(),
                    });
                    dropped.push(LoreDrop {
                        card_id: candidate.card_id.clone(),
                        lore_id: candidate.lore_id.clone(),
                        entry_id: candidate.entry.id.clone(),
                        reason: "timed_cooldown".to_string(),
                    });
                    continue;
                }
            }
        }
        timed_candidates.push(candidate);
    }

    // 包含组确定性裁决：每组每回合最多 1 条。
    let mut groups: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
    let mut ungrouped: Vec<Candidate> = Vec::new();
    for candidate in timed_candidates {
        match &candidate.entry.inclusion_group {
            Some(group) if !group.is_empty() => groups
                .entry(format!("{}::{}", candidate.card_id, group))
                .or_default()
                .push(candidate),
            _ => ungrouped.push(candidate),
        }
    }
    let mut selected: Vec<Candidate> = ungrouped;
    for (group_key, mut members) in groups {
        members.sort_by(|a, b| {
            b.entry
                .priority
                .cmp(&a.entry.priority)
                .then_with(|| b.relevance.cmp(&a.relevance))
                .then_with(|| {
                    let rng_a = WorldRng::from_context(
                        &query.seed,
                        &query.turn_id,
                        &format!("inclusion:{group_key}:{}:{}", a.lore_id, a.entry.id),
                    )
                    .next_u64();
                    let rng_b = WorldRng::from_context(
                        &query.seed,
                        &query.turn_id,
                        &format!("inclusion:{group_key}:{}:{}", b.lore_id, b.entry.id),
                    )
                    .next_u64();
                    rng_b.cmp(&rng_a)
                })
                .then_with(|| a.lore_id.cmp(&b.lore_id))
                .then_with(|| a.entry.id.cmp(&b.entry.id))
        });
        let winner = members.remove(0);
        trace.push(LoreTrace {
            hop: winner.hop,
            card_id: winner.card_id.clone(),
            lore_id: winner.lore_id.clone(),
            entry_id: winner.entry.id.clone(),
            stage: "inclusion_group".to_string(),
            matched_keys: Vec::new(),
            probability: None,
            reason: format!("group_winner:{group_key}"),
        });
        for loser in members {
            trace.push(LoreTrace {
                hop: loser.hop,
                card_id: loser.card_id.clone(),
                lore_id: loser.lore_id.clone(),
                entry_id: loser.entry.id.clone(),
                stage: "inclusion_group".to_string(),
                matched_keys: Vec::new(),
                probability: None,
                reason: format!("group_lost:{group_key}"),
            });
            dropped.push(LoreDrop {
                card_id: loser.card_id,
                lore_id: loser.lore_id,
                entry_id: loser.entry.id,
                reason: "inclusion_group_lost".to_string(),
            });
        }
        selected.push(winner);
    }

    // 确定性排序：Constant 优先 → 优先级 desc → 相关分 desc → 跳数 asc → card/lore/entry_id asc。
    selected.sort_by(|a, b| {
        b.constant
            .cmp(&a.constant)
            .then_with(|| b.entry.priority.cmp(&a.entry.priority))
            .then_with(|| b.relevance.cmp(&a.relevance))
            .then_with(|| a.hop.cmp(&b.hop))
            .then_with(|| a.card_id.cmp(&b.card_id))
            .then_with(|| a.lore_id.cmp(&b.lore_id))
            .then_with(|| a.entry.id.cmp(&b.entry.id))
    });

    // 预算切片：按字符数贪心装入；超出预算的记入 dropped。
    let mut hits = Vec::new();
    let mut used_chars = 0usize;
    for candidate in selected {
        let chars = candidate.entry.content.chars().count();
        if used_chars + chars > query.budget_chars {
            trace.push(LoreTrace {
                hop: candidate.hop,
                card_id: candidate.card_id.clone(),
                lore_id: candidate.lore_id.clone(),
                entry_id: candidate.entry.id.clone(),
                stage: "budget".to_string(),
                matched_keys: candidate.matched_keys.clone(),
                probability: None,
                reason: "budget_exceeded".to_string(),
            });
            dropped.push(LoreDrop {
                card_id: candidate.card_id.clone(),
                lore_id: candidate.lore_id.clone(),
                entry_id: candidate.entry.id.clone(),
                reason: "budget_exceeded".to_string(),
            });
            continue;
        }
        used_chars += chars;
        hits.push(LoreHit {
            card_id: candidate.card_id,
            lore_id: candidate.lore_id,
            scope: candidate.scope,
            entry_id: candidate.entry.id,
            namespace: candidate.entry.namespace,
            priority: candidate.entry.priority,
            content: candidate.entry.content,
            hop: candidate.hop,
            matched_keys: candidate.matched_keys,
            inclusion_group: candidate.entry.inclusion_group,
            probability_roll: candidate.probability_roll,
            timed_active: candidate.sticky_auto,
        });
    }

    LoreSlice {
        hits,
        trace,
        dropped,
        used_chars,
        budget_chars: query.budget_chars,
        max_hops,
        scan_messages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::json::parse_str;

    #[test]
    fn compat_fixture_reports_mappings_and_ignores() {
        let raw = parse_str(include_str!(
            "../../../../spec/fixtures/lore-entry.compat.v1.json"
        ))
        .expect("fixture JSON");
        let notes = compat_mapping_report(&raw);
        let mapped: Vec<&str> = notes
            .iter()
            .filter(|note| !note.ignored)
            .map(|note| note.field.as_str())
            .collect();
        for field in ["recursion", "timed", "inclusion_group", "probability"] {
            assert!(mapped.contains(&field), "缺少映射：{field}");
        }
        let ignored: Vec<&CompatNote> = notes.iter().filter(|note| note.ignored).collect();
        assert_eq!(ignored.len(), 2);
        for note in ignored {
            assert!(note.mapped_to.is_none());
            assert!(!note.reason.is_empty(), "忽略项必须有解释");
        }
    }

    fn book(json: &str) -> LoreBook {
        parse_lorebook(&parse_str(json).expect("json")).expect("lorebook")
    }

    #[test]
    fn parses_and_roundtrips_compat_fixture() {
        let raw = parse_str(include_str!(
            "../../../../spec/fixtures/lore-entry.compat.v1.json"
        ))
        .expect("fixture JSON");
        let parsed = parse_lorebook(&raw).expect("兼容世界书应通过校验");
        assert_eq!(parsed.lore_id, "lore-compat-st");
        assert_eq!(parsed.scope, LoreScope::World);
        assert_eq!(parsed.entries.len(), 1);
        let entry = &parsed.entries[0];
        assert_eq!(entry.recursion.as_ref().map(|r| r.max_hops), Some(2));
        assert_eq!(entry.timed.as_ref().map(|t| t.sticky), Some(3));
        assert_eq!(entry.inclusion_group.as_deref(), Some("tide-warning"));
        assert_eq!(entry.probability, Some(0.65));
        let roundtrip = parse_lorebook(&parsed.to_json()).expect("归一化回读");
        assert_eq!(roundtrip, parsed);
    }

    #[test]
    fn display_group_roundtrips_but_never_affects_query() {
        let without = book(
            r#"{"lore_id":"lore-group-a","scope":"world","entries":[
              {"id":"a","keys":["潮汐"],"content":"同一正文","priority":10}
            ]}"#,
        );
        let with_group = book(
            r#"{"lore_id":"lore-group-a","scope":"world","entries":[
              {"id":"a","keys":["潮汐"],"content":"同一正文","priority":10,"group":"场景/潮汐"}
            ]}"#,
        );
        assert_eq!(with_group.entries[0].group.as_deref(), Some("场景/潮汐"));
        let roundtrip = parse_lorebook(&with_group.to_json()).expect("归一化回读");
        assert_eq!(roundtrip, with_group);
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let a = query_lore(
            &[LoreSource {
                card_id: "card".to_string(),
                book: without,
            }],
            &query,
            None,
        );
        let b = query_lore(
            &[LoreSource {
                card_id: "card".to_string(),
                book: with_group,
            }],
            &query,
            None,
        );
        assert_eq!(a, b, "展示分组不得影响 query_lore 匹配、排序或输出");
    }

    #[test]
    fn rejects_invalid_lorebook() {
        let bad = parse_str(
            r#"{"schema_version":1,"lore_id":"","scope":"galaxy","entries":[{"id":"a","keys":"x","content":1,"probability":2,"recursion":{"max_hops":5}}]}"#,
        )
        .expect("json");
        let errs = parse_lorebook(&bad).expect_err("非法世界书应报错");
        assert!(errs.len() >= 3);
    }

    #[test]
    fn filters_by_scope_and_keyword_and_sorts_by_priority() {
        let a = book(
            r#"{"lore_id":"lore-a","scope":"world","entries":[
              {"id":"low","keys":["潮汐"],"content":"低优先级条目","priority":1},
              {"id":"high","keys":["潮汐"],"content":"高优先级条目","priority":50},
              {"id":"other","keys":["月亮"],"content":"无关条目","priority":99}
            ]}"#,
        );
        let b = book(
            r#"{"lore_id":"lore-b","scope":"character","entries":[
              {"id":"c1","keys":["潮汐"],"content":"角色级","priority":10}
            ]}"#,
        );
        let sources = vec![
            LoreSource {
                card_id: "card-a".to_string(),
                book: a,
            },
            LoreSource {
                card_id: "card-a".to_string(),
                book: b,
            },
        ];
        let query = LoreQuery {
            scopes: vec![LoreScope::World],
            text: "今晚潮汐很大".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        let ids: Vec<&str> = slice.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert_eq!(ids, vec!["high", "low"]);
        assert_eq!(
            slice.used_chars,
            "高优先级条目".chars().count() + "低优先级条目".chars().count()
        );
    }

    #[test]
    fn budget_slices_deterministically() {
        let a = book(
            r#"{"lore_id":"lore-budget","scope":"global","entries":[
              {"id":"e1","keys":["潮汐"],"content":"12345","priority":30},
              {"id":"e2","keys":["潮汐"],"content":"67890","priority":20},
              {"id":"e3","keys":["潮汐"],"content":"abcde","priority":10}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-b".to_string(),
            book: a,
        }];
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            budget_chars: 10,
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        let ids: Vec<&str> = slice.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert_eq!(ids, vec!["e1", "e2"]);
        assert_eq!(slice.used_chars, 10);
        assert!(
            slice
                .dropped
                .iter()
                .any(|d| d.entry_id == "e3" && d.reason == "budget_exceeded")
        );
    }

    #[test]
    fn recursion_is_bounded_to_two_hops_and_traced() {
        let a = book(
            r#"{"lore_id":"lore-rec","scope":"world","entries":[
              {"id":"e1","keys":["潮汐"],"content":"看到潮汐会提到灯塔","priority":10},
              {"id":"e2","keys":["灯塔"],"content":"灯塔里提到守夜人","priority":10},
              {"id":"e3","keys":["守夜人"],"content":"守夜人又提到潮汐","priority":10}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-r".to_string(),
            book: a,
        }];
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        let ids: Vec<&str> = slice.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert_eq!(ids, vec!["e1", "e2", "e3"]);
        assert_eq!(slice.hits[0].hop, 0);
        assert_eq!(slice.hits[1].hop, 1);
        assert_eq!(slice.hits[2].hop, 2);
        assert_eq!(slice.max_hops, 2);
        // 两次同输入结果一致。
        let again = query_lore(&sources, &query, None);
        assert_eq!(slice, again);
        // 只允许 1 跳时 e3 不出现。
        let one_hop = LoreQuery {
            max_hops: 1,
            ..query.clone()
        };
        let slice1 = query_lore(&sources, &one_hop, None);
        let ids1: Vec<&str> = slice1.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert_eq!(ids1, vec!["e1", "e2"]);
    }

    #[test]
    fn probability_and_inclusion_group_are_seed_deterministic() {
        let a = book(
            r#"{"lore_id":"lore-adv","scope":"session","entries":[
              {"id":"g1","keys":["潮汐"],"content":"组条目甲","priority":20,"inclusion_group":"g"},
              {"id":"g2","keys":["潮汐"],"content":"组条目乙","priority":20,"inclusion_group":"g"},
              {"id":"p1","keys":["潮汐"],"content":"必然命中","priority":5,"probability":1.0},
              {"id":"p0","keys":["潮汐"],"content":"必然不中","priority":5,"probability":0.0}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-x".to_string(),
            book: a,
        }];
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed-p".to_string(),
            turn_id: "turn-7".to_string(),
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        let ids: Vec<&str> = slice.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert!(ids.contains(&"p1"));
        assert!(!ids.contains(&"p0"));
        let group_winners: Vec<&str> = ids
            .iter()
            .copied()
            .filter(|id| *id == "g1" || *id == "g2")
            .collect();
        assert_eq!(group_winners.len(), 1, "包含组每组每回合最多 1 条");
        let again = query_lore(&sources, &query, None);
        assert_eq!(slice, again);
        // 换 turn_id：概率掷骰值随 turn_id 改变，但确定性过滤仍成立（p1 必中、p0 必不中）。
        let mut other_turn = query.clone();
        other_turn.turn_id = "turn-8".to_string();
        let other = query_lore(&sources, &other_turn, None);
        assert!(other.hits.iter().any(|h| h.entry_id == "p1"));
        assert!(!other.hits.iter().any(|h| h.entry_id == "p0"));
        // 同输入同 seed/turn 可复现。
        assert_eq!(other, query_lore(&sources, &other_turn, None));
    }

    #[test]
    fn duplicate_parent_content_recursion_is_lossless() {
        // 两条同正文父条目都会递归命中同一批子条目；第 2 条父条目不应重复产生激活或轨迹。
        let a = book(
            r#"{"lore_id":"lore-dup-parent","scope":"session","entries":[
              {"id":"p1","keys":["潮汐"],"content":"同文","priority":10,"recursion":{"enabled":true,"max_hops":2}},
              {"id":"p2","keys":["潮汐"],"content":"同文","priority":10,"recursion":{"enabled":true,"max_hops":2}},
              {"id":"c1","keys":["同文"],"content":"子条目","priority":1}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-dup".to_string(),
            book: a,
        }];
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        let ids: Vec<&str> = slice.hits.iter().map(|h| h.entry_id.as_str()).collect();
        assert_eq!(ids, vec!["p1", "p2", "c1"]);
        let recursion_traces: Vec<&LoreTrace> = slice
            .trace
            .iter()
            .filter(|t| t.stage == "recursion" && t.entry_id == "c1")
            .collect();
        assert_eq!(recursion_traces.len(), 1);
        assert_eq!(recursion_traces[0].reason, "recursion_from:p1");
    }

    #[test]
    fn timed_windows_gate_by_committed_message_index() {
        let a = book(
            r#"{"lore_id":"lore-timed","scope":"world","entries":[
              {"id":"t1","keys":["潮汐"],"content":"时效条目","priority":1,"timed":{"sticky":3,"cooldown":2,"delay":1}}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-t".to_string(),
            book: a,
        }];
        let base = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        // delay=1：message_index=0 时未到延迟，不命中。
        let early = query_lore(&sources, &base, None);
        assert!(early.hits.is_empty());
        // message_index=1：命中并提交后写入窗口。
        let mut q = base.clone();
        q.message_index = 1;
        let hit = query_lore(&sources, &q, None);
        assert_eq!(hit.hits.len(), 1);
        let mut state = LoreState::default();
        state.record_activation(
            "card-t",
            "lore-timed",
            "t1",
            &Timed {
                sticky: 3,
                cooldown: 2,
                delay: 1,
            },
            1,
        );
        // sticky 期间（2..=4）即使文本不含关键词也继续生效。
        let mut q2 = q.clone();
        q2.text = "无关".to_string();
        q2.message_index = 2;
        let sticky = query_lore(&sources, &q2, Some(&state));
        assert_eq!(sticky.hits.len(), 1);
        assert!(sticky.hits[0].timed_active);
    }

    #[test]
    fn v02_fix_05_regex_keys_is_ignored_and_never_matches() {
        let raw = parse_str(
            r#"{"lore_id":"lore-regex","scope":"world","entries":[
              {"id":"rx","keys":["潮汐"],"regex_keys":true,"content":"正则条目"}
            ]}"#,
        )
        .expect("json");
        let notes = compat_mapping_report(&raw);
        let note = notes
            .iter()
            .find(|n| n.field == "regex_keys" && n.ignored)
            .expect("regex_keys=true 必须记入 ignored 导入报告");
        assert!(note.mapped_to.is_none());
        assert!(note.reason.contains("不支持"));

        let parsed = parse_lorebook(&raw).expect("含 regex_keys 的条目仍可解析");
        assert!(parsed.entries[0].regex_keys);
        let sources = vec![LoreSource {
            card_id: "card-rx".to_string(),
            book: parsed,
        }];
        let query = LoreQuery {
            text: "潮汐".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        assert!(slice.hits.is_empty(), "regex_keys 条目不得按普通关键词命中");
        assert!(
            slice
                .dropped
                .iter()
                .any(|d| d.entry_id == "rx" && d.reason == "regex_keys_unsupported"),
            "必须留下 regex_keys_unsupported 丢弃记录"
        );
    }

    #[test]
    fn keysecondary_logic_variants_gate_after_primary_match() {
        let make = |logic: &str, secondary: &str| {
            book(&format!(
                r#"{{"lore_id":"lore-sec","scope":"world","entries":[
                  {{"id":"s1","keys":["潮汐"],"keysecondary":{secondary},"logic":"{logic}","content":"次级词条目"}}
                ]}}"#
            ))
        };
        let query = |text: &str| LoreQuery {
            text: text.to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            ..LoreQuery::default()
        };
        let run = |b: &LoreBook, text: &str| -> Vec<String> {
            let sources = vec![LoreSource {
                card_id: "card-sec".to_string(),
                book: b.clone(),
            }];
            query_lore(&sources, &query(text), None)
                .hits
                .into_iter()
                .map(|h| h.entry_id)
                .collect()
        };

        let all = make("AND_ALL", r#"["灯塔","守夜人"]"#);
        assert_eq!(run(&all, "潮汐 灯塔 守夜人"), vec!["s1"]);
        assert!(run(&all, "潮汐 灯塔").is_empty());

        let any = make("AND_ANY", r#"["灯塔","守夜人"]"#);
        assert_eq!(run(&any, "潮汐 灯塔"), vec!["s1"]);
        assert!(run(&any, "潮汐").is_empty());

        let not = make("NOT_ANY", r#"["灯塔"]"#);
        assert_eq!(run(&not, "潮汐"), vec!["s1"]);
        assert!(run(&not, "潮汐 灯塔").is_empty());
    }

    #[test]
    fn v02_fix_08_state_terms_recall_is_readonly() {
        let mut variables = BTreeMap::new();
        variables.insert("location".to_string(), Json::String("码头".to_string()));
        variables.insert(
            "scene_anchor".to_string(),
            parse_str(r#"{"place":"旧灯塔"}"#).unwrap(),
        );
        let mut entities = BTreeMap::new();
        entities.insert(
            "npc-lin".to_string(),
            parse_str(r#"{"name":"林晚","aliases":["阿晚"]}"#).unwrap(),
        );
        let events = vec![parse_str(r#"{"title":"潮汐预警","tags":["涨潮"]}"#).unwrap()];
        let state = WorldState {
            world_id: "w-state".to_string(),
            seed: "seed".to_string(),
            rev: 0,
            tick: 0,
            clock_minutes: 0,
            variables,
            entities,
            relationships: BTreeMap::new(),
            events,
            counters: BTreeMap::new(),
        };
        let before_hash = state.content_hash();
        let terms = state_recall_terms(&state);
        assert_eq!(
            state.content_hash(),
            before_hash,
            "状态词读取不得改动世界状态"
        );
        for expected in [
            "码头",
            "旧灯塔",
            "npc-lin",
            "林晚",
            "阿晚",
            "潮汐预警",
            "涨潮",
        ] {
            assert!(
                terms.iter().any(|t| t == expected),
                "缺少状态召回词：{expected}（得到：{terms:?}）"
            );
        }
        let b = book(
            r#"{"lore_id":"lore-state","scope":"world","entries":[
              {"id":"ev","keys":["潮汐预警"],"content":"预警条目"}
            ]}"#,
        );
        let sources = vec![LoreSource {
            card_id: "card-state".to_string(),
            book: b,
        }];
        let query = LoreQuery {
            text: "玩家环顾四周".to_string(),
            seed: "seed".to_string(),
            turn_id: "turn-1".to_string(),
            state_terms: terms,
            ..LoreQuery::default()
        };
        let slice = query_lore(&sources, &query, None);
        assert_eq!(slice.hits.len(), 1);
        assert_eq!(slice.hits[0].entry_id, "ev");
        assert!(
            slice
                .trace
                .iter()
                .any(|t| t.entry_id == "ev" && t.reason == "state"),
            "状态词命中应留下 state 轨迹"
        );
        assert_eq!(state.content_hash(), before_hash);
    }
}

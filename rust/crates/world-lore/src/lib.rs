//! 微澜世界书/知识源兼容映射（M0 规格冻结骨架）。
//!
//! M0 只输出兼容字段的去向与忽略项，不实现索引与检索；检索与预算切片在 M1 落地。
#![forbid(unsafe_code)]

use serde::Serialize;
use serde_json::Value;

/// 一条兼容字段映射记录。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CompatNote {
    pub entry_id: String,
    pub field: String,
    pub mapped_to: Option<String>,
    pub ignored: bool,
    pub reason: String,
}

/// 按设计稿 11.63.5 检查世界书条目的高级字段，返回映射/忽略报告。
pub fn compat_mapping_report(lorebook: &Value) -> Vec<CompatNote> {
    let mut notes = Vec::new();
    let Some(entries) = lorebook.get("entries").and_then(Value::as_array) else {
        return notes;
    };

    for (index, entry) in entries.iter().enumerate() {
        let entry_id = entry
            .get("id")
            .and_then(Value::as_str)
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
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compat_fixture_reports_mappings_and_ignores() {
        let raw: Value = serde_json::from_str(include_str!(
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
}

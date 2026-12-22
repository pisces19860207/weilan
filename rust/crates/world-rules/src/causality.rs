// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! M3.1-SCI 事件因果链：给世界事件挂 `cause` 父链，提供可回放的有环检测与追溯。
#![forbid(unsafe_code)]

use world_core::Json;

/// 最大链路深度（防止恶意/损坏数据形成无限回溯）。
pub const MAX_CAUSE_DEPTH: usize = 64;

/// 给事件挂父因：`cause = { parent_event_id, relation }`。
/// 拒绝自指或空父 id；成功返回 true（事件必须是对象且已有非空 `event_id`）。
pub fn attach_cause(event: &mut Json, parent_event_id: &str, relation: &str) -> Result<(), String> {
    let relation = relation.trim();
    if parent_event_id.trim().is_empty() {
        return Err("父事件 id 不能为空".to_string());
    }
    if relation.is_empty() {
        return Err("因果 relation 不能为空".to_string());
    }
    let own_id = match event {
        Json::Object(obj) => obj
            .get("event_id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string(),
        _ => return Err("事件必须是对象".to_string()),
    };
    if own_id.is_empty() {
        return Err("事件缺少 event_id".to_string());
    }
    if own_id == parent_event_id {
        return Err("事件不能以自身为父因".to_string());
    }
    if let Json::Object(obj) = event {
        obj.insert(
            "cause".to_string(),
            Json::object(vec![
                ("parent_event_id", Json::from(parent_event_id.to_string())),
                ("relation", Json::from(relation.to_string())),
            ]),
        );
    }
    Ok(())
}

/// 子事件构造函数：复制父链并追加自身层级（`cause_chain` 为从根到直接父的 id 列表）。
pub fn child_event(
    event_id: &str,
    kind: &str,
    parent: &Json,
    relation: &str,
) -> Result<Json, String> {
    let parent_id = parent
        .get("event_id")
        .and_then(Json::as_str)
        .ok_or_else(|| "父事件缺少 event_id".to_string())?
        .to_string();
    let mut chain: Vec<Json> = parent
        .get("cause_chain")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    chain.push(Json::from(parent_id.clone()));
    let mut event = Json::object(vec![
        ("event_id", Json::from(event_id.to_string())),
        ("kind", Json::from(kind.to_string())),
        ("cause_chain", Json::Array(chain)),
    ]);
    attach_cause(&mut event, &parent_id, relation)?;
    Ok(event)
}

/// 从事件日志回溯某事件的完整因果链（返回 [根, …, 自身] 的 event_id 列表）。
/// 父事件缺失时停在最后一个可解析节点；检测到环或超过深度上限返回 Err。
pub fn trace_causes(events: &[Json], event_id: &str) -> Result<Vec<String>, String> {
    let mut chain = Vec::new();
    let mut current = event_id.to_string();
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..=MAX_CAUSE_DEPTH {
        if !seen.insert(current.clone()) {
            return Err(format!("因果链存在环：{current}"));
        }
        let found = events
            .iter()
            .find(|e| e.get("event_id").and_then(Json::as_str) == Some(current.as_str()));
        let Some(ev) = found else {
            if chain.is_empty() {
                return Err(format!("事件不存在：{current}"));
            }
            break;
        };
        chain.push(current.clone());
        let parent = ev
            .get("cause")
            .and_then(|c| c.get("parent_event_id"))
            .and_then(Json::as_str)
            .map(str::to_string);
        match parent {
            Some(p) if !p.is_empty() => current = p,
            _ => break,
        }
    }
    if chain.len() > MAX_CAUSE_DEPTH {
        return Err("因果链超过深度上限".to_string());
    }
    chain.reverse();
    Ok(chain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cause_chain_is_deterministic_and_cycle_safe() {
        let root = Json::object(vec![
            ("event_id", Json::from("e1")),
            ("kind", Json::from("rain")),
        ]);
        let c1 = child_event("e2", "river_flood", &root, "caused_by").unwrap();
        let c2 = child_event("e3", "crop_fail", &c1, "caused_by").unwrap();
        let log = vec![root.clone(), c1.clone(), c2.clone()];
        assert_eq!(trace_causes(&log, "e3").unwrap(), vec!["e1", "e2", "e3"]);
        assert_eq!(trace_causes(&log, "e3"), trace_causes(&log, "e3"));
        // 自指被拒。
        let mut bad = Json::object(vec![("event_id", Json::from("a"))]);
        assert!(attach_cause(&mut bad, "a", "caused_by").is_err());
        // 人为构造环：e3 的父再指回 e3。
        let mut looped = vec![
            Json::object(vec![
                ("event_id", Json::from("x")),
                (
                    "cause",
                    Json::object(vec![
                        ("parent_event_id", Json::from("y")),
                        ("relation", Json::from("caused_by")),
                    ]),
                ),
            ]),
            Json::object(vec![
                ("event_id", Json::from("y")),
                (
                    "cause",
                    Json::object(vec![
                        ("parent_event_id", Json::from("x")),
                        ("relation", Json::from("caused_by")),
                    ]),
                ),
            ]),
        ];
        assert!(trace_causes(&looped, "x").is_err());
        // 父缺失时保留可解析段。
        looped[0] = Json::object(vec![("event_id", Json::from("x"))]);
        assert_eq!(trace_causes(&looped, "y").unwrap(), vec!["x", "y"]);
    }
}

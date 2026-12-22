// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 的关系 / 状态机蓝图（Cytoscape 图，作者态语义图）。
//!
//! 本文件职责：图值校验（悬空边、重名节点、无条件边成环）、DOT 解析（复用 world-card `preview_dot`）、
//! DOT 导出、节点/边/条件提议的纯函数变换。
//! 口径：图是作者态「状态机蓝图」，不是运行时因果；无条件边不允许成环，条件边可成环；
//! 任何保存前必须通过 `validate_graph`。
//! 依赖边界：std + world-core + world-card（DOT 预览）+ 本 crate util。

use crate::McpError;
use crate::util::{json_sha256, obj_insert};
use std::collections::{BTreeMap, BTreeSet};
use world_core::Json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphStats {
    pub node_count: usize,
    pub edge_count: usize,
    pub unconditional_edges: usize,
    pub conditional_edges: usize,
}

impl GraphStats {
    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("node_count", Json::from(self.node_count as u64)),
            ("edge_count", Json::from(self.edge_count as u64)),
            (
                "unconditional_edges",
                Json::from(self.unconditional_edges as u64),
            ),
            (
                "conditional_edges",
                Json::from(self.conditional_edges as u64),
            ),
        ])
    }
}

pub fn is_conditional_edge(edge: &Json) -> bool {
    match edge.get("condition") {
        Some(Json::String(s)) => !s.trim().is_empty(),
        Some(Json::Object(map)) => !map.is_empty(),
        Some(Json::Array(items)) => !items.is_empty(),
        _ => false,
    }
}

fn node_id_of(node: &Json) -> Option<String> {
    match node {
        Json::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Json::Object(_) => node
            .get("id")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn edge_field(edge: &Json, key: &str) -> Option<String> {
    edge.get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 将字符串/对象节点与边规范化成统一对象形态（保持确定性键序）。
pub fn normalize_graph(graph: &Json) -> Result<Json, McpError> {
    let Some(obj) = graph.as_object() else {
        return Err(McpError::validation("graph 必须是对象"));
    };
    let nodes = obj
        .get("nodes")
        .and_then(Json::as_array)
        .ok_or_else(|| McpError::validation("graph.nodes 必须是数组"))?;
    let edges = obj
        .get("edges")
        .and_then(Json::as_array)
        .ok_or_else(|| McpError::validation("graph.edges 必须是数组"))?;
    let mut norm_nodes = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            Json::String(_) => {
                let id =
                    node_id_of(node).ok_or_else(|| McpError::validation("节点 id 不能为空"))?;
                norm_nodes.push(Json::object(vec![
                    ("id", Json::from(id.as_str())),
                    ("label", Json::from(id.as_str())),
                ]));
            }
            Json::Object(_) => {
                let id = node_id_of(node).ok_or_else(|| McpError::validation("节点缺少非空 id"))?;
                let label = node
                    .get("label")
                    .and_then(Json::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| id.clone());
                let mut fields = vec![("id", Json::from(id.clone())), ("label", Json::from(label))];
                for key in ["type", "summary", "tags", "data"] {
                    if let Some(value) = node.get(key) {
                        if !value.is_null() {
                            fields.push((key, value.clone()));
                        }
                    }
                }
                norm_nodes.push(Json::object(fields));
            }
            _ => return Err(McpError::validation("节点必须是字符串或对象")),
        }
    }
    let mut norm_edges = Vec::with_capacity(edges.len());
    for edge in edges {
        let Some(_) = edge.as_object() else {
            return Err(McpError::validation("边必须是对象"));
        };
        let from = edge_field(edge, "from").ok_or_else(|| McpError::validation("边缺少 from"))?;
        let to = edge_field(edge, "to").ok_or_else(|| McpError::validation("边缺少 to"))?;
        let mut fields = vec![("from", Json::from(from)), ("to", Json::from(to))];
        for key in ["id", "label", "kind"] {
            if let Some(value) = edge_field(edge, key) {
                fields.push((key, Json::from(value)));
            }
        }
        match edge.get("condition") {
            Some(Json::String(s)) if !s.trim().is_empty() => {
                fields.push(("condition", Json::from(s.trim())));
            }
            Some(Json::Object(_)) | Some(Json::Array(_)) => {
                if is_conditional_edge(edge) {
                    fields.push(("condition", edge.get("condition").unwrap().clone()));
                }
            }
            _ => fields.push(("condition", Json::Null)),
        }
        if let Some(value) = edge.get("data") {
            if !value.is_null() {
                fields.push(("data", value.clone()));
            }
        }
        norm_edges.push(Json::object(fields));
    }
    let mut fields = vec![
        ("nodes", Json::Array(norm_nodes)),
        ("edges", Json::Array(norm_edges)),
    ];
    for key in ["id", "graph_id", "comment", "meta"] {
        if let Some(value) = obj.get(key) {
            if !value.is_null() {
                fields.push((key, value.clone()));
            }
        }
    }
    Ok(Json::object(fields))
}

/// 校验图：节点 id 非空且唯一、边端点存在、无条件边不允许成环。
pub fn validate_graph(graph: &Json) -> Result<GraphStats, McpError> {
    let normalized = normalize_graph(graph)?;
    let nodes = normalized
        .get("nodes")
        .and_then(Json::as_array)
        .ok_or_else(|| McpError::validation("graph.nodes 缺失"))?;
    let edges = normalized
        .get("edges")
        .and_then(Json::as_array)
        .ok_or_else(|| McpError::validation("graph.edges 缺失"))?;
    let mut node_ids = BTreeSet::new();
    let mut errors = Vec::new();
    let mut adj: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let Some(id) = node_id_of(node) else {
            errors.push(format!("节点[{index}] 缺少非空 id"));
            continue;
        };
        if !node_ids.insert(id.clone()) {
            errors.push(format!("节点 id 重复：{id}"));
        }
    }
    let mut unconditional = 0usize;
    let mut conditional = 0usize;
    for (index, edge) in edges.iter().enumerate() {
        let from = edge_field(edge, "from");
        let to = edge_field(edge, "to");
        let (Some(from), Some(to)) = (from, to) else {
            errors.push(format!("边[{index}] 缺少 from/to"));
            continue;
        };
        let mut ok = true;
        if !node_ids.contains(&from) {
            errors.push(format!("边[{index}] 的 from 指向不存在节点：{from}"));
            ok = false;
        }
        if !node_ids.contains(&to) {
            errors.push(format!("边[{index}] 的 to 指向不存在节点：{to}"));
            ok = false;
        }
        if !ok {
            continue;
        }
        if is_conditional_edge(edge) {
            conditional += 1;
        } else {
            unconditional += 1;
            if from == to {
                errors.push(format!("无条件边不允许自环：{from} -> {to}"));
                continue;
            }
            let label = edge_field(edge, "label").unwrap_or_default();
            adj.entry(from).or_default().push((to, label));
        }
    }
    if errors.is_empty() {
        if let Some(cycle) = find_unconditional_cycle(&adj) {
            errors.push(format!(
                "无条件边构成环（条件边可成环）：{}",
                cycle.join(" -> ")
            ));
        }
    }
    if !errors.is_empty() {
        return Err(McpError::new("GRAPH_INVALID", errors.join("；")));
    }
    Ok(GraphStats {
        node_count: node_ids.len(),
        edge_count: edges.len(),
        unconditional_edges: unconditional,
        conditional_edges: conditional,
    })
}

fn find_unconditional_cycle(adj: &BTreeMap<String, Vec<(String, String)>>) -> Option<Vec<String>> {
    // 0 = 未访问，1 = 递归栈中，2 = 已完成。
    let mut state: BTreeMap<String, u8> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();
    fn dfs(
        node: &str,
        adj: &BTreeMap<String, Vec<(String, String)>>,
        state: &mut BTreeMap<String, u8>,
        stack: &mut Vec<String>,
    ) -> Option<Vec<String>> {
        state.insert(node.to_string(), 1);
        stack.push(node.to_string());
        if let Some(neighbors) = adj.get(node) {
            for (next, _) in neighbors {
                match state.get(next).copied().unwrap_or(0) {
                    1 => {
                        let start = stack.iter().position(|n| n == next).unwrap_or(0);
                        let mut cycle = stack[start..].to_vec();
                        cycle.push(next.clone());
                        return Some(cycle);
                    }
                    0 => {
                        if let Some(found) = dfs(next, adj, state, stack) {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        state.insert(node.to_string(), 2);
        None
    }
    for node in adj.keys() {
        if state.get(node).copied().unwrap_or(0) == 0 {
            if let Some(cycle) = dfs(node, adj, &mut state, &mut stack) {
                return Some(cycle);
            }
        }
    }
    None
}

/// DOT 文本 → 预览图对象（含 preview_id / nodes / edges / warnings / graph）。
pub fn parse_dot(dot_text: &str) -> Result<Json, McpError> {
    let preview = world_card::preview_dot(dot_text)
        .map_err(|err| McpError::new("DOT_INVALID", format!("DOT 解析失败：{err}")))?;
    let nodes: Vec<Json> = preview
        .nodes
        .iter()
        .map(|id| {
            Json::object(vec![
                ("id", Json::from(id.clone())),
                ("label", Json::from(id.clone())),
            ])
        })
        .collect();
    let edges: Vec<Json> = preview
        .edges
        .iter()
        .map(|edge| {
            let label = edge.label.clone().unwrap_or_default();
            let mut fields = vec![
                ("from", Json::from(edge.from.clone())),
                ("to", Json::from(edge.to.clone())),
                ("label", Json::from(label.clone())),
                ("condition", Json::Null),
            ];
            if !label.trim().is_empty() {
                // DOT 边标签形如「条件:xxx」「触发牌:yyy」时给出条件提议提示，但不自动写入。
                if let Some(rest) = label.trim().strip_prefix("条件") {
                    fields.push((
                        "condition_proposal",
                        Json::from(rest.trim_start_matches([':', '：', ' ']).to_string()),
                    ));
                }
            }
            Json::object(fields)
        })
        .collect();
    let warnings: Vec<Json> = preview.warnings.iter().map(|w| w.to_json()).collect();
    let graph = Json::object(vec![
        ("nodes", Json::Array(nodes.clone())),
        ("edges", Json::Array(edges.clone())),
    ]);
    let graph_sha = json_sha256(&graph);
    Ok(Json::object(vec![
        ("preview_id", Json::from(preview.preview_id.clone())),
        ("nodes", Json::Array(nodes)),
        ("edges", Json::Array(edges)),
        ("warnings", Json::Array(warnings)),
        ("graph", graph),
        ("graph_sha256", Json::from(graph_sha)),
        ("committed", Json::from(false)),
    ]))
}

/// 图对象 → DOT 文本（只输出节点与边，不输出任何可执行脚本）。
pub fn export_dot(graph: &Json) -> Result<String, McpError> {
    validate_graph(graph)?;
    let normalized = normalize_graph(graph)?;
    let nodes = normalized
        .get("nodes")
        .and_then(Json::as_array)
        .unwrap_or(&Vec::new())
        .clone();
    let edges = normalized
        .get("edges")
        .and_then(Json::as_array)
        .unwrap_or(&Vec::new())
        .clone();
    let mut out = String::from("digraph weilan_graph {\n  rankdir=LR;\n");
    for node in &nodes {
        let id = node.get("id").and_then(Json::as_str).unwrap_or("");
        let label = node.get("label").and_then(Json::as_str).unwrap_or(id);
        out.push_str(&format!(
            "  {} [label=\"{}\"];\n",
            quote_dot(id),
            escape_dot(label)
        ));
    }
    for edge in &edges {
        let from = edge.get("from").and_then(Json::as_str).unwrap_or("");
        let to = edge.get("to").and_then(Json::as_str).unwrap_or("");
        let label = edge.get("label").and_then(Json::as_str).unwrap_or("");
        let mut full_label = label.to_string();
        if let Some(condition) = edge.get("condition").and_then(Json::as_str) {
            if !condition.trim().is_empty() {
                if !full_label.is_empty() {
                    full_label.push(' ');
                }
                full_label.push_str(&format!("条件：{}", condition.trim()));
            }
        }
        if full_label.is_empty() {
            out.push_str(&format!("  {} -> {};\n", quote_dot(from), quote_dot(to)));
        } else {
            out.push_str(&format!(
                "  {} -> {} [label=\"{}\"];\n",
                quote_dot(from),
                quote_dot(to),
                escape_dot(&full_label)
            ));
        }
    }
    out.push_str("}\n");
    Ok(out)
}

fn escape_dot(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
}

fn quote_dot(id: &str) -> String {
    format!("\"{}\"", escape_dot(id))
}

pub fn upsert_node(graph: &Json, node: &Json) -> Result<Json, McpError> {
    let id = node_id_of(node).ok_or_else(|| McpError::invalid_params("node 缺少非空 id"))?;
    let mut normalized = normalize_graph(graph)?;
    let mut nodes = normalized
        .get("nodes")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let mut label = node
        .get("label")
        .and_then(Json::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| id.clone());
    if label.trim().is_empty() {
        label = id.clone();
    }
    let mut fields = vec![("id", Json::from(id.clone())), ("label", Json::from(label))];
    for key in ["type", "summary", "tags", "data"] {
        if let Some(value) = node.get(key) {
            if !value.is_null() {
                fields.push((key, value.clone()));
            }
        }
    }
    let new_node = Json::object(fields);
    if let Some(pos) = nodes
        .iter()
        .position(|n| node_id_of(n).as_deref() == Some(id.as_str()))
    {
        nodes[pos] = new_node;
    } else {
        nodes.push(new_node);
    }
    obj_insert(&mut normalized, "nodes", Json::Array(nodes));
    validate_graph(&normalized)?;
    Ok(normalized)
}

pub fn upsert_edge(graph: &Json, edge: &Json) -> Result<Json, McpError> {
    let from =
        edge_field(edge, "from").ok_or_else(|| McpError::invalid_params("edge 缺少 from"))?;
    let to = edge_field(edge, "to").ok_or_else(|| McpError::invalid_params("edge 缺少 to"))?;
    let mut normalized = normalize_graph(graph)?;
    let mut edges = normalized
        .get("edges")
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let mut fields = vec![
        ("from", Json::from(from.clone())),
        ("to", Json::from(to.clone())),
    ];
    for key in ["id", "label", "kind"] {
        if let Some(value) = edge_field(edge, key) {
            fields.push((key, Json::from(value)));
        }
    }
    match edge.get("condition") {
        Some(Json::String(s)) if !s.trim().is_empty() => {
            fields.push(("condition", Json::from(s.trim())));
        }
        Some(Json::Object(_)) | Some(Json::Array(_)) => {
            if is_conditional_edge(edge) {
                fields.push(("condition", edge.get("condition").unwrap().clone()));
            }
        }
        _ => fields.push(("condition", Json::Null)),
    }
    if let Some(value) = edge.get("data") {
        if !value.is_null() {
            fields.push(("data", value.clone()));
        }
    }
    let new_edge = Json::object(fields);
    let new_id = edge_field(&new_edge, "id");
    let same_endpoints = |e: &Json| {
        edge_field(e, "from").as_deref() == Some(from.as_str())
            && edge_field(e, "to").as_deref() == Some(to.as_str())
    };
    let existing = if let Some(edge_id) = &new_id {
        edges
            .iter()
            .position(|e| edge_field(e, "id").as_deref() == Some(edge_id.as_str()))
    } else {
        edges.iter().position(same_endpoints)
    };
    if let Some(pos) = existing {
        edges[pos] = new_edge;
    } else {
        edges.push(new_edge);
    }
    obj_insert(&mut normalized, "edges", Json::Array(edges));
    validate_graph(&normalized)?;
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_graph() -> Json {
        Json::object(vec![
            (
                "nodes",
                Json::Array(vec![
                    Json::object(vec![
                        ("id", Json::from("shen_yan")),
                        ("label", Json::from("沈砚")),
                    ]),
                    Json::object(vec![
                        ("id", Json::from("tide_watch")),
                        ("label", Json::from("潮汐观测站")),
                    ]),
                ]),
            ),
            (
                "edges",
                Json::Array(vec![Json::object(vec![
                    ("from", Json::from("shen_yan")),
                    ("to", Json::from("tide_watch")),
                    ("label", Json::from("值守")),
                ])]),
            ),
        ])
    }

    #[test]
    fn validates_dangling_edges_and_cycles() {
        let ok = validate_graph(&sample_graph()).unwrap();
        assert_eq!(ok.node_count, 2);
        assert_eq!(ok.unconditional_edges, 1);

        let mut dangling = sample_graph();
        let mut edges = dangling.get("edges").unwrap().as_array().unwrap().clone();
        edges[0] = Json::object(vec![
            ("from", Json::from("shen_yan")),
            ("to", Json::from("ghost")),
        ]);
        obj_insert(&mut dangling, "edges", Json::Array(edges));
        assert!(validate_graph(&dangling).is_err());

        // 无条件环：拒绝
        let cyc = Json::object(vec![
            ("nodes", Json::Array(vec![Json::from("a"), Json::from("b")])),
            (
                "edges",
                Json::Array(vec![
                    Json::object(vec![("from", Json::from("a")), ("to", Json::from("b"))]),
                    Json::object(vec![("from", Json::from("b")), ("to", Json::from("a"))]),
                ]),
            ),
        ]);
        let err = validate_graph(&cyc).unwrap_err();
        assert_eq!(err.code, "GRAPH_INVALID");

        // 同样环但第二条是条件边：允许
        let cond = Json::object(vec![
            ("nodes", Json::Array(vec![Json::from("a"), Json::from("b")])),
            (
                "edges",
                Json::Array(vec![
                    Json::object(vec![("from", Json::from("a")), ("to", Json::from("b"))]),
                    Json::object(vec![
                        ("from", Json::from("b")),
                        ("to", Json::from("a")),
                        ("condition", Json::from("午夜后触发")),
                    ]),
                ]),
            ),
        ]);
        let stats = validate_graph(&cond).unwrap();
        assert_eq!(stats.conditional_edges, 1);
    }

    #[test]
    fn dot_round_trip_and_upserts() {
        let dot = "digraph demo {\n  \"沈砚\" -> \"潮汐观测站\" [label=\"值守\"];\n}\n";
        let parsed = parse_dot(dot).unwrap();
        let graph = parsed.get("graph").unwrap();
        let stats = validate_graph(graph).unwrap();
        assert_eq!(stats.node_count, 2);
        assert_eq!(stats.edge_count, 1);
        let exported = export_dot(graph).unwrap();
        assert!(exported.contains("digraph weilan_graph"));
        let g2 = upsert_node(
            graph,
            &Json::object(vec![("id", Json::from("night_patrol"))]),
        )
        .unwrap();
        assert_eq!(validate_graph(&g2).unwrap().node_count, 3);
        let g3 = upsert_edge(
            &g2,
            &Json::object(vec![
                ("from", Json::from("night_patrol")),
                ("to", Json::from("沈砚")),
                ("condition", Json::from("tick >= 3")),
            ]),
        )
        .unwrap();
        assert_eq!(validate_graph(&g3).unwrap().edge_count, 2);
    }
}

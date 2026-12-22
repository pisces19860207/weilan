// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 焦点候选确定性排序器：分数降序、同分按稳定 node_id 升序，取 top-k。
//!
//! 输出供事件推演/提示词候选使用，不裁决任务、物品、关系硬规则。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;

/// 一个排序候选：稳定节点 id 与显著性分数（千分位，确定性整数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankCandidate {
    pub node_id: String,
    pub score_milli: i64,
}

/// 排序结果项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedNode {
    pub node_id: String,
    pub score_milli: i64,
}

impl RankedNode {
    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert("node_id".to_string(), Json::from(self.node_id.clone()));
        obj.insert("score_milli".to_string(), Json::from(self.score_milli));
        Json::Object(obj)
    }
}

/// SNN 候选确定性排序器（无状态）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SnnRanker;

impl SnnRanker {
    /// 排序键：score 降序 → node_id 升序（全序，确定性）。
    pub fn rank(candidates: &[RankCandidate], top_k: usize) -> Vec<RankedNode> {
        let mut sorted: Vec<RankedNode> = candidates
            .iter()
            .map(|c| RankedNode {
                node_id: c.node_id.clone(),
                score_milli: c.score_milli,
            })
            .collect();
        sorted.sort_by(|a, b| {
            b.score_milli
                .cmp(&a.score_milli)
                .then_with(|| a.node_id.cmp(&b.node_id))
        });
        sorted.dedup_by(|a, b| a.node_id == b.node_id);
        if top_k > 0 {
            sorted.truncate(top_k);
        }
        sorted
    }

    pub fn rank_top(&self, candidates: &[RankCandidate], top_k: usize) -> Vec<RankedNode> {
        Self::rank(candidates, top_k)
    }
}

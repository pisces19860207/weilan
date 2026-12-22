// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜 M7 性能参数目录（对应设计稿 §15.5 默认参数与性能基线）。
//!
//! 职责：把 §15.5 的待校准项集中成一份可序列化、可校验、可复现的 JSON 文档；
//! 口径：`Default` 即设计稿初始默认值，`recommended()` 为 M7 实测后的建议值（见 `docs/M7性能基线与参数.md`）；
//! 依赖边界：只依赖 `world-core::Json`，不读写文件、不碰 SQLite、不发起网络。
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use world_core::Json;

use crate::config::SimConfig;

/// 性能参数目录的格式版本。
pub const PERF_PARAMS_SCHEMA_VERSION: u32 = 1;

/// §15.5 待校准参数总表（世界时钟 / RateField / 稀疏 LIF SNN / 提示词预算 /
/// 世界书检索 / 历史与摘要 / 回复候选 / Author's Note / 知识检索预算）。
///
/// 说明：推演类参数直接内嵌 `SimConfig`（单一来源）；其余是与 `world-lore` /
/// `world-narrate` / `world-core` 默认常量对齐的标定值，供基准与配置回填使用。
#[derive(Debug, Clone, PartialEq)]
pub struct PerfParams {
    pub schema_version: u32,
    /// 世界时钟 / RateField / 稀疏 LIF SNN / 焦点预算 / 核心神经元预算。
    pub sim: SimConfig,
    /// 提示词总预算比例（`token_budget = floor(context_window × ratio)`，默认 0.85）。
    pub context_budget_ratio: f64,
    /// 装配时保留的最近原文消息条数上限（默认 12）。
    pub max_recent_messages: usize,
    /// 记忆摘要触发阈值：已提交可用消息数 > 该值时触发（默认 30）。
    pub summary_trigger_messages: usize,
    /// 摘要后保留最近原文条数（默认 12）。
    pub summary_keep_recent: usize,
    /// 世界书扫描窗口（最近已提交消息条数，默认 6）。
    pub lore_scan_messages: usize,
    /// 世界书扫描窗口上限（默认 20；超过被截断）。
    pub lore_scan_messages_max: usize,
    /// 世界书递归最大跳数（0..=2，默认 2）。
    pub lore_max_hops: u8,
    /// 世界书查询默认内容预算（字符数，默认 4000）。
    pub lore_budget_chars: usize,
    /// 叙事装配时世界书切片预算（字符数，默认 1200）。
    pub narrate_lore_budget_chars: usize,
    /// Author's Note 注入深度（0..=4，默认 2）。
    pub author_note_depth: u8,
    /// 知识检索默认预算占上下文比例（默认 0.15；v0.1 仅参数占位，未接入向量检索）。
    pub knowledge_budget_ratio: f64,
    /// 单草稿最多保留的回复候选数（默认 5）。
    pub max_variants_per_draft: usize,
    /// 低端设备 SNN 退路现状说明（非开关）：只记录当前能力，不伪称支持自动降级。
    pub snn_fallback_status: String,
    /// M3.1-NEURON / M7-PERF-05：活跃 NPC 上限 / LOD / 分页 / 工作记忆预算。
    pub lod: crate::higher::LodPolicy,
    /// M3.2（设计稿 §11.67）：局部体感小核 `body_reflex` 的参数（初始默认，未校准）。
    pub body: crate::body_reflex::BodyParams,
}

impl Default for PerfParams {
    fn default() -> Self {
        Self {
            schema_version: PERF_PARAMS_SCHEMA_VERSION,
            sim: SimConfig::default(),
            context_budget_ratio: 0.85,
            max_recent_messages: 12,
            summary_trigger_messages: 30,
            summary_keep_recent: 12,
            lore_scan_messages: 6,
            lore_scan_messages_max: 20,
            lore_max_hops: 2,
            lore_budget_chars: 4_000,
            narrate_lore_budget_chars: 1_200,
            author_note_depth: 2,
            knowledge_budget_ratio: 0.15,
            max_variants_per_draft: 5,
            snn_fallback_status: "无独立低端开关：仅可通过 SimConfig.max_active_core_neurons / focus_limit 降预算；RateField 始终全量背景。".to_string(),
            lod: crate::higher::LodPolicy::default(),
            body: crate::body_reflex::BodyParams::default(),
        }
    }
}

impl PerfParams {
    /// 实测后的建议值（M7 实测见 `docs/M7性能基线与参数.md`；未测出更优值的项保持默认）。
    pub fn recommended() -> Self {
        Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != PERF_PARAMS_SCHEMA_VERSION {
            return Err(format!(
                "schema_version 必须为 {PERF_PARAMS_SCHEMA_VERSION}"
            ));
        }
        self.sim.validate()?;
        // 与 world-narrate / world-core 的边界保持一致。
        if self.context_budget_ratio <= 0.0 || self.context_budget_ratio > 1.0 {
            return Err("context_budget_ratio 必须在 (0, 1]".to_string());
        }
        if self.knowledge_budget_ratio <= 0.0 || self.knowledge_budget_ratio >= 1.0 {
            return Err("knowledge_budget_ratio 必须在 (0, 1)".to_string());
        }
        if self.max_recent_messages == 0 || self.summary_keep_recent == 0 {
            return Err("max_recent_messages / summary_keep_recent 必须 >= 1".to_string());
        }
        if self.summary_trigger_messages < self.summary_keep_recent {
            return Err("summary_trigger_messages 不得小于 summary_keep_recent".to_string());
        }
        if self.lore_scan_messages == 0 || self.lore_scan_messages > self.lore_scan_messages_max {
            return Err("lore_scan_messages 必须在 1..=lore_scan_messages_max".to_string());
        }
        if self.lore_scan_messages_max > 20 {
            return Err("lore_scan_messages_max 不得超过 20".to_string());
        }
        if self.lore_max_hops > 2 {
            return Err("lore_max_hops 不得超过 2".to_string());
        }
        if self.lore_budget_chars == 0 || self.narrate_lore_budget_chars == 0 {
            return Err("世界书预算字符数必须 >= 1".to_string());
        }
        if self.author_note_depth > 4 {
            return Err("author_note_depth 必须在 0..=4".to_string());
        }
        if self.max_variants_per_draft == 0 {
            return Err("max_variants_per_draft 必须 >= 1".to_string());
        }
        self.lod.validate()?;
        self.body.validate()?;
        Ok(())
    }

    pub fn to_json(&self) -> Json {
        let mut obj = BTreeMap::new();
        obj.insert(
            "schema_version".to_string(),
            Json::from_u64(u64::from(self.schema_version)),
        );
        obj.insert("sim".to_string(), self.sim.to_json());
        obj.insert(
            "context_budget_ratio".to_string(),
            Json::from_f64(self.context_budget_ratio).unwrap_or(Json::Null),
        );
        obj.insert(
            "max_recent_messages".to_string(),
            Json::from_u64(self.max_recent_messages as u64),
        );
        obj.insert(
            "summary_trigger_messages".to_string(),
            Json::from_u64(self.summary_trigger_messages as u64),
        );
        obj.insert(
            "summary_keep_recent".to_string(),
            Json::from_u64(self.summary_keep_recent as u64),
        );
        obj.insert(
            "lore_scan_messages".to_string(),
            Json::from_u64(self.lore_scan_messages as u64),
        );
        obj.insert(
            "lore_scan_messages_max".to_string(),
            Json::from_u64(self.lore_scan_messages_max as u64),
        );
        obj.insert(
            "lore_max_hops".to_string(),
            Json::from_u64(u64::from(self.lore_max_hops)),
        );
        obj.insert(
            "lore_budget_chars".to_string(),
            Json::from_u64(self.lore_budget_chars as u64),
        );
        obj.insert(
            "narrate_lore_budget_chars".to_string(),
            Json::from_u64(self.narrate_lore_budget_chars as u64),
        );
        obj.insert(
            "author_note_depth".to_string(),
            Json::from_u64(u64::from(self.author_note_depth)),
        );
        obj.insert(
            "knowledge_budget_ratio".to_string(),
            Json::from_f64(self.knowledge_budget_ratio).unwrap_or(Json::Null),
        );
        obj.insert(
            "max_variants_per_draft".to_string(),
            Json::from_u64(self.max_variants_per_draft as u64),
        );
        obj.insert(
            "snn_fallback_status".to_string(),
            Json::from(self.snn_fallback_status.clone()),
        );
        obj.insert("lod".to_string(), self.lod.to_json());
        obj.insert("body".to_string(), self.body.to_json());
        Json::Object(obj)
    }

    /// 宽松解析：缺失字段取默认值；`sim` 子树交给 `SimConfig::from_json`。
    pub fn from_json(value: &Json) -> Self {
        let mut params = Self::default();
        let Some(obj) = value.as_object() else {
            return params;
        };
        if let Some(version) = obj.get("schema_version").and_then(Json::as_u64) {
            params.schema_version = version as u32;
        }
        if let Some(sim) = obj.get("sim") {
            params.sim = SimConfig::from_json(sim);
        }
        let f = |k: &str, d: f64| obj.get(k).and_then(Json::as_f64).unwrap_or(d);
        let u = |k: &str, d: usize| {
            obj.get(k)
                .and_then(Json::as_u64)
                .map(|v| v as usize)
                .unwrap_or(d)
        };
        params.context_budget_ratio = f("context_budget_ratio", params.context_budget_ratio);
        params.max_recent_messages = u("max_recent_messages", params.max_recent_messages);
        params.summary_trigger_messages =
            u("summary_trigger_messages", params.summary_trigger_messages);
        params.summary_keep_recent = u("summary_keep_recent", params.summary_keep_recent);
        params.lore_scan_messages = u("lore_scan_messages", params.lore_scan_messages);
        params.lore_scan_messages_max = u("lore_scan_messages_max", params.lore_scan_messages_max);
        params.lore_max_hops = u("lore_max_hops", usize::from(params.lore_max_hops)) as u8;
        params.lore_budget_chars = u("lore_budget_chars", params.lore_budget_chars);
        params.narrate_lore_budget_chars = u(
            "narrate_lore_budget_chars",
            params.narrate_lore_budget_chars,
        );
        params.author_note_depth =
            u("author_note_depth", usize::from(params.author_note_depth)) as u8;
        params.knowledge_budget_ratio = f("knowledge_budget_ratio", params.knowledge_budget_ratio);
        params.max_variants_per_draft = u("max_variants_per_draft", params.max_variants_per_draft);
        if let Some(status) = obj.get("snn_fallback_status").and_then(Json::as_str) {
            params.snn_fallback_status = status.to_string();
        }
        if let Some(lod) = obj.get("lod") {
            params.lod = crate::higher::LodPolicy::from_json(lod);
        }
        if let Some(body) = obj.get("body") {
            params.body = crate::body_reflex::BodyParams::from_json(body);
        }
        params
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_core::json::parse_str;

    #[test]
    fn default_params_validate_and_roundtrip() {
        let params = PerfParams::default();
        assert!(params.validate().is_ok());
        let text = params.to_json().to_json_string();
        let parsed = parse_str(&text).unwrap();
        let back = PerfParams::from_json(&parsed);
        assert_eq!(back, params);
    }

    #[test]
    fn validation_rejects_out_of_range_values() {
        let params = PerfParams {
            context_budget_ratio: 1.5,
            ..PerfParams::default()
        };
        assert!(params.validate().is_err());
        let params = PerfParams {
            author_note_depth: 5,
            ..PerfParams::default()
        };
        assert!(params.validate().is_err());
        let params = PerfParams {
            lore_scan_messages: 21,
            ..PerfParams::default()
        };
        assert!(params.validate().is_err());
        let params = PerfParams {
            sim: SimConfig {
                fan_in_limit: 0,
                ..SimConfig::default()
            },
            ..PerfParams::default()
        };
        assert!(params.validate().is_err());
    }

    #[test]
    fn sim_overrides_flow_into_perf_params() {
        let value = parse_str(r#"{"sim":{"focus_limit":16,"fan_in_limit":12}}"#).unwrap();
        let params = PerfParams::from_json(&value);
        assert_eq!(params.sim.focus_limit, 16);
        assert_eq!(params.sim.fan_in_limit, 12);
        assert!(params.validate().is_ok());
    }
}

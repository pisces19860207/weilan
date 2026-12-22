// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者 MCP 审计日志。
//!
//! 本文件职责：记录连接模式、来源、调用工具 / 方法、patch_id、结果与稳定 code，追加写入 `audit/audit.jsonl`。
//! 口径：不记录密钥、不记录完整内容正文；审计日志只追加，不删除历史。
//! 依赖边界：std + world-core（时间与 JSON）。

use crate::workspace::Workspace;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use world_core::Json;

#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub transport: String,
    pub peer: String,
    pub origin: Option<String>,
    pub action: String,
    pub patch_id: Option<String>,
    pub outcome: String,
    pub code: String,
    pub detail: String,
}

impl AuditEntry {
    pub fn to_json(&self) -> Json {
        let mut fields = vec![
            ("ts", Json::from(world_core::now_iso8601())),
            ("transport", Json::from(self.transport.clone())),
            ("peer", Json::from(self.peer.clone())),
            ("action", Json::from(self.action.clone())),
            ("outcome", Json::from(self.outcome.clone())),
            ("code", Json::from(self.code.clone())),
            ("detail", Json::from(self.detail.clone())),
        ];
        if let Some(origin) = &self.origin {
            fields.push(("origin", Json::from(origin.clone())));
        }
        if let Some(patch_id) = &self.patch_id {
            fields.push(("patch_id", Json::from(patch_id.clone())));
        }
        Json::object(fields)
    }
}

#[derive(Debug, Clone)]
pub struct AuditLog {
    path: PathBuf,
}

impl AuditLog {
    pub fn at(workspace: &Workspace) -> Self {
        Self {
            path: workspace.root().join("audit").join("audit.jsonl"),
        }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// 追加一条审计记录；失败不阻断业务，但调用方可通过 `read_all` 校验。
    pub fn record(&self, entry: &AuditEntry) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let line = entry.to_json().to_json_string();
            let _ = writeln!(file, "{line}");
        }
    }

    pub fn read_all(&self) -> Vec<Json> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| world_core::json::parse_str(line).ok())
            .collect()
    }

    pub fn tail(&self, limit: usize) -> Vec<Json> {
        let all = self.read_all();
        let start = all.len().saturating_sub(limit);
        all[start..].to_vec()
    }
}

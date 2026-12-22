// Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
// 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
//! 微澜作者侧独立 MCP Server（M6）。
//!
//! 本文件职责：导出 MCP 库的公开模块与公共错误类型；供 `weilan-mcp-bin` 与测试使用。
//! 口径：作者侧工具只暴露确定性工具与只读规格，不内置写卡 AI、不调用 LLM、不直连玩家存档 `save_*.db`；
//! 所有内容写入走「先提议后应用」patch，校验在 Server 本地完成，违规拒绝并写审计。
//! 依赖边界：只依赖 Rust std 与 workspace 路径 crate（world-core / world-card / world-lore /
//! world-patch / world-sim / world-theme）；零第三方依赖，不执行外部 CSS/JS/SillyTavern 脚本 或裸 SQL。
#![forbid(unsafe_code)]

pub mod audit;
pub mod graph;
pub mod patch;
pub mod resources;
pub mod server;
pub mod theme_tools;
pub mod tools;
pub mod transport;
pub mod util;
pub mod workspace;

pub const CRATE_NAME: &str = "weilan-mcp";

/// MCP 库统一错误：稳定 code + 人类可读 message。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpError {
    pub code: String,
    pub message: String,
}

impl McpError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new("INVALID_PARAMS", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("NOT_FOUND", message)
    }

    pub fn path_denied(message: impl Into<String>) -> Self {
        Self::new("PATH_DENIED", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new("CONFLICT", message)
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new("VALIDATION", message)
    }

    pub fn read_only(message: impl Into<String>) -> Self {
        Self::new("READ_ONLY", message)
    }

    pub fn to_json(&self) -> world_core::Json {
        world_core::Json::object(vec![
            ("code", world_core::Json::from(self.code.clone())),
            ("message", world_core::Json::from(self.message.clone())),
        ])
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for McpError {}

impl From<std::io::Error> for McpError {
    fn from(err: std::io::Error) -> Self {
        Self::new("IO", err.to_string())
    }
}

pub use audit::{AuditEntry, AuditLog};
pub use server::McpServer;
pub use tools::ToolRouter;
pub use transport::{HttpConfig, HttpTransport, RequestContext, StdioTransport, Transport};
pub use workspace::Workspace;

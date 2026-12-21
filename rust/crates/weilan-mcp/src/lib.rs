//! 微澜 作者侧独立 MCP Server（M6 落地）。
//!
//! M0 仅建立 workspace 空壳与公开 crate 名；具体实现留待对应里程碑。
#![forbid(unsafe_code)]

/// 供 M0 workspace 冒烟测试引用的 crate 标识。
pub const CRATE_NAME: &str = "weilan-mcp";

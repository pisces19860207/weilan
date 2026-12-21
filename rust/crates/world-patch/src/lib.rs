//! world-patch：变量注册表、Patch 校验/预览/应用与 `commit_turn` 单事务提交。
//!
//! 世界模型是唯一事实权威：`<world_effects>` / Patch 只是提议，必须经同一校验器校验后由
//! `commit_turn` 单事务提交；零第三方依赖；`#![forbid(unsafe_code)]`。
#![forbid(unsafe_code)]

pub mod commit;
pub mod error;
pub mod patch;
pub mod registry;

/// 供 M0 workspace 冒烟测试引用的 crate 标识。
pub const CRATE_NAME: &str = "world-patch";

pub use commit::{CommitResult, commit_turn, commit_turn_with_registry};
pub use error::PatchError;
pub use patch::{
    ApplyResult, DiffEntry, LintIssue, LintReport, Patch, PatchPreview, apply_ops_to_state,
    apply_patch, apply_patch_with_registry, lint_patch, lint_patch_with_registry, preview_patch,
    preview_patch_with_registry,
};
pub use registry::{STAGES, Target, ValueKind, VariableRegistry, parse_pointer};

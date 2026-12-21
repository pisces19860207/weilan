# 微澜 FFI 调用面与错误模型（手写边界，M0 冻结草案）

> 状态：**M0 冻结**（2026-12-21）。依据 `docs/微澜-设计稿-v1.70.md` §15.3 与 `docs/ADR-0001-手写FFI边界.md`。
> Rust 草案源码：`rust/crates/world-ffi/src/lib.rs`。
> **不引入 UniFFI / uniffi-rs / uniffi-bindgen**：避免额外依赖、宏生成链与许可证负担。
> M0 不生成 Android 绑定；M5 接入 Compose 时手写 C ABI / JNI 薄桥，并保持下列类型名与错误枚举不变。

## 1. 冻结原则

1. 世界模型是唯一事实权威；UI 不直连 SQLite，LLM 不直接写状态。
2. 错误只返回简短提示与稳定错误码，不把内部路径、密钥、堆栈透给 UI。
3. 事件按 `event_id` 去重、按 `created_at` 排序；切换世界后 `epoch` 递增，旧 `epoch` 响应丢弃。
4. 如确需变更下列名称或枚举变体，必须先在设计稿新增版本并说明迁移，不能在 M1+ 静默改名。

## 2. 核心句柄

| 类型 | 字段 | 说明 |
|---|---|---|
| `SessionHandle` | `session_id: String`、`world_id: String`、`epoch: u64` | 会话句柄；世界切换或分支切换时 `epoch` 递增 |

## 3. 错误枚举 `FfiError`（冻结）

| 变体 | 载荷 | `error_code()` | UI 提示（`user_message()`） |
|---|---|---|---|
| `Validation` | `ErrorDetail { code, message, path }` | `VALIDATION` | 输入校验失败，请检查后重试 |
| `NotFound` | `String` | `NOT_FOUND` | 请求的对象不存在，可能已被移除 |
| `Conflict` | `String` | `CONFLICT` | 状态已变化，请刷新后重试 |
| `EpochMismatch` | `{ expected: u64, actual: u64 }` | `EPOCH_MISMATCH` | 世界已切换，旧响应已丢弃 |
| `Busy` | 无 | `BUSY` | 当前会话已有生成在进行中 |
| `Cancelled` | 无 | `CANCELLED` | 操作已取消 |
| `BudgetExceeded` | `{ kind: String, limit: u64 }` | `BUDGET_EXCEEDED` | 超出当前预算限制 |
| `UnsupportedFormat` | `{ kind: String, reason: String }` | `UNSUPPORTED_FORMAT` | 暂不支持该格式 |
| `Io` | `String` | `IO` | 本地存储读写失败 |

`ErrorDetail.path` 只允许用于本地诊断/日志定位，不得直接展示为含绝对路径的提示；`FfiError::to_string()` 恒返回 `user_message()`。

## 4. 事件与导入报告类型

### 4.1 `FfiSystemEvent`

| 字段 | 类型 | 说明 |
|---|---|---|
| `event_id` | `String` | 事件唯一 ID；UI 去重键 |
| `system_id` | `String` | 产出该事件的世界模型系统 ID |
| `world_id` | `String` | 世界 ID |
| `epoch` | `u64` | 所属世界 epoch |
| `event_type` | `String` | 事件类型（如系统结算/任务更新/区域事件） |
| `title` | `String` | 系统挂件展示标题 |
| `created_at` | `String` | ISO-8601 时间，排序依据 |
| `dedupe_key` | `Option<String>` | 去重辅助键 |
| `visibility` | `String` | `player` / `private` 等可见性 |

> 系统挂件按 `event_id` 去重；挂件弹出/收回只改 UI，不触发状态写入。

### 4.2 `FfiImportWarning` / `FfiImportReport`

| 类型 | 字段 | 说明 |
|---|---|---|
| `FfiImportWarning` | `code: String`、`field: String`、`message: String`、`ignored: bool` | 每条 warning 必须有稳定 code 与可读解释 |
| `FfiImportReport` | `card_id: String`、`kind: String`、`warnings: Vec<FfiImportWarning>`、`extracted_entities: u32`、`lore_count: u32`、`requires_confirm: bool` | 导入结果与报告 |

## 5. 与后续里程碑的衔接

- M5 通过手写 FFI 薄桥暴露的方法名以设计稿 §15.3 为准：会话创建/切换、回合开始、候选生成与提交、消息与分支、世界书挂载、导入、连接档案、提示词档案、主题包、备份导出等。
- M0 只冻结类型形状与错误枚举；方法签名在 M5 接入时如与 §15.3 有差异，先修订设计稿或 ADR，再改代码。手写桥的职责保持薄：只做序列化/反序列化、错误映射与事件转发，业务判断仍在 Rust 内核。
- M0 验证：`cargo test -p world-ffi` 覆盖错误码非空与 `user_message()` 不泄露内部路径/密钥。
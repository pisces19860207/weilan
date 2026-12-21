# ADR-0003 · 系统 SQLite 薄 FFI（B 路线：不引第三方 crate，动态加载系统库）

- 日期：2026-12-21
- 状态：**生效**（用户当面拍板 B 路线：持久层用系统 SQLite，通过手写 C ABI 动态调用；不引第三方 crate）
- 影响范围：`rust/crates/world-store/`、`rust/Cargo.lock`、`docs/制度总账.md`（T-29 豁免口径）、`.github/workflows/ci.yml`、`docs/M1交付.md`
- 关联：[`ADR-0002-全自研零第三方依赖.md`](ADR-0002-全自研零第三方依赖.md)、[`ADR-0001-手写FFI边界.md`](ADR-0001-手写FFI边界.md)

## 背景

M1 需要 `content.db`（内容包）+ `save_<id>.db`（动态存档）的持久层。两条路线：

- **A. 自研存储**：不引系统库，完全自研文件/事务/快照。用户判断 A 还不成熟、怕问题多，否决。
- **B. 系统 SQLite 薄 FFI**：不引任何第三方 crate，但允许 `world-store` 通过手写 C ABI 动态调用系统 SQLite。SQLite 属公有领域，成熟且许可证风险低；用户拍板采用 B。

本 ADR 记录 B 路线边界，避免与 ADR-0002「全自研零第三方」冲突，也避免后续误以为仓库已引入 SQLite crate。

## 决定

1. **只放开 `world-store` 的 unsafe**：其余 crate 保持 `#![forbid(unsafe_code)]`；`world-store` 改为 crate 级 `#![deny(unsafe_op_in_unsafe_fn)]`，`unsafe` 只允许集中在两个独立模块：
   - `src/sqlite_loader.rs`：动态库加载/符号解析（`LoadLibraryW` + `GetProcAddress` / `dlopen` + `dlsym`）；
   - `src/sqlite_ffi.rs`：最小 C ABI 声明、函数指针表、`Connection` / `Statement` 安全包装。
   其余模块文件顶部仍写 `#![forbid(unsafe_code)]`。
2. **不引第三方 crate**：`Cargo.toml` 与 `Cargo.lock` 不出现 `rusqlite` / `sqlx` / `libsqlite3-sys` / `libc` / `tempfile` / `serde` / `serde_json` / `regex` / `sha2` / `base64` / `png` 等；`Cargo.lock` 只含 workspace 本地包（`cargo_lock_has_no_third_party_dependencies` 门禁继续生效）。
3. **不在 Cargo 里声明 sqlite 链接依赖**：运行时动态加载系统库，候选顺序：
   - **Windows**：`LoadLibraryW("winsqlite3.dll")` + `GetProcAddress`（本机实测 `C:\Windows\System32\winsqlite3.dll` 为 SQLite **3.53.4**，支持 WAL 与 `VACUUM INTO`）；
   - **Linux / CI**：`dlopen("libsqlite3.so.0")` → `"libsqlite3.so"` + `dlsym`；
   - **Android**：预留 `dlopen("libsqlite.so")` / `"libsqlite3.so"` 分支，**M1 不声称已在真机验证（待验证）**；
   - **macOS（未列入 M1 验收）**：候选 `libsqlite3.dylib`；
   - 环境变量 **`WEILAN_SQLITE_LIB`** 可覆盖库路径（覆盖时只尝试该路径）；
   - 找不到库或缺少符号：返回 `StoreError::Io`（明确错误，不 panic、不崩溃；`Display` 只给安全提示，诊断细节经 `detail()` 仅用于日志/CLI 诊断）。
4. **自写最小 C ABI 声明**（够用即可，不封装完整 SQLite API）：`sqlite3_open_v2`、`sqlite3_close_v2`、`sqlite3_errmsg`、`sqlite3_busy_timeout`、`sqlite3_exec`、`sqlite3_prepare_v2`、`sqlite3_finalize`、`sqlite3_reset`、`sqlite3_clear_bindings`、`sqlite3_bind_null` / `bind_int64` / `bind_double` / `bind_text` / `bind_blob`、`sqlite3_step`、`sqlite3_column_count` / `column_type` / `column_int64` / `column_double` / `column_text` / `column_blob` / `column_bytes`、`sqlite3_changes`、`sqlite3_last_insert_rowid`、`sqlite3_libversion`、`sqlite3_free`。
5. **不向外部暴露裸 SQL / 裸数据库句柄**：`Connection` / `Statement` 只在 `world-store` 内部使用；对外公开的是 `Store` / `ContentStore` / `SaveStore` / `Tx` / `Migration` / `CascadeDeletePlan` 与相应类型化方法。
6. **连接与事务约定**：每个连接打开后执行 `PRAGMA foreign_keys=ON`、`PRAGMA journal_mode=WAL`、`PRAGMA synchronous=FULL`、`PRAGMA busy_timeout=5000`；写事务一律 `BEGIN IMMEDIATE`；`Tx` 未 `commit` 即 `Drop` 时自动 `ROLLBACK`。`Drop` 时仍有活动事务同样回滚（SQLite `close_v2` 本身也会回滚未提交事务，双保险）。
7. **快照与回滚**：快照用 `VACUUM INTO <snapshots/…/snap_<id>.db>` 生成独立库文件；回滚时关闭连接 → 以快照副本替换 `save_<id>.db` → 删除 `-wal` / `-shm` → 重新打开并复核状态；中途失败保留/恢复原库，不留半写状态。
8. **错误语义**：`StoreError` 只映射到设计稿 15.3 冻结语义中的 `Validation` / `NotFound` / `Conflict` / `Io`；`Display` 只返回简短中文提示，不包含内部路径或 SQL。

## T-29 豁免口径（系统库 ≠ 第三方 crate）

- T-29 约束的是 **Rust 依赖树（Cargo.lock）与 crates.io / git 第三方 crate**。系统 SQLite 属于操作系统/发行版提供的**平台库**，由运行时动态加载，不进入 Cargo 依赖树，也不引入 C 代码进仓库。
- Linux CI 的 `sudo apt-get update && sudo apt-get install -y libsqlite3-dev sqlite3` 是安装**系统库/诊断工具**（不属于第三方 crate，也不写入 Cargo 清单）；`libsqlite3-dev` 只用于确保运行时 `.so` 存在，Rust 侧仍通过 `dlopen` 动态加载。
- 平台官方框架与 GitHub Actions 仍按既有 T-29 口径豁免；本次不扩大豁免到任何其他第三方库。

## 三端现状

| 平台 | 加载方式 | 状态 | 证据 |
|---|---|---|---|
| Windows（本机） | `LoadLibraryW("winsqlite3.dll")` | **实测**（SQLite 3.53.4；WAL、`VACUUM INTO`、事务回滚、快照恢复由 `cargo test` 与 CLI 实跑覆盖） | `docs/M1交付.md` 验收读数 |
| Ubuntu（GitHub Actions `rust` job） | `dlopen("libsqlite3.so.0")` / `"libsqlite3.so"` | **CI 实测通过**（2026-12-21，run 50831014948，commit `7c8b2d1`）：系统 SQLite **3.46.1**，`weilan-cli sqlite-version` → `{"loaded_from":"libsqlite3.so.0","version":"3.46.1"}`；Rust job 全步骤 success | `docs/M1交付.md` 第 9 节 |
| Android | 预留 `dlopen("libsqlite.so")` | **待验证**（M1 无 Android UI，不在真机验证；代码保留分支，不声称通过） | 仅编译期分支，未实跑 |

## 回滚与后续

- 若系统库加载策略需调整（例如更换候选名或改用其他系统库），只需改 `sqlite_loader.rs` 的候选列表与本文档，不影响存储层事务/快照语义。
- 若未来确需引入 crate 版 SQLite（如 `rusqlite`），必须先停下向用户申请并更新 ADR-0002 / ADR-0003 / 制度总账，禁止先引入后补票。
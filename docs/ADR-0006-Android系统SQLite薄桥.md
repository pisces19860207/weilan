# ADR-0006 · Android 系统 SQLite 薄桥（`SQLiteDatabase` ↔ 内核 SQLite C ABI）

- 日期：2026-12-22
- 状态：**生效（2026-12-22 真机核心链路已验证）**（替代 ADR-0003 中“Android 预留 dlopen libsqlite.so”的未验证分支）
- 影响范围：`rust/crates/world-store/src/sqlite_loader.rs`、`rust/crates/world-ffi/src/android_sqlite.rs`、`app/src/main/java/com/weilan/kernel/AndroidSqliteBridge.kt`
- 关联：[ADR-0003-系统SQLite薄FFI.md](ADR-0003-系统SQLite薄FFI.md)、[ADR-0005-手写FFI薄桥unsafe边界.md](ADR-0005-手写FFI薄桥unsafe边界.md)

## 背景

M1 的 `world-store` 在 Windows/Linux 通过动态加载系统 SQLite 库运行（ADR-0003 B 路线）；Android 分支预写 `dlopen("libsqlite.so")`，但 M1 未在真机验证。M5 在 Android 17 真机（PGT-AN10）首次启动时复现：App 进程无法 `dlopen` 平台私有 `/system/lib64/libsqlite.so`（targetSdk 24+ 链接命名空间限制），`world-store` 返回 `StoreError::Io`，FFI 显示“本地存储读写失败”。

不引入第三方 SQLite crate，也不把 C 源码 vendoring 进仓库；Android 官方框架自带的 `android.database.sqlite.SQLiteDatabase` 就是系统 SQLite。因此增加一层**进程内 C ABI 垫片**：

1. `world-store` 在 Android 候选库名改为 `@self`（哨兵），`open("@self")` 返回空句柄，`symbol` 用 `dlsym(RTLD_DEFAULT, name)` 查本进程已导出符号；`close` 对空句柄不调用 `dlclose`。Windows/Linux/macOS 路径不变。
2. `world-ffi` 的 `android_sqlite.rs`（仅 `target_os = "android"` 编译）导出 world-store 需要的 26 个 `sqlite3_*` C ABI 符号；内部把调用转给同一线程 JNIEnv 下的 Kotlin `com.weilan.kernel.AndroidSqliteBridge`。
3. `AndroidSqliteBridge` 用 Android 官方 `SQLiteDatabase` 执行 SQL：
   - 打开：`openDatabase(OPEN_READWRITE | CREATE_IF_NECESSARY)`，尝试 `enableWriteAheadLogging()` 与 `setForeignKeyConstraintsEnabled(true)`；
   - 批量 SQL：按分号拆分（跳过引号/注释内分号）；
   - 分类执行：`INSERT/UPDATE/DELETE/REPLACE` 用 `SQLiteStatement.executeUpdateDelete()` 取 `changes`；DDL/`PRAGMA` 用 `execSQL`（返回行时回退 `rawQuery`）；`SELECT/WITH/EXPLAIN` 用 `rawQuery` 读结果集并序列化为 JSON；
   - 事务：`BEGIN`/`COMMIT`/`ROLLBACK` 映射到 `beginTransactionNonExclusive` / `setTransactionSuccessful + endTransaction` / `endTransaction`；
   - 错误：返回 `{"ok":false,"code":rc,"message":"..."}`，约束错误映射 `SQLITE_CONSTRAINT=19`，锁冲突映射 `5`，其余 `1`；不返回数据库绝对路径。
4. Rust 垫片：
   - `prepare` 只记录 SQL 与绑定；`bind_*` 存值；`step` 首次执行时把 `?` 替换为转义后的字面量（跳过字符串内 `?`），经 Kotlin 执行后缓存结果行；
   - 列读取按 JSON 值还原 `column_type/int64/double/text/bytes`；`changes()` 更新每次执行的变更数；`errmsg` 保存在连接状态内；
   - 生命周期：`finalize`/`close_v2` 释放 Box；连接关闭时若事务未结束，Kotlin 侧回滚。
5. 约束：
   - 该桥只存在于 `world-ffi` Android 编译，不改变桌面/CI 的 SQLite 运行时路径；
   - 不向 UI 暴露 SQL/句柄；Kotlin 只作为 Rust 内核 SQLite ABI 的平台实现被调用；
   - 仍是 `#![deny(unsafe_code)]` 的 crate，unsafe 只允许 `jni.rs`/`android_sqlite.rs` 两模块（ADR-0005）。

## 验证状态

- 代码已交叉编译通过 `aarch64-linux-android`，导出符号 `sqlite3_open_v2` / `sqlite3_prepare_v2` 等可见。
- 真机（Honor PGT-AN10 / Android 17）首启确认「本地存储读写失败」消失；会话/Persona/连接档案持久化、重启恢复、导入角色卡、候选提交、检查点、分支复制（`VACUUM INTO`）与整包备份生成均通过，证明 `SQLiteDatabase` 桥可承接内核读写与 `VACUUM INTO`。详见 `docs/M5交付.md`。
- 仍未覆盖：真实云端 HTTPS 长测、备份文件恢复选择器、世界卡探索 10 分钟；`bind_blob`/`column_blob`（world-store 当前未使用）未真机触发。若 `VACUUM INTO` 在其它机型受限，分支复制会报明确错误，需改为文件复制方案并记录。
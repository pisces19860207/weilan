# ADR-0005 · 手写 FFI 薄桥与 `world-ffi` 的 unsafe 边界

- 日期：2026-12-22
- 状态：**生效**（M5-UI 交付；用户派工单明确要求手写 JNI/C ABI，不引 UniFFI）
- 影响范围：`rust/crates/world-ffi/`、`app/src/main/java/com/weilan/kernel/NativeBridge.kt`、`docs/制度总账.md`
- 关联：[ADR-0001-手写FFI边界.md](ADR-0001-手写FFI边界.md)、[ADR-0002-全自研零第三方依赖.md](ADR-0002-全自研零第三方依赖.md)、[ADR-0006-Android系统SQLite薄桥.md](ADR-0006-Android系统SQLite薄桥.md)

## 背景

M0 的 `world-ffi` 只冻结了 `FFI_CONTRACT_VERSION = "m0-v1"`、`FfiError` 九种变体与错误码/短提示，尚未生成 Android 绑定。M5 需要在不引入 UniFFI、不引第三方绑定生成器的前提下，让 Kotlin Compose 客户端调用 Rust 内核。

## 决定

1. **手写 C ABI + JNI 薄桥**：
   - C ABI：`weilan_ffi_call_json(root, method, request_json) -> envelope_json`、`weilan_ffi_string_free`、`weilan_ffi_version`；
   - JNI：`Java_com_weilan_kernel_NativeBridge_nativeCall(rootDir, method, requestJson)`、`nativeVersion()`；
   - `crate-type = ["rlib", "cdylib"]`：保留 `rlib` 供 Rust 单测与 C ABI 测试，`cdylib` 产出 Android `libworld_ffi.so`。
2. **unsafe 只在薄桥模块**：
   - `world-ffi` crate 根 `#![deny(unsafe_code)]`；仅 `mod jni`（与 Android 专用 `mod android_sqlite`）标注 `#[allow(unsafe_code)]` 并使用 `#![deny(unsafe_op_in_unsafe_fn)]`；
   - 业务裁决、存储、规则、模拟全部在 `world-*` 内核 crate，由 `engine.rs` 安全 Rust 调用；
   - 其余业务 crate 保持 `#![forbid(unsafe_code)]`（`world-store` 既有 SQLite 薄 FFI 例外，见 ADR-0003）。
3. **JNI 只做转发**：
   - 字符串/JSON 编解码、错误 envelope 映射（保持 M0 的 9 个 `FfiError` 变体、错误码与脱敏短提示不变）、`catch_unwind` 防 panic 跨 FFI；
   - JNI 函数表索引固定且写死（`NewStringUTF=167`、`GetStringUTFChars=169`、`ReleaseStringUTFChars=170` 等），不依赖绑定生成器；
   - 当前线程 `JNIEnv` 只在线程局部保存于一次 `nativeCall` 生命周期内，Android SQLite 垫片使用同一线程环境，不跨线程保存 `JNIEnv`。
4. **不暴露裸句柄/裸 SQL/密钥/绝对路径**：
   - 请求/响应均为 JSON；`session_id`/`world_id`/`card_id` 等为稳定业务 ID；
   - 错误响应只给安全短提示与稳定错误码；`Validation` 的 `detail_code/detail_message` 为内核校验细节（不含密钥或主机绝对路径）；
   - 数据库与 SQL 仅存在于 Rust `world-store`，Kotlin 只通过 FFI 方法调用；Android SQLite 垫片只转发 SQL 给内核发起的调用，不向 UI 暴露接口。
5. **epoch 隔离与写结果**：
   - 所有写方法返回 `world_id + epoch + rev`（或对应资源结果）；`switch_world`/分支产生新 epoch，请求里携带旧 epoch 返回 `EPOCH_MISMATCH`；
   - 切换世界时 UI 取消在途 HTTP 请求、丢弃旧草稿/候选；候选生成不写世界状态，`commit_turn` 是唯一玩家回合写入口。
6. **构建**：
   - Gradle 任务 `cargoBuildAndroid` 用 NDK 27 clang 交叉编译 `aarch64-linux-android` release，`syncNativeLib` 复制 `.so` 到 `build/generated/jniLibs/arm64-v8a`；
   - `RUSTFLAGS` 固定 `-Wl,-z,max-page-size=16384 -Wl,-z,common-page-size=16384`（Android 15+ 16KB 页对齐）；`.so` 不提交进仓库。
7. **错误与取消**：
   - 断线/超时/401/429 由 Kotlin HTTPS 传输层映射为 `ChatResult.errorCode`，不伪造 AI 回复、不静默降级到 `http://`；
   - 取消生成只标记取消并通知内核；HTTP 层检查取消标志，失败保留草稿供重试，不写世界状态。

## 边界清单

| 位置 | 允许的 unsafe | 禁止 |
| --- | --- | --- |
| `world-ffi/src/jni.rs` | JNI 函数表调用、C 字符串/`CString::into_raw`、`catch_unwind` | 业务裁决、直接写 SQLite/文件、返回密钥或绝对路径 |
| `world-ffi/src/android_sqlite.rs`（仅 Android） | 导出 SQLite C ABI 符号，转发给 Kotlin `AndroidSqliteBridge` | 绕过 `world-store` 类型化接口、向 UI 暴露裸 SQL/句柄 |
| `world-ffi/src/engine.rs` | 无 `unsafe` | 引入第二份世界状态、绕过 `world-patch`/store 事务 |
| 其他 `world-*` crate | 无（`world-store` 按 ADR-0003 例外） | 扩散 `unsafe` |
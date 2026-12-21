# ADR-0001 · 去掉 UniFFI，改用自维护的手写 FFI 边界

- 日期：2026-12-21
- 状态：**生效**（用户当面拍板，优先级高于设计稿 v1.70 §15.2/§15.3 中的 UniFFI 方案）
- 影响范围：`world-ffi`、Android 接入计划、§15.2/§15.3 的 FFI 表述、M5 里程碑

## 背景

设计稿 v1.70 原定 Rust 内核通过 UniFFI 暴露给 Kotlin / Jetpack Compose。用户明确要求：

> 不引入 UniFFI，依赖太多、许可证也是个大麻烦。

UniFFI 会带来额外的绑定生成器/宏依赖链和许可证审查成本，且把 Rust/Kotlin 两侧的接口生成权交给第三方工具，与本项目「依赖尽量少、许可证可控、接口自己掌握」的方向不一致。

## 决定

1. **不引入 UniFFI**（`uniffi`、`uniffi-bindgen` 及其派生宏均不入依赖树）。
2. Rust 内核仍为唯一事实权威；Android Kotlin 通过**自维护的手写 FFI 薄桥**调用 Rust。
3. 薄桥只做三件事：序列化/反序列化、错误映射、事件转发；不承载业务逻辑，不碰 SQLite。
4. 具体承载在 M5 前用最小原型验证，二选一或并用：
   - **C ABI + UTF-8 JSON**：Rust 编译 `cdylib`，导出少量稳定 `extern "C"` 函数（如 call/free/version），请求与响应走 JSON；
   - **JNI 薄桥**：Kotlin `external fun` + Rust 侧薄封装，仍复用同一套契约类型与 JSON 编码。
5. **M0 的交付物相应改为「手写 FFI 类型草案与错误枚举冻结」**：类型名、字段、`FfiError` 变体与 `error_code()` 保持 §15.3 口径，不因去掉 UniFFI 而改名。
6. 不引入第三方绑定生成器；若未来确需引入小依赖，按 T-10/T-24 先做来源、许可证与必要性审查。

## 影响与边界

- **设计稿 v1.70 原文保留不动**（避免改写已发布结论）；本 ADR 作为补遗覆盖其中 UniFFI 表述。
- `world-ffi` 在 M0 只保留纯 Rust 类型与错误映射，不添加任何外部依赖；`Cargo.toml` 不列 UniFFI。
- M5 在接 Compose 前先验证：调用、错误传播、事件去重、`epoch` 隔离、字符串内存释放（无泄漏/无悬垂）；验证记录写入 M5 交付。
- 许可证仍按制度总账 T-14/T-24 管理：新增依赖先记录来源、许可证、核对日期。

## 验收

- 仓库内不再出现作为依赖或实现方案的 UniFFI 引用（历史设计稿与变更记录中的历史说明除外）。
- `spec/ffi/ffi-surface.v1.md`、`rust/crates/world-ffi/src/lib.rs`、`docs/设计稿索引.md` 均与本 ADR 一致。
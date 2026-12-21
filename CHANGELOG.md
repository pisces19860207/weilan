## 2026-12-21

- 初始化微澜仓库：按主仓证道（zhengdao）的纪律建立 `AGENTS.md`、`docs/工作纪律.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`docs/在飞.md`、`docs/设计稿索引.md` 与 `tools/preflight.py`、`tools/hooks/pre-commit`。
- 设计基线：微澜设计稿 v1.70（SillyTavern 生态对齐与简化边界）。

## 2026-12-21 · CI 骨架

- 新增 `.github/workflows/ci.yml`：`discipline` job（纪律与仓库卫生）、`rust` job（检测到 `rust/Cargo.toml` 后激活）、`android` job（检测到 `gradlew` 后激活）；未建立工程时打印原因并明确跳过，不伪造结果。
- 新增 `tools/ci_checks.py`：关键文件、禁止入库文件、秘密扫描、Python/shell 语法、JSON、workflow 形状、Markdown 本地链接、大文件检查。
- 新增 `docs/CI.md`：工作流说明、门禁口径与 Action 版本来源（核对日期 2026-12-21）。
- 新增 `.github/dependabot.yml`：每周检查 `github-actions` 更新。
- 同步更新 `AGENTS.md`、`README.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`tools/README.md`。

## 2026-12-21 · M0 规格冻结

- 复制设计稿 v1.70 到 `docs/微澜-设计稿-v1.70.md`（SHA-256 `F42F077247021A180B74B094AB16A1EE41CEB2FD8F21D49085BC993EC4315173`），更新 `docs/设计稿索引.md` 本地路径与 M0 状态。
- 新增 `spec/schema/` 全部 16 份 JSON Schema（设计稿要求 15 份 + `prompt-profile.v1.json` 补充）。 
- 新增 `spec/fixtures/`：18 个 Schema 夹具、`manifest.json`、ST V2 角色卡、DOT 示例与兼容世界书夹具。
- 新增自维护 Draft 2020-12 子集校验器（`world-core`），替代会拉入 `getrandom`/`parking_lot` 的 `jsonschema` crate；当前 registry 依赖缩减为 serde/serde_json/regex 及其轻量传递依赖，全部为宽松许可证（MIT/Apache-2.0/Unlicense/Unicode-3.0 声明，`cargo metadata` 核对）。
- 按用户 2026-12-21 拍板新增 `docs/ADR-0001-手写FFI边界.md`：**不引入 UniFFI**，改用自维护的手写 C ABI / JNI 薄桥；`world-ffi` 保留冻结类型与错误枚举，无外部依赖；新增 `spec/ffi/ffi-surface.v1.md`。
- 建立 `rust/` workspace（12 crate + 2 bin）：`world-core` 校验器、`world-card` ST V2 最小映射与 DOT 预览、`world-lore` 兼容映射报告、`world-ffi` 错误模型、`weilan-cli validate-fixtures`、其余 crate 占位。
- 新增 `spec/reports/m0-import-report.md`：18 个 Schema 夹具 PASS、3 个导入夹具、未解释 warning = 0。
- CI Rust job 增加 `weilan-cli validate-fixtures` 与报告未过期检查；新增 `docs/M0规格冻结.md`；同步 `README.md`、`docs/CI.md`、`docs/制度总账.md`、`docs/在飞.md`。

## 2026-12-21 · 账本一致性门禁

- 新增 `tools/check_ledger.py`：制度总账编号/状态/复核周期/引用可达检查，在飞表格式/日期/状态/租约范围检查，`--selftest` 八例正负例。
- CI `discipline` job 增加账本门禁（先 `--selftest` 再实检）。
- 制度总账修正 T-24 的主仓引用写法，新增 T-27（账本一致性门禁，共 27 条）。
- 同步更新 `AGENTS.md`、`README.md`、`docs/CI.md`、`docs/开工纪律.md`、`tools/README.md`、`tools/preflight.py`、`tools/ci_checks.py`。

## 2026-12-21 · M0 全自研零第三方依赖

- 按用户拍板「还有一个就是全自研，不引入第三方」新增 `docs/ADR-0002-全自研零第三方依赖.md`：Rust 内核与规格层只用 Rust std 与 workspace 路径包。
- 新增 `world-core/src/json.rs`：自研 JSON 解析/序列化（支持 `\uXXXX` 与代理对，对象键用 `BTreeMap` 保证确定性输出），移除 serde/serde_json。
- `world-core` 改为自研 Draft 2020-12 子集校验与 pattern 匹配（显式覆盖 5 类冻结模式）、`uri`/`date-time` 格式校验；未知关键字/format/pattern 显式报错。
- `world-card`、`world-lore`、`weilan-cli` 改用 `world_core::Json`；清空 `rust/Cargo.toml` 第三方依赖；`rust/Cargo.lock` 只剩 14 个本地 workspace 包。
- 新增门禁单测 `cargo_lock_has_no_third_party_dependencies`；单测从 7 个增至 12 个；M0 导入报告字节内容不变。
- 制度总账新增 T-29；同步更新 `docs/M0规格冻结.md`、`docs/设计稿索引.md`、`docs/CI.md`、`README.md`、`AGENTS.md`、`docs/在飞.md`。
- 用户确认平台官方框架豁免：Kotlin/Jetpack Compose 与 GitHub Actions 不纳入零第三方限制；更新 ADR-0002、`docs/M0规格冻结.md` 与 T-29。
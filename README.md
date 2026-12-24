# 微澜 Weilan

[![CI](https://github.com/pisces19860207/weilan/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/pisces19860207/weilan/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/pisces19860207/weilan?label=release)](https://github.com/pisces19860207/weilan/releases)

Android 独立互动叙事 App：**微澜内核（ZG Kernel，Rust 世界模型内核，唯一事实权威）＋ Kotlin / Jetpack Compose UI ＋ 类酒馆生态兼容层**。

> 内核命名：中文名 **微澜内核**，英文名 **ZG Kernel**，中文简称 **ZG 内核**；代码落点 `world-core`（最纯内核为 `state / rng / sha256 / json` 的确定性状态底座，暂不重命名 crate）。

**下载**：官方安装包在 [Releases](https://github.com/pisces19860207/weilan/releases)（`weilan-vX.Y.Z-arm64-v8a.apk` + `SHA256SUMS`，`arm64-v8a`，Android 9 / API 28 起）。免费下载、安装、运行用于个人非商业使用，见 [`LICENSE`](LICENSE) §二.4；从源码自行构建不在许可范围内。

- 唯一游玩形态：**一个聊天框的角色扮演**；角色卡、多角色群聊、Persona、多本世界书、可选世界卡都是同一聊天框的挂载能力。
- 世界模型负责世界状态、时间、事件、NPC 自治、系统结算、回复草稿/提交、分支与随机数；LLM 只叙事、只提议。
- **无网络或无可达 LLM 后端不能游玩**；LLM 失败保持状态并提示重试，绝不伪造 AI 回复。
- v1 的 LLM 接入只做 **OpenAI 兼容 Chat Completions**。

## 当前状态

| 项 | 状态 |
|---|---|
| 架构与产品规范 | 设计稿 **v1.71** 已定稿（2026-12-22；v1.70 原文未动）；**v1.72 草案**在其上新增 §11.67 局部体感小核 `world-sim::body_reflex`（8 组 × 8 LIF = 64、9 个读数）、§11.68 体感参数个体化（有符号 `pain_arousal_gain`，设定优先、不纠正不钳制）、§11.69 世界书三层接管；见 [`docs/设计稿索引.md`](docs/设计稿索引.md)；FFI 按 [ADR-0001](docs/ADR-0001-手写FFI边界.md) 不引入 UniFFI；Rust 内核按 [ADR-0002](docs/ADR-0002-全自研零第三方依赖.md) 全自研零第三方依赖；核心角色神经小核心按 [ADR-0004](docs/ADR-0004-核心角色分层神经小核心.md) 分 `1/64/128/256` 四档 |
| 代码 | **M0 规格冻结已交付**（2026-12-21）：16 份 JSON Schema、18 个 Schema 夹具 + 3 个导入夹具、手写 FFI 类型草案、零第三方依赖的 Rust workspace 校验闭环；见 [`docs/M0规格冻结.md`](docs/M0规格冻结.md)。**M1 持久层 + 导入已交付**（2026-12-21）：`world-core` / `world-store` / `world-card` / `world-lore` 最小闭环，持久层走系统 SQLite 薄 FFI（[ADR-0003](docs/ADR-0003-系统SQLite薄FFI.md)），零第三方 crate；见 [`docs/M1交付.md`](docs/M1交付.md)。**M2 人物与关系已交付**（2026-12-21）：`world-character` 实现 EntityCard / AnchorProfile 七维 + 15 个 L1 标签 / Preferences / Persona 与不可变快照 / 基础喜欢值双线公式与双向匹配 / RelationshipTrack 状态机；`world-store` 扩展 Persona 库与存档快照 v2；见 [`docs/M2交付.md`](docs/M2交付.md)。**M4 叙事与候选提交已交付**（2026-12-21）：`world-narrate` 固定核心 + 4 可选槽位提示词装配与确定性预算/压缩最小闭环、OpenAI 兼容 Chat（HTTP 传输抽象，本地 `http://` 已验，`https://` 返回 `UnsupportedScheme` 待平台传输层）、候选草稿/Swipe/Continue/Impersonate、`<world_effects>` 解析；`world-patch` 变量注册表/校验/预览/apply 与 `commit_turn` 单事务提交；`world-store` v3 持久化；**M3 世界推演已交付**（2026-12-22）：`world-sim` 混合世界模型运行时（RateField 全量背景 + 稀疏 LIF SNN 焦点 + SnnRanker + FocusScheduler + 自主 tick/离线补算 + 可序列化持久化，不提供低端关闭 SNN 降级）；`world-rules` 现实通用规则/NPC 自治/系统实体结算/生理/关系桥接/感知隔离/`science` 基础科学最小底座；`world-store` v4（`sim_state`、`system_events` dedupe）；`weilan-cli sim-smoke`；核心角色分层小核心（Simple=1 / Small=64 / Medium=128 / Large=256，默认 Large=256，`core` 兼容 Large）已追加交付：`CoreNeuronConfig`/`CoreNeuron`/`CoreReadout`、只读偏置与粗标签、离线有界补算、旧 `sim_state` 兼容；见 [`docs/M3交付.md`](docs/M3交付.md)。**M5 Android UI 已交付（真机核心链路已验证，2026-12-22）**：Jetpack Compose「日光纸」客户端（四底栏「故事 / 世界 / 库 / 设置」＋全屏阅读页、库四段高频微调、设置分组）＋手写 C ABI/JNI 薄桥（[ADR-0005](docs/ADR-0005-手写FFI薄桥unsafe边界.md)）＋ Android `SQLiteDatabase` 薄桥（[ADR-0006](docs/ADR-0006-Android系统SQLite薄桥.md)）＋ `world-theme` 最小实现 ＋ 16KB 页对齐 CI；真机验证 SQLite 桥、角色卡导入/故事、Mock LLM 候选提交、分支/检查点、备份生成；未验证真实云端 HTTPS、备份恢复选择器与世界卡 10 分钟长测；见 [`docs/M5交付.md`](docs/M5交付.md)、[`docs/代码结构.md`](docs/代码结构.md)。**M6 作者侧工具链已交付（2026-12-22）**：`weilan-mcp`（JSON-RPC 2.0 / MCP 协议面、38 个工具、13 条只读规格资源、独立作者工作区路径白名单与 `audit/audit.jsonl`）＋ `weilan-mcp-bin`（默认 stdio、回环 HTTP、显式开启的局域网 HTTP、`--headless` 无头验收链路），零第三方 Rust 依赖、不调用 LLM、不直连玩家存档；见 [`docs/M6交付.md`](docs/M6交付.md)。**M7 性能与打磨已交付（2026-12-22）**：`world-sim::params` 集中参数目录（`PerfParams`：§15.5 默认参数可导出/校验，`recommended == default`）；`weilan-cli` 新增 `m7-params` / `bench-lore` / `bench-sim` / `bench-store` / `llm-drill` 基准与故障演练子命令、`tools/m7_perf_bench.py`（纯 Python 标准库）；两处内部性能修复（`query_lore` 索引化、`register_lore_npcs` 绑定表批量写回）与 SQLite 批量执行去 `sqlite3_exec`；12/12 回环 Mock 故障演练通过，备份导出不含密钥、恢复 rev/消息一致、失败不破坏数据；**2026-12-22 晚补高档真机 Honor PGT-AN10（Android 17，`0.1.0 DEBUG`）实测**：冷/热启动 P95 562/46 ms、打开会话 93–150 ms（单帧）、1,000 条目世界书检索 tap→Mock 352–530 ms（`dock` 100 命中经包含组收敛 2 条/422 字注入）、多候选到 6/6 未截断且未提交零副作用、提交 P95 34 ms、停掉本地 Mock 后失败可重试且 `rev` 保持、无 ANR；**收口补测（2026-12-22 晚）**：支持微澜世界卡（`type: world`）导入并在高档真机验证世界卡建会话/本地推演/系统事件 3 条/挂件弹出/完整世界页（`M7-PERF-08`）、角色卡会话隐藏并拒绝离线补算（`M7-PERF-09`）、单草稿候选严格上限 5（第 6 次提示上限，`M7-PERF-03`）、卸载卡清理会话存档 `save_s_*.db`（`M7-PERF-02`）、大世界书递归同正文去重（10,000 条 P95 3,758→约 192–322 ms，`M7-PERF-04`）与 `HOT_KEY` lint；**v0.2 代码（`feat/todo-sweep`）已落地**：M2.1 静态 `body_profile`/移除年龄强制拦截/动态生理/PersonaEditor、M3.1 科学十表/因果链/百年无头推演/情绪场关系图工作记忆 LOD/只读 NeuronHint（`M7-PERF-05`）、M6 外部导出夹具与 TLS 代理本机验收/Silly `rgb-rgba`/规模压测/导入报告修复建议与摘要，以及 `docs/微澜-设计稿-v1.71.md`；**设备缺口已关闭（用户拍板：中/低端不做、无其他手机）；2026-12-23 真机收尾补测完成：真实 HTTPS/切网（`M7-PERF-06`，`deepseek-flash`）、4K/10K 世界书导入与注入候选、101 条长会话滚动、备份恢复 UI、卸载级联 UI（`M7-PERF-10`）及 `UI-POLISH-01/05/06/07/08` 关闭；PiP 未声明/未实现；提示词与参数实测（`M7-PERF-11`）、规模落库体积（`M7-PERF-12`）仍【未验证】；M6 作者 harness 已用本机 Hermes/DeepSeek 真实挂载验收（`M6-MCP-01` 已收口）**；读数与参数表见 [`docs/M7性能基线与参数.md`](docs/M7性能基线与参数.md)、[`docs/M7交付.md`](docs/M7交付.md) |
| 下一步 | **v0.3.0 收口待发布（2026-12-24）**：`versionName=0.3.0` / `versionCode=3`，发布清单见 [`docs/v0.3.0发布清单.md`](docs/v0.3.0发布清单.md)；**尚未打 tag、未建 GitHub Release**（须用户明确确认后由 `.github/workflows/release.yml` 执行）；最新已发布版本仍为 [v0.2.0](https://github.com/pisces19860207/weilan/releases)。v0.3.0 范围：S8 制卡 MCP 数据层（网络平台世界书导出 profile + 变量四件校验、`export_web_book`/`check_web_vars`、`weilan://spec/web-platform`）、S9 HTML 配置器只读导入向导（`import_web_configurator`、`weilan://spec/web-configurator`）、S10-C App 制卡功能页（库页签第五段「制卡」：五族卡导入导出 / 世界书条目编辑 / 提示词模板编辑；复用 `LorebookTab`/`PromptTab`）、`write_text_atomic` 修覆盖、S11 性能剩余实测（`bench-recall` 带标注合成召回率、`bench-scale` 10 万 NPC / 10 万回合主机读数，支持「全局活跃 NPC ≤1,000」）。已知未验证项如实标注：`M7-PERF-11` ①提示词 token / ②模型侧缓存（缺 provider `usage` 回传）、④ Author's Note 遵循度（缺人工标注评测集）；`M7-PERF-12` 与召回率均为主机 release 合成读数、**真机未测**；Android CursorWindow 单行 2 MB 对 >2 MB `state_json` 的 Row-too-big 风险记为遗留；S10-C 真机链路已补测（Honor PGT-AN10，debug 包：网络平台世界书导入 → 导出裸数组 → 再导入（草稿确认）→ 建会话通过，并修复真机暴露的网络平台原生 `world_book` 条目导入丢失；用导入的独立网络平台世界书直接建会话 UI 无入口，记为缺口；release 签名包真机未测）；`PerfParams::recommended()` 未改 |
| UI/UX 设计稿 | v2「日光纸」已定稿并落地 Compose：四底栏「故事 / 世界 / 库 / 设置」、角色卡/世界书/提示词/Persona 点开即改、保存并收起、下一回合生效、卸载即彻底删除；世界书策略字段保留但条目挑选由内核统一判断；源码映射见 [`docs/代码结构.md`](docs/代码结构.md) |
| 建议开工顺序 | `M0 → M1 → M2 → M4 → M3 → M5 → M7`；M6 可在 M1 后并行 |

## 先读这五份

| 想知道 | 读 |
|---|---|
| 开工前必须做什么（短入口） | [`AGENTS.md`](AGENTS.md) |
| 每一步怎么开工、怎么交付 | [`docs/开工纪律.md`](docs/开工纪律.md) |
| 完整工作纪律与边界 | [`docs/工作纪律.md`](docs/工作纪律.md) |
| 每条规矩的依据、机制、复核周期 | 私有侧 `..\_weilan-private\docs\制度总账.md`（公开仓 [`docs/制度总账.md`](docs/制度总账.md) 只是占位） |
| 现在谁在改哪些文件（文件租约） | 私有侧 `..\_weilan-private\docs\在飞.md`（公开仓 [`docs/在飞.md`](docs/在飞.md) 只是占位） |
| CI 门禁、条件 job、Action 版本记录 | [`docs/CI.md`](docs/CI.md) |
| 版本号、打 tag、签名构建与 GitHub Release | [`docs/发布流程.md`](docs/发布流程.md) |

## 开工唯一入口

```powershell
cd C:\Users\guoli\AndroidStudioProjects\weilan
python tools\preflight.py -k <功能关键词> -p <你打算新增或修改的文件>
```

退出码 `0` 可开工；`1` 有阻塞项，先处理它列出来的内容。首次克隆后先执行：

```powershell
python tools\preflight.py --install-hooks
```

交付前跑 CI 同款纪律检查：

```powershell
python tools\ci_checks.py
python tools\check_first_party_headers.py --selftest
python tools\check_first_party_headers.py
python tools\check_language_boundary.py --selftest
python tools\check_language_boundary.py
python tools\check_unsafe_boundary.py --selftest
python tools\check_unsafe_boundary.py
python tools\check_license_registry.py --selftest
python tools\check_license_registry.py
python tools\check_release.py --selftest
python tools\check_release.py --check-version
python tools\check_ledger.py --selftest
python tools\check_ledger.py
```

CI 已在 `.github/workflows/ci.yml` 立起：纪律与仓库卫生 job 生效，含许可口径（T-38）、许可证与第三方依赖登记（T-40）、第一方文件头（T-41）、代码语言边界（T-46：仅 Rust 底子 + Kotlin 外壳 + Compose UI，禁 Java/XML 布局/传统 View 体系）、发布版本/CHANGELOG（T-45）与账本一致性（T-27）门禁；制度总账与在飞表已按主仓口径转私有侧，公开仓只留占位，本地 `check_ledger.py` 优先读 `..\_weilan-private\docs\`，CI 无私有侧时明确 SKIP 退 0（T-43）；Rust job 自 M0 起实际运行格式、Clippy、单测与 Schema/夹具校验，M1 起额外确认/安装系统 SQLite 并探测运行时版本；Android job 在对应工程建立后自动激活，并在 `assembleDebug` 后校验 16KB 页对齐（T-33）与 APK 许可文本随包（T-39）；发布流程由 `.github/workflows/release.yml` 在 `v*` tag 上自动跑全套 CI、校验版本、签名构建并创建 GitHub Release（`v0.1.0` 已于 2026-12-23 发布），详见 [`docs/CI.md`](docs/CI.md) 与 [`docs/发布流程.md`](docs/发布流程.md)。

M1 无头验收命令（详见 [`docs/M1交付.md`](docs/M1交付.md)）：

```powershell
cargo run --manifest-path rust/Cargo.toml -q -p weilan-cli -- sqlite-version
cargo run --manifest-path rust/Cargo.toml -q -p weilan-cli -- import-card --store <dir> --file spec\fixtures\import\st-card-v3.json
cargo run --manifest-path rust/Cargo.toml -q -p weilan-cli -- list-cards --store <dir>
cargo run --manifest-path rust/Cargo.toml -q -p weilan-cli -- remove-card --store <dir> --card-id <card_id>

M6 作者侧 MCP 无头验收命令（详见 [`docs/M6交付.md`](docs/M6交付.md)）：

```powershell
cargo run --manifest-path rust/Cargo.toml --offline -q -p weilan-mcp-bin -- --headless --workspace .\mcp-headless-ws --card spec\fixtures\import\st-card-v3.json --png-card spec\fixtures\import\st-card-v3-dual.png --turns 3 --report .\mcp-headless-report.md
```

## 目标目录（M0 起逐步落地）

```text
rust/                  # Rust workspace：world-core / world-store / world-card / world-lore /
                       # world-character / world-sim / world-rules / world-narrate / world-patch /
                       # world-theme / world-ffi / weilan-mcp；bins/weilan-cli、weilan-mcp-bin
app/                   # Android App：Kotlin + Jetpack Compose（M5）
spec/schema/           # JSON Schema（M0：16 份）
spec/fixtures/         # Schema 与导入夹具、manifest（M0）
spec/ffi/              # 手写 FFI 契约草案（M0）
spec/reports/          # M0 夹具导入报告
docs/                  # 纪律、设计稿索引、ADR、版本报告；制度总账/在飞实际内容在私有侧，此处只留占位
tools/                 # 随代码走、要过 review 的工具与钩子
```

## 许可与第三方

- **第一方代码**采用「保留所有权利」（专有，不是开源）：见 [`LICENSE`](LICENSE)。未经项目所有者事先书面许可，不得复制、修改、再分发或商用；从官方发布渠道（GitHub Releases）免费下载、在本人设备上安装并运行官方安装包、用于个人非商业使用是明确允许的（LICENSE §二.4），源码许可不因此放宽；外部贡献须先签署 [`CLA.md`](CLA.md)。全部第一方源码、构建脚本、工具脚本、CI 配置、Manifest 与 XML 资源开头均带版权声明与第一方声明（由 [`tools/check_first_party_headers.py`](tools/check_first_party_headers.py) 在 CI 校验，T-41）；第三方 wrapper 文件不加第一方章。
- **第三方组件**各自沿用原许可证：AndroidX / Jetpack Compose / Kotlin / Gradle Wrapper 等为 Apache-2.0；Rust 标准库为 MIT OR Apache-2.0（仓内无第三方 Rust crate）；JUnit 仅测试期使用。逐项清单与义务见 [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md)，许可证正文见 [`licenses/`](licenses/README.md)。
- **新增依赖必须登记，尽量不用第三方**：机器可读登记表见 [`licenses/dependencies.json`](licenses/dependencies.json)（当前 10 个 Gradle 依赖、2 个构建插件、0 个第三方 Rust crate）。任何新增/替换/升级依赖、构建插件或新增 `licenses/*.txt` 许可证正文，必须先登记到 `dependencies.json` 并同步 [`THIRD-PARTY-LICENSES.md`](THIRD-PARTY-LICENSES.md) 与 [`licenses/README.md`](licenses/README.md)；未登记、摘要漂移、动态依赖或第三方 Rust crate 都会被 [`tools/check_license_registry.py`](tools/check_license_registry.py) 在 CI 直接判红（T-40）。
- **许可文本随包门禁**：APK 内的 `assets/licenses/` 必须与仓库真源逐字节一致（`LICENSE-weilan.txt`、`THIRD-PARTY-LICENSES.md`、`Apache-2.0.txt`），由 [`tools/check_license_assets.py`](tools/check_license_assets.py) 在 Android job 中校验（T-39）；应用内可在「设置 → 系统与关于 → 查看开源许可与声明」直接阅读这三份文本。

## 一句话纪律

**先同步、先查重、开分支、写租约；世界状态只走 `commit_turn`；交付带证据，收工交清洁回执。**


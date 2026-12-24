## 2026-12-24 · S11 真机冒烟与网络平台世界书原生条目导入修复（`chore/s11-device-smoke`，基线 `origin/main b7a026a`）

- **真机冒烟暴露真实数据丢失（Honor PGT-AN10 / Android 17，`versionName=0.3.0` debug 包）**：经库页导入真实网络平台（原风月）世界书（21 条，原生 `world_book` 条目形态 `key`/`value`/`enable`/`sort`/`key_region`/`value_region`/`match_type`/`probability`）后再经制卡页导出网络平台裸数组，21 条 `content` 全空、`keys` 未拆 `_or_`/`@wb@`、`priority` 为 0、`enable=false` 未映射。根因：`world-card/src/lib.rs::convert_worldinfo_entry` 只按 SillyTavern 字段名（`content`/`keys`/`order`/`disable`）读取。
- **修复（`rust/crates/world-card/src/lib.rs`）**：新增 `parse_web_platform_keywords`（`_or_` 去前缀后按 `@wb@` 拆并列关键词；`_and_` 拆成 `keys[0]` + `keysecondary` + `logic=AND_ALL`；无前缀且不含 `@wb@` 维持逗号分隔）；`content` 先读 `content` 再回退 `value`，仍空且存在 `value_configs` 时取首个非空变体并推 `VALUE_CONFIGS_PROBABILITY_MODE`（ignored）+ skipped；`priority` 回退链追加 `sort`；`disabled` 增识 `enable=false`；`keysecondary`/`logic` 缺省回退派生值；新增 `push_unmapped_web_platform_warnings` 在 `convert_st_world_info` 后按字段聚合（`entries[*].key_region`、`entries[*].value_region`、`entries[*].match_type==3` 各一条 `UNMAPPED_WEB_PLATFORM_FIELD` ignored 警告，不逐条刷屏）；`convert_st_world_info` 循环改借用迭代。不改 `world-lore` 运行语义，不改其它格式导入路径。
- **夹具与测试**：新增中性夹具 `spec/fixtures/import/web-platform-worldbook-native.json`（4 条：`_or_`+`@wb@`、`_and_`+`@wb@`、`enable=false`+`value_type=1`+`value_configs`、`match_type=3`；不含用户内容）；新增单测 `web_platform_native_worldbook_keeps_content_keywords_and_enable`（导入断言 + 警告断言 + `export_web_platform_lorebook` 导出裸数组再导入 roundtrip）。
- **真机冒烟读数**：修复后重装，导入 `chongai-hospital-worldbook.json`（21 条）→ `lorebook:web-book-c552c7b2c6`（`empty_content=0`、7 个展示分组计数与源一致、`lore_index` 286 词、警告 23 条 = 21 `depth` + 2 聚合）；制卡页导出网络平台裸数组 42,183 B（21 条 / 10,967 正文字符 / `priority` 0–7 / `probability` 1.0）；再经「导入草稿（人过目再应用）→ 应用到库」得 `lorebook:web-book-68a16276f6`（21 条，原书未被覆盖）；库 → 角色卡 `weilan-lore` →「＋ 新开一段」建会话 `s_card_st-v3_M7Lore_my1lulom` 成功打开阅读页，旧会话保留。详见 `docs/v0.3.0发布清单.md` §4。
- **未做 / 缺口**：独立导入的网络平台世界书只生成 `kind=lorebook` 占位卡（书架/角色卡按既有设计隐藏，世界书页签无「绑定到会话」入口，`attach_lorebook` 仅在 `world-ffi` 无 Kotlin 调用）——「用导入的这本书直接建会话」UI 无入口，记为缺口不伪造；`match_type=3`（正则）与 `value_type=1`（概率模式）仅保留首变体 + 告警，更深语义未做。
- **门禁**：`cargo fmt --all -- --check` exit 0；`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings` exit 0；`cargo test --workspace --all-features --offline`（WMI 进程，本机工具 shell 对 SQLite 落盘有已知干扰）**335 passed / 0 failed / 0 ignored**（S11 时 334，+1 为新单测）；Python 门禁（`check_first_party_headers.py`、`check_license_registry.py`、`check_language_boundary.py`、`check_unsafe_boundary.py`、`check_ledger.py --selftest/--check`、`check_release.py --check-version`、`ci_checks.py`）全通过；Android `:app:assembleDebug --offline` BUILD SUCCESSFUL in 2m 55s（含 `:app:cargoBuildAndroid`；本轮未改 Kotlin）。**未打 tag、未发版。**

## 2026-12-24 · S11 性能剩余实测 + v0.3 收口（`feat/s11-perf-closeout`，基线 `origin/main 695d79e`）

- **`weilan-cli` 新增两条合成基准子命令**（`rust/bins/weilan-cli/src/m7_bench.rs`、`main.rs` 命令白名单）：`bench-recall`（带标注合成召回集：`--books/--entries/--queries/--seed/--scan-messages/--max-hops/--budget-chars/--no-noise/--hold-stdin`，输出 recall / precision / 命中 / 漏检样本 / 查询延迟）与 `bench-scale`（`--root/--npcs/--turns/--tier/--queries/--ffi-queries/--seed/--ffi-probe-turns/--hold-stdin`：10 万 NPC 注册落库 + 冷恢复 + 实体查找 + FFI `open_world`/`get_entity_profile`；10 万回合存储层单事务提交（同 `commit_turn` 同一批表，state 内不累积事件）+ 冷恢复 + `list_messages`/`get_message`/FFI 等价路径；真实 FFI `commit_turn` 50 回合探针量化 `state_json` 增长）。
- **`tools/m7_perf_bench.py`**：新增 `--suite recall|scale`（`--npcs`/`--scale-turns`/`--ffi-probe-turns`），`run_cli` 支持子进程 `env` 注入；`suite_scale` 把子进程 `TEMP/TMP` 固定到 `rust/target/m7-bench/scale-tmp`，规避本机工具链进程无法在系统 `%TEMP%` 建 SQLite 排序临时文件导致的 `SQLITE_CANTOPEN（code 14）：unable to open database file`（未改 `world-store`）。
- **`M7-PERF-11` ⑤ 带标注合成召回率读数**（主机 release，100 条查询/用例）：1,000 / 4,000 / 10,000 条带干扰词 recall 1%（1/100）、无干扰词 10,000 条 recall 15%（15/100，precision 3.88%）、预算 4000→12000 仍 15%（平均命中 3.87→17.89 条但标注命中不变）→ 瓶颈是子串 `contains` 词碰撞 + 概率/互斥/排序预算截断，不是预算；①提示词 token、②模型侧缓存、④ Author's Note 遵循度仍「未实测」（缺 provider `usage` 回传与人工标注评测集）。
- **`M7-PERF-12` 10 万 NPC / 10 万回合读数（主机 release 合成负载，墙钟 314.81 s、峰值工作集 2,321.4 MB）**：10 万 simple 级 NPC `state_json` 56,523,000 B、`save_state` 12.88 s、`save_s_scale-npc.db` 56,713,216 B、`load_state` 8.95 s、FFI `open_world` 19.91 s、`get_entity_profile` P50 10.66 s；10 万回合存储层单回合 P50 1.57 ms / P95 2.68 ms、存档 79,826,944 B、`list_messages` 200,001 条 1.52 s、`get_message` P50 268 µs；真实 `commit_turn` 探针 P50 93.85 ms/回合、`state_json` 1,070 B→16,010 B（≈+299 B/回合，`world_state.events` 无上限）。结论支持「全局活跃 NPC ≤1,000」；**真机未测**，Android CursorWindow 单行 2 MB 对 >2 MB `state_json` 的风险记为遗留（未改运行逻辑）。
- **v0.3 收口**：`versionName=0.3.0` / `versionCode=3`；`docs/v0.3.0发布清单.md` 新建；`docs/M7性能基线与参数.md` 增 §8 并回填 §7.4；`docs/待做.md` `M7-PERF-12` 勾选并回填、`M7-PERF-11` 补 S11 进度；`docs/路线图-v0.2与设计稿排期.md` S11 行打勾 + 收口结论；`docs/微澜-设计稿-v1.72.md` 变更记录补 S11 行；`README.md`、`docs/发布流程.md`、`docs/M7交付.md` 同步。**未打 tag、未建 GitHub Release、未改 `PerfParams::recommended()`、未牵 Android 运行逻辑、未引第三方 crate**。
- **门禁**：见 `docs/v0.3.0发布清单.md` §3（cargo fmt / clippy / workspace test、`validate-fixtures`、Android 编译与单测、Python 门禁、`check_release.py --check-version`）。

## 2026-12-24 · S10-C App 制卡功能页（§11.70 阶段 C，`feat/s10-card-page`）

- **`world-card::card_export`（新增薄层，零第三方 crate）**：统一回包 `ExportedArtifact{filename, format, encoding, content, bytes, entry_count, shell}`；`export_card` 支持 `weilan`（`weilan_card_v1` 外壳，可无损再导入）/`v2`/`v3`（`chara_card_v2|v3` + `character_book`）/`png`；`export_weilan_lorebook` / `export_tavo_lorebook`（`tavo_spec=lorebook` + uid 字典 + `key` 逗号串）/`export_web_platform_lorebook`（复用 S8 profile：裸数组默认、整包开关、超限报数不截断）。世界书条目写出时展示分组 `group` 与运行期互斥组 `inclusion_group` 分别保留，不改 `world-lore` 运行语义。
- **`world-card/src/png.rs`**：新增自研 `make_minimal_png_with_text`（1×1 RGB + stored-deflate IDAT + `ccv3` tEXt 存 base64 V3 JSON + IEND），导出 PNG 角色卡不再依赖外部库。
- **导入补齐（`world-card/src/lib.rs`）**：新增 `import_weilan_card_v1`（`spec == weilan_card_v1` 分流、逐本 `parse_lorebook`、报告含 `group`）；`LorebookFormat` 增 `WebPlatformArray` / `WebPlatformPackage`，`import_lorebook_value` 增网络平台分支（先按标准条目形态解析以保留 `group`/`inclusion_group`，失败再回退 ST/Tavo 转换）。
- **`world-ffi` 四条命令**：`export_card{card_id, format}`、`export_lorebook{card_id, lore_id, format, whole_package?, max_entries?, max_value_chars?}`、`check_web_vars{ai_variable_json, ai_variable_template?, ai_variable_prompt?, enabled?}`、`import_web_configurator{html|content_base64}`，全部复用 `world-card` 同一实现；错误码 `LIMIT_EXCEEDED`（消息带「条数 +N，字数 +N」）/`INVALID_LIMIT`/`INVALID_BASE64`/`UNSUPPORTED_FORMAT`；`import_web_configurator` 强制 `stored=false`（只读草稿）。
- **App 制卡页（Compose）**：库页签扩为五段（角色卡 / 世界书 / 提示词 / 人物 / 制卡）；新增 `CardForgeScreens.kt`，内部分「制卡交换 / 世界书条目 / 提示词模板」三段——世界书条目直接复用 `LorebookTab`（分组手风琴 + 自动保存 + 校验失败不切换），提示词复用 `PromptTab`，不复制第二套编辑逻辑；导入坚持「草稿 + 人过目再应用」（预览 kind / 格式 / 世界书条数 / 提醒数后再「应用到库」或「丢弃」），导出经 `CreateDocument` 落文件（base64 先解码）。`WeilanState` 新增 forge 状态与 9 个方法，`forgeErrText` 保留 `KernelException.detailMessage`，超限与模板错误不被吞成通用提示。
- **夹具调整**：`web_configurator_serial_highway.html` 由 `rust/crates/world-card/tests/fixtures/` 移到 `spec/fixtures/`（`rust/` 只允许 Rust 代码与构建元数据），并同步 `web_configurator_sample.rs` 与 `world-ffi` 测试路径。
- **测试与门禁**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings` 通过；`cargo test -p world-card -p world-lore -p weilan-mcp --offline` 全绿（world-card 42 + 2、world-lore 13、weilan-mcp 29）；`weilan-cli validate-fixtures` PASS（18 个 Schema 夹具 + 3 个导入夹具）；`:app:compileDebugKotlin --offline` 与 `:app:testDebugUnitTest --offline` 通过（47 例）；Python 门禁（第一方头、许可证登记、语言边界、账本、`ci_checks.py`）全绿。`cargo test -p world-ffi` 本机 12 例中 9 例因 `winsqlite3` 建表缺陷失败（`no such table: schema_migrations`，基线主工作树可复现），非本轮回归，DAX 侧证据待 CI 补。
- **未做 / 未验证**：不做通用 HTML 编辑器、审美模板库、CHARX（S13）、S12 WebView 边看边改；阶段 B（主仓剔除）归主仓 S10-B 另单；真机（Honor PGT-AN10）「导出世界书 → 导入 → 建会话」未实测。未改 Android 世界模型运行规则，未新增第三方 crate，未打 tag、未发版。
- **文档**：`docs/微澜-设计稿-v1.72.md` §11.70 标题改「阶段 A（S8）、配置器只读导入（S9）、阶段 C（S10-C）已落地」并增 S9/S10-C 落地口径；`docs/路线图-v0.2与设计稿排期.md` S9、S10 行同步状态。

## 2026-12-24 · 修复 weilan-mcp 原子写覆盖已存在文件失败（`fix/mcp-atomic-write`）

- **`weilan-mcp/src/util.rs` `write_text_atomic`**：去掉“Windows 上 rename 不会覆盖已存在文件”的错误前提——先 `remove_file` 再 `rename` 会忽略删除失败并在受 ACL 限制的目录里报 `os error 5`，且中间存在无文件缺口。改为直接 `fs::rename`（Unix `rename(2)` / Windows `MoveFileEx(MOVEFILE_REPLACE_EXISTING)`）覆盖目标；临时文件名加进程内递增序号避免并发撞名；Windows 拒绝访问时清除目标只读属性并退避重试；若目录 ACL 持续拒绝覆盖改名（如继承 `Deny DeleteSubdirectoriesAndFiles`），退回原地截断写，成功则清理临时文件。失败路径统一清理临时文件。
- **测试**：新增 `write_json_atomic_repeated_overwrites_leave_no_temp_file`（连续覆盖 20 次并断言无 `.tmp-` 残留）与 `write_json_atomic_replaces_readonly_target`（只读目标可覆盖）；`cargo test -p weilan-mcp --offline` 连续 3 次 **28 passed / 0 failed**（含此前失败的 `patch` 两条与 `theme_tools` 一条）。

## 2026-12-24 · S8 制卡 MCP 数据层（§11.70 阶段 A，`feat/s8-card-mcp-data`）

- **`world-card::web_platform`（新增）**：`WebPlatformBook`（网络平台世界书导出 profile）——`WebPlatformProfile` 默认 `1000` 条 / `20000` 字、`with_limits` 可覆盖、`new` 拒绝 0；`precheck` 统计条数与 `value` 字符数（无 `value` 时回退 `content`），超限返回 `WebPlatformLimitError` 超限条数/字数/明细，不静默截断；`export` 默认输出裸数组，`whole_package=true` 输出白名单包字段 + `world_book`；条目字段原样保留（含展示分组 `group`、`keys`/`aliases`/`keysecondary`/`logic`/`conditions`/`priority`/`content`），不改变 `world-lore` 运行语义。`WebPlatformVars`（网络平台变量四件 `ai_variable_json` / `ai_variable_template` / `ai_variable_prompt` / `extend.ai_variable_enabled`）——`detect` 识别四件与开关三态、`draft` 生成骨架与默认/提示词并自校、`validate` 校验 JSON 对象骨架与 Handlebars 子集（块作用域、`each`/`with`/`if`/`unless`、字面量、helper、子表达式）。新增 14 条 `web_platform::tests` 覆盖导出外壳/上限/分组往返、detect/draft/validate/开关矩阵与全链。
- **`weilan-mcp` 工具与规格**：新增 `export_web_book`（`lorebook` / `entries` / `pack_id`+`lore_id` / `lorebook_index`、`whole_package`、`package_fields`、`max_entries`、`max_value_chars`、`out`；超限 `LIMIT_EXCEEDED` 带超限条数/字数）与 `check_web_vars`（`card` / `model_config` / 直接字段；失败 `VALIDATION`），审计记录与现有工具一致；新增只读资源 `weilan://spec/web-platform`（导出 profile、变量四件口径、`export_web_book`/`check_web_vars` 约定及条目 `group` 与 `inclusion_group` 区别），同步 `resources.rs` / `server.rs` 清单与测试；新增 3 条工具测试覆盖默认裸数组/整包/超限/分组保留与审计、变量模板与开关校验。代码/工具/资源不含平台专用名。
- **测试与门禁**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings` 通过；`cargo test -p world-card --offline` **33 passed / 0 failed**；`cargo test -p weilan-mcp --offline` **23 passed / 3 failed**——3 条为既有的 Windows `write_text_atomic` 覆盖已有文件 `os error 5`（`patch::tests::stale_patch_is_rejected`、`patch::tests::pending_patch_applies_with_backup_and_rejects_stale_and_invalid`、`theme_tools::tests::silly_theme_conversion_and_theme_flow`），与本次改动无关、主仓可复现；本次新增/相关测试（资源清单、server 初始化、export/check 工具、分组保留）全部通过。未改 Android / `world-lore`，未新增第三方 crate，未打 tag、未发版。
- **文档**：`docs/微澜-设计稿-v1.72.md` §11.70 标题改 ◐ 阶段 A 已落地并增「S8 阶段 A 落地口径」与变更记录；`docs/路线图-v0.2与设计稿排期.md` S8 行打勾；v1.70/v1.71 原文未动。

## v0.3.0（2026-12-24 收口待发布 · 未打 tag）

- **范围**：S8 制卡 MCP 数据层（`world-card::web_platform`：`WebPlatformBook` 导出 profile + `WebPlatformVars` 变量四件；`weilan-mcp` `export_web_book` / `check_web_vars` + `weilan://spec/web-platform`）；S9 HTML 配置器只读导入向导（`world-card::web_configurator`、`import_web_configurator`、`weilan://spec/web-configurator`）；S10-C App 制卡功能页（`world-card::card_export`、PNG 自写导出、`world-ffi` 四条命令 `export_card`/`export_lorebook`/`check_web_vars`/`import_web_configurator`、Compose `CardForgeScreens.kt` 挂库页签第五段「制卡」）；`fix/mcp-atomic-write`（`write_text_atomic` 覆盖已存在文件）；S11 `weilan-cli bench-recall` / `bench-scale` 与 `tools/m7_perf_bench.py --suite recall|scale`、`M7-PERF-11` ⑤ 带标注合成召回率与 `M7-PERF-12` 10 万规模落库读数；S11 真机冒烟暴露的 `world-card` 网络平台原生 `world_book` 条目导入修复（`_or_`/`@wb@` 关键词、`value` 回退、`enable`/`sort` 映射、未映射字段聚合告警）。
- **版本**：`versionName=0.3.0` / `versionCode=3`；发布清单 `docs/v0.3.0发布清单.md`（状态：收口待发布，**未打 tag、未建 GitHub Release**，须用户明确确认后按 `release.yml` 执行）。
- **已知未验证 / 遗留**：`M7-PERF-11` ①提示词 token、②模型侧缓存、④ Author's Note 遵循度仍缺 provider `usage` 回传与人工标注评测集，未实测；`M7-PERF-12` 与召回率均为主机 Windows release 合成负载读数，**真机未测**；Android SQLite（CursorWindow 单行 2 MB）对 >2 MB 单行 `state_json`（10 万 NPC 56.5 MB、真实 `commit_turn` 约 +299 B/回合）存在 Row-too-big 风险，记为遗留（`PerfParams::recommended()` 未改，运行逻辑未改）；S10-C 真机链路已补测（Honor PGT-AN10，debug 包）：网络平台世界书「导入 → 导出裸数组 → 再导入（草稿确认）→ 建会话」通过（建会话用现有带世界书的角色卡 `weilan-lore`），但「用导入的独立网络平台世界书直接建会话」UI 无入口（`kind=lorebook` 占位卡按设计隐藏），记为缺口；release 签名包真机未测；阶段 B（主仓剔除）、S12 WebView 边看边改、S13 CHARX 不在 v0.3 范围。

## v0.2.0（2026-12-24 发布）

- **版本与发布**：`versionName=0.2.0`、`versionCode=2`；`v0.2.0` tag 由 [`.github/workflows/release.yml`](.github/workflows/release.yml) 自动执行全套 CI → 校验 tag / 版本 / CHANGELOG → 校验共享 release keystore 证书指纹 `B93169F2…86EC2` → 签名构建 `arm64-v8a` APK → 校验产物签名 / 16KB 对齐 / 许可随包 → 创建 GitHub Release（`weilan-v0.2.0-arm64-v8a.apk` + `SHA256SUMS`）。
- **v0.2 底座（S1–S7）**：S1 语料能力缺口盘点（19 本世界书 / 199 条逐条分类）；S2/S3 局部体感小核 `world-sim::body_reflex`（8 组 × 8 LIF = 64、9 个读数）、33 通道装配、`<world_state>` 只读切片、世界页「此刻身体」与真机读数；S4 首批 20 条世界书接管与 `LORE_CONFLICT` 真机链路；S5 反馈切片与只读 Δ 行；S6 液体预算 / 关系五变量 / `scene_anchor` / 事件 TTL / `species_profile` 四缺口；S7 收口与真机补测。
- **密钥与模型连接**：API 密钥由仅进程内存改为 AndroidKeyStore AES-256-GCM 加密落盘（应用私有 `weilan_secrets`，跨重启 / 跨游戏 / 跨会话保留，仅用户更换或删除时变更；不进备份、不写日志）；模型连接在 OpenAI Chat Completions 基础上新增 OpenAI Responses 与 Anthropic Messages 原生协议，连接档案可按协议保存与测试连接。
- **世界书与作者工具链**：V02-FIX-01～09 清零（具体冲突提示、提示词统一走 Rust、Sticky/Cooldown 真实链路、世界书可配扫描深度/预算、`keysecondary` + `logic`、状态词只读召回、S6 只读观察区、命名收口）；世界书条目标准新增展示分组 `group` 与运行期互斥组 `inclusion_group` 分离；`weilan-mcp` 新增 `weilan://spec/lore-entry` 只读资源并同步相关规格；库 → 世界书改为 `LazyColumn`「书 → 展示分组 → 条目」两级懒加载、按书/按组缓存、20 条独立分页、手风琴分组与切换前自动保存。
- **发布工程**：微澜发布签名与主仓证道、终端仓统一使用共享 `zhengdao-release.jks`（alias `zhengdao`），仓库 Secrets 对齐为 `RELEASE_KEYSTORE_B64` / `RELEASE_KEYSTORE_PASSWORD` / `RELEASE_KEY_ALIAS`，构建前后双校验证书指纹。
- **已知未验证 / 限制**：`M7-PERF-11` ①提示词 token / ②模型侧缓存 / ④Author's Note 遵循度 / ⑤大世界书标注召回率仍缺 usage 回传、评测集与标注集，未实测；`M7-PERF-12` 10 万 NPC / 10 万回合落库体积未做；S6 `species_profile.reflex_flags`/`cycle_days` 仅解析保留，`fluid_budget` 未进 S5 Δ 行，声学复用通用 `ttl_minutes`；`position`/`depth` 在 v1 不生效、`regex_keys` 不支持（兼容保留并在导入/编辑页提示）；S4 具体子码与 S6 只读观察区为真机 + 可控 Mock LLM 证据，真实模型侧仅证明原链路拒答/改写现象。
- **验证**：`f64618e`（V02-FIX）与 `8180bd8`（世界书展示分组 + 懒加载）合入 main 后 CI 全绿；Rust workspace 298+ 测试、Android 单测 39+、`validate-fixtures`、全部 Python 门禁通过；真机以 Honor PGT-AN10（Android 17）为准，中/低端机型不做承诺。

## 2026-12-23 · 世界书展示分组与「书 → 分组 → 条目」懒加载（`perf/lore-list-lazy`）

- **展示分组进入标准**：`spec/schema/lore-entry.v1.json` 增可选 `group`（string/null，仅展示/编辑/导入映射；空值或缺失归入「未分组」）；`world-lore::LoreEntry` 保留 `group` 但不参与检索/递归/概率/包含组，`inclusion_group` 运行语义不变；`world-store` 更新条目保留两个字段。
- **导入映射纠正**：`world-card` 源 `group` 不再回退写入 `inclusion_group`——源 `group` → 标准 `group`，源 `inclusion_group` → 标准 `inclusion_group`；`mapped_fields` 按实际字段记录。新增 ST/网络平台导入分离测试、`world-lore` 分组往返与 `query_lore` 无关性测试。
- **MCP 标准暴露**：`weilan-mcp` 新增只读资源 `weilan://spec/lore-entry`（完整条目字段与 `group` / `inclusion_group` 区别），同步 `lore-classification` / `lint-rules` / `import-report` / `card-formats`、`resources.rs` 清单与测试；`tools.rs` 补 `create_pack` / `lint_worldbook` / `query_lore` 展示分组测试。
- **库 → 世界书 UI**：`LibraryScreen` 世界书页签不再用 `verticalScroll`；`LorebookTab` 改为 `LazyColumn` 两级懒加载（书标题、分组标题、条目、分页按钮均为 item/items；书收起不生分组/条目，组收起不生条目；稳定 key `"$bookKey|$groupId|$entryId"`）。按书 `LoreBookUiCache` 缓存 entries/enabledCount/显示名/分组计数，按组 `LoreGroupFilterCache` 缓存搜索过滤；同书手风琴单组展开；`LORE_ENTRY_PAGE` 30→20 每组独立分页；搜索跨组展示匹配。
- **自动保存**：`LoreEntryDraft` 统一校验与 patch（含新增「分组」输入框）；`saveLoreEntry` 增 `onResult`，切换分组/收起书/切书/切页签前先保存脏条目并等待真实成功结果；校验或保存失败留在当前编辑并显示错误。
- **测试**：`cargo test -p world-card -p world-lore -p weilan-mcp --offline` 全绿（world-card 19 / world-lore 13 / weilan-mcp 23）；Android `:app:compileDebugKotlin --offline`、`:app:testDebugUnitTest --offline` 通过；`LoreGroupingLazyTest` 覆盖分组/缓存/1000 条/草稿/懒加载源级守卫。未打 tag、未发版。

## 2026-12-23 · v0.2.0 发版前修补单 V02-FIX-01～09 收回（`feat/v02-fix-lore-closeout`，提交 `f25ec71` / `95f2875`）

- **V02-FIX-01 · `LORE_CONFLICT` 具体提示**：`WeilanState.errText` 改用 `ErrorText.friendly(KernelException)`，保留 `VALIDATION + LORE_CONFLICT` 及门控子码（如 `garment.fly_not_open`）的具体中文原因并保持可重试；非 `LORE_CONFLICT` 的校验错误仍走通用提示。`ErrorTextTest` 增 4 条子码测试 + 1 条 overload 测试。真机（Honor PGT-AN10）：真实 DeepSeek 多次拒答或改写未稳定复现，改用可控 Mock LLM 复现并确认 UI 显示「候选与世界状态冲突：裤装前襟尚未打开，不能直接掏出（garment.fly_not_open）。本次未落库，可重试」，0 候选落库、`rev=483 / content_hash` 不变。
- **V02-FIX-02 · 提示词统一走 Rust**：`WeilanState` 不再自拼 `cardPromptBlock` / `lorePromptBlock` / 输出协议，改为只调 FFI `preview_prompt` 并使用返回的 `messages`；输出契约与重试提醒只有 `world-narrate` 一份；`generate_variant` 关闭假重试，`partial` 允许提交、`failed` 拒绝提交。真机可控 Mock 候选带 `<world_effects>` 提交后 `rev=484`，世界页 S6 显示「最近 Δ：Δ relationships：player->npc trust 40→45」。
- **V02-FIX-04 · Sticky / Cooldown 真实链路**：`query_lore_preview` / `generate_variant` 装载会话 `lore_sources` 与激活记录；`commit_turn` 成功时在同一事务内按已提交消息序号推进 `save_meta.lore_state`，草稿/Swipe/放弃不推进。FFI 集成测覆盖。
- **V02-FIX-05 / 06 · 世界书编辑页口径收口**：选 B，v1 明确不支持 `regex_keys`——`regex_keys=true` 导入记 ignored 报告并从匹配跳过，编辑页删假开关只留只读提示，schema 同步描述；条目 `position`/`depth` 保留只读提示「v1 不生效，兼容保留」，不做可编辑输入；`aliases` 文案改回「别名」；折叠标题改「次级词 · 逻辑 · 包含组 · 时效」。补 `LoreEditorPolicyTest` 源级守卫，`world-lore` / `world-card` 补测试。
- **V02-FIX-07 · 可配项与关键词逻辑**：提示词档案 `extra` 增 `lore_scan_messages`（1–20，默认 6）与 `lore_budget_chars`（64–8000，默认 1200），FFI 透传；世界书页新增全局检索设置卡；条目支持 `keysecondary` + `logic`（`AND_ALL`/`AND_ANY`/`NOT_ANY`，缺省 `AND_ANY`），schema 同步。
- **V02-FIX-08 · 状态词只读召回**：`world-lore::state_recall_terms` 从 `WorldState` 只读抽取地点/场景锚点、实体 id/名称/别名、最近事件词（最多 64 词）参与世界书召回；不写回、不进 `content_hash`。
- **V02-FIX-03 · S6 只读观察区**：`get_state_slice` 增 `s6_observability`（`fluid_budget`、玩家相关关系 stage + 五变量白名单、`scene_anchor`、`event_ttl`、`species_profiles`、`last_delta_line`），世界页只读展示，无编辑入口、不改可写路径；修复整数关系 stage 显示「未知阶段」并补单测。
- **V02-FIX-09 · 命名核对**：非文档/CHANGELOG 全仓 `M7Lore` 0 条；真机界面显示 `weilan-lore`，历史实测读数不回改。
- **测试与真机**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings` 通过；`cargo test --offline --workspace` **298 passed / 0 failed**；`weilan-cli validate-fixtures` PASS；Android `:app:compileDebugKotlin` / `:app:testDebugUnitTest`（39 tests / 0 failed）/ `:app:assembleDebug` 通过；全部 Python 门禁通过。真机存档测试前备份、测后恢复（`rev=483 / 9dba8a37…`、6 条消息）；测试密钥经 UI 删除，`weilan_secrets.xml` 为 `<map />`；截图归档 `docs/实机验收-2026-12-22/v02-fix*.png`。
- **文档**：`docs/微澜-设计稿-v1.72.md` 增「V02-FIX 修补口径」与变更记录（v1.70/v1.71 原文未动）；`docs/设计稿索引.md` v1.72 转现行定稿并更新权威顺序；`docs/待做.md` V02-FIX-01～09 打勾；`docs/v0.2.0发布清单.md`、`docs/M3.2交付.md`、`docs/代码结构.md` 同步。`position`/`depth` 真执行本轮不做；**未打 tag、未改版本号、未发版**。

## 2026-12-23 · 模型连接与密钥持久化 + 世界书分页（`feat/conn-secret-lore-perf`）

- **API 密钥全局持久落盘（`SecretStore.kt` / `WeilanState.kt` / `MainActivity.kt` / `SettingsScreens.kt`）**：由「仅进程内存」改为按 `secret_ref` 加密保存在本机——AndroidKeyStore 生成 AES-256-GCM 主密钥（密钥材料不出 Keystore），每次加密用独立 12 字节 IV，密文（IV + 密文/标签）Base64 存应用私有 `SharedPreferences("weilan_secrets")`；`commit()` 落盘成功才回报保存成功。跨重启 / 跨游戏 / 跨会话一直有效，直到用户在「设置 → 模型连接」更换或删除（新增「删除密钥」入口与确认弹窗、缺失密钥引用提示）。不写日志、不进导出备份（`allowBackup=false`，内核整包导出不读此文件）；连接档案仍只存 `secret_ref`。
- **模型连接协议升级（`HttpTransport.kt` / `SettingsScreens.kt` / `WeilanState.kt`）**：默认仍为 OpenAI Chat Completions（兼容面最广），新增 OpenAI Responses（`/responses`，system→`instructions`、其余→`input`、`max_output_tokens`，解析 `output[].content[].output_text` 与 `response.output_text.delta` SSE）与 Anthropic Messages（`/messages`，`x-api-key` + `anthropic-version: 2023-06-01`，顶层 `system`、角色交替与相邻同角色合并、首条 user 引导，解析 `content[].text` 与 `content_block_delta` SSE）两种原生协议；连接档案新增 `protocol` 字段（经内核 `extra` 往返保留，缺省回落 Chat Completions）；连接页可选协议、协议标签展示与协议感知的「测试连接」。来源：OpenAI「Migrate to the Responses API」（Chat Completions 仍支持，新项目推荐 Responses，2026-12 检索）、Anthropic Messages API 文档（`POST /v1/messages`、`x-api-key`、`anthropic-version`，2026-12 检索）。
- **世界书打开卡慢修复（`LibraryScreens.kt`）**：`LorebookTab` 展开后默认只渲染前 30 条 +「再显示 30 条（已显示 x/y）」；新增按标题 / 关键词 / 别名筛选；正在编辑/新增但排在分页外的条目自动扩页到其位置。折叠条目的正文预览改为 `lorePreview()` 只扫描前缀（≤80 字）并把换行折成空格，不再对超大正文做全量 `replace('\n',' ')`；`lorePreview` 独立可测。
- **测试**：`:app:testDebugUnitTest --offline` 33 条全绿（HttpTransportTest 15 / LorePreviewTest 3 / SecretStoreTest 2 / MiniJsonTest 4 / PersonaIdTest 3 / PersonaRecordTest 3 / VariantLimitTest 3）。真机（荣耀 Magic5 Pro · Android，`adb install -r`）：临时密钥保存后 `shared_prefs/weilan_secrets.xml` 仅见 Base64 密文、强杀重启后仍可解密列出，删除后清空；1000 条世界书 `M7Lore` 展开显示筛选框并按页渲染，筛「999」命中条目 999 且预览为 80 字截断。
- **文档**：`docs/代码结构.md` 文件地图补 `SecretStore.kt`、更新 `HttpTransport.kt` 与生成数据流；未改 Rust 内核 / FFI / 世界书 `value`。未打 tag、未发版。

## 2026-12-23 · 真机验完：体感单步耗时实测（S3c）+ PersonaEditor 真机截图与三处修复（`M7-PERF-11` ③ Android / `M2.1-UI`）

- **真机单步耗时（`M7-PERF-11` ③ 的 Android 部分，S3c）**：把现有 `weilan-cli`（Rust 源码未改）交叉编译为 `aarch64-linux-android` release 推 Honor PGT-AN10（SM8550 / arm64-v8a / Android 17）跑 `bench-body`（20000 步 × 8 轮）：p50 单轮 33.0–35.8 ms → **1.65–1.79 µs/步**（最快 1.63 µs/步；3 次重复 mean 1.72–1.91；主机 2.07–2.45），快照 578 B；input/threshold/inhibit/refractory 扫参 touch/heat/arousal/constraint 与主机表逐项一致；`bench-neuron` 10 万 × 12 轮 mean 4.42 ms（≈0.039 µs/神经元步，active 64/limit 64）。
- **PersonaEditor 真机截图（`M2.1-UI`）**：库→人物新建→展开，截「体貌与生理 / 仅本地私密 / 完整档案 JSON」三分区与保存结果，落 `docs/实机验收-2026-12-22/38–43-persona-*.png`；体貌与生理填 `{"chest":"flat"}` 保存后 DB `card.body_profile` 落盘、`content_hash` `7dddbf79…`→`9ffa003e…`。
- **三处真机缺陷修复（`WeilanState.kt` / `LibraryScreens.kt`）**：①新建人物 `persona_id` 留空 → FFI `upsert_persona` 报 `MISSING_FIELD`（`resolvePersonaId` 留空生成 `p_<base36>`）；②列表显示「年龄未填」（改读 `persona.card.identity.age`，`personaAgeOf`）；③展开后保存报「输入校验失败」（`personaDraftJson` 取记录内 `persona` 根，原来把整条 PersonaRecord 当 Persona 传、缺 `card`）。新增 `PersonaIdTest`(3) / `PersonaRecordTest`(3)，`:app:testDebugUnitTest` 20 条全绿。
- **文档**：`docs/M3.2交付.md` 追加 S3c 节并回填 ③；`docs/微澜-设计稿-v1.72.md` §11.67 性能预算行/真机段/变更记录；`docs/待做.md`（M7-PERF-11 进度、M2.1-UI 收口）、`docs/M7性能基线与参数.md`、`docs/路线图-v0.2与设计稿排期.md`、`docs/M7交付.md`、`README.md`。未打 tag、未发版。

## 2026-12-23 · 体感读数接线 S3b：玩家生理档案种入 + 真机一轮（`M3.2-BODY-03` / `M7-PERF-11`）

- **玩家生理档案种入**：`world-ffi` 新增 `ensure_player_physiology`——`create_world` 建新世界、`catch_up` 补算旧会话时若 `entities` 无 `player` 则种入 `role_type: player` + `dynamic_state.physiology = PhysiologyState::default()`（不覆盖已有 `player`，之后只由 `world-rules::physiology` 推进；`world-patch` 白名单不含 `physiology`，LLM 写不进）。此前全仓无生产路径创建玩家实体，体感读数恒为环境基线（热感 5、其余 0）。
- **测试**：world-sim `body_wire` 新增 `default_physiology_advances_body_readouts_from_ambient_baseline`（6 条）；world-ffi `engine_tests` 新增 `s3b_player_physiology_seeded_and_readouts_move_after_catch_up`（种入 / 补算后切片带读数与 `body：` 行 / `WorldState` 无 `body_readout` / 旧会话回填；9 条）。
- **真机一轮（Honor PGT-AN10 · Android 17）**：debug APK 装真机、设置页进程内存填 DeepSeek 密钥走两轮真实回合——旧会话「苍蓝大陆·落难滩」补算 60 分钟后世界页「此刻身体」由「此刻没有明显体感 / 热感 5」变为「恢复中 / 热感 14、恢复 22、反射 10」（rev 421→481、`entities=[player]`）；两轮 DeepSeek 候选采纳后 rev 482→483、`content_hash` 变，`world_state` 全程无 `body_readout`，`sim_state` tick 480 与读数不变（`commit_turn` 不推 sim，`stimuli` 暂无来源）。
- **`M7-PERF-11` 复测**：①提示词 token、④Author's Note 遵循度、⑤大世界书召回率、②模型侧缓存命中仍**未实测**（App 不回传 `usage`/cache 字段，无评测集与标注召回集）；③维持主机扫参读数，**真机单步耗时未实测**；未改 `PerfParams::recommended()`。
- **环境坑**：本机 winsqlite3 下存档建表失败与 `save_id` 文件名相关（探针实测 4 个 id 两过一个失败），新用例沿用本机能建表的 `harbor-m7` / `w-m7`。未打 tag、未发版。
## 2026-12-23 · 体感读数接线（M3.2-S3 / `M3.2-BODY-03`，`feat/m3.2-body-s3`）

- **挂载与推进**：`SimState` 增 `body: BodyReflex` + `body_readout: BodyReadout`，随 `sim_state` 行存档（旧档缺键回落默认新核，快照 578 B）；`SimConfig.body` 承接 `BodyParams`，`sim_tick` 每 tick 推进一次（`dt_ms=100`），输入取**生理结算之前**的快照（结算后的值会让 `arousal` 恒为 0）。
- **输入装配**：新增 `world-sim/src/body_input.rs`，按 33 个 `ChannelSpec` 名从 `PhysiologyState` 映射；无来源通道（`slide`/`grip`/`rhythm_slope`/`restraint`/`itch` 与整个 G7）保持 0，不用剧情文本编造输入；玩家 `stimuli["player"]` 同时驱动体感与生理 `intimate_stimulus`（1:10），两套数同源。
- **只读门控**：新增 `world-rules/src/body_bias.rs::gate_action`——约束 ≥40 且衣料绷紧/脱除词 → `body.constraint_blocks_undress`；抑制 ≥30 且逃脱词 → `body.inhibition_blocks_escape`；疼痛 ≥25 且重体力词 → `body.pain_blocks_exertion`；疼痛 ≥12 → 放行但刺激折 700‰。门控在系统结算之前生效，被拦动作不进结算（`SimOutcome.body_gate`）。
- **提示词与世界页**：`PlayerView.body` + `build_player_view_with_body` + `append_body_slice`，读数以 `body：<标签>（k=v,…）` 一行进 `<world_state>`（注入点在 `world-ffi`，`world-narrate` 不依赖 `world-sim`）；`get_state_slice` 带读数；世界页新增「此刻身体」只读展示 9 读数 + 标签。
- **只读证明**：读数不进 `WorldState`/`content_hash`（人为改读数后 `state_hash` 不变）；`world-patch` 对 `/body_readout`、`/sim/body_readout`、`/entities/*/body_readout` 全返回 `UNKNOWN_PATH`/`PROTECTED_PATH`；`<world_state>` 带读数但不进 `<world_effects>`。
- **参数实测（`M7-PERF-11` 并入）**：③ SNN 扫参出读数——`bench-body` 主机 release 2.07–2.45 µs/步（input=600），input 0 死寂 / 600 工作点 / 900–1000 适应占优，`threshold` 600 起唤起出现、≥800 静默，`inhibit` 为幅度主旋钮，`refractory` 只影响节奏；`bench-neuron` 10 万神经元 0.10 µs/神经元步；`bench-body` 增 `--threshold/--refractory/--inhibit` 扫参开关。②仅本地预算侧有读数（`bench-lore` 1000 条 / 4000 字符 / 命中 4 / used 3948），模型侧 cache 未测；①提示词 token、④Author's Note 遵循度、⑤带标注召回率**未实测**（缺模型凭据、评测集、召回标注集）。`PerfParams::recommended()` 未改。
- **测试**：world-sim（lib 13 / body_reflex 12 / m3_sim 12 / body_wire 5）、world-rules（lib 7 / body_bias 5 / body_slice 5 / m3_rules 11）、world-narrate（8+12+10）全绿；`fmt` / `clippy -D warnings` / `:app:compileDebugKotlin --offline` 通过。
- **未完成**：真机一轮未做（`adb devices` 无设备，Honor PGT-AN10 未连接），世界页读数真机截图与 `rev`/`content_hash` 真机核对缺失，全部标「未实测」；S4（`M2.2-LORE-01` 首批 20 条硬接管）不在本单。**未打 tag、未发版。**

## v0.1.0（2026-12-23 首次发布）

- **版本与 tag**：`versionName=0.1.0`、`versionCode=1`；`v0.1.0` tag 落在 `main` 历史内，由 [`.github/workflows/release.yml`](.github/workflows/release.yml) 自动跑全套 CI → 校验 tag 与版本 → 签名构建 → 创建 GitHub Release；发布流程与门禁见 [`docs/发布流程.md`](docs/发布流程.md)。
- **产物**：`weilan-v0.1.0-arm64-v8a.apk` ＋ `SHA256SUMS`；`minSdk=28`、`targetSdk=37`、`compileSdk=37`、ABI 仅 `arm64-v8a`、NDK `27.2.12479018`；发布前校验签名、16KB 页对齐与 `assets/licenses/` 三份许可文本随包一致。
- **能力范围**：M0 规格冻结、M1 持久层与导入、M2 人物与关系、M3 世界推演（RateField 全量背景 ＋ 稀疏 LIF SNN ＋ 分层小核心 1/64/128/256）、M4 叙事与候选提交、M5 Compose UI、M6 作者侧 MCP、M7 性能与打磨；真机口径以 Honor PGT-AN10（Android 17）为准，中/低端机型不做承诺。
- **未验证项（保持未勾）**：`M7-PERF-11`（提示词与参数实测）、`M7-PERF-12`（10 万规模落库体积）、`M2.1-UI` 真机截图。
- **许可口径**：第一方代码「保留所有权利」；`LICENSE` §二.4 明确允许任何人从官方发布渠道（GitHub Releases）免费下载、在本人设备安装并运行官方安装包用于个人非商业使用，同时补入「本文件未授予任何默示许可，所有未明示授予的权利均由项目所有者保留」（§二.6）。分支 `feat/license-tighten-1461` 的收紧与补回一并落到 `main`，源码许可不因安装包许可放宽。
- **验证**：`check_release.py --selftest` / `--check-version`、`ci_checks.py`、`check_ledger.py`、`check_first_party_headers.py`、`check_license_registry.py`、`check_language_boundary.py`、`check_unsafe_boundary.py` 全绿后打 tag。

## 2026-12-23 · 局部体感小核 `world-sim::body_reflex`（M3.2-S2，`feat/m3.2-body-reflex`）

- **新增内核模块**：`rust/crates/world-sim/src/body_reflex.rs`——8 组 × 8 LIF = 64 神经元、33 输入通道（每组 ≤5）、常量权重表（8–52）与组内阈值倍率（600–1300）、相邻组侧抑制、不应期/适应/恢复；输出 `BodyReadout{ touch, heat, arousal, inhibition, recovery, pain, itch, constraint, reflex }` 9 个 0–100 读数 + `flags{tremor, holding_breath, garment_strain}`。G6 按 S1 盘点拆 `pain`/`itch` 双出，神经元数仍 64。
- **读数口径**：`clamp((组内平均膜电位 + 本组适应量) × 100 / threshold × readout_gain/100, 0, max_readout)` 再过 300‰ 一阶低通——只取膜电位时发放复位会把整组读数打到 0（刺激越强读得越低），加回适应量后随强度单调；偏离与理由见 `docs/M3.2交付.md` §3 与设计稿 v1.72 §11.67「读数整形与权重标定」。
- **接线**：`lib.rs` 导出类型与常量；`PerfParams.body: BodyParams`（`Default`/`validate`/`to_json`/`from_json` 四处），参数含新增 `adapt_step=60`、`adapt_decay_permille=900`；零第三方 crate。
- **快照**：64 膜电位 + 64 上次脉冲 tick + 8 适应量 + 8 上一拍读数 + 8 读数低通 + tick，实测 **578 B**（上限 2 KB），往返逐字节稳定。
- **CLI**：新增 `weilan-cli bench-body [--steps --rounds --input]`，输出单步耗时统计 + 快照字节 + 末端读数；主机实测 debug ≈ 33 µs/步、release ≈ 2.4 µs/步（20000 步 × 9 轮），真机待 S3。
- **测试**：`cargo test -p world-sim --offline` → lib 10 / `body_reflex` 12 / `m3_sim` 12 全绿（确定性、有界不饱和、不应期 5 步、侧抑制、适应后仍可恢复、结构独立性、G6 双出、越界输入、世界真值只读、快照往返、flags、JSON 稳定）。
- **文档**：新增 `docs/M3.2交付.md`；设计稿 v1.72 §11.67 回填实现口径与实测（v1.70/v1.71 逐字未动）；`docs/待做.md` 勾选 `M3.2-BODY-02` 并写落实；私有账本 `M3.2-S2-BODYREFLEX` 登记后销行。
- **验证**：`tools/ci_checks.py`、`tools/check_ledger.py`、许可/代码头/语言边界/unsafe 边界/发布门禁全部 PASS；**未打 tag、未发版**；S3（读数接线 + 真机实测）另开派工单。

## 2026-12-23 · 语料能力缺口盘点（199 条逐条分类，`docs/m3.2-corpus-audit`，纯文档）

- **清单**：新建 `docs/M3.2语料能力缺口清单.md`——只读扫描 `C:\Users\guoli\OneDrive\Desktop\男性` 的 35 个 `.txt`，其中 19 个可按 JSON 解析出 `world_book`，合计 **199 条**逐条分类（一条一行，字段：文件 / 文件内序号 / 条目标题 / 原文摘要 ≤40 字 / 类型 / 接管判定 / 建议落点 / 判断依据 / AI 常见漂移表现）；文件数与条数与派工单逐一核对一致，无差异、未凑数。
- **分布**：类型——状态 74 / 物理 37 / 纯叙事 30 / 阈值 26 / 几何 25 / SNN 7；判定——硬接管 116 / 混合 61 / 仅提示词 22；三张汇总表交叉相加均为 199。
- **能力缺口 8 项**（供 S2/S4）：衣物状态机 `garment`（约 10 条，`world-patch` 现无此路径）、解剖锚点表 `body_topology`（约 12 条）、液体预算与蒸发（6 条）、瘙痒通道（5 条）、布料张力（1 条）、物种/发情设定参数（3 条）、心理/关系常驻字段（19 条）、场景锚点与事件时效（00-04/00-05/00-07 系列）。
- **设计稿 v1.72 回填**：仅改 §11.67 与变更记录——G6 由「疼痛与胀满」扩为「疼痛、胀满与瘙痒」，`BodyReadout` 由 8 个 `i32` 扩为 9 个（增 `itch`），神经元数仍 8×8=64；v1.70/v1.71 逐字未动。
- **`06_男性-双性.txt`**：非单文档 JSON（说明段 + 2 个互斥 `world_book` 模块，1 条 + 15 条），单列「待结构化」节说明格式与处理建议，**未转换、未改后缀**、不计入 199。
- **同步**：`docs/待做.md` 勾选 `M3.2-BODY-01` 并追加盘点落实行（保留原历史行）、`M3.2-BODY-02` 的 `BodyReadout` 由 8 通道改为 9 通道；私有账本 `M3.2-S1-AUDIT` 登记后销行。
- **验证**：不写 Rust/Kotlin、不动 `Cargo`、不新建 crate；`tools/ci_checks.py` 与 `tools/check_ledger.py` PASS；**未打 tag、未发版**。

## 2026-12-23 · S1–S4 排期与体感 64 核设计（`docs/m3.2-body-reflex-draft`，纯文档）

- **设计稿 v1.72 草稿**：新建 `docs/微澜-设计稿-v1.72.md`（未定稿，只含新增章节，其余继承 v1.71；v1.70/v1.71 原文未动）——§11.67 局部体感小核 `world-sim::body_reflex`（8 组 × 8 LIF = 64、`BodyInput`/`BodyReadout` 契约、`PerfParams.body` 参数表、确定性与 <1 ms 预算边界）；§11.68 体感/生理参数个体化（有符号 `pain_arousal_gain ∈ [-1000,+1000]`、阈值/不应期/适应/敏感度一并个体化，设定优先、不纠正不钳制不评判）；§11.69 世界书 → 世界模型接管三层与首批 20 条范围。
- **排期**：`docs/路线图-v0.2与设计稿排期.md` 新增第 7 节 S1–S4（S1 语料盘点 + 64 核设计 12/23–12/27；S2 `body_reflex` 实现约 1 周；S3 接线 + 参数实测并顺带 `M7-PERF-11`；S4 世界书接管首批 20 条与 S2/S3 并行），并说明 W2–W13 已提前交付、`M7-PERF-12` 后置、`v0.1.0` 不打 tag。
- **待做与账本**：`docs/待做.md` 在 v0.2 排期下新增 `M3.2-BODY-01/02/03` 与 `M2.2-LORE-01`（均未开工，判据已写）；私有账本新增 `T-47`（体感 64 核与参数个体化）、`T-48`（世界书三层接管与方法论）。
- **验证**：纯文档改动，无代码与 Schema 变更；`tools/ci_checks.py` PASS（关键文件 29 项、Markdown 本地链接 141 个、秘密扫描 0 命中、跟踪大文件 0）、`tools/check_ledger.py` PASS（制度总账 48 条、在飞活跃 21 个 / 校验行 22 行）；**未打 tag、未发版**。

## 2026-12-23 · 真机收尾补测（`UI-POLISH-01/05/06/07/08`、`M7-PERF-06/10` 完成）

- **真机环境**：Honor PGT-AN10（`AD3J023824001723`，Android 17，1312×2848）；debug APK 由本轮源码重建安装，截图归档 `docs/实机验收-2026-12-22/01`~`37`。
- **UI/真机**：标题衬线系统回退 `NotoSerifCJK-Regular.ttc`、PIL 对比度标题 16.32:1 / 正文 16.18:1（户外强光仪器未测）；软键盘输入/候选/放弃草稿；UI 导入独立世界书并编辑保存；从书架逐卡开始 + 重启恢复；真实 HTTPS `deepseek-flash` 候选采用、飞行模式 `NETWORK_ERROR` 状态保持、重试成功；PiP 未声明/未实现，按 Home 仅退后台全屏。
- **4K/10K 世界书**：4K（4000 条）导入 43.59s、10K（10000 条）约 5 分钟；修复 Android SQLite CursorWindow 单行 2MB 限制（`world-store::load_lorebook_json` 从条目行重建）；`BLUETIDE` 注入命中 `[lore:4000]`/`[lore:10000]`，tap→Mock 705/659ms，候选采用 `rev 0→1`。
- **长会话**：`M7Lore` 50 轮后 101 条（DB `chat_messages=101`、`rev=50`、`memory_summaries=36`）；双向 16 次滑动 849 帧、janky 18（2.12%）、P50 8 / P90 15 / P95 16 / P99 27 ms；输入→键盘 421ms、发送 tap→Mock 484ms。
- **备份/卸载**：导出约 3.7s、28 files、`contains_keys=false`、无密钥；恢复约 3.6s 且修复 UI 未同步（`importBackupContent` 重读库数据并重开当前会话）；非法备份不破坏数据；白露卸载报告清理 card/lorebook/存档，修复 `save_sidecar_files` 漏删 `-journal` 与 `delete_session` 漏删独占存档；再卸载 10K/4K 无 `save_s_*.db`/`-journal` 残留。
- **回归与清理**：`cargo test -p world-store -p world-ffi --offline --lib`：world-ffi 8 passed、world-store 19 passed（新增独立世界书导入、`delete_session` 清理存档与 `-journal` 断言）；临时快照/脚本/构建产物/Mock 进程/adb reverse 清理；`M7-PERF-11/12` 保持未勾；**未打 tag、未发版**。

## 2026-12-22 · 待做项清扫（M2.1 / M3.1 / M6 收口 / M7 收口 / 设计稿 v1.71；`feat/todo-sweep`）

- **M2.1 静态**：`spec/schema/entity-card.v1.json` 新增可选 `body_profile` 对象并移除年龄 `allOf` 强制门；`world-character` 31 tests 全绿（新增 `body-profile.json` 夹具 `l1_tags=["薄肌","精瘦"]`）；`world-core` 旧年龄门测试改为 `entity_card_has_no_intimate_age_gate`；`world-rules` 新增 NPC `body_profile` 映射/未识别字段 `unmapped_fields` 测试。
- **M2.1 动态**：`world-rules::science::PhysiologyState` 新增 `arousal/erection/refractory_minutes/post_orgasm_recovery/energy/sleep_debt/urinary_discomfort/genital_discomfort` 与常量上限，`step_physiology` 实现刺激/衰减/高潮/不应期/精力/睡眠债/不适确定性结算，新增 readouts；新增回放测试 `m21_dynamic_physiology_is_deterministic_bounded_and_replayable`（20 步两次事件逐字一致，状态有界）；`private_fields` 不进入云端请求。
- **M2.1 UI（非真机）**：`LibraryScreens.kt` 移除“未满 18 岁拒绝”文案，新增 `PersonaEditor` 可折叠「体貌与生理 / 仅本地私密 / 完整档案 JSON」分区、中文 JSON 校验提示与合并保存；`:app:compileDebugKotlin --rerun-tasks` 通过；真机截图后置。
- **M3.1-SCI**：新增 `world-rules::science_tables`（物理常数/太阳几何/气温直减/水文/代谢/农业/SIR/材料/化学/泊松十表，整数定点）与 `world-rules::causality`（事件 cause 父子链最多 64 层、自指/环检测）；确定性单测通过。
- **M3.1-WORLD**：新增 `world-sim::world_loop`（天气/土壤/积温/收割/人口/30 日 SIR/粮价贸易民心日循环）；`weilan-cli headless-century` 百年（36500 天）同 seed 两次输出逐字一致；单测 <5 s 且字段有界。
- **M3.1-NEURON**：新增 `world-sim::higher`（`LodPolicy`/`EmotionField`/`RelationshipGraph`/`WorkingMemory`/`select_active_npcs`/只读 `neuron_tick_hint`）；`PerfParams.lod` 与 `SimConfig.max_active_npcs=64`；`bench-neuron` 1k/10k/100k p50 58/515/12,564 µs、active 恒 64；`bench-sim` 复测 1k/10k/100k 峰值 36.3/279.4/2,538.8 MB；神经元只影响焦点排序、不改世界真值。
- **M6 收口**：新增 `world-book-mcp` V2/V3 卡与 Tavo 世界书、`yongsheng-compat-card.json` 夹具（脱敏），`parse_card/validate_card/normalize_card/import_report` 支持回退独立世界书并输出 `repair_suggestions/report_digest/summary`；新增 `deploy/mcp-https/README.md`、`tools/mcp_tls_proxy.js`、`tools/mcp_https_proxy_check.ps1`（`TLS_PROXY_CHECK_OK`，修 Windows 非阻塞分片读）与 `tools/mcp_scale_bench.py`（1200 条世界书 / 8 线程 80 请求 19.7 QPS / `SCALE_BENCH_OK`）；Silly 主题支持 `rgb()/rgba()` 与字体族首项；`weilan-mcp` 22 tests 全绿；真实作者 harness 已用本机 Hermes（DeepSeek）挂载跑通 `initialize → tools/list → resources/read → preview_patch → apply_patch`，并修复 `preview_patch.ops` inputSchema 误声明为 object 的缺陷。
- **M7 收口**：`remove_card` 清 `save_s_<world_id>.db`；候选硬上限 5（`VARIANT_LIMIT` + Kotlin `VariantLimitTest`）；`commit_turn` 自动摘要 30 条阈值（失败不阻塞）；`lint_worldbook` 新增 `HOT_KEY`/`BROAD_KEYWORD`（不改结果集）；`catch_up` 在 `sim_enabled=false` 返回 `SIM_DISABLED`；`import_package` 支持 `type: world` 并默认启用 sim/system；大世界书递归无损去重后以 main 收口读数 10,000 条 P95 约 192–322 ms 为准。
- **设计稿与文档**：新建 `docs/微澜-设计稿-v1.71.md`（并入 M2.1/M3.1/M5.2 主题运行时口径/M7 §15.5 参数与 SNN 唯一运行人口径；v1.70 原文未动）；更新 `docs/待做.md` 勾选与读数、`M6交付.md`、`M7交付.md`、`M7性能基线与参数.md`、`设计稿索引.md`、`路线图-v0.2与设计稿排期.md`、`CI.md`、`README.md`、`CHANGELOG.md`。
- **验证**：Rust 全 workspace 测试全绿（退出 0）；`validate-fixtures` PASS（18 Schema + 3 导入，报告无 diff）；Android `:app:compileDebugKotlin --rerun-tasks`、`:app:testDebugUnitTest --offline`（含 `VariantLimitTest` 与 `MiniJsonTest`/`HttpTransportTest`）通过；fmt/clippy/ci_checks/check_ledger/16KB/许可门禁最终读数见 `docs/待做.md` 与私有账本。**真机类条目按用户口径后置；未打 tag、未发版。**

## 2026-12-22 · M7 收口：世界卡通道 / 候选上限 / 自动摘要 / 递归无损优化 / 存档级联清理

- 世界卡（`M7-PERF-08`）：`world-card` 识别 `type:"world"`（或 `schema_version=1 + world_id`）并校验导入，`card_id=world:<world_id>`、`kind=world`、`format_version=world-card-v1`；`world-ffi::create_world` 从卡详情推导 `sim_enabled/system_enabled` 并写入 `initial_state`（时间/地点/天气）；`catch_up` 用 `SimTickInput::idle()`、注册 `system_entities`（`rules` 数组或 `system_rules` 扩展）并合并多 tick 事件一次提交；`PlayerView` 输出 `weather`。高档 Honor PGT-AN10 真机已验证：世界卡导入 `warnings=0`、建会话、离线补算 60 分钟（`tick=60`、`rev 0→60`）、系统事件 3 条、挂件角标 3 与弹出面板、完整世界页。
- 角色卡补算（`M7-PERF-09`）：`WorldScreen` 仅 `simEnabled` 会话显示「离线补算」；`WeilanState.catchUp` 与 FFI `catch_up` 对未启用 sim 的会话返回 `SIM_DISABLED`。真机确认角色卡世界页仅剩「刷新」、`rev` 保持 61。
- 候选与摘要（`M7-PERF-03`）：`generate_variant` 按 `PerfParams.max_variants_per_draft=5` 返回 `VARIANT_LIMIT`（真机 1/1→5/5，第 6 次提示「候选已达上限（单草稿最多 5 个）…」并保持 5/5）；`commit_turn` 在非系统消息 >30 时自动调用 `try_update_summary`（保留 12 条，失败不阻塞）。
- 卸载卡级联（`M7-PERF-02`）：`world-store::remove_save_files` 删除 `save_<id>.db`/`-wal`/`-shm` 与 `snapshots/<id>/`；FFI `remove_card` 清理被卸载会话独占存档并返回 `session_save_ids_removed` / `session_save_files_removed` / `session_save_cleanup_errors`；`bench-store` 复测 `leftover_save_dbs=0`、`save_s_w1.db` 已删。
- 大世界书（`M7-PERF-04`）：`query_lore` 递归阶段跳过同父正文的后续父条目（结果集/顺序/轨迹/预算/概率/时效语义不变）；`weilan-mcp::lint_worldbook` 新增 `HOT_KEY` warning（单关键词命中 ≥2 条且 ≥10% 条目）；复测 10,000 条 P95 3,758→约 192–322 ms（12–20×），4,000 条约 61–115 ms。
- Android 错误提示：`KernelException.detailCode` 改取 `detail_code`，`WeilanState.errText` 用 `ErrorText` 映射 `VARIANT_LIMIT` / `SIM_DISABLED`；`WorldScreen` 显示来自世界卡 `initial_state` 的天气与地点。
- 文档与边界：新增 `docs/M7性能基线与参数.md` §7、`docs/M7交付.md` §7；同步 `docs/待做.md`（`M7-PERF-02/03/04/08/09` 关闭，`05/06/07` 保留）、`docs/代码结构.md`、`README.md`；设计稿 v1.70 未改；零第三方 Rust/Gradle/Python 依赖；不改 Rust 内核契约/FFI 方法表/SQLite Schema/世界书 `value`；**未打 tag、未发 v0.1.0**。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings`、`cargo test --workspace --all-features --offline`（189 passed / 0 failed，WMI 无沙盒进程）、`validate-fixtures`、Gradle `:app:testDebugUnitTest :app:lint :app:assembleDebug`、Python 门禁全部通过（详见 `docs/M7交付.md` §7）。

## 2026-12-22 · M7 真机补测（Honor PGT-AN10：关键路径 / 1000 条世界书 / 多候选 / 断网重试）

- 真机环境：Honor PGT-AN10（`AD3J023824001723`，Android 17，1312×2848），`com.weilan.app` `0.1.0 DEBUG`（debug APK 34,292,227 B，20:18:36 `adb install -r` 安装）；连接为本机回环 Mock（`adb reverse tcp:18080 tcp:18080` → `http://127.0.0.1:18080/v1`，固定非流式回复，**非真实 HTTPS**）；帧统计用 `adb shell dumpsys gfxinfo com.weilan.app`，会话 DB 经 `run-as ... cat` 拉回主机 Python `sqlite3` 只读核对。
- 启动/打开会话：冷启动 5 次 562/551/539/547/554 ms（P50 551，P95 562 ms）、热启动 36/32/46/33/40 ms（P95 46 ms）；打开会话（白露，5 次）单帧 101/93/93/97/113 ms（P95 113 ms）；M7Lore（1,000 条目 + rev 61）单帧 150 ms；首次空数据从书架进阅读页 7 帧、janky 2（28.57%）、P95 150 ms。
- 大世界书（`m7-lore-card.json` 1,000 条目，605 kB）：导入完成提示约 14.5 s（含 UI/DB，非精确 API 计时），`content.db` 3,911,680 B（2 卡 + 1,001 条 `lore_entries`），会话存档 DB 143,360 B；发送/重生成 tap→Mock 352–530 ms（白露小世界书重生成 34–54 ms）；`dock` 键命中 100 条，按 `grp-0`/`grp-10` 包含组各取 1 条 → 实际注入 2 条 / 422 字（`sys_chars=583`、`req_chars=776`）；扫描窗口含 `dock` 时发送 `lore0550` 仍注入同 2 条。帧统计：重生成 54 帧/janky 4（7.41%）/P95 24 ms；发送 59 帧/janky 7（11.86%）/P95 29 ms；提交 18 帧/janky 12（66.67%）/P95 34 ms，`rev 0→1`。
- 多候选与零副作用：「继续写」候选 1/1→6/6，无 5 上限提示/截断（真机确认 `M7-PERF-03` 未强制）；候选 6/6 时 DB：`save_meta.current_rev=1`、`world_state.rev=1`、`chat_messages=3`、`event_log=1`、`turn_drafts.draft-000002=ready`、6 个 `reply_variants`；放弃后 `discarded`，rev/消息/事件不变。
- 真机失败演练（本地回环 Mock 停服，非 HTTPS）：发送 `failtest` 约 5,009 ms 提示「网络不可用或连接失败，请检查网络后重试（NETWORK_ERROR）」+「生成失败，状态未变」，无候选、`rev` 保持 61；恢复 Mock 点「重试」生成候选 1/1（未提交，`rev` 仍 61），放弃后 DB `draft-000003=discarded`、`chat_messages=3`、`world_state.rev=61`、`system_events=0`。
- 世界页与缺口：Android 导入 `spec/fixtures/world-card.v1.json`（`type: world`）返回「暂不支持该格式」（`import_package` 仅认 `chara_card_v2/v3`）→ 真机无 sim 启用会话，单回合本地推演（NPC/系统事件）、挂件弹出、完整世界页【未验证】（`M7-PERF-08`）；角色卡会话世界页打开 49 帧/janky 2.04%/P95 10 ms，但「离线补算 60 分钟」仍可点：`tick=61 时钟=60 分钟；core=0；readouts=0`，`rev 1→61`，`system_events=0`、无挂件（与“不启用世界页”提示矛盾，`M7-PERF-09`）。
- 稳定性：`logcat -b crash -d` 无 `com.weilan`；`logcat -d -t 800` 无 `FATAL EXCEPTION`/`ANR in`；`dumpsys activity processes` 正常前台进程无 ANR；无 ANR/冻屏，但发送/提交存在短时 janky（P95 34 ms）记为体验观察。
- 文档：更新 `docs/M7性能基线与参数.md`（§1/§2/§3.5/新增 §3.6/§5/§6）、`docs/M7交付.md`（§0/§1/§2.4/新增 §2.5/§3/§4/§5/§6）、`docs/待做.md`（更新 `M7-PERF-01/03/06`，新增 `M7-PERF-08/09`）、`docs/设计稿索引.md`、`README.md`；设计稿 v1.70 未改；私有账本登记并销行 `M7-DEVICE-BENCH`。**仅文档改动，不改源码/FFI/Schema/世界书 value、不引第三方依赖；仍未打 tag、未发版。**

## 2026-12-22 · unsafe 边界 CI 门禁

- 新增 `tools/check_unsafe_boundary.py`（纯 Python 标准库）：扫描 `rust/` 下全部已跟踪 `.rs` 文件，白名单外任何可执行代码中的 `unsafe` 直接判红（注释说明不算）；白名单仅限 `world-ffi/src/jni.rs`、`world-ffi/src/android_sqlite.rs`、`world-store/src/sqlite_ffi.rs`、`world-store/src/sqlite_loader.rs` 四个 FFI / 动态加载薄层。
- CI `discipline` job 增加 `--selftest` + 实检步骤；`tools/ci_checks.py` 关键文件清单、`docs/CI.md` 与 `tools/README.md` 同步登记。
- 验证：`check_unsafe_boundary.py --selftest` 5/5 通过、实检 90 个 Rust 文件通过；`ci_checks.py`、`check_first_party_headers.py`、`check_license_registry.py`、`check_ledger.py` 全部通过。

## 2026-12-22 · M7 性能与打磨（参数校准 / 压测基准 / 故障与恢复演练 / 真机未测）

- 参数目录：新增 `world-sim::params`（`PerfParams`，`schema_version=1`，内嵌 `SimConfig`），集中 §15.5 的性能参数：`context_budget_ratio=0.85`、`max_recent_messages=12`、`summary_trigger_messages=30`、`summary_keep_recent=12`、`lore_scan_messages=6`（上限 20）、`lore_max_hops=2`、`lore_budget_chars=4000`、`narrate_lore_budget_chars=1200`、`author_note_depth=2`、`knowledge_budget_ratio=0.15`、`max_variants_per_draft=5`、`snn_fallback_status`；`validate` / `to_json` / `from_json` / `recommended()`（当前 `recommended == default`，未实测项不调），3 项单测。
- 基准与演练工具：`weilan-cli` 新增 `m7-params`、`bench-lore`、`bench-sim`、`bench-store`、`llm-drill`（`rust/bins/weilan-cli/src/m7_bench.rs`，新增第一方路径依赖 `world-ffi`、`world-narrate`，零第三方 crate）；新增 `tools/m7_perf_bench.py`（纯 Python 标准库，回环 HTTP Mock 故障服务 + 进程峰值内存采样）。
- 压测读数（【合成压测】主机 Windows 11 release）：世界书 1k/4k/10k 条 P95 20.4 ms / 503.8 ms / 3,758.2 ms，注入恒 3,948/4,000 字；NPC 1k/10k/100k 注册 17.5 ms / 154.2 ms / 1.79 s，tick P95 31.7 ms / 343.2 ms / 3.38 s，峰值内存 33 MB / 275 MB / 2.65 GB；`bench-store` 5 候选零副作用（`rev==0`）、60 回合 P95 55.8 ms、存档 508 KB；备份导出 5.4 ms 且 `contains_api_key=false`、恢复 9.7 ms 后 `rev=61`/123 条消息一致、三类失败路径不破坏数据；卸载卡后残留 `save_s_w1.db`（记 `M7-PERF-02`）。
- 故障演练（【Mock】本机回环）：12/12 通过——正常/SSE、SSE 截断、HTTP 500/401、坏 JSON、429×2 后成功（3 次到服务端）、持续 429 达重试上限、超时 1 s、超时中取消 300 ms、连接拒绝、`https://` 拒绝不降级；失败不写状态/不伪造候选由既有回归测试覆盖。
- 性能与稳定性修复（不改契约/FFI/Schema/世界书 `value`）：`world-lore::query_lore` 内部索引化（4,000 条一例 >6 分钟 → 15.6 s）；`world-rules::register_lore_npcs` 绑定表批量写回（10 万 NPC 注册 6 分钟未完成 → 1.79 s）；`world-store` 的 `execute_batch`/WAL 校验/`VACUUM INTO` 改 `prepare_v2 + step` 循环；测试临时目录回退 `rust/target/*-test-tmp`（`world-ffi`、`world-narrate`、`world-patch`、`world-sim`、`weilan-mcp`、`weilan-mcp-bin`）。
- 真机：高档 Honor PGT-AN10（`AD3J023824001723`）本轮未连接、无模拟器与中/低端设备 → 三档 Android 真机基准、关键路径 P95、挂件弹出响应、ANR/卡顿、真实 HTTPS/切网全部【未验证】，未用主机合成读数冒充真机。
- 文档：新增 `docs/M7性能基线与参数.md`、`docs/M7交付.md`；同步 `docs/待做.md`（`M7-PERF-01`~`07`）、`docs/代码结构.md`、`docs/设计稿索引.md`、`README.md`；设计稿 v1.70 原文未改；私有账本登记并销行 `M7-PERF`。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings`、`cargo test --workspace --all-features --offline`（179 passed / 0 failed，WMI 无沙盒进程；工具 shell 注入沙盒 DLL 仍干扰直接 SQLite 写盘）、`validate-fixtures`、`gradlew --no-daemon :app:testDebugUnitTest :app:lint :app:assembleDebug`、`ci_checks.py`、`check_first_party_headers.py`、`check_license_registry.py`、`check_license_assets.py --artifact`、`check_16k_alignment.py --artifact`、`check_ledger.py --selftest` + 实检全部通过。**本轮未打 tag、未发版**；v0.1.0 版本号复核、release 构建与 GitHub Release 待用户确认后执行。

## 2026-12-22 · M6 作者侧工具链（weilan-mcp / weilan-mcp-bin / 无头 CLI）

- 新增 `weilan-mcp` crate：JSON-RPC 2.0 / MCP 协议面（`initialize`、`ping`、`tools/list`、`tools/call`、`resources/list`、`resources/templates/list`、`resources/read`、`prompts/list`）；`McpServer` / `ToolRouter` / `Transport` 抽象 / `AuditLog`；13 条 `weilan://spec/...` 只读规格；38 个作者工具覆盖内容包、卡（V2/V3/PNG `chara`/`ccv3`）、世界书 lint/classify/query、关系图 DOT 与 upsert、`preview_patch`/`apply_patch`/`diff_pack`、`run_scenario`/`simulate_tick`/`import_report`、主题 token/资源/预览/Silly CSS 变量转换/bundle/export/挂接/删除与 `audit_tail`。
- 安全与复用：工作区发现 `save_*.db` 直接拒绝；相对路径白名单拒绝绝对路径、`..`、隐藏段、`.db`、`save_*` 与符号链接逃逸；不提供裸 SQL、不执行外部 CSS/JS/STscript、不调用 LLM；校验复用 `world-card` / `world-lore` / `world-sim` / `world-theme`；非法 patch 拒绝且不落库并写 `audit/audit.jsonl`；apply 支持 `base_sha256` 冲突拒绝、dry-run、备份与 applied 归档。
- 新增 `weilan-mcp-bin` 启动器：默认 stdio（无监听端口、stdout 仅协议、日志 stderr）；回环 HTTP（`--http 127.0.0.1:<port>` / `::1`，token + Host/Origin 校验，无 CORS 通配，端口文件不含 token）；局域网/远程 HTTP 默认关闭、需 `--allow-lan` + `--allow-origin`，明确未内置 TLS 并建议反向代理/Tailscale/SSH 隧道；`--headless` 跑通「读规格 → 校验 V2/V3 卡 → 重新提议/拒绝非法补丁 → preview/apply → 推演 3 回合 → 导出卡」。
- 零第三方依赖：仅 std + workspace 路径 crate；未新增 Gradle/第三方依赖。新增 `rust/bins/weilan-mcp-bin/tests/cli.rs` 真实子进程测试 4 项通过，`weilan-mcp` 单测 17 项通过；新增 `docs/M6交付.md`，同步 README、`docs/代码结构.md`、`docs/设计稿索引.md` 与私有账本在飞行。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings`、`cargo test -p weilan-mcp -p weilan-mcp-bin --offline`、`validate-fixtures`、`ci_checks.py`、`check_first_party_headers.py --selftest/实检`、`check_license_registry.py --selftest/实检`、`check_license_assets.py --selftest --artifact`、`check_ledger.py --selftest/实检` 通过。`cargo test --workspace --all-features --offline --no-fail-fast` 仍因既有环境问题在 `world-ffi`/`world-narrate`/`world-patch`/`world-sim`/`world-store` 失败（临时目录 PermissionDenied / SQLite 动态加载），未伪造全 workspace 全绿。未做 TLS、未接入真实 Claude Code/Codex/Cursor 客户端端到端挂载。
## 2026-12-22 · 账本私有化（T-43）

- 制度总账与在飞表实际内容移入同级私有侧 `..\_weilan-private\docs\`（本机 `C:\Users\guoli\AndroidStudioProjects\_weilan-private`），公开仓同名文件改为占位并注明去向，禁止再往占位文件里补 T-xx 条目或任务行。
- `tools/check_ledger.py` 改为自动优先读私有侧（`WEILAN_PRIVATE_ROOT` 可覆盖）；GitHub CI 没有私有侧时明确打印 `[SKIP]` 并退 0（同主仓口径，不伪造 PASS）；新增 `--selftest` 用例覆盖「占位＋私有侧缺失 → SKIP」「占位＋私有侧存在 → 照常校验引用」。
- 同步 `AGENTS.md`、`README.md`、`CLAUDE.md`、`docs/开工纪律.md`、`docs/工作纪律.md`、`docs/CI.md`、`tools/README.md`；私有侧制度总账新增 T-43，在飞表登记 `LEDGER-PRIVATE`。
- 验证：`check_ledger.py --selftest`、`check_ledger.py`（私有侧可用）、`WEILAN_PRIVATE_ROOT` 指向不存在目录时 SKIP、`ci_checks.py`、`check_first_party_headers.py`、`check_license_registry.py` 全部通过。

## 2026-12-22 · M5.1 Android UI/UX v2「日光纸」视觉对齐收口

- 字体与层级：`WeilanTheme.kt` 补齐设计稿色板 token、`WeilanSerif` / `WeilanSans` 与 `WeilanType` 标题/正文/辅助层级；正文 15sp 起、行高约 1.9。
- 组件与图标：`WeilanComponents.kt` 统一卡片/hero/输入框/按钮/弹层/气泡等圆角与描边，新增 Canvas 线性 `LineGlyph`（返回、更多、加号、关闭、搜索、刷新、发送、勾选、编辑、箭头）与 `IconBtn` / `PrimaryIconButton` / `Notice(tone)` / `ComposerInput` / `WeilanHeroCard`。
- 页面头部与首页：`WeilanShell.kt` 按故事/世界/库/设置分别渲染头图与标题，不再共用「微澜 ZG Kernel」大标题；`StoryScreens.kt` 对齐当前故事大卡、最近故事筛选/列表、空态与「从书架开始」态；阅读页全屏无底栏，候选弹层与输入栏对齐设计稿。
- 库四段与世界页：`LibraryScreens.kt` 对齐角色卡/世界书/提示词/人物四段、就地展开编辑与卸载确认弹层；`WorldScreen.kt` 补齐维护说明、时间/地点、Canvas 地图占位、在场/系统事件/关系，移除原始 `time:/location:` 调试输出并修正「主视角」判定；不出现「世界模型」。
- 设置与许可：`SettingsScreens.kt` 按模型连接/阅读外观/数据/系统与关于分组卡片；修复许可与声明子页读取路径（`assets/licenses/$name`），真机许可正文正常显示。
- 体验修复：`WeilanState.kt` 启动时恢复 `list_sessions.current` 当前故事；`WeilanWidget.kt` 浮窗默认锚定右下角，避免遮挡状态栏与页面标题。
- 验证：`:app:compileDebugKotlin :app:testDebugUnitTest :app:assembleDebug` 通过；`ci_checks.py`、`check_first_party_headers.py`、`check_license_registry.py`、`check_license_assets.py`、`check_ledger.py` 全部通过；真机 `AD3J023824001723`（1312×2848）逐屏截图归档于 `docs/M5.1-screenshots/`，明细与未验证项见 [`docs/M5.1交付.md`](docs/M5.1交付.md)。遗留视觉差距与未验证项已登记到 [`docs/待做.md`](docs/待做.md)（`UI-POLISH-01` ~ `UI-POLISH-08`）。

## 2026-12-22 · UI/UX v2 真机复验与三处回归修复

- 真机（Honor PGT-AN10 / Android 17）安装最新 Debug APK 复验 UI/UX v2：四底栏、故事页/库页、阅读页消息气泡与草稿恢复均正常，SQLite 数据与旧会话完整保留。
- 修复三处 UI/UX v2 回归：① 阅读页候选区新增「采用」按钮（调用 `commitSelected()`），提交后世界 `rev` 递增且消息落库；② 阅读页角色标签与气泡兼容内核返回的 `user/assistant/system`（玩家气泡右对齐），库页角色显示正常；③ `WeilanState.httpMessages` 将 `user` 映射为 `user`（原只识别 `player`，导致玩家历史消息被当成 assistant 发给模型）。真机复测请求角色序列为 `system / assistant / user / assistant / user / assistant / user`，候选生成与提交 `rev=2、rev=3` 均成功。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features --offline -- -D warnings`、`cargo test --workspace --all-features --offline`（158 passed / 0 failed）、`validate-fixtures`（M0 报告无 diff）、`ci_checks.py`、`check_ledger.py --selftest`、`check_ledger.py`、`check_16k_alignment.py --selftest/--artifact`、`gradlew --no-daemon testDebugUnitTest lint assembleDebug` 全部通过。

## 2026-12-22 · 第一方代码头与专有声明门禁

- 为全部第一方源码、构建脚本、工具脚本、CI 配置、Manifest 与 XML 资源补齐统一文件头：版权声明 `Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.` + 「本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。」；保留原有的职责/口径/依赖边界说明并补充测试与构建脚本说明。
- 第三方 `gradlew`、`gradlew.bat`、`gradle/wrapper/*`、`rust/Cargo.lock` 不盖第一方章，避免把专有声明误加到第三方文件上。
- 新增 `tools/check_first_party_headers.py`（纯 Python 标准库）：核对第一方代码头与 shebang/coding/XML 声明位置，支持 `--fix` 补头；`--selftest` 覆盖合规判绿、缺头、只写一半、补头保 shebang、shebang 错位。CI `discipline` job 新增「第一方代码头门禁（自检 + 实检）」；`docs/制度总账.md` 新增 T-41，`docs/CI.md`、`tools/README.md`、`README.md` 同步；`AGENTS.md`、`docs/开工纪律.md`、`docs/工作纪律.md` 写入硬性提醒：先写文件头/声明、职责变化同步更新、第三方不盖第一方章且新增依赖必须登记。
- 新增 T-42 收工打扫与磁盘纪律：清理自己的临时脚本/截图/日志/下载/测试目录/构建中间产物，回执写 C 盘可用空间前后，C 盘紧张时优先清自己的构建缓存，禁止 `git clean -fdx`、清全局缓存或动用户/他人文件；同步 `AGENTS.md`、`docs/开工纪律.md`、`docs/工作纪律.md`。
- 验证：`check_first_party_headers.py --selftest` 与实检通过（127 个第一方文件）；`ci_checks.py`、`check_license_registry.py`、`check_ledger.py` 通过。

## 2026-12-22 · UI/UX v2「日光纸」落地 Compose 与代码结构整理

- Android UI 重构为「日光纸」四底栏：**故事 / 世界 / 库 / 设置**，阅读页改为全屏推送页（无底栏），候选未提交区、输入区固定底部并适配输入法安全区；新增 `WeilanTheme.kt`、`WeilanComponents.kt`、`WeilanShell.kt`、`StoryScreens.kt`、`WorldScreen.kt`、`LibraryScreens.kt`、`SettingsScreens.kt`、`WeilanWidget.kt`，`MainActivity.kt` 收敛为入口。
- 高频微调：角色卡/世界卡、世界书条目、提示词槽位、人物均「点开就地编辑、保存并收起、下一回合生效」；角色卡新增作者备注、备用开场白、卡版本；世界书条目可增删并微调备注、位置/深度、包含组、递归（0–2 跳）、时效（Sticky/Cooldown/Delay）、正则关键词、概率与优先级；卸载即彻底删除卡、绑定世界书、存档与关联数据，不保留原件。
- 内核补口：`world-store` 扩展 `update_lore_entry` 策略字段、新增 `create_lore_entry` / `delete_lore_entry`、扩展 `update_card_fields`；`world-ffi` 新增对应方法与 `query_lore_preview`，由微澜内核统一裁决哪些世界书条目进入提示词（关键词/常驻、递归、包含组、概率、时效、优先级与预算）；Android `WeilanState` 改为调用该 FFI，不再在 Kotlin 复制世界书规则。
- 术语与说明：用户可见文案统一为「故事 / 库 / 设置 → 模型连接 / 由微澜维护 / 由微澜校验后结算」，不出现「世界模型」；所有 Kotlin 文件头补齐「本文件职责 / 口径 / 依赖边界」；新增 [`docs/代码结构.md`](docs/代码结构.md) 记录文件地图、四底栏关系、微调字段与生成数据流；README 同步 UI/UX v2 已落地与许可阅读入口。
- 验证：`gradlew :app:compileDebugKotlin :app:testDebugUnitTest :app:assembleDebug` 通过；`cargo check --workspace` 通过；`cargo test -p world-lore` 8 passed / 0 failed；`check_license_registry.py` 与 `check_license_assets.py --artifact` 通过。Windows 本机 `world-store` / `world-ffi` 的 SQLite 引擎测试仍受系统 SQLite 加载限制（`no such table: schema_migrations` / 临时目录拒绝访问），未在本次改动中绕过；新 UI 尚未完成真机复验。

## 2026-12-22 · 新增依赖与许可证登记门禁（尽量不用第三方）

- 新增 `licenses/dependencies.json`：机器可读登记表，登记当前 10 个 Gradle 依赖坐标、2 个构建插件与 1 份许可证正文（含 SHA256）；规则明确「尽量不用第三方，新增任何依赖/许可证正文必须先登记」。
- 新增 `tools/check_license_registry.py`（纯 Python 标准库）：核对 Gradle 依赖/插件与登记表双向一致、`licenses/*.txt` 双向一致与 SHA256、`THIRD-PARTY-LICENSES.md` / `licenses/README.md` 登记文字；`rust/Cargo.lock` 出现 `registry+`/`git+` 直接判红；动态/非字面量 Gradle 依赖直接判红防绕过；`--selftest` 用合成正负例验证「已登记判绿、新依赖/新许可证/第三方 Rust crate/新插件均判红」。
- `THIRD-PARTY-LICENSES.md` 补齐精确 Maven 坐标、Kotlin Compose 编译器插件 id 与 T-40 变更规则；`licenses/README.md`、`tools/README.md`、`docs/CI.md`、`docs/制度总账.md`（新增 T-40）、`docs/在飞.md`（LICENSE-REG 已销）同步。
- `.github/workflows/ci.yml` 的 `discipline` job 在 `ci_checks.py` 后新增「许可证与依赖登记门禁（自检 + 实检）」；未新增任何第三方依赖。
- 验证：`check_license_registry.py --selftest` 与实检通过（10 个 Gradle 依赖、2 个构建插件、1 份许可证正文；Rust 第三方来源 0 个）。

## 2026-12-22 · APK 许可文本随包 CI 门禁

- 新增 `tools/check_license_assets.py`（纯 Python 标准库）：检查 APK 内 `assets/licenses/LICENSE-weilan.txt`、`THIRD-PARTY-LICENSES.md`、`Apache-2.0.txt` 齐全、非空、与仓库真源逐字节一致且 Apache 正文 SHA256 未漂移；`--selftest` 验证缺文件/空文件/旧内容/无资产均判红。
- `.github/workflows/ci.yml` 的 Android job 在 `assembleDebug` 后新增「许可文本随 APK 门禁」步骤（`--selftest` + `--artifact`）；`docs/CI.md`、`tools/README.md`、`docs/制度总账.md` 新增 T-39，`docs/在飞.md` 登记 LICENSE-CI 并已销。
- 验证：`check_license_assets.py --selftest`、`--artifact 'app/build/outputs/apk/debug/*.apk'` 通过（1 个 APK，3 项许可文本齐全且与真源一致）；`ci_checks.py`、`check_ledger.py`、`check_ledger.py --selftest` 通过。

## 2026-12-22 · 许可证与第三方声明（第一方收紧为保留所有权利）

- 根 `LICENSE`：第一方代码（`app/**`、`rust/**`、`spec/**`、`tools/**`、`.github/**`、`docs/**` 与仓内配置、第一方图标/文案）明确为「保留所有权利」；未经书面许可不得复制、修改、再分发、再许可、出租、出售或商用；允许 GitHub 浏览、本地克隆阅读检索、在本人设备安装官方包；不得自行从源码构建/反向工程（法律强制允许除外）。
- 新增 `CLA.md`：外部贡献须签个人版 CLA（版权许可 + 再许可/relicense + 专利许可）；新增 `THIRD-PARTY-LICENSES.md` 与 `licenses/Apache-2.0.txt`、`licenses/README.md`：登记 AndroidX / Compose / Kotlin / Gradle Wrapper（Apache-2.0）、Rust 标准库（MIT OR Apache-2.0，选用 Apache 正文）、JUnit（EPL-1.0，仅测试期不随包）、系统 SQLite（Public Domain 平台库）；`rust/Cargo.lock` 仍仅 14 个本地包、无第三方 crate。
- `app/build.gradle.kts` 新增 `syncLicenseAssets`（`preBuild` 触发），把 `LICENSE`（改名 `LICENSE-weilan.txt`）、`THIRD-PARTY-LICENSES.md`、`licenses/*.txt` 同步到 `assets/licenses/` 随 APK 打包；M5 尚未加应用内阅读页，待 UI/UX v2 定稿接「设置 → 关于 → 开源许可」。
- `tools/ci_checks.py` 新增「许可口径」门禁：校验 `LICENSE` 的保留所有权利/CLA 指引、`CLA.md` 再许可条款、`THIRD-PARTY-LICENSES.md` 的随包名与 Apache 申明、`Apache-2.0.txt` SHA256、`app/build.gradle.kts` 的许可资产装配；`docs/制度总账.md` 新增 T-38；`.gitattributes` 固定许可文件 LF 换行。
- 验证：`tools/ci_checks.py`、`tools/check_ledger.py --selftest`、`tools/check_ledger.py`、`assembleDebug` 与 APK 内 `assets/licenses/` 清点（见本轮交付记录）；未新增、未改动任何第三方依赖。

## 2026-12-22 · M5 Android Compose 客户端与手写 FFI 接入（M5-UI，真机核心链路已验证）

- Android 工程：根 Gradle 9.6.0 / AGP 9.4.0 / Kotlin Compose 2.2.10；`app/`（`compileSdk=37`、`targetSdk=37`、`minSdk=28`、`abiFilters=["arm64-v8a"]`、`versionName=0.1.0`）；`cargoBuildAndroid` + `syncNativeLib` 用 NDK 27 交叉编译 `world-ffi` 为 `libworld_ffi.so`，固定 16KB 页对齐链接参数。
- Compose 客户端（`app/src/main/java/com/weilan/app/`）：`MainActivity` 5 页签（Sessions / Chat / World / Cards / More）＋ Persona / Theme / Connection / Prompt / Backup / System 子页；候选 Swipe/提交、分支/检查点/rollback、消息编辑/排除/删除、卡导入卸载、备份导出导入、系统挂件（Canvas 地图、可拖动挂件）；自制 `MiniJson` 与 `HttpTransport`（HTTPS 不静默降级，明文仅限 localhost/127.0.0.1/10.0.2.2）。
- 原生桥（`com.weilan.kernel`）：`NativeBridge` 调 JNI；新增 `AndroidSqliteBridge` 用官方 `SQLiteDatabase` 承接内核 SQLite C ABI（ADR-0006）。
- Rust 后端：`world-ffi` 改为 `rlib + cdylib`，手写 C ABI/JNI 薄桥（ADR-0005），51 个 JSON 方法覆盖会话/世界、回合候选提交、消息编辑、检查点/分支/rollback、Persona、系统事件、连接/提示词档案、卡导入卸载、主题、备份、`catch_up`/`sim_tick`；`world-store` 新增 `branch_copy_to`/`set_meta_value`/`delete_meta_value`/`reassign_session_messages` 与 Android `@self` SQLite 加载；`world-theme` 最小实现（2 tests）；`world-ffi` 新增 3 tests（含完整流程）。
- 门禁：`tools/check_16k_alignment.py` 与 CI Android job（`assembleDebug` 后检查 APK 内 `.so` 16KB 对齐）＋ `docs/CI.md`、`docs/制度总账.md` T-32/T-33、`docs/ADR-0005`、`docs/ADR-0006`、`docs/M5交付.md`。
- 验证：Rust `fmt` / `clippy -D warnings` / `cargo test --workspace --all-features --offline` **158 passed / 0 failed**；`validate-fixtures` PASS 且 M0 报告无 diff；`ci_checks.py` / `check_ledger.py --selftest` / `check_ledger.py` 退出码 0；Android `testDebugUnitTest lint assembleDebug` 通过（MiniJson 4/0、HttpTransport 7/0）；16KB 对齐门禁通过。**真机（Honor PGT-AN10 / Android 17）已验证**：SQLite 桥生效（首屏不再「本地存储读写失败」）、重启持久化、Persona 创建、连接档案、Mock LLM 候选生成与提交、角色卡导入并开始故事、分支/检查点、整包备份生成；真机阶段修复「未提交草稿重开未恢复 + BUSY 误映射」与「分支消息未迁移到子会话」两个缺陷。未验证项：真实云端 HTTPS、备份恢复选择器、世界卡探索 10 分钟长测。

## 2026-12-21

- 初始化微澜仓库：按主仓证道（zhengdao）的纪律建立 `AGENTS.md`、`docs/工作纪律.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`docs/在飞.md`、`docs/设计稿索引.md` 与 `tools/preflight.py`、`tools/hooks/pre-commit`。
- 设计基线：微澜设计稿 v1.70（SillyTavern 生态对齐与简化边界）。

## 2026-12-22 · M3 世界推演（M3-SIM）

- `world-sim`（零第三方依赖，`#![forbid(unsafe_code)]`）：混合世界模型运行时——`SimConfig`（默认 tick 1 世界分钟、焦点半径 300000cm、焦点上限 8、LIF 阈值/泄漏/不应期 3、fan-in 上限 8、RateField 泄漏/慢自兴奋/延迟 2 tick 等，全部可序列化可调）；`NeuronRegistry`（一个 NPC = 一个居民代理神经元，`BTreeMap` 稳定序，实现 `NeuronSink`）；`RateField` 全量背景（泄漏 + 慢自兴奋带地板 + 延迟自连接）；`SpikeField` 稀疏 LIF 焦点（只更新焦点集合、放电只改激活/排序不改世界事实）；`SnnRanker`（分数降序、同分 `node_id` 升序）；`FocusScheduler`（确定性队列 + 焦点选择，LOD 仅为背景/焦点调度分层，**不做低端关闭 SNN 降级开关**）；`sim_tick` / `advance_ticks` / `catch_up` 离散推进；`commit_sim_outcome` 独立 sim/settlement 单事务；`SimState` 可序列化随存档持久化。
- `world-rules`（零第三方依赖，`#![forbid(unsafe_code)]`）：`RuleRegistry::default_reality()` 现实通用规则 + `register_themed_rule` 题材规则挂载；世界书 NPC 解析（`parse_npc_entry` / `register_lore_npcs` / `unregister_lore_npcs`，缺字段留白/软设定、映射报告含来源、卸载清理无残留）；NPC 自治（日程/状态/事件写日志，玩家不可见事件不进 `PlayerView`）；SystemEntity 解析与结算（`settle_system` / `settle_all_systems`，Schema 合法 `SystemEvent`、`dedupe_key` 唯一、冷却/上限、真实数值与显示文案分离、未声明规则无结算权）；`update_physiology`（有界、不改静态档案、未填不补造）；`evaluate_relationship`（复用 M2 `RelationshipTrack` 与 `match()`，4 不可逆、X→4′ 三条件）；`PerceptionFilter` / `build_player_view` / `learn_event_from_log`（`PlayerView` 可转 M4 `StateSlice`）；`science` 六类确定性原语（定点/单位、`FixedClock` + 显式 dt、几何、环境、生理读数、`WorldRng` 概率表）。
- `world-store` v4：`save_<id>.db` 增 `sim_state` 与 `system_events`（`dedupe_key UNIQUE` + 索引）；`Tx::{save_sim_state, insert_system_event}`；`SaveStore::{load_sim_state_json, load_system_events, system_event_dedupe_keys, system_event_count}`；旧 v1/v2/v3 库自动升级；原迁移链长度断言同步改为 4。
- 夹具：新增 `spec/fixtures/sim/{world.json,npcs.json,system-entity.json,relationships.json}`；未改 M0 manifest。
- `weilan-cli`：新增 `sim-smoke` 无头验收命令（`--fixture-dir` / `--ticks` / `--seed` / `--no-player-action`），不调 LLM、不联网。
- 测试：新增 16 个（world-rules 8、world-sim 7、world-store v4 1）；门禁 `fmt`/`clippy -D warnings`/`cargo test --workspace --all-features --offline` **147 passed / 0 failed**、`validate-fixtures` PASS 且 M0 报告无 diff、`ci_checks.py`/`check_ledger.py --selftest`/`check_ledger.py` 退出码 0；`rust/Cargo.lock` 仅本地 workspace 包。
- 新增 [`docs/M3交付.md`](docs/M3交付.md)；同步 `docs/在飞.md`（M3-SIM 已销）、`docs/设计稿索引.md`、`README.md`；设计稿 v1.70 原文未改。

## 2026-12-22 · M3 追加：核心角色分层神经小核心（已交付）

- 用户拍板：玩家 Persona 0 个神经元；普通世界书 NPC 1 个；核心角色按重要程度分 `small=64 / medium=128 / large=256`，`core` 兼容为 `large`；角色卡主角色默认 `large`，世界书 NPC 默认 `simple`；原始神经元状态不进 LLM，readout 只做规则偏置与粗粒度标签。
- 新增 [`docs/ADR-0004-核心角色分层神经小核心.md`](docs/ADR-0004-核心角色分层神经小核心.md)；`docs/设计稿索引.md` 记录补遗（设计稿 v1.70 原文不改）；`docs/制度总账.md` 新增 T-31；`docs/在飞.md` 的 M3-SIM 租约改为分层小核心 64/128/256。
- 追加实现：`world-sim` 新增 `CoreNeuronConfig`/`CoreNeuron`/`CoreNeuronRegistry`（默认 256、校验 64/128/256、8 维顺序 `fear/trust/hostility/closeness/alertness/calm/curiosity/stress`、稀疏 fan-in 8、确定性种子、最小 STDP、离线有界补算、焦点预算 `max_active_core_neurons=4096`）；`SimState` 增 `core_neurons`/`core_readouts` 并兼容旧 JSON；`world-rules` 新增 `NeuronTier`（`core` 兼容 `Large`）、`CoreReadout` 五标量粗标签/偏置，NPC 自治/系统结算/关系判定接入偏置入口但不绕过硬规则，`PlayerView` 仅暴露可见实体粗标签；`sim-smoke` 输出 `core_count` 与 `core_readouts`；`world-store` 沿用 v4 无迁移变更。
- 追加门禁：`fmt` / `clippy -D warnings` / `cargo test --workspace --all-features --offline` **153 passed / 0 failed**（基础 147 + 追加 6），`validate-fixtures` PASS 且 M0 报告无 diff，`ci_checks.py`/`check_ledger.py` 退出码 0，`sim-smoke --ticks 5` 两次输出逐字节一致（`core_count=1`，林晚 `large/256`，`summary_label=平静`，`state_hash=e4b0bb51b14d4f281e00e4da867c9c1f6c3c56ac4031e969f405dcddf31377ca`）。
- 内核命名：中文名 **微澜内核**，英文名 **ZG Kernel**，中文简称 **ZG 内核**；代码落点仍为 `world-core`（最纯内核为 `state / rng / sha256 / json` 的确定性状态底座），已同步 `docs/设计稿索引.md`、`README.md` 与 `world-core` 文件头。

## 2026-12-21 · M4 叙事与候选提交（M4-NARRATE）

- `world-core` 新增记录模型与稳定校验码：`PromptProfile`（固定四槽 + `author_note_depth` 0..=4，未知槽位拒绝）、`ConnectionProfile`（拒绝明文 `api_key`/`apiKey`/`password`，`api_base` 只接受 http/https）、`WorldEffect`、`TurnDraft`/`DraftStatus`、`ReplyVariant`/`ParseStatus`、`ChatMessage`/`MessageRole`、`MemorySummary`、`LoreActivation`。
- `world-narrate`（零第三方依赖，`#![forbid(unsafe_code)]`）：
  - 提示词装配 `PromptAssembler`：固定顺序 协议 → `main_prompt` → 角色卡静态层 → 世界书命中切片 → `<world_state>` → 记忆摘要/最近历史（`included_in_context=false` 不注入，`author_note` 按 depth 插入）→ 玩家输入 → 重试提醒 → `post_history_instructions` → `output_contract` → `group_nudge`；四槽可空且无法覆盖/移除协议与输出契约；只读静态/运行时宏展开，`{{setvar}}`/`{{getvar}}`/`{{roll}}` 剥离留痕；`PromptPreview` 提供来源/裁剪 trace/压缩状态，不含密钥。
  - 预算与压缩：自研确定性 token 估算，默认 `context_window × 0.85` 并扣输出预留；固定层（协议/状态/玩家输入/输出契约）不裁；先丢低优先槽位 → 按优先级丢世界书 → 保留最近 12 条、更早折叠 `MemorySummary`；单次装配最多一次压缩，超限标记 `CompactionAbandoned`；摘要派生可重生成、失败不阻塞回合；确定性回退为省略说明。
  - LLM 接入：`LlmBackend` / `HttpTransport` / `SecretResolver` 抽象；`OpenAiCompatibleBackend` 构造 `/chat/completions` 请求、解析非流式 JSON 与 SSE、映射 `LLM_UNREACHABLE`/`TIMEOUT`/`CANCELLED`/`HTTP_STATUS`/`UNAUTHORIZED`/`RATE_LIMITED`/`INVALID_RESPONSE`/`UNSUPPORTED_SCHEME`，仅对可重试错误按 `retry_count` 重试；取消丢弃旧响应。`StdHttpTransport` 仅实现纯 std `http://`（HTTP/1.1 + Content-Length/最小 chunked）；`https://` 明确返回 `UnsupportedScheme`，不静默降级、不引 TLS、不伪造回复（真实云端 HTTPS 未验证）。
  - 候选草稿：`begin_turn` 冻结 `base_rev`；`generate_variant`/Swipe/`generate_continue_variant` 只在同草稿追加候选且不改世界状态；`list_variants`、`preview_turn`、`discard_draft`、`edit_player_input`、`edit_message_text`、`set_message_included`、`delete_message`、`impersonate`（仅返回玩家发言建议，不产 effects/不建草稿）；`<world_effects>` 解析 `ok/partial/failed`，缺失或非法可按配置自动重试一次；保留标签不进正文，写入的数值/“系统奖励”永不改状态。
- `world-patch`（零第三方依赖，`#![forbid(unsafe_code)]`）：`Patch`/`PatchOp` + `VariableRegistry` 白名单（默认 `/world/{time,location,weather,day,tide}`、`/entities/<id>/dynamic_state/<field>`、`/relationships/<id>/{stage,label}`）与受保护字段；`lint_patch`/`preview_patch`/`apply_patch`/`commit_turn` 共用同一校验器；`commit_turn` 校验草稿/epoch/候选/base_rev/parse_status，在 `SaveStore` 单事务内应用 effects → rev+1、tick+1、事件 `evt-turn-*` 入状态与 event_log → 只写选中候选的消息（Continue 追加到目标消息）→ 草稿标记 committed → 推进 `committed_messages` 与 `LoreState`；任一步失败全回滚；重复提交/改选返回 Conflict（`ALREADY_COMMITTED`），旧 base_rev 返回 Conflict（`BASE_REV_MISMATCH`）。
- `world-store` v3：`content.db` 增 `connection_profiles`/`prompt_profiles`（只存 `secret_ref`，明文密钥两层拒绝）；`save_<id>.db` 增 `chat_messages`/`turn_drafts`/`reply_variants`/`memory_summaries`/`state_counters`；旧库打开自动升级；既有测试 `imports_v2_and_persists_across_reopen` 的迁移计数断言同步更新为 3。
- 夹具：新增 `spec/fixtures/narrate/{prompt-fixture.json,mock-llm.json,patch-turn.json}`；未改 M0 manifest。
- 门禁：本地 `fmt`/`clippy -D warnings`/`cargo test --workspace --all-features --offline` **131 passed / 0 failed**、`validate-fixtures` PASS 且 M0 报告无 diff、`ci_checks.py`/`check_ledger.py --selftest`/`check_ledger.py` 全部退出码 0；`rust/Cargo.lock` 仍仅 14 个本地 workspace 包。
- 新增 [`docs/M4交付.md`](docs/M4交付.md)；同步 `docs/设计稿索引.md`、`docs/在飞.md`（M4 已销）、`README.md`；设计稿 v1.70 原文未改。

## 2026-12-21 · M2 人物与关系（M2-CHARACTER）

- `world-character`（零第三方依赖，仅依赖 `world-core`，`#![forbid(unsafe_code)]`）：`RoleType` / `EntityCard`（八个详细分区 + 未知字段无损往返）/ `AnchorProfile` 七维 + 15 个 L1 标签（空=未设定，非空 2–4 去重）+ `kinks`（weight 0..5、role giver/receiver/switch 缺省 switch、同名拒绝）/ `Preferences`（硬边界原样保留）/ `Persona` + `world_overrides` + `private_fields` 云端过滤 + 不可变 `PersonaSnapshot`（哈希自校）；不设 `orientation` 字段，旧 `intimate`/`intimacy_preferences`/`orientation` 原文归一留痕不丢；`age` 为缺失或 <18 携带亲密分区内容返回 `INTIMATE_REQUIRES_ADULT`。
- 基础喜欢值：`MatchConfig` 集中权重与枚举表；身体吸引 0–60（want 每个 +15 最多 4 个，exclude 归零）、性癖吻合 0–25（同向取 min×5）、内在初印象 0–15；`physical_total` 与 `inner_score` 双线独立，`base_liking` 0–100，六档位、四型反应、行为倾向结构化输出；`match_pair` 双向可不对称，缺失字段返回中性结果。
- `RelationshipTrack` 状态机：`0..6` / `X` / `4′`（JSON `"4p"`）；`3→4` 需非空触发牌（六类常量 + 自定义）且冷却为 0；4 不可逆；`4→5/X`、`5→6/X`、`X→4′` 三条件（内在分 ≥60、已发生、没好好结束）且冷却为 0；`4′→5`；失败不改状态；`RelationshipQuality` 与格位互不自动同步。
- `world-store` 扩展：`content.db` v2 `personas` 表与 `create/update/load/list/delete_persona`（重复 id → Conflict）；`save_<id>.db` v2 `persona_snapshots` 表与 `bind_persona_snapshot` / `load_persona_snapshot`（不可变、哈希三方复核、跨重开、随存档快照/回滚保持）；`remove_card` 不删 Persona 库；沿用 T-30 事务/错误/脱敏口径。
- 规格与夹具：`spec/schema/anchor.v1.json` 最小补丁（可选 `l1_tags` 15 枚举 + 非空 2–4、`kinks[].role/notes`，不新增 Schema 文件）；新增 `spec/fixtures/character/` 三个夹具；`.gitattributes` 增 `*.png binary`、`*.bin binary` 修复 Windows autocrlf 破坏 M1 二进制夹具。
- 新增 [`docs/M2交付.md`](docs/M2交付.md)；同步 `docs/设计稿索引.md`、`docs/在飞.md`（M2 已销）、`README.md`；制度总账沿用 T-29/T-30；设计稿 v1.70 原文未改。

## 2026-12-21 · M1 持久层 + 导入（M1-PERSIST-IMPORT）

- 按用户拍板新增 [`docs/ADR-0003-系统SQLite薄FFI.md`](docs/ADR-0003-系统SQLite薄FFI.md)：持久层走 **B 路线**——不引任何第三方 crate，`world-store` 手写 C ABI 动态加载系统 SQLite（Windows `LoadLibraryW("winsqlite3.dll")`、Linux `dlopen("libsqlite3.so.0")`、Android 预留 `libsqlite.so` 待验证、`WEILAN_SQLITE_LIB` 覆盖）；仅 `world-store` 用 `#![deny(unsafe_op_in_unsafe_fn)]` 且 unsafe 集中在 `sqlite_loader.rs` / `sqlite_ffi.rs`，其余 crate 保持 `#![forbid(unsafe_code)]`；T-29 增加系统 SQLite 平台库豁免口径，新增 T-30。
- `world-core`：新增自研 SHA-256、ChaCha8 口径 `WorldRng`（`WorldRng::from_context`）、`WorldState` 规范化 JSON / `content_hash`、`WorldEngine::{init,replay,replay_hash}`。
- `world-store`：最小持久层 `Store` / `ContentStore` / `SaveStore` / `Tx` / `Migration` / `CascadeDeletePlan`；`content.db` + `save_<id>.db` 隔离落地；`BEGIN IMMEDIATE` 写事务、Drop 自动回滚、`VACUUM INTO` 快照、按快照回滚并清 WAL/SHM；`remove_card` 两阶段单事务级联清理（数据库 10 表 + 存档库/快照/资产/缓存目录），失败注入测试覆盖中途失败不半删；重复 `card_id` → `Conflict`；错误映射 Validation/NotFound/Conflict/Io 且 Display 脱敏；不暴露裸 SQL/句柄。
- `world-card`：支持 V2 JSON/PNG（`tEXt chara`）、V3 JSON/PNG（`tEXt ccv3`，双块优先 `ccv3`）；自研 Base64 与 PNG 块/CRC32 解析；V3 assets 落盘到 `assets/<card_dir>/`；`group_only_greetings` 等字段保留、不可映射项写入导入报告；V1 卡识别并给出「建议升级 V2/V3」提示；脚本/扩展剥离并记录、零执行；`ImportReport` 扩充 format/source/skipped_items/conflicts/missing_initial_values/resources 等字段，保留 M0 旧接口与报告行为不变。
- `world-lore`：`LoreEntry` 校验（`lore-entry.v1.json`）、按 `card_id` 分区保存与索引、scope/关键词过滤、优先级确定性排序与预算切片、递归 2 跳、包含组/概率/时效映射记录，保留 `compat_mapping_report`。
- `weilan-cli`：保留 `validate-fixtures`，新增 `import-card` / `import-lorebook` / `list-cards` / `remove-card` / `replay-hash` / `sqlite-version`。
- 新增夹具 `spec/fixtures/import/`：`st-card-v3.json`、`st-card-v2.png`、`st-card-v3-dual.png`、`lorebook-st.json`、`lorebook-weilan.json`、`v3-assets/emblem.bin`。
- CI：Rust job 增加「确认并安装系统 SQLite」与「系统 SQLite 运行时探测（weilan-cli sqlite-version）」步骤。
- 新增 [`docs/M1交付.md`](docs/M1交付.md)；同步 `docs/设计稿索引.md`、`docs/CI.md`、`docs/制度总账.md`、`docs/在飞.md`（M1 已销）、`README.md`；设计稿 v1.70 原文未改。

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

## 2026-12-21

- 初始化微澜仓库：按主仓证道（zhengdao）的纪律建立 `AGENTS.md`、`docs/工作纪律.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`docs/在飞.md`、`docs/设计稿索引.md` 与 `tools/preflight.py`、`tools/hooks/pre-commit`。
- 设计基线：微澜设计稿 v1.70（SillyTavern 生态对齐与简化边界）。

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
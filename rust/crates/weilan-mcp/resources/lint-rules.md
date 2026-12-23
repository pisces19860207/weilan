# 微澜 · Lint 规则说明（只读规格）

`lint_worldbook` 复用 `world_lore::parse_lorebook` 的失败项，并补充作者侧确定性检查：

| code | 级别 | 含义 |
|---|---|---|
| `PARSE_ERROR` | error | 世界书无法通过 `world_lore::parse_lorebook` 解析（根结构 / scope / entries 非法） |
| `EMPTY_ENTRIES` | error | `entries` 为空 |
| `DUPLICATE_ENTRY_ID` | error | 同本世界书内条目 `id` 重复 |
| `EMPTY_CONTENT` | error | 条目 `content` 为空或仅空白 |
| `EMPTY_ID` / `EMPTY_KEYS` | warning | 条目标识为空或既非常驻又无关键词（检索可能永不命中） |
| `SINGLE_CHAR_KEY` | warning | 关键词只有单个字符（容易成为「积分刺客」/过宽匹配，建议补充限定词） |
| `CONSTANT_AND_KEYS` | info | 常驻条目同时写了关键词，提示确认是否有意 |
| `NEGATIVE_PRIORITY` | info | 优先级为负，提示确认是否刻意后置 |
| `HIGH_PROBABILITY` | warning | 概率不在 0..=1 范围（世界书规范为 0..=1） |
| `SCRIPT_LIKE_CONTENT` | error | 内容包含 `<script` / `javascript:` / `{{setvar}}` / `{{getvar}}` 等不可执行内容 |
| `REGEX_KEYS_WITHOUT_KEYS` | info | 开启正则键但没有关键词 |
| `LARGE_ENTRY` | info | 单条内容超过 4000 字符，提示拆分（不自动改） |
| `DANGLING_INCLUSION_GROUP` | info | 运行期包含组 `inclusion_group` 只出现一次，提示确认是否遗漏同组条目；展示分组 `group` 不触发此规则 |
| `TIMED_NEGATIVE` | error | Sticky / Cooldown / Delay 为负数 |

字段口径见 `weilan://spec/lore-entry`：`group` 是仅展示分组，不参与运行期规则；运行期互斥只看 `inclusion_group`；`regex_keys=true` 在 v1 中不支持，导入时记为忽略并生成 `IGNORED_LORE_FIELD`。

卡校验失败项统一来自 `world-card` 的 `CardError` / `ImportReport.warnings`；MCP 不另写一套格式判定。
作者内容包 patch 校验统一调用：卡 → `world_card::import_package`；世界书 → `world_lore::parse_lorebook`；关系图 → `validate_graph`；主题 → `world_theme::ThemePack::from_json` + `validate`。
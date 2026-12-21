# 微澜 M0 夹具导入报告

> 由 `weilan-cli validate-fixtures --report spec/reports/m0-import-report.md` 生成。
> 每条 warning 必须带稳定 `code` 与解释；未解释 warning 计数应为 0。

**未解释 warning 计数：0**

## 1. Schema 校验

| 夹具 | Schema | 角色 | 结果 |
| --- | --- | --- | --- |
| `entity-card.v1.json` | `entity-card.v1.json` | persona | PASS |
| `anchor.v1.json` | `anchor.v1.json` | anchor | PASS |
| `relationship-track.v1.json` | `relationship-track.v1.json` | relationship | PASS |
| `world-card.v1.json` | `world-card.v1.json` | world_card | PASS |
| `lore-worldbook-global.v1.json` | `lore-entry.v1.json` | worldbook | PASS |
| `lore-worldbook-character.v1.json` | `lore-entry.v1.json` | worldbook | PASS |
| `lore-entry.compat.v1.json` | `lore-entry.v1.json` | compat_worldbook | PASS |
| `system-event.v1.json` | `system-event.v1.json` | system_event | PASS |
| `theme.v1.json` | `theme.v1.json` | theme | PASS |
| `patch.v1.json` | `patch.v1.json` | patch | PASS |
| `turn.v1.json` | `turn.v1.json` | turn | PASS |
| `chat-message.v1.json` | `chat-message.v1.json` | chat_message | PASS |
| `branch.v1.json` | `branch.v1.json` | branch | PASS |
| `format-rule.v1.json` | `format-rule.v1.json` | display_regex | PASS |
| `knowledge-doc.v1.json` | `knowledge-doc.v1.json` | knowledge_doc | PASS |
| `memory-summary.v1.json` | `memory-summary.v1.json` | memory_summary | PASS |
| `connection-profile.v1.json` | `connection-profile.v1.json` | connection_profile | PASS |
| `prompt-profile.v1.json` | `prompt-profile.v1.json` | prompt_profile | PASS |

共 18 项，全部通过。

## 2. 导入映射与忽略项

### 2.1 SillyTavern V2 角色卡

- card_id：`card:st-v2:沈砚`
- kind：`character_card_v2`
- 归一化后校验 Schema：`entity-card.v1.json`（PASS）
- 已映射字段：`data.name`、`data.description`、`data.personality`、`data.scenario`、`data.first_mes`、`data.mes_example`、`data.alternate_greetings`、`data.system_prompt`、`data.post_history_instructions`、`data.tags`、`data.creator`、`data.character_version`
- 忽略字段：`data.extensions.tavern_helper`、`data.extensions.world`
- 提取实体：1；世界书条目：0；需要确认：false

| warning code | 字段 | 是否忽略 | 解释 |
| --- | --- | --- | --- |
| `AGE_MISSING_AS_NULL` | `identity.age` | 否 | V2 卡未提供整数年龄，按设计最小必填规则留空（null） |
| `IGNORED_RUNTIME_EXTENSION` | `data.extensions.tavern_helper` | 是 | v1 不运行第三方扩展/脚本，字段已剥离并记录 |
| `IGNORED_RUNTIME_EXTENSION` | `data.extensions.world` | 是 | v1 不运行第三方扩展/脚本，字段已剥离并记录 |

### 2.2 DOT 关系图预览

- 节点（2）：`npc`、`player`
- 边（2）：
  - `player` → `npc`（信任）
  - `npc` → `player`（警惕）
- 未解释 warning：0

### 2.3 兼容世界书高级语义（1 个条目）

| entry_id | 字段 | 映射去向 | 忽略 | 说明 |
| --- | --- | --- | --- | --- |
| `entry-compat-tide` | `recursion` | `world-lore 有界图扩展（M0 上限 2 跳，记入 LoreTrace）` | 否 | 按设计稿 11.63.5 映射为有界递归，不执行无界循环 |
| `entry-compat-tide` | `timed` | `world-core StateCounters（仅 commit_turn 推进）` | 否 | Sticky/Cooldown/Delay 存会话计数，草稿与 Swipe 不推进 |
| `entry-compat-tide` | `inclusion_group` | `world-lore 确定性包含组（每组每回合最多 1 条）` | 否 | 按优先级与 world_rng 种子确定性裁决 |
| `entry-compat-tide` | `probability` | `world_rng(seed + turn_id + lore_id) 确定性掷骰` | 否 | 不在 UI 层随机，保证同 seed 可复现 |
| `entry-compat-tide` | `position` | — | 是 | v1 世界书统一进 world_lore 槽；条目 position 忽略，仅 author_note 支持深度 0-4 |
| `entry-compat-tide` | `depth` | — | 是 | v1 条目 depth 忽略并记入导入报告；仅 author_note 支持深度 0-4 |

> 说明：被忽略字段在导入报告中有明确原因；不执行任何脚本/变量宏。

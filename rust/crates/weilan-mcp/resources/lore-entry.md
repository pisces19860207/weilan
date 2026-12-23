# 微澜 · 世界书条目标准（`lore-entry.v1`，只读规格）

对应 Schema：`spec/schema/lore-entry.v1.json`；由 `world-lore::parse_lorebook` 校验与归一化，`world-card` 导入映射与 `weilan-mcp` 工具共用同一实现。

## 根对象

| 字段 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `schema_version` | number | 否 | 缺省按 `1` 处理；出现时只能为 `1` |
| `lore_id` | string | 是 | 世界书稳定标识，非空 |
| `scope` | string | 是 | `global` / `world` / `character` / `persona` / `session` |
| `entries` | array | 是 | 至少 1 条条目，条目 `id` 在书内唯一 |

## 条目字段

| 字段 | 类型 | 必填 | 运行期作用 | 说明 |
|---|---|---|---|---|
| `id` | string | 是 | 条目标识 | 书内唯一；列表稳定 key 与 `query_lore` 结果引用它 |
| `group` | string \| null | 否 | **无（仅展示）** | 界面展示分组；用于世界书列表分组、条目编辑与导入映射；空字符串、`null` 或缺失统一归入「未分组」；**不参与**检索、递归、概率、包含组或排序 |
| `keys` | string[] | 是 | 主关键词匹配 | 与 `aliases` 一起作为主召回词；常驻条目可无关键词 |
| `aliases` | string[] | 否 | 主关键词匹配 | 与 `keys` 同等参与主召回；中英文别称、旧称放这里，不是次级门控词 |
| `keysecondary` | string[] | 否 | 次级词门控 | 主关键词命中后，按 `logic` 决定是否放行 |
| `logic` | string | 否 | 次级词逻辑 | `AND_ALL`（全部次级词命中）/ `AND_ANY`（任一次级词命中，默认）/ `NOT_ANY`（所有次级词都未命中，即排除词） |
| `conditions` | object | 否 | 启用/常驻状态 | `enabled` 缺省为 true，`false` 表示停用；`constant: true` 表示固定带入、不依赖关键词 |
| `priority` | integer | 否 | 排序与包含组裁决 | `-1000..=1000`，缺省 `0`；越大越先进入预算/越优先 |
| `content` | string | 是 | 注入正文 | 条目实际带入叙事上下文的文本；空正文会被 lint 报 `EMPTY_CONTENT` |
| `namespace` | string | 否 | 实体/主题挂载 | 实体档案、规则约束等关联命名空间 |
| `recursion` | object | 否 | 有界递归扩展 | `enabled` 是否允许从正文继续触发子条目；`max_hops` 上限 `0..=2` |
| `timed` | object | 否 | 时效窗口 | `sticky` / `cooldown` / `delay` 均为非负整数，只按已提交消息计数推进；草稿与 Swipe 不推进 |
| `inclusion_group` | string | 否 | **运行期互斥组** | 同组每回合最多 1 条；按优先级 → 场景相关分 → `world_rng` 种子 → `entry_id` 确定性裁决；空字符串/缺失表示不参与互斥 |
| `probability` | number | 否 | 确定性概率 | `0..=1`；用 `world_rng(seed + turn_id + lore_id/entry_id)` 掷骰，同种子可复现 |
| `position` | string | 否 | v1 不生效（兼容保留） | 只读保留；v1 条目统一进 `world_lore` 槽 |
| `depth` | integer | 否 | v1 不生效（兼容保留） | 非负整数；v1 条目忽略，仅 `author_note` 支持深度 0–4 |
| `regex_keys` | boolean | 否 | v1 不支持（兼容保留） | `true` 不参与匹配，也不静默当普通关键词；导入时记入 `ignored_fields` 并生成 `IGNORED_LORE_FIELD` 警告 |

语义类条目字段（`title` / `comment` 等）会作为附加字段无损保留，供界面显示与编辑，不参与匹配。

## `group` 与 `inclusion_group` 的区别（必须分开）

| 维度 | `group` | `inclusion_group` |
|---|---|---|
| 用途 | 界面展示分组（仅展示、编辑、导入映射） | 运行期互斥组（world-lore 裁决） |
| 是否影响 `query_lore` | **否** | **是**：同组每回合最多命中 1 条 |
| 空值/缺失 | 归入「未分组」 | 不参与任何互斥组 |
| 导入来源 | 源数据中明确表示展示分类的字段（如网络平台条目的 `group`）映射到标准 `group` | 只接源数据的 `inclusion_group` |
| 禁止事项 | 不得因为展示分组相同而做互斥、排序或过滤 | 不得把源数据展示 `group` 回退写入该字段 |

导入报告会在 `mapped_fields` 记录 `group` / `inclusion_group`；两者同时存在时各自保留、互不覆盖。

## 与 MCP 工具的关系

- `create_pack` / `import_report` / `normalize_card`：复用 `world-card` 导入与 `world-lore::parse_lorebook`，带 `group` 的条目原样保留在归一化世界书与内容包中。
- `lint_worldbook`：复用 `world_lore::parse_lorebook` 的失败项再加作者侧确定性检查；`group` 仅作展示字段，不触发包含组裁决相关规则。
- `query_lore`：直接调用 `world_lore::query_lore`；`group` 不参与匹配、递归、概率、预算排序或包含组裁决，结果与移除 `group` 时一致。
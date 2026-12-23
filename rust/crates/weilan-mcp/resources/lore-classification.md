# 微澜 · 世界书条目分类规范（只读规格）

世界书由 `world-lore` 统一解析与检索；作者侧 MCP 只做确定性分类提示，不执行脚本、不把关键词当开关。完整字段标准、类型与运行语义见 `weilan://spec/lore-entry`。

| 类型 | 判定线索（提示） | 世界模型怎么用 |
|---|---|---|
| `static_setting` 静态设定 | 无关键词/非常驻，或内容以地理、历史、风俗、势力介绍为主 | 入知识库，按地点/实体/话题检索，不靠关键词 |
| `entity_profile` 实体档案 | `namespace` / `aliases` / `keys` 指向人物、地点、势力、物品 | 挂到对应实体，读实体时自动带出 |
| `rule_constraint` 规则约束 | 内容含禁令/必须/不得/法律/封航/规则等约束词，或 `conditions.constant` 为真 | 转成内核约束/判定条件，真参与计算 |
| `special_event` 特殊节点/事件 | 含 `timed` / `probability` / `inclusion_group` / 条件触发，或内容描述时间与触发条件 | 转成锚点/条件/模板事件，带触发条件 |
| `ambience` 纯氛围描写 | 内容以文风、感官、氛围描写为主 | 对应场景少量拼入叙事上下文 |

字段映射提示（以 `world-lore` 实际实现为准）：
- `group` → **界面展示分组**，只用于列表分组、编辑与导入映射；空值/缺失归入「未分组」，不参与检索、递归、概率与包含组。
- `inclusion_group` → **运行期互斥组**：同组每回合最多命中 1 条，按优先级/场景相关分/`world_rng` 确定性裁决；与展示分组 `group` 严格分开，导入时不得把源 `group` 写进它。
- `keys` / `aliases` → 主召回关键词与别名，一起参与关键词命中；不是仅作搜索展示的标签。
- `keysecondary` + `logic` → 主关键词命中后的次级词门控；`logic` 为 `AND_ALL` / `AND_ANY`（默认）/ `NOT_ANY`（排除词）。
- `conditions.constant` / `conditions.enabled` → 固定带入 / 启用状态。
- `priority` → 上下文优先级与包含组裁决顺序（`-1000..=1000`）。
- `probability` → 规则/事件权重（0..1，用 `world_rng` 确定性掷骰）。
- `recursion` → 实体依赖展开（有界，默认最多 2 跳）。
- `timed`（Sticky / Cooldown / Delay）→ 只按已提交消息计数推进；草稿 / Swipe 不推进。
- `position` / `depth` → v1 不生效，仅兼容保留并记入导入报告。
- `regex_keys` → v1 不支持；`true` 不参与匹配，也不静默当普通关键词，导入时记入忽略报告。

检索：`query_lore` 直接调用 `world_lore::query_lore`，输出 hits / trace / dropped / used_chars / budget_chars，不另写第二套匹配逻辑；`group` 不改变 `query_lore` 的任何匹配、排序或结果。
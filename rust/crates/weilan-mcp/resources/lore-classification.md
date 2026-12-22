# 微澜 · 世界书条目分类规范（只读规格）

世界书由 `world-lore` 统一解析与检索；作者侧 MCP 只做确定性分类提示，不执行脚本、不把关键词当开关。

| 类型 | 判定线索（提示） | 世界模型怎么用 |
|---|---|---|
| `static_setting` 静态设定 | 无关键词/非常驻，或内容以地理、历史、风俗、势力介绍为主 | 入知识库，按地点/实体/话题检索，不靠关键词 |
| `entity_profile` 实体档案 | `namespace` / `aliases` / `keys` 指向人物、地点、势力、物品 | 挂到对应实体，读实体时自动带出 |
| `rule_constraint` 规则约束 | 内容含禁令/必须/不得/法律/封航/规则等约束词，或 `constant` 为真 | 转成内核约束/判定条件，真参与计算 |
| `special_event` 特殊节点/事件 | 含 `timed` / `probability` / `inclusion_group` / 条件触发，或内容描述时间与触发条件 | 转成锚点/条件/模板事件，带触发条件 |
| `ambience` 纯氛围描写 | 内容以文风、感官、氛围描写为主 | 对应场景少量拼入叙事上下文 |

字段映射提示：
- `keys` → 别名/标签，保留作搜索辅助，不再当激活开关。
- `constant` / `selective` → 必带 / 检索带。
- `position` / `depth` / `priority` → 上下文优先级。
- `probability` → 规则/事件权重。
- `recursion` → 实体依赖展开（有界，默认最多 2 跳）。
- `timed`（Sticky / Cooldown / Delay）→ 只按已提交消息计数推进；草稿 / Swipe 不推进。
- 正则键仅作为只读匹配提示；不执行任意正则脚本或变量宏。

检索：`query_lore` 直接调用 `world_lore::query_lore`，输出 hits / trace / dropped / used_chars / budget_chars，不另写第二套匹配逻辑。
# 微澜 · 标准微澜卡（weilan.json / .dot）规格（只读规格）

标准微澜卡 = V2/V3 基础卡 + 可选 `weilan.json` + 可选 `.dot` 关系/状态机蓝图 + 可选资源目录。不是新二进制格式，V2/V3 导入器可保底运行。

## weilan.json

用于声明确定事实与初始处境；不写好感度数字、隐藏变量、状态栏正则、`{{setvar}}` / `{{getvar}}`。

```json
{
  "schema_version": 1,
  "pack_id": "demo-pack",
  "name": "示例内容包",
  "starting_situation": {
    "location": "南岸滩涂",
    "time": "黄昏",
    "present": ["player", "char:shen-yan"]
  },
  "relations": [
    {"from": "char:shen-yan", "to": "player", "label": "陌生", "value": 0}
  ],
  "items": [
    {"id": "dry-wood", "name": "干柴", "owner": "player", "count": 1}
  ],
  "places": [
    {"id": "south-shore", "name": "南岸滩涂", "tags": ["滩涂", "潮汐"]}
  ],
  "anchors": [
    {"id": "opening-fire", "when": "turn-1", "summary": "火堆旁初见"}
  ],
  "variables": []
}
```

校验口径：
- `schema_version` 必须为 1；`pack_id` 仅允许字母、数字、`-`、`_`，长度 1..64。
- `relations` / `items` / `places` / `anchors` / `variables` 必须是数组；条目必须含非空字符串 `id`（关系为 `from`/`to`）。
- 不执行脚本、宏或任意表达式；事件写条件而不是触发词开关。

## 关系图 / 状态机蓝图 `.dot`

```dot
digraph relationship {
  rankdir=LR;
  stranger -> acquaintance [label="共同经历"];
  acquaintance -> friend [label="信任建立"];
  friend -> brother [label="触发牌: 共渡危机"];
  friend -> broken [label="条件: 背叛"];
}
```

- 节点 = 实体/状态，边 = 关系或状态转移；边上标签是条件候选，需作者确认后才生效。
- 展示属性（颜色、字体、`rankdir`）不参与计算。
- 导入时由 `world-card::preview_dot` 解析为结构化图；MCP 的 `parse_dot` / `validate_graph` / `export_dot` 共用同一解析结果。
- 无条件环会被 `validate_graph` 拒绝；带 `condition` 的转移边允许形成状态机环。
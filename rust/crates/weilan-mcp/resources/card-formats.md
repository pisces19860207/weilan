# 微澜 · V2 / V3 角色卡字段与映射（只读规格）

## 支持层级

| 格式 | 支持级别 | 说明 |
|---|---|---|
| V2 角色卡（JSON / PNG） | 一等支持 | `spec: "chara_card_v2"`，读取 `data` 标准字段；PNG 读取 `tEXt` 文本块 `chara` |
| V3 角色卡（JSON / PNG） | 一等支持 | `spec: "chara_card_v3"`；PNG 读取 `ccv3`，同时存在 `chara` 时优先 `ccv3` 并记录忽略项 |
| PNG 角色卡 | 一等支持 | 图片本体作为 `assets/<card_id>/card.png` 保存，卡数据进入内容库 |
| 标准微澜卡 | 扩展规格 | V2/V3 + 可选 `weilan.json` / `.dot` / 资源文件，不引入新二进制格式 |
| V1 角色卡 | 非一等 | 仅识别并返回 `UNSUPPORTED_FORMAT` + 升级 V2/V3 提示，不伪装成功 |

## V2 / V3 字段去向

| 酒馆字段 | 微澜中间格式 / 用途 |
|---|---|
| `data.name` | `identity.name`；同时用于生成 `card_id` |
| `data.age` | `identity.age`（整数；缺失留空并记 warning，不编造） |
| `data.description` / `personality` / `scenario` | `psychology.*` 静态心理层 |
| `data.first_mes` | `static_layer.first_mes` + 开局锚点文案 |
| `data.mes_example` | `static_layer.mes_example`（对话风格参考） |
| `data.system_prompt` / `post_history_instructions` | `static_layer.*` 原样保留 |
| `data.alternate_greetings` | `static_layer.alternate_greetings`（备选开局） |
| `data.group_only_greetings`（V3） | `static_layer.group_only_greetings`（群像开场） |
| `data.creator` / `character_version` / `tags` | `static_layer.*` / `tags`，用于作者侧展示 |
| `data.creator_notes` / `nickname`（V3） | `static_layer.*` |
| `data.character_book` | 归一化为 `scope: "character"` 的世界书条目 |
| `data.assets`（V3） | 本地相对路径 / data URI 资产落盘；远端 URL 不抓取，仅记录 |
| `data.extensions` / 未识别字段 | 不执行；字段名写入 `ignored_fields` / `skipped_items` 与 warning |
| 顶层非 `spec`/`spec_version`/`data` 字段 | 记录 `UNMAPPED_FIELD`，不静默丢弃 |

## 不可执行项

- `{{setvar}}` / `{{getvar}}` 等运行时变量宏：导入期剥离，写入报告。
- 扩展脚本、STscript、任意 JS / CSS：识别后跳过，不执行。
- World Info 递归/时效/概率/包含组：按 `world-lore` 的有界规则映射接管，不把关键词当脚本开关。
- 展示分组：源条目 `group` 映射到标准 `group`（仅展示）；运行期互斥组只认 `inclusion_group`，两者严格分开（详见 `weilan://spec/lore-entry`）。

## 导入报告固定字段

`card_id`、`kind`、`format_version`、`source`、`source_block`、`warnings`、`extracted_entities`、`lore_count`、`requires_confirm`、`mapped_fields`、`mapped_entities`、`ignored_fields`、`converted_rules`、`skipped_items`、`conflicts`、`missing_initial_values`、`resources`。
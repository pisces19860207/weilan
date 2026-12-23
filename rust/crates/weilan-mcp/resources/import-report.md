# 微澜 · 导入报告格式（只读规格）

导入报告由 `world-card::ImportReport` 生成，MCP 的 `validate_card` / `parse_card` / `import_report` 原样返回，不另造报告结构。

固定字段（JSON）：

- `card_id`：`card:st-v2:<name>` / `card:st-v3:<name>` 等稳定标识。
- `kind`：`character_card_v2` | `character_card_v3` | 其他导入包类型。
- `format_version`：`v2` / `v3`。
- `source`：`json` / `png:tEXt:chara` / `png:tEXt:ccv3`。
- `source_block`：PNG 文本块关键字，JSON 为 `null`。
- `warnings[]`：每条含 `code`、`field`、`message`、`ignored`；`unexplained_warnings` 必须为 0。
- `extracted_entities`、`lore_count`、`requires_confirm`。
- `mapped_fields[]` / `mapped_entities[]`：已映射字段与实体。
- `ignored_fields[]` / `skipped_items[]`：未映射或剥离的项（脚本、运行时变量宏、远端资源等）。
- `converted_rules[]`：只读显示正则等转换记录。
- `conflicts[]`：冲突（如重复条目 id 改名）。
- `missing_initial_values[]`：缺失初值（如 `first_mes` 缺失）。
- `resources[]`：资源清单（`name`、`kind`、`source`、`sha256`、`bytes`）。

世界书兼容说明：`world_lore::compat_mapping_report` 输出条目级映射/忽略说明（`entry_id`、`field`、`mapped_to`、`ignored`、`reason`）。

展示分组与包含组映射：

- 源数据中明确表示展示分类的字段（如网络平台世界书条目的 `group`）映射到微澜标准 `group`，并记入 `mapped_fields`。
- 源数据的 `inclusion_group` 只映射到标准 `inclusion_group`（运行期互斥组），并生成兼容映射说明。
- 两者互不回退、互不覆盖：源 `group` 绝不写入 `inclusion_group`；缺失或空 `group` 归入界面「未分组」，不丢条目内容。

口径：
- 不静默丢设定；不能映射的字段必须出现在 `ignored_fields` / `skipped_items` 并带解释。
- 不伪造成功：V1 卡返回 `UNSUPPORTED_FORMAT` 与升级建议，不返回空报告冒充成功。
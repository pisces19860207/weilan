# 网络平台制卡数据规格（世界书导出 + 变量四件）

本资源说明微澜 `world-card` 对「网络平台」这一族的只读数据契约：世界书导出 profile（`WebPlatformBook`）与变量四件（`WebPlatformVars`），以及它们暴露给 `weilan-mcp` 的工具语义。族内站点只保留一份实现，不按平台名分支；搬到微澜的标识符、工具名与资源名统一使用 `WebPlatform` / `web_` / `check_web_vars` 口径。

## 1. 微澜世界书条目标准字段

条目标准见 `spec/schema/lore-entry.v1.json`（完整说明另见 `weilan://spec/lore-entry`）。核心字段：

| 字段 | 类型 | 作用 |
| --- | --- | --- |
| `id` | 字符串 | 条目稳定标识 |
| `keys` | 字符串数组 | 主关键词；进入 `world-lore` 关键词检索 |
| `aliases` | 字符串数组 | 别名；与主关键词同属检索命中面 |
| `keysecondary` | 字符串数组 | 次级关键词；配合 `logic` 决定是否通过 |
| `logic` | `AND_ALL` / `AND_ANY` / `NOT_ANY` | 次级关键词逻辑 |
| `conditions` | 对象 | 启用、常驻等运行条件（如 `enabled` / `constant`） |
| `priority` | 整数 | 多条命中时的排序依据 |
| `content` | 字符串 | 命中后注入的正文；导入/导出不得丢字 |
| `namespace` | 字符串（可空） | 检索作用域 |
| `group` | 字符串（可空） | **展示分组**：仅用于界面展示、编辑、导入映射；空值或缺失归入「未分组」 |
| `recursion` | 对象（可空） | 递归跳数与条件 |
| `timed` | 对象（可空） | Sticky / Cooldown / Delay 时效 |
| `inclusion_group` | 字符串（可空） | **运行期互斥组**：同一组内按预算/优先级竞争，属于 `world-lore` 运行逻辑 |
| `probability` | 浮点数（可空） | 命中后的触发概率，范围 0–1 |
| `position` / `depth` | 字符串 / 整数（可空） | 兼容保留字段，v1 不执行位置/深度注入 |
| `regex_keys` | 布尔 | v1 明确不支持；导入报告记 ignored，不静默当普通关键词使用 |
| `extra` | 对象 | 未识别字段的保真存放区 |

### `group` 与 `inclusion_group` 的区别（必须分开）

- `group` = **展示分组**：只在界面分组、编辑器与导入映射中使用；不参与检索、递归、概率、包含组或预算排序。导出/导入必须保留，不得写进 `inclusion_group`。
- `inclusion_group` = **运行期互斥组**：`world-lore` 运行逻辑使用；与展示分组无关，导出/导入原样保留。
- 旧数据没有 `group` 时归入「未分组」，不做数据迁移、不丢内容。

## 2. 网络平台世界书导出 profile（`WebPlatformBook`）

- **单一 profile**：族内所有站点共用一份实现，不按平台名写条件分支。
- **默认上限**：`1000` 条 / `20000` 字（取族内最严档；较宽档为 `2000` 条 / `40000` 字）。上限可通过 `max_entries` / `max_value_chars` 覆盖，二者必须为正整数。
- **超限拒绝**：超过任一项即整次拒绝，返回 `LIMIT_EXCEEDED`，带 `entry_count`、`value_chars`、`max_entries`、`max_value_chars`、`over_entries`、`over_chars` 与说明；**不得静默截断**。
- **外壳**：
  - 默认 `whole_package=false`：输出**裸数组**（`[ ... ]`）。
  - `whole_package=true`：输出包对象，白名单可选字段为 `pre_text`、`post_text`、`pre_prompt`、`opening_statement`、`suggested_questions`、`preset_chats`、`category`（未给或 `null` 不写出），并带 `world_book` 条目数组。
- **字段保真**：条目原样写出，不补字段、不改内容；保留 `group`（展示分组）与 `keys` / `aliases` / `keysecondary` / `logic` / `conditions` / `priority` / `content` 等字段，不改变 `world-lore` 运行语义。未提供独立平台条目形态时，可直接导出微澜标准条目数组。
- **字数口径**：预检按每条 `value`（没有则回退 `content`）的字符数求和。

## 3. 网络平台变量四件（`WebPlatformVars`）

字段位于卡片的 `model_config`：

| 字段 | 类型 | 含义 |
| --- | --- | --- |
| `ai_variable_json` | 字符串（JSON 对象文本） | 数据骨架；必须是合法 JSON 对象（不是数组/标量/坏文本） |
| `ai_variable_template` | 字符串（可空） | 皮肤模板；只接受 Handlebars 子集 |
| `ai_variable_prompt` | 字符串（可空） | 提示词文本 |
| `extend.ai_variable_enabled` | 布尔（可空） | 总开关；缺省按 `false` |

### Handlebars 子集校验口径

- 支持变量 `{{字段}}`、`this` / `.`、`this.字段`、`字段.子字段`、`字段.length`、`../` 父作用域、`@index` 等内置变量；
- 支持块 `{{#if 参数}}`、`{{#unless 参数}}`、`{{#each 列表}}`、`{{#with 对象}}`、`{{else}}` 与闭合 `{{/...}}`；
- 支持子表达式 `(helper 参数...)` 与字符串/数字/`true`/`false`/`null` 字面量；
- 注释/部分块 `{{! }}`、`{{> }}`、`{{^ }}` 跳过；
- 作用域：`with` 重定位裸路径到当前对象；`each` 不重定位裸路径，`this.*` 指向最近元素；空数组或非对象元素时 `this.*` 跳过；对象数组检查第一个元素字段；
- 任何模板引用（含块参数、子表达式参数、`if/unless` 参数）在骨架中找不到即报错：`模板引用了骨架里没有的字段：...（共 N 处；引用不存在字段 ⇒ 报错，不静默放行）`；不静默放行。

### 总开关与规范化导出

- 骨架恒校验；给了非空模板则无论开关值都校验引用。
- `enabled=true` 且无模板：总开关按默认 `false` 处理，并给出提示（不写出 `ai_variable_template`）。
- `enabled` 缺省/`false`：校验仍执行，但不写出 `ai_variable_template`，并给出提示。
- 规范化结果 `model_config` 恒包含 `ai_variable_json`、`ai_variable_prompt`、`extend.ai_variable_enabled`；仅在开关为 `true` 且给出模板时包含 `ai_variable_template`。

## 4. weilan-mcp 工具约定

### `export_web_book`

- 入参：`lorebook`（含 `entries` 数组的对象，或条目数组）、`entries`、`pack_id`（配合可选 `lore_id` / `lorebook_index`）、`whole_package`（默认 `false`）、`package_fields`（可选）、`max_entries` / `max_value_chars`（可选覆盖）、`out`（可选，默认 `exports/web-book-array.json` 或 `exports/web-book-package.json`）。
- 结果：`exported`、`format="web-platform-book"`、`shell`（`bare_array` / `whole_package`）、`source`、`path`、`sha256`、`bytes`、`entry_count`、`value_chars`、`max_entries`、`max_value_chars`、`world_book`（解析后的导出产物）。
- 复用 `world-card::web_platform::WebPlatformBook`，MCP 不重写导出逻辑；每次调用写审计日志。

### `check_web_vars`

- 入参三选一：`card`（从 `model_config` 检测四件）、`model_config`（直接给对象），或直接字段 `ai_variable_json` / `ai_variable_template` / `ai_variable_prompt` / `enabled`（也接受 `ai_variable_enabled`）。
- 结果：`ok=true`、`valid=true`、`source`、`detection`（`uses_panel`、`has_json`、`has_template`、`has_prompt`、`enabled`、`switch_state`、`message`）、`model_config`（规范化结果）与 `notices`。
- 骨架非法或模板引用不存在字段时返回 `VALIDATION` 错误并写审计日志。

## 5. 边界

- 数据层不生成 HTML、不做 App UI；HTML 配置器的只读抽取/校验导入向导见 `weilan://spec/web-configurator`（S9，工具 `import_web_configurator`）。
- 不修改 `world-lore` 运行规则；`group` 不参与 `query_lore` 匹配。
- 零第三方 crate；所有实现走 `world-core::Json`。
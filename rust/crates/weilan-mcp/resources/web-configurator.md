# 网络平台 HTML 配置器导入向导（只读）

本资源说明 `world-card::web_configurator` 与 `weilan-mcp` 工具 `import_web_configurator` 的契约：把现成网络平台 HTML 玩家信息配置器一次性抽成 **Persona 草稿 + 配置器字段表 + 未提取项/绑定校验报告**。原 HTML 只读、不改写；输出必须由人过目后再导入；工具不写玩家存档。

## 1. 定位与边界

- 网络平台 HTML 玩家信息配置器是**玩家角色（Persona）的创建表单**，不是 NPC 卡；NPC 走世界书条目。
- 流程：一次性抽字段表 → 微澜原生 Persona 创建向导 → 保存后丢弃原 HTML。
- 只做**可判定的数据抽取与只读校验**：不抓外链（`script src` 只记录不抓取）、不执行 JS、不做通用 HTML 编辑器、不做审美模板库、不做 App UI。
- 原 HTML 文件不修改；输出不自动写入任何存档；`pending` 草稿必须人工确认。
- 解析器自研、零第三方 crate；对外标识符统一使用 `WebPlatform` / `web_` / `web_configurator` 口径。

## 2. 抽取内容

### 2.1 表单层字段

按文档顺序抽取 `input` / `select` / `textarea` / checkbox，并保留：

- `id`、`name`、`key`（缺 id/name 时生成 `field_N` / `composite_N` 并在未知字段报告登记）；
- `label`：`label[for]`、同容器内无 `for` 的前置 `<label>`、包裹 `<label>`、`aria-label` / `title` / `placeholder` / `name` 回退；同容器 `<label>` 里的 `required` / `aria-required` 标记（含 `<span class="required">*</span>`）同时决定该控件是否必填，`label` 文本本身不含星号；
- `kind`（`input` / `select` / `textarea` / `checkbox` / `composite`）与 `type`；
- `options`（`select` 的 `option` / `optgroup`，保留 `value` / `label` / `group` / `selected`）；
- `default_value`（HTML 默认值：`value`、`selected`、`checked`、`textarea` 文本、`select` 首个选项）与 `user_value`（初始取默认值；无默认值时为 `null`，不伪造已填内容）；`value_source` 为 `html_default` / `html_empty`；
- 约束：`required`、`min` / `max` / `step`、`min_length` / `max_length`、`pattern`、`placeholder`、`multiple`、`readonly`、`disabled`；
- `group`：`fieldset > legend`、`data-group` / `data-section` / `data-group-title`、带标题的 `section` / `step` 容器；无分组归入「未分组」；
- `extra_attrs`：未识别的自定义/data 属性原样保留（不静默丢）。

### 2.2 组合控件

识别 chips / 性格标签、技能或奇物列表、起源事件卡等非原生控件，输出为 `kind="composite"` 字段：

- `type`：`chips` / `list` / `cards` / `options`；
- `options`：每个选项的 `value`、`label`、`name`、`description`、`selected`、`extra`（`data-*`）与位置；
- `default_value` / `user_value`：默认选中项数组（无选中时为空数组 / `null`）；
- `multiple`：chips/list/options 默认多选；cards 默认单选，可用 `data-multiple` 覆盖；
- 识别依据为容器 `id` / `class` / `data-*` / `aria-label` 中的组合控件关键词（`chip|tag|trait|personality|skill|relic|oddit|origin|story|stories|event` 及中文对应词），或显式 `data-composite` / `data-options`；含可见原生表单控件的容器不会被误判为组合控件（显式标记除外）。
- **JS 动态渲染的空容器**：`id` / `class` 命中容器样式词（`list|group|grid|chips|tags|cards|options|container`）且带组合控件关键词时，即使子元素为空也保留候选；选项从同页 JS 预设表按容器 `id` / `class` / 标签关键词回填——性格/标签 → `personality|tags|trait|性格|标签` 预设，技能/奇物 → `skill|relic|oddit|技能|奇物` 预设，起源/事件 → `stories|story|origin|event|起源|事件` 预设。字符串项取 `value=label=文本`；对象项按 `id/value/code/key` → `value`、`title/name/label/text` → `label`、`sub/subtitle` → `name`、`detail/desc/description/meta/summary/effect` → `description` 映射，其余字段（如 `icon`、`meta`）原样放入 `extra`，信息不丢。空容器类名带 `hint|desc|help|note|status|message` 时不当作组合控件。

### 2.3 固定文本模板（逐字保留）

- 保留 `generatePreview` 函数定义**逐字原文**；同类函数名含 `preview` / 以 `template` 结尾，或 `buildProfileText` / `generateText` / `buildPrompt` / `buildSummary` 等固定文本模板，在函数体不含 DOM 写入/事件/计时器/网络/剪贴板标记时也逐字保留。
- 输出 `preview_template`：`name`、`language="javascript"`、`source`（原样切片）、`sha256`、`bytes`、`source_info`（script_index / offset / line）。
- 模板是它与世界书/提示词配合的接口，不得改写。

### 2.4 预设数据表（保留为选项/默认数据）

- 从内联 JS 抽取相关常量数组/对象字面量（如 `SERIAL_TYPES`、`ORIGIN_EVENTS`、`RANDOM_TABLE`、技能/奇物/性格表等）：支持单/双引号字符串、无引号对象键、尾逗号、注释；含动态表达式时解析失败记入未提取项报告，不猜测。
- `<script type="application/json">` 的 JSON 数据块按 `id`（缺省 `script_json_N`）保留为预设。
- 输出 `presets`：`name`、`kind`（`array` / `object`）、`value`、`source`（kind / script_index / offset / line）。

### 2.5 丢弃但必须记录

其余 JS（分步、预览交互、复制、完成度、随机生成、Toast、DOM 读写、剪贴板、计时器、网络请求等 UI 外壳）不外泄进产物，逐项写入 `report.unparsed_dynamic_logic`：

- `script_block`：脚本块字符数/字节数、`features`、`functions`、`dropped_functions`、`preserved_templates`、`preview`、`dropped=true`；
- `external_script`：`src`、`fetched=false`（不抓取）；
- `inline_event_handler`：按 `(tag, attr)` 聚合计数与样例；
- `preset_parse_failed`：预设表含动态表达式或非字面量时的解析错误；
- `json_script_parse_failed`：JSON 数据块解析失败。

`report.unknown_fields` 单列：未知 `input type`、缺少 `id`/`name` 的控件、`file` 输入等；`report.parse_warnings` 单列畸形 HTML 告警（未闭合注释/标签/引号/原始文本、未匹配结束标签、嵌套过深等）。无问题时也必须给出 `report.summary` 的全部分类计数（含 0）。

## 3. 字段两路：Persona 映射建议 vs 配置器字段表

`draft_persona` 是只读草稿骨架（`status="draft_requires_review"`、`requires_human_review=true`、`meta.applied_to_save=false`），不写入任何存档，也不自动填值。

- 能对上现有 Persona / `body_profile` 字段的，进入 `draft_persona.mapping_suggestions`，带 `target`、`confidence`（`high` / `medium` / `low`）、`matched_by`（`id` / `name` / `label`）、`matched_token`、`reason`、`suggested_value`、`value_source`、`applied=false`；不臆造用户未提供的人设值。
- 对不上的留在 `configurator_fields`（字段定义 + 默认值 + 用户值），键名进入 `draft_persona.unmapped_field_keys`；后续由微澜原生 Persona 创建向导承载。

映射目标示例：

| 关键词/字段 | 建议 target | 置信度 |
| --- | --- | --- |
| name / 姓名 / 角色名 | `card.identity.name` | high |
| age / 年龄 | `card.identity.age` | high/medium |
| gender / 性别（含 `contains` 匹配） | `card.identity.gender` | medium |
| job / occupation / 身份 / 职业 / 背景 | `card.identity.background` | low |
| height / weight / 体型 / 外貌 / 穿着 | `card.appearance.*` | medium/low |
| 说话与处事 / 性格 / 核心欲望 | `card.psychology.*` | medium |
| 序列能力 / 技能 / 核心能力描述 | `card.capabilities.*` | medium |
| 起源补充 / 隐藏秘密 | `card.identity.origin_supplement` | low |
| 载具 / 奇物 | `card.possessions.*` | medium |
| 敏感度 / 尺寸 / 包皮 / 弯曲 / 阈值 | `card.body_profile.*` | high/medium/low |
| 性器特征 / 私密特征 | `card.body_profile.genital_anatomy.description` | medium |
| 性取向 | `card.psychology.sexual_orientation` | low |
| 不应期 | `card.physiology.refractory_period` | low |
| 偏好 / 性癖 / kink | `card.preferences` | low |
| 性格标签 chips | `card.tags` | medium |
| 起源事件卡 | `card.identity.origin_event` | medium |

## 4. 只读变量绑定校验

`variable_bindings` 对照 `WebPlatformVars` 四件（`ai_variable_json` / `ai_variable_template` / `ai_variable_prompt` / `extend.ai_variable_enabled`）与字段表做只读校验；可传 `card` / `model_config` / 直接字段，或自动识别 HTML 内嵌的 `model_config` JSON；都没有时退化为仅按字段表校验并在 `notices` 说明。

- `four_pieces`：`keys`、`present`、`referenced`、`detected`（`WebPlatformVars::detect` 结果）。
- `skeleton_fields`：`ai_variable_json` 骨架叶子变量（path / leaf / type）。
- `template_validation`：复用 `WebPlatformVars::export` 校验 `ai_variable_template` 的 Handlebars 引用；失败列入绑定问题。
- `references`：HTML 中的 `{{...}}`、`document.getElementById` / `getElementsByName` / `querySelector`、`data-field` / `data-bind` / `data-variable` 与四件变量字面引用（去重计数）。
- `issues`（同时写入 `report.binding_issues`）固定 `kind`：
  - `missing`：HTML 引用的四件变量在 model_config 中缺失（`MISSING_FOUR_PIECE`）；`model_config` 无变量面板（`PANEL_ABSENT`）；字段表字段不在 `ai_variable_json` 骨架中（`FIELD_NOT_IN_SKELETON`）；未提供 model_config 但 HTML 引用了四件（`FOUR_PIECE_NOT_DECLARED`）；骨架非法等；
  - `undefined`：`{{...}}` / DOM / data 属性引用了字段表、骨架、DOM id 中都不存在的目标（`UNDEFINED_REFERENCE` / `UNDEFINED_DOM_REFERENCE`）；模板引用骨架中不存在的字段（`TEMPLATE_REF_UNDEFINED`）；
  - `unused`：`ai_variable_json` 骨架中声明的变量既未匹配到字段表，也未被 HTML 引用（`SKELETON_VAR_UNUSED`）；
  - `type_mismatch`：字段类型与骨架值类型不匹配（如 `number`/`range` 对 `string`、checkbox 对非 `boolean`、多选对非 `array`，`FIELD_TYPE_MISMATCH`）；四件字段类型不合法（`SKELETON_INVALID` / `TEMPLATE_NOT_STRING` 等）。
- 每条问题含 `kind`、`code`、`severity`、`target`、`message`、`source`。

## 5. `import_web_configurator` 工具约定

- 入参：三选一 `path`（限定在工作区 `inbox` / `packs` / `themes` / `exports`，只读）或 `html` / `text`（直接给 HTML 字符串，不抓外链）；可选变量来源 `card`、`model_config` 或直接字段 `ai_variable_json` / `ai_variable_template` / `ai_variable_prompt` / `enabled`（`ai_variable_enabled`）；可选 `out`（仅允许 `exports/` 下草稿文件路径）。
- 默认行为：**不写任何文件**（`written=false`、`out=null`）；只有给 `out` 才写草稿 JSON 到 `exports/`，并返回 `written=true`、`out`、`out_sha256`、`out_bytes`。任何情况下都不写玩家存档，原 HTML 不改写。
- 返回顶层：`ok`、`format="web-configurator-import"`、`schema_version`、`source`（kind / path / sha256 / bytes / chars / html_modified=false）、`draft_persona`、`configurator_fields`、`preview_template`、`presets`、`variable_bindings`、`report`、`written`、`out`。
- 错误语义沿用现有 MCP：参数缺失/类型错误 → invalid params；HTML 为空、编码/校验失败 → `VALIDATION`；路径越界/读失败 → 工作区 `IO` / `FORBIDDEN` 风格；每次调用写审计日志 `tool:import_web_configurator`。

## 6. 边界

- 不做通用 HTML 编辑器、审美模板库、App UI；不做 HTML 转 NPC 卡；不生成 HTML。
- 不改 `world-lore` 运行规则、不改世界模型/存档 schema；不抓取外部网络资源、不执行 JS。
- 零第三方 crate；实现只复用 `world-card` 同一套解析与 `WebPlatformVars` 校验，MCP 层不重写解析逻辑。
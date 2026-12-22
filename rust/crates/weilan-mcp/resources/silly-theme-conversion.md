# 微澜 · Silly 主题转换规则（只读规格）

`convert_silly_theme` 只做确定性 CSS 变量提取，生成微澜主题草案；**不执行 CSS / JS、不加载外链、不下载任何资源、不修改原主题文件**。

## 输入

- `css`：内联 CSS 文本；或 `path`：工作区内 `inbox/`、`packs/`、`themes/`、`exports/` 下相对路径的 `.css` 文件（≤ 256 KiB）。
- `theme_id` / `name`：可选，生成主题草案的标识与名称；`theme_id` 必须满足字母数字 `-` `_`、1..64 字符。

## 解析方式

- 去除 `/* ... */` 注释后，按 `;` 与换行切分声明；允许 `:root { --bg: ...` 这类带选择器/左花括号前缀的首条声明。
- 只处理以 `--` 开头的自定义属性 `--变量: 值`；`!important` 与末尾 `}` 会被剥离。

## 变量映射

| Silly CSS 变量 | 微澜 token | 值类型与规范化 |
|---|---|---|
| `--bg` / `--background` | `app.bg` | 颜色：`transparent` 或 `#RGB`（自动扩成 `#RRGGBB`）/ `#RRGGBB` / `#RRGGBBAA`，统一大写 |
| `--text` / `--color` | `app.fg` | 同上 |
| `--accent` / `--primary` | `button.bg` | 同上 |
| `--panel` | `panel.bg` | 同上 |
| `--card` | `card.bg` | 同上 |
| `--panel-border` / `--border` | `divider.color` | 同上 |
| `--name` | `app.accent` | 同上 |
| `--quote` | `bubble_ai.bg` | 同上 |
| `--bubble-user` | `bubble_user.bg` | 同上 |
| `--bubble-ai` | `bubble_ai.bg` | 同上 |
| `--radius` | `radius.md` | 整数（可带 `px`），范围 0..=96 |
| `--font` | `font.sans` | 非空文本 ≤ 160 字符 |

- 每个候选 token 都会走 `world_theme::ThemePack::from_json` + `validate` 本地校验；不通过的值记入 `unsupported[]`。
- 未列入上表的变量记入 `unsupported[]`，不猜测映射。

## 明确拒绝的值

包含 `url(`、`javascript:`、`<script`、`expression(`、`http://`、`https://`、`var(`、`calc(`、`gradient(` 的值一律跳过并记入 `unsupported[]`；`rgb()` / `rgba()` 等非十六进制颜色也不做转换。

## 输出

返回 `theme`（微澜主题草案 JSON）、`extracted[]`、`extracted_count`、`unsupported[]`、`skipped_count`、`warnings[]`。产物是草案，可由作者继续编辑，再走 `preview_patch` / `apply_patch` 落盘。
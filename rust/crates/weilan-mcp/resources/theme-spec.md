# 微澜 · 主题包规范（只读规格）

主题包是声明式 `theme.json + assets/`，不执行外部 CSS / JS，不访问网络。

## 目录结构

```
themes/<theme_id>/
  theme.json
  assets/<name>
```

## theme.json

- `theme_id`：必填，1..64 字符，仅 `[A-Za-z0-9_-]`。
- `name`：可选，缺省为 `theme_id`。
- `version`：可选，缺省 `1.0.0`。
- `extends`：可选，父主题 id；不得自引用或形成环；合并时子覆盖父。
- `tokens`：必填非空对象；键必须来自以下分区：
  `app`、`chat`、`panel`、`dialog`、`topbar`、`sidebar`、`bubble_user`、`bubble_ai`、`bubble_narrator`、`bubble_system`、`input`、`button`、`card`、`divider`、`shadow`、`radius`、`font`、`background`、`overlay`、`motion`。
- 每个分区是标量 token 对象（不允许嵌套对象/数组）；
  - `color` / `background_color`：`#RRGGBB` / `#RRGGBBAA` 或 `transparent`；
  - `opacity` / `alpha`：0..=1000；
  - `blur`：0..=64；
  - `radius`：0..=96；
  - 字符串禁止 `javascript:`、`<script`、`url(`、`expression(`、`http://`、`https://`。
- `assets[]`：`{"name","bytes","sha256"?}`；`name` 只能是相对文件名（禁止 `..`、绝对路径、反斜杠）；扩展名白名单：
  `png`、`jpg`、`jpeg`、`webp`、`svg`、`ttf`、`otf`、`woff2`。
- 单资源上限 8 MiB，总资源上限 32 MiB。

## 优先级与归属

App 默认主题 < 卡/游戏主题 < 玩家覆盖设置。玩家可恢复默认或关闭作者主题，不被锁死。
主题可独立存在，也可通过内容包 `themes` 数组（`attach_theme_to_pack`）绑定；卡卸载时按引用计数清理，多卡共用不误删。

## 作者侧写入

`upsert_theme_tokens`、`attach_theme_to_pack` 只生成待应用 patch；必须 `apply_patch` 携带 `patch_id` 才落盘，支持 dry-run 与备份。校验失败 patch 拒绝且不落库，并写审计。
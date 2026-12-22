# 微澜 · PNG 角色卡读取规则（只读规格）

- 识别 PNG 签名 `89 50 4E 47 0D 0A 1A 0A`，解析 `IHDR` / `tEXt` / `iTXt` 等数据块（由 `world-card::png` 统一实现，MCP 不另写解析器）。
- 读取 `tEXt` 文本块关键字：
  - `ccv3`：V3 卡 JSON（Base64 编码，解码后按 JSON 解析）。
  - `chara`：V2/V3 兼容卡 JSON。
- 两者同时存在：**优先 `ccv3`**，`chara` 记入 `ignored_fields` / `skipped_items`，并返回 `PNG_CHARA_SUPERSEDED_BY_CCV3` warning。
- PNG 中没有 `chara` 或 `ccv3`：返回校验失败 `VALIDATION`，不生成空卡。
- 原图原样保存为资产 `card.png`（`kind = card_image`，记录 `sha256` 与 `bytes`），不解码、不改像素。
- 工具 `extract_png_card` 只接受工作区白名单目录（`inbox/`、`packs/`）内的相对路径，或内联 `png_base64`；拒绝绝对路径、`..`、符号链接逃逸与 `save_*.db`。
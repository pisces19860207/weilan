# 给 Claude / 通用 agent 的入口（与 AGENTS.md 同源）

> 本仓的开工须知只有**一份**：见 [`AGENTS.md`](AGENTS.md)。本文件只是入口，**不要在这里写第二套规矩**。

必须知道的三句：

1. **先同步再动手**：`git fetch origin` 后 `git rev-list --left-right --count origin/main...HEAD` 左侧必须是 0；统一入口 `python tools\preflight.py`。
2. **不要在主工作树直接改**：一个 agent 一个分支/工作树；`merge --no-ff` 允许。
3. **世界模型是唯一事实权威**：UI 与 LLM 不直连数据库；回复候选不写状态，只有 `commit_turn` 生效一次。

细则：[`docs/开工纪律.md`](docs/开工纪律.md) · [`docs/工作纪律.md`](docs/工作纪律.md) · 私有侧 `..\_weilan-private\docs\制度总账.md`（公开仓 [`docs/制度总账.md`](docs/制度总账.md) 为占位）。
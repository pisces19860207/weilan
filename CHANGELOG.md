## 2026-12-21

- 初始化微澜仓库：按主仓证道（zhengdao）的纪律建立 `AGENTS.md`、`docs/工作纪律.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`docs/在飞.md`、`docs/设计稿索引.md` 与 `tools/preflight.py`、`tools/hooks/pre-commit`。
- 设计基线：微澜设计稿 v1.70（SillyTavern 生态对齐与简化边界）。

## 2026-12-21 · CI 骨架

- 新增 `.github/workflows/ci.yml`：`discipline` job（纪律与仓库卫生）、`rust` job（检测到 `rust/Cargo.toml` 后激活）、`android` job（检测到 `gradlew` 后激活）；未建立工程时打印原因并明确跳过，不伪造结果。
- 新增 `tools/ci_checks.py`：关键文件、禁止入库文件、秘密扫描、Python/shell 语法、JSON、workflow 形状、Markdown 本地链接、大文件检查。
- 新增 `docs/CI.md`：工作流说明、门禁口径与 Action 版本来源（核对日期 2026-12-21）。
- 新增 `.github/dependabot.yml`：每周检查 `github-actions` 更新。
- 同步更新 `AGENTS.md`、`README.md`、`docs/开工纪律.md`、`docs/制度总账.md`、`tools/README.md`。

## 2026-12-21 · 账本一致性门禁

- 新增 `tools/check_ledger.py`：制度总账编号/状态/复核周期/引用可达检查，在飞表格式/日期/状态/租约范围检查，`--selftest` 八例正负例。
- CI `discipline` job 增加账本门禁（先 `--selftest` 再实检）。
- 制度总账修正 T-24 的主仓引用写法，新增 T-27（账本一致性门禁，共 27 条）。
- 同步更新 `AGENTS.md`、`README.md`、`docs/CI.md`、`docs/开工纪律.md`、`tools/README.md`、`tools/preflight.py`、`tools/ci_checks.py`。
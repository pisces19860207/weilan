# 给 AI agent 的开工须知（微澜 weilan）

> 这个仓库可能同时有多个 agent 在干活。**开工纪律只有这一份入口**；细则看
> [`docs/开工纪律.md`](docs/开工纪律.md) 与 [`docs/工作纪律.md`](docs/工作纪律.md)。
> 口径沿用主仓证道（`zhengdao`）的纪律，按微澜的世界模型架构落地。
> **先花 30 秒核对，能省掉半天重做。**

## 五条铁律

1. **先同步，再动手。** 先 `git fetch origin`，确认
   `git rev-list --left-right --count origin/main...HEAD` 的**左侧是 0**。
   落后就别写代码：你看到的代码不是大家看到的代码。
2. **先查重、先查设计，再动手。** 读 [`docs/设计稿索引.md`](docs/设计稿索引.md)，并查私有侧制度总账 `..\_weilan-private\docs\制度总账.md`（公开仓 [`docs/制度总账.md`](docs/制度总账.md) 只是占位），用功能关键词反查。设计稿 **v1.70 明确不做**的项
   （§11.63.9：任意 JS/STscript、多用户、云同步、离线假玩、原生 Text Completion、媒体扩展、VN、自动 Swipe/Continue 等）
   **不许复活**，除非用户再次明确拍板。
3. **不在主工作树 `main` 上直接改。** 一个 agent 一个分支 / 一个工作树
   （`git worktree add`），做完再 `merge --no-ff`。合并提交走 `pre-merge-commit`。
4. **世界模型是唯一事实权威。** UI 与 LLM 不直连 SQLite；LLM 只叙事、只提议；
   未选中的回复候选不写世界状态，**只有 `commit_turn` 提交选中候选才生效一次**；
   世界状态写入必须经 `world-patch` 校验。
   **代码语言边界（T-46）**：第一方产品代码只能是 Rust 底子（`rust/**`）+ Kotlin 外壳（`app/src/**`）+ Jetpack Compose UI；禁止 Java/C/C++/JS/TS/Python 等语言、Groovy `.gradle`、`res/layout*` XML 布局与传统 View 体系进入产品代码；第一方文件头、许可证与第三方许可证登记/随包分别走 `check_first_party_headers.py`、`check_license_registry.py`、`check_license_assets.py`。
5. **先核最新外部事实，再动手。** 涉及世界模型 / 神经元 / 大模型 / 第三方 API / SDK / 标准协议 / 平台政策的活，先搜**官方文档 / 最新发布 / changelog**，
   采用最新且主流在用的方案，把来源链接、版本或日期写进交付报告，并在数据层带 `source` + `asOf`；没有官方来源就标「未核最新」。
   **不知道就搜，禁止凭记忆沿用旧模型 ID / 旧接口 / 旧标准**（例：DeepSeek 旧 `deepseek-chat` 已停服，当前用 `deepseek-flash`，以官方文档/实测为准；大模型几乎月更）。

## 开工前跑这一条（唯一入口）

```powershell
cd C:\Users\guoli\AndroidStudioProjects\weilan
python tools\preflight.py -k <功能关键词> -p <你打算新增或修改的文件>
```

退出码 **0 = 可以开工**；**1 = 有阻塞项**（落后 / 在 main / 关键词命中 / 缺关键文档 / 禁止入库文件），先看它列出来的内容。

首次克隆或钩子状态不一致时：

```powershell
python tools\preflight.py --install-hooks
```

## 硬闸

`tools/hooks/pre-commit`（由 `preflight.py --install-hooks` 安装）会在以下情况拒绝提交：

| 拦什么 | 为什么 |
|---|---|
| 在 `main` 上直接提交（合并提交除外） | 主工作树是集成用的，直接改会冲掉别人的在途改动 |
| 暂存区出现密钥 / keystore / `.env` / `local.properties` | 进了历史就洗不掉 |
| 暂存区出现明显的脚本型非法内容（如 `eval(`、`child_process`、`dangerouslySetInnerHTML`） | 微澜不运行任意 JS/STscript，也不在内容层执行代码 |

确实需要绕过：`WEILAN_HOOK_BYPASS=1 git commit ...`，**并在提交信息里写明为什么**。

## 交付必须带五件

1. `DONE(证据)` / `ABANDONED(原因)` 逐项对照任务判据；**缺项＝未完成**；
2. 改动文件与提交短号；没改哪些也写清；
3. 实际跑过的验证命令与读数（区别「真跑」「单测」「仅读代码」「推断」）；交付前至少跑 `python tools\ci_checks.py`、`python tools\check_first_party_headers.py`、`python tools\check_license_registry.py` 与 `python tools\check_ledger.py`（改了账本时先 `--selftest`）；
4. 未解决项 / 未知项 / 需要用户拍板项；
5. **清洁回执**：临时脚本、截图、日志、锁、工作树、分支、磁盘前后（各一行）。

> CI 读数是证据的一部分：推送后看 `.github/workflows/ci.yml` 对应 run；CI 绿不等于验收绿，功能判据仍逐项对照。

## 该读哪个文件

| 想知道 | 读 |
|---|---|
| 每一步怎么开工、怎么交付 | [`docs/开工纪律.md`](docs/开工纪律.md) |
| 完整工作纪律与禁区 | [`docs/工作纪律.md`](docs/工作纪律.md) |
| 每条规矩的依据、机制、复核周期 | 私有侧 `..\_weilan-private\docs\制度总账.md`（公开仓 [`docs/制度总账.md`](docs/制度总账.md) 只是占位） |
| 设计稿版本、里程碑、开工顺序 | [`docs/设计稿索引.md`](docs/设计稿索引.md) |
| 谁在改哪些文件（文件租约） | 私有侧 `..\_weilan-private\docs\在飞.md`（公开仓 [`docs/在飞.md`](docs/在飞.md) 只是占位） |
| CI 门禁、条件 job、Action 版本 | [`docs/CI.md`](docs/CI.md) |
| 当前阶段与目录 | [`README.md`](README.md) |

## 微澜专属提醒

- **不做离线假玩**：无网络 / 无可达 LLM 后端不能推进新回合；世界时钟本地补算不算游玩。
- **回复候选不是提交**：Swipe / 重生成 / Continue / Impersonate 只产草稿；`commit_turn` 一次提交；同草稿重复提交返回 `Conflict`。
- **显示型正则只读**：`FormatRule` 只改 `text_display`，永不动 `text_raw`、`world_effects` 或世界状态。
- **密钥不进仓库**：连接档案只存 `secret_ref`；备份 zip 不含 API 密钥；日志不打印密钥。
- **内容素材与用户存档不进本仓库**：本仓只放代码、Schema、测试夹具（脱敏/虚构）与工程文档。
- **能用世界模型接管的就交给世界模型**；新功能先问「这段状态该由谁持有」，不要塞进 UI 或提示词里。
- **全自研，零第三方**（ADR-0002 / T-29）：Rust 内核与规格层只用 Rust `std` 与 workspace 路径包；不引入 serde/serde_json/regex 等外部 crate；Schema 遇到未支持 pattern/format/关键字要显式报错，不能静默放宽。
- **新写/改代码先写文件头与声明**（T-41）：所有第一方 `.kt/.kts/.rs/.py/.toml/.properties/.yml/.yaml`、`tools/hooks/*`、`AndroidManifest.xml` 与 `res/**/*.xml` 顶部固定两行「版权声明 + 第一方代码声明」，其后保留「本文件职责 / 口径 / 依赖边界」中文说明；改职责或边界时同步改文件头，不能只复制不改。新增文件可先跑 `python tools\check_first_party_headers.py --fix` 再补说明；第三方 `gradlew`、`gradlew.bat`、`gradle/wrapper/*`、`rust/Cargo.lock` 不盖第一方章。
- **第三方先登记再使用**（T-40）：尽量不用第三方；任何新增/替换/升级 Gradle 依赖、构建插件或 `licenses/*.txt`，必须先登记 `licenses/dependencies.json`、`THIRD-PARTY-LICENSES.md` 与 `licenses/README.md`，Rust 禁止第三方 crate；第三方原有版权/许可声明不得删除或改写成第一方；`python tools\check_license_registry.py` 必须通过。
- **账本只在私有侧**（T-43）：制度总账与在飞表实际内容存 `..\_weilan-private\docs\`，公开仓 [`docs/制度总账.md`](docs/制度总账.md) / [`docs/在飞.md`](docs/在飞.md) 只是占位；开工登记、收工销行、补制度条目都改私有侧，不要往公开占位里补；本地 `tools/check_ledger.py` 读私有侧，CI 无私有侧时明确 SKIP。
- **干完活自己打扫干净，别撑爆 C 盘**（T-42 / T-49）：交付前删自己产生的临时脚本/截图/日志/下载/测试目录与构建中间产物（如 `$env:TEMP\weilan-*`、`rust/target`、`app/build` 中非交付产物；需要留作真机验收的 debug APK 除外），清理前后 C 盘可用空间写进清洁回执；**每个 worktree 的 `rust/target` 收工必清**（连续复测需保留时在回执写明原因与体积），单份 > 5 GiB 或 C 盘可用 < 10 GB 立即清；**禁止**无差别 `git clean -fdx`、清别人工作树/未提交改动、清全局 Gradle/Cargo 缓存或删用户文件。

## 工具与报告

- 先在 `tools/` 与本仓已有模块里找；能复用就不要另造，**不要顺手写一次性脚本丢在根目录**；用完归档或删除。
- 提交信息用中文、一次提交只做一件事；`git add <具体文件>`，不用 `git add -A`；中文提交信息走 `git commit -F <UTF-8 文件>`。
- 代码注释用中文，先说结论再说原因；`TODO` / `FIXME` 带任务号或设计稿章节号。
- 发现新坑：追加到私有侧 `..\_weilan-private\docs\制度总账.md` 或 `docs/工作纪律.md` 的变更记录，并写明依据；**不要回改已发布结论**。
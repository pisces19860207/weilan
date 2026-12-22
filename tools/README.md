# 微澜工具目录

- `tools/preflight.py`：开工前唯一检查入口。纯 Python 标准库。
  - `python tools/preflight.py -k <关键词> -p <路径>`：同步检查 / 分支检查 / 关键词反查 / 禁止入库文件检查。
  - `python tools/preflight.py --install-hooks`：安装 `tools/hooks/*` 到 `.git/hooks/`。
  - `python tools/preflight.py doctor`：关键文件、钩子一致性、已跟踪 forbidden 文件体检。
- `tools/ci_checks.py`：CI 与交付前纪律检查（关键文件、禁止入库、秘密扫描、Python/shell 语法、JSON、workflow 形状、Markdown 本地链接、大文件）。CI 的 `discipline` job 与本地交付前都跑它。
- `tools/check_release.py`：发布版本门禁（纯 Python 标准库）。校验 `app/build.gradle.kts` 的 `versionName`（x.y.z 语义化版本）与 `versionCode`（正整数）、`CHANGELOG.md` 是否含 `## v<version>` 段落，以及传入 `--tag vX.Y.Z` 时 tag 是否与 `versionName` 一致；`--selftest` 先跑正负例。CI `discipline` job 跑 `--selftest` + `--check-version`，发布 workflow 跑 `--tag`。
- `tools/check_ledger.py`：账本一致性门禁。实际账本在私有侧 `..\_weilan-private\docs\`，公开仓同名文件只是占位；自动优先读私有侧（`WEILAN_PRIVATE_ROOT` 可覆盖），私有侧不可用时明确 `SKIP` 退 0（CI 同主仓口径），绝不把占位当空账本判绿。检查制度总账 `T-xx` 编号/状态/复核周期/引用可达，以及在飞表表头、列数、日期、状态、任务号唯一和租约范围；`--selftest` 先跑正负例自检。CI `discipline` job 与本地交付前都跑它。
- `tools/check_16k_alignment.py`：Android 16KB 页对齐门禁（纯 Python 标准库）。解析 APK / `.so` 的 ELF `PT_LOAD`，要求 `p_align >= 0x4000` 且 `p_offset` 与 `p_vaddr` 对 16KB 同余；`--selftest` 先跑合成正负例，`--artifact 'app/build/outputs/apk/debug/*.apk'` 查包内 `.so`。CI 的 Android job 在 `assembleDebug` 后必跑；本地可用 `--so` 或默认扫描生成目录。
- `tools/check_license_assets.py`：APK 许可文本随包门禁（纯 Python 标准库）。检查 APK 内 `assets/licenses/LICENSE-weilan.txt`、`THIRD-PARTY-LICENSES.md`、`Apache-2.0.txt` 齐全、非空、与仓库真源逐字节一致且 Apache 正文 SHA256 未漂移；`--selftest` 先证明缺文件/空文件/旧内容/无资产都会红，`--artifact 'app/build/outputs/apk/debug/*.apk'` 查包内资产。CI 的 Android job 在 `assembleDebug` 后必跑。
- `tools/check_license_registry.py`：许可证与第三方依赖登记门禁（纯 Python 标准库）。Gradle 依赖坐标/构建插件必须登记在 `licenses/dependencies.json` 且写进 `THIRD-PARTY-LICENSES.md`；`licenses/*.txt` 必须登记摘要与正文文件名；`rust/Cargo.lock` 不允许第三方来源；`--selftest` 证明新依赖/新许可证/第三方 crate/新插件均判红。CI `discipline` job 必跑。
- `tools/check_first_party_headers.py`：第一方代码头门禁（纯 Python 标准库）。要求第一方 `.kt/.kts/.rs/.py/.toml/.properties/.yml/.yaml`、`tools/hooks/*`、`AndroidManifest.xml` 与 `res/**/*.xml` 开头带版权与「第一方代码」声明；第三方 `gradlew*`、`gradle/wrapper/*`、`rust/Cargo.lock` 不盖第一方章；`--fix` 可补头且保留 shebang/coding/XML 声明；`--selftest` 证明缺头、只写一半、shebang 错位均判红。CI `discipline` job 必跑。
- `tools/check_language_boundary.py`：代码语言边界门禁（纯 Python 标准库）。第一方产品代码只允许 `rust/` 下的 Rust 内核、`app/src/**` 下的 Kotlin 外壳与 Jetpack Compose UI；禁止 Java/C/C++/JS/TS/Python 等语言进入产品代码，禁止 Groovy `.gradle`、`res/layout*` XML 布局及 AppCompat/Fragment/RecyclerView/Material Views 等传统 View 依赖；`--selftest` 覆盖 Java/XML 布局/View 导入/rust 下 Python/app 下 Rust/JS/缺 Compose 开关等负例。CI `discipline` job 必跑。
- `tools/check_unsafe_boundary.py`：unsafe 边界门禁（纯 Python 标准库）。`rust/` 下仅允许 `world-ffi/src/jni.rs`、`world-ffi/src/android_sqlite.rs`、`world-store/src/sqlite_ffi.rs`、`world-store/src/sqlite_loader.rs` 这四个 FFI / 动态加载薄层出现 `unsafe`；其他文件可执行代码出现 `unsafe` 直接判红（注释提及不算），`--selftest` 证明正负例。CI `discipline` job 必跑。
- `tools/hooks/pre-commit`：拦截 main 直提交、禁止入库文件、明显脚本内容。
- `tools/hooks/pre-merge-commit`：合并提交转交 pre-commit 检查（放行合并路径）。

规矩：

- 工具跟代码走、要过 review；一次性脚本放临时目录，用完删除或归档，不留根目录。
- 新造/更新工具必须在本文件或 `docs/制度总账.md` 补一行说明。
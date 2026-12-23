# 微澜 · CI 与门禁

> CI 尽早立起来：M0 还没有代码时，先把**纪律、仓库卫生、文档链接、秘密扫描**和**Rust / Android 条件 job 骨架**放好；
> 代码落地后对应 job 自动从「明确跳过」切换为「真跑」。**跳过要打印原因，不伪造绿灯。**

## 工作流

文件：[`.github/workflows/ci.yml`](../.github/workflows/ci.yml)

触发：`push` 到 `main`、指向 `main` 的 `pull_request`、`workflow_dispatch`；并作为可复用工作流供 `release.yml` 通过 `workflow_call` 调用。

并发：同一 ref 的旧运行在 PR 上取消；`main` 上不取消（`cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}`），避免掐掉别人正在等的构建。

### Job 1：纪律与仓库卫生（现在生效）

运行：`python tools/ci_checks.py`

检查项：

- 关键文件齐全（AGENTS / 纪律 / 制度总账 / 在飞 / 设计稿索引 / 钩子 / workflow / `LICENSE`、`CLA.md`、`THIRD-PARTY-LICENSES.md`、`licenses/` 等）；
- 许可口径（T-38）：`LICENSE` 的保留所有权利与 CLA 指引、`CLA.md` 再许可条款、`THIRD-PARTY-LICENSES.md` 随包名与 Apache-2.0 声明、`licenses/Apache-2.0.txt` SHA256、`app/build.gradle.kts` 的 `syncLicenseAssets` 与 assets 接线；
- 已跟踪文件未命中禁止入库规则（密钥、keystore、`.env`、`local.properties`、数据库、存档、构建包等）；
- 高信号秘密扫描（GitHub PAT、AWS key、`sk-`、Slack token、私钥块）；
- `tools/**/*.py` Python 语法；
- `tools/hooks/*` shell 语法（`sh -n`，CI ubuntu 必跑）；
- 已跟踪 `.json` 文件合法 JSON；
- workflow 基本形状（`on:`、`jobs:`、无 Tab 缩进）；
- 全部 Markdown 相对链接指向真实存在的本地文件；
- 跟踪文件不超过 10 MiB。

随后运行许可证与依赖登记门禁（T-40）：

```bash
python3 tools/check_license_registry.py --selftest
python3 tools/check_license_registry.py
```

- 尽量不用第三方：`rust/Cargo.lock` 出现 `registry+` / `git+` 第三方 crate 来源直接判红；
- Gradle 依赖坐标与构建插件必须出现在 `licenses/dependencies.json`，且坐标/插件 id 与许可证写进 `THIRD-PARTY-LICENSES.md`；新增未登记依赖或插件判红；
- `licenses/*.txt` 与 `dependencies.json` 的 `licenseFiles` 双向一致、SHA256 匹配，且文件名登记在 `licenses/README.md` 与 `THIRD-PARTY-LICENSES.md`；未登记的新许可证正文判红；
- 动态/非字面量依赖（变量或 `gradle/libs.versions.toml`）无法核对，直接判红，防绕过登记；
- `--selftest` 用合成正负例先证明：已登记判绿、新依赖/新许可证/第三方 Rust crate/新插件均判红。

随后运行发布版本门禁（T-45）：

```bash
python3 tools/check_release.py --selftest
python3 tools/check_release.py --check-version
```

- 校验 `app/build.gradle.kts` 的 `versionName`（`x.y.z` 语义化版本）与 `versionCode`（正整数）存在且合法；
- 校验 `CHANGELOG.md` 含 `## v<versionName>` 段落（发布前必须定稿）；
- 发布 workflow 额外跑 `--tag vX.Y.Z`，校验 tag 与 `versionName` 一致；
- `--selftest` 覆盖版本非法、`versionCode<=0`、缺 CHANGELOG 段落、tag 不匹配等正负例。

随后运行第一方代码头门禁（T-41）：

```bash
python3 tools/check_first_party_headers.py --selftest
python3 tools/check_first_party_headers.py
```

- 第一方源码、构建脚本、工具脚本、CI 配置、Manifest 与 XML 资源开头必须带版权声明与「第一方代码」声明；缺失、只写一半或把 shebang / coding / XML 声明挤错位置都判红；
- 第三方 `gradlew`、`gradlew.bat`、`gradle/wrapper/*`、`rust/Cargo.lock` 不盖第一方章，避免把专有声明误加到第三方文件上；
- `--selftest` 用合成正负例先证明：合规判绿、缺头判红、只写一半判红、`--fix` 补齐且不挤走 shebang、错位判红。

> 第一方代码、许可证、第三方许可证的门禁分工（全部在 CI `discipline`/Android job 生效）：
>
> | 门禁 | 脚本 | 防什么 |
> |---|---|---|
> | 第一方代码头/声明（T-41） | `check_first_party_headers.py` | 第一方文件缺版权与「第一方代码」声明；第三方文件误盖第一方章 |
> | 第一方许可口径（T-38） | `ci_checks.py` | `LICENSE`/`CLA.md`/`THIRD-PARTY-LICENSES.md`/`licenses/Apache-2.0.txt` 与 APK 许可装配漂移 |
> | 第三方许可证与依赖登记（T-40） | `check_license_registry.py` | 新增 Gradle 依赖/插件/许可证正文未登记；第三方 Rust crate 混入 |
> | APK 许可随包（T-39） | `check_license_assets.py` | 打出的 APK 缺少/篡改第一方与第三方许可文本 |
> | 代码语言边界（T-46） | `check_language_boundary.py` | 产品代码混入 Rust/Kotlin/Compose 之外的语言、XML 布局或传统 View 框架 |

随后运行代码语言边界门禁（T-46）：

```bash
python3 tools/check_language_boundary.py --selftest
python3 tools/check_language_boundary.py
```

- 第一方产品代码只允许 **Rust 内核（`rust/**`）+ Kotlin 外壳（`app/src/**`）+ Jetpack Compose UI**；
- 禁止 `app/` 出现 `.java`、`.c/.cpp`、`.js/.ts`、`.py`、`.rs` 等非 Kotlin 源码，禁止 `rust/` 出现非 Rust 产品源码；禁止 Groovy `.gradle`；
- 禁止 `res/layout*` XML 布局与 `android.widget.` / `android.view.` / AppCompat / Fragment / RecyclerView / Material Views / `findViewById` / `setContentView` / `R.layout` 等传统 View 体系；
- 要求 `app/build.gradle.kts` 保留 Compose 插件、`compose = true`、`androidx.compose` 依赖，且 `app/src/main` 有 Compose `setContent` 入口；
- `--selftest` 覆盖 Java、XML 布局、View 导入、`rust/` 下 Python、`app/` 下 Rust/JS、缺 Compose 开关等负例。

随后运行 unsafe 边界门禁：

```bash
python3 tools/check_unsafe_boundary.py --selftest
python3 tools/check_unsafe_boundary.py
```

- `rust/` 下仅允许白名单中的 FFI / 动态加载薄层使用 `unsafe`：`world-ffi/src/jni.rs`、`world-ffi/src/android_sqlite.rs`、`world-store/src/sqlite_ffi.rs`、`world-store/src/sqlite_loader.rs`；
- 其他 Rust 文件若出现可执行代码中的 `unsafe` 直接判红（注释里的说明文字不算）；业务 crate 的 `#![forbid(unsafe_code)]` 仍是编译期第一道防线，本门禁防白名单漂移；
- `--selftest` 用合成正负例验证白名单通过、业务文件违例、注释提及不误报。

随后运行账本一致性门禁（T-27 / T-43）：

```bash
python tools/check_ledger.py --selftest
python tools/check_ledger.py
```

- 实际账本在私有侧：`docs/制度总账.md` 与 `docs/在飞.md` 在公开仓只是占位；本地 `check_ledger.py` 自动读取 `..\_weilan-private\docs\`（可用 `WEILAN_PRIVATE_ROOT` 覆盖），GitHub CI 无私有侧时打印 `[SKIP]` 并退 0（同主仓口径，不伪造 PASS）；
- 读到的制度总账：`T-xx` 编号不重复、不缺号、两位补零；每行六列；状态与复核周期格式合法；全体 Markdown 中引用的 `T-xx` 都能在总账找到（`主仓证道 T-xx` 不算微澜引用）；
- 读到的在飞表：表头与六列结构、开始日期、状态合法；活跃表任务号唯一；租约范围不得写成 `*` / `.` / 全仓；
- `--selftest` 用合成正负例先证明门禁会红（重复、缺号、悬空引用、坏日期、过宽租约、坏列数），并验证占位＋私有侧缺失时明确 SKIP、占位＋私有侧存在时照常校验引用。

本地等价命令：

```powershell
python tools\ci_checks.py
python tools\check_license_registry.py --selftest
python tools\check_license_registry.py
python tools\check_first_party_headers.py --selftest
python tools\check_first_party_headers.py
python tools\check_ledger.py --selftest
python tools\check_ledger.py
```

### Job 2：Rust 世界模型内核（M0 起生效）

检测 `rust/Cargo.toml`：

- 不存在：打印「rust/Cargo.toml 尚未建立，Rust job 明确跳过」，job 绿色但**不声称跑过测试**；
- 存在：安装 stable 工具链（含 `rustfmt`、`clippy`）+ Cargo 缓存，运行
  `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features`、`cargo run --manifest-path rust/Cargo.toml -p weilan-cli -- validate-fixtures --report spec/reports/m0-import-report.md`，并用 `git diff --exit-code -- spec/reports/m0-import-report.md` 确认 M0 导入报告未过期。
- M0 已落地 `rust/` workspace（12 crate + 2 bin）、16 份 Schema、夹具与最小校验 CLI；Rust 内核为零第三方依赖（[ADR-0002](ADR-0002-全自研零第三方依赖.md)，T-29）：`cargo test` 内 `cargo_lock_has_no_third_party_dependencies` 会断言 `rust/Cargo.lock` 无 `registry+`/`git+` 来源。详见 [`M0规格冻结.md`](M0规格冻结.md)。
- M1 起持久层通过手写 C ABI 动态加载系统 SQLite（[ADR-0003](ADR-0003-系统SQLite薄FFI.md)，T-30；系统库属平台库豁免，不算第三方 crate）：Rust job 在格式检查前增加「确认并安装系统 SQLite」步骤（缺少 `libsqlite3.so` 或 `sqlite3` 时执行 `sudo apt-get update && sudo apt-get install -y libsqlite3-dev sqlite3`，并打印 `sqlite3 --version` 与 `ldconfig -p | grep libsqlite3`），在单测后增加「系统 SQLite 运行时探测」步骤（`weilan-cli sqlite-version`，打印 JSON 并断言含 `"version"`）。详见 [`M1交付.md`](M1交付.md)。

### Job 3：Android App（条件激活）

检测仓库根 `gradlew`：

- 不存在：打印「尚未建立（M0 未开工），Android job 明确跳过」；
- 存在：安装 Temurin 21、Android SDK、Rust 工具链（含 `aarch64-linux-android` target）与 `app/build.gradle.kts` 声明的 NDK，运行
  `./gradlew --no-daemon testDebugUnitTest lint assembleDebug`；
- 构建完成后运行 **16KB 页对齐门禁**：
  ```bash
  python3 tools/check_16k_alignment.py --selftest
  python3 tools/check_16k_alignment.py --artifact 'app/build/outputs/apk/debug/*.apk'
  ```
  逐个检查 APK 内 `lib/<abi>/*.so`：每个 `PT_LOAD` 的 `p_align >= 0x4000`、是 16KB 的整数倍，且 `p_offset ≡ p_vaddr (mod 0x4000)`。4KB 对齐、同余违例、空 `.so` 包都直接判红；漏了不会在 4KB 页设备崩，而是在 16KB 页设备上 `loadLibrary` 失败，所以必须由 CI 挡。
- 构建完成后还运行 **APK 许可文本随包门禁**（T-39）：
  ```bash
  python3 tools/check_license_assets.py --selftest
  python3 tools/check_license_assets.py --artifact 'app/build/outputs/apk/debug/*.apk'
  ```
  检查 APK 内 `assets/licenses/LICENSE-weilan.txt`、`THIRD-PARTY-LICENSES.md`、`Apache-2.0.txt` 齐全、非空、与仓库真源逐字节一致，且 Apache 正文 SHA256 未漂移；缺任一文件、空文件或打包了旧内容都直接判红。
- 本地等价命令：`python tools\check_16k_alignment.py --selftest`、`python tools\check_16k_alignment.py --artifact 'app\build\outputs\apk\debug\*.apk'`、`python tools\check_license_assets.py --selftest`、`python tools\check_license_assets.py --artifact 'app\build\outputs\apk\debug\*.apk'`；Rust 侧链接参数已在 `app/build.gradle.kts` 固定为 `-Wl,-z,max-page-size=16384` 与 `-Wl,-z,common-page-size=16384`（NDK 27 不默认 16KB）。
- ⚠️ JDK / AGP / compileSdk / minSdk 在 M0/M5 落地 Android 工程时按设计稿与主仓口径复核后更新本 workflow 与 `docs/CI.md`；当前只是骨架，不把它当成最终版本承诺。

### 发布工作流：发布签包与 GitHub Release（T-45）

文件：[`.github/workflows/release.yml`](../.github/workflows/release.yml)，流程见 [`发布流程.md`](发布流程.md)。

- 触发：push `v*` tag；**只有用户明确确认发版后才打 tag**。
- `ci` job：`uses: ./.github/workflows/ci.yml`，先跑全套 CI 门禁（纪律、许可、Rust、Android Debug 构建与产物门禁），不绿不发布。
- `validate` job：要求 tag 提交在 `origin/main` 历史内；跑 `check_release.py --selftest` 与 `--tag vX.Y.Z`，核对 tag / `versionName` / `CHANGELOG`。
- `build` job：用与主仓同名的 GitHub Secrets 注入共享 release keystore（`RELEASE_KEYSTORE_B64`、`RELEASE_KEYSTORE_PASSWORD`、`RELEASE_KEY_ALIAS`），先用 `keytool` 校验证书 SHA-256 = `B93169F2…86EC2`，再通过 `ZHENGDAO_KEYSTORE_*` 环境变量构建 `:app:assembleRelease`；随后跑 `apksigner verify`（`--verbose` + `--print-certs` 校验产物证书指纹）、16KB 对齐、APK 许可随包门禁，产出 `weilan-vX.Y.Z-arm64-v8a.apk` + `SHA256SUMS`，用 `gh release create` 创建 release（已存在则拒绝覆盖）。
- 当前状态（2026-12-23 收口）：工作流与门禁已就位；**v0.1.0 已发布**（tag 指向 `e964986`，Release 工作流成功，产物签名与主仓、终端仓同一把 release key）；发布签名、Secrets 命名与指纹门禁已和主仓对齐，详见 [`发布流程.md`](发布流程.md)。

## 依赖版本（核对日期：2026-12-21）

| Action | 使用版本 | 来源 |
|---|---|---|
| `actions/checkout` | `@v7` | https://github.com/actions/checkout/releases/tag/v7.0.1 |
| `actions/setup-python` | `@v7` | https://github.com/actions/setup-python/releases/tag/v7.1.0 |
| `actions/setup-java` | `@v6` | https://github.com/actions/setup-java/releases/tag/v6.3.0 |
| `actions/cache` | `@v6` | https://github.com/actions/cache/releases/tag/v6.0.0 |
| `android-actions/setup-android` | `@v4` | https://github.com/android-actions/setup-android/releases/tag/v4.0.4 |
| `dtolnay/rust-toolchain` | `@stable` | https://github.com/dtolnay/rust-toolchain （分支 `stable`） |

> 按制度总账 T-10：外部 Action 版本是易变层，复核周期 90 天；到期未复核标「待复核」并升级。
> Dependabot 配置：[`.github/dependabot.yml`](../.github/dependabot.yml)（`github-actions` 每周检查）。

## 门禁口径

- **CI 红就是红**：不用「让 CI 变绿」当需求去改业务规则；禁止复活设计稿 §11.63.9 明确不做的项。
- 本地交付前：`python tools\preflight.py doctor` + `python tools\ci_checks.py` + `python tools\check_license_registry.py --selftest` + `python tools\check_license_registry.py` + `python tools\check_release.py --selftest` + `python tools\check_release.py --check-version` + `python tools\check_first_party_headers.py --selftest` + `python tools\check_first_party_headers.py` + `python tools\check_unsafe_boundary.py --selftest` + `python tools\check_unsafe_boundary.py` + `python tools\check_ledger.py --selftest` + `python tools\check_ledger.py`；Rust 工程已在 M0 建立，再加 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --all-features -- -D warnings`、`cargo test --workspace --all-features`、`cargo run -p weilan-cli -- validate-fixtures --report spec/reports/m0-import-report.md`（均在 `rust/` 下执行）；Android 工程构建后加 `python tools\check_16k_alignment.py --selftest` 与 `python tools\check_16k_alignment.py --artifact 'app\build\outputs\apk\debug\*.apk'`、`python tools\check_license_assets.py --selftest` 与 `python tools\check_license_assets.py --artifact 'app\build\outputs\apk\debug\*.apk'`。
- CI 读数报告：带 commit 短号 + run 编号/时间 + 失败步骤；缺任一项按传闻处理。
- CI 通过不等于验收通过：功能判据仍按 `docs/开工纪律.md` 的 `DONE(证据)` 对照。

## 2026-12-22 门禁补充（`feat/todo-sweep` 未提交工作树）

- 新增导入兼容夹具（`spec/fixtures/import/world-book-mcp-card-v2.json`、`world-book-mcp-card-v3.json`、`world-book-mcp-lorebook.json`、`yongsheng-compat-card.json`）由 `cargo test -p world-card` 与 `cargo test -p weilan-mcp` 覆盖，不改变 `validate-fixtures` 既有计数（仍为 18 Schema 夹具 + 3 导入夹具，M0 报告无 diff）。
- 新增性能/运维工具手动验收：`pwsh tools\mcp_https_proxy_check.ps1`（TLS 代理本机自签检查，输出 `TLS_PROXY_CHECK_OK`）、`python tools\mcp_scale_bench.py`（1200 条世界书与 8 线程 80 请求，输出 `SCALE_BENCH_OK`）、`rust\target\release\weilan-cli.exe bench-neuron --n 1000 --rounds 50`、`headless-century --seed s1 --years 100`。这些验收不联网、不调 LLM、不写玩家存档。
- Android 端 UI 改动后除 `:app:compileDebugKotlin` 外需重跑 `:app:testDebugUnitTest --offline`（含新增 `VariantLimitTest`），并以 `--rerun-tasks` 排除旧缓存。
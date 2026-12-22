# 第三方组件清单（THIRD-PARTY-LICENSES）

本仓的第三方组件、它们的许可证、以及我们**怎么用**它们（链接方式决定义务范围）。
第一方许可见 [`LICENSE`](LICENSE)；外部贡献规则见 [`CLA.md`](CLA.md)；
许可证正文与来源记录见 [`licenses/`](licenses/)；机器可核对登记表见 [`licenses/dependencies.json`](licenses/dependencies.json)。
核对日期：2026-12-22（依赖版本来自 `app/build.gradle.kts`、`build.gradle.kts` 与 `rust/Cargo.lock`）。

## 1. 一句话结论

- **第一方代码**（`app/**`、`rust/**`、`spec/**`、`tools/**`、`.github/**`、`docs/**` 与仓内配置、第一方图标/文案）
  采用「保留所有权利」，**不是开源**；未经书面许可不得复制、修改、再分发或商用。
- **Apache-2.0**（AndroidX / Jetpack Compose / Kotlin / Gradle Wrapper 等）：义务是保留版权与许可声明、
  附带许可证正文（若有 NOTICE 则一并保留）⇒ 由 [`licenses/Apache-2.0.txt`](licenses/Apache-2.0.txt) 覆盖。
- **MIT OR Apache-2.0**（Rust 工具链与标准库经 `libworld_ffi.so` 静态编入的部分）：按 Apache-2.0 正文与
  声明保留；仓内无第三方 Rust crate（`rust/Cargo.lock` 仅 14 个本地 workspace 包）。
- **EPL-1.0**（JUnit 4.13.2）：仅测试期依赖，不随 APK 分发，仓库不随附其 jar。
- **Public Domain**（系统 SQLite）：平台库，不经 Cargo/Maven 打包；Android 经系统 `SQLiteDatabase` 薄桥使用。

## 2. 随包与运行时组件

| 组件 | 版本 / 来源 | 许可证 | 用法 | 义务 | 正文 |
|---|---|---|---|---|---|
| `androidx.core:core-ktx`（AndroidX core-ktx） | 1.19.1 / Google Maven | Apache-2.0 | 编译进 APK | 保留声明 | `licenses/Apache-2.0.txt` |
| `androidx.activity:activity-compose`（AndroidX activity-compose） | 1.13.0 / Google Maven | Apache-2.0 | 编译进 APK | 保留声明 | 同上 |
| `androidx.lifecycle:lifecycle-runtime-ktx`（AndroidX lifecycle-runtime-ktx） | 2.11.0 / Google Maven | Apache-2.0 | 编译进 APK | 保留声明 | 同上 |
| `androidx.compose:compose-bom`（Jetpack Compose BOM） | 2026.09.00 / Google Maven | Apache-2.0 | 管理 Compose 组件版本 | 保留声明 | 同上 |
| `androidx.compose.ui:ui` / `androidx.compose.ui:ui-graphics` / `androidx.compose.ui:ui-tooling-preview` / `androidx.compose.material3:material3` | 由 Compose BOM 管理 / Google Maven | Apache-2.0 | 编译进 APK | 保留声明 | 同上 |
| `androidx.compose.ui:ui-tooling`（Compose ui-tooling） | 由 Compose BOM 管理 / Google Maven | Apache-2.0 | 仅 debug 构建 | 保留声明 | 同上 |
| Kotlin 标准库（`org.jetbrains.kotlin`） | 2.2.10 / JetBrains | Apache-2.0 | 编译进 APK | 保留声明 | 同上 |
| Gradle Wrapper（`gradle-wrapper.jar`） | 9.6.0 / Gradle | Apache-2.0 | 仓库内构建引导工具，不进入 APK | 保留声明 | 同上 |
| Rust 工具链与标准库 | stable / Rust Project（本机工具链，随 `libworld_ffi.so` 静态编入） | MIT OR Apache-2.0 | 编译进 `libworld_ffi.so`（arm64-v8a） | 保留版权与许可声明 | `licenses/Apache-2.0.txt` 覆盖 Apache-2.0 分支；仓内无第三方 crate |
| 系统 SQLite | OS / Android 平台库 | Public Domain | 桌面/Linux 运行时动态加载；Android 经 `SQLiteDatabase` 转发 | 无随附正文义务；不随仓分发 | — |

> 说明：`rust/Cargo.lock` 仅包含 14 个本地 workspace 包（`world-*`、`weilan-*`），没有 `registry+` / `git+` 第三方 crate；
> 因此 Rust 侧不需要逐 crate 的 MIT/BSD 清单。Rust 标准库按 MIT OR Apache-2.0 双许可使用，这里选用 Apache-2.0 正文。

## 3. 仅构建 / 测试 / CI 使用（不随 APK 分发）

| 组件 | 版本 / 来源 | 许可证 | 用法 | 说明 |
|---|---|---|---|---|
| Android Gradle Plugin（`com.android.application`） | 9.4.0 / Google Maven | Apache-2.0 | 构建期插件 | 不进入 APK |
| Kotlin Compose 编译器插件（`org.jetbrains.kotlin.plugin.compose`） | 2.2.10 / JetBrains | Apache-2.0 | 构建期插件 | 不进入 APK |
| Android SDK / NDK | 27.2.12479018（NDK） / Android SDK | Android SDK License / 各组件原许可 | 构建期工具链 | 不随仓分发 |
| JUnit（`junit:junit`） | 4.13.2 / Maven Central | EPL-1.0 | 仅 `testImplementation` | 不随 APK 分发 |
| GitHub Actions（checkout / setup-python / setup-java / cache / setup-android / rust-toolchain） | 见 `.github/workflows/ci.yml` | 各自许可证（不随应用分发） | CI 构建与检查 | 版本与来源记录见 `docs/CI.md` |

## 4. 随 APK 提供的许可文本

Android 打包默认会剥掉依赖构件顶层 `META-INF/LICENSE*` / `NOTICE*`，因此本项目自己随包提供：

- `assets/licenses/LICENSE-weilan.txt` —— 第一方 `LICENSE`
- `assets/licenses/THIRD-PARTY-LICENSES.md` —— 本文件
- `assets/licenses/Apache-2.0.txt` —— Apache License 2.0 全文（覆盖 AndroidX / Compose / Kotlin / Gradle Wrapper / Rust std 的 Apache-2.0 分支）

上述文件由 `app/build.gradle.kts` 的 `syncLicenseAssets` 任务在 `preBuild` 前同步到
`app/build/generated/licenseAssets/licenses/` 并打入 APK。M5 暂未加应用内阅读页入口，
许可文本已随 APK 打包；UI/UX v2 定稿后在「设置 → 关于 → 开源许可」补上离线阅读入口
（未接入前不声称已有该界面）。

## 5. 变更规则（T-38 / T-40）

- **尽量不用第三方**：官方框架（AndroidX / Compose / Kotlin / 测试框架）之外默认不新增任何依赖；
  确需引入第三方，先停下向用户申请，说明必要性、许可证、替代方案与体积/维护成本，批准后才可动手。
- **新增依赖必须登记**：任何新增/替换/升级 Gradle 依赖或构建插件，先登记到
  [`licenses/dependencies.json`](licenses/dependencies.json)，并在本文件写清坐标、版本、许可证与用途；
  否则 `tools/check_license_registry.py` 在 CI 直接判红。
- **新增许可证必须登记**：任何新增 `licenses/*.txt` 正文，必须先登记到 `dependencies.json` 的 `licenseFiles`
  （含 SHA256）、本文件与 `licenses/README.md`；未登记或摘要不符直接判红。
- **Rust 侧零第三方 crate**：`rust/Cargo.lock` 只允许本地 workspace 包；出现 `registry+` / `git+` 来源即判红。
- 若未来引入带 NOTICE 的 Apache-2.0 组件，必须把 NOTICE 原文登记到 `licenses/NOTICES.txt` 并随包。
- 本文件、`licenses/README.md` 与 `licenses/dependencies.json` 记录核对日期；依赖版本是易变层，按 90 天周期复核。
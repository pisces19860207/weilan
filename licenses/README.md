# 许可证正文（licenses/）

> 本目录存放随仓库与 APK 分发的第三方许可证正文，以及机器可核对的依赖登记表 [`dependencies.json`](dependencies.json)；
> 第一方许可见仓库根 [`LICENSE`](../LICENSE)，对外贡献规则见 [`CLA.md`](../CLA.md)，
> 组件清单与义务说明见 [`THIRD-PARTY-LICENSES.md`](../THIRD-PARTY-LICENSES.md)。
> **新增依赖或许可证正文前必须先登记**：`tools/check_license_registry.py` 会在 CI 对未登记项、摘要漂移、第三方 Rust crate 直接判红（T-40）。
>
> **判据**：当前 APK 或仓库确实带有该组件吗？有 ⇒ 随附正文；没有 ⇒ 不放进本目录（避免误导成已随包）。
> 版本与依赖来源记录在 `THIRD-PARTY-LICENSES.md`，核对日期 2026-12-22。

## 当前随附正文

| 文件 | 许可证 | 覆盖的组件 | 来源 | 取回日期 | 字节数 | 行数 | SHA256（小写） |
|---|---|---|---|---|---|---|---|
| [`Apache-2.0.txt`](Apache-2.0.txt) | Apache License 2.0 | 随包 AndroidX / Jetpack Compose / Kotlin 标准库；仓库内 Gradle Wrapper；随 `libworld_ffi.so` 编入的 Rust 标准库（选用 Apache-2.0 分支） | <https://www.apache.org/licenses/LICENSE-2.0.txt>（本地从证道仓同一份正文复制，逐字节一致） | 2026-12-22 | 11,358 | 202 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |

## 说明

- **没有第三方 Rust crate**：`rust/Cargo.lock` 只有 14 个本地 workspace 包，所以不需要 MIT / BSD 的逐 crate 清单。
- **没有 GPL / LGPL 组件**：本仓未引入 GPL/LGPL 代码或二进制；第一方代码采用 `LICENSE` 的「保留所有权利」条款。
- **系统 SQLite 属 Public Domain 平台库**：不随仓分发，不走本目录。
- **JUnit 4.13.2 是 EPL-1.0 测试期依赖**：不随 APK 分发，仓内不保存其 jar，故本目录不放 EPL 正文。
- **NOTICE**：当前仓库内没有登记需要随附的第三方 NOTICE 文件；若后续依赖升级带来 NOTICE，原文必须登记为
  `licenses/NOTICES.txt` 并随包，不能只在 `THIRD-PARTY-LICENSES.md` 里口头说明。
- 本目录的 `*.txt` 与根 `LICENSE`、`CLA.md`、`THIRD-PARTY-LICENSES.md` 在 `.gitattributes` 固定为 LF 换行，
  Windows 工作区检出后字节数与上表一致；校验不匹配时先看 `git ls-files --eol`，不要改表里的摘要迁就工作区。
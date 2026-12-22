#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜发布版本与 CHANGELOG 门禁（纯 Python 标准库）。

用法：
  python tools/check_release.py --selftest
  python tools/check_release.py --check-version
  python tools/check_release.py --tag v0.1.0

检查 app/build.gradle.kts 的 versionName / versionCode、CHANGELOG.md 的
`## vX.Y.Z` 段落，以及（传入 --tag 时）Git tag 是否与 versionName 一致。
退出码：0 通过；1 失败；2 参数/运行异常。
"""
from __future__ import annotations

import argparse
import re
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEMVER_RE = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
VERSION_NAME_RE = re.compile(r'(?m)^\s*versionName\s*=\s*"([^"]+)"')
VERSION_CODE_RE = re.compile(r"(?m)^\s*versionCode\s*=\s*(\d+)")


def read_version(root: Path) -> tuple[str, int, list[str]]:
    errs: list[str] = []
    gradle = root / "app" / "build.gradle.kts"
    if not gradle.is_file():
        return "", 0, ["缺少 app/build.gradle.kts"]
    text = gradle.read_text(encoding="utf-8", errors="replace")
    m_name = VERSION_NAME_RE.search(text)
    m_code = VERSION_CODE_RE.search(text)
    if not m_name:
        errs.append("app/build.gradle.kts 缺少 versionName")
        name = ""
    else:
        name = m_name.group(1).strip()
        if not SEMVER_RE.match(name):
            errs.append(f"versionName 不是 x.y.z 语义化版本：{name!r}")
    if not m_code:
        errs.append("app/build.gradle.kts 缺少 versionCode")
        code = 0
    else:
        code = int(m_code.group(1))
        if code <= 0:
            errs.append(f"versionCode 必须为正整数：{code}")
    return name, code, errs


def changelog_has_version(root: Path, version: str) -> bool:
    changelog = root / "CHANGELOG.md"
    if not changelog.is_file():
        return False
    text = changelog.read_text(encoding="utf-8", errors="replace")
    pattern = re.compile(
        r"(?m)^##\s+\[?v?" + re.escape(version) + r"\]?(?:\s|（|\(|$)"
    )
    return pattern.search(text) is not None


def check_release(root: Path, tag: str | None = None) -> list[str]:
    errs: list[str] = []
    name, code, version_errs = read_version(root)
    errs.extend(version_errs)
    if not (root / "CHANGELOG.md").is_file():
        errs.append("缺少 CHANGELOG.md")
    elif name and not changelog_has_version(root, name):
        errs.append(
            f"CHANGELOG.md 缺少 `## v{name}` 段落（发布前必须先定稿该版本段落）"
        )
    if tag is not None:
        if not re.match(r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$", tag):
            errs.append(f"tag 格式必须为 vX.Y.Z：{tag!r}")
        if name and tag != f"v{name}":
            errs.append(f"tag {tag!r} 与 versionName {name!r} 不一致（应为 v{name}）")
    if not errs:
        suffix = f"，tag={tag}" if tag else ""
        print(f"[ OK ] 发布版本门禁：versionName={name} versionCode={code}{suffix}")
    else:
        print(f"[FAIL] 发布版本门禁：{len(errs)} 项")
        for e in errs:
            print("  - " + e)
    return errs


def write_fixture(root: Path, name: str, code: str, changelog: str) -> None:
    (root / "app").mkdir(parents=True, exist_ok=True)
    (root / "app" / "build.gradle.kts").write_text(
        f'android {{\n    defaultConfig {{\n        versionCode = {code}\n        versionName = "{name}"\n    }}\n}}\n',
        encoding="utf-8",
    )
    (root / "CHANGELOG.md").write_text(changelog, encoding="utf-8")


def selftest() -> int:
    tmp = Path(tempfile.mkdtemp(prefix="weilan-release-gate-"))
    try:
        good = tmp / "good"
        write_fixture(good, "0.1.0", "1", "## v0.1.0（待发布）\n\n- 初始版本\n")
        cases: list[tuple[str, list[str]]] = []
        cases.append(("正例", check_release(good)))
        cases.append(("正例 tag 匹配", check_release(good, "v0.1.0")))
        cases.append(("tag 不匹配应红", check_release(good, "v0.2.0")))
        cases.append(("tag 格式错误应红", check_release(good, "0.1.0")))

        bad_semver = tmp / "bad_semver"
        write_fixture(bad_semver, "0.1", "1", "## v0.1\n")
        cases.append(("非语义化版本应红", check_release(bad_semver)))

        bad_code = tmp / "bad_code"
        write_fixture(bad_code, "0.1.0", "0", "## v0.1.0\n")
        cases.append(("versionCode=0 应红", check_release(bad_code)))

        bad_log = tmp / "bad_log"
        write_fixture(bad_log, "0.1.0", "1", "## 未写版本号\n")
        cases.append(("CHANGELOG 缺版本段应红", check_release(bad_log)))

        expected = [False, False, True, True, True, True, True]
        for (label, errs), should_fail in zip(cases, expected):
            if bool(errs) != should_fail:
                print(f"[FAIL] selftest {label}：期望{'失败' if should_fail else '通过'}，实际 {errs}")
                return 1
        print(f"[ OK ] check_release --selftest：{len(cases)}/{len(cases)} 通过")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜发布版本与 CHANGELOG 门禁")
    parser.add_argument("--selftest", action="store_true", help="运行合成正负例自检")
    parser.add_argument("--check-version", action="store_true", help="只校验版本号与 CHANGELOG")
    parser.add_argument("--tag", help="同时校验 vX.Y.Z tag 与 versionName 一致")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    if not args.check_version and not args.tag:
        parser.error("需要 --selftest、--check-version 或 --tag 之一")
    return 1 if check_release(ROOT, args.tag) else 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except SystemExit:
        raise
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_release 异常：{exc}")
        raise SystemExit(2)
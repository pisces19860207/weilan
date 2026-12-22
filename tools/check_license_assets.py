#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜 APK 许可文本随包门禁（纯 Python 标准库）。

只检查 APK 内 assets/licenses/ 的随包许可文本是否齐全、非空且与仓库真源逐字节一致：
  - assets/licenses/LICENSE-weilan.txt        ← LICENSE
  - assets/licenses/THIRD-PARTY-LICENSES.md   ← THIRD-PARTY-LICENSES.md
  - assets/licenses/Apache-2.0.txt            ← licenses/Apache-2.0.txt（并核对标准 SHA256）

解决「源码里有 LICENSE / licenses，但构建产物漏打包或打包了旧版本」的假绿问题。
退出码：0 通过、1 发现违例、2 输入/环境错误（含空包/无产物）。

用法：
  python tools/check_license_assets.py --selftest
  python tools/check_license_assets.py --artifact 'app/build/outputs/apk/debug/*.apk'
  python tools/check_license_assets.py
"""
from __future__ import annotations

import argparse
import glob
import hashlib
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APACHE_2_0_SHA256 = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"

# APK 内路径 → 仓库真源相对路径
EXPECTED: dict[str, str] = {
    "assets/licenses/LICENSE-weilan.txt": "LICENSE",
    "assets/licenses/THIRD-PARTY-LICENSES.md": "THIRD-PARTY-LICENSES.md",
    "assets/licenses/Apache-2.0.txt": "licenses/Apache-2.0.txt",
}


class InputError(Exception):
    """输入文件缺失、不是 APK/ZIP 或真源文件缺失。"""


def check_artifact(path: Path, root: Path = ROOT) -> tuple[int, list[str]]:
    """检查单个 APK 的 assets/licenses/；返回（已检查条目数，错误列表）。"""
    if not path.is_file():
        raise InputError(f"找不到产物：{path}")
    if not zipfile.is_zipfile(path):
        raise InputError(f"不是 APK（ZIP）文件：{path}")
    errors: list[str] = []
    checked = 0
    with zipfile.ZipFile(path) as archive:
        names = set(archive.namelist())
        for apk_name, source_rel in EXPECTED.items():
            source = root / source_rel
            if not source.is_file():
                raise InputError(f"仓库真源缺失：{source_rel}")
            source_bytes = source.read_bytes()
            if not source_bytes:
                raise InputError(f"仓库真源为空：{source_rel}")
            if apk_name not in names:
                errors.append(f"APK 缺少 {apk_name}（真源 {source_rel}）")
                continue
            checked += 1
            packed = archive.read(apk_name)
            if not packed:
                errors.append(f"APK 内 {apk_name} 为空（0 字节）")
                continue
            if packed != source_bytes:
                errors.append(
                    f"APK 内 {apk_name} 与真源 {source_rel} 不一致"
                    f"（包内 {len(packed)} B / 真源 {len(source_bytes)} B）"
                )
            if apk_name.endswith("Apache-2.0.txt"):
                actual = hashlib.sha256(packed).hexdigest()
                if actual != APACHE_2_0_SHA256:
                    errors.append(
                        f"APK 内 {apk_name} 的 SHA256 漂移：{actual}（期望 {APACHE_2_0_SHA256}）"
                    )
    if checked == 0:
        errors.append(f"{path.name} 没有任何许可文本（assets/licenses/ 为空）")
    if not errors:
        print(f"[ OK ] {path.name}: 3 份随包许可文本齐全且与真源逐字节一致")
    return checked, errors


def resolve_artifacts(patterns: list[str]) -> list[Path]:
    paths: list[Path] = []
    for pattern in patterns:
        matched = sorted(Path(p) for p in glob.glob(pattern, recursive=True))
        if not matched:
            raise InputError(f"--artifact 没有匹配到文件：{pattern}")
        for path in matched:
            if path not in paths:
                paths.append(path)
    return paths


def selftest() -> int:
    """先证明缺文件/空文件/旧内容会红，再证明正确 APK 会绿。"""
    missing_root = ROOT
    sources = {apk_name: (missing_root / rel).read_bytes() for apk_name, rel in EXPECTED.items()}
    for rel in EXPECTED.values():
        if not (missing_root / rel).is_file():
            raise InputError(f"自证需要仓库真源存在：{rel}")

    with tempfile.TemporaryDirectory(prefix="weilan-license-selftest-") as tmp:
        tmp_path = Path(tmp)
        good = tmp_path / "good.apk"
        missing = tmp_path / "missing.apk"
        empty = tmp_path / "empty.apk"
        stale = tmp_path / "stale.apk"

        with zipfile.ZipFile(good, "w") as zf:
            for name, data in sources.items():
                zf.writestr(name, data)

        with zipfile.ZipFile(missing, "w") as zf:
            zf.writestr("assets/licenses/LICENSE-weilan.txt", sources["assets/licenses/LICENSE-weilan.txt"])
            zf.writestr("AndroidManifest.xml", b"x")

        with zipfile.ZipFile(empty, "w") as zf:
            for name in EXPECTED:
                zf.writestr(name, b"")
            zf.writestr("AndroidManifest.xml", b"x")

        with zipfile.ZipFile(stale, "w") as zf:
            zf.writestr("assets/licenses/LICENSE-weilan.txt", b"MIT License\n")
            zf.writestr("assets/licenses/THIRD-PARTY-LICENSES.md", sources["assets/licenses/THIRD-PARTY-LICENSES.md"])
            zf.writestr("assets/licenses/Apache-2.0.txt", sources["assets/licenses/Apache-2.0.txt"])

        checked, errs = check_artifact(good)
        assert checked == 3 and errs == [], errs

        _, errs = check_artifact(missing)
        assert any("缺少" in e for e in errs), errs

        _, errs = check_artifact(empty)
        assert any("为空" in e for e in errs), errs

        _, errs = check_artifact(stale)
        assert any("不一致" in e for e in errs), errs

        with zipfile.ZipFile(tmp_path / "no-assets.apk", "w") as zf:
            zf.writestr("AndroidManifest.xml", b"x")
        _, errs = check_artifact(tmp_path / "no-assets.apk")
        assert any("没有任何许可文本" in e for e in errs), errs

    print("[自证通过] 许可文本齐全判绿 / 缺文件判红 / 空文件判红 / 旧内容判红 / 无资产判红")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜 APK 许可文本随包门禁")
    parser.add_argument("--selftest", action="store_true", help="先跑合成正负例自检")
    parser.add_argument(
        "--artifact",
        action="append",
        default=[],
        help="APK 路径或 glob（可多次）；不传时默认查 app/build/outputs/apk/debug/*.apk",
    )
    args = parser.parse_args()

    if args.selftest:
        try:
            selftest()
        except Exception as exc:  # noqa: BLE001
            print(f"[FAIL] 自证失败：{exc}")
            return 1
        if not args.artifact:
            return 0

    patterns = args.artifact or ["app/build/outputs/apk/debug/*.apk"]
    try:
        artifacts = resolve_artifacts(patterns)
    except InputError as exc:
        print(f"[ERROR] {exc}")
        return 2

    errors: list[str] = []
    total = 0
    for path in artifacts:
        try:
            checked, errs = check_artifact(path)
        except InputError as exc:
            print(f"[ERROR] {exc}")
            return 2
        total += checked
        errors.extend(f"{path.name}: {e}" for e in errs)

    if errors:
        print(f"\n[FAIL] APK 许可文本随包门禁发现 {len(errors)} 项违例：")
        for error in errors:
            print("  - " + error)
        return 1
    print(f"\n[通过] {len(artifacts)} 个 APK 的许可文本齐全且与真源一致（共 {total} 项）")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_license_assets 异常：{exc}")
        raise SystemExit(2)

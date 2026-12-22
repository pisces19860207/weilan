#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜许可证与第三方依赖登记门禁（纯 Python 标准库）。

规则（T-40）：
  1. 尽量不用第三方：Rust Cargo.lock 出现 registry+/git+ 来源直接判红；
  2. 新增依赖必须登记：Gradle 依赖坐标、构建插件必须出现在 licenses/dependencies.json，
     且对应坐标/插件 id 与许可证要写进 THIRD-PARTY-LICENSES.md；
  3. 新增许可证必须登记：licenses/*.txt 与 dependencies.json 的 licenseFiles 双向一致，
     摘要核对，且正文文件名必须在 licenses/README.md 与 THIRD-PARTY-LICENSES.md 中登记；
  4. 无法解析的动态 Gradle 依赖（变量 / libs.versions.toml）直接判红，防绕过登记。

退出码：0 通过、1 发现违例、2 输入/环境错误。

用法：
  python tools/check_license_registry.py --selftest
  python tools/check_license_registry.py
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY_REL = Path("licenses") / "dependencies.json"
GRADLE_CALL_RE = re.compile(
    r"(?m)^\s*(implementation|api|runtimeOnly|compileOnly|testImplementation|testRuntimeOnly|"
    r"debugImplementation|releaseImplementation|androidTestImplementation|annotationProcessor|kapt|ksp)"
    r"\s*\(\s*(?:platform\s*\(\s*)?[\"']([^\"']+)[\"']"
)
GRADLE_BAD_DEP_RE = re.compile(
    r"(?m)^\s*(implementation|api|runtimeOnly|compileOnly|testImplementation|testRuntimeOnly|"
    r"debugImplementation|releaseImplementation|androidTestImplementation|annotationProcessor|kapt|ksp)"
    r"\s*\("
)
PLUGIN_RE = re.compile(r"id\s*\(\s*[\"']([^\"']+)[\"']\s*\)")


class InputError(Exception):
    """登记表/依赖文件缺失或格式错误。"""


def load_registry(root: Path) -> dict:
    path = root / REGISTRY_REL
    if not path.is_file():
        raise InputError(f"缺少依赖登记表：{REGISTRY_REL}")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise InputError(f"{REGISTRY_REL} JSON 解析失败：{exc}") from exc
    for key in ("gradlePlugins", "gradleDependencies", "licenseFiles"):
        if not isinstance(data.get(key), list):
            raise InputError(f"{REGISTRY_REL} 缺少列表字段：{key}")
    return data


def normalize_coordinate(raw: str) -> str:
    parts = raw.split(":")
    if len(parts) < 2 or not parts[0] or not parts[1]:
        raise InputError(f"无法解析依赖坐标：{raw}")
    return f"{parts[0]}:{parts[1]}"


def scan_gradle(root: Path) -> tuple[set[tuple[str, str]], set[str], list[str]]:
    """返回（依赖 (scope, coordinate) 集合，插件 id 集合，解析错误）。"""
    deps: set[tuple[str, str]] = set()
    plugins: set[str] = set()
    errors: list[str] = []
    for path in sorted(root.rglob("*.gradle.kts")):
        rel = path.relative_to(root)
        if any(part in {"build", ".gradle", ".kotlin", ".git"} for part in rel.parts):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for match in GRADLE_CALL_RE.finditer(text):
            scope, raw = match.group(1), match.group(2)
            try:
                deps.add((scope, normalize_coordinate(raw)))
            except InputError as exc:
                errors.append(f"{rel}: {exc}")
        for line in text.splitlines():
            if GRADLE_BAD_DEP_RE.match(line) and not GRADLE_CALL_RE.match(line):
                errors.append(f"{rel}: 动态/非字面量依赖无法核对登记：{line.strip()}")
        for match in PLUGIN_RE.finditer(text):
            plugins.add(match.group(1))
    libs_toml = root / "gradle" / "libs.versions.toml"
    if libs_toml.is_file():
        errors.append("发现 gradle/libs.versions.toml：版本目录依赖无法自动核对，新增前须先扩展登记门禁")
    return deps, plugins, errors


def check_rust_lock(root: Path) -> tuple[int, list[str]]:
    path = root / "rust" / "Cargo.lock"
    if not path.is_file():
        return 0, []
    text = path.read_text(encoding="utf-8", errors="replace")
    sources = [line.strip() for line in text.splitlines() if line.strip().startswith("source =")]
    errors = [f"rust/Cargo.lock 出现第三方来源（T-40 默认禁用）：{s}" for s in sources]
    return len(sources), errors


def check_license_files(root: Path, registry: dict) -> list[str]:
    errors: list[str] = []
    license_dir = root / "licenses"
    actual = sorted(p.name for p in license_dir.glob("*.txt")) if license_dir.is_dir() else []
    registered = {}
    for entry in registry["licenseFiles"]:
        if not isinstance(entry, dict) or not entry.get("file"):
            raise InputError("licenseFiles 条目缺少 file")
        registered[entry["file"]] = entry
    for name in actual:
        if name not in registered:
            errors.append(f"未登记许可证正文：licenses/{name}（必须登记到 licenses/dependencies.json 与 licenses/README.md）")
    for name, entry in registered.items():
        path = license_dir / name
        if not path.is_file():
            errors.append(f"登记表有但文件不存在：licenses/{name}")
            continue
        actual_hash = hashlib.sha256(path.read_bytes()).hexdigest()
        expected_hash = str(entry.get("sha256", "")).lower()
        if actual_hash != expected_hash:
            errors.append(f"许可证正文摘要漂移：licenses/{name} 实际 {actual_hash} 期望 {expected_hash}")
        for doc_rel in ("licenses/README.md", "THIRD-PARTY-LICENSES.md"):
            doc_path = root / doc_rel
            if not doc_path.is_file():
                errors.append(f"缺少登记文档：{doc_rel}")
                continue
            doc_text = doc_path.read_text(encoding="utf-8", errors="replace")
            needle = name if doc_rel == "licenses/README.md" else f"licenses/{name}"
            if needle not in doc_text:
                errors.append(f"{doc_rel} 未登记许可证正文：{needle}")
    return errors


def check_registry(root: Path = ROOT) -> tuple[dict[str, int], list[str]]:
    """执行全部登记检查；返回计数与错误列表。"""
    registry = load_registry(root)
    deps, plugins, errors = scan_gradle(root)
    registered_deps = {
        (str(e.get("scope", "")), str(e.get("coordinate", "")))
        for e in registry["gradleDependencies"]
    }
    registered_plugins = {str(e.get("id", "")) for e in registry["gradlePlugins"]}
    for scope, coord in sorted(deps):
        if (scope, coord) not in registered_deps:
            errors.append(f"未登记 Gradle 依赖：{scope} {coord}（新增前先登记到 licenses/dependencies.json 与 THIRD-PARTY-LICENSES.md）")
    for scope, coord in sorted(registered_deps):
        if (scope, coord) not in deps:
            errors.append(f"登记表有过期 Gradle 依赖：{scope} {coord}")
    for plugin in sorted(plugins):
        if plugin not in registered_plugins:
            errors.append(f"未登记 Gradle 插件：{plugin}（需登记到 licenses/dependencies.json 与 THIRD-PARTY-LICENSES.md）")
    for plugin in sorted(registered_plugins):
        if plugin not in plugins:
            errors.append(f"登记表有过期 Gradle 插件：{plugin}")

    doc_path = root / "THIRD-PARTY-LICENSES.md"
    doc_text = doc_path.read_text(encoding="utf-8", errors="replace") if doc_path.is_file() else ""
    if not doc_text:
        errors.append("缺少 THIRD-PARTY-LICENSES.md")
    for entry in registry["gradleDependencies"]:
        coord = str(entry.get("coordinate", ""))
        lic = str(entry.get("license", ""))
        if coord and coord not in doc_text:
            errors.append(f"THIRD-PARTY-LICENSES.md 未登记依赖坐标：{coord}")
        if lic and lic not in doc_text:
            errors.append(f"THIRD-PARTY-LICENSES.md 未登记许可证：{lic}（{coord}）")
    for entry in registry["gradlePlugins"]:
        pid = str(entry.get("id", ""))
        if pid and pid not in doc_text:
            errors.append(f"THIRD-PARTY-LICENSES.md 未登记构建插件：{pid}")

    rust_sources, rust_errors = check_rust_lock(root)
    errors.extend(rust_errors)
    errors.extend(check_license_files(root, registry))

    counts = {
        "gradle_deps": len(deps),
        "gradle_plugins": len(plugins),
        "license_files": len(registry["licenseFiles"]),
        "rust_third_party_sources": rust_sources,
    }
    return counts, errors


def selftest() -> int:
    """用合成仓库证明：未登记依赖/插件/许可证与第三方 Rust crate 都会红。"""
    with tempfile.TemporaryDirectory(prefix="weilan-license-registry-selftest-") as tmp:
        root = Path(tmp)
        (root / "licenses").mkdir()
        (root / "app").mkdir()
        (root / "rust").mkdir()
        license_text = b"Apache License 2.0\n"
        hash_hex = hashlib.sha256(license_text).hexdigest()
        (root / "licenses" / "Apache-2.0.txt").write_bytes(license_text)
        registry = {
            "schema": 1,
            "asOf": "2026-12-22",
            "policy": "selftest",
            "rust": {"thirdPartySourcesAllowed": False},
            "gradlePlugins": [{"id": "com.android.application", "version": "9.4.0", "license": "Apache-2.0"}],
            "gradleDependencies": [{"coordinate": "junit:junit", "scope": "testImplementation", "license": "EPL-1.0"}],
            "licenseFiles": [{"file": "Apache-2.0.txt", "spdx": "Apache-2.0", "sha256": hash_hex}],
        }
        registry_path = root / REGISTRY_REL
        (root / "build.gradle.kts").write_text('plugins { id("com.android.application") version "9.4.0" apply false }\n', encoding="utf-8")
        (root / "app" / "build.gradle.kts").write_text('dependencies {\n  testImplementation("junit:junit:4.13.2")\n}\n', encoding="utf-8")
        (root / "rust" / "Cargo.lock").write_text('[[package]]\nname = "world-core"\nversion = "0.1.0"\n', encoding="utf-8")
        (root / "licenses" / "README.md").write_text("| Apache-2.0.txt |\n", encoding="utf-8")
        (root / "THIRD-PARTY-LICENSES.md").write_text(
            "androidx? no; junit:junit EPL-1.0; com.android.application Apache-2.0; licenses/Apache-2.0.txt\n",
            encoding="utf-8",
        )
        registry_path.write_text(json.dumps(registry, ensure_ascii=False, indent=2), encoding="utf-8")
        _, errs = check_registry(root)
        assert errs == [], errs

        # 1) 未登记的新依赖 → 红
        (root / "app" / "build.gradle.kts").write_text(
            'dependencies {\n  testImplementation("junit:junit:4.13.2")\n  implementation("com.example:evil:1.0")\n}\n',
            encoding="utf-8",
        )
        _, errs = check_registry(root)
        assert any("未登记 Gradle 依赖" in e and "com.example:evil" in e for e in errs), errs
        (root / "app" / "build.gradle.kts").write_text('dependencies {\n  testImplementation("junit:junit:4.13.2")\n}\n', encoding="utf-8")

        # 2) 未登记许可证正文 → 红
        (root / "licenses" / "MIT.txt").write_text("MIT\n", encoding="utf-8")
        _, errs = check_registry(root)
        assert any("未登记许可证正文" in e and "MIT.txt" in e for e in errs), errs
        (root / "licenses" / "MIT.txt").unlink()

        # 3) Cargo.lock 出现第三方来源 → 红
        (root / "rust" / "Cargo.lock").write_text(
            '[[package]]\nname = "serde"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n',
            encoding="utf-8",
        )
        _, errs = check_registry(root)
        assert any("第三方来源" in e for e in errs), errs
        (root / "rust" / "Cargo.lock").write_text('[[package]]\nname = "world-core"\n', encoding="utf-8")

        # 4) 未登记插件 → 红
        (root / "build.gradle.kts").write_text(
            'plugins {\n  id("com.android.application") version "9.4.0"\n  id("com.example.evil") version "1.0"\n}\n',
            encoding="utf-8",
        )
        _, errs = check_registry(root)
        assert any("未登记 Gradle 插件" in e and "com.example.evil" in e for e in errs), errs

    print("[自证通过] 已登记判绿 / 新依赖判红 / 新许可证判红 / 第三方 Rust crate 判红 / 新插件判红")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜许可证与第三方依赖登记门禁")
    parser.add_argument("--selftest", action="store_true", help="先跑合成正负例自检")
    args = parser.parse_args()

    if args.selftest:
        try:
            selftest()
        except Exception as exc:  # noqa: BLE001
            print(f"[FAIL] 自证失败：{exc}")
            return 1
        return 0

    try:
        counts, errors = check_registry()
    except InputError as exc:
        print(f"[ERROR] {exc}")
        return 2

    if errors:
        print(f"[FAIL] 许可证/依赖登记门禁发现 {len(errors)} 项违例：")
        for error in errors:
            print("  - " + error)
        return 1
    print(
        "[通过] 许可证与依赖登记门禁通过："
        f"{counts['gradle_deps']} 个 Gradle 依赖、{counts['gradle_plugins']} 个构建插件、"
        f"{counts['license_files']} 份许可证正文已登记；Rust 第三方来源 {counts['rust_third_party_sources']} 个"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_license_registry 异常：{exc}")
        raise SystemExit(2)

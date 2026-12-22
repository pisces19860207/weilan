#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜代码语言边界门禁（纯 Python 标准库）。

第一方产品代码只允许：
  - Rust：世界模型 / 内核（`rust/**`，只允许 `.rs` 与构建/资源元数据）
  - Kotlin：Android 外壳（`app/src/**`，只允许 `.kt` 与 Android 资源）
  - Jetpack Compose：UI（禁止 XML 布局与 Android View / AppCompat / Fragment 体系）

第三方代码与许可证仍走既有门禁：
  check_first_party_headers.py / check_license_registry.py / check_license_assets.py。

用法：
  python tools/check_language_boundary.py --selftest
  python tools/check_language_boundary.py
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

ALLOWED_RUST_EXTS = {".rs", ".toml", ".lock", ".md", ".json", ".dot", ".txt"}
ALLOWED_APP_MAIN_EXTS = {
    ".kt", ".xml", ".png", ".webp", ".jpg", ".jpeg", ".gif", ".ttf", ".otf",
}
ALLOWED_APP_TEST_EXTS = {".kt", ".xml"}

FORBIDDEN_VIEW_PATTERNS = [
    ("android.widget.", "Android View 控件"),
    ("android.view.", "Android View 体系"),
    ("androidx.appcompat", "AppCompat"),
    ("androidx.constraintlayout", "ConstraintLayout"),
    ("androidx.recyclerview", "RecyclerView"),
    ("androidx.fragment", "Fragment"),
    ("com.google.android.material", "Material Views"),
    ("findViewById(", "findViewById"),
    ("setContentView(", "setContentView"),
    ("R.layout.", "XML 布局"),
]

FORBIDDEN_GRADLE_DEPS = [
    "androidx.appcompat",
    "com.google.android.material",
    "androidx.constraintlayout",
    "androidx.recyclerview",
    "androidx.fragment",
    "androidx.viewpager",
    "androidx.drawerlayout",
]


def tracked_files(root: Path) -> list[str]:
    proc = subprocess.run(
        ["git", "-C", str(root), "ls-files", "-z"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if proc.returncode != 0:
        raise RuntimeError("git ls-files 失败：不在 git 仓库？")
    raw = proc.stdout.decode("utf-8", errors="replace")
    return [p for p in raw.split("\0") if p]


def check_files(root: Path, files: list[str]) -> list[str]:
    errs: list[str] = []
    norm_files = [f.replace("\\", "/") for f in files]

    for rel in norm_files:
        if rel.endswith(".gradle"):
            errs.append(f"构建脚本必须用 Kotlin DSL (.gradle.kts)，禁止 Groovy：{rel}")

        if rel.startswith("rust/"):
            ext = Path(rel).suffix.lower()
            if ext not in ALLOWED_RUST_EXTS:
                errs.append(f"rust/ 只允许 Rust 代码与构建/资源元数据：{rel}")
        elif rel.startswith("app/src/main/"):
            if "/res/layout/" in rel or "/res/layout-" in rel:
                errs.append(f"UI 必须 Jetpack Compose，禁止 XML 布局：{rel}")
            ext = Path(rel).suffix.lower()
            if ext not in ALLOWED_APP_MAIN_EXTS:
                errs.append(f"app/src/main 只允许 Kotlin (.kt) 与 Android 资源：{rel}")
        elif rel.startswith(("app/src/test/", "app/src/androidTest/")):
            ext = Path(rel).suffix.lower()
            if ext not in ALLOWED_APP_TEST_EXTS:
                errs.append(f"app 测试源码只允许 Kotlin (.kt)/XML：{rel}")
        elif rel.startswith("app/src/"):
            errs.append(f"未定义的 Android sourceSet，只允许 main/test/androidTest：{rel}")
        elif rel.endswith(".java") and rel.startswith("app/"):
            errs.append(f"Android 层禁止 Java，只允许 Kotlin：{rel}")
        elif rel.endswith(".rs") and not rel.startswith("rust/"):
            errs.append(f"Rust 内核代码只能落在 rust/：{rel}")
        elif rel.startswith("app/") and Path(rel).suffix.lower() in {
            ".c", ".cc", ".cpp", ".cxx", ".h", ".hpp", ".js", ".jsx", ".ts", ".tsx",
            ".py", ".go", ".swift", ".rb", ".php", ".dart", ".lua", ".scala", ".cs",
        }:
            errs.append(f"Android 层只允许 Kotlin + Compose，禁止其他语言：{rel}")

    # Compose 是唯一 UI 技术栈：检查构建配置与源码导入。
    gradle = root / "app" / "build.gradle.kts"
    if not gradle.is_file():
        errs.append("缺少 app/build.gradle.kts，无法核对 Compose 构建配置")
    else:
        gtext = gradle.read_text(encoding="utf-8", errors="replace")
        for needle, label in (
            ("org.jetbrains.kotlin.plugin.compose", "Kotlin Compose 插件"),
            ("compose = true", "buildFeatures.compose = true"),
            ("androidx.compose", "Compose 依赖"),
        ):
            if needle not in gtext:
                errs.append(f"app/build.gradle.kts 缺少{label}：{needle}")
        for dep in FORBIDDEN_GRADLE_DEPS:
            if dep in gtext:
                errs.append(f"app/build.gradle.kts 禁止传统 View UI 依赖：{dep}")

    has_set_content = False
    for rel in norm_files:
        if not (rel.startswith("app/src/main/") and rel.endswith(".kt")):
            continue
        p = root / rel
        if not p.is_file():
            continue
        text = p.read_text(encoding="utf-8", errors="replace")
        if "import androidx.activity.compose.setContent" in text and (
            "setContent {" in text or "setContent(" in text
        ):
            has_set_content = True
        for lineno, line in enumerate(text.splitlines(), 1):
            for pattern, label in FORBIDDEN_VIEW_PATTERNS:
                if pattern in line:
                    errs.append(f"仅允许 Compose UI，发现{label}（{pattern}）：{rel}:{lineno}")
    if not has_set_content:
        errs.append("app/src/main 未找到 Compose setContent 入口")

    return errs


def write_fixture(root: Path, extra_files: dict[str, str] | None = None,
                  compose_flag: bool = True) -> None:
    files = {
        "rust/Cargo.toml": "[workspace]\n",
        "rust/crates/world-core/src/lib.rs": "pub fn ok() {}\n",
        "app/build.gradle.kts": (
            'plugins {\n    id("com.android.application")\n'
            '    id("org.jetbrains.kotlin.plugin.compose")\n}\n'
            'android { buildFeatures { ' + ("compose = true" if compose_flag else "compose = false") + ' } }\n'
            'dependencies { implementation("androidx.compose.ui:ui") }\n'
        ),
        "app/src/main/AndroidManifest.xml": "<manifest />\n",
        "app/src/main/res/values/strings.xml": "<resources />\n",
        "app/src/main/java/com/weilan/app/MainActivity.kt": (
            "import androidx.activity.compose.setContent\n"
            "fun main() { setContent { } }\n"
        ),
        "app/src/test/java/com/weilan/app/ExampleTest.kt": "class ExampleTest\n",
    }
    if extra_files:
        files.update(extra_files)
    for rel, content in files.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")


def selftest() -> int:
    tmp = Path(tempfile.mkdtemp(prefix="weilan-lang-gate-"))
    try:
        cases: list[tuple[str, bool, dict[str, str] | None, bool]] = [
            ("正例", False, None, True),
            ("Android 禁止 Java", True, {"app/src/main/java/X.java": "class X {}\n"}, True),
            ("禁止 XML 布局", True, {"app/src/main/res/layout/a.xml": "<layout />\n"}, True),
            ("禁止 Android View", True, {"app/src/main/java/X.kt": "import android.widget.TextView\n"}, True),
            ("rust 禁止 Python", True, {"rust/x.py": "print(1)\n"}, True),
            ("app 禁止 Rust 源码", True, {"app/src/main/java/X.rs": "fn main() {}\n"}, True),
            ("app 禁止 JS", True, {"app/src/main/java/X.js": "console.log(1)\n"}, True),
            ("禁止缺少 Compose 开关", True, None, False),
        ]
        failed = 0
        for idx, (label, should_fail, extra, compose_flag) in enumerate(cases):
            case_root = tmp / f"case{idx}"
            write_fixture(case_root, extra, compose_flag)
            files = [
                str(p.relative_to(case_root)).replace(os.sep, "/")
                for p in case_root.rglob("*") if p.is_file()
            ]
            errs = check_files(case_root, files)
            if bool(errs) != should_fail:
                print(f"[FAIL] selftest {label}：期望{'失败' if should_fail else '通过'}，实际 {errs}")
                failed += 1
        if failed:
            return 1
        print(f"[ OK ] check_language_boundary --selftest：{len(cases)}/{len(cases)} 通过")
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜代码语言边界门禁")
    parser.add_argument("--selftest", action="store_true", help="运行合成正负例自检")
    args = parser.parse_args()
    if args.selftest:
        return selftest()
    files = tracked_files(ROOT)
    errs = check_files(ROOT, files)
    if errs:
        print(f"[FAIL] 代码语言边界：{len(errs)} 项")
        for e in errs:
            print("  - " + e)
        return 1
    print(
        "[ OK ] 代码语言边界：Rust 内核（rust/）+ Kotlin 外壳 + Jetpack Compose UI；"
        f"已检查 {len(files)} 个跟踪文件"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except SystemExit:
        raise
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_language_boundary 异常：{exc}")
        raise SystemExit(2)
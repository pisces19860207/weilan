#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜 unsafe 边界门禁（纯 Python 标准库）。

规则：
  1. `rust/` 下允许出现 `unsafe` 的第一方文件仅限显式白名单中的 FFI / 动态加载薄层；
  2. 白名单外的 Rust 文件不得出现可执行代码里的 `unsafe`（注释中的说明文字不算）；
  3. 业务 crate 的 `#![forbid(unsafe_code)]` 仍是第一道编译期防线，本门禁防的是白名单漂移。

退出码：0 通过；1 有违例；2 输入/环境错误。

用法：
  python tools/check_unsafe_boundary.py --selftest
  python tools/check_unsafe_boundary.py
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

ALLOWED_UNSAFE_FILES = {
    "rust/crates/world-ffi/src/jni.rs",
    "rust/crates/world-ffi/src/android_sqlite.rs",
    "rust/crates/world-store/src/sqlite_ffi.rs",
    "rust/crates/world-store/src/sqlite_loader.rs",
}

UNSAFE_RE = re.compile(r"\bunsafe\b")
BLOCK_COMMENT_RE = re.compile(r"/\*.*?\*/", re.DOTALL)


def strip_comments(text: str) -> str:
    """去掉行注释与块注释，保留行号对应的换行。"""
    text = BLOCK_COMMENT_RE.sub(lambda m: "\n" * m.group(0).count("\n"), text)
    out = []
    for line in text.splitlines():
        idx = line.find("//")
        if idx >= 0:
            line = line[:idx]
        out.append(line)
    return "\n".join(out)


def find_unsafe(path: str, text: str) -> list[tuple[int, str]]:
    code = strip_comments(text)
    hits: list[tuple[int, str]] = []
    for lineno, line in enumerate(code.splitlines(), 1):
        if UNSAFE_RE.search(line):
            hits.append((lineno, line.strip()))
    return hits


def check_contents(files: dict[str, str]) -> list[str]:
    errs: list[str] = []
    for rel, text in sorted(files.items()):
        norm = rel.replace("\\", "/")
        if not norm.startswith("rust/") or not norm.endswith(".rs"):
            continue
        hits = find_unsafe(norm, text)
        if not hits:
            continue
        if norm not in ALLOWED_UNSAFE_FILES:
            for lineno, line in hits[:5]:
                errs.append(f"未授权 unsafe：{norm}:{lineno}: {line}")
            if len(hits) > 5:
                errs.append(f"未授权 unsafe：{norm} 另有 {len(hits) - 5} 处")
    return errs


def tracked_rust_files(root: Path) -> dict[str, str]:
    proc = subprocess.run(
        ["git", "-C", str(root), "ls-files", "-z", "--", "rust"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError("git ls-files 失败：不在 git 仓库？")
    files: dict[str, str] = {}
    for rel in proc.stdout.decode("utf-8", errors="replace").split("\0"):
        if not rel.endswith(".rs"):
            continue
        path = root / rel
        if path.is_file():
            files[rel] = path.read_text(encoding="utf-8", errors="replace")
    return files


def selftest() -> int:
    cases: list[tuple[str, dict[str, str], bool]] = [
        (
            "白名单 FFI 文件含 unsafe 应通过",
            {"rust/crates/world-ffi/src/jni.rs": "unsafe { foo(); }"},
            True,
        ),
        (
            "业务文件含 unsafe 应失败",
            {"rust/crates/world-sim/src/lib.rs": "fn f() { unsafe { x(); } }"},
            False,
        ),
        (
            "注释中提 unsafe 不算违例",
            {"rust/crates/world-sim/src/lib.rs": "// 这里禁止 unsafe\n/// 说明 unsafe 边界\nfn f() {}"},
            True,
        ),
        (
            "块注释中提 unsafe 不算违例",
            {"rust/crates/world-sim/src/lib.rs": "/* unsafe 说明 */\nfn f() {}"},
            True,
        ),
    ]
    failed = 0
    for name, files, want_pass in cases:
        errs = check_contents(files)
        passed = not errs
        if passed != want_pass:
            print(f"[FAIL] selftest: {name} -> {'PASS' if passed else 'FAIL'}")
            failed += 1
        else:
            print(f"[ OK ] selftest: {name}")
    with tempfile.TemporaryDirectory(prefix="weilan-unsafe-selftest-") as td:
        root = Path(td)
        (root / "rust" / "crates" / "world-sim" / "src").mkdir(parents=True)
        (root / "rust" / "crates" / "world-sim" / "src" / "lib.rs").write_text(
            "unsafe { bad(); }\n", encoding="utf-8"
        )
        errs = check_contents(
            {str(p.relative_to(root)).replace("\\", "/"): p.read_text(encoding="utf-8") for p in root.rglob("*.rs")}
        )
        if not errs:
            print("[FAIL] selftest: 临时目录发现违例失败")
            failed += 1
        else:
            print("[ OK ] selftest: 临时目录发现违例")
    return 1 if failed else 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="微澜 unsafe 边界门禁")
    parser.add_argument("--selftest", action="store_true", help="运行合成正负例自检")
    parser.add_argument("--root", default=str(ROOT), help="仓库根目录（默认脚本上级）")
    args = parser.parse_args(argv)

    if args.selftest:
        return selftest()

    root = Path(args.root).resolve()
    files = tracked_rust_files(root)
    errs = check_contents(files)
    print(f"扫描 Rust 文件：{len(files)} 个，白名单 unsafe 文件：{len(ALLOWED_UNSAFE_FILES)} 个")
    if errs:
        print(f"[FAIL] unsafe 边界：{len(errs)} 项违例")
        for e in errs:
            print("  - " + e)
        return 1
    print("[ OK ] unsafe 边界：仅白名单 FFI / 动态加载薄层可使用 unsafe")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_unsafe_boundary 异常：{exc}")
        raise SystemExit(2)
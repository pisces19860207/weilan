#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜第一方代码头门禁（纯 Python 标准库）。

规则（T-41）：
  1. 第一方源码、构建脚本、工具脚本与 CI 配置开头必须带版权声明与「第一方代码」声明；
  2. 第三方文件（gradlew / gradlew.bat / gradle/wrapper/* / rust/Cargo.lock）不盖第一方章；
  3. 缺声明、只写了一半、或 shebang / coding / XML 声明被挤到错误位置都判红；
  4. `--fix` 可按文件类型补头，补完会用同一套规则复查。

退出码：0 通过、1 发现违例、2 输入/环境错误。

用法：
  python tools/check_first_party_headers.py --selftest
  python tools/check_first_party_headers.py
  python tools/check_first_party_headers.py --fix
"""
from __future__ import annotations

import argparse
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COPYRIGHT = "Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved."
FIRST_PARTY = (
    "本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，"
    "不得复制、修改、再分发或商用。详见根目录 LICENSE。"
)
HEADER_SCAN_LINES = 12


class InputError(Exception):
    """仓库不是 git 工作树或目标文件不可读。"""


def classify(rel: str) -> str | None:
    """返回注释风格：slash / hash / xml；非第一方目标返回 None。"""
    if rel in {"gradlew", "gradlew.bat", "rust/Cargo.lock"} or rel.startswith("gradle/wrapper/"):
        return None
    if rel == "app/src/main/AndroidManifest.xml":
        return "xml"
    if rel.startswith("app/src/main/res/") and rel.endswith(".xml"):
        return "xml"
    if rel.endswith((".kt", ".kts", ".rs")):
        return "slash"
    if rel.endswith((".py", ".toml", ".properties", ".yml", ".yaml")):
        return "hash"
    if rel.startswith("tools/hooks/") or rel.endswith(".sh"):
        return "hash"
    return None


def header_lines(style: str) -> list[str]:
    if style == "slash":
        return [f"// {COPYRIGHT}", f"// {FIRST_PARTY}"]
    if style == "hash":
        return [f"# {COPYRIGHT}", f"# {FIRST_PARTY}"]
    if style == "xml":
        return [f"<!-- {COPYRIGHT} -->", f"<!-- {FIRST_PARTY} -->"]
    raise ValueError(f"未知注释风格：{style}")


def iter_targets(root: Path) -> list[str]:
    """列出已跟踪与未忽略的新增文件；非 git 目录（自测）退回遍历文件树。"""
    try:
        out = subprocess.run(
            ["git", "-C", str(root), "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
            check=True,
            capture_output=True,
        ).stdout
        rels = [p.decode("utf-8", errors="replace") for p in out.split(b"\0") if p]
    except (OSError, subprocess.CalledProcessError):
        skip = {".git", "build", ".gradle", ".kotlin", "target", "node_modules"}
        rels = []
        for path in root.rglob("*"):
            if not path.is_file():
                continue
            rel_parts = path.relative_to(root).parts
            if any(part in skip for part in rel_parts):
                continue
            rels.append(path.relative_to(root).as_posix())
    return sorted(rel for rel in rels if classify(rel) is not None)


def insertion_index(lines: list[str], rel: str, style: str) -> int:
    """把声明插在 shebang / coding / XML 声明之后，避免破坏文件格式。"""
    idx = 0
    if lines and lines[0].startswith("#!"):
        idx = 1
    if rel.endswith(".py") and idx < len(lines) and lines[idx].startswith("# -*- coding"):
        idx += 1
    if style == "xml" and lines and lines[0].lstrip().startswith("<?xml"):
        idx = 1
    return idx


def check_text(rel: str, style: str, text: str) -> list[str]:
    """检查单个文件的声明与文件头位置，返回中文错误列表。"""
    errors: list[str] = []
    lines = text.splitlines()
    required = header_lines(style)
    head = lines[:HEADER_SCAN_LINES]
    for line in required:
        if line not in head:
            errors.append(f"{rel}: 缺少第一方代码头（应为：{line}）")
    if rel.endswith(".py"):
        for i, line in enumerate(lines[:5]):
            if line.startswith("#!") and i != 0:
                errors.append(f"{rel}: Python shebang 必须在第 1 行")
            if line.startswith("# -*- coding") and i > 1:
                errors.append(f"{rel}: Python coding 声明必须在第 1 或第 2 行")
    if rel.startswith("tools/hooks/") or rel.endswith(".sh"):
        for i, line in enumerate(lines[:5]):
            if line.startswith("#!") and i != 0:
                errors.append(f"{rel}: shell shebang 必须在第 1 行")
    if style == "xml":
        for i, line in enumerate(lines[:3]):
            if line.lstrip().startswith("<?xml") and i != 0:
                errors.append(f"{rel}: XML 声明必须在第 1 行")
    return errors


def fix_file(root: Path, rel: str) -> bool:
    """补上缺失的第一方声明；已完整则返回 False。"""
    style = classify(rel)
    if style is None:
        return False
    path = root / rel
    raw = path.read_bytes()
    newline = "\r\n" if b"\r\n" in raw[:400] else "\n"
    text = raw.decode("utf-8")
    lines = text.splitlines()
    missing = [line for line in header_lines(style) if line not in lines[:HEADER_SCAN_LINES]]
    if not missing:
        return False
    idx = insertion_index(lines, rel, style)
    updated = lines[:idx] + missing + lines[idx:]
    path.write_bytes((newline.join(updated) + newline).encode("utf-8"))
    return True


def check_repo(root: Path) -> tuple[int, list[str]]:
    targets = iter_targets(root)
    errors: list[str] = []
    for rel in targets:
        style = classify(rel)
        assert style is not None
        text = (root / rel).read_text(encoding="utf-8", errors="replace")
        errors.extend(check_text(rel, style, text))
    return len(targets), errors


def selftest() -> int:
    """用合成正负例证明：合规判绿、缺头判红、第三方文件不误伤。"""
    with tempfile.TemporaryDirectory(prefix="weilan-first-party-headers-selftest-") as tmp:
        root = Path(tmp)
        (root / "app/src/main/java/com/weilan").mkdir(parents=True)
        (root / "rust").mkdir()
        (root / "tools/hooks").mkdir(parents=True)
        (root / ".github/workflows").mkdir(parents=True)

        ok_kt = "\n".join(header_lines("slash") + ["// 本文件：自测。", "package demo", ""])
        (root / "app/src/main/java/com/weilan/A.kt").write_text(ok_kt, encoding="utf-8")
        ok_rs = "\n".join(header_lines("slash") + ["//! 自测", "pub fn a() {}", ""])
        (root / "rust/lib.rs").write_text(ok_rs, encoding="utf-8")
        ok_py = "\n".join(["#!/usr/bin/env python3", "# -*- coding: utf-8 -*-"] + header_lines("hash") + ['"""自测。"""', ""])
        (root / "tools/a.py").write_text(ok_py, encoding="utf-8")
        ok_sh = "\n".join(["#!/bin/sh"] + header_lines("hash") + ["exit 0", ""])
        (root / "tools/hooks/pre-commit").write_text(ok_sh, encoding="utf-8")
        ok_yml = "\n".join(header_lines("hash") + ["name: CI", ""])
        (root / ".github/workflows/ci.yml").write_text(ok_yml, encoding="utf-8")
        ok_xml = "\n".join(['<?xml version="1.0" encoding="utf-8"?>'] + header_lines("xml") + ["<resources/>", ""])
        (root / "app/src/main/res/values/strings.xml").parent.mkdir(parents=True, exist_ok=True)
        (root / "app/src/main/res/values/strings.xml").write_text(ok_xml, encoding="utf-8")
        (root / "gradlew").write_text("#!/bin/sh\n", encoding="utf-8")
        (root / "rust/Cargo.lock").write_text('version = 3\n', encoding="utf-8")

        for rel in (
            "app/src/main/java/com/weilan/A.kt",
            "rust/lib.rs",
            "tools/a.py",
            "tools/hooks/pre-commit",
            ".github/workflows/ci.yml",
            "app/src/main/res/values/strings.xml",
        ):
            errs = check_text(rel, classify(rel) or "", (root / rel).read_text(encoding="utf-8"))
            assert errs == [], (rel, errs)
        assert classify("gradlew") is None and classify("rust/Cargo.lock") is None

        # 1) 缺头 → 红
        (root / "rust/bad.rs").write_text("pub fn b() {}\n", encoding="utf-8")
        _, errs = check_repo(root)
        assert any("rust/bad.rs" in e and "缺少第一方代码头" in e for e in errs), errs

        # 2) 只写版权、缺第一方声明 → 红
        (root / "rust/bad.rs").write_text(f"// {COPYRIGHT}\npub fn b() {{}}\n", encoding="utf-8")
        _, errs = check_repo(root)
        assert any("rust/bad.rs" in e and "第一方代码" in e for e in errs), errs

        # 3) --fix 能补齐并转绿，且不把 shebang 挤下去
        (root / "tools/bad.py").write_text("#!/usr/bin/env python3\n# -*- coding: utf-8 -*-\nprint(1)\n", encoding="utf-8")
        assert fix_file(root, "tools/bad.py") is True
        fixed = (root / "tools/bad.py").read_text(encoding="utf-8").splitlines()
        assert fixed[0] == "#!/usr/bin/env python3" and fixed[1] == "# -*- coding: utf-8 -*-", fixed
        assert check_text("tools/bad.py", "hash", "\n".join(fixed)) == []

        # 4) shebang 被挤到第 2 行 → 红
        bad_shebang = "\n".join(header_lines("hash") + ["#!/usr/bin/env python3", "print(1)", ""])
        errs = check_text("tools/bad.py", "hash", bad_shebang)
        assert any("shebang" in e for e in errs), errs

    print("[自证通过] 合规判绿 / 缺头判红 / 只写一半判红 / --fix 补齐且保 shebang / 错位判红")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜第一方代码头门禁")
    parser.add_argument("--selftest", action="store_true", help="先跑合成正负例自检")
    parser.add_argument("--fix", action="store_true", help="为缺失的第一方文件补头")
    args = parser.parse_args()

    if args.selftest:
        try:
            selftest()
        except Exception as exc:  # noqa: BLE001
            print(f"[FAIL] 自证失败：{exc}")
            return 1
        return 0

    try:
        if args.fix:
            fixed = 0
            for rel in iter_targets(ROOT):
                if fix_file(ROOT, rel):
                    fixed += 1
            print(f"[补头] 已为 {fixed} 个第一方文件补齐版权与第一方声明")
        count, errors = check_repo(ROOT)
    except InputError as exc:
        print(f"[ERROR] {exc}")
        return 2

    if errors:
        print(f"[FAIL] 第一方代码头门禁发现 {len(errors)} 项违例：")
        for error in errors:
            print("  - " + error)
        return 1
    print(f"[通过] 第一方代码头门禁通过：{count} 个第一方源码/构建/工具/配置/资源文件均带版权与第一方声明")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_first_party_headers 异常：{exc}")
        raise SystemExit(2)
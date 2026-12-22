#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜 CI 纪律与仓库卫生检查（纯 Python 标准库）。

在 CI 与本地都可直接运行：
  python tools/ci_checks.py

退出码：0 全部通过；1 有失败项。
"""
from __future__ import annotations

import fnmatch
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

REQUIRED = [
    "AGENTS.md",
    "README.md",
    "CHANGELOG.md",
    ".gitignore",
    ".gitattributes",
    "docs/工作纪律.md",
    "docs/开工纪律.md",
    "docs/制度总账.md",
    "docs/在飞.md",
    "docs/设计稿索引.md",
    "docs/CI.md",
    "LICENSE",
    "CLA.md",
    "THIRD-PARTY-LICENSES.md",
    "licenses/Apache-2.0.txt",
    "licenses/README.md",
    "tools/preflight.py",
    "tools/ci_checks.py",
    "tools/check_ledger.py",
    "tools/check_first_party_headers.py",
    "tools/check_language_boundary.py",
    "tools/check_unsafe_boundary.py",
    "tools/check_release.py",
    "docs/发布流程.md",
    "licenses/dependencies.json",
    "tools/hooks/pre-commit",
    "tools/hooks/pre-merge-commit",
    ".github/workflows/ci.yml",
    ".github/workflows/release.yml",
]

FORBIDDEN_GLOBS = [
    ".env",
    ".env.*",
    "local.properties",
    "*.keystore",
    "*.jks",
    "*.p12",
    "*.pem",
    "*.key",
    "id_rsa*",
    "secrets/*",
    "saves/*",
    "*.db",
    "*.sqlite",
    "*.sqlite3",
    "*.apk",
    "*.aab",
]

SECRET_PATTERNS = [
    ("GitHub PAT", re.compile(r"(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}")),
    ("GitHub fine-grained PAT", re.compile(r"github_pat_[A-Za-z0-9_]{20,}")),
    ("AWS Access Key", re.compile(r"AKIA[0-9A-Z]{16}")),
    ("OpenAI-style key", re.compile(r"sk-[A-Za-z0-9]{20,}")),
    ("Slack token", re.compile(r"xox[baprs]-[A-Za-z0-9-]{10,}")),
    ("Private key block", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
]

TEXT_SUFFIXES = {
    ".md", ".txt", ".py", ".rs", ".kt", ".kts", ".json", ".jsonl", ".toml",
    ".yaml", ".yml", ".sh", ".bat", ".ps1", ".gradle", ".properties", ".xml",
}
SKIP_DIRS = {".git", "target", "build", ".gradle", ".idea", ".kotlin", "node_modules", "__pycache__"}
MAX_TRACKED_BYTES = 10 * 1024 * 1024


def git(args: list[str]) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(
        ["git", "-C", str(ROOT), *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


def tracked_files() -> list[str]:
    proc = git(["ls-files", "-z"])
    if proc.returncode != 0:
        raise RuntimeError("git ls-files 失败：不在 git 仓库？")
    raw = proc.stdout.decode("utf-8", errors="replace")
    return [p for p in raw.split("\0") if p]


def matches_any(path: str, globs: list[str]) -> bool:
    norm = path.replace("\\", "/")
    name = norm.rsplit("/", 1)[-1]
    return any(fnmatch.fnmatch(norm, g) or fnmatch.fnmatch(name, g) for g in globs)


def is_text(path: Path) -> bool:
    return path.suffix.lower() in TEXT_SUFFIXES


def read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def check_required() -> list[str]:
    errs = []
    for rel in REQUIRED:
        if not (ROOT / rel).is_file():
            errs.append(f"缺少关键文件：{rel}")
    print(f"[{'FAIL' if errs else ' OK '}] 关键文件（{len(REQUIRED)} 项）")
    return errs


def check_forbidden(tracked: list[str]) -> list[str]:
    bad = [p for p in tracked if matches_any(p, FORBIDDEN_GLOBS)]
    print(f"[{'FAIL' if bad else ' OK '}] 禁止入库文件：{len(bad)} 项")
    return [f"禁止入库文件被跟踪：{p}" for p in bad]


def check_secrets(tracked: list[str]) -> list[str]:
    hits = []
    for rel in tracked:
        p = ROOT / rel
        if not p.is_file() or not is_text(p):
            continue
        text = read_text(p)
        for label, pattern in SECRET_PATTERNS:
            for m in pattern.finditer(text):
                hits.append(f"疑似 {label}：{rel}（位置 {m.start()}）")
    print(f"[{'FAIL' if hits else ' OK '}] 秘密扫描：命中 {len(hits)} 处")
    return hits


def check_python() -> list[str]:
    errs = []
    count = 0
    for p in sorted((ROOT / "tools").rglob("*.py")):
        count += 1
        try:
            compile(p.read_text(encoding="utf-8"), str(p), "exec")
        except SyntaxError as exc:
            errs.append(f"Python 语法错误：{p.relative_to(ROOT)}:{exc.lineno}: {exc.msg}")
    print(f"[{'FAIL' if errs else ' OK '}] Python 语法：{count} 个文件")
    return errs


def check_shell_hooks() -> list[str]:
    errs = []
    sh = shutil.which("sh")
    hooks = sorted((ROOT / "tools" / "hooks").glob("*"))
    hooks = [h for h in hooks if h.is_file() and not h.name.endswith(".md")]
    if not sh:
        print("[WARN] 找不到 sh，跳过 shell 钩子语法检查（本地 Windows 可忽略；CI ubuntu 必跑）")
        return errs
    for h in hooks:
        proc = subprocess.run([sh, "-n", str(h)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if proc.returncode != 0:
            errs.append(f"shell 钩子语法错误：{h.name}: {proc.stdout.strip()}")
    print(f"[{'FAIL' if errs else ' OK '}] shell 钩子语法：{len(hooks)} 个文件")
    return errs


def check_json(tracked: list[str]) -> list[str]:
    errs = []
    count = 0
    for rel in tracked:
        if not rel.endswith(".json"):
            continue
        p = ROOT / rel
        if not p.is_file() or p.stat().st_size > 2 * 1024 * 1024:
            continue
        count += 1
        try:
            json.loads(read_text(p))
        except json.JSONDecodeError as exc:
            errs.append(f"JSON 解析失败：{rel}:{exc.lineno}: {exc.msg}")
    print(f"[{'FAIL' if errs else ' OK '}] JSON 文件：{count} 个")
    return errs


def check_workflows() -> list[str]:
    errs = []
    wf_dir = ROOT / ".github" / "workflows"
    files = sorted(list(wf_dir.glob("*.yml")) + list(wf_dir.glob("*.yaml"))) if wf_dir.is_dir() else []
    if not files:
        errs.append("没有找到 .github/workflows/*.yml")
    for p in files:
        text = read_text(p)
        if any(line.startswith("\t") for line in text.splitlines()):
            errs.append(f"workflow 含 Tab 缩进：{p.name}")
        if not re.search(r"(?m)^on:\s*$", text):
            errs.append(f"workflow 缺少 on: 触发段：{p.name}")
        if not re.search(r"(?m)^jobs:\s*$", text):
            errs.append(f"workflow 缺少 jobs: 段：{p.name}")
    print(f"[{'FAIL' if errs else ' OK '}] GitHub Actions workflow：{len(files)} 个")
    return errs


LINK_RE = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")


def check_markdown_links(tracked: list[str]) -> list[str]:
    errs = []
    count = 0
    for rel in tracked:
        if not rel.lower().endswith(".md"):
            continue
        p = ROOT / rel
        if not p.is_file():
            continue
        in_fence = False
        for lineno, line in enumerate(read_text(p).splitlines(), 1):
            stripped = line.strip()
            if stripped.startswith("```"):
                in_fence = not in_fence
                continue
            if in_fence:
                continue
            for m in LINK_RE.finditer(line):
                target = m.group(1).strip().strip("<>")
                if not target or target.startswith(("#", "http://", "https://", "mailto:", "tel:")):
                    continue
                target = target.split("#", 1)[0].split("?", 1)[0]
                if not target:
                    continue
                count += 1
                dest = (p.parent / target).resolve()
                try:
                    dest.relative_to(ROOT.resolve())
                except ValueError:
                    errs.append(f"链接越出仓库：{rel}:{lineno} -> {target}")
                    continue
                if not dest.exists():
                    errs.append(f"相对链接不存在：{rel}:{lineno} -> {target}")
    print(f"[{'FAIL' if errs else ' OK '}] Markdown 本地链接：{count} 个")
    return errs


APACHE_2_0_SHA256 = "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"


def check_license_policy() -> list[str]:
    """许可口径门禁：第一方专有声明、CLA、第三方正文与 APK 装配任务都不能丢。"""
    errs = []
    license_text = read_text(ROOT / "LICENSE")
    for needle, label in (
        ("保留所有权利", "第一方「保留所有权利」声明"),
        ("All rights reserved", "英文 All rights reserved"),
        ("CLA.md", "CLA 指引"),
    ):
        if needle not in license_text:
            errs.append(f"LICENSE 缺少{label}")
    cla = read_text(ROOT / "CLA.md")
    for needle, label in (("relicense", "再许可条款"), ("Weilan individual CLA", "微澜 CLA 签署名")):
        if needle not in cla:
            errs.append(f"CLA.md 缺少{label}")
    notices = read_text(ROOT / "THIRD-PARTY-LICENSES.md")
    for needle, label in (("LICENSE-weilan.txt", "第一方许可随包名"), ("Apache-2.0", "Apache-2.0 声明")):
        if needle not in notices:
            errs.append(f"THIRD-PARTY-LICENSES.md 缺少{label}")
    apache_path = ROOT / "licenses" / "Apache-2.0.txt"
    actual = hashlib.sha256(apache_path.read_bytes()).hexdigest()
    if actual != APACHE_2_0_SHA256:
        errs.append(f"licenses/Apache-2.0.txt 摘要漂移：{actual}")
    gradle = read_text(ROOT / "app" / "build.gradle.kts")
    for needle, label in (
        ("syncLicenseAssets", "许可资产同步任务"),
        ("generated/licenseAssets", "许可资产输出目录"),
        ("assets.srcDir(generatedLicenseAssetsDir)", "许可资产接入 sourceSets"),
    ):
        if needle not in gradle:
            errs.append(f"app/build.gradle.kts 缺少{label}")
    print(f"[{'FAIL' if errs else ' OK '}] 许可口径（第一方专有 + CLA + 第三方正文 + APK 装配）")
    return errs


def check_large_files(tracked: list[str]) -> list[str]:
    errs = []
    for rel in tracked:
        p = ROOT / rel
        if p.is_file() and p.stat().st_size > MAX_TRACKED_BYTES:
            errs.append(f"跟踪文件超过 10 MiB：{rel}（{p.stat().st_size} B）")
    print(f"[{'FAIL' if errs else ' OK '}] 跟踪大文件（>10 MiB）：{len(errs)} 个")
    return errs


def main() -> int:
    tracked = tracked_files()
    print(f"仓库：{ROOT}　跟踪文件：{len(tracked)} 个\n")
    errors: list[str] = []
    for fn in (
        lambda: check_required(),
        lambda: check_forbidden(tracked),
        lambda: check_secrets(tracked),
        check_python,
        check_shell_hooks,
        lambda: check_json(tracked),
        check_workflows,
        lambda: check_markdown_links(tracked),
        check_license_policy,
        lambda: check_large_files(tracked),
    ):
        errors.extend(fn())
        print()
    if errors:
        print(f"结论：FAIL（{len(errors)} 项）")
        for e in errors:
            print("  - " + e)
        return 1
    print("结论：PASS（纪律与仓库卫生全部通过）")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] ci_checks 异常：{exc}")
        raise SystemExit(2)

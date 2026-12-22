#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜开工前检查（纯 Python 标准库）。

用法：
  python tools/preflight.py -k 关键词[,关键词2] -p 计划改动的文件
  python tools/preflight.py --install-hooks
  python tools/preflight.py doctor

退出码：0 可开工；1 有阻塞项；2 不在 git 仓库。
"""
from __future__ import annotations

import argparse
import fnmatch
import os
import shutil
import subprocess
import sys
from pathlib import Path

REQUIRED = [
    "AGENTS.md",
    "README.md",
    "docs/工作纪律.md",
    "docs/开工纪律.md",
    "docs/制度总账.md",
    "docs/在飞.md",
    "docs/设计稿索引.md",
    "docs/CI.md",
    "tools/preflight.py",
    "tools/ci_checks.py",
    "tools/check_ledger.py",
]

STAGE_FORBIDDEN_GLOBS = [
    ".env",
    ".env.*",
    "local.properties",
    "*.keystore",
    "*.jks",
    "*.p12",
    "*.pem",
    "*.key",
    "id_rsa*",
]

TRACKED_FORBIDDEN_GLOBS = [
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
]

SCRIPT_SMELLS = [
    "child_process",
    "dangerouslySetInnerHTML",
    "document.cookie",
    "eval(",
    "new Function(",
    "WScript.Shell",
    "powershell -enc",
    "STscript",
]

SCAN_SUFFIXES = {".md", ".py", ".rs", ".kt", ".kts", ".json", ".toml", ".yaml", ".yml", ".sh", ".txt"}
SCAN_SKIP_DIRS = {".git", "target", "build", ".gradle", ".idea", ".kotlin", "node_modules", "__pycache__"}
SCAN_SKIP_FILES = {
    "AGENTS.md", "CLAUDE.md", "README.md", "CHANGELOG.md",
    "docs/工作纪律.md", "docs/开工纪律.md", "docs/制度总账.md", "docs/在飞.md",
    "tools/preflight.py", "tools/README.md",
}


def git(root: Path, args: list[str], check: bool = False) -> subprocess.CompletedProcess[str]:
    proc = subprocess.run(
        ["git", "-C", str(root), *args],
        text=True,
        encoding="utf-8",
        errors="replace",
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    if check and proc.returncode != 0:
        raise RuntimeError(proc.stdout.strip() or f"git {' '.join(args)} failed")
    return proc


def find_root(start: Path) -> Path | None:
    cur = start.resolve()
    for p in [cur, *cur.parents]:
        if (p / ".git").exists():
            return p
    return None


def matches_any(path: str, globs: list[str]) -> bool:
    norm = path.replace("\\", "/")
    name = norm.rsplit("/", 1)[-1]
    for pat in globs:
        if fnmatch.fnmatch(norm, pat) or fnmatch.fnmatch(name, pat):
            return True
    return False


def install_hooks(root: Path) -> int:
    src_dir = root / "tools" / "hooks"
    dst_dir = root / ".git" / "hooks"
    if not src_dir.is_dir():
        print("[FAIL] tools/hooks 不存在")
        return 1
    dst_dir.mkdir(parents=True, exist_ok=True)
    installed = 0
    for src in sorted(src_dir.iterdir()):
        if not src.is_file():
            continue
        dst = dst_dir / src.name
        if dst.exists():
            if dst.read_bytes() == src.read_bytes():
                print(f"[ OK ] {src.name} 已是最新")
                continue
            shutil.copyfile(dst, dst.with_suffix(dst.suffix + ".bak"))
        shutil.copyfile(src, dst)
        try:
            os.chmod(dst, 0o755)
        except OSError:
            pass
        print(f"[ OK ] 安装 {src.name} -> .git/hooks/{src.name}")
        installed += 1
    print(f"完成：安装/更新 {installed} 个钩子")
    return 0


def doctor(root: Path) -> int:
    issues = 0
    for rel in REQUIRED:
        ok = (root / rel).is_file()
        print(f"[{' OK ' if ok else 'FAIL'}] 关键文件：{rel}")
        issues += 0 if ok else 1

    hooks_dir = root / "tools" / "hooks"
    if hooks_dir.is_dir():
        for src in sorted(hooks_dir.iterdir()):
            if not src.is_file():
                continue
            dst = root / ".git" / "hooks" / src.name
            same = dst.is_file() and dst.read_bytes() == src.read_bytes()
            print(f"[{' OK ' if same else 'WARN'}] 钩子：{src.name} {'一致' if same else '未安装或不一致'}")
    else:
        print("[WARN] tools/hooks 不存在")
        issues += 1

    proc = git(root, ["ls-files"])
    tracked = [x for x in proc.stdout.splitlines() if x.strip()]
    bad = [p for p in tracked if matches_any(p, TRACKED_FORBIDDEN_GLOBS)]
    if bad:
        issues += 1
        print("[FAIL] 已跟踪的禁止入库文件：")
        for p in bad:
            print(f"       - {p}")
    else:
        print("[ OK ] 已跟踪文件未命中禁止规则")

    print(f"结论：{'有 '+str(issues)+' 项需要处理' if issues else '全部通过'}")
    return 1 if issues else 0


def search_keywords(root: Path, keywords: list[str], targets: list[str]) -> list[tuple[str, int, str]]:
    hits: list[tuple[str, int, str]] = []
    kws = [k.strip().lower() for k in keywords if k.strip()]
    if not kws:
        return hits
    files: set[Path] = set()
    if targets:
        for t in targets:
            p = Path(t)
            if not p.is_absolute():
                p = root / p
            if p.is_file():
                files.add(p)
            elif p.is_dir():
                for f in p.rglob("*"):
                    if f.is_file() and f.suffix.lower() in SCAN_SUFFIXES:
                        files.add(f)
    else:
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d not in SCAN_SKIP_DIRS]
            for fn in filenames:
                p = Path(dirpath) / fn
                if p.suffix.lower() in SCAN_SUFFIXES:
                    files.add(p)
    for p in sorted(files):
        try:
            text = p.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        for i, line in enumerate(text.splitlines(), 1):
            low = line.lower()
            if any(k in low for k in kws):
                rel = str(p.relative_to(root)).replace("\\", "/")
                if rel in SCAN_SKIP_FILES:
                    continue
                hits.append((rel, i, line.strip()[:180]))
    return hits


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜开工前检查")
    parser.add_argument("-k", "--keywords", default="", help="逗号分隔的功能关键词")
    parser.add_argument("-p", "--paths", action="append", default=[], help="计划新增/修改的文件或目录（可多次）")
    parser.add_argument("--no-fetch", action="store_true", help="不执行 git fetch（仍检查本地 origin/main）")
    parser.add_argument("--ack-hit", action="store_true", help="关键词命中已人工确认不是复活/重复，放行")
    parser.add_argument("--integrate", action="store_true", help="集成模式：允许在 main 上操作")
    parser.add_argument("--install-hooks", action="store_true", help="安装 tools/hooks 到 .git/hooks")
    parser.add_argument("doctor", nargs="?", help="执行 doctor 子命令")
    args = parser.parse_args()

    root = find_root(Path(__file__).parent)
    if root is None:
        print("[FAIL] 不在 git 仓库内（找不到 .git）")
        return 2
    if args.install_hooks:
        return install_hooks(root)
    if args.doctor or (len(sys.argv) > 1 and sys.argv[1] == "doctor"):
        return doctor(root)

    blockers = 0

    print("== 1. 关键文件 ==")
    for rel in REQUIRED:
        ok = (root / rel).is_file()
        print(f"[{' OK ' if ok else 'FAIL'}] {rel}")
        if not ok:
            blockers += 1

    print("\n== 2. 分支与工作树 ==")
    branch = git(root, ["symbolic-ref", "--short", "-q", "HEAD"]).stdout.strip() or "(detached)"
    print(f"当前分支：{branch}")
    if branch == "main" and not args.integrate:
        print("[FAIL] 当前在 main 上：请先开分支/工作树（或确认是集成模式并加 --integrate）")
        blockers += 1
    wt = git(root, ["worktree", "list", "--porcelain"]).stdout
    wt_count = wt.count("worktree ")
    print(f"工作树数量：{wt_count}")

    if not args.no_fetch:
        print("\n== 3. 同步远端 ==")
        fetch = git(root, ["fetch", "origin", "--prune"])
        if fetch.returncode != 0:
            print("[WARN] fetch 失败（离线可用 --no-fetch）")
            print(fetch.stdout.strip())
    else:
        print("\n== 3. 同步远端（已跳过 fetch）==")

    has_origin_main = git(root, ["rev-parse", "--verify", "origin/main"]).returncode == 0
    if not has_origin_main:
        print("[WARN] 找不到 origin/main：首次推送前无法比对（若为初始提交，请先推 main）")
    else:
        counts = git(root, ["rev-list", "--left-right", "--count", "origin/main...HEAD"]).stdout.strip().split()
        if len(counts) == 2:
            behind, ahead = int(counts[0]), int(counts[1])
            print(f"相对 origin/main：落后 {behind} / 领先 {ahead}")
            if behind > 0:
                print(f"[FAIL] 落后 origin/main {behind} 个提交：先 rebase/merge 最新再动手")
                blockers += 1
        else:
            print("[WARN] 无法解析 origin/main...HEAD 的计数")

    status = git(root, ["status", "--porcelain"]).stdout.strip()
    if status:
        print("\n== 4. 工作区未提交改动 ==")
        for line in status.splitlines()[:20]:
            print("  " + line)
        print("[WARN] 开工前建议保持工作区干净；如为有意保留的 WIP，请在报告里说明")
    else:
        print("\n== 4. 工作区：干净 ==")

    keywords = [k for k in args.keywords.split(",") if k.strip()]
    if keywords:
        print("\n== 5. 关键词反查 ==")
        hits = search_keywords(root, keywords, [])
        if hits:
            print(f"命中 {len(hits)} 行（先确认不是「已完成 / 已删除 / 明确不做」）：")
            for rel, lineno, text in hits[:30]:
                print(f"  {rel}:{lineno}: {text}")
            if len(hits) > 30:
                print(f"  ... 其余 {len(hits) - 30} 行省略")
            if not args.ack_hit:
                print("[FAIL] 关键词命中未确认：确认后用 --ack-hit 放行")
                blockers += 1
        else:
            print("无命中")

    if args.paths:
        print("\n== 6. 计划改动路径 ==")
        for t in args.paths:
            p = Path(t)
            if not p.is_absolute():
                p = root / p
            state = "已存在（修改）" if p.exists() else "不存在（新增）"
            print(f"  {t} -> {state}")

    tracked = [x for x in git(root, ["ls-files"]).stdout.splitlines() if x.strip()]
    bad_tracked = [p for p in tracked if matches_any(p, TRACKED_FORBIDDEN_GLOBS)]
    if bad_tracked:
        print("\n[FAIL] 已跟踪的禁止入库文件：")
        for p in bad_tracked:
            print("  - " + p)
        blockers += 1
    else:
        print("\n== 7. 禁止入库文件：未命中 ==")

    print("\n================ 结论 ================")
    if blockers:
        print(f"不可开工：{blockers} 项阻塞。先处理上面标 FAIL 的项。")
        return 1
    print("可以开工。记得：开分支 / 写租约 / 基线先跑 / 交付带证据 / 收工交清洁回执。")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] preflight 异常：{exc}")
        raise SystemExit(2)

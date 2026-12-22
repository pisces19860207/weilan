#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
r"""微澜账本一致性门禁（纯 Python 标准库）。

检查：
  1. docs/制度总账.md（实际在私有侧 `..\_weilan-private\docs\制度总账.md`）：
     T-xx 编号不重、不漏、两位补零；每行六列；状态与复核周期格式合法；
     文档中引用的 T-xx 都能在总账里找到。
  2. docs/在飞.md（实际在私有侧 `..\_weilan-private\docs\在飞.md`）：
     租约表六列；日期合法；状态合法；任务号在活跃表内唯一；
     租约范围不得写成整个仓库。
  3. 公开仓只留占位；本地优先读私有侧，私有侧不可用时明确 SKIP 并退 0（CI 同主仓口径）。

用法：
  python tools/check_ledger.py
  python tools/check_ledger.py --selftest

环境变量：
  WEILAN_PRIVATE_ROOT  可覆盖私有侧根目录（默认取仓库同级的 `_weilan-private`）。

退出码：0 全部通过或私有侧不可用而跳过；1 有失败项。
"""
from __future__ import annotations

import argparse
import datetime as dt
import os
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

LEDGER_REL = "docs/制度总账.md"
INFLIGHT_REL = "docs/在飞.md"
PRIVATE_MARKER = "实际账本在私有侧"
PRIVATE_ROOT_ENV = "WEILAN_PRIVATE_ROOT"
DEFAULT_PRIVATE_DIR = "_weilan-private"
SKIP_DIRS = {".git", "target", "build", ".gradle", ".idea", ".kotlin", "node_modules", "__pycache__"}

ID_CELL_RE = re.compile(r"^(?:⭐)?(T-\d+)$")
ID_REF_RE = re.compile(r"\bT-\d+\b")
STATUS_RE = re.compile(r"^(生效|废止（留痕）|待复核（.+）|靠人（靠：.+；碰：.+）)$")
REVIEW_RE = re.compile(r"^(90天·上次(\d{4}-\d{2}-\d{2})|每单|每次开工|每次提交|每次推送前|每次报红时|—)$")
INFLIGHT_STATUS = {"在飞", "已销", "完成", "暂停", "阻塞"}
WIDE_SCOPES = {"*", "**", ".", "/", "\\", "全部", "整个仓库", "仓库", "全仓"}

EXPECTED_INFLIGHT_HEADER = [
    "任务号",
    "承接方（工具/会话）",
    "分支 / 工作树",
    "占用文件或目录（窄范围）",
    "开始日期",
    "状态",
]


def split_row(line: str) -> list[str] | None:
    s = line.strip()
    if not (s.startswith("|") and s.endswith("|")):
        return None
    return [c.strip() for c in s[1:-1].split("|")]


def is_separator(cells: list[str]) -> bool:
    return bool(cells) and all(re.fullmatch(r":?-{3,}:?", c) for c in cells)


def parse_date(value: str) -> bool:
    try:
        dt.date.fromisoformat(value)
        return True
    except ValueError:
        return False


def private_root_for(root: Path) -> Path:
    override = os.environ.get(PRIVATE_ROOT_ENV, "").strip()
    if override:
        return Path(override)
    return root.parent / DEFAULT_PRIVATE_DIR


def resolve_ledger_file(root: Path, rel: str) -> tuple[Path | None, bool]:
    """返回 (实际文件路径, 是否私有侧)。

    公开仓文件若带私有化占位标记，就读同级的私有账本；私有侧不存在时返回
    (None, True)，由调用方明确 SKIP，绝不把占位文件当空账本判绿。
    """
    public = root / rel
    if public.is_file():
        text = public.read_text(encoding="utf-8", errors="replace")
        if PRIVATE_MARKER not in text:
            return public, False
        private = private_root_for(root) / rel
        return (private if private.is_file() else None), True
    private = private_root_for(root) / rel
    if private.is_file():
        return private, True
    return None, False


def check_ledger(root: Path, verbose: bool) -> tuple[list[str], set[str]]:
    errs: list[str] = []
    path, is_private = resolve_ledger_file(root, LEDGER_REL)
    if path is None:
        if is_private:
            if verbose:
                print(f"[SKIP] 制度总账在私有侧（{private_root_for(root) / LEDGER_REL}），当前环境不可用，跳过")
            return errs, set()
        return [f"缺少 {LEDGER_REL}"], set()

    entries: list[tuple[str, list[str], int]] = []
    for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        cells = split_row(line)
        if not cells or is_separator(cells) or cells[0] in {"编号", "—"}:
            continue
        m = ID_CELL_RE.fullmatch(cells[0])
        if not m:
            if "T-" in cells[0]:
                errs.append(f"{LEDGER_REL}:{lineno} 编号格无法解析：{cells[0]!r}（应形如 T-01）")
            continue
        entries.append((m.group(1), cells, lineno))

    ids: list[str] = []
    seen: dict[str, int] = {}
    for tid, cells, lineno in entries:
        if tid in seen:
            errs.append(f"{LEDGER_REL}:{lineno} 编号重复：{tid}（首次见第 {seen[tid]} 行）")
        else:
            seen[tid] = lineno
        ids.append(tid)

        if len(cells) != 6:
            errs.append(f"{LEDGER_REL}:{lineno} {tid} 列数应为 6，实际 {len(cells)}")
            continue
        _, rule, basis, mechanism, status, review = cells
        for name, value in (("条文", rule), ("依据", basis), ("对应机制", mechanism)):
            if not value or value == "—":
                errs.append(f"{LEDGER_REL}:{lineno} {tid} 的「{name}」为空")
        if not STATUS_RE.fullmatch(status):
            errs.append(f"{LEDGER_REL}:{lineno} {tid} 状态格式不合法：{status!r}")
        m_review = REVIEW_RE.fullmatch(review)
        if not m_review:
            errs.append(f"{LEDGER_REL}:{lineno} {tid} 复核周期格式不合法：{review!r}")
        elif m_review.group(2) and not parse_date(m_review.group(2)):
            errs.append(f"{LEDGER_REL}:{lineno} {tid} 复核日期不合法：{m_review.group(2)}")

    if not entries:
        errs.append(f"{LEDGER_REL} 未找到任何 T-xx 条目")
    else:
        nums = sorted(int(tid.split("-")[1]) for tid in seen)
        expected = list(range(1, max(nums) + 1))
        if nums != expected:
            missing = sorted(set(expected) - set(nums))
            extra = sorted(set(nums) - set(expected))
            if missing:
                errs.append("制度总账编号缺号：" + "、".join(f"T-{n:02d}" for n in missing))
            if extra:
                errs.append("制度总账编号应从 T-01 连续开始，发现：" + "、".join(f"T-{n:02d}" for n in extra))
        for tid in seen:
            n = int(tid.split("-")[1])
            if tid != f"T-{n:02d}":
                errs.append(f"制度总账编号应两位补零：{tid} 应写为 T-{n:02d}")

    defined = set(seen)
    ref_errs = check_references(root, defined)
    errs.extend(ref_errs)

    if verbose:
        print(f"[{'FAIL' if errs else ' OK '}] 制度总账：{len(entries)} 条，编号/状态/复核/引用检查")
    return errs, defined


def check_references(root: Path, defined: set[str]) -> list[str]:
    errs: list[str] = []
    md_files = []
    for path in root.rglob("*.md"):
        rel_parts = path.relative_to(root).parts
        if any(part in SKIP_DIRS for part in rel_parts):
            continue
        md_files.append(path)
    for path in sorted(md_files):
        rel = path.relative_to(root).as_posix()
        for lineno, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            # 「主仓证道 T-xx」指主仓自己的制度编号，不属于微澜总账。
            scrubbed = re.sub(r"主仓证道[^；|]*", "", line)
            for ref in ID_REF_RE.findall(scrubbed):
                if ref not in defined:
                    errs.append(f"{rel}:{lineno} 悬空引用 {ref}（制度总账里没有）")
    return errs


def check_inflight(root: Path, verbose: bool = True) -> list[str]:
    errs: list[str] = []
    path, is_private = resolve_ledger_file(root, INFLIGHT_REL)
    if path is None:
        if is_private:
            if verbose:
                print(f"[SKIP] 在飞表在私有侧（{private_root_for(root) / INFLIGHT_REL}），当前环境不可用，跳过")
            return errs
        return [f"缺少 {INFLIGHT_REL}"]

    in_example = False
    live_table_seen = False
    live_task_ids: dict[str, int] = {}
    row_count = 0

    for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.strip().startswith("## "):
            in_example = "示例" in line
        cells = split_row(line)
        if not cells or is_separator(cells):
            continue
        if cells[0] == "任务号":
            if not in_example:
                live_table_seen = True
                if cells != EXPECTED_INFLIGHT_HEADER:
                    errs.append(
                        f"{INFLIGHT_REL}:{lineno} 表头不符，应为："
                        + " | ".join(EXPECTED_INFLIGHT_HEADER)
                    )
            continue
        if cells[0] == "—" and cells[-1] == "暂无在飞":
            continue
        if len(cells) != 6:
            errs.append(f"{INFLIGHT_REL}:{lineno} 列数应为 6，实际 {len(cells)}")
            continue
        task, owner, branch, scope, started, status = cells
        row_count += 1
        if not task or task == "—":
            errs.append(f"{INFLIGHT_REL}:{lineno} 任务号为空")
        for name, value in (("承接方", owner), ("分支 / 工作树", branch), ("占用文件或目录", scope)):
            if not value or value == "—":
                errs.append(f"{INFLIGHT_REL}:{lineno} {task or '?'} 的「{name}」为空")
        scope_clean = scope.strip().strip("`")
        if (
            scope_clean in WIDE_SCOPES
            or scope_clean.startswith("/")
            or scope_clean.endswith("/**")
            or scope_clean.endswith("\\**")
        ):
            errs.append(f"{INFLIGHT_REL}:{lineno} {task or '?'} 租约范围过宽：{scope!r}")
        if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", started) or not parse_date(started):
            errs.append(f"{INFLIGHT_REL}:{lineno} {task or '?'} 开始日期不合法：{started!r}")
        if status not in INFLIGHT_STATUS:
            errs.append(
                f"{INFLIGHT_REL}:{lineno} {task or '?'} 状态不合法：{status!r}（允许：{'/'.join(sorted(INFLIGHT_STATUS))}）"
            )
        if not in_example and task and task != "—":
            if task in live_task_ids:
                errs.append(
                    f"{INFLIGHT_REL}:{lineno} 任务号重复：{task}（首次见第 {live_task_ids[task]} 行）"
                )
            else:
                live_task_ids[task] = lineno

    if not live_table_seen:
        errs.append(f"{INFLIGHT_REL} 未找到活跃在飞表（表头需含「任务号」）")
    if verbose:
        print(
            f"[{'FAIL' if errs else ' OK '}] 在飞表：活跃任务 {len(live_task_ids)} 个、"
            f"校验行 {row_count} 行"
        )
    return errs


def run_checks(root: Path, verbose: bool = True) -> list[str]:
    ledger_path, ledger_private = resolve_ledger_file(root, LEDGER_REL)
    inflight_path, inflight_private = resolve_ledger_file(root, INFLIGHT_REL)
    skipped = (ledger_path is None and ledger_private) and (inflight_path is None and inflight_private)
    ledger_errs, _ = check_ledger(root, verbose)
    inflight_errs = check_inflight(root, verbose)
    errs = ledger_errs + inflight_errs
    if verbose:
        if errs:
            print("\n发现的问题：")
            for e in errs:
                print(f"  - {e}")
            print(f"\n结论：FAIL（{len(errs)} 项）")
        elif skipped:
            print("\n结论：SKIP（私有账本不在当前环境；按主仓口径退 0，不伪造 PASS）")
        else:
            print("\n结论：PASS（账本一致性全部通过）")
    return errs


VALID_LEDGER = """# 微澜 · 制度总账

| 编号 | 条文 | 依据 | 对应机制（门禁/测试/路径） | 状态 | 复核周期 |
| --- | --- | --- | --- | --- | --- |
| ⭐T-01 | 先同步再动手 | 主仓证道 T-99 / T-100；`docs/开工纪律.md` §1 | `tools/preflight.py` | 生效 | 每次开工 |
| T-02 | 账本门禁 | 2026-12-21 | `tools/check_ledger.py` | 靠人（靠：验收会话；碰：每单验收时） | 90天·上次2026-12-21 |
"""

VALID_INFLIGHT = """# 微澜 · 在飞表

| 任务号 | 承接方（工具/会话） | 分支 / 工作树 | 占用文件或目录（窄范围） | 开始日期 | 状态 |
| --- | --- | --- | --- | --- | --- |
| — | — | — | — | — | 暂无在飞 |

## 登记示例

| 任务号 | 承接方（工具/会话） | 分支 / 工作树 | 占用文件或目录（窄范围） | 开始日期 | 状态 |
| --- | --- | --- | --- | --- | --- |
| M0-SCHEMA | DSH / 会话 A | `feat/m0` | `spec/schema/` | 2026-12-21 | 在飞 |
"""


def _write_fixture(root: Path, ledger: str = VALID_LEDGER, inflight: str = VALID_INFLIGHT,
                   readme: str = "见 T-01、T-02。\n") -> None:
    (root / "docs").mkdir(parents=True, exist_ok=True)
    (root / LEDGER_REL).write_text(ledger, encoding="utf-8")
    (root / INFLIGHT_REL).write_text(inflight, encoding="utf-8")
    (root / "README.md").write_text(readme, encoding="utf-8")


def selftest() -> int:
    cases = []

    def expect_fail(name: str, needle: str, **kwargs) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _write_fixture(root, **kwargs)
            errs = run_checks(root, verbose=False)
            if not errs:
                cases.append(f"FAIL {name}: 反例竟然通过")
            elif not any(needle in e for e in errs):
                cases.append(f"FAIL {name}: 报错未含「{needle}」，实际：{errs}")
            else:
                cases.append(f"OK   {name}")

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        _write_fixture(root)
        errs = run_checks(root, verbose=False)
        cases.append("OK   正例通过" if not errs else f"FAIL 正例被误杀：{errs}")

    placeholder_ledger = "# 微澜 · 制度总账（占位）\n\n> **实际账本在私有侧**。\n"
    placeholder_inflight = "# 微澜 · 在飞表（占位）\n\n> **实际账本在私有侧**。\n"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        _write_fixture(root, ledger=placeholder_ledger, inflight=placeholder_inflight,
                       readme="见 T-01。\n")
        errs = run_checks(root, verbose=False)
        cases.append("OK   占位且私有侧不可用明确跳过" if not errs else f"FAIL 占位跳过被误杀：{errs}")

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        repo = base / "repo"
        repo.mkdir()
        _write_fixture(repo, ledger=placeholder_ledger, inflight=placeholder_inflight,
                       readme="见 T-99。\n")
        priv = base / "_weilan-private"
        (priv / "docs").mkdir(parents=True)
        (priv / LEDGER_REL).write_text(VALID_LEDGER, encoding="utf-8")
        (priv / INFLIGHT_REL).write_text(VALID_INFLIGHT, encoding="utf-8")
        old_env = os.environ.get(PRIVATE_ROOT_ENV)
        os.environ[PRIVATE_ROOT_ENV] = str(priv)
        try:
            errs = run_checks(repo, verbose=False)
        finally:
            if old_env is None:
                os.environ.pop(PRIVATE_ROOT_ENV, None)
            else:
                os.environ[PRIVATE_ROOT_ENV] = old_env
        if any("悬空引用 T-99" in e for e in errs):
            cases.append("OK   占位自动读私有侧并校验引用")
        else:
            cases.append(f"FAIL 占位读私有侧未生效：{errs}")

    dup = VALID_LEDGER + "| T-01 | 重复行 | x | x | 生效 | 每单 |\n"
    expect_fail("编号重复", "重复", ledger=dup)

    gap = VALID_LEDGER.replace("| T-02 |", "| T-03 |")
    expect_fail("编号缺号", "缺号", ledger=gap)

    bad_status = VALID_LEDGER.replace("| 生效 | 每次开工 |", "| 生效中 | 每次开工 |")
    expect_fail("状态格式", "状态格式不合法", ledger=bad_status)

    expect_fail("悬空引用", "悬空引用 T-99", readme="见 T-99。\n")

    bad_date = VALID_INFLIGHT.replace("2026-12-21 | 在飞", "2026-13-40 | 在飞")
    expect_fail("在飞日期", "日期不合法", inflight=bad_date)

    wide_scope = VALID_INFLIGHT.replace("`spec/schema/`", "`*`")
    expect_fail("租约过宽", "租约范围过宽", inflight=wide_scope)

    bad_cols = VALID_INFLIGHT.replace(
        "| M0-SCHEMA | DSH / 会话 A | `feat/m0` | `spec/schema/` | 2026-12-21 | 在飞 |",
        "| M0-SCHEMA | DSH / 会话 A | `spec/schema/` | 2026-12-21 | 在飞 |",
    )
    expect_fail("在飞列数", "列数应为 6", inflight=bad_cols)

    failed = [c for c in cases if c.startswith("FAIL")]
    for c in cases:
        print(c)
    print(f"selftest：{len(cases) - len(failed)}/{len(cases)} 通过")
    return 1 if failed else 0


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜账本一致性门禁")
    parser.add_argument("--selftest", action="store_true", help="运行正负例自检")
    args = parser.parse_args()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if args.selftest:
        return selftest()

    errs = run_checks(ROOT, verbose=True)
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main())

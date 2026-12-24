#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜 M7 可复现性能基准 / 网络故障演练驱动（纯 Python 标准库）。

职责：驱动 release 版 `weilan-cli` 的 `m7-params` / `bench-lore` / `bench-sim` / `bench-store` / `bench-recall` / `bench-scale` / `llm-drill`，
      在 `--hold-stdin` 检查点用 `GetProcessMemoryInfo` 采样子进程峰值工作集，并托管本机回环 HTTP 故障服务。
口径：耗时原始读数来自 CLI 的微秒统计；本脚本只补充墙钟时间与内存采样（非 Windows 平台返回 null）；
      网络演练只访问 `127.0.0.1` 回环，不发外网请求、不读真实密钥；不把本地 http 结果说成真机 HTTPS。
      `bench-recall` 为带标注合成召回集（recall/precision）；`bench-scale` 为 10 万 NPC 落库 + 10 万回合存储层提交的规模负载，
      其子进程把 TEMP/TMP 固定到 `rust/target/m7-bench/scale-tmp`（SQLite 大状态排序溢出落该目录，随 target 回收）。
依赖边界：Python 3 标准库 + 本仓 `weilan-cli`；不引第三方库。

用法：
  python tools/m7_perf_bench.py --suite all --out rust/target/m7-bench/results.json
  python tools/m7_perf_bench.py --suite faults
  python tools/m7_perf_bench.py --suite store --turns 60
  python tools/m7_perf_bench.py --suite recall
  python tools/m7_perf_bench.py --suite scale --npcs 100000 --scale-turns 100000
"""
from __future__ import annotations

import argparse
import ctypes
import datetime as _dt
import json
import os
import platform
import socket
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


# ---------- Windows 子进程内存采样（psapi，标准库 ctypes） ----------

class _ProcessMemoryCounters(ctypes.Structure):
    _fields_ = [
        ("cb", ctypes.c_uint32),
        ("PageFaultCount", ctypes.c_uint32),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def sample_memory(pid: int) -> dict | None:
    """返回子进程当前/峰值工作集（字节）；非 Windows 或失败返回 None。"""
    if sys.platform != "win32":
        return None
    try:
        kernel32 = ctypes.windll.kernel32
        psapi = ctypes.windll.psapi
        handle = kernel32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return None
        try:
            counters = _ProcessMemoryCounters()
            counters.cb = ctypes.sizeof(counters)
            if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
                return None
            return {
                "peak_working_set_bytes": int(counters.PeakWorkingSetSize),
                "working_set_bytes": int(counters.WorkingSetSize),
            }
        finally:
            kernel32.CloseHandle(handle)
    except (OSError, AttributeError):
        return None


# ---------- CLI 驱动 ----------

def run_cli(exe: Path, args: list[str], interactive: bool = False, timeout: float = 1800.0, env: dict | None = None) -> dict:
    """运行一条 CLI 命令；interactive=True 时响应 `READY` 检查点（采样内存后回一行）。"""
    child_env = None
    if env:
        child_env = {**os.environ, **env}
    proc = subprocess.Popen(
        [str(exe), *args],
        cwd=str(ROOT),
        env=child_env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        stdin=subprocess.PIPE if interactive else subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
        errors="replace",
        bufsize=1,
    )
    started = time.perf_counter()
    checkpoints: list[dict] = []
    stderr_lines: list[str] = []
    payload = None

    def drain() -> None:
        assert proc.stderr is not None
        for line in proc.stderr:
            stderr_lines.append(line.rstrip("\n"))

    reader = threading.Thread(target=drain, daemon=True)
    reader.start()

    try:
        assert proc.stdout is not None
        for line in proc.stdout:
            text = line.strip()
            if text == "READY":
                if interactive and proc.stdin is not None:
                    checkpoints.append({
                        "wall_ms": round((time.perf_counter() - started) * 1000.0, 2),
                        "mem": sample_memory(proc.pid),
                    })
                    proc.stdin.write("\n")
                    proc.stdin.flush()
                continue
            if text.startswith("{"):
                try:
                    payload = json.loads(text)
                except json.JSONDecodeError:
                    payload = {"_unparsed": text[:2000]}
        code = proc.wait(timeout=timeout)
    finally:
        if proc.poll() is None:
            proc.kill()
        reader.join(timeout=3)
    return {
        "args": args,
        "returncode": code,
        "wall_ms": round((time.perf_counter() - started) * 1000.0, 2),
        "checkpoints": checkpoints,
        "result": payload,
        "stderr": "\n".join(stderr_lines)[-2000:],
    }


# ---------- 本机回环 HTTP 故障服务 ----------

NORMAL_BODY = {
    "id": "cmpl-m7-drill",
    "object": "chat.completion",
    "model": "mock-narrator",
    "choices": [
        {
            "index": 0,
            "message": {
                "role": "assistant",
                "content": "她合上气象簿。\n<world_effects>{}</world_effects>",
            },
            "finish_reason": "stop",
        }
    ],
    "usage": {"prompt_tokens": 320, "completion_tokens": 48, "total_tokens": 368},
}
SSE_OK = (
    'data: {"id":"cmpl-sse","choices":[{"index":0,"delta":{"role":"assistant","content":"她合上"},'
    '"finish_reason":null}]}\n\n'
    'data: {"id":"cmpl-sse","choices":[{"index":0,"delta":{"content":"气象簿。"},'
    '"finish_reason":"stop"}]}\n\n'
    "data: [DONE]\n\n"
)
SSE_TRUNCATED = (
    'data: {"id":"cmpl-sse","choices":[{"index":0,"delta":{"role":"assistant","content":"她合上"},'
    '"finish_reason":null}]}\n\n'
)


class DrillServer:
    """按 mode 应答的本机回环 HTTP 服务；`hits` 记录收到的 POST 次数（用于核对重试上限）。"""

    def __init__(self, mode: str, hang_seconds: float = 6.0) -> None:
        self.mode = mode
        self.hang_seconds = hang_seconds
        self.hits: list[float] = []
        self.lock = threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, fmt, *args):  # noqa: A003 - 静默日志
                return

            def _send(self, status: int, content_type: str, body: str) -> None:
                raw = body.encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", content_type)
                self.send_header("Content-Length", str(len(raw)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(raw)
                self.wfile.flush()

            def do_POST(self):  # noqa: N802 - BaseHTTPRequestHandler 约定
                length = int(self.headers.get("Content-Length", "0") or 0)
                if length > 0:
                    self.rfile.read(length)
                with outer.lock:
                    outer.hits.append(time.monotonic())
                    n = len(outer.hits)
                mode = outer.mode
                try:
                    if mode == "ok":
                        self._send(200, "application/json", json.dumps(NORMAL_BODY))
                    elif mode == "http_500":
                        self._send(500, "application/json",
                                   json.dumps({"error": {"message": "boom", "type": "server_error"}}))
                    elif mode == "http_401":
                        self._send(401, "application/json",
                                   json.dumps({"error": {"message": "invalid api key", "type": "auth_error"}}))
                    elif mode == "http_429":
                        self._send(429, "application/json",
                                   json.dumps({"error": {"message": "rate limit", "type": "rate_limit_error"}}))
                    elif mode == "rate_limit_then_ok":
                        if n <= 2:
                            self._send(429, "application/json",
                                       json.dumps({"error": {"message": "rate limit", "type": "rate_limit_error"}}))
                        else:
                            self._send(200, "application/json", json.dumps(NORMAL_BODY))
                    elif mode == "bad_json":
                        self._send(200, "application/json", '{"id":"broken","choices":[')
                    elif mode == "sse_ok":
                        self._send(200, "text/event-stream", SSE_OK)
                    elif mode == "sse_truncated":
                        self._send(200, "text/event-stream", SSE_TRUNCATED)
                    elif mode == "timeout":
                        time.sleep(outer.hang_seconds)
                        self._send(200, "application/json", json.dumps(NORMAL_BODY))
                    else:
                        self._send(500, "application/json", json.dumps({"error": {"message": mode}}))
                except (BrokenPipeError, ConnectionResetError, OSError):
                    return

        self.httpd = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.httpd.daemon_threads = True
        self.port = self.httpd.server_address[1]
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)

    def __enter__(self) -> "DrillServer":
        self.thread.start()
        return self

    def __exit__(self, *exc) -> None:
        self.httpd.shutdown()
        self.httpd.server_close()
        self.thread.join(timeout=5)


def closed_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# ---------- 套件 ----------

def suite_params(exe: Path) -> dict:
    default_run = run_cli(exe, ["m7-params"])
    recommended_run = run_cli(exe, ["m7-params", "--recommended"])
    return {
        "default": default_run["result"],
        "recommended": recommended_run["result"],
        "returncode": default_run["returncode"],
    }


def suite_lore(exe: Path) -> list[dict]:
    cases = [
        {"books": 4, "entries": 250, "queries": 40},
        {"books": 8, "entries": 500, "queries": 40},
        {"books": 10, "entries": 1000, "queries": 40},
    ]
    out = []
    for case in cases:
        args = [
            "bench-lore",
            "--books", str(case["books"]),
            "--entries", str(case["entries"]),
            "--queries", str(case["queries"]),
            "--hold-stdin",
        ]
        out.append({"case": case, **run_cli(exe, args, interactive=True)})
    return out


def suite_sim(exe: Path) -> list[dict]:
    cases = [
        {"npcs": 1000, "ticks": 20},
        {"npcs": 10000, "ticks": 20},
        {"npcs": 100000, "ticks": 5},
    ]
    out = []
    for case in cases:
        args = [
            "bench-sim",
            "--npcs", str(case["npcs"]),
            "--ticks", str(case["ticks"]),
            "--tier", "simple",
            "--hold-stdin",
        ]
        out.append({"case": case, **run_cli(exe, args, interactive=True)})
    return out


def suite_store(exe: Path, turns: int) -> dict:
    root = ROOT / "rust" / "target" / "m7-bench" / "store-work"
    args = [
        "bench-store",
        "--root", str(root),
        "--turns", str(turns),
        "--variants", "5",
        "--hold-stdin",
    ]
    return run_cli(exe, args, interactive=True)


def suite_scale(exe: Path, npcs: int, turns: int, ffi_probe_turns: int) -> dict:
    root = ROOT / "rust" / "target" / "m7-bench" / "scale-work"
    # 大状态（10 万 NPC ≈ 55 MB state_json）冷恢复时 SQLite 的 ORDER BY 会把整行落到临时文件：
    # 把子进程的 TEMP/TMP 固定到 rust/target 内的专属目录，既避免系统临时目录不可写时
    # `SQLITE_CANTOPEN（code 14）：unable to open database file`，也让溢出文件随 target 一起回收。
    tmp = ROOT / "rust" / "target" / "m7-bench" / "scale-tmp"
    tmp.mkdir(parents=True, exist_ok=True)
    args = [
        "bench-scale",
        "--root", str(root),
        "--npcs", str(npcs),
        "--turns", str(turns),
        "--queries", "20",
        "--ffi-queries", "5",
        "--ffi-probe-turns", str(ffi_probe_turns),
        "--hold-stdin",
    ]
    result = run_cli(
        exe,
        args,
        interactive=True,
        timeout=5400.0,
        env={"TEMP": str(tmp), "TMP": str(tmp)},
    )
    result["tmp_dir"] = str(tmp)
    return result


def suite_recall(exe: Path) -> list[dict]:
    cases = [
        {"books": 4, "entries": 250, "queries": 100, "noise": True},
        {"books": 8, "entries": 500, "queries": 100, "noise": True},
        {"books": 10, "entries": 1000, "queries": 100, "noise": True},
        {"books": 10, "entries": 1000, "queries": 100, "noise": False},
        {"books": 10, "entries": 1000, "queries": 100, "noise": False, "budget": 12000},
    ]
    out = []
    for case in cases:
        args = [
            "bench-recall",
            "--books", str(case["books"]),
            "--entries", str(case["entries"]),
            "--queries", str(case["queries"]),
            "--hold-stdin",
        ]
        if not case["noise"]:
            args.append("--no-noise")
        if "budget" in case:
            args += ["--budget-chars", str(case["budget"])]
        out.append({"case": case, **run_cli(exe, args, interactive=True)})
    return out


def suite_faults(exe: Path) -> list[dict]:
    results: list[dict] = []

    def record(name: str, expected: str, run: dict, hits: int | None) -> None:
        payload = run.get("result") or {}
        code = payload.get("code")
        ok = bool(payload.get("ok"))
        passed = (code == expected) if expected != "OK" else ok
        results.append({
            "scenario": name,
            "expected_code": expected,
            "code": code,
            "ok": ok,
            "pass": passed,
            "elapsed_ms": round((payload.get("elapsed_us") or 0) / 1000.0, 2),
            "wall_ms": run["wall_ms"],
            "server_hits": hits,
            "returncode": run["returncode"],
            "stderr": run["stderr"][-300:],
        })

    def http_scenario(name: str, mode: str, extra: list[str], expected: str, api_path: str = "v1") -> None:
        with DrillServer(mode) as srv:
            args = [
                "llm-drill",
                "--api-base", f"http://127.0.0.1:{srv.port}/{api_path}",
                "--model", "mock-narrator",
                *extra,
            ]
            run = run_cli(exe, args, timeout=120)
            record(name, expected, run, len(srv.hits))

    http_scenario("ok_non_stream", "ok", ["--timeout-seconds", "5"], "OK")
    http_scenario("ok_stream", "sse_ok", ["--timeout-seconds", "5", "--stream"], "OK")
    http_scenario("sse_truncated", "sse_truncated", ["--timeout-seconds", "5", "--stream"], "LLM_INVALID_RESPONSE")
    http_scenario("http_500_no_retry", "http_500", ["--timeout-seconds", "5"], "LLM_HTTP_STATUS")
    http_scenario("http_401_no_retry", "http_401", ["--timeout-seconds", "5"], "LLM_UNAUTHORIZED")
    http_scenario("bad_json_body", "bad_json", ["--timeout-seconds", "5"], "LLM_INVALID_RESPONSE")
    http_scenario(
        "rate_limit_then_ok_retry3",
        "rate_limit_then_ok",
        ["--timeout-seconds", "5", "--retry-count", "3"],
        "OK",
    )
    http_scenario(
        "rate_limit_exhausted_retry2",
        "http_429",
        ["--timeout-seconds", "5", "--retry-count", "2"],
        "LLM_RATE_LIMITED",
    )
    http_scenario("timeout_1s", "timeout", ["--timeout-seconds", "1"], "LLM_TIMEOUT")
    http_scenario(
        "cancelled_after_300ms",
        "timeout",
        ["--timeout-seconds", "10", "--cancel-after-ms", "300"],
        "LLM_CANCELLED",
    )

    port = closed_port()
    run = run_cli(
        exe,
        [
            "llm-drill",
            "--api-base", f"http://127.0.0.1:{port}/v1",
            "--model", "mock-narrator",
            "--timeout-seconds", "1",
        ],
        timeout=120,
    )
    record("connection_refused", "LLM_UNREACHABLE", run, 0)

    with DrillServer("ok") as srv:
        run = run_cli(
            exe,
            [
                "llm-drill",
                "--api-base", f"https://127.0.0.1:{srv.port}/v1",
                "--model", "mock-narrator",
                "--timeout-seconds", "3",
            ],
            timeout=60,
        )
        record("https_rejected_no_downgrade", "LLM_UNSUPPORTED_SCHEME", run, len(srv.hits))
    return results


def git_head() -> str | None:
    try:
        out = subprocess.run(
            ["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
        return out or None
    except (OSError, subprocess.CalledProcessError):
        return None


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜 M7 可复现基准 / 故障演练驱动")
    default_exe = "rust/target/release/weilan-cli.exe" if os.name == "nt" else "rust/target/release/weilan-cli"
    parser.add_argument("--exe", default=default_exe, help="weilan-cli 可执行文件（默认 release 构建）")
    parser.add_argument("--suite", default="all", choices=["all", "params", "lore", "sim", "store", "recall", "scale", "faults"])
    parser.add_argument("--turns", type=int, default=60, help="bench-store 长历史回合数")
    parser.add_argument("--npcs", type=int, default=100000, help="bench-scale NPC 规模")
    parser.add_argument("--scale-turns", type=int, default=100000, help="bench-scale 回合规模")
    parser.add_argument("--ffi-probe-turns", type=int, default=50, help="bench-scale 真实 FFI 探针回合数")
    parser.add_argument("--out", default="rust/target/m7-bench/results.json")
    args = parser.parse_args()

    exe = Path(args.exe)
    if not exe.is_absolute():
        exe = ROOT / exe
    if not exe.exists():
        print(f"找不到 weilan-cli：{exe}（先 cargo build --release -p weilan-cli）", file=sys.stderr)
        return 2
    out_path = Path(args.out)
    if not out_path.is_absolute():
        out_path = ROOT / out_path
    out_path.parent.mkdir(parents=True, exist_ok=True)

    results: dict = {
        "generated_at": _dt.datetime.now(_dt.timezone.utc).isoformat(timespec="seconds"),
        "git_head": git_head(),
        "platform": platform.platform(),
        "python": platform.python_version(),
        "exe": str(exe),
        "suites": {},
    }
    suites = results["suites"]
    if args.suite in ("all", "params"):
        suites["params"] = suite_params(exe)
    if args.suite in ("all", "lore"):
        suites["lore"] = suite_lore(exe)
    if args.suite in ("all", "sim"):
        suites["sim"] = suite_sim(exe)
    if args.suite in ("all", "store"):
        suites["store"] = suite_store(exe, args.turns)
    if args.suite in ("all", "recall"):
        suites["recall"] = suite_recall(exe)
    if args.suite in ("all", "scale"):
        suites["scale"] = suite_scale(exe, args.npcs, args.scale_turns, args.ffi_probe_turns)
    if args.suite in ("all", "faults"):
        suites["faults"] = suite_faults(exe)

    out_path.write_text(json.dumps(results, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"已写入 {out_path}")
    if "faults" in suites:
        failed = [s["scenario"] for s in suites["faults"] if not s["pass"]]
        print(f"故障演练：{len(suites['faults']) - len(failed)}/{len(suites['faults'])} 通过")
        if failed:
            print("未通过：" + ", ".join(failed), file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
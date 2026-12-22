#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""M6-MCP-05：大世界书（1000+ 条目）与并发回环 HTTP 压测。

只使用 Python 标准库：启动真实 weilan-mcp-bin，经 HTTP JSON-RPC 调用
create_pack / lint_worldbook / query_lore / audit_tail / resources/read，
记录耗时、审计条数与响应完整性，并校验审计 JSONL 无损坏。
"""
import argparse
import concurrent.futures
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request
import urllib.error


def post(port, token, payload, timeout=60):
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/mcp",
        data=body,
        method="POST",
        headers={
            "Content-Type": "application/json",
            "Authorization": f"Bearer {token}",
        },
    )
    start = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            status = resp.status
            data = json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        status = err.code
        data = json.loads(err.read().decode("utf-8"))
    return status, data, (time.perf_counter() - start) * 1000.0


def call_tool(port, token, name, arguments):
    return post(port, token, {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                              "params": {"name": name, "arguments": arguments}})


def pct(values, p):
    ordered = sorted(values)
    if not ordered:
        return 0.0
    k = (len(ordered) - 1) * p
    lo = int(k)
    hi = min(lo + 1, len(ordered) - 1)
    return ordered[lo] + (ordered[hi] - ordered[lo]) * (k - lo)


def make_lorebook(count):
    entries = []
    for i in range(count):
        entries.append({
            "id": f"lore-{i:04d}",
            "title": f"条目 {i:04d}",
            "keys": [f"热键{i:04d}"],
            "content": f"这是第 {i:04d} 条世界书内容，用于压测长世界书的检索与 Lint。"
                       f"它包含足够的字符以代表真实条目。",
            "scope": "global",
            "priority": 50,
            "enabled": True,
        })
    return {"lore_id": "scale-lore", "scope": "global", "entries": entries}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=os.path.join(
        os.environ.get("TEMP", tempfile.gettempdir()), "weilan-cargo-target", "debug", "weilan-mcp-bin.exe"))
    parser.add_argument("--entries", type=int, default=1200)
    parser.add_argument("--port", type=int, default=18891)
    parser.add_argument("--concurrency", type=int, default=8)
    parser.add_argument("--requests", type=int, default=80)
    parser.add_argument("--report", default="")
    args = parser.parse_args()

    token = "weilan-scale-bench-token"
    workspace = tempfile.mkdtemp(prefix="weilan-mcp-scale-")
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    world_card_path = os.path.join(root, "spec", "fixtures", "world-card.v1.json")
    with open(world_card_path, "r", encoding="utf-8") as fh:
        world_card = json.load(fh)

    proc = subprocess.Popen(
        [args.bin, "--workspace", workspace, "--http", f"127.0.0.1:{args.port}", "--token", token],
        stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
    )
    try:
        deadline = time.time() + 10
        import socket
        while time.time() < deadline:
            try:
                with socket.create_connection(("127.0.0.1", args.port), timeout=0.5):
                    break
            except OSError:
                time.sleep(0.1)
        else:
            raise RuntimeError("weilan-mcp-bin 未在 10s 内就绪")

        lorebook = make_lorebook(args.entries)
        pack_args = {"pack_id": "scale", "title": "大世界书压测", "card": world_card,
                     "lorebooks": [lorebook]}
        status, data, ms = call_tool(args.port, token, "create_pack", pack_args)
        assert status == 200 and "error" not in data, data
        print(f"create_pack entries={args.entries}: {ms:.1f} ms")

        # 预热
        call_tool(args.port, token, "lint_worldbook", {"pack_id": "scale"})
        call_tool(args.port, token, "query_lore", {"pack_id": "scale", "text": "热键0500"})

        lint_ms, query_ms = [], []
        for i in range(8):
            status, data, ms = call_tool(args.port, token, "lint_worldbook", {"pack_id": "scale"})
            assert status == 200 and "error" not in data, (status, data)
            lint_ms.append(ms)
            status, data, ms = call_tool(
                args.port, token, "query_lore",
                {"pack_id": "scale", "text": f"热键{(i * 131) % args.entries:04d}", "max_hops": 2},
            )
            assert status == 200 and "error" not in data, (status, data)
            query_ms.append(ms)
        print(f"lint_worldbook: p50={pct(lint_ms,0.5):.1f} p95={pct(lint_ms,0.95):.1f} max={max(lint_ms):.1f} ms")
        print(f"query_lore:     p50={pct(query_ms,0.5):.1f} p95={pct(query_ms,0.95):.1f} max={max(query_ms):.1f} ms")

        audit_path = os.path.join(workspace, "audit", "audit.jsonl")
        before_lines = sum(1 for _ in open(audit_path, encoding="utf-8")) if os.path.exists(audit_path) else 0

        def worker(n):
            idx = n % 4
            if idx == 0:
                return call_tool(args.port, token, "lint_worldbook", {"pack_id": "scale"})
            if idx == 1:
                return call_tool(args.port, token, "query_lore",
                                 {"pack_id": "scale", "text": f"热键{(n * 37) % args.entries:04d}"})
            if idx == 2:
                return call_tool(args.port, token, "audit_tail", {"limit": 20})
            return post(args.port, token, {"jsonrpc": "2.0", "id": n, "method": "resources/read",
                                           "params": {"uri": "weilan://spec/card-formats"}})

        t0 = time.perf_counter()
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.concurrency) as pool:
            results = list(pool.map(worker, range(args.requests)))
        elapsed = time.perf_counter() - t0
        bad = [r for r in results if r[0] != 200 or "error" in r[1]]
        assert not bad, f"并发请求失败：{bad[:2]}"
        after_lines = sum(1 for _ in open(audit_path, encoding="utf-8")) if os.path.exists(audit_path) else 0
        # 审计每行必须是合法 JSON（并发追加无交错/损坏）。
        for line in open(audit_path, encoding="utf-8"):
            json.loads(line)
        audit_delta = after_lines - before_lines
        rss_mb = None
        if os.name == "nt":
            try:
                out = subprocess.check_output(
                    ["tasklist", "/FI", f"PID eq {proc.pid}", "/FO", "CSV", "/NH"],
                    stderr=subprocess.DEVNULL,
                ).decode("gbk", errors="ignore")
                parts = [p.strip('"') for p in out.strip().splitlines()[0].split('","')]
                mem = parts[-1].replace(" K", "").replace(",", "").replace(".", "").strip()
                if mem.isdigit():
                    rss_mb = round(int(mem) / 1024.0, 1)
            except Exception:
                pass
        print(f"concurrent requests={args.requests} concurrency={args.concurrency} "
              f"ok={len(results)} elapsed={elapsed:.2f}s qps={len(results)/elapsed:.1f} rss_mb={rss_mb}")
        print(f"audit lines: before={before_lines} after={after_lines} delta={audit_delta} valid_jsonl=true")
        summary = {
            "entries": args.entries,
            "lint_p50_ms": round(pct(lint_ms, 0.5), 1),
            "lint_p95_ms": round(pct(lint_ms, 0.95), 1),
            "lint_max_ms": round(max(lint_ms), 1),
            "query_p50_ms": round(pct(query_ms, 0.5), 1),
            "query_p95_ms": round(pct(query_ms, 0.95), 1),
            "query_max_ms": round(max(query_ms), 1),
            "concurrency": args.concurrency,
            "http_requests": args.requests,
            "elapsed_s": round(elapsed, 2),
            "qps": round(len(results) / elapsed, 1),
            "audit_lines_before": before_lines,
            "audit_lines_after": after_lines,
            "audit_delta": audit_delta,
            "rss_mb": rss_mb,
            "all_ok": True,
        }
        if args.report:
            with open(args.report, "w", encoding="utf-8") as fh:
                json.dump(summary, fh, ensure_ascii=False, indent=2)
        print("SCALE_BENCH_OK")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    main()
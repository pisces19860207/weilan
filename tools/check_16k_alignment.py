#!/usr/bin/env python3
# -*- coding: utf-8 -*-
# Copyright (C) 2026 小信多多 (xinxiaoduoduo). All rights reserved.
# 本文件属于微澜（Weilan / ZG Kernel）第一方代码；未经项目所有者事先书面许可，不得复制、修改、再分发或商用。详见根目录 LICENSE。
"""微澜 16KB 页对齐门禁（纯 Python 标准库）。

Android 15+ 的 16KB 页设备要求 APK 内每个会被 loadLibrary 的 .so：
  1. 每个 PT_LOAD 段的 p_align >= 0x4000（16KB），且是 0x4000 的整数倍；
  2. 每个 PT_LOAD 段的 p_offset 与 p_vaddr 对 0x4000 同余。

只检查 ELF 结构，不解压 APK 到磁盘；退出码：0 通过、1 发现违例、2 输入/环境错误。

用法：
  python tools/check_16k_alignment.py --selftest
  python tools/check_16k_alignment.py --artifact 'app/build/outputs/apk/debug/*.apk'
  python tools/check_16k_alignment.py --so app/build/generated/jniLibs/arm64-v8a/libworld_ffi.so
  python tools/check_16k_alignment.py            # 默认扫描 generated jniLibs
"""
from __future__ import annotations

import argparse
import glob
import struct
import sys
import tempfile
import zipfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAGE_16K = 0x4000
ELF_MAGIC = b"\x7fELF"
PT_LOAD = 1


class InputError(Exception):
    """输入文件缺失、不是 APK/ZIP 或读不出 ELF。"""


@dataclass(frozen=True)
class LoadSegment:
    p_align: int
    p_offset: int
    p_vaddr: int


def parse_pt_load(data: bytes, label: str) -> list[LoadSegment]:
    """解析 ELF32/ELF64（大端/小端）的全部 PT_LOAD 程序头。"""
    if len(data) < 16 or data[:4] != ELF_MAGIC:
        raise InputError(f"{label}: 不是 ELF（魔数不符）")
    ei_class = data[4]
    ei_data = data[5]
    if ei_class not in (1, 2):
        raise InputError(f"{label}: 不支持的 ELF class={ei_class}")
    if ei_data not in (1, 2):
        raise InputError(f"{label}: 不支持的 ELF data encoding={ei_data}")
    endian = "<" if ei_data == 1 else ">"

    if ei_class == 1:
        if len(data) < 52:
            raise InputError(f"{label}: ELF32 头被截断")
        e_phoff = struct.unpack_from(endian + "I", data, 28)[0]
        e_phentsize = struct.unpack_from(endian + "H", data, 42)[0]
        e_phnum = struct.unpack_from(endian + "H", data, 44)[0]
        p_offset_off, p_vaddr_off, p_align_off, align_fmt = 4, 8, 28, "I"
    else:
        if len(data) < 64:
            raise InputError(f"{label}: ELF64 头被截断")
        e_phoff = struct.unpack_from(endian + "Q", data, 32)[0]
        e_phentsize = struct.unpack_from(endian + "H", data, 54)[0]
        e_phnum = struct.unpack_from(endian + "H", data, 56)[0]
        p_offset_off, p_vaddr_off, p_align_off, align_fmt = 8, 16, 48, "Q"

    if e_phnum == 0:
        raise InputError(f"{label}: 没有程序头")
    if e_phentsize < p_align_off + struct.calcsize(align_fmt):
        raise InputError(f"{label}: e_phentsize={e_phentsize} 太小")
    if e_phoff + e_phnum * e_phentsize > len(data):
        raise InputError(f"{label}: 程序头越过文件末尾")

    segments: list[LoadSegment] = []
    offset_fmt = "I" if ei_class == 1 else "Q"
    vaddr_fmt = "I" if ei_class == 1 else "Q"
    for index in range(e_phnum):
        ph = e_phoff + index * e_phentsize
        p_type = struct.unpack_from(endian + "I", data, ph)[0]
        if p_type != PT_LOAD:
            continue
        p_offset = struct.unpack_from(endian + offset_fmt, data, ph + p_offset_off)[0]
        p_vaddr = struct.unpack_from(endian + vaddr_fmt, data, ph + p_vaddr_off)[0]
        p_align = struct.unpack_from(endian + align_fmt, data, ph + p_align_off)[0]
        segments.append(LoadSegment(p_align=p_align, p_offset=p_offset, p_vaddr=p_vaddr))
    if not segments:
        raise InputError(f"{label}: 没有 PT_LOAD 段")
    return segments


def check_so_bytes(label: str, data: bytes) -> list[str]:
    """返回该 .so 的 16KB 对齐错误列表；空列表即通过。"""
    try:
        segments = parse_pt_load(data, label)
    except InputError as exc:
        return [str(exc)]

    errors: list[str] = []
    for index, seg in enumerate(segments):
        if seg.p_align < PAGE_16K:
            errors.append(
                f"{label}: PT_LOAD[{index}] p_align=0x{seg.p_align:x}（{seg.p_align}）"
                f" < 0x4000 —— 16KB 页设备上 loadLibrary 会失败"
            )
        elif seg.p_align % PAGE_16K != 0:
            errors.append(
                f"{label}: PT_LOAD[{index}] p_align=0x{seg.p_align:x}（{seg.p_align}）"
                " 不是 0x4000 的整数倍"
            )
        if (seg.p_offset - seg.p_vaddr) % PAGE_16K != 0:
            errors.append(
                f"{label}: PT_LOAD[{index}] p_offset=0x{seg.p_offset:x} 与 "
                f"p_vaddr=0x{seg.p_vaddr:x} 对 0x4000 不同余"
            )
    if not errors:
        aligns = "、".join(f"0x{s.p_align:x}" for s in segments)
        print(f"[ OK ] {label}: {len(segments)} 个 PT_LOAD，p_align = {aligns}")
    return errors


def check_so_file(path: Path) -> list[str]:
    if not path.is_file():
        raise InputError(f"找不到 .so：{path}")
    return check_so_bytes(str(path.relative_to(ROOT)) if path.is_relative_to(ROOT) else str(path), path.read_bytes())


def check_artifact(path: Path) -> tuple[int, list[str]]:
    """检查 APK/AAR 内所有 lib/**/*.so；返回（已检查数量，错误列表）。"""
    if not path.is_file():
        raise InputError(f"找不到产物：{path}")
    if not zipfile.is_zipfile(path):
        raise InputError(f"不是 APK/AAR（ZIP）文件：{path}")
    checked = 0
    errors: list[str] = []
    with zipfile.ZipFile(path) as archive:
        names = sorted(
            name for name in archive.namelist()
            if name.startswith("lib/") and name.endswith(".so") and not name.endswith("/")
        )
        if not names:
            raise InputError(f"{path}: 包内没有任何 lib/**/*.so —— 门禁失去意义")
        for name in names:
            checked += 1
            errors.extend(check_so_bytes(f"{path.name}!{name}", archive.read(name)))
    return checked, errors


def check_default_dir() -> tuple[int, list[str]]:
    """默认扫描 Gradle 生成目录与源码 jniLibs 目录中的 .so。"""
    candidates = [
        ROOT / "app" / "build" / "generated" / "jniLibs",
        ROOT / "app" / "src" / "main" / "jniLibs",
    ]
    files: list[Path] = []
    for directory in candidates:
        if directory.is_dir():
            files.extend(sorted(directory.rglob("*.so")))
    if not files:
        raise InputError(
            "没有找到 .so：先构建 Android 工程（./gradlew assembleDebug），"
            "或改用 --artifact / --so 指定文件"
        )
    errors: list[str] = []
    for path in files:
        errors.extend(check_so_file(path))
    return len(files), errors


def make_elf64(segments: list[tuple[int, int, int]]) -> bytes:
    """自证夹具：最小 ELF64，只需程序头可被解析。"""
    phoff = 64
    phentsize = 56
    total = phoff + len(segments) * phentsize
    data = bytearray(total)
    data[0:4] = ELF_MAGIC
    data[4] = 2  # ELFCLASS64
    data[5] = 1  # little-endian
    data[6] = 1
    struct.pack_into("<H", data, 16, 3)  # ET_DYN
    struct.pack_into("<I", data, 20, 1)
    struct.pack_into("<Q", data, 32, phoff)
    struct.pack_into("<H", data, 52, 64)
    struct.pack_into("<H", data, 54, phentsize)
    struct.pack_into("<H", data, 56, len(segments))
    for index, (align, offset, vaddr) in enumerate(segments):
        ph = phoff + index * phentsize
        struct.pack_into("<I", data, ph, PT_LOAD)
        struct.pack_into("<I", data, ph + 4, 5)  # R+X
        struct.pack_into("<Q", data, ph + 8, offset)
        struct.pack_into("<Q", data, ph + 16, vaddr)
        struct.pack_into("<Q", data, ph + 32, max(1, total - offset))
        struct.pack_into("<Q", data, ph + 40, max(1, total - vaddr))
        struct.pack_into("<Q", data, ph + 48, align)
    return bytes(data)


def selftest() -> int:
    """先证明判据会红、再证明会绿，防止门禁本身空转。"""
    good = make_elf64([(PAGE_16K, 0, 0), (PAGE_16K, 0x4000, 0x4000)])
    assert check_so_bytes("good.so", good) == []

    bad_align = make_elf64([(0x1000, 0, 0)])
    errs = check_so_bytes("bad-align.so", bad_align)
    assert any("p_align=0x1000" in e for e in errs), errs

    bad_congruence = make_elf64([(PAGE_16K, 0x1000, 0x2000)])
    errs = check_so_bytes("bad-congruence.so", bad_congruence)
    assert any("不同余" in e for e in errs), errs

    with tempfile.TemporaryDirectory(prefix="weilan-16k-selftest-") as tmp:
        good_zip = Path(tmp) / "good.apk"
        bad_zip = Path(tmp) / "bad.apk"
        empty_zip = Path(tmp) / "empty.apk"
        with zipfile.ZipFile(good_zip, "w") as zf:
            zf.writestr("lib/arm64-v8a/libgood.so", good)
        with zipfile.ZipFile(bad_zip, "w") as zf:
            zf.writestr("lib/arm64-v8a/libbad.so", bad_align)
        with zipfile.ZipFile(empty_zip, "w") as zf:
            zf.writestr("AndroidManifest.xml", b"x")

        checked, errs = check_artifact(good_zip)
        assert checked == 1 and errs == [], errs
        checked, errs = check_artifact(bad_zip)
        assert checked == 1 and len(errs) == 1 and "lib/arm64-v8a/libbad.so" in errs[0], errs
        try:
            check_artifact(empty_zip)
        except InputError:
            pass
        else:
            raise AssertionError("空 .so 包必须报错，不能静默通过")

    print("[自证通过] 16KB 正例判绿 / 4KB 判红 / 同余违例判红 / 空包判错")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="微澜 16KB 页对齐门禁")
    parser.add_argument("--selftest", action="store_true", help="先跑合成正负例自检")
    parser.add_argument("--artifact", action="append", default=[], help="APK/AAR 路径或 glob（可多次）")
    parser.add_argument("--so", action="append", default=[], help="直接检查的 .so 路径（可多次）")
    args = parser.parse_args()

    if args.selftest:
        try:
            selftest()
        except Exception as exc:  # noqa: BLE001
            print(f"[FAIL] 自证失败：{exc}")
            return 1
        if not args.artifact and not args.so:
            return 0

    if not args.artifact and not args.so:
        try:
            checked, errors = check_default_dir()
        except InputError as exc:
            print(f"[ERROR] {exc}")
            return 2
    else:
        checked = 0
        errors = []
        if args.so:
            for raw in args.so:
                path = Path(raw)
                if not path.is_absolute():
                    path = ROOT / path
                try:
                    errors.extend(check_so_file(path))
                    checked += 1
                except InputError as exc:
                    print(f"[ERROR] {exc}")
                    return 2
        for pattern in args.artifact:
            paths = sorted(Path(p) for p in glob.glob(pattern, recursive=True))
            if not paths:
                print(f"[ERROR] --artifact 没有匹配到文件：{pattern}")
                return 2
            for path in paths:
                try:
                    count, errs = check_artifact(path)
                except InputError as exc:
                    print(f"[ERROR] {exc}")
                    return 2
                checked += count
                errors.extend(errs)

    if errors:
        print(f"\n[FAIL] 16KB 页对齐门禁发现 {len(errors)} 项违例：")
        for error in errors:
            print("  - " + error)
        return 1
    if checked == 0:
        print("[ERROR] 没有检查任何 .so（拒绝空绿）")
        return 2
    print(f"\n[通过] {checked} 个 .so 的每个 PT_LOAD 均满足 16KB 页对齐与偏移同余")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:  # noqa: BLE001
        print(f"[ERROR] check_16k_alignment 异常：{exc}")
        raise SystemExit(2)

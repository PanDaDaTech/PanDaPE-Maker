#!/usr/bin/env python3
"""Audit a built PanDaPE-Maker.exe for Windows 7 SP1 loader compatibility.

Checks three things and exits non-zero if any of them fail:

1. PE Machine matches the expected architecture (0x8664 for x64, 0x14c for x86).
2. Optional header declares OS version 6.1, Subsystem version 6.1 and GUI
   subsystem (2). The stamping step in CI runs before this one.
3. Static imports contain none of the Win8+ entry points / DLL names that
   YY-Thunks is supposed to absorb. If YY-Thunks' `.obj` loses link order to an
   import library (e.g. `user32.lib` claiming `__imp_GetPointerType`), those
   imports show up in the IAT and Windows 7 refuses to start the process — this
   turns that silent packaging bug into a CI failure.
"""

import argparse
import struct
import sys
from pathlib import Path

# Functions introduced after Windows 7 (or resolved via Win8+ API sets) that
# must never appear in our static import table when YY-Thunks is linked.
FORBIDDEN_FUNCTIONS = {
    "GetPointerType",
    "GetPointerInfo",
    "GetPointerInfoHistory",
    "GetPointerPenInfo",
    "GetPointerTouchInfo",
    "GetPointerFrameTouchInfo",
    "GetPointerFrameTouchInfoHistory",
    "SkipPointerFrameMessages",
    "RegisterPointerDeviceNotifications",
    "InitializeTouchInjection",
    "InjectTouchInput",
    "WaitOnAddress",
    "WakeByAddressAll",
    "WakeByAddressSingle",
    "ProcessPrng",
    "SetProcessDpiAwarenessContext",
    "GetDpiForWindow",
    "GetDpiForSystem",
    "AdjustWindowRectExForDpi",
    "GetSystemMetricsForDpi",
    "GetDpiScaleFactor",
}

# DLL names Windows 7 does not ship (API-set names absorbed by YY-Thunks).
FORBIDDEN_DLLS = {
    "api-ms-win-core-synch-l1-2-0.dll",
    "bcryptprimitives.dll",
}


def u16(buf: bytes, off: int) -> int:
    return struct.unpack_from("<H", buf, off)[0]


def u32(buf: bytes, off: int) -> int:
    return struct.unpack_from("<I", buf, off)[0]


def read_cstr(buf: bytes, off: int) -> str:
    end = buf.index(b"\0", off)
    return buf[off:end].decode("ascii", errors="replace")


def imports_of(buf: bytes) -> dict[str, list[str]]:
    if buf[:2] != b"MZ":
        raise SystemExit("not an MZ executable")
    pe = u32(buf, 0x3C)
    nsec = u16(buf, pe + 6)
    opt_size = u16(buf, pe + 20)
    opt = pe + 24
    magic = u16(buf, opt)
    is_pe32_plus = magic == 0x20B

    dd_base = opt + (112 if is_pe32_plus else 96)
    imp_rva, imp_size = struct.unpack_from("<II", buf, dd_base + 8)
    if imp_rva == 0 or imp_size == 0:
        raise SystemExit("executable has no import directory")

    sections = []
    sec_off = opt + opt_size
    for i in range(nsec):
        o = sec_off + i * 40
        vsz, va, rsz, rptr = struct.unpack_from("<IIII", buf, o + 8)
        sections.append((va, max(vsz, rsz), rptr))

    def rva_to_off(rva: int) -> int:
        for va, span, rptr in sections:
            if va <= rva < va + span:
                return rptr + (rva - va)
        raise SystemExit(f"RVA {rva:#x} not covered by any section")

    thunk_size = 8 if is_pe32_plus else 4
    ord_flag = 1 << 63 if is_pe32_plus else 1 << 31

    result: dict[str, list[str]] = {}
    off = rva_to_off(imp_rva)
    while True:
        oft, _ts, _fc, name_rva, ft = struct.unpack_from("<IIIII", buf, off)
        if name_rva == 0:
            break
        dll = read_cstr(buf, rva_to_off(name_rva))
        t_off = rva_to_off(oft if oft else ft)
        names: list[str] = []
        while True:
            if thunk_size == 8:
                val = struct.unpack_from("<Q", buf, t_off)[0]
            else:
                val = u32(buf, t_off)
            t_off += thunk_size
            if val == 0:
                break
            if val & ord_flag:
                names.append(f"ord:{val & 0xFFFF}")
            else:
                hint_name = rva_to_off(val & 0x7FFFFFFF)
                names.append(read_cstr(buf, hint_name + 2))
        result[dll] = names
        off += 20
    return result


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("--expect-machine", type=lambda s: int(s, 0), default=None)
    args = parser.parse_args()

    buf = args.exe.read_bytes()
    pe = u32(buf, 0x3C)
    opt = pe + 24
    machine = u16(buf, pe + 4)
    os_major = u16(buf, opt + 40)
    os_minor = u16(buf, opt + 42)
    sub_major = u16(buf, opt + 48)
    sub_minor = u16(buf, opt + 50)
    subsys = u16(buf, opt + 68)

    print(
        f"exe: {args.exe.name}, machine={machine:#x}, "
        f"OS {os_major}.{os_minor}, SubsystemVersion {sub_major}.{sub_minor}, Subsystem {subsys}"
    )

    errors: list[str] = []
    if args.expect_machine is not None and machine != args.expect_machine:
        errors.append(f"expected machine {args.expect_machine:#x}, got {machine:#x}")
    if (os_major, os_minor) != (6, 1) or (sub_major, sub_minor) != (6, 1) or subsys != 2:
        errors.append("expected OS 6.1, SubsystemVersion 6.1, GUI subsystem (2)")

    table = imports_of(buf)
    bad_dlls: list[str] = []
    bad_funcs: list[str] = []
    for dll, names in sorted(table.items(), key=lambda kv: kv[0].lower()):
        low = dll.lower()
        if low in FORBIDDEN_DLLS or (low.startswith("api-ms-win-") and not low.startswith("api-ms-win-crt-")):
            bad_dlls.append(dll)
        for name in names:
            if name in FORBIDDEN_FUNCTIONS:
                bad_funcs.append(f"{name} (from {dll})")

    print(f"imported DLLs ({len(table)}): {', '.join(sorted(table, key=str.lower))}")
    if bad_dlls:
        errors.append(f"Win7-incompatible DLL imports present: {', '.join(bad_dlls)}")
    if bad_funcs:
        errors.append(f"Win8+ function imports present (YY-Thunks did not win link order): {', '.join(bad_funcs)}")

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1
    print("Win7 import audit passed.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

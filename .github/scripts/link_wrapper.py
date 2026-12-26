#!/usr/bin/env python3
"""MSVC link.exe wrapper that puts YY-Thunks ahead of every import library.

MSVC link.exe binds `__imp_*` slots to the first library that resolves them.
Cargo emits `rustc-link-lib` items after dependency import libraries (user32.lib,
API-set libs, bcryptprimitives), so YY-Thunks' `__imp_GetPointerType`,
`__imp_WaitOnAddress` and `__imp_ProcessPrng` lost to the system IAT entries.

Usage (via CARGO_TARGET_<TRIPLE>_LINKER pointing at a .cmd shim):
    python link_wrapper.py <path-to-real-link.exe> <rustc link args...>

The shim object named by YY_THUNKS_OBJ is removed from wherever Cargo placed it
and inserted as the very first argument after link.exe. It is never duplicated.
"""

import os
import subprocess
import sys


def norm(path: str) -> str:
    return os.path.normcase(os.path.normpath(path.replace("/", "\\")))


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write("link_wrapper.py: missing real link.exe argument\n")
        return 2

    real_link = sys.argv[1]
    args = sys.argv[2:]
    obj = os.environ.get("YY_THUNKS_OBJ", "").strip()

    cmd = [real_link]
    if obj:
        target = norm(obj)
        rest = [a for a in args if norm(a.strip('"')) != target]
        cmd.append(obj)
        cmd.extend(rest)
    else:
        cmd.extend(args)

    log_path = os.environ.get("PANDAPE_LINK_ARGV_LOG", "").strip()
    if log_path:
        try:
            with open(log_path, "w", encoding="utf-8") as handle:
                handle.write("\n".join(cmd) + "\n")
        except OSError as exc:
            sys.stderr.write(f"link_wrapper.py: could not write argv log: {exc}\n")

    proc = subprocess.run(cmd)
    return proc.returncode


if __name__ == "__main__":
    sys.exit(main())

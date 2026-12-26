#!/usr/bin/env python3
"""Subset the embedded UI font to the characters the program actually uses.

Scans every `.rs` file under `crates/` for non-ASCII characters (UI strings),
always keeps printable ASCII and common Chinese punctuation, and rebuilds
`crates/pandape-maker-gui/assets/MiSans-Medium.ttf` with only those glyphs.
Characters missing from the embedded subset fall back to system fonts (CPUI
fontdb fallback), so user-typed labels never render as boxes.

When new UI text introduces characters that are not yet in the subset, re-run
this script against the full MiSans font:

    pip install fonttools
    python scripts/subset_font.py                     # pulls full font from git ref below
    python scripts/subset_font.py --source full.ttf   # or use a local full TTF
    python scripts/subset_font.py --git-ref <commit>  # or another git revision

`f04aeed` is the last commit before subsetting that still tracked the full
MiSans-Medium.ttf (~7.8 MB, 29758 glyphs).
"""

from __future__ import annotations

import argparse
import subprocess
import tempfile
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1]
FONT_PATH = ROOT / "crates" / "pandape-maker-gui" / "assets" / "MiSans-Medium.ttf"
FONT_REL = "crates/pandape-maker-gui/assets/MiSans-Medium.ttf"
DEFAULT_GIT_REF = "f04aeed"

EXTRA_CHARS = "，。；：？！（）【】《》「」『』、—…·￥～"


def collect_unicodes() -> set[int]:
    codes = set(range(0x20, 0x7F))
    codes.update(ord(ch) for ch in EXTRA_CHARS)
    for path in (ROOT / "crates").rglob("*.rs"):
        for ch in path.read_text(encoding="utf-8"):
            if ord(ch) > 0x7F and ch != "\uFEFF":
                codes.add(ord(ch))
    return codes


def load_full_font(args: argparse.Namespace) -> tuple[Path, tempfile.TemporaryDirectory | None]:
    if args.source:
        source = Path(args.source).resolve()
        if not source.is_file():
            raise SystemExit(f"--source font not found: {source}")
        return source, None

    proc = subprocess.run(
        ["git", "show", f"{args.git_ref}:{FONT_REL}"],
        cwd=ROOT,
        capture_output=True,
    )
    if proc.returncode != 0 or not proc.stdout:
        raise SystemExit(
            f"could not read full font from git ref {args.git_ref}:\n"
            f"{proc.stderr.decode('utf-8', 'replace')}\n"
            "Pass --source <full MiSans-Medium.ttf> instead."
        )
    tmp = tempfile.TemporaryDirectory()
    path = Path(tmp.name) / "MiSans-Medium-full.ttf"
    path.write_bytes(proc.stdout)
    return path, tmp


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", help="path to the full MiSans-Medium.ttf")
    parser.add_argument("--git-ref", default=DEFAULT_GIT_REF, help="git commit holding the full font")
    args = parser.parse_args()

    full_path, tmp = load_full_font(args)
    try:
        font = TTFont(full_path)
        before_glyphs = font["maxp"].numGlyphs
        before_size = full_path.stat().st_size

        unicodes = collect_unicodes()
        opts = Options()
        opts.layout_features = ["*"]
        opts.name_IDs = ["*"]
        opts.notdef_outline = True
        if "DSIG" in font:
            del font["DSIG"]

        subsetter = Subsetter(options=opts)
        subsetter.populate(unicodes=sorted(unicodes))
        subsetter.subset(font)

        font.save(FONT_PATH)

        # Verify every non-ASCII source character is covered by the result.
        check = TTFont(FONT_PATH)
        cmap = check.getBestCmap() or {}
        missing = [c for c in unicodes if c > 0x7F and c not in cmap]
        if missing:
            raise SystemExit(f"subset is missing required characters: {[hex(c) for c in missing]}")

        after_size = FONT_PATH.stat().st_size
        print(
            f"glyphs: {before_glyphs} -> {check['maxp'].numGlyphs}, "
            f"size: {before_size} -> {after_size} bytes ({after_size / 1024:.0f} KiB)"
        )
    finally:
        if tmp is not None:
            tmp.cleanup()


if __name__ == "__main__":
    main()

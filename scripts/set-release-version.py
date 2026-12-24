#!/usr/bin/env python3
"""Stamp Cargo metadata from a release tag; dependency versions stay untouched."""

import re
import sys
from pathlib import Path


def stamp(root: Path, tag: str) -> str:
    if not re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", tag):
        raise ValueError("release tags must have the form vMAJOR.MINOR.PATCH")
    version = tag[1:]
    if any(int(part) > 2**32 - 1 for part in version.split(".")):
        raise ValueError("release version components must fit in u32 (used by the updater)")

    # Prepare both edits before writing either file. Only the root package changes,
    # so cargo test/build --locked still enforce the dependency lockfile.
    edits = []
    for name, section in (("Cargo.toml", "[package]"), ("Cargo.lock", "[[package]]")):
        path = root / name
        text = path.read_text()
        pattern = re.escape(section) + r'\nname = "mx-driver"\nversion = "[^"\n]+"'
        replacement = f'{section}\nname = "mx-driver"\nversion = "{version}"'
        updated, count = re.subn(pattern, lambda _: replacement, text)
        if count != 1:
            raise ValueError(f"expected exactly one mx-driver package version in {name}")
        edits.append((path, updated))
    for path, updated in edits:
        path.write_text(updated)
    return version


if __name__ == "__main__":
    try:
        if len(sys.argv) != 2:
            raise ValueError("usage: set-release-version.py vMAJOR.MINOR.PATCH")
        version = stamp(Path(__file__).resolve().parent.parent, sys.argv[1])
        print(f"Release version: {version}")
    except ValueError as error:
        sys.exit(str(error))

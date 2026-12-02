#!/usr/bin/env python3
"""Pin creation qualification producers to a checkout with the v2/v4 contracts."""
import argparse
import json
from pathlib import Path
import re
import subprocess

from platform_pin import LOCK, platform_pin


def update(root: Path, platform: Path) -> str:
    revision = subprocess.check_output(["git", "-C", str(platform), "rev-parse", "HEAD"], text=True).strip()
    for directory, version in (("character-create-v2", 2), ("character-bootstrap-intent-v4", 4)):
        fixtures = platform / "docs/contracts/fixtures" / directory
        if not fixtures.is_dir():
            raise ValueError(f"missing producer fixtures: {directory}")
        if not any(json.loads(path.read_text()).get("contract_version") == version for path in fixtures.glob("*.json")):
            raise ValueError(f"missing current producer version: {directory}")
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("Platform checkout must have a full commit SHA")
    current = platform_pin(root)
    lock = root / LOCK
    original = lock.read_text()
    updated, count = re.subn(rf'("platform_commit": "){current}(")', rf'\g<1>{revision}\2', original)
    if count != 1:
        raise ValueError("expected one qualification Platform pin")
    lock.write_text(updated)
    return revision


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", type=Path)
    args = parser.parse_args()
    print(update(Path(__file__).resolve().parents[3], args.platform.resolve()))

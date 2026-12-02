#!/usr/bin/env python3
"""Read the shared Platform checkout pin for Game qualification."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
LOCK = Path("docs/contracts/CROSS_REPOSITORY_CONTRACT_LOCK.json")


def platform_pin(root=ROOT):
    pin = json.loads((root / LOCK).read_text())["qualification"]["platform_commit"]
    if not isinstance(pin, str) or not re.fullmatch(r"[0-9a-f]{40}", pin):
        raise ValueError("qualification Platform pin must be a full commit SHA")
    return pin


if __name__ == "__main__":
    print(platform_pin())

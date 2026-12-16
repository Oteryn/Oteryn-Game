#!/usr/bin/env python3
"""Compile the authored world-change definitions into the runtime catalogue."""

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "tools/content-schema/native-gameplay/world-change-runtime.json"
OUTPUT = ROOT / "content/encounters/world-changes/runtime.json"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()

    definitions = json.loads(SOURCE.read_text())
    keys = [definition["key"] for definition in definitions]
    if len(set(keys)) != len(keys):
        parser.exit(1, "Duplicate world-change key\n")
    document = {"schema": 1, "changes": sorted(definitions, key=lambda entry: entry["key"])}
    encoded = json.dumps(document, indent=2) + "\n"
    if args.check:
        if OUTPUT.read_text() != encoded:
            parser.exit(1, "Regenerate the world-change runtime catalogue\n")
    else:
        OUTPUT.write_text(encoded)


if __name__ == "__main__":
    main()

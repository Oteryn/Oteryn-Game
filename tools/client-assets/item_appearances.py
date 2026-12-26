"""Wrap the captured Global client Appearance rows as repeated object field 1."""

import argparse
import json
from pathlib import Path

from import_assets import fields

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "docs/reference/content-prep/client-items-20261225/appearances.json"
OUTPUT = ROOT / "content/assets/files/item-appearances-20261225.dat"


def encode(items):
    if len(items) != 73:
        raise ValueError("expected 73 captured items")
    result = bytearray()
    for key, row in items.items():
        raw = bytes.fromhex(row["raw_hex"])
        if [value for tag, value in fields(raw) if tag == 1] != [int(key)]:
            raise ValueError(f"wrong appearance id for {key}")
        # Appearances.object, length-delimited (crates/client-assets/src/appearance.rs:22).
        result.append(0x0A)
        size = len(raw)
        while size >= 128:
            result.append(128 | (size & 127))
            size >>= 7
        result.append(size)
        result.extend(raw)
    return bytes(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    data = encode(json.loads(SOURCE.read_bytes())["items"])
    if args.check:
        if not OUTPUT.is_file() or OUTPUT.read_bytes() != data:
            raise SystemExit(f"missing or stale {OUTPUT}")
    else:
        OUTPUT.write_bytes(data)


if __name__ == "__main__":
    main()

"""Wrap the captured Global client Appearance rows as repeated object field 1."""

import argparse
import io
import json
import re
import tarfile
from pathlib import Path

from import_assets import digest, fields

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "docs/reference/content-prep/client-items-20261225/appearances.json"
ASSETS = ROOT / "content/assets/files"
OUTPUT = ASSETS / "item-appearances-20261225.dat"
CATALOG = ASSETS / "catalog-item-supplement-20261225.json"
MANIFEST = (
    ROOT / "imports/official/client-assets/15.30/item-supplement-20261225.manifest.json"
)
WORLD = ROOT / "crates/client-assets/src/world.rs"
# Maintainer's 2026-12-25 client catalogue, sheets shipped in 501037991.
SHEETS = (
    ("49567da7", 246622, 246765),
    ("e53a1197", 246766, 246909),
    ("beede38b", 246910, 247053),
    ("9541cdf9", 247054, 247177),
)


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


def inventory(files):
    """Hash a reproducible USTAR snapshot, sorted by basename with zero timestamps."""
    archive = io.BytesIO()
    rows = []
    with tarfile.open(fileobj=archive, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        for name, data in sorted(files.items()):
            info = tarfile.TarInfo(name)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
            rows.append({"name": name, "bytes": len(data), "sha256": digest(data)})
    return {
        "schema": "OTERYN_CLIENT_ASSET_MANIFEST/v1",
        "source": "Maintainer's own current Tibia client, captured 2026-12-25. Reproducible USTAR supplement.",
        "archive_sha256": digest(archive.getvalue()),
        "file_count": len(rows),
        "total_bytes": sum(row["bytes"] for row in rows),
        "files": rows,
    }


def generate(*, check):
    data = encode(json.loads(SOURCE.read_bytes())["items"])
    files = {OUTPUT.name: data}
    rows = [{"type": "item-appearances", "file": OUTPUT.name}]
    for prefix, first, last in SHEETS:
        (sheet,) = ASSETS.glob(f"sprites-{prefix}*.bmp.lzma")
        files[sheet.name] = sheet.read_bytes()
        rows.append(
            {
                "type": "sprite",
                "file": sheet.name,
                "spritetype": 0,
                "firstspriteid": first,
                "lastspriteid": last,
                "area": 0,
            }
        )
    catalog = (json.dumps(rows, indent=2) + "\n").encode()
    files[CATALOG.name] = catalog
    manifest = (
        json.dumps(inventory(files), sort_keys=True, separators=(",", ":")) + "\n"
    ).encode()
    source = WORLD.read_text(encoding="utf-8")
    updated, count = re.subn(
        r'(pub const ITEM_SUPPLEMENT_SHA256: &str =\s*")[0-9a-f]*(";)',
        lambda m: m[1] + digest(manifest) + m[2],
        source,
    )
    if count != 1:
        raise ValueError("expected one Rust item supplement pin")
    for path, content in [(OUTPUT, data), (CATALOG, catalog), (MANIFEST, manifest)]:
        if check:
            if not path.is_file() or path.read_bytes() != content:
                raise ValueError(f"missing or stale {path}")
        else:
            path.write_bytes(content)
    if source != updated:
        if check:
            raise ValueError("stale ITEM_SUPPLEMENT_SHA256")
        WORLD.write_text(updated, encoding="utf-8")
    return set(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    generate(check=args.check)


if __name__ == "__main__":
    main()

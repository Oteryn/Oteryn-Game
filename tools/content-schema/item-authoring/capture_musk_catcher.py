"""Reproduce the source-only Musk Catcher receipt from digest-pinned client files."""

import argparse
import hashlib
import json
from pathlib import Path

from engine_items import decode_appearance_object, protobuf_fields

ROOT = Path(__file__).resolve().parent
RECEIPT = ROOT / "samples/musk-catcher-15-40.json"
PINNED_ASSETS = ROOT.parents[2] / "content/assets/files"
OBJECT_ID = 54769
LIVE_SPRITE_ID = 215646
SHEET = (
    "sprites-aff68131badca9bd77ad43bbc643cd0cce7b19f5b6881ebdcfb1d0b25ebb35a0.bmp.lzma"
)
LIVE_APPEARANCES_SHA = (
    "815cd7ca51193520cb314adf83e54e0d26c54440b165192292fafe5121e8eabf"
)
PINNED_APPEARANCES_SHA = (
    "2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2"
)
LIVE_CATALOG_SHA = "4fefd181f9a30d19aa1811cfd1697aba5a1663b19bea1078955e60c7713c05bc"
PINNED_CATALOG_SHA = "4921ef60464a0baea0aa25e02c5c7843a42196767951c453400e81a67cc3b424"


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def read_verified(assets, filename, expected_sha):
    raw = (assets / filename).read_bytes()
    if sha256(raw) != expected_sha:
        raise ValueError(f"{filename} digest does not match the capture")
    return raw, {"file": filename, "bytes": len(raw), "sha256": expected_sha}


def read_appearances(assets, digest):
    raw, receipt = read_verified(assets, f"appearances-{digest}.dat", digest)
    return (
        (
            (record, decode_appearance_object(record))
            for family, record in protobuf_fields(raw)
            if family == 1
        ),
        receipt,
    )


def read_catalog(assets, digest):
    raw, receipt = read_verified(assets, "catalog-content.json", digest)
    [sheet] = [
        row
        for row in json.loads(raw)
        if row.get("type") == "sprite" and row.get("file") == SHEET
    ]
    return sheet, receipt


def capture_sprite(assets, sheet, sprite_id):
    first, last = sheet["firstspriteid"], sheet["lastspriteid"]
    if sheet["spritetype"] != 0 or not first <= sprite_id <= last <= first + 143:
        raise ValueError("expected a 32×32 sprite in the pinned sheet")
    raw = (assets / SHEET).read_bytes()
    slot = sprite_id - first
    return {
        "sprite_id": sprite_id,
        "sheet_file": SHEET,
        "sheet_bytes": len(raw),
        "sheet_sha256": sha256(raw),
        "range": [first, last],
        "sprite_type": 0,
        "slot": slot,
        "cell_xywh": [slot % 12 * 32, slot // 12 * 32, 32, 32],
    }


def inspect_live_assets(assets):
    appearances, source = read_appearances(assets, LIVE_APPEARANCES_SHA)
    [(raw, obj)] = [
        (raw, obj) for raw, obj in appearances if obj.get("name") == "musk catcher"
    ]
    if obj["id"] != OBJECT_ID:
        raise ValueError("unexpected Musk Catcher object identity")
    [frame] = obj["frame_groups"]
    if frame["sprite_ids"] != [LIVE_SPRITE_ID]:
        raise ValueError("unexpected Musk Catcher sprite")
    sheet, catalog = read_catalog(assets, LIVE_CATALOG_SHA)
    return {
        "build": "15.40.ba705a",
        "appearances": source,
        "catalog": catalog,
        "object": {
            "id": OBJECT_ID,
            "name": obj["name"],
            "record_sha256": sha256(raw),
            "flags": obj["flags"],
            "frame": frame,
        },
        "sprite": capture_sprite(assets, sheet, LIVE_SPRITE_ID),
    }


def inspect_pinned_assets(assets, live_sprite):
    sheet, catalog = read_catalog(assets, PINNED_CATALOG_SHA)
    sprite = capture_sprite(assets, sheet, sheet["firstspriteid"] + live_sprite["slot"])
    if sprite["sheet_sha256"] != live_sprite["sheet_sha256"]:
        raise ValueError("15.30 sprite sheet digest differs from the live sheet")
    appearances, source = read_appearances(assets, PINNED_APPEARANCES_SHA)
    present = False
    same_sprite = []
    for _, obj in appearances:
        present |= obj["id"] == OBJECT_ID
        if any(
            group["sprite_ids"] == [sprite["sprite_id"]]
            for group in obj["frame_groups"]
        ):
            same_sprite.append(obj["id"])
    return {
        "appearances": source,
        "catalog": catalog,
        "object_id_present": present,
        "appearance_ids_with_same_sprite": sorted(same_sprite),
        "sprite": sprite,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--live-assets", type=Path, help="read-only path to the installed 15.40 assets"
    )
    parser.add_argument("--pinned-assets", type=Path, default=PINNED_ASSETS)
    parser.add_argument(
        "--check", action="store_true", help="compare against the committed receipt"
    )
    args = parser.parse_args()
    if args.live_assets is None and not args.check:
        parser.error("--live-assets is required to produce a capture")
    expected = json.loads(RECEIPT.read_bytes()) if args.check else None
    live = (
        inspect_live_assets(args.live_assets) if args.live_assets else expected["live"]
    )
    receipt = {
        "schema": "OTERYN_MUSK_CATCHER_APPEARANCE_RECEIPT/v1",
        "authority": "SOURCE_OBSERVATION_ONLY",
        "live": live,
        "pinned_15_30": inspect_pinned_assets(args.pinned_assets, live["sprite"]),
    }
    if args.check:
        if receipt != expected:
            raise SystemExit("Musk Catcher receipt differs from the inspected inputs")
    else:
        print(json.dumps(receipt, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()

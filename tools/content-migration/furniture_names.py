"""SRX-1: display names for the existing closed Crystal furniture catalogue."""

import argparse
import hashlib
import json
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SHA = "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509"
FURNITURE = ROOT / "content/houses/furniture.json"


def load_catalogue():
    return json.loads(FURNITURE.read_bytes())


def output(xml, catalogue):
    raw = xml.read_bytes()
    if hashlib.sha256(raw).hexdigest() != SHA:
        raise ValueError("FURNITURE_XML_DIGEST")
    wanted = set()
    for low, high, target in catalogue["wrap_transforms"]:
        wanted.update(range(low, high + 1))
        wanted.add(target)
    for source, target in catalogue["construction_kits"]:
        wanted.update((source, target))
    names = {}
    for node in ET.fromstring(raw):
        low = int(node.get("id", node.get("fromid", "0")))
        high = int(node.get("id", node.get("toid", "0")))
        for item in wanted.intersection(range(low, high + 1)):
            names[item] = node.attrib["name"]
    # Existing wrap table references this absent donor target.
    if names.keys() != wanted - {35027}:
        raise ValueError("FURNITURE_NAME_MISSING")
    return [[item, names[item]] for item in sorted(names)]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--xml", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    catalogue = load_catalogue()
    expected = output(args.xml, catalogue)
    if args.check:
        if catalogue["names"] != expected:
            raise SystemExit("FURNITURE_NAMES_DRIFT")
    else:
        catalogue["names"] = expected
        tables = []
        for key, rows in catalogue.items():
            body = ",\n".join(
                "    " + json.dumps(row, ensure_ascii=False) for row in rows
            )
            tables.append(f'  "{key}": [\n{body}\n  ]')
        FURNITURE.write_text("{\n" + ",\n".join(tables) + "\n}\n", encoding="utf-8")

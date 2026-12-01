#!/usr/bin/env python3
"""Generate the Mummy's Curse binding from retained donor Lua and native B3."""
import hashlib
import json
from pathlib import Path
import re
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region

REVISION = "9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d"
STARTUP = "data-global/startup/tables/item.lua"
SCRIPT = "data-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua"
DIGESTS = (
    "677bffd2482d16a5c73633e3f7324c4dc16cf1e00fbb5368e56ce4b6d60402fd",
    "6e47be40083c0ff174c454940382f891f96d7c304c999457e5165ab98d24751a",
)


def generate():
    corpus = ROOT / "tools/content-schema/quest-authoring/samples/donor-source/corpus.tar.gz"
    def source(path, digest):
        entry, = (row for row in manifest["files"]
                  if row["revision"] == REVISION and row["path"] == path)
        data = archive.extractfile(entry["cache_path"]).read()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(path)
        return data.decode()

    with tarfile.open(corpus) as archive:
        manifest = json.load(archive.extractfile("corpus-manifest.json"))
        startup = source(STARTUP, DIGESTS[0])
        script = source(SCRIPT, DIGESTS[1])

    coord = r"x = (\d+), y = (\d+), z = (\d+)"
    directory = ROOT / "content/world/placements"
    palette = json.loads((directory / "index.json").read_bytes())["palette"]
    regions = {}

    def tile(position):
        x, y, z = position
        key = z, x // 256, y // 256
        if key not in regions:
            path = directory / ("region-z%02d-x%03d-y%03d.b3" % key)
            regions[key] = {(row[0], row[1]): row for _, sector in
                            decode_region(path.read_bytes())[3] for row in sector}
        return regions[key][x, y]

    def placement(position, appearance):
        row = tile(position)
        assert not row[3], position
        entries = [palette[index]["source_item_id"] for index, depth, _ in row[5] if depth == 0]
        ordinal, = (i for i, item in enumerate(entries) if item == appearance)
        return {"position": position, "ordinal": ordinal}

    jars = []
    for action in range(50006, 50011):
        match = re.search(rf"\[{action}\] = \{{\s+itemId = 12511,\s+itemPos = \{{ \{{ {coord}", startup)
        jars.append(placement(tuple(map(int, match.groups())), 12511))
    walls = [placement(tuple(map(int, point)), 1603) for point in
             re.findall(r"local Poswall[1-4] = \{ " + coord, script)]
    boss = tuple(map(int, re.search(r"local bossPosition = \{ " + coord, script).groups()))
    # The wiki names Honour Guards but supplies no home slots. Choose the four
    # nearest bare ground tiles around the encounter, with stable tie-breaking.
    x, y, z = boss
    candidates = sorted((abs(dx) + abs(dy), x + dx, y + dy)
                        for dx in range(-4, 5) for dy in range(-4, 5) if dx or dy)
    guards = []
    for _, gx, gy in candidates:
        at = (gx, gy, z)
        try:
            row = tile(at)
        except KeyError:
            continue
        if not row[3] and len(row[5]) == 1 and palette[row[5][0][0]]["source_item_id"] == 7350:
            guards.append(at)
            if len(guards) == len(walls):
                break
    assert len(walls) == len(guards) == 4
    assert tile(boss)[5]
    return {"jars": jars, "walls": walls, "boss": boss, "guards": guards}


if __name__ == "__main__":
    target = ROOT / "content/encounters/world-changes/mummys-curse.json"
    output = json.dumps(generate(), indent=2) + "\n"
    if "--check" in sys.argv:
        if target.read_text() != output:
            raise SystemExit("Mummy's Curse bindings are stale")
    else:
        target.write_text(output)

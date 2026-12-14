"""Bind original Oteryn returns to retained placement anchors and canonical transitions."""

import hashlib
import json

import classic_quest_placements as placements

CAPTURE = (
    "tools/content-schema/world-authoring/samples/authored-teleport-placements.json"
)
SOURCE = "authored_teleports"
NAMESPACE = "oteryn-authored/teleport-position"
SOURCE_KEY = "oteryn:source.oteryn_authored"


def capture(root):
    path = root / CAPTURE
    if not path.is_file():
        return None, None
    raw = path.read_bytes()
    return json.loads(raw), hashlib.sha256(raw).hexdigest()


def region_paths(root):
    document, _ = capture(root)
    if document is None:
        return set()
    return {
        placements.region_path(row["position"])
        for row in document["inert_anchors"] + document["placements"]
    }


def placement_proof(root):
    document, digest = capture(root)
    if document is None:
        return None
    count = len(document["placements"])
    return {
        "path": CAPTURE,
        "sha256": digest,
        "attributes": {"teleport": count},
        "items_added": count,
    }


def require_anchors(outputs, root, index, *, installed):
    document, _ = capture(root)
    if document is None:
        return
    palette = index["palette"]
    expected = {}
    for row in document["inert_anchors"]:
        at = tuple(row["position"])
        if at in expected:
            raise ValueError(f"{CAPTURE}: duplicate anchor at {at}")
        expected[at] = [(item, None) for item in row["items"]]
    inert = set(expected)
    for row in document["placements"]:
        at = tuple(row["position"])
        target = tuple(row["attributes"]["teleport"])
        if at in expected or target not in inert or row["insert"] is not True:
            raise ValueError(
                f"{CAPTURE}: return at {at} requires distinct inert anchors"
            )
        expected[at] = [(row["ground"], None)]
        if installed:
            expected[at].append((row["appearance"], {"teleport": target}))
    regions = {row["path"]: row["sha256"] for row in index["regions"]}
    found = set()
    for path in region_paths(root):
        raw = outputs[path] if path in outputs else (root / path).read_bytes()
        if hashlib.sha256(raw).hexdigest() != regions.get(path):
            raise ValueError(f"{path}: authored teleport region differs from index")
        z, _, _, sectors = placements.codec.decode_region(raw)
        for _, tiles in sectors:
            for x, y, flags, house, zones, items in tiles:
                at = (x, y, z)
                if at not in expected:
                    continue
                actual = [
                    (palette[slot]["source_item_id"], attrs) for slot, _, attrs in items
                ]
                if (
                    flags
                    or house
                    or zones
                    or actual != expected[at]
                    or any(
                        depth
                        or palette[slot]["provisional"]
                        or palette[slot]["key"]
                        != f"oteryn:item.tibia.i{palette[slot]['source_item_id']}"
                        for slot, depth, _ in items
                    )
                ):
                    raise ValueError(f"{CAPTURE}: retained anchor differs at {at}")
                found.add(at)
    if expected.keys() != found:
        raise ValueError(
            f"{CAPTURE}: missing retained anchors {sorted(expected.keys() - found)}"
        )


def overlay_outputs(outputs, root):
    proof = placement_proof(root)
    if proof is None:
        return
    index = json.loads(outputs[placements.INDEX])
    installed = SOURCE in index["source"]
    if installed and index["source"][SOURCE] != proof:
        raise ValueError(f"{CAPTURE}: installed placement proof differs")
    require_anchors(outputs, root, index, installed=installed)
    placements.overlay_outputs(outputs, root, capture_path=CAPTURE, source_key=SOURCE)
    index = json.loads(outputs[placements.INDEX])
    if index["source"][SOURCE] != proof:
        raise ValueError(f"{CAPTURE}: authored placement delta differs")
    require_anchors(outputs, root, index, installed=True)

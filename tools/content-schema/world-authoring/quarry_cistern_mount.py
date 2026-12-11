"""Mount the Quarry and Cistern placement stages in order."""

import json
from collections import Counter

import quarry_cistern as cistern

RAT_SOURCES = (
    "tools/world-bundle-compiler/drift-watch-warrens-spawns.json",
    "tools/world-bundle-compiler/quarry-survey-spawns.json",
)


def rat_sites(read):
    cells = []
    for path in RAT_SOURCES:
        source = json.loads(read(path))
        if (
            source["basis"] != "ORIGINAL_OTERYN"
            or source["coordinate_frame"] != cistern.metadata.COORDINATE_FRAME
            or source["creature"] != "oteryn:creature.rat"
            or len(source["cells"]) != 2
        ):
            raise ValueError(f"Unexpected Rat placement source: {path}")
        cells.extend(tuple(at) for at in source["cells"])
    return cells


def restore_pre_cistern(previous, document, quarry_tiles, *, root=cistern.ROOT):
    """Recover only the known Cistern edits, in memory, before exact replay."""
    index, capture = (json.loads(previous[p]) for p in (cistern.INDEX, cistern.CAPTURE))
    if index["source"] != capture["source"] or index["totals"] != capture["totals"]:
        raise ValueError("Resident Cistern placement index and capture disagree")
    proof = index["source"].pop(cistern.SOURCE)
    capture["source"].pop(cistern.SOURCE)
    palette = index["palette"]
    qpath, cpath, _, _ = cistern.placement_paths(document)
    rows = {row["path"]: row for row in index["regions"]}

    def empty_region(_index, address):
        path = cistern.PLACEMENTS / cistern.codec.region_name(*address)
        return path, previous[path.as_posix()], {}

    footprint = cistern.build(
        document, placements=index, read_region=empty_region, root=root
    )["authored"]
    quarry = document["quarry"]
    ingress, egress = (quarry["seam"][key] for key in ("ingress_z10", "return_z10"))
    approach = {(*at, quarry["z"]) for at in ingress[2:] + egress[:-2]}
    apertures = {
        (*at, quarry["z"]): quarry_tiles[tuple(at)] for at in (ingress[1], egress[-2])
    }

    scratch = previous.copy()
    delta, attrs, families = Counter(), Counter(), Counter()
    for path, owned in ((qpath, approach), (cpath, footprint)):
        raw = previous[path]
        address, tiles = cistern.cells(raw)
        _, old_counts, old_attrs, old_families, _ = cistern.region_facts(raw, palette)
        row = rows[path]
        if row["sha256"] != cistern.digest(raw) or any(
            row[key] != old_counts[key] for key in ("tiles", "items")
        ):
            raise ValueError(f"Resident Cistern region differs: {path}")
        if not set(owned) <= tiles.keys():
            raise ValueError(f"Resident Cistern footprint is incomplete: {path}")
        retained = {pos: tile for pos, tile in tiles.items() if pos not in owned}
        if path == qpath:
            retained.update(apertures)
        restored = cistern.encode_overlay(address, retained)
        if cistern.digest(restored) != proof["regions"][path]["before"]:
            raise ValueError(f"Cistern pre-projection fingerprint differs: {path}")
        _, counts, attributes, occurrences, _ = cistern.region_facts(restored, palette)
        for counter, new, old in (
            (delta, counts, old_counts),
            (attrs, attributes, old_attrs),
            (families, occurrences, old_families),
        ):
            counter.update(new)
            counter.subtract(old)
        row.update(
            sha256=cistern.digest(restored),
            tiles=counts["tiles"],
            items=counts["items"],
        )
        capture["bytes_on_disk"] += len(restored) - len(raw)
        capture["tiles_by_floor"][str(address[0])] += (
            counts["tiles"] - old_counts["tiles"]
        )
        scratch[path] = restored
    for key in index["totals"]:
        index["totals"][key] += delta[key]
    capture["totals"] = index["totals"].copy()
    for key, count in attrs.items():
        if count:
            capture["item_attributes"][key] += count
    for family, row in capture["palette"]["families"].items():
        row["occurrences"] += families[family]
    capture["tiles_with_house"] += delta["houses"]
    capture["tiles_with_zone"] += delta["zones"]
    scratch[cistern.INDEX] = cistern.metadata.canonical(index)
    scratch[cistern.CAPTURE] = cistern.metadata.canonical(capture)
    return scratch


def placement_outputs(
    outputs, root, quarry_outputs, authored_tiles, *, expected_quarry_predecessor=None
):
    """Apply the pair to source bytes, or verify a resident pair without writing."""

    def read(path):
        return outputs[path] if path in outputs else (root / path).read_bytes()

    descriptor = cistern.DESCRIPTOR.relative_to(cistern.ROOT).as_posix()
    if descriptor not in outputs and not (root / descriptor).is_file():
        if expected_quarry_predecessor is not None:
            raise ValueError("Resident Cistern descriptor is missing")
        quarry_outputs(outputs, root)
        return []

    raw_descriptor = read(descriptor)
    document = json.loads(raw_descriptor)
    paths = cistern.placement_paths(document)
    qpath, _, index_path, _ = paths
    previous = {path: read(path) for path in paths}
    index = json.loads(previous[index_path])
    rats = rat_sites(read)
    # The parent Warrens must already supply the two Rat tiles on its floors.
    parent_tiles = []
    for x, y, z in rats:
        if z in document["warrens"]["floors"]:
            address = z, x // 256, y // 256
            path = cistern.PLACEMENTS / cistern.codec.region_name(*address)
            (row,) = (r for r in index["regions"] if r["path"] == path.as_posix())
            raw = read(path.as_posix())
            actual, present = cistern.cells(raw)
            tile = present.get((x, y, z))
            if (
                actual != address
                or cistern.digest(raw) != row["sha256"]
                or tile is None
            ):
                raise ValueError(f"Missing authenticated Warrens Rat cell: {(x, y, z)}")
            parent_tiles.append(tile)
    facts = cistern.seam_terrain(index["palette"], parent_tiles, root=root)
    for tile in parent_tiles:
        stack = tile[5]
        if (
            not stack
            or facts.get(stack[0][0], (None,))[0] != "ground"
            or any(
                depth
                or attributes
                or facts.get(slot, (None, False, None))[1:]
                not in ((True, None), (True, "none"))
                for slot, depth, attributes in stack
            )
        ):
            raise ValueError(f"Occupied or nonwalkable Warrens Rat cell: {tile[:2]}")

    from drift_watch_quarry import DESCRIPTOR, SOURCE

    quarry_descriptor = read(DESCRIPTOR)
    expected_quarry = authored_tiles(json.loads(quarry_descriptor), index["palette"])
    if any(
        (x, y) not in expected_quarry or len(expected_quarry[x, y][5]) != 1
        for x, y, z in rats
        if z == document["quarry"]["z"]
    ):
        raise ValueError("Quarry Rat source is outside the admitted walkable cells")

    scratch = outputs | previous | {DESCRIPTOR: quarry_descriptor}
    resident = cistern.SOURCE in index["source"]
    if resident:
        scratch.update(
            restore_pre_cistern(previous, document, expected_quarry, root=root)
        )
    if expected_quarry_predecessor is not None and (
        not resident
        or any(
            scratch[path] != raw for path, raw in expected_quarry_predecessor.items()
        )
    ):
        raise ValueError(
            "Resident Cistern Quarry predecessor differs from recovery receipt"
        )
    quarry_base = scratch[qpath]
    quarry_outputs(scratch, root)
    quarry_admission = scratch[qpath]
    if SOURCE in index["source"]:
        # Quarry is already present in the scratch view and was exactly verified.
        qaddr, admitted = cistern.cells(quarry_admission)
        quarry_base = cistern.encode_overlay(
            qaddr,
            {p: tile for p, tile in admitted.items() if p[:2] not in expected_quarry},
        )
    replacements, transitions = cistern.stage_overlay(
        scratch,
        quarry_base=quarry_base,
        quarry_admission=quarry_admission,
        rat_spawns=rats,
        descriptor_bytes=raw_descriptor,
        root=root,
    )
    if resident:
        for path, expected in replacements.items():
            if expected != previous[path]:
                raise ValueError(f"Resident Cistern projection differs: {path}")
    else:
        outputs.update(replacements)
    return transitions

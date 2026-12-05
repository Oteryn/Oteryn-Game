"""Build the unpublished Siltglass Cistern overlay in memory using the stock B3 codec.

Run without arguments for placement and route evidence. Use project to write a
new candidate directory, or check to compare a candidate byte-for-byte.
"""

import argparse
import hashlib
import json
import sys
from collections import Counter, defaultdict, deque
from functools import partial
from itertools import pairwise
from pathlib import Path
from tempfile import TemporaryDirectory

import convert_world_metadata as metadata
import world_region_codec as codec
from convert_world_base import catalogue_records, key_family

ROOT = Path(__file__).resolve().parents[3]
DESCRIPTOR = Path(__file__).with_name("quarry-cistern.json")
PLACEMENTS = Path("content/world/placements")
INDEX = str(PLACEMENTS / "index.json")
CAPTURE = "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
SOURCE = "quarry_cistern"
TRANSITION_EXPORT = "siltglass-cistern-transitions.json"
STEPS = ((1, 0), (-1, 0), (0, 1), (0, -1))


def read_json(path):
    return json.loads(path.read_bytes())


def known(record, key):
    field = record.get(key, {})
    return field.get("value") if field.get("state") == "KNOWN" else None


def validate_stock(entry, terrain, walkable):
    identity = terrain["identity"]
    item = entry["source_item_id"]
    pointer = {"family": "Item", "key": entry["key"], "revision": "definition-r1"}
    speed = known(terrain, "ground_speed")
    if (
        entry.get("provisional") is not False
        or entry["key"] != f"oteryn:item.tibia.i{item}"
        or identity["key"] != f"oteryn:terrain.tibia.i{item}"
        or identity["family"] != "Terrain"
        or terrain["provenance"].get("item_pointer") != pointer
        or known(terrain, "kind") != "ground"
        or known(terrain, "walkable") is not walkable
        or type(speed) is not int
        or not int(walkable) <= speed <= 1000
        or known(terrain, "floor_change") not in (None, "none")
        or not known(terrain, "client_projection")
    ):
        raise ValueError(f"{item} is not admitted stock Terrain for this role")


def stock_terrain(document, palette, *, root=ROOT):
    by_id = {entry["source_item_id"]: (i, entry) for i, entry in enumerate(palette)}
    stock = {}
    for name, spec in document["terrain"].items():
        item = spec["item"]
        index, entry = by_id[item]
        terrain_start = spec["terrain_shard"]
        item_start = spec["item_shard"]
        terrain_shard = read_json(
            root
            / f"content/world/terrain/terrain-{terrain_start:05}-{terrain_start + 499:05}.json"
        )
        item_shard = read_json(
            root
            / f"content/items/definitions/items-{item_start:05}-{item_start + 499:05}.json"
        )
        terrain = next(
            row
            for row in terrain_shard["records"]
            if row["identity"]["key"] == f"oteryn:terrain.tibia.i{item}"
        )
        definition = next(
            row["definition"]
            for row in item_shard["records"]
            if row["definition"]["identity"]["key"] == entry["key"]
        )
        validate_stock(entry, terrain, spec["walkable"])
        if definition["identity"] != terrain["provenance"][
            "item_pointer"
        ] or definition.get("routed_to") not in (None, terrain["identity"]):
            raise ValueError(f"Item {item} disagrees with its Terrain route")
        stock[name] = {"index": index, "palette": entry, "terrain": terrain}
    return stock


def cells(raw):
    z, rx, ry, sectors = codec.decode_region(raw)
    return (z, rx, ry), {
        (tile[0], tile[1], z): tile for _, tiles in sectors for tile in tiles
    }


def region(placements, address, *, root=ROOT):
    path = PLACEMENTS / codec.region_name(*address)
    record = next(
        row for row in placements["regions"] if row["path"] == path.as_posix()
    )
    raw = (root / path).read_bytes()
    actual, tiles = cells(raw)
    if (
        actual != address
        or len(tiles) != record["tiles"]
        or hashlib.sha256(raw).hexdigest() != record["sha256"]
    ):
        raise ValueError(f"Placement index disagrees with {path}")
    return path, raw, tiles


def require_vacant(footprint, occupied, reserved=()):
    if overlap := set(footprint) & (set(occupied) | set(reserved)):
        raise ValueError(f"Footprint overlap at {min(overlap)} ({len(overlap)} cells)")


def expand_loop(corners):
    route = []
    for (x, y, z), (end_x, end_y, end_z) in zip(corners, corners[1:] + corners[:1]):
        dx, dy = end_x - x, end_y - y
        if z != end_z or (dx == 0) == (dy == 0):
            raise ValueError("A loop leg must be a nonempty cardinal segment")
        length = abs(dx) + abs(dy)
        route.extend(
            (x + step * dx // length, y + step * dy // length, z)
            for step in range(length)
        )
    return route


def distances(walkable, start):
    distance = {start: 0}
    queue = deque([start])
    while queue:
        x, y, z = position = queue.popleft()
        for dx, dy in STEPS:
            neighbor = x + dx, y + dy, z
            if neighbor in walkable and neighbor not in distance:
                distance[neighbor] = distance[position] + 1
                queue.append(neighbor)
    return distance


def validate_routes(walkable, pads, routes, stations):
    access, return_pad = pads
    if (
        not {access, return_pad} <= walkable
        or access[2] != return_pad[2]
        or (abs(access[0] - return_pad[0]) + abs(access[1] - return_pad[1]) < 4)
    ):
        raise ValueError("Pads must be separated on walkable ground")
    for start in pads:
        if distances(walkable, start).keys() != walkable:
            raise ValueError("Bidirectional connectivity failed from a pad")
    for name, loop in routes.items():
        if (
            len(loop) < 4
            or len(set(loop)) != len(loop)
            or not set(loop) <= walkable
            or set(loop).intersection(pads)
            or any(
                z != tz or (tx - x, ty - y) not in STEPS
                for (x, y, z), (tx, ty, tz) in zip(loop, loop[1:] + loop[:1])
            )
        ):
            raise ValueError(f"Broken {name} loop")
    full, short = set(routes["full"]), set(routes["short"])
    if not 0 < len(short & full) < len(short) < len(full):
        raise ValueError(
            "The optional loop needs a distinct short circuit off the full loop"
        )
    station_tiles = set(stations.values())
    if (
        not 3 <= len(station_tiles) == len(stations)
        or not station_tiles <= full | short
    ):
        raise ValueError("Stations must be distinct points on the circuits")


def encode_overlay(address, tiles):
    _, rx, ry = address
    grouped = defaultdict(list)
    for position, tile in sorted(tiles.items(), key=lambda row: (row[0][1], row[0][0])):
        x, y, _ = position
        sx, sy = codec.sector_key(x, y)
        grouped[sx, sy].append(tile)
    sectors = {
        (sy - ry * 8) * 8 + sx - rx * 8: codec.encode_sector_tiles(sx, sy, entries)
        for (sx, sy), entries in grouped.items()
    }
    return codec.encode_region(*address, sectors)


def build(document, *, placements=None, read_region=None, root=ROOT):
    if placements is None:
        placements = read_json(root / INDEX)
    if read_region is None:
        read_region = partial(region, root=root)
    stock = stock_terrain(document, placements["palette"], root=root)
    by_symbol = {spec["symbol"]: name for name, spec in document["terrain"].items()}
    ox, oy, z = document["origin"]

    def absolute(point):
        x, y = point
        return ox + x, oy + y, z

    layout = {
        absolute((x, y)): by_symbol[symbol]
        for y, row in enumerate(document["rows"])
        for x, symbol in enumerate(row)
        if symbol != " "
    }
    address = z, ox // 256, oy // 256
    if {(tz, x // 256, y // 256) for x, y, tz in layout} != {address}:
        raise ValueError("Cistern must fit the authored B3 region")
    bounds = read_json(root / "content/world/worlds/worlds-00000-00000.json")[
        "records"
    ][0]["declaration"]["bounds"]
    if any(
        not (
            bounds["min_x"] <= x < bounds["max_x_exclusive"]
            and bounds["min_y"] <= y < bounds["max_y_exclusive"]
        )
        for x, y, _ in layout
    ):
        raise ValueError("Cistern lies outside the world bounds")

    path, base, retained = read_region(placements, address)
    quarry = document["quarry"]
    qz = quarry["z"]
    left, top, right, bottom = quarry["bounds"]
    quarry_box = {
        (x, y, qz) for x in range(left, right + 1) for y in range(top, bottom + 1)
    }
    reservations = quarry_box | {tuple(point) for point in quarry["reserved"].values()}
    if z in document["warrens"]["floors"] or qz in document["warrens"]["floors"]:
        raise ValueError("Cistern or sockets overlap a Warrens candidate floor")
    require_vacant(layout, retained, reservations)

    pads = tuple(absolute(document["pads"][name]) for name in ("access", "return"))
    if set(pads) != {pos for pos, role in layout.items() if role == "pad"}:
        raise ValueError("Pad anchors must match the inert pad tiles")
    sockets = {(x, y, qz) for x, y, _ in pads}
    if z != qz + 1 or any(
        x != left - 1 or not top <= y <= bottom for x, y, _ in sockets
    ):
        raise ValueError(
            "Sockets must align one floor up and immediately west of Quarry Survey"
        )
    quarry_path, _, quarry_cells = read_region(placements, (qz, *address[1:]))
    require_vacant(sockets, quarry_cells, reservations)

    routes = {
        name: expand_loop([absolute(point) for point in corners])
        for name, corners in document["loops"].items()
    }
    stations = {name: absolute(point) for name, point in document["stations"].items()}
    walkable = {
        pos for pos, role in layout.items() if document["terrain"][role]["walkable"]
    }
    validate_routes(walkable, pads, routes, stations)
    authored = {
        pos: (*pos[:2], 0, 0, (), [(stock[role]["index"], 0, None)])
        for pos, role in layout.items()
    }
    merged = encode_overlay(address, retained | authored)
    if cells(merged) != (address, retained | authored):
        raise ValueError("B3 round trip did not preserve the full region")
    stats = {
        "tiles_by_role": dict(Counter(layout.values())),
        "new_tiles": len(authored),
        "walkable_tiles": len(walkable),
        "retained_tiles": len(retained),
        "merged_tiles": len(retained) + len(authored),
        "quarry_box_staging_tiles": len(quarry_box & quarry_cells.keys()),
        "quarry_region_staging_tiles": len(quarry_cells),
        "loop_steps": {name: len(loop) for name, loop in routes.items()},
        "shared_loop_tiles": len(set(routes["full"]) & set(routes["short"])),
        "pad_distance_steps": distances(walkable, pads[0])[pads[1]],
        "pads": dict(zip(("access", "return"), pads)),
        "sockets": sorted(sockets),
        "stations": stations,
    }
    return {
        "staging_paths": (path, quarry_path),
        "base": base,
        "merged": merged,
        "authored": authored,
        "stock": stock,
        "walkable": walkable,
        "routes": routes,
        "pads": pads,
        "stations": stations,
        "sockets": sockets,
        "stats": stats,
    }


def seam_terrain(palette, tiles, *, root=ROOT):
    """Look up only the four admitted contact/perimeter stacks."""
    indexes = {index for tile in tiles for index, _, _ in tile[5]}
    by_id = {palette[index]["source_item_id"]: index for index in indexes}
    facts = {}
    for family in ("terrain", "world_object"):
        for item, record in catalogue_records(family, root):
            if item not in by_id:
                continue
            index = by_id[item]
            entry = palette[index]
            identity = record["identity"]
            pointer = record["provenance"].get("item_pointer") or identity
            if entry["provisional"] is False and entry["key"] == pointer["key"]:
                facts[index] = (
                    known(record, "kind"),
                    known(record, "walkable"),
                    known(record, "floor_change"),
                )
    return facts


def transition(source, destination, object_ref):
    x, y, z = source
    return {
        "from": metadata.position(*source),
        "identity": {
            "key": f"oteryn:transition.teleport.x{x}_y{y}_z{z}",
            "revision": object_ref["revision"],
        },
        "kind": "Transition",
        "object": object_ref,
        "to": metadata.position(*destination),
        "transition_kind": "teleport",
    }


def project_seam(
    document, admission, candidate, *, placements=None, read_region=None, root=ROOT
):
    """Dry-run the seam using the coordinator's independently admitted Quarry tiles.

    Supply two maps keyed by (x, y, z), with stock codec tile tuples and staging
    palette indices. Admission is the immutable pre-seam reference; candidate
    is the Quarry layer about to be integrated. This function writes nothing.
    Returned region bytes and Transition declarations go to separate owners.
    """
    if placements is None:
        placements = read_json(root / INDEX)
    if read_region is None:
        read_region = partial(region, root=root)
    base = build(document, placements=placements, read_region=read_region, root=root)
    palette = placements["palette"]
    quarry = document["quarry"]
    qz = quarry["z"]
    _, rx, ry = cells(base["base"])[0]
    qaddr = (qz, rx, ry)
    _, _, staging = read_region(placements, qaddr)
    if candidate != admission:
        raise ValueError("Candidate differs from the prior Quarry admission")
    left, top, right, bottom = quarry["bounds"]
    if len(admission) != quarry["candidate_cells"] or any(
        z != qz or not (left <= x <= right and top <= y <= bottom) or tile[:2] != (x, y)
        for (x, y, z), tile in admission.items()
    ):
        raise ValueError("Invalid prior Quarry admission footprint")
    require_vacant(admission, staging)

    seam = quarry["seam"]
    ingress, egress = (
        [(x, y, qz) for x, y in seam[name]] for name in ("ingress_z10", "return_z10")
    )
    access, return_pad = base["pads"]
    if (
        len(ingress) != 4
        or len(egress) != 6
        or ingress[-1] != (*access[:2], qz)
        or egress[0] != (*return_pad[:2], qz)
        or len(set(ingress + egress)) != len(ingress) + len(egress)
        or any(
            (tx - x, ty - y) not in STEPS
            for route in (ingress, egress)
            for (x, y, _), (tx, ty, _) in pairwise(route)
        )
    ):
        raise ValueError("Invalid Quarry seam route or pad alignment")
    approach = set(ingress[2:] + egress[:-2])
    cuts = (ingress[1], egress[-2])
    contacts = (ingress[0], egress[-1])
    reservations = {tuple(p) for p in quarry["reserved"].values()}
    require_vacant(set(ingress + egress), reservations)
    require_vacant(approach, staging, admission)
    if any(x != left - 1 or not top <= y <= bottom for x, y, _ in approach):
        raise ValueError("Quarry approach must stay in the west strip")
    if (
        any(x != left for x, _, _ in cuts)
        or not set(cuts + contacts) <= candidate.keys()
    ):
        raise ValueError("Missing admitted Quarry aperture or contact")

    facts = seam_terrain(palette, (candidate[p] for p in cuts + contacts), root=root)
    opened = {}
    for position in cuts + contacts:
        tile = candidate[position]
        stack = tile[5]
        aperture = position in cuts
        if (
            tile[2:5] != (0, 0, ())
            or not stack
            or any(depth != 0 or attrs is not None for _, depth, attrs in stack)
            or facts.get(stack[0][0])
            not in (("ground", True, None), ("ground", True, "none"))
        ):
            raise ValueError(
                f"Invalid admitted Quarry aperture or contact at {position}"
            )
        if aperture:
            if len(stack) != 2 or facts.get(stack[1][0]) not in (
                ("wall", False, None),
                ("wall", False, "none"),
            ):
                raise ValueError(
                    f"Expected exact ground + wall at Quarry aperture {position}"
                )
            opened[position] = (*tile[:5], stack[:1])
        elif any(
            (surface := facts.get(index)) is None
            or surface[1] is not True
            or surface[2] not in (None, "none")
            for index, _, _ in stack[1:]
        ):
            raise ValueError(f"Quarry contact at {position} is not walkable")

    pad = base["stock"]["pad"]["index"]
    z10 = (
        staging
        | candidate
        | opened
        | {p: (*p[:2], 0, 0, (), [(pad, 0, None)]) for p in approach}
    )
    caddr, z11 = cells(base["merged"])
    portal_id = 1949
    object_ref = metadata.ref("Item", f"oteryn:item.tibia.i{portal_id}")
    (portal,) = (
        i
        for i, row in enumerate(palette)
        if row["source_item_id"] == portal_id
        and row["key"] == object_ref["key"]
        and row["provisional"] is False
    )
    records = []
    floors = {qz: z10, caddr[0]: z11}
    for source, target in ((ingress[-1], access), (return_pad, egress[0])):
        source_cells = floors[source[2]]
        tile = source_cells[source]
        source_cells[source] = (
            *tile[:5],
            [*tile[5], (portal, 0, {"teleport": target})],
        )
        records.append(transition(source, target, object_ref))

    output = {"transitions": records}
    for name, address, tiles in (("quarry", qaddr, z10), ("cistern", caddr, z11)):
        raw = encode_overlay(address, tiles)
        if cells(raw) != (address, tiles):
            raise ValueError(
                f"{name} seam B3 round trip did not preserve the full region"
            )
        output[name] = raw
    return output


def region_facts(raw, palette):
    floor, rx, ry, sectors = codec.decode_region(raw)
    totals = Counter(regions=1, sectors=len(sectors))
    attributes, families, teleports = Counter(), Counter(), Counter()
    for _, sector in sectors:
        totals["tiles"] += len(sector)
        for x, y, _, house, zones, items in sector:
            totals["houses"] += bool(house)
            totals["zones"] += bool(zones)
            totals["items"] += len(items)
            for index, _, attrs in items:
                entry = palette[index]
                families[key_family(entry["key"], entry["provisional"])] += 1
                if attrs:
                    attributes.update(attrs.keys())
                    if "teleport" in attrs:
                        teleports[
                            ((x, y, floor), entry["source_item_id"], attrs["teleport"])
                        ] += 1
    return (floor, rx, ry), totals, attributes, families, teleports


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def donor_delta(capture):
    """Signed local contribution to subtract when checking donor-only totals."""
    proof = capture["source"].get(SOURCE, {})
    return {key: proof.get(f"{key}_added", 0) for key in ("items", "tiles")}


def stage_overlay(
    previous,
    *,
    quarry_base,
    quarry_admission,
    rat_spawns,
    descriptor_bytes,
    root=ROOT,
    published=None,
):
    """Return bounded B3 replacements and separate first-party transition records.

    previous supplies the pre-seam index, capture and two indexed B3 region files
    by repository-relative path. quarry_base precedes the admitted Quarry layer
    and quarry_admission is the immutable full z10 B3 immediately after it.
    All three snapshots use the same append-only palette indices. rat_spawns
    supplies all four authoritative Rat positions. To verify a built projection,
    pass its byte mapping and transition records as published; it is read-only.
    """
    index, capture = (json.loads(previous[path]) for path in (INDEX, CAPTURE))
    if SOURCE in index["source"] or SOURCE in capture["source"]:
        raise ValueError(
            "Published Cistern fingerprint requires immutable pre-seam inputs"
        )
    if index["source"] != capture["source"] or index["totals"] != capture["totals"]:
        raise ValueError("Pre-seam index and capture disagree")
    palette = index["palette"]
    document = json.loads(descriptor_bytes)
    quarry = document["quarry"]
    qaddr, base_tiles = cells(quarry_base)
    admitted_addr, admitted_tiles = cells(quarry_admission)
    ox, oy, z = document["origin"]
    caddr = (z, ox // codec.REGION_SIZE, oy // codec.REGION_SIZE)
    if (
        qaddr != (quarry["z"], *caddr[1:])
        or admitted_addr != qaddr
        or any(admitted_tiles.get(pos) != tile for pos, tile in base_tiles.items())
    ):
        raise ValueError("Immutable Quarry admission differs from its base bytes")
    admission = {p: tile for p, tile in admitted_tiles.items() if p not in base_tiles}

    rows = {row["path"]: row for row in index["regions"]}
    regions = {}
    for address in (qaddr, caddr):
        path = str(PLACEMENTS / codec.region_name(*address))
        raw = previous[path]
        facts = region_facts(raw, palette)
        row = rows[path]
        if (
            row["sha256"] != digest(raw)
            or facts[0] != address
            or any(row[key] != facts[1][key] for key in ("tiles", "items"))
        ):
            raise ValueError(f"Pre-seam published fingerprint mismatch at {path}")
        regions[address] = path, raw, facts

    _, current = cells(regions[qaddr][1])
    candidate = {p: current[p] for p in admission if p in current}
    # The admitted positions come exclusively from the independently supplied byte pair.
    retained = {p: tile for p, tile in current.items() if p not in admission}

    def read_region(_index, address):
        path, raw, _ = regions[address]
        return path, raw, retained if address == qaddr else cells(raw)[1]

    rat_spawns = {tuple(p) for p in rat_spawns}
    reservations = quarry["reserved"]
    quarry_rats = {tuple(reservations[name]) for name in ("rat_north", "rat_south")}
    if len(rat_spawns) != 4 or not quarry_rats <= rat_spawns:
        raise ValueError("Require the four authoritative Rat positions")
    old_return = tuple(reservations["egress"])
    old_links = regions[qaddr][2][4]
    returns = [link for link in old_links if link[0] == old_return]
    if len(returns) != 1 or old_links[returns[0]] != 1 or returns[0][1] != 1949:
        raise ValueError("Missing canonical pre-seam Quarry return")
    projected = project_seam(
        document,
        admission,
        candidate,
        placements=index,
        read_region=read_region,
        root=root,
    )

    replacements, provenance = {}, {}
    delta, attribute_delta, family_delta = Counter(), Counter(), Counter()
    step_links, previous_links = Counter(), Counter()
    floor_delta = {}
    for address, name in ((qaddr, "quarry"), (caddr, "cistern")):
        path, before, (_, counts, attributes, families, links) = regions[address]
        after = projected[name]
        _, new_counts, new_attributes, new_families, new_links = region_facts(
            after, palette
        )
        old_tiles, new_tiles = cells(before)[1], cells(after)[1]
        changed = {
            pos
            for pos in old_tiles.keys() | new_tiles.keys()
            if old_tiles.get(pos) != new_tiles.get(pos)
        }
        require_vacant(changed, rat_spawns | {old_return})
        delta.update(new_counts)
        delta.subtract(counts)
        attribute_delta.update(new_attributes)
        attribute_delta.subtract(attributes)
        family_delta.update(new_families)
        family_delta.subtract(families)
        floor_delta[str(address[0])] = new_counts["tiles"] - counts["tiles"]
        previous_links.update(links)
        step_links.update(new_links)
        rows[path].update(
            sha256=digest(after), tiles=new_counts["tiles"], items=new_counts["items"]
        )
        replacements[path] = after
        provenance[path] = {"before": digest(before), "after": digest(after)}
    if family_delta["provisional"]:
        raise ValueError("Cistern projection changes provisional palette occurrences")

    source_digest = digest(descriptor_bytes)
    records, expected = [], Counter()
    for declaration in projected["transitions"]:
        start, end = (declaration[field] for field in ("from", "to"))
        trigger, destination = (
            (pos["x"], pos["y"], pos["floor"]) for pos in (start, end)
        )
        expected[trigger, 1949, destination] += 1
        records.append(
            {
                "declaration": declaration,
                "source_bindings": [
                    {
                        "disposition": "EXACT",
                        "external_id": f"{trigger[0]},{trigger[1]},{trigger[2]}:1949",
                        "identity_namespace": "oteryn/authored-map-item-position",
                        "source_key": "oteryn:source.siltglass_cistern",
                        "source_revision": source_digest,
                        "target": metadata.ref(
                            "Transition", declaration["identity"]["key"]
                        ),
                    }
                ],
            }
        )
    if (
        len(expected) != 2
        or step_links != previous_links + expected
        or attribute_delta["teleport"] != sum(expected.values())
    ):
        raise ValueError("Cistern B3 teleports differ from its canonical declarations")

    for key in index["totals"]:
        index["totals"][key] += delta[key]
    capture["totals"] = index["totals"].copy()
    capture["bytes_on_disk"] += sum(
        len(replacements[path]) - len(raw) for path, raw, _ in regions.values()
    )
    for floor, count in floor_delta.items():
        capture["tiles_by_floor"][floor] += count
    for key, count in attribute_delta.items():
        if count:
            capture["item_attributes"][key] = (
                capture["item_attributes"].get(key, 0) + count
            )
    for family, row in capture["palette"]["families"].items():
        row["occurrences"] += family_delta[family]
    capture["tiles_with_house"] += delta["houses"]
    capture["tiles_with_zone"] += delta["zones"]
    if (
        sum(capture["tiles_by_floor"].values()) != index["totals"]["tiles"]
        or sum(row["occurrences"] for row in capture["palette"]["families"].values())
        + capture["palette"]["provisional"]["occurrences"]
        != index["totals"]["items"]
    ):
        raise ValueError("Projected floor or palette family sums differ from the index")
    proof = {
        "path": str(DESCRIPTOR.relative_to(ROOT)),
        "sha256": source_digest,
        "quarry_base_sha256": digest(quarry_base),
        "quarry_admission_sha256": digest(quarry_admission),
        "rat_spawns": sorted(rat_spawns),
        "regions": provenance,
        "tiles_added": delta["tiles"],
        "items_added": delta["items"],
        "sectors_added": delta["sectors"],
        "raw_teleports_added": attribute_delta["teleport"],
    }
    index["source"][SOURCE] = capture["source"][SOURCE] = proof
    replacements.update(
        {INDEX: metadata.canonical(index), CAPTURE: metadata.canonical(capture)}
    )
    result = replacements, records
    if published is not None and published != result:
        raise ValueError("Published Cistern fingerprint or projection differs")
    return result


def placement_paths(document):
    """The indexed replacements captured after all pre-Cistern placement stages."""
    x, y, z = document["origin"]
    rx, ry = x // codec.REGION_SIZE, y // codec.REGION_SIZE
    return (
        *(
            str(PLACEMENTS / codec.region_name(floor, rx, ry))
            for floor in (document["quarry"]["z"], z)
        ),
        INDEX,
        CAPTURE,
    )


def read_operand(path, label):
    try:
        return path.read_bytes()
    except FileNotFoundError as error:
        raise ValueError(f"Missing {label}: {path}") from error


def verify_files(root, files):
    for path, expected in files.items():
        actual = read_operand(root / path, "published Cistern output")
        if actual != expected:
            raise ValueError(f"Published Cistern output differs: {path}")


def verify_resident(root, replacements, transitions, descriptor_bytes):
    """Check a repository tree against a projection rebuilt from local source operands."""
    descriptor_path = DESCRIPTOR.relative_to(ROOT).as_posix()
    verify_files(root, replacements | {descriptor_path: descriptor_bytes})

    family = "Transition.Teleport"
    spec = metadata.FAMILIES[family]
    directory = Path(spec["dir"])
    index = json.loads(
        read_operand(root / directory / "index.json", "Transition index")
    )
    shards = index["shards"]
    if (
        index["family"] != family
        or index["coordinate_frame"] != metadata.COORDINATE_FRAME
        or len(set(shards)) != len(shards)
    ):
        raise ValueError("Invalid resident Transition index")

    expected = {
        record["declaration"]["identity"]["key"]: record for record in transitions
    }
    anchors = [
        record["declaration"][field]
        for record in transitions
        for field in ("from", "to")
    ]
    first_party_sources = {
        record["source_bindings"][0]["source_key"] for record in transitions
    }
    matched = []
    count = 0
    for path in map(Path, shards):
        if (
            path.parent != directory
            or not path.name.startswith(f"{spec['stem']}-")
            or path.suffix != ".json"
        ):
            raise ValueError(f"Invalid resident Transition shard path: {path}")
        shard = json.loads(read_operand(root / path, "Transition shard"))
        if shard["family"] != family or shard["schema"] != spec["schema"]:
            raise ValueError(f"Invalid resident Transition shard: {path}")
        count += len(shard["records"])
        for record in shard["records"]:
            declaration = record["declaration"]
            key = declaration["identity"]["key"]
            if (
                key in expected
                or declaration["from"] in anchors
                or any(
                    binding["source_key"] in first_party_sources
                    for binding in record["source_bindings"]
                )
            ):
                if expected.get(key) != record:
                    raise ValueError(f"Cistern Transition records differ at {key}")
                matched.append(key)
    if count != index["record_count"]:
        raise ValueError("Resident Transition shard count differs from the index")
    if Counter(matched) != Counter(expected.keys()):
        raise ValueError(
            "Cistern Transition records differ: missing or duplicate transition"
        )


def route_stats(document):
    placements = read_json(ROOT / INDEX)
    if SOURCE not in placements["source"]:
        return build(document, placements=placements)["stats"]

    from drift_watch_quarry import DESCRIPTOR as QUARRY_DESCRIPTOR
    from drift_watch_quarry import authored_tiles, overlay_outputs
    from quarry_cistern_mount import restore_pre_cistern

    overlay_outputs({}, ROOT)
    previous = {path: (ROOT / path).read_bytes() for path in placement_paths(document)}
    quarry_tiles = authored_tiles(
        read_json(ROOT / QUARRY_DESCRIPTOR), placements["palette"]
    )
    restored = restore_pre_cistern(previous, document, quarry_tiles)

    def restored_region(_placements, address):
        path = PLACEMENTS / codec.region_name(*address)
        raw = restored[path.as_posix()]
        actual, tiles = cells(raw)
        if actual != address:
            raise ValueError(f"Restored region address disagrees with {path}")
        return path, raw, tiles

    return build(
        document, placements=json.loads(restored[INDEX]), read_region=restored_region
    )["stats"]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    modes = parser.add_subparsers(dest="mode")
    for mode in ("project", "check", "verify"):
        cli = modes.add_parser(mode)
        cli.add_argument(
            "--pre-cistern",
            type=Path,
            required=True,
            help="snapshot directory holding the indexed pre-Cistern outputs",
        )
        cli.add_argument(
            "--quarry-base",
            type=Path,
            required=True,
            help="capture the full z10 B3 immediately before Quarry",
        )
        cli.add_argument(
            "--quarry-admission",
            type=Path,
            required=True,
            help="capture the full z10 B3 immediately after Quarry",
        )
        cli.add_argument(
            "--rat-spawns",
            type=Path,
            required=True,
            help="JSON array of the four authoritative [x, y, z] positions",
        )
        cli.add_argument("--descriptor", type=Path, default=DESCRIPTOR)
        cli.add_argument(
            "--output",
            type=Path,
            required=True,
            help="candidate directory for project/check; repository root for verify",
        )
    args = parser.parse_args(argv)
    try:
        if args.mode is None:
            print(
                json.dumps(route_stats(read_json(DESCRIPTOR)), indent=2, sort_keys=True)
            )
            return 0
        descriptor = read_operand(args.descriptor, "Cistern descriptor")
        previous = {
            path: read_operand(args.pre_cistern / path, "pre-Cistern operand")
            for path in placement_paths(json.loads(descriptor))
        }
        replacements, transitions = stage_overlay(
            previous,
            quarry_base=read_operand(args.quarry_base, "pre-Quarry B3"),
            quarry_admission=read_operand(args.quarry_admission, "admitted Quarry B3"),
            rat_spawns=json.loads(read_operand(args.rat_spawns, "Rat positions")),
            descriptor_bytes=descriptor,
        )
        files = replacements | {TRANSITION_EXPORT: metadata.canonical(transitions)}
        if args.mode == "verify":
            verify_resident(args.output, replacements, transitions, descriptor)
        elif args.mode == "check":
            verify_files(args.output, files)
        else:
            if args.output.exists() or args.output.is_symlink():
                raise ValueError(f"Output already exists: {args.output}")
            with TemporaryDirectory(dir=args.output.parent, prefix=".cistern-") as temp:
                staged = Path(temp) / "projection"
                for path, raw in files.items():
                    target = staged / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(raw)
                # Reserve the destination exclusively before publishing the complete tree.
                args.output.mkdir()
                try:
                    staged.rename(args.output)
                except OSError:
                    args.output.rmdir()
                    raise
    except (KeyError, OSError, TypeError, ValueError) as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 1
    print(
        f"{args.mode}: {len(replacements)} placement files and {len(transitions)} transitions"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

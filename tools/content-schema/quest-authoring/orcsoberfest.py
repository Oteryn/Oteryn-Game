"""Generate the Orcsoberfest scoring policy and retained ferry bindings."""
import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))

from world_region_codec import decode_region  # noqa: E402

QUEST = "oteryn:quest.authored.orcsoberfest"
PREFIX = "oteryn:quest-callback/orcsoberfest/"
ARRIVAL = "oteryn:quest-progress/orcsoberfest/arrival"
BR = "https://www.tibiawiki.com.br/index.php?title=Orcsoberfest&oldid=445923"
DEFINITIONS = "content/quests/definitions/quests-00300-00351.json"


def position(x, y):
    return {"x": x, "y": y, "floor": -7}


def witness(position_, appearance):
    x, y = position_["x"], position_["y"]
    placements = ROOT / "content/world/placements"
    region = placements / f"region-z07-x{x // 256:03d}-y{y // 256:03d}.b3"
    palette = json.loads((placements / "index.json").read_text())["palette"]
    tiles = decode_region(region.read_bytes())[3]
    for _, sector in tiles:
        for tx, ty, _, house, zones, items in sector:
            if (tx, ty) == (x, y) and not house and not zones and len(items) == 1:
                index, depth, attrs = items[0]
                if palette[index]["source_item_id"] == appearance and depth == 0 and not attrs:
                    return str(region.relative_to(ROOT))
    raise ValueError(f"Orcsoberfest ground placement drift at {(x, y)}")


def write(path, payload, check):
    path = ROOT / path
    text = json.dumps(payload, indent=2, ensure_ascii=False) + "\n"
    if check:
        if path.read_text() != text:
            raise ValueError(f"stale output {path}")
    else:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


def generate(check):
    raw = (ROOT / DEFINITIONS).read_bytes()
    record, definition = next(
        (i, row["definition"]) for i, row in enumerate(json.loads(raw)["records"])
        if row["definition"]["identity"]["key"] == QUEST
    )
    recipe = definition["recipe"]
    counts = {stage["key"]: stage["count"] for stage in recipe["stages"]}
    canonical = f"canonical:{DEFINITIONS}:1#/records/{record}/definition:sha256:{hashlib.sha256(raw).hexdigest()}"
    sources = [BR, *(ref["url"] for ref in recipe["source_refs"]), canonical]

    def callback(name, tile, appearance, destination, landing):
        return {
            "key": PREFIX + name, "quest": QUEST, "trigger": "step_in",
            "selector": {
                "position": tile, "unique": None, "action": None, "appearance": appearance,
                "native": {"position": tile, "ordinal": 0, "appearance": appearance},
            },
            "lever": None, "reversible": False, "passages": [], "teleport": destination,
            "storage": [], "offerings": [], "return_on_failure": False, "failure_message": None,
            "sources": [*sources, witness(tile, appearance), witness(destination, landing)],
        }

    # The BR tent coordinate is grass in the retained base. The island's retained
    # anchor is plain ground, with an egress tile on the nearby paved shore.
    ferry = callback("ferry", position(32359, 32295), 4515, position(33769, 31057), 799)
    ferry.update({
        "admission": {"premium": True}, "requires_world_admission": True,
        "storage": [{"track": ARRIVAL, "minimum": 0, "maximum": 1, "set": 1, "at_least": True}],
        "track_initials": {ARRIVAL: 0},
    })
    egress = callback("return", position(33770, 31054), 799, position(32359, 32294), 4515)
    egress.update({
        "requires_world_admission": True,
        "storage": [{"track": ARRIVAL, "minimum": 1, "maximum": 1, "set": 1, "at_least": True}],
        "track_initials": {ARRIVAL: 0},
    })
    write("content/quests/world-callbacks/orcsoberfest.json",
          {"schema": 1, "callbacks": [ferry, egress]}, check)

    def score(activity, hits, points, max_awards, cooldown_seconds=0, currency="reward"):
        return dict(kind="score", activity=activity, hits=hits, points=points,
                    max_awards=max_awards, cooldown_seconds=cooldown_seconds, currency=currency)

    # Retain the later scored actions independently of placement admission. The
    # quest's selected route uses one feast cycle and the minimum hammer tier.
    actions = {
        "ferry": {"kind": "join"},
        "bass-fishing": score(1, counts["s2"], 10, 1, 15),
        "smash-nails": score(2, 1, 5, counts["s3"]),
        "whack-the-orc": score(3, counts["s4"], 5, 1),
        "schnitzel-grinder": score(4, 1, 1, 50, currency="entry"),
        "feeding-grounds": dict(kind="enter_feast", cost=10, duration_seconds=7200),
        "feast-ingredients": dict(kind="feast_step", phase=0, hits=counts["s7"]),
        "feast-elementals": dict(kind="feast_step", phase=1, hits=counts["s8"]),
        "feast-calming": dict(kind="feast_step", phase=2, hits=counts["s9"]),
        "feast-treasure": dict(kind="settle", phase=3, points=100),
    }
    policies = {
        PREFIX + key: dict(quest=QUEST, event="orcsoberfest", months=[3, 10],
                           weekday=5, week=2, action=actions[key])
        for key in sorted(actions)
    }
    write("content/quests/event-minigames/orcsoberfest.json", {"policies": policies}, check)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    generate(parser.parse_args().check)

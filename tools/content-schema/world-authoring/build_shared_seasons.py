"""Lower calendar and encounter references for World-owned seasonal phases."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WORLD = ROOT / "content/world"
OUTPUT = ROOT / "content/encounters/world-changes/shared-seasons.json"


def creature(name):
    return f"oteryn:creature.{name}"


def build():
    # EN r1204791 incarnation portals. Mapper coordinates are block/local pairs.
    portals = {
        "anmothra": (127 * 256 + 123, 126 * 256 + 74, 7),
        "chikhaton": (130 * 256 + 45, 123 * 256 + 255, 7),
        "irahsae": (128 * 256 + 206, 126 * 256 + 173, 7),
        "phrodomo": (125 * 256 + 174, 124 * 256 + 83, 7),
        "teneshpar": (124 * 256 + 221, 123 * 256 + 96, 7),
    }
    incarnations = list(portals)
    # The retained Girl placement anchors the lair when a native creature is served.
    portals.update(
        {
            boss: (32936, 31516, 10)
            for boss in (
                "bloom_of_doom",
                "spawn_of_devovorga",
                "vulnerable_cocoon",
                "devovorga",
            )
        }
    )
    native = {
        row["definition"]["identity"]["key"]
        for path in (ROOT / "content/creatures/definitions").glob("creatures-*.json")
        for row in json.loads(path.read_text()).get("records", [])
        if "definition" in row
    }
    points = set()
    for path in (WORLD / "spawns").glob("spawns-[0-9]*.json"):
        for row in json.loads(path.read_text())["records"]:
            for point in row["declaration"]["points"]:
                cell = point["cell"]
                points.add((cell["x"], cell["y"], cell["floor"], point["creature"]))
    # The scheduler uses the first matching site even when its phase is inactive.
    reserved = set()
    sites = []
    for boss, (x, y, floor) in portals.items():
        if creature(boss) not in native:
            continue
        nearest = min(
            (
                point
                for point in points
                if point[2] == floor and point[:3] not in reserved
            ),
            key=lambda point: (abs(point[0] - x) + abs(point[1] - y), point),
            default=None,
        )
        if nearest:
            reserved.add(nearest[:3])
            sites.append(
                {"boss": creature(boss), "home": nearest[:3], "base": nearest[3]}
            )

    def phase(bosses, window=None, delay=0, next_save=False):
        return {
            "bosses": list(map(creature, bosses)),
            "window_ms": window,
            "delay_ms": delay,
            "next_save": next_save,
        }

    return [
        {
            "key": "rise_of_devovorga",
            "quest": "oteryn:quest.authored.rise_of_devovorga",
            "title": "Rise of Devovorga",
            "claim_npc": "oteryn:npc.a_beautiful_girl",
            "achievement": "oteryn:achievement/i_did_my_part",
            "month": 9,
            "first_day": 1,
            "last_day": 7,
            "reward_last_day": 30,
            "recent_damage_ms": 60000,
            "regeneration_percent": 50,
            # EN r1204791 Individual Rewards excludes Bloom-only contributions.
            "participant_bosses": list(map(creature, [*incarnations, "devovorga"])),
            "phases": [
                phase(incarnations, 300000, 8 * 3600000, True),
                phase(["bloom_of_doom"]),
                phase(["spawn_of_devovorga"]),
                phase(["spawn_of_devovorga"]),
                phase(incarnations, 300000, 300000),
                phase(["bloom_of_doom", "vulnerable_cocoon"]),
                phase(["devovorga"]),
            ],
            "sites": sites,
        }
    ]


if __name__ == "__main__":
    OUTPUT.write_text(json.dumps(build(), indent=2) + "\n")

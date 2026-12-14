"""Bind the pinned Crystal wolf homes and the authored Poacher Caves cycle."""
import json

KEY = "poacher_caves"
QUEST = "oteryn:quest.authored.poacher_caves_mini_world_change"
CREDITED_KILLS = "content/encounters/world-changes/credited-kills.json"
OWNER = "content/encounters/world-changes/owner-catalogue.json"
CRYSTAL = "201189f871d23597b82caf88fd611454a2ddefb8"
XML = "data-global/world/world-monster.xml"
# Crystal XML lines in the retained WVAR receipt. Each row is line, home, base creature.
HOMES = [
    (63222, 32709, 31869, 8, "gloom_wolf"),
    (63329, 32756, 31877, 8, "gloom_wolf"),
    (63776, 32724, 31901, 8, "gloom_wolf"),
    (63891, 32707, 31910, 8, "gloom_wolf"),
    (63921, 32751, 31911, 8, "gloom_wolf"),
    (64194, 32763, 31931, 8, "ghost_wolf"),
    (64310, 32762, 31935, 8, "gloom_wolf"),
    (64313, 32772, 31935, 8, "ghost_wolf"),
    (90293, 32712, 31851, 9, "gloom_wolf"),
    (90811, 32719, 31882, 9, "gloom_wolf"),
    (90976, 32752, 31896, 9, "gloom_wolf"),
    (91588, 32787, 31933, 9, "gloom_wolf"),
]
# Wiki Game/Poachers rosters, distributed over the retained homes. Wyvern has no
# matching wolf home and is independent of the mutable population.
GAME = ("bear", "boar", "wolf", "war_wolf")
DISCOVER = (32759, 31929, 8)
OBSERVE_GAME = (32762, 31934, 8)
GAME_LANDING = (32769, 31933, 8)
GROUND = 103


# CounterKind::ALL order; credited-kills definitions are indexed by kind. Thornfire credits
# come from thornfire-membership.json, so its definition has no kill sources.
COUNTER_ORDER = (
    "deeplings", "demon_wars", "fire_from_the_earth", "hive_born", "overhunting",
    "the_fire_feathered_serpent", "the_mage_s_tower", "their_masters_voice", "poacher_caves",
    "thornfire", "roshamuul",
)


def ordered_definitions(definitions):
    if not any(d["key"] == "thornfire" for d in definitions):
        definitions = definitions + [{"key": "thornfire", "kind": "thornfire", "sources": []}]
    return sorted(definitions, key=lambda d: COUNTER_ORDER.index(d["key"]))


def key(name):
    return f"oteryn:creature.{name}"


def cave_area():
    xs, ys, floors = zip(*(home[1:4] for home in HOMES))
    return [min(xs), max(xs), min(ys), max(ys), min(floors), max(floors)]


def generate(root, goal, *, check):
    owner = json.loads((root / OWNER).read_text())
    row = next(entry for entry in owner["entries"] if entry["key"] == KEY)
    row.update(
        status="QUALIFIED",
        reason="Credited cave Poacher deaths qualify the Game population for the next server save. "
               "Game and Gloomy each last until the next save. The personal journal requires "
               "exploration, its own ten credited kills, and a return while Game is active.",
        binding={"kind": "counter", "counter_key": KEY, "counter_bindings": CREDITED_KILLS,
                 "journal": "content/quests/world-change-journals.json"},
    )
    row.pop("missing_facts", None)
    evidence = {"path": "docs/reference/WPKG-CONTRACT-NOTES.md", "locator": "WVAR Poacher rules"}
    if evidence not in row["evidence"]:
        row["evidence"].append(evidence)

    wanted = {home[1:4] for home in HOMES}
    retained = {}
    for path in (root / "content/world/spawns").glob("spawns-*.json"):
        for entry in json.loads(path.read_text())["records"]:
            for point in entry["declaration"]["points"]:
                cell = point["cell"]
                at = (cell["x"], cell["y"], cell["floor"])
                if at in wanted:
                    if at in retained:
                        raise ValueError(f"ambiguous Poacher Caves home {at}")
                    retained[at] = (point["creature"], point["respawn_ms"])
    data = json.loads((root / CREDITED_KILLS).read_text())
    data["parameters"][KEY] = {"kills_to_advance": [goal, 0, 0]}
    data["native_authoring"][KEY] = {
        "source": f"https://github.com/zimbadev/crystalserver/blob/{CRYSTAL}/{XML}",
        "home_lines": [home[0] for home in HOMES],
        "rule": "Use the personal recipe's ten kills as the World threshold. Keep partial World "
                "credit across saves. Game and Gloomy then each occupy one save epoch.",
    }
    definition = {
        "key": KEY, "kind": KEY, "requires_spawn_cohort": True,
        "sources": [], "source_refs": row["source_refs"],
    }
    data["definitions"] = ordered_definitions(
        [d for d in data["definitions"] if d["key"] != KEY] + [definition]
    )
    data["spawn_rules"] = [rule for rule in data["spawn_rules"] if rule["kind"] != KEY]
    for index, (line, x, y, z, creature) in enumerate(HOMES):
        base = key(creature)
        if retained.get((x, y, z)) != (base, 60_000):
            raise ValueError(f"Poacher Caves home differs from Crystal {XML}:{line}")
        point = [x, x, y, y, z, z]
        poachers = key({1: "hunter", 8: "wolf"}.get(index, "poacher"))
        data["spawn_rules"].append({
            "kind": KEY, "creature": base, "area": point,
            "stages": [None, poachers, key(GAME[index % len(GAME)]), base, None, None],
        })
        if poachers == key("poacher"):
            definition["sources"].append({"creature": poachers, "lane": 0, "area": point})
    for file, document in ((OWNER, owner), (CREDITED_KILLS, data)):
        path = root / file
        text = json.dumps(document, indent=2, ensure_ascii=False) + "\n"
        if check:
            if path.read_text() != text:
                raise SystemExit(f"{file} is stale")
        else:
            path.write_text(text)

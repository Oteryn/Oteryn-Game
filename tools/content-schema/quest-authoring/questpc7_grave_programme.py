"""Whole selected twelve-grave journey; native actors and retained physical sites."""

import copy
import hashlib
import json

from quest_native_witness import source_shard_digest

QUEST = "oteryn:quest.grave_danger_quest"
TRACK = "oteryn:quest-progress/questpc7/grave/programme"
VISITS = "oteryn:quest-progress/questpc7/grave/visits"
PASSAGES = "oteryn:quest-progress/questpc7/grave/passages"
DOOR = "oteryn:quest-progress/crystalserver/quest/u12_20/grave_danger/bosses/king_zelos_door"
COBRA = "oteryn:quest-progress/quest/u12_20/grave_danger/cobra_bastion/access"
GRAVES = [
    ("Edron north", (33222, 31670, -7), 1980, (33221, 31670, -7), 103),
    ("Dark Cathedral", (32644, 32394, -8), 31112, (32643, 32394, -8), 410),
    ("Ghostlands", (32190, 31816, -8), 31116, (32189, 31816, -8), 410),
    ("Cormaya", (33262, 31983, -8), 31109, (33262, 31984, -8), 8230),
    ("Femor Hills", (32542, 31846, -6), 31104, (32541, 31846, -6), 11422),
    ("isle northeast of Ankrahmun", (33376, 32806, -8), 31112, (33375, 32806, -8), 410),
    ("Kilmaresh", (33813, 31624, -9), 31104, (33812, 31624, -9), 410),
    ("Vengoth", (32959, 31534, -7), 31100, (32958, 31534, -7), 7066),
    ("Darashia", (33244, 32471, -11), 1982, (33244, 32472, -11), 410),
    ("old Thais temple", (32347, 32169, -12), 31109, (32347, 32170, -12), 429),
    ("Orclands entrance", (32776, 31817, -8), 31116, (32775, 31817, -8), 4396),
    ("southern Ice Islands", (32012, 31558, -7), 31116, (32011, 31558, -7), 436),
]
BOSSES = [
    (
        "count_vlarkorth",
        (33456, 31434, -13),
        (33456, 31437, -13),
        (33455, 31437, -13),
        11424,
    ),
    ("duke_krule", (33456, 31473, -13), (33456, 31476, -13), (33455, 31476, -13), 416),
    ("earl_osam", (33488, 31441, -13), (33488, 31444, -13), (33487, 31444, -13), 6593),
    ("lord_azaram", (33424, 31473, -13), (33424, 31476, -13), (33423, 31476, -13), 500),
    ("sir_baeloc", (33422, 31431, -13), (33422, 31434, -13), (33421, 31434, -13), 4394),
    (
        "sir_nictros",
        (33427, 31431, -13),
        (33427, 31434, -13),
        (33426, 31434, -13),
        4404,
    ),
    ("king_zelos", (33443, 31545, -13), (33443, 31548, -13), (33442, 31548, -13), 410),
    (
        "scarlett_etzel",
        (33396, 32643, -6),
        (33396, 32646, -6),
        (33395, 32646, -6),
        23897,
    ),
]
# City grave (GRAVES index) that reopens each Lich Knight pocket, nearest the donor
# lever exit of the stage's boss.
RETURN_GRAVES = (0, 9, 3, 2, 8)
# King Zelos reopens from the source KingZelosDoor beside his lever's exit
# (Crystal startup/tables/door_quest.lua, itemPos).
ZELOS_DOOR = ((32173, 31922, -8), 6260)
# The World placement of that door carries this source action id, and a source-bound
# object only answers a callback that names it.
ZELOS_DOOR_ACTION = 46890
ENTRY = (33221, 31670, -7)
ENTRY_APPEARANCE = 103
COBRA_POSITION = (33384, 32627, -7)
COBRA_APPEARANCE = 16489
COBRA_APPROACH = (33385, 32627, -7)
REWARD_POSITION = (33398, 32640, -6)
REWARD_APPROACH = (33398, 32639, -6)
REFERENCE = {
    "url": "https://raw.githubusercontent.com/opentibiabr/canary/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/quests/grave_danger_quest/actions_grave_sanctify.lua",
    "sha256": "5d9d35aaabacfdd4242860446852e76474b4281194afb2352a119f57f3e024a5",
    "lines": "1-38",
    "rule": "Seven literal graves; remaining five selected native regional graves, documented conservative bindings.",
}

CRYSTAL = (
    "https://raw.githubusercontent.com/zimbadev/crystalserver/"
    "201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/grave_danger/"
)
ZELOS_LEVER = (33484, 31546, -13)
ZELOS_STAGING = (33485, 31546, -13)
ZELOS_ENTRY = (33445, 31573, -13)
ZELOS_ROSTER = [
    ("king_zelos", 33443, 31545),
    ("magnor_mournbringer", 33463, 31529),
    ("nargol_the_impaler", 33423, 31529),
    ("rewar_the_bloody", 33463, 31562),
    ("the_red_knight", 33423, 31562),
] + [
    ("risen_soldier", x, y)
    for x, y in (
        (33461, 31527), (33465, 31531), (33421, 31527), (33425, 31531),
        (33461, 31560), (33465, 31564), (33421, 31560), (33425, 31564),
        (33440, 31542), (33446, 31542), (33443, 31549),
    )
]
ZELOS_TUNNELS = [
    ((33432, 31529), (33435, 31529)), ((33451, 31529), (33454, 31529)),
    ((33432, 31562), (33435, 31562)), ((33451, 31562), (33454, 31562)),
    ((33423, 31538), (33423, 31541)), ((33423, 31551), (33423, 31554)),
    ((33463, 31538), (33463, 31541)), ((33463, 31550), (33463, 31553)),
]

# Source boss levers (Crystal actions_*_lever.lua, scarlett cobra_bastion): the lever
# (Scarlett: the armour relic), first staging tile, arrival, exit, room and boss tile.
# BOSSES index -> data. The boss spawns from its lever, so it has no standing guardian.
BOSS_LEVERS = {
    1: {
        "name": "krule",
        "lever": (33454, 31493, -13),
        "players": [(x, 31493, -13) for x in range(33455, 33460)],
        "arrival": (33455, 31464, -13),
        "boss": (33456, 31473, -13),
        "room": ((33447, 31464, -13), (33464, 31481, -13)),
        "exit": (32347, 32167, -12),
        "minimum_level": 250,
        "source": "actions_duke_krule_lever.lua:1-23:sha256:"
        "88f0501371c85b690db03686c7e2da8efcded8b5cbbfc4851f4b882a052c24d4",
        "fight": {
            "duke_krule": {
                "first_cycle_ms": 3000,
                "cycle_ms": 16000,
                "active_ms": 6000,
                "pulse_ms": 2000,
                "pulses": 3,
                "radius_squared": 10,
                "min_damage": 1100,
                "max_damage": 2000,
                "fire_look": 49,
                "water_look": 286,
            }
        },
    },
    2: {
        "name": "osam",
        "lever": (33515, 31444, -13),
        "players": [(x, 31444, -13) for x in range(33516, 33521)],
        "arrival": (33488, 31430, -13),
        "boss": (33488, 31441, -13),
        "room": ((33479, 31429, -13), (33497, 31446, -13)),
        "exit": (33261, 31986, -8),
        "minimum_level": 250,
        "source": "actions_earl_osam_lever.lua:1-23:sha256:"
        "70e52dcada604e3444abd4ed46ec11043a4c270f41e5799abcb56a2b4d731f03",
        "fight": {
            "earl_osam": {
                "center": (33488, 31438, -13),
                "channel_creature": "oteryn:creature.channeling_earl_osam",
                "sphere_creature": "oteryn:creature.magical_sphere",
                "spheres": [
                    (33480, 31438, -13),
                    (33488, 31430, -13),
                    (33496, 31438, -13),
                    (33488, 31446, -13),
                ],
                "threshold_percent": 15,
                "step_ms": 4000,
                "sphere_heal": 80000,
                "return_after_ms": 3000,
                "scatter_radius": 4,
            }
        },
    },
    3: {
        "name": "azaram",
        "lever": (33421, 31493, -13),
        "players": [(x, 31493, -13) for x in range(33422, 33427)],
        "arrival": (33423, 31465, -13),
        "boss": (33424, 31473, -13),
        "room": ((33416, 31463, -13), (33432, 31481, -13)),
        "exit": (32192, 31819, -8),
        "minimum_level": 250,
        "source": "actions_lord_azaram_lever.lua:1-23:sha256:"
        "61767895e2331b8c03f0e031846af8f4dc761f8554c120ba13787440f2b56649",
        "fight": {
            "lord_azaram": {
                "soul_creature": "oteryn:creature.azaram_s_soul",
                "splinter_creature": "oteryn:creature.tainted_soul_splinter",
                "splinters": [
                    (33422, 31470, -13),
                    (33427, 31470, -13),
                    (33422, 31476, -13),
                    (33427, 31476, -13),
                ],
                "threshold_percent": 20,
                "soul_health_percent": 30,
                "absorbs": 3,
                "return_after_ms": 500,
            }
        },
    },
    7: {
        "name": "scarlett",
        "lever": (33395, 32660, -6),
        "players": [
            (33395, 32661, -6),
            (33394, 32662, -6),
            (33396, 32662, -6),
            (33395, 32662, -6),
            (33395, 32663, -6),
        ],
        "arrival": (33396, 32651, -6),
        "boss": (33396, 32643, -6),
        "room": ((33385, 32638, -6), (33406, 32660, -6)),
        "exit": (33395, 32665, -6),
        "minimum_level": 0,
        "source": "cobra_bastion/actions_scarlett.lua:1-101:sha256:"
        "7cf1f42e77e0f20423eae7cc8d898200cd7f739e6c4fa0bc57cad08398f9ac2c",
        "fight": {
            "scarlett_etzel": {
                "armor": (33398, 32640, -6),
                "armor_item": 31482,
                # BL-scarlett overrides actions_scarlett.lua:84 (20 s) and
                # creaturescripts_scarlett.lua:89 (4 s).
                "armor_cooldown_ms": 30000,
                "window_ms": 2000,
                "shuffle_after_ms": 10000,
                "squares_min": (33390, 32642, -6),
                "square_size": 4,
                "squares": 3,
                "mirrors": [31474, 31475, 31476, 31477],
                "reduction_percent": 99,
                "lock_ms": 8000,
                "burst_health_percent": 25,
                "blast_damage": 7500,
            }
        },
    },
}
# Source relic the Scarlett lever-use is bound to; the map has no lever item there.
SCARLETT_RELIC = 31484
SCARLETT_WALL = (33395, 32667, -6)
SCARLETT_WALL_EXIT = (33395, 32668, -6)


def pos(p):
    return {"x": p[0], "y": p[1], "floor": p[2]}


def counter(i):
    return "oteryn:quest-progress/questpc7/grave/boss_" + str(i)


def state(key, lo, hi, value, preserve=False):
    r = {"track": key, "minimum": lo, "maximum": hi, "set": value}
    if preserve:
        r["preserve"] = True
    return r


def fight_positions(value):
    """Turn every (x, y, floor) tuple of a fight block into a position object."""
    if isinstance(value, tuple):
        return pos(value)
    if isinstance(value, list):
        return [fight_positions(v) for v in value]
    if isinstance(value, dict):
        return {k: fight_positions(v) for k, v in value.items()}
    return value


def staging(i):
    """A lever boss is reached on its first staging tile; the others at its arrival."""
    return BOSS_LEVERS[i]["players"][0] if i in BOSS_LEVERS else BOSSES[i][2]


def return_sites():
    """(position, appearance) that reopens each stage, in stage order."""
    return [GRAVES[i][1:3] for i in RETURN_GRAVES] + [ZELOS_DOOR]


def stage_ways_back(worlds, stages, callback, sources):
    """A pocket is entered by one passage tile only; a lever exit, the time limit or
    death leaves it. Reopen each stage from outside: return while a boss stands,
    or apply the stage's own passage once every boss is credited."""
    rows = {r["key"].rsplit("-grave-", 1)[1]: r for r in worlds}
    entered = ["survey-11"] + [f"knight-passage-{n}" for n in range(5)]
    left = [f"knight-passage-{n}" for n in range(5)] + ["zelos-passage"]
    result = []
    for stage, members in enumerate(stages):
        site, appearance = return_sites()[stage]
        action = ZELOS_DOOR_ACTION if (site, appearance) == ZELOS_DOOR else None
        # Disjoint boss-counter ranges that together mean "not every boss is dead".
        standing = [[(0, 0)]] if len(members) == 1 else [[(0, 0), (0, 1)], [(1, 1), (0, 0)]]
        for case, ranges in enumerate(standing):
            gates = [
                (TRACK, 1, 1),
                (VISITS, 12, 12),
                (PASSAGES, stage, stage),
                *[(counter(i), lo, hi) for i, (lo, hi) in zip(members, ranges)],
            ]
            row = callback(
                f"return-{stage}" + ("ab"[case] if len(standing) > 1 else ""),
                "use",
                site,
                appearance,
                [{**state(key, lo, hi, lo), "read_only": True} for key, lo, hi in gates],
                "The spectral trail leads you back to the Lich Knights.",
            )
            row.update(requirements=None, teleport=dict(rows[entered[stage]]["teleport"]))
            row["selector"]["action"] = action
            result.append(row)
        row = copy.deepcopy(rows[left[stage]])
        row.update(
            key=f"oteryn:quest-callback/questpc7-grave-onward-{stage}",
            trigger="use",
            selector={"position": pos(site), "appearance": appearance, "unique": None, "action": action},
            sources=sources(site),
        )
        result.append(row)
    return result


def build(root):
    path = "content/quests/definitions/quests-00100-00199.json"
    raw = (root / path).read_bytes()
    index, definition = next(
        (i, r["definition"])
        for i, r in enumerate(json.loads(raw)["records"])
        if r["definition"]["identity"]["key"] == QUEST
    )
    recipe = definition["oteryn_recipe"]["payload"]["recipe"]
    if [(s["kind"], s["count"]) for s in recipe["stages"]] != [
        ("explore", 12),
        ("kill", 5),
        ("kill", 1),
        ("explore", 1),
        ("kill", 1),
        ("complete", 1),
    ]:
        raise ValueError("QUESTPC7_GRAVE_RECIPE_DRIFT")
    canonical = f"canonical:{path}:1#/records/{index}/definition:sha256:{source_shard_digest(raw)}"

    def sources(p):
        path = f"content/world/placements/region-z{-p[2]:02}-x{p[0] // 256}-y{p[1] // 256}.b3"
        return [
            canonical,
            path
            + ":1:sha256:"
            + hashlib.sha256((root / path).read_bytes()).hexdigest(),
            REFERENCE["url"] + ":1-38:sha256:" + REFERENCE["sha256"],
        ]

    def callback(name, trigger, p, appearance, storage, message):
        return {
            "key": "oteryn:quest-callback/questpc7-grave-" + name,
            "quest": QUEST,
            "trigger": trigger,
            "selector": {
                "position": pos(p),
                "appearance": appearance,
                "unique": None,
                "action": None,
            },
            "lever": None,
            "reversible": False,
            "passages": [],
            "teleport": None,
            "storage": storage,
            "minimum_level": None,
            "experience": None,
            "monk_reward": None,
            "offerings": [],
            "item_on_target": None,
            "return_on_failure": False,
            "failure_message": None,
            "requirements": {"min_level": 250, "premium": True, "completed_quests": []},
            "success_message": message,
            "sources": sources(p),
        }

    worlds = [
        callback(
            "entry",
            "step_in",
            ENTRY,
            ENTRY_APPEARANCE,
            [state(TRACK, -1, -1, 1), state(VISITS, -1, -1, 0)],
            "You sense twelve haunted graves. Examine this grave to follow the chosen spectral trail.",
        )
    ]
    for i, (name, p, appearance, arrival, _) in enumerate(GRAVES):
        row = callback(
            "survey-" + str(i),
            "use",
            p,
            appearance,
            [state(TRACK, 1, 1, 1, True), state(VISITS, i, i, i + 1)],
            "You have visited the haunted grave in "
            + name
            + ". The spectral trail continues.",
        )
        row["teleport"] = pos(GRAVES[i + 1][3]) if i < 11 else pos(BOSSES[0][2])
        if i == 11:
            row["storage"] += [state(PASSAGES, -1, -1, 0), state(counter(0), -1, -1, 0)]
        worlds.append(row)
    # Five encounters: the Sirs form one encounter and require both native deaths.
    encounters = [([0], 1), ([1], 2), ([2], 3), ([3], 4), ([4, 5], 6)]
    for stage, (members, next_boss) in enumerate(encounters):
        b = BOSSES[members[0]]
        storage = [
            state(TRACK, 1, 1, 1, True),
            state(VISITS, 12, 12, 12, True),
            state(PASSAGES, stage, stage, stage + 1),
        ]
        storage += [state(counter(i), 1, 1, 1, True) for i in members]
        storage += [
            state(counter(i), -1, -1, 0)
            for i in ([4, 5] if next_boss == 4 else [next_boss])
        ]
        if next_boss == 6:
            storage.append(state(DOOR, -1, 1, 1))
        row = callback(
            "knight-passage-" + str(stage),
            "step_in",
            b[3],
            b[4],
            storage,
            "The Lich Knight encounter is settled. Your expedition may continue.",
        )
        # A lever boss room is sealed from its lever: the journey lands on the staging tile.
        row["teleport"] = pos(ZELOS_STAGING if next_boss == 6 else staging(next_boss))
        worlds.append(row)
    for boss_index, data in BOSS_LEVERS.items():
        scarlett = data["name"] == "scarlett"
        row = callback(
            data["name"] + "-lever",
            "use",
            data["lever"],
            SCARLETT_RELIC if scarlett else 8911,
            [],
            None,
        )
        row.update(requirements=None)
        if not scarlett:
            row.update(lever=[8911, 8912], reversible=True)
        row["sources"].append(CRYSTAL + data["source"])
        row["effects"] = {"encounter": {
            "minimum_level": data["minimum_level"],
            "players": [
                {"from": pos(p), "to": pos(data["arrival"])} for p in data["players"]
            ],
            "monsters": [
                {
                    "creature": "oteryn:creature." + BOSSES[boss_index][0],
                    "position": pos(data["boss"]),
                }
            ],
            "room_min": pos(data["room"][0]),
            "room_max": pos(data["room"][1]),
            "phase": {"grave_danger": {
                "exit": pos(data["exit"]),
                "limit_ms": 1200000,
                "after_kill_ms": 60000,
                "fight": fight_positions(data["fight"]),
            }},
        }}
        worlds.append(row)
    lever = callback("zelos-lever", "use", ZELOS_LEVER, 8911, [], None)
    lever.update(lever=[8911, 8912], reversible=True, requirements=None)
    lever["sources"].append(CRYSTAL + "actions_king_zelos_lever.lua:1-66:sha256:"
                            "8adc4c3443ab2d8048ebc38bc09f391ce7c77fe282cf003c3a08951d27745ad9")
    lever["effects"] = {"encounter": {
        "phase": "king_zelos",
        "minimum_level": 250,
        "room_min": pos((33412, 31517, -13)),
        "room_max": pos((33476, 31579, -13)),
        "players": [
            {"from": pos((x, y, -13)), "to": pos(ZELOS_ENTRY)}
            for x in (33485, 33486)
            for y in range(31544, 31549)
        ],
        "monsters": [
            {"creature": "oteryn:creature." + name, "position": pos((x, y, -13))}
            for name, x, y in ZELOS_ROSTER
        ],
    }}
    worlds.append(lever)
    vortex_source = (CRYSTAL + "grave_danger_king_zelos.lua:294-368:sha256:"
                     "5a2c8b99823d0fcd5a93b91371c449a6435ceb535c5a8d56f5df4b8cb2e8ad1a")

    def vortex(name, origin, destination):
        row = callback("zelos-" + name, "step_in", (*origin, -13), 22761, [], None)
        row.update(teleport=pos(destination), requirements=None)
        row["sources"].append(vortex_source)
        return row

    for i, (a, b) in enumerate(ZELOS_TUNNELS):
        for j, (origin, target) in enumerate(((a, b), (b, a))):
            landing = tuple(t + (t > o) - (t < o) for o, t in zip(origin, target))
            worlds.append(vortex(f"tunnel-{i}-{j}", origin, (*landing, -13)))
    for i, corner in enumerate(((33421, 31521), (33465, 31521), (33421, 31570), (33465, 31570))):
        worlds.append(vortex(f"corner-{i}", corner, ZELOS_ENTRY))
    final = json.loads(
        (root / "content/quests/grave-danger-final-source.json").read_bytes()
    )["transitions"][0]
    questline = final["effects"][0]
    report_ready = {
        "track": questline["track"],
        "from": {"kind": "any"},
        "effect": {
            "kind": "add_at_least",
            "value": 0,
            "minimum": questline["from"]["value"],
        },
    }
    king = BOSSES[6]
    row = callback(
        "zelos-passage",
        "step_in",
        king[3],
        king[4],
        [
            state(TRACK, 1, 1, 2),
            state(PASSAGES, 5, 5, 6),
            state(counter(6), 1, 1, 1, True),
        ],
        "King Zelos is defeated. Investigate the Cobra Bastion.",
    )
    # Keep the catch-up for saves credited before death advanced the questline.
    row["state_ops"] = [report_ready]
    row["teleport"] = pos(COBRA_APPROACH)
    worlds.append(row)
    row = callback(
        "cobra",
        "use",
        COBRA_POSITION,
        COBRA_APPEARANCE,
        [],
        "You have investigated the Cobra Bastion. Confront Scarlett Etzel.",
    )
    # A player who died or left returns to the lever. A credited Scarlett kill (1)
    # is retained: the counter is only raised from -1 to 0.
    row["storage"] = [
        state(TRACK, 2, 3, 3),
        state(COBRA, 1, 1, 1, True),
        {**state(counter(7), -1, 1, 0), "at_least": True},
    ]
    row["activation"] = {"track": TRACK, "minimum": 2, "maximum": 3}
    row["teleport"] = pos(staging(7))
    worlds.append(row)
    # Source wall of the Scarlett alcove, the only way out of it. The source sends a
    # player on y 32666 out to y 32668; a callback has one destination, so only that
    # direction is bound.
    row = callback("scarlett-wall", "use", SCARLETT_WALL, 31449, [], None)
    row.update(teleport=pos(SCARLETT_WALL_EXIT), requirements=None)
    row["sources"].append(CRYSTAL + BOSS_LEVERS[7]["source"])
    worlds.append(row)
    scar = BOSSES[7]
    row = callback(
        "scarlett-passage",
        "step_in",
        scar[3],
        scar[4],
        [
            state(TRACK, 3, 3, 3, True),
            state(PASSAGES, 6, 6, 7),
            state(counter(7), 1, 1, 1, True),
        ],
        "Scarlett is defeated. Examine the armour to close the investigation.",
    )
    row["teleport"] = pos(REWARD_APPROACH)
    worlds.append(row)
    row = callback(
        "reward",
        "use",
        REWARD_POSITION,
        31482,
        [
            state(TRACK, 3, 3, 4),
            state(PASSAGES, 7, 7, 7, True),
            state(counter(7), 1, 1, 1, True),
        ],
        "The twelve graves, Lich Knights, Zelos and Cobra threat are resolved.",
    )
    row.update(completes=True, activation={"track": TRACK, "minimum": 3, "maximum": 3})
    worlds.append(row)
    worlds += stage_ways_back(
        worlds, [members for members, _ in encounters] + [[6]], callback, sources
    )
    objectives = []
    for i, (name, center, arrival, exit, appearance) in enumerate(BOSSES):
        stage = (0, 1, 2, 3, 4, 4, 5)[i] if i < 7 else 3
        objectives.append(
            {
                "key": "oteryn:quest-death/questpc7-grave-" + name,
                "quest": QUEST,
                "creature": "oteryn:creature." + name,
                "stage": PASSAGES if i < 7 else TRACK,
                "stage_value": stage,
                "counter": counter(i),
                "required": 1,
                "minimum": pos((center[0] - 8, center[1] - 8, center[2])),
                "maximum": pos((center[0] + 8, center[1] + 8, center[2])),
                "guardian": {"position": pos(center), "respawn_ms": 60000},
                "sources": sources(center),
            }
        )
        if i in BOSS_LEVERS:
            del objectives[-1]["guardian"]
            # A kill counts anywhere in the sealed room.
            room = BOSS_LEVERS[i]["room"]
            objectives[-1].update(minimum=pos(room[0]), maximum=pos(room[1]))
        if i == 6:
            del objectives[-1]["guardian"]
            objectives[-1]["state_ops"] = [report_ready]
    return worlds, objectives

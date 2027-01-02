"""Bind Lower Roshamuul's recovery campaign to retained native placements."""
import argparse
import functools
import json
from pathlib import Path
import sys

from q115_dream_warden import SPOILER

ROOT = Path(__file__).resolve().parents[3]
WORLD = ROOT / "content/world/placements"
CHANGES = ROOT / "content/encounters/world-changes"
CALLBACKS = ROOT / "content/quests/world-callbacks/roshamuul.json"
QUEST = "oteryn:quest.roshamuul_quest"
PREFIX = "oteryn:quest-callback/roshamuul-"
TRACK = "oteryn:quest-progress/roshamuul/"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/roshamuul_quest/"
WIKI = "https://www.tibiawiki.com.br/index.php?oldid=428136"
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region, region_name
from world_counter_order import ordered_definitions


@functools.cache
def tiles(z, rx, ry):
    _, _, _, sectors = decode_region((WORLD / region_name(z, rx, ry)).read_bytes())
    return {(x, y): (house, items) for _, sector in sectors for x, y, _, house, _, items in sector}


def position(xyz):
    x, y, z = xyz
    return dict(x=x, y=y, floor=-z)


def selector(xyz, appearance):
    x, y, z = xyz
    house, items = tiles(z, x // 256, y // 256)[x, y]
    palette = json.loads((WORLD / "index.json").read_bytes())["palette"]
    assert not house, xyz
    [ordinal] = [
        n for n, (i, attrs) in enumerate((i, attrs) for i, depth, attrs in items if not depth)
        if palette[i]["source_item_id"] == appearance and not palette[i]["provisional"] and not attrs
    ]
    return dict(position=position(xyz), ordinal=ordinal, appearance=appearance)


def item(number):
    return f"oteryn:item.tibia.i{number}"


def storage(track, minimum=0, maximum=999999, value=1, **options):
    return dict(track=TRACK + track, minimum=minimum, maximum=maximum, set=value, **options)


def use(name, xyz, appearance, script, *, progress, material=None, replacement=None,
        empty_bucket=False, destination=None, reward=None, complete=False,
        message=None, effect=None, sources=None):
    native = selector(xyz, appearance)
    tool = None if material is None else dict(
        item=item(material), count=1, replacement=item(replacement) if replacement else None,
        target_replacement=None, selected_instance=True,
    )
    if empty_bucket:
        tool["source_fluid_subtype"] = 0
    row = dict(
        key=PREFIX + name, quest=QUEST, trigger="use",
        selector=dict(position=None, unique=None, action=None, appearance=None, native=native),
        lever=None, reversible=False, passages=[],
        teleport=position(destination) if destination else None,
        storage=progress, offerings=[], item_on_target=tool,
        track_initials={state["track"]: 0 for state in progress if not state.get("preserve")},
        requires_world_admission=True, premium_required=True,
        return_on_failure=False, failure_message=None, completes=complete,
        sources=sources or ([CRYSTAL + script, WIKI] if script else []),
    )
    if message:
        row["success_message"] = message
    if reward:
        row["item_reward"] = dict(item=item(reward), count=1, contents=[])
    if effect:
        row["effects"] = [dict(position=position(xyz), effect=effect)]
    return row


def callbacks():
    # Exact retained piles and floor ordinals are checked against the region codec.
    # The restored map has no coarse gravel pile or trough. Use the nearby
    # 20135 gravel stones and the ruined wall adjacent to Crystal's retained
    # Mortis placement (33536,32503,5) instead.
    # The bridge and wall unlock reusable native travel between retained tiles.
    # Crystal world-npc.xml places Gederas at (33497,32549,7). The sole
    # retained box in his camp is five tiles east and four north.
    mouthpiece = use("mouthpiece", (33502, 32545, 7), 2469, None, progress=[])
    mouthpiece["sources"] = [
        "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/world/world-npc.xml:2196-2197",
        SPOILER + "#Blowing_Horns",
        "https://tibia.fandom.com/wiki/Mouthpiece_for_a_Horn",
    ]
    mouthpiece["state_operations"] = [{
        "track": TRACK + "mouthpiece-time",
        "from": {"kind": "elapsed_at_least", "seconds": 86400},
        "effect": {"kind": "set_now"},
    }]
    mouthpiece["effects"] = dict(item_reward=dict(item=item(20057), count=1, contents=[]))
    rows = [
        mouthpiece,
        use("enter-chalk-cave", (33554, 32545, 7), 20328, "movements_lower_roshamuul.lua:17-43",
            progress=[storage("chalk-cave", maximum=1, at_least=True)], destination=(33554, 32537, 8)),
        use("leave-chalk-cave", (33554, 32537, 8), 4398, "movements_lower_roshamuul.lua:1-15",
            progress=[storage("chalk-cave", maximum=1, at_least=True)], destination=(33554, 32546, 7)),
        use("gather-chalk", (33554, 32535, 8), 20125, "actions_chalk.lua:1-33",
            progress=[storage("chalk", increment=True)], material=2873, replacement=20054,
            empty_bucket=True, message="You fill a bucket with fine chalk."),
        use("handover-mortar", (33535, 32504, 5), 19531, "actions_trough.lua:3-17",
            progress=[storage("deliveries", increment=True)],
            material=20170, replacement=2873, effect=10, message="You contribute a bucket of mortar."),
        use("cross-traverse", (33536, 32504, 5), 19826, "actions_trough.lua:3-17",
            progress=[storage("traverse", maximum=1, at_least=True)], destination=(33537, 32502, 5)),
        use("mark-plateau", (33650, 32526, 5), 4394, "actions_chalk.lua:8-29",
            progress=[storage("plateau-mark", maximum=0), storage("deliveries", minimum=5, value=5, preserve=True),
                      storage("gravel", minimum=10, value=10, preserve=True),
                      storage("bone", minimum=5, value=5, preserve=True)],
            material=20054, replacement=2873, message="You mark the way onto Silencer Plateau."),
        use("resonance-chamber", (33650, 32527, 5), 4402, "actions_resonance_chamber.lua:1-24",
            progress=[storage("resonance", increment=True),
                      storage("plateau-mark", minimum=1, maximum=1, preserve=True)],
            material=20201, message="You sound the resonance chamber on Silencer Plateau."),
        use("cross-wall", (33665, 32472, 7), 1866, "actions_resonance_chamber.lua:55-108",
            progress=[storage("wall", maximum=1, at_least=True)], destination=(33675, 32305, 7)),
        use("upper-passage", (33675, 32305, 7), 6375, "actions_resonance_chamber.lua:55-108",
            progress=[storage("complete", maximum=0), storage("resonance", minimum=1, preserve=True),
                      storage("wall", minimum=1, maximum=1, preserve=True)],
            reward=20062, complete=True),
    ]
    for row in rows:
        for action, amount, section in (
            ("handover-mortar", 100, "Delivering_Mortar"),
            ("resonance-chamber", 50, "Luring_Silencers"),
        ):
            if row["key"] == PREFIX + action:
                row["storage"].append(storage("inquisition-gold", maximum=2**31 - 1 - amount,
                                              value=amount, increment=True))
                row["track_initials"][TRACK + "inquisition-gold"] = 0
                row["sources"].append(SPOILER + "#" + section)
    for n, site in enumerate([(33509, 32515, 6), (33527, 32525, 6), (33550, 32524, 6)], 1):
        rows.append(use(f"gather-gravel-{n}", site, 20135, "actions_gravel.lua:3-24",
                        progress=[storage("gravel", increment=True)], material=2873, replacement=20053,
                        empty_bucket=True, message="You fill a bucket with fine gravel."))
    # Five distinct sources nearest the BR bone-pile coordinate (33665,32472,7).
    for n, site in enumerate([(33666, 32472, 7), (33662, 32470, 7),
                              (33658, 32481, 7), (33677, 32476, 7), (33658, 32462, 7)], 1):
        rows.append(use(f"gather-bone-{n}", site, 20179, "actions_bone.lua:9-31",
                        progress=[storage(f"bone-site-{n}", maximum=0), storage("bone", increment=True)],
                        reward=20055))
    items = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data/items/items.xml:"
    spoiler = "https://tibia.fandom.com/wiki/Roshamuul_Quest/Spoiler#"
    tea = spoiler + "A_Cup_of_Tea"
    mend = spoiler + "Mend_What%27s_Broken"
    pond = use("stony-pond", (33720, 32397, 7), 20317, None,
               progress=[storage("dream-warden/stony-pond", maximum=0),
                         storage("dream-warden/mend-broken-dreams", minimum=1, maximum=1)],
               sources=[items + "41205-41207", mend])
    # The blanket (2492) points north to the special bed chamber tile.
    pillow = use("morax-pillow", (33580, 32367, 5), 20091, None,
                 progress=[storage("dream-warden/pillow", maximum=0),
                           storage("dream-warden/stir", minimum=1, maximum=1)],
                 sources=[items + "5139-5147", items + "40590", tea, "https://tibia.fandom.com/wiki/Morax"])
    chest = use("pond-chest", (33718, 32400, 8), 2472, None, reward=20139,
                progress=[storage("dream-warden/pond-chest", maximum=0),
                          storage("dream-warden/stony-pond", minimum=1, maximum=1)],
                sources=[items + "5025", items + "40709", mend])
    chest["item_reward"]["count"] = 2
    rows.extend([pond, pillow, chest])
    return dict(schema=1, callbacks=sorted(rows, key=lambda row: row["key"]))


def generated():
    yield CALLBACKS, callbacks()
    path = CHANGES / "credited-kills.json"
    data = json.loads(path.read_bytes())
    data["definitions"] = ordered_definitions([d for d in data["definitions"] if d["key"] != "roshamuul"] + [
        dict(key="roshamuul", kind="roshamuul", sources=[]),
    ])
    yield path, data
    path = CHANGES / "owner-catalogue.json"
    data = json.loads(path.read_bytes())
    data["entries"] = sorted([r for r in data["entries"] if r["key"] != "roshamuul"] + [
        dict(key="roshamuul", title="Roshamuul Quest", quest=QUEST, status="QUALIFIED",
             binding=dict(counter_key="roshamuul", counter_bindings="content/encounters/world-changes/credited-kills.json",
                          native_callbacks=str(CALLBACKS.relative_to(ROOT))),
             evidence=[dict(path=str(CALLBACKS.relative_to(ROOT)), locator=PREFIX),
                       dict(path="content/encounters/world-changes/credited-kills.json", locator="roshamuul")],
             reason="Fenced mortar and resonance contributions open permanent shared travel phases on server save."),
    ], key=lambda row: row["key"])
    yield path, data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for path, document in generated():
        data = (json.dumps(document, ensure_ascii=False, indent=2) + "\n").encode()
        if args.check:
            if path.read_bytes() != data:
                raise SystemExit(f"Roshamuul content drift: {path}")
        else:
            path.write_bytes(data)

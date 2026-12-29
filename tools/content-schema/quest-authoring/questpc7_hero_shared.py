"""Generate Hero's shared trials against retained Rathleton map placements."""

import hashlib
import json
from functools import lru_cache

from questpc7_hero_programme import QUEST, TRACK

SPOILER = "https://tibia.fandom.com/wiki/Hero_of_Rathleton_Quest/Spoiler"
PROGRESS = "oteryn:quest-progress/questpc7/hero/shared-trials"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
DONOR = CRYSTAL + "scripts/quests/hero_of_rathleton/"
# The last two donor islands (33616 and 33648) lack six traversable bare
# cells. Use the eastern edge of the last retained island in the same region.
LAVA_ROOMS = [(33552, 32049, 15), (33552, 32082, 15), (33552, 32115, 15),
              (33552, 32148, 15), (33584, 32148, 15), (33586, 32148, 15), (33585, 32148, 15)]


def build(root, load_module):
    codec = load_module("hero_shared_region_codec", "tools/content-schema/world-authoring/world_region_codec.py")
    path = root / "content/world/placements"
    palette = json.loads((path / "index.json").read_bytes())["palette"]
    walkable = {
        record["client_projection"]["value"]["appearance_id"]
        for shard in (root / "content/world/terrain").glob("terrain-*.json")
        for record in json.loads(shard.read_bytes())["records"]
        if record["walkable"].get("value") is True and "value" in record["client_projection"]
    }
    regions = {}
    rows = []
    excluded = set()

    def stack(at):
        x, y, z = at
        name = codec.region_name(z, x // 256, y // 256)
        if name not in regions:
            raw = (path / name).read_bytes()
            cells = {
                (px, py): [palette[p]["source_item_id"] for p, depth, _ in items if depth == 0]
                for _, sector in codec.decode_region(raw)[3]
                for px, py, _, house, _, items in sector
                if not house
            }
            regions[name] = cells, hashlib.sha256(raw).hexdigest()
        cells, digest = regions[name]
        return cells.get((x, y), []), f"content/world/placements/{name}:1#retained-rathleton:sha256:{digest}"

    def position(at):
        return dict(x=at[0], y=at[1], floor=-at[2])

    def nearby(at, radius):
        x, y, z = at
        return sorted(
            [(xx, yy, z) for xx in range(x-radius, x+radius+1) for yy in range(y-radius, y+radius+1)],
            key=lambda p: (max(abs(p[0]-x), abs(p[1]-y)), abs(p[0]-x)+abs(p[1]-y), p),
        )

    def bare(at):
        items = stack(at)[0]
        return len(items) == 1 and items[0] in walkable

    def land(at):
        return next(p for p in nearby(at, 8) if bare(p) and p not in excluded)

    @lru_cache(maxsize=None)
    def connected(origin):
        visited = {origin}
        pending = [origin]
        while pending:
            x, y, z = pending.pop()
            for p in nearby((x, y, z), 1):
                if p in visited or max(abs(p[0] - origin[0]), abs(p[1] - origin[1])) > 13:
                    continue
                items = stack(p)[0]
                if bare(p) or (len(items) == 2 and items[0] in walkable and items[1] == 1949):
                    visited.add(p)
                    pending.append(p)
        return visited

    def pad(at, origin=None):
        route = connected(origin) if origin is not None else None
        for p in nearby(at, 2):
            if 1949 in stack(p)[0] and p not in excluded and (route is None or p in route):
                return p, 1949
        if route is None:
            return land(at), None
        return next(p for p in nearby(at, 13) if p in route and bare(p) and p not in excluded), None

    def source(filename):
        return f"{DONOR}{filename}.lua:1"

    def gate(track, current, new=None):
        return dict(track=track, minimum=current, maximum=current,
                    **({"set": current, "read_only": True} if new is None else {"set": new}))

    def row(key, trigger, at, appearance, scripts, *, storage=(), to=None, effect=None, references=(), **rest):
        items, witness = stack(at)
        if appearance is not None and items.count(appearance) != 1:
            raise ValueError(f"Hero selector {at} lacks unique appearance {appearance}")
        selector = dict(position=position(at))
        if appearance is not None:
            selector["appearance"] = appearance
        elif trigger == "use":
            selector["ordinal"] = 0
        result = dict(key=f"oteryn:quest-callback/hero-shared-{key}", quest=QUEST,
                      trigger=trigger, selector=selector, storage=list(storage),
                      reversible=False, passages=[], offerings=[], return_on_failure=False,
                      sources=[*(source(script) for script in scripts), witness, *references])
        result.update(rest)
        if to is not None:
            result["teleport"] = position(to)
        if effect is not None:
            result["effects"] = {"shared_trial": effect}
        rows.append(result)
        excluded.add(at)

    def wave(at, kinds, delay=0, required=0, limit=None, transfer=None, offset=0, origin=None):
        route = connected(origin or at)
        cells = [p for p in nearby(at, 8) if p in route and bare(p) and p not in excluded and p != at]
        if len(cells) < len(kinds):
            raise ValueError(f"Hero wave has insufficient retained ground near {at}")
        start = offset % len(cells)
        cells = cells[start:] + cells[:start]
        return dict(delay_ms=delay, required=required, clear_within_ms=limit,
                    arrival=position(transfer) if transfer is not None else None,
                    monsters=[dict(creature=f"oteryn:creature.{kind}", position=position(p))
                              for p, kind in zip(cells, kinds)])

    deep_prep, horror_prep = (33724, 31951, 14), (33571, 31947, 15)
    lava_prep, maxxen_prep = (33371, 31955, 15), (33661, 32058, 15)
    deep, horror = (33738, 31953, 14), land((33555, 31956, 15))
    maxxen, chest = (33711, 32052, 15), (33707, 32107, 15)
    arrivals = [deep, horror, *LAVA_ROOMS, maxxen, chest]
    excluded.update(arrivals)
    excluded.update({(33564, 31951, 14), (33567, 31950, 14), (33568, 31951, 14), (33571, 31952, 14)})
    pipe = "oteryn:quest-progress/hero_rathleton/"
    row("access", "step_in", (33568, 31950, 14), None,
        ["movements_deep_terror"], storage=[gate(TRACK, 3), gate(pipe + "access_door", 1),
            gate("oteryn:quest-progress/rathleton/rank", 4)], to=deep_prep,
        return_on_failure=True,
        references=(SPOILER + "#Requirements", "content/quests/npc-callbacks/rathleton-civic.json:5654",
                    CRYSTAL + "npc/strange_pipe.lua:62"),
        success_message="Activate eight machines to open the Deep Terror chamber.")

    def encounter(name, stage, prep, entrance, arrival, out, destination, quorum, join, waves, script, extra=()):
        group = f"oteryn:shared-trial/hero/{name}"
        machine_script = "actions_machines_" + script
        move_script = "movements_" + script
        entrance, appearance = pad(entrance, prep)
        gates = [gate(PROGRESS, stage), gate(TRACK, 3)]
        if stage >= 0:
            gates.append(gate(pipe + f"access_teleport{stage+1}", 1))
        timeout = {"deep": 600_000, "horror": 600_000, "lava": 420_000, "maxxen": 1_200_000}
        row(f"{name}-entry", "step_in", entrance, appearance, [move_script],
            storage=gates, return_on_failure=True, references=(SPOILER,),
            effect=dict(kind="entry", group=group, trial=dict(
                quorum=quorum, join_ms=join, timeout_ms=timeout[name],
                victory_ms=120_000, arrival=position(arrival), failure=position(prep), waves=waves)))
        # The action IDs are absent. Select nearby retained devices and furnishings
        # with an adjacent ground cell. Exact untagged 21743 wins if available.
        options = []
        for at in nearby(prep, 9):
            if at in excluded or not any(p in connected(prep) for p in nearby(at, 1) if p != at):
                continue
            items = stack(at)[0]
            choices = [i for i in items[1:] if i in {21743, 20710, 20894, 20891, 8291, 8294, 5026, *range(1852, 1868)}]
            if choices:
                options.append((at, choices[0]))
        options.sort(key=lambda item: item[1] != 21743)
        if len(options) < quorum:
            raise ValueError(f"Hero {name} lacks machine anchors: {len(options)}")
        for index, (at, item) in enumerate(options[:quorum], 1):
            row(f"{name}-machine-{index}", "use", at, item, [machine_script],
                effect=dict(kind="machine", group=group, active_ms=600_000))
        at, appearance = pad(out, LAVA_ROOMS[-1] if name == "lava" else arrival)
        row(f"{name}-exit", "step_in", at, appearance, [move_script, *extra],
            storage=[gate(PROGRESS, stage, stage+1)], to=destination,
            effect=dict(kind="exit", group=group), return_on_failure=True,
            failure_teleport=position(prep))

    deep_waves = [wave((33741, 31953, 14), ["glooth_anemone"]*7, 40_000 if i else 0, offset=i*7, origin=deep)
                  for i in range(9)]
    deep_waves += [wave(deep, ["tentacle_of_the_deep_terror"]*4, 40_000, 4, offset=8),
                   wave((33741, 31953, 14), ["deep_terror"], 5_000, 1, origin=deep)]
    encounter("deep", -1, deep_prep, (33726, 31953, 14), deep,
              (33749, 31952, 14), horror_prep, 8, 180_000, deep_waves,
              "deep_terror", ["creaturescripts_tentacle", "creaturescripts_bosses_kill"])

    horror_waves = [wave((33555, 31956, 15), ["rot_elemental", "devourer", "glooth_blob"],
                         40_000 if i else 0, offset=i*3, origin=horror) for i in range(9)]
    for i, (kind, count) in enumerate(zip(
        ["feeble_glooth_horror", "weakened_glooth_horror", "glooth_horror",
         "strong_glooth_horror", "empowered_glooth_horror"], [1, 2, 4, 8, 16]
    )):
        horror_waves.append(wave((33555, 31956, 15), [kind]*count, 40_000 if i == 0 else 0, count, offset=i*5, origin=horror))
    encounter("horror", 0, horror_prep, (33571, 31949, 15), horror,
              (33545, 31955, 15), lava_prep, 8, 180_000, horror_waves,
              "glooth_horror", ["creaturescripts_glooth_horror", "creaturescripts_bosses_kill"])

    lava_waves = [wave(at, ["raging_fire"]*5, 15_000 if i else 0, 5,
                       45_000 if i else 30_000, at if i else None) for i, at in enumerate(LAVA_ROOMS)]
    encounter("lava", 1, lava_prep, (33369, 31955, 15), LAVA_ROOMS[0],
              (33586, 32149, 15), maxxen_prep, 7, 30_000, lava_waves, "lava")

    maxxen_waves = [wave((33711, 32046, 15), ["glooth_masher", "glooth_golem"]*2,
                         40_000 if i else 0, offset=i*4, origin=maxxen) for i in range(8)]
    maxxen_waves.append(wave((33711, 32046, 15),
                            ["professor_maxxen", "glooth_masher", "glooth_slasher", "glooth_trasher"],
                            40_000, 1, origin=maxxen))
    encounter("maxxen", 2, maxxen_prep, (33662, 32060, 15), maxxen,
              (33718, 32047, 15), chest, 8, 180_000, maxxen_waves,
              "professor_maxxen", ["creaturescripts_bosses_kill"])

    reward_at = next((p for p in nearby(chest, 8) if 1855 in stack(p)[0]), None)
    if reward_at is None:
        reward_at, reward_item = next(p for p in nearby(chest, 8) if 2023 in stack(p)[0]), 2023
    else:
        reward_item = 1855
    outputs = [dict(item="oteryn:item.tibia.i21203", count=1) for _ in range(5)]
    outputs += [dict(item=f"oteryn:item.tibia.i{item}", count=count)
                for item, count in [(3035, 4), (9058, 1), (836, 1)]]
    row("reward", "use", reward_at, reward_item, ["actions_reward"],
        storage=[gate(PROGRESS, 3, 4), gate(TRACK, 3, 4),
                 dict(track="oteryn:quest-progress/hero_rathleton/access_door", minimum=-1, maximum=1, set=1)],
        completes=True, achievements=["oteryn:achievement/the_professor_s_nut",
                                      "oteryn:achievement/go_with_da_lava_flow"],
        requirements=dict(min_level=0, premium=True, completed_quests=[]),
        item_reward=dict(item="oteryn:item.tibia.i21897", count=1, contents=[], backpack_outputs=outputs),
        success_message="You opened Maxxen's chest and read the secret codes.")
    for i, (anchor, to) in enumerate(zip(
        [(33705, 32107, 15), (33707, 32107, 15), (33709, 32107, 15)],
        [(33740, 31940, 15), (33534, 31955, 15), (33611, 32055, 15)],
    )):
        at, appearance = pad(anchor)
        row(f"shortcut-{i+1}", "step_in", at, appearance, ["movements_fast_way"],
            storage=[gate(TRACK, 4)], to=to, return_on_failure=True)
    at, appearance = pad((33710, 32104, 15), chest)
    row("exit", "step_in", at, appearance, ["movements_exit"],
        to=land((33623, 31901, 6)), success_message="Slurp!")
    return rows

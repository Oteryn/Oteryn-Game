"""Run with the path to a clean Crystal checkout. Row numbers include the TSV header."""
from pathlib import Path
import json
from collections import defaultdict
import re
import subprocess
import sys

root = Path(sys.argv[1])
here = Path(__file__).resolve().parent
revision = "201189f871d23597b82caf88fd611454a2ddefb8"
if subprocess.check_output(["git", "-C", root, "rev-parse", "HEAD"], text=True).strip() != revision:
    raise ValueError("expected Crystal " + revision)
effects = dict(re.findall(r"(CONST_ME_\w+)\s*=\s*(\d+)", (root / "src/utils/utils_definitions.hpp").read_text()))
items = dict(re.findall(r'<item id="(\d+)"[^>]*? name="([^"]+)"',
                        (root / "data/items/items.xml").read_text(errors="replace")))
output = set()
checked = set()


def add(event, selector, value, channel, expected, source, number=None):
    checked.add((part, number or n))
    if channel == "effect":
        name = expected.split()[0]
        number = re.search(r"\d+\)?$", expected)[0].rstrip(")")
        if name not in source or effects[name] != number:
            raise ValueError((source, expected))
        expected = number
    elif f'"{expected}"' not in source:
        raise ValueError((source, expected))
    elif "MESSAGE_EVENT_ADVANCE" in source:
        channel = "advance"
    elif "TALKTYPE_MONSTER_SAY" in source:
        channel = "local:MonsterSay"
    else:
        if "sendCancelMessage" not in source:
            raise ValueError(source)
    output.add((event, selector, value, channel, expected))


# The sweep prepares first acquisitions and explicitly replays rewards. Do not
# merge cooldowns, alternate missions or random results into the success path.
first = {
    1: {259, 298, 307, 325, 346, 390, 413, 484, 528, 529, 533, 545, 569, 577, 837, 838},
    2: {221, 391, 393, 397, 403, 423, 517, 519, 891, 892, 893, 894},
    3: {15, 40, 241, 246, 275, 277, 295, 330, 392, 581, 596, 627, 651, 897, 1016, 1062, 1143, 1214},
}
repeat = {1: {258, 299, 308, 347, 485, 546}, 2: {222, 392, 394, 398, 404, 424, 518, 520}, 3: {41, 242, 652, 1063, 1215}}

for part in (1, 2, 3):
    rows = (here / f"qst{part}.tsv").read_text().splitlines()
    for n, row in enumerate(rows[1:], 2):
        location, trigger, channel, expected, status, *_ = row.split("\t")
        if status not in {"PRESENT", "MISSING", "DIFFERENT", "PARTIAL"}:
            continue
        path, _, line = location.rpartition(":")
        if not line.isdecimal():
            continue
        code = (root / path).read_text(errors="replace")
        lines = code.splitlines()
        source = lines[int(line) - 1]
        if part == 1 and n == 3:
            if "LION_STATUE_ID = 34015" not in code:
                raise ValueError(trigger)
            add("use", "item", "34015", channel, expected, source)
        if part == 3 and 2 <= n <= 7:
            if n <= 5:
                pos = re.search(r"\d+,\d+,\d+", trigger)[0]
                if f"Position({pos})" not in code.replace(" ", ""):
                    raise ValueError(trigger)
                add("repeat" if n in (3, 5) else "use", "pos", pos, channel, expected, source)
            else:
                if "item.actionid == 40002" not in code:
                    raise ValueError(trigger)
                add("use", "aid", "40002", channel, expected, source)
        if part == 3 and 1112 <= n <= 1116:
            aid, entry = re.search(r"key (\d+) .*entry L(\d+)", trigger).groups()
            if f"[{aid}]" not in lines[int(entry)-2]:
                raise ValueError(trigger)
            add("step", "aid", aid, channel, expected, lines[int(entry)-1] + source)
            add("step", "aid", aid, "effect", rows[1110].split("\t")[3], lines[39], 1111)
        if part == 3 and (25 <= n <= 38 or 89 <= n <= 92 or 147 <= n <= 154 or 974 <= n <= 978):
            entry = int(re.search(r"entry L(\d+)", trigger)[1])
            definition = lines[entry - 1]
            if 147 <= n <= 154:
                # The repeat template accesses itemId, absent in these entries.
                selector = "uid"
                key = re.search(r"key (\d+)", trigger)[1]
                if f"[{key}]" not in lines[entry - 3]:
                    raise ValueError(trigger)
            else:
                selector = "pos"
                key = re.search(r"\d+,\d+,\d+", trigger)[0]
                block = "".join(lines[max(entry - 6, 0):entry])
                if f"Position({key})" not in block.replace(" ", ""):
                    raise ValueError(trigger)
            if "{item " in expected:
                item = re.search(r"\{item (\d+)\}", expected)[1]
                if (f"= {item}," not in definition or '"You have found a "' not in source
                        or ' .. "."' not in source or "MESSAGE_EVENT_ADVANCE" not in source):
                    raise ValueError((trigger, definition))
                name = items[item]
                if ":lower()" in source:
                    name = name.lower()
                checked.add((part, n))
                output.add(("use", selector, key, "advance", f"You have found a {name}."))
                if selector == "pos":
                    loc, _, kind, message, *_ = rows[38 if n < 39 else 978].split("\t")
                    add("repeat", selector, key, kind, message, lines[int(loc.rsplit(":", 1)[1])-1], 39 if n < 39 else 979)
            else:
                add("use", selector, key, channel, expected, definition + source)
                if 89 <= n <= 92:
                    add("use", selector, key, "effect", rows[92].split("\t")[3], lines[45], 93)
                    if n == 92:
                        add("use", selector, key, "effect", rows[94].split("\t")[3], lines[53], 95)
        registrations = re.findall(r":(aid|uid|id)\(([^)]+)\)", code)
        if len(registrations) != 1:
            continue
        selector, value = registrations[0]
        if selector == "id" or not value.isdecimal():
            continue
        event = "step" if ".onStepIn(" in code else "use"
        if n in repeat[part]:
            event = "repeat"
        elif n not in first[part]:
            # A single registered tile with the same teleport effect on every
            # teleport branch. Exclude timers and scripts with mixed effects.
            if not (event == "step" and channel == "effect"
                    and expected.startswith("CONST_ME_TELEPORT ")
                    and "sendMagicEffect(CONST_ME_TELEPORT)" in source
                    and "addEvent(" not in code and ":teleportTo(" in code
                    and set(re.findall(r":sendMagicEffect\(([^)]+)", code)) == {"CONST_ME_TELEPORT"}
                    and code.count(":teleportTo(") <= code.count(":sendMagicEffect(")):
                continue
        add(event, selector, value, channel, expected, source)

# Independent steps for sharded bindings and branches. Only selectors and
# prerequisites come from the local catalogue. Cue values come from Crystal.
catalogue = here.parents[2] / "content/quests"
callbacks = {}
for file in sorted([*catalogue.glob("*callbacks.json"),
                    *catalogue.glob("world-callbacks/*.json"),
                    *catalogue.glob("authored-bindings/*.json")]):
    doc = json.loads(file.read_text())
    if not isinstance(doc, dict):
        continue
    stages = [s["trigger"].get("callback") for q in doc.get("quests", [])
              for s in q["stages"]]
    for cb in doc.get("callbacks", []) + stages:
        if cb and cb.get("selector") and "key" in cb:
            callbacks[cb["key"]] = cb

audits = {i: (here / f"qst{i}.tsv").read_text().splitlines() for i in (1, 2, 3)}
probes = defaultdict(dict)


def audit(i, number):
    location, trigger, kind, value, status, *_ = audits[i][number-1].split("\t")
    path, line = location.rsplit(":", 1)
    code = (root / path).read_text(errors="replace")
    if status not in {"PRESENT", "MISSING", "DIFFERENT"}:
        raise ValueError(location)
    return trigger, kind, value, code.splitlines()[int(line)-1], code


def cue(key, fixture, i, number, at="effect", block="", group=""):
    trigger, kind, value, source, code = audit(i, number)
    if key not in callbacks or block not in code:
        raise ValueError((key, trigger))
    if kind == "effect":
        name = value.split()[0]
        if name not in source + block or effects[name] != re.search(r"(\d+)\)?$", value)[1]:
            raise ValueError((value, source))
        kind, value = at, effects[name]
    else:
        if f'"{value}"' not in source + block:
            raise ValueError((trigger, value, source))
        if "TALKTYPE_MONSTER_SAY" in source:
            kind = "local:MonsterSay"
        elif "MESSAGE_EVENT_ADVANCE" in source:
            kind = "advance"
        elif "sendCancelMessage" in source:
            kind = "text"
        else:
            raise ValueError(source)
    probes[fixture, key][i, number] = (group + kind, value)


def record(code, uid):
    return re.search(rf"\[{uid}\]\s*=\s*\{{([^}}]+)\}}", code)[1]


def position(cb):
    selector = cb["selector"]
    p = selector.get("position") or (selector.get("native") or {}).get("position")
    return (p["x"], p["y"], -p["floor"]) if p else None


for key, cb in callbacks.items():
    if "/lion-statue-" in key:
        cue(key, "no-flower", 1, 2)
        cue(key, "flower", 1, 3, "player")
    if "/pollen-" in key and "dark-trails/" in key:
        for number in (627, 628):
            cue(key, "ready", 2, number, block=audit(2, number)[4], group=f"{number}/")
        cue(key, "ready", 2, 629, "target")
    if key.endswith("/gravedigger-amphora"):
        for number in range(233, 237):
            cue(key, "ready", 3, number, "player", group="heart/" if number < 235 else "miss/")
        cue(key, "fresh", 3, 237)
    if "/gnomebase-" in key:
        line = int(key.rsplit("-", 1)[1])
        config = audit(1, 194)[4].splitlines()[line-1]
        if tuple(map(int, re.findall(r"[xyz] = (\d+)", config))) != position(cb):
            raise ValueError(key)
        many = line < 10
        crystal = many or "needCrystal = true" in config
        first = 194 if many else 204
        cue(key, "fresh", 1, first, "from")
        cue(key, "fresh", 1, first + 1)
        if line in range(20, 26) or line in (31, 32):
            low = 208 if line < 26 else 206
            cue(key, "rank", 1, low, "target")
            cue(key, "rank", 1, low + 1)
        for offset, where in enumerate(("target", "player")):
            cue(key, "crystal" if crystal else "ready", 1, first + 6 + offset, where)
        if crystal:
            cue(key, "no-crystal", 1, first + 8, "from")
            cue(key, "no-crystal", 1, first + 9)
    if "/forgotten-knowledge/portal-" in key and key.endswith(("-entry", "-return")):
        item = cb["selector"]["appearance"]
        number = next(n for n in range(3, 17) if audit(2, n)[0].endswith(f" {item}"))
        cue(key, "ready", 2, number, "target", record(audit(2, number)[4], item))
        cue(key, "ready", 2, 17, "player")
        if item == 10840:
            cue(key, "fresh", 2, 18)
            cue(key, "fresh", 2, 19, "from")
        else:
            cue(key, "fresh", 2, 20)
            cue(key, "fresh", 2, 21, "player")
            cue(key, "fresh", 2, 22, "target")
    if "/inquisition-portal-" in key:
        uid = cb["selector"]["unique"]
        for base in (415, 1322):
            block = record(audit(3, base)[4], uid)
            if "bossStorage" in block:
                cue(key, "fresh", 3, base, "player")
                cue(key, "fresh", 3, base + 1)
                continue
            if "storage =" in block and "alwaysSetStorage" not in block:
                cue(key, "fresh", 3, base + 2, "from")
                cue(key, "fresh", 3, base + 3)
            cue(key, "ready", 3, base + 4, "player")
            cue(key, "ready", 3, base + 5 + uid - 2150, block=block)
    if "/q115/pits-throne-" in key:
        name = key.rsplit("-", 1)[1]
        for n in [628, 629, *range(632, 644), *range(1394, 1408)]:
            trigger, _, _, _, code = audit(3, n)
            if f" {name} throne " in trigger:
                uid = int(trigger.split()[-1])
                cue(key, "ready", 3, n, "target", record(code, uid))
        for n in ([630, 631] if name == "pumin" else [644, 645]) + [1408, 1409]:
            cue(key, "claimed", 3, n, "player")


# Each number names a specific branch, never every message from the file.
direct = {
    1: {
        "ready": [4, 5, 55, 98, 99, 100, 104, 256, 321, 419, 453, 597,
                  621, 719, 800, 828, 829],
        "fresh": [109, 110, 281],
        "claimed": [257],
    },
    2: {
        "ready": [48, 106, 109, 131, 425, 523, 556, 557, 751, 798, 1119, 1120],
        "fresh": [46, 47, 107, 108, 426, 524],
    },
    3: {
        "ready": [126, 220, 244, 267, 268, 285, 297, 327, 414, 465, 466,
                  483, 504, 505, 592, 593, 594, 619, 646, 1020, 1034, 1084, 1110],
        "fresh": [245, 298, 328, 506],
    }
}
by_script = defaultdict(set)
for key, cb in callbacks.items():
    if cb.get("trigger") not in ("use", "step_in"):
        continue
    for source in cb.get("sources", []):
        if ".lua:" in source:
            path = source.split(".lua:")[0].split(":")[-1] + ".lua"
            by_script[path].add(key)


def bound(i, n):
    script = audits[i][n-1].split(".lua:")[0] + ".lua"
    return sorted(by_script[script])


for i, branches in direct.items():
    for fixture, numbers in branches.items():
        for number in numbers:
            source = audit(i, number)[3]
            where = "player" if "getPosition()" in source else "effect"
            if "position:sendMagicEffect" in source or "toPosition:sendMagicEffect" in source:
                where = "target"
            for key in bound(i, number):
                cb = callbacks[key]
                if cb.get("item_on_target"):
                    continue
                cue(key, fixture, i, number, where)

for key in bound(1, 317):
    building = int(callbacks[key]["storage"][0]["track"][-2:])
    number = 316 + building
    cue(key, "ready", 1, number, block=record(audit(1, number)[4], 8008 + building))

for key in bound(2, 624):
    for number in (624, 625):
        cue(key, "ready", 2, number, group=f"{number}/")
    cue(key, "ready", 2, 626, "target")

for key in bound(1, 184):
    # Two bindings implement the same random use on each stone.
    if key.endswith("-0"):
        cue(key, "ready", 1, 184, "target")
        cue(key, "ready", 1, 185, group="miss/")
        cue(key, "ready", 1, 186, group="stone/")


# The Rookie Guard reuses tutorial tiles across missions. Resolve the key from
# the enclosing Crystal table and mission, then bind the arrow to its message.
guides = {}
for n in range(679, 887):
    row = audits[3][n-1]
    entry = re.search(r"entry L(\d+)", row.split("\t")[1])
    if not entry or "onStepIn" not in row or n in (723, 724, 725, 726, 727, 789, 790, 817):
        continue
    trigger, kind, value, source, code = audit(3, n)
    offset = int(entry[1]) - 1
    lines = code.splitlines()
    definition = lines[offset]
    if kind == "text":
        prefix = "\n".join(lines[:offset])
        aid = re.findall(r"\[(50\d+)\] = \{", prefix)[-1]
        mission = re.search(r"mission(\d+)_", row.split("\t")[0])
        mission = mission[1] if mission else re.findall(r"mission = .*Mission(\d+)", prefix)[-1]
        keys = [k for k in callbacks if f"/rookie-guide-{aid}-{mission}-" in k]
        if not keys:
            key = re.search(r"oteryn:quest-callback/[\w-]+", row)
            keys = [key[0]] if key else []
        if aid == "50349":
            keys = [k for k in keys if k.endswith("-0" if n == 770 else "-1")]
        if aid == "50354":
            keys = [k for k in keys if k.endswith("-1-01" if n == 786 else "-2-01")]
        for key in keys:
            cue(key, "ready", 3, n, block=definition)
        guides[row.split(".lua:")[0], offset] = keys
    elif "arrowPosition" in definition:
        xyz = re.findall(r"[xyz] = (\d+)", definition)
        for key in guides.get((row.split(".lua:")[0], offset-1), []):
            cue(key, "ready", 3, n, "at:" + ",".join(xyz))

# Crystal assigns chest UIDs in the startup table, outside the quest script.
overrides = {}
chests = (root / "data-global/startup/tables/chest.lua").read_text()
for n in range(186, 206):
    trigger, _, value, source, code = audit(3, n)
    uid = re.search(r"key (\d+)", trigger)[1]
    chest = re.search(rf"\[{uid}\] = \{{\s*itemId = (\d+),\s*itemPos = \{{([^}}]+)", chests)
    pos = tuple(map(int, re.findall(r"[xyz] = (\d+)", chest[2])))
    loot = record(code, uid)
    count = re.search(r"count = (\d+)", loot)[1]
    name = re.search(r'name = "([^"]+)"', loot)
    if name:
        reward = name[1]
    else:
        item = re.search(r"itemId = (\d+)", loot)[1]
        reward = items[item]
        value = value.replace("{item " + item + "}", reward)
    if value != f"You found {count} {reward}." or '"You found " .. setting.count' not in source:
        raise ValueError(n)
    for key in bound(3, n):
        # Two native bindings are one tile east of the Crystal chest.
        native = (pos[0]+1, *pos[1:]) if n in (190, 197) else pos
        if position(callbacks[key]) != native or key.endswith("-twentieth"):
            continue
        if native != pos:
            overrides[key] = pos
        probes["ready", key][3, n] = ("advance", value)
        if '"The " .. item:getName() .. " is empty."' not in audit(3, 185)[3]:
            raise ValueError(key)
        probes["claimed", key][3, 185] = ("advance", f"The {items[chest[1]]} is empty.")

for key in bound(1, 237):
    x, y, z = position(callbacks[key])
    if f"x = {x}, y = {y}, z = {z}" not in audit(1, 237)[4]:
        raise ValueError(key)
    cue(key, "ready", 1, 237, "target")
    if y == 31763:
        cue(key, "ready", 1, 238)

for key in bound(1, 1132):
    start = 1132 if position(callbacks[key])[2] == 15 else 1134
    cue(key, "machine", 1, start, "player")
    cue(key, "machine", 1, start + 1)


for key in bound(1, 130):
    pos = position(callbacks[key])
    code = audit(1, 130)[4]
    for n in range(130, 143):
        line = int(audits[1][n-1].split("\t")[0].split(":")[-1])
        branch = "\n".join(code.splitlines()[:line]).rsplit("if item", 1)[-1]
        if f"Position{pos}" in branch.split("then")[0]:
            cue(key, "ready", 1, n, "player" if "getPosition()" in audit(1, n)[3] else "target")

for key in bound(1, 111):
    for n in {"awake-bear": (119, 120), "fill-horn": (112, 113),
              "stun-bear": (114, 115), "mammoth": (123,)}.get(key.split("/")[-1], ()):
        cue(key, "ready", 1, n, "target")

for i, numbers in {
    1: (145, 146, 152, 153, 309, 310, 327, 1077),
    2: (387,),
    3: (23, 24, 72, 83, 84, 238, 247, 250, 252, 269, 270)
}.items():
    for n in numbers:
        for key in bound(i, n):
            c = callbacks[key]
            if n != 1077 and not c.get("item_on_target"):
                continue
            source = audit(i, n)[3]
            cue(key, "ready", i, n, "player" if "player:getPosition()" in source else "target")

for key in bound(1, 1103):
    if "/seed-" in key:
        cue(key, "ready", 1, 1103, "target")
        cue(key, "ready", 1, 1104)

for effect, last in [(42, 49), (96, 99)]:
    for n in range(effect+1, last+1):
        trigger, _, _, _, code = audit(3, n)
        line = int(trigger.split("entry L")[1])
        pos = re.search(r"\d+,\d+,\d+", trigger)[0]
        for key in bound(3, n):
            if position(callbacks[key]) == tuple(map(int, pos.split(","))):
                cue(key, "ready", 3, effect, "target")
                cue(key, "ready", 3, n, block=code.splitlines()[line-1])

for first, last in [(458, 469), (474, 483)]:
    code = audit(1, first)[4]
    areas = re.findall(r"fromPosition = Position\(([^)]+)\), toPosition = Position\(([^)]+)\)", code)
    for key in bound(1, first):
        for j, (lo, hi) in enumerate(areas):
            if all(int(a) <= x <= int(b) for x, a, b in zip(position(callbacks[key]), lo.split(","), hi.split(","))):
                for n in (first+2*j, first+2*j+1):
                    cue(key, "carried", 1, n, "player")

for key in bound(1, 269):
    code = audit(1, 269)[4]
    for n in range(269, 277):
        message = audit(1, n)[2]
        name = message.removeprefix("You marked the ").removesuffix(".")
        if f'name = "{name}"' not in code:
            raise ValueError(message)
        if key.endswith("-" + name.lower().replace(" ", "-")):
            probes["carried", key][1, n] = ("local:MonsterSay", message)

for n in (889, 980, 1019):
    for key in bound(3, n):
        cue(key, "fresh", 3, n)

for key in bound(1, 741):
    cue(key, "station", 1, 741)

prefix = "oteryn:quest-callback/ferumbras-ascension/colour-"
for n in range(845, 849):
    _, _, value, source, code = audit(1, n)
    effect = effects[value.split()[0]]
    if "math.random(4)" not in code or "166 + rand" not in source or int(effect) != 167+n-845:
        raise ValueError(value)
    probes["ready", prefix+"draw-1"][1, n] = (f"{n}/player", effect)
cue(prefix+"draw-1", "ready", 1, 849)
for n, colour in zip(range(850, 858, 2), (1, 3, 4, 2)):
    key = prefix + "select-" + str(colour)
    if callbacks[key]["storage"][0]["minimum"] != colour:
        raise ValueError(key)
    cue(key, "ready", 1, n)
    cue(key, "ready", 1, n+1, "target")

for n in range(862, 891, 4):
    code = audit(1, n)[4]
    basin = re.search(r"local basin = Tile\(Position\((\d+, \d+, \d+)\)", code)[1]
    for key in bound(1, n):
        if not key.endswith("/renew"):
            cue(key, "ready", 1, n+1, "at:" + basin.replace(" ", ""))
            cue(key, "ready", 1, n+2)

for key in bound(1, 436):
    acid = int("sulphur" in key)
    if "-exit-" in key:
        n = 442 + 3*acid
        for fixture, message in [("exit-locked", n+1), ("exit-open", n+2)]:
            cue(key, fixture, 1, n, "west")
            cue(key, fixture, 1, message)
    else:
        stage = key.split("_")[-1]
        n = {"enter": 436, "wash": 438, "finish": 440}[stage] + acid
        cue(key, stage, 1, n, block=audit(1, n)[4])

code = audit(3, 299)[4]
wagons = re.findall(r"wagon = Position\(([\d, ]+)\)(?:, destination = Position\(([\d, ]+)\))?", code)
checkpoints = dict(re.findall(r"\[(\d+)\] = Position\(([\d, ]+)\)", code.split("local checkpoint = ")[1].split("}")[0]))
for key in bound(3, 299):
    cb = callbacks[key]
    for index, (wagon, destination) in enumerate(wagons, 1):
        if position(cb) != tuple(map(int, wagon.split(","))):
            continue
        if index == 1:
            if "checkpoint-" not in key:
                continue
            checkpoint = str(cb["storage"][1]["minimum"])
            destination = checkpoints[checkpoint]
            if checkpoint == "1":
                cue(key, "unmapped", 3, 299)
        if index in (9, 10, 22):
            continue
        cue(key, "fresh", 3, 315)
        n = {1: 300, 15: 311, 18: 312}.get(index, 314)
        cue(key, "ready", 3, n, "arrival:" + destination.replace(" ", ""))

# The startup tables distinguish individual positions behind a shared AID.
# Never silently choose whichever tile happens to come first in the bundle.
startup = "\n".join((root / f"data-global/startup/tables/{name}.lua").read_text()
                    for name in ("item", "teleport", "tile", "lever"))


def coordinates(key):
    if key in overrides:
        return [overrides[key]]
    cb = callbacks[key]
    if position(cb):
        return [None]
    selector = cb["selector"]
    number = selector.get("unique") or selector.get("action")
    places = set()
    for block in re.findall(rf"\n\t\[{number}\] = \{{(.*?)\n\t\}},", startup, re.S):
        for point in re.findall(r"x = (\d+), y = (\d+), z = (\d+)", block):
            places.add(tuple(map(int, point)))
    return sorted(places) or [None]

count = 0
with (here / "quest_cues.tsv").open("w") as table:
    print("trigger\tselector\tid\tkind\texpected", file=table)
    for cue in sorted(output):
        print(*cue, sep="\t", file=table)
    for (fixture, key), cases in sorted(probes.items()):
        checked.update(cases)
        refs = ",".join(f"{i}:{n}" for i, n in sorted(cases))
        values = json.dumps(sorted(set(cases.values())), ensure_ascii=False, separators=(",", ":"))
        for point in coordinates(key):
            target = key if point is None else key + "@" + ",".join(map(str, point))
            count += 1
            print("probe", fixture, target, refs, values, sep="\t", file=table)
print(count, "independent probes;", len(checked), "distinct audit rows")

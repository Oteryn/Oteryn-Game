"""Run with the path to a clean Crystal checkout. Row numbers include the TSV header."""
from pathlib import Path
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


def add(event, selector, value, channel, expected, source):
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
            add("step", "aid", aid, "effect", rows[1110].split("\t")[3], lines[39])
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
                output.add(("use", selector, key, "advance", f"You have found a {name}."))
                if selector == "pos":
                    loc, _, kind, message, *_ = rows[38 if n < 39 else 978].split("\t")
                    add("repeat", selector, key, kind, message, lines[int(loc.rsplit(":", 1)[1])-1])
            else:
                add("use", selector, key, channel, expected, definition + source)
                if 89 <= n <= 92:
                    add("use", selector, key, "effect", rows[92].split("\t")[3], lines[45])
                    if n == 92:
                        add("use", selector, key, "effect", rows[94].split("\t")[3], lines[53])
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

with (here / "quest_cues.tsv").open("w") as table:
    print("trigger\tselector\tid\tkind\texpected", file=table)
    for cue in sorted(output):
        print(*cue, sep="\t", file=table)

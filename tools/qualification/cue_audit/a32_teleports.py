#!/usr/bin/env python3
"""Builds a32_teleports.tsv: every teleport of the world with the landing Crystal gives it.

    a32_teleports.py --matrix teleports.tsv --crystal <checkout>            writes the table
    a32_teleports.py --matrix teleports.tsv --crystal <checkout> --check    compares it

The matrix lists the teleports (886 of the map, the quest callbacks, the native ones and those
that only Crystal has). `oracle` is `crystal` only when the landing stands in a Lua file of the
checkout, and `source` then names the file and line. The Crystal map and startup tables are not in
the checkout, so a landing known only from them is `own`. What a character needs to be let in is
setup, not expectation, and comes from our callbacks.
"""
import argparse
import csv
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TABLE = Path(__file__).with_name("a32_teleports.tsv")
COLUMNS = (
    "id kind trigger from to effects effect_oracle oracle source refuse_text refuse_to"
    " refuse_effects refuse_oracle back seeds selector blocked"
).split()
# Crystal's names with the numbers our own cue data (this directory) uses for them.
EFFECTS = {
    "CONST_ME_DRAWBLOOD": 1, "CONST_ME_LOSEENERGY": 2, "CONST_ME_POFF": 3,
    "CONST_ME_BLOCKHIT": 4, "CONST_ME_EXPLOSIONAREA": 5, "CONST_ME_EXPLOSIONHIT": 6,
    "CONST_ME_FIREAREA": 7, "CONST_ME_YELLOW_RINGS": 8, "CONST_ME_GREEN_RINGS": 9,
    "CONST_ME_HITAREA": 10, "CONST_ME_TELEPORT": 11, "CONST_ME_ENERGYHIT": 12,
    "CONST_ME_MAGIC_BLUE": 13, "CONST_ME_MAGIC_RED": 14, "CONST_ME_MAGIC_GREEN": 15,
}
ITEM_EFFECTS = {"teleport": 11, "poff": 3, "bluebubble": 2}
POINT = re.compile(
    r"(?<![\w.])(?:x\s*=\s*)?(\d{5})\s*,\s*(?:y\s*=\s*)?(\d{5})\s*,\s*(?:z\s*=\s*)?(\d{1,2})(?!\w)"
)
SEND = re.compile(r"([\w.\[\]()]+(?::getPosition\(\))?):sendMagicEffect\(([\w.]+)")
SAY = re.compile(r'(?:sendTextMessage|sendCancelMessage|say)\([^"\n]*"((?:[^"\\]|\\.)*)"')
SCRIPT = re.compile(r"(?:data|data-global)/[\w\-./ ]+?\.lua")
PREFIX = "oteryn:quest-progress/"
TRACK = "quest/"
ANY = (-(2**63), 2**63 - 1)
# Conditions of the teleports that only Crystal has, from the scripts in their source column.
WRATH = TRACK + "u8_6/wrath_of_the_emperor/teleport_access/"
NO_ACCESS = ("", "stand", "stand:11")
LEVEL = ("You need at least level 250 to enter.", "stand", "stand:11")
MISSING = {
    "missing/gnomprona-33714": (
        ["track=" + TRACK + "u12_90/primal_ordeal/bosses/magma_bubble_killed:1:1"],
        ("You don't have access to this teleport yet.", "stand", "from:3"), ""),
    "missing/feaster-link-": (["level=250"], LEVEL, ""),
    "missing/wrath-zizzle": (["track=" + WRATH + "zizzle:1:1"], NO_ACCESS, ""),
    "missing/wrath-sleeping": (["track=" + WRATH + "sleeping_dragon:1:1"], NO_ACCESS, ""),
    "missing/wrath-awareness": ([], None, "no track of ours holds this access"),
    "missing/wrath-boss-room": ([], None, "no track of ours holds this access"),
    "missing/inquisition-entrance": (
        ["level=100", "track=" + TRACK + "u8_2/the_inquisition_quest/questline:20:20"],
        ("", "stand", "from:11,stand:11"), "no track of ours holds a touched throne"),
    "missing/new-frontier": (
        ["track=" + TRACK + "u8_54/the_new_frontier/questline:17:17"],
        ("You don't have access to this area.", "stand", "stand:11"), ""),
    "missing/roshamuul-prison-key-zavarash": (["tool=20272*1"], None, ""),
    "missing/roshamuul-prison-key-horadron": (["tool=20271*1"], None, ""),
    "missing/roshamuul-prison-key-terofar": (["tool=20270*1"], None, ""),
    "missing/roshamuul-prison-golden": (["tool=20273*1"], None, ""),
}
STATUES = {"zavarash": 20302, "horadron": 20300, "terofar": 20304}


def point(row, name):
    return tuple(int(row[f"{name}_{axis}"]) for axis in "xyz") if row[f"{name}_x"] else None


def position(value):
    return (value["x"], value["y"], abs(value["floor"]))


def short(track):
    if not track.startswith(PREFIX):
        sys.exit(f"{track} is not a quest track")
    return track.removeprefix(PREFIX)


def show(at):
    return ",".join(map(str, at)) if at else ""


def item(key):
    return key.rsplit(".i", 1)[1]


def callbacks():
    found = {}

    def walk(value):
        if isinstance(value, dict):
            if "key" in value and "trigger" in value and isinstance(value.get("selector"), dict):
                found.setdefault(value["key"], value)
            for child in value.values():
                walk(child)
        elif isinstance(value, list):
            for child in value:
                walk(child)

    paths = sorted((ROOT / "content/quests").rglob("*.json"), key=lambda p: ("held" in str(p), p))
    for path in paths:
        walk(json.loads(path.read_text(encoding="utf-8")))
    native = json.loads((ROOT / "content/quests/native-world-callback-bindings.json").read_text())
    for binding in native["bindings"]:
        if binding["callback"] in found:
            entry = dict(found[binding["callback"]], selector=binding["selector"])
            found[binding["callback"]] = entry
    return found


class Crystal:
    def __init__(self, root):
        self.text, self.points = {}, defaultdict(dict)
        for base in ("data", "data-global"):
            for path in sorted((root / base).rglob("*.lua")):
                name = path.relative_to(root).as_posix()
                text = path.read_text(encoding="utf-8", errors="replace")
                self.text[name] = text
                for hit in POINT.finditer(text):
                    at = tuple(map(int, hit.groups()))
                    self.points[at].setdefault(name, text.count("\n", 0, hit.start()) + 1)
        items = (root / "data/items/items.xml").read_text(encoding="utf-8", errors="replace")
        self.items = {}
        for body in re.finditer(r'<item ([^>]*[^/])>(.*?)</item>', items, re.S):
            low = re.search(r'\b(?:id|fromid)="(\d+)"', body[1])
            high = re.search(r'\btoid="(\d+)"', body[1])
            effect = re.search(r'key="effect" value="(\w+)"', body[2])
            if low and effect:
                for number in range(int(low[1]), int((high or low)[1]) + 1):
                    self.items[number] = effect[1].lower()

    def landing(self, start, end, cited):
        """The file and line of the landing: a cited script, or any script with both ends."""
        files = self.points.get(end, {})
        for name in cited:
            if name in files:
                return name, files[name]
        both = sorted(set(files) & set(self.points.get(start, {})))
        scripts = [name for name in both if "/scripts/" in name]
        return (scripts[0], files[scripts[0]]) if scripts else None


def sent(line, trigger, after, landing):
    """The places (`from`, `to`, `stand`) and ids of the effects one script line shows."""
    for receiver, effect in SEND.findall(line):
        if receiver in ("player:getPosition()", "creature:getPosition()"):
            place = "to" if after else ("from" if trigger == "step_in" else "stand")
        elif receiver == "position" and trigger == "step_in":
            place = "from"
        elif receiver == "fromPosition" and trigger == "step_in":
            place = "stand"
        elif after and receiver == landing:
            place = "to"
        else:
            continue
        yield f"{place}:{EFFECTS.get(effect, '?')}"


def flow(lines, index):
    """The statements that run with line `index`: those before it in its branch, and those after
    it, out of its branch too, until the script returns."""
    indent = lambda line: len(line) - len(line.lstrip())
    before, after, depth, other = [], [], indent(lines[index]), False
    for line in reversed(lines[:index]):
        if line.strip() and indent(line) < depth or ":teleportTo(" in line:
            break
        if indent(line) == depth:
            before.append(line)
    for line in lines[index + 1:]:
        word = line.strip()
        if not word or indent(line) > depth:
            continue
        if indent(line) < depth:
            depth, other = indent(line), word.startswith("else")
            if word.startswith(("end", "else")) and depth:
                continue
            break
        if word.startswith("end"):
            other = False
        elif word.startswith("return") or ":teleportTo(" in word:
            break
        elif not other:
            after.append(line)
    return before, after


def script(text, trigger, end):
    """What the script shows at every accepted teleport, and at every push back to the start."""
    lines = text.splitlines()
    accepted, exact, refused, words = [], [], [], set()
    for index, line in enumerate(lines):
        call = re.search(r":teleportTo\((\w+\([^)]*\)|[\w.\[\]:]*)", line)
        if not call:
            continue
        landing = call[1]
        before, after = flow(lines, index)
        shown = {cue for entry in before for cue in sent(entry, trigger, False, landing)}
        shown |= {cue for entry in after for cue in sent(entry, trigger, True, landing)}
        if "fromPosition" in landing:
            # Pushed back: where he stands then is the tile he came from.
            refused.append({cue.replace("to:", "stand:") for cue in shown})
            words.update(text for entry in before + after for text in SAY.findall(entry))
        elif any(tuple(map(int, hit)) == end for hit in POINT.findall(line)):
            exact.append(shown)
        elif not re.search("back|kick", landing, re.I):
            accepted.append(shown)
    both = lambda sets: set.intersection(*sets) if sets else None
    return both(exact or accepted), both(refused), words


def seeds(entry):
    """What a prepared character needs, and what no fixture helper can give him."""
    out, blocked, ranges = [], [], {}
    fields = entry.get("effects")
    effects = fields if isinstance(fields, dict) else {}
    guards = list(entry.get("storage") or []) + list(entry.get("requires") or [])
    if entry.get("activation"):
        guards.append(entry["activation"])
    for guard in guards:
        low, high = ranges.get(guard["track"], ANY)
        ranges[guard["track"]] = (max(low, guard["minimum"]), min(high, guard["maximum"]))
    for op in (entry.get("state_ops") or []) + (entry.get("state_operations") or []):
        kind = op["from"]["kind"]
        if kind == "between":
            ranges[op["track"]] = (op["from"]["minimum"], op["from"]["maximum"])
        elif kind == "elapsed_less_than":
            out.append(f"now={short(op['track'])}")
        elif kind == "elapsed_at_least":
            out.append(f"old={short(op['track'])}")
    for track, (low, high) in sorted(ranges.items()):
        if (low, high) == ANY:
            continue
        if low > high:
            blocked.append(f"contradictory guards on {track}")
        out.append(f"track={short(track)}:{low}:{high}")
    rules = entry.get("requirements") or {}
    admission = entry.get("admission") or {}
    person = entry.get("character_requirements") or {}
    level = max(entry.get("minimum_level") or 0, rules.get("min_level") or 0)
    if level:
        out.append(f"level={level}")
    if any((entry.get("requires_premium"), entry.get("premium_required"), rules.get("premium"),
            admission.get("premium"), person.get("premium"))):
        out.append("premium")
    for quest in (entry.get("required_completed_quests") or []) + (rules.get("completed_quests") or []):
        out.append(f"quest={quest}")
    for amount in (entry.get("present") or []) + (rules.get("owned_items") or []) \
            + (effects.get("carried_inputs") or []):
        out.append(f"item={item(amount['item'])}*{amount['count']}")
    tool = entry.get("item_on_target")
    if tool:
        name = "item" if tool.get("on_step") else "tool"
        out.append(f"{name}={item(tool['item'])}*{tool['count']}")
    for offer in entry.get("offerings") or []:
        out.append(f"floor={item(offer['item'])}*{offer['count']}@{show(position(offer['position']))}")
    if effects.get("offering_fluid_subtype"):
        blocked.append("the offering is a filled vial, and a grant gives an empty one")
    worn = (entry.get("step_requirements") or {}).get("equipped")
    if worn:
        out.append(f"wear={item(worn['items'][0])}")
    if admission.get("head_equipment"):
        out.append(f"wear={item(admission['head_equipment']['items'][0])}")
    if person.get("equipped_head_any_of") or person.get("diving_helmet"):
        out.append("wear=5460")
    if effects.get("base_vocation"):
        out.append(f"vocation={effects['base_vocation']}")
    for name, why in (
        ("combat_gate", "the gate opens only after its boss died"),
        ("encounter_victory", "the gate opens only after its encounter was won"),
        ("requires_item_disguise", "needs the disguise of another callback"),
        ("requires_swap", "needs a tree another player swapped"),
        ("party_transfer", "every station of the party lever must be taken"),
        ("shared_trial", "needs a running shared trial"),
        ("ground_scene", "needs a solved ground puzzle"),
    ):
        if effects.get(name):
            blocked.append(why)
    if entry.get("world_requirements"):
        blocked.append("needs map levers in a fixed order")
    if person.get("blessings") or admission.get("regular_blessings"):
        blocked.append("needs a promotion and the regular blessings")
    if person.get("step_any"):
        blocked.append("needs an active invisibility")
    if (entry.get("step_requirements") or {}).get("previous_positions"):
        blocked.append("needs two fixed steps before it")
    if entry.get("native_rule"):
        blocked.append("needs the four citadel crystals")
    if entry.get("world_change"):
        blocked.append("needs the raid of its world change")
    return out, blocked


def selector(entry):
    wanted = entry["selector"]
    native = wanted.get("native") or {}
    fields = {
        "ordinal": wanted.get("ordinal") if wanted.get("ordinal") is not None else native.get("ordinal"),
        "appearance": wanted.get("appearance") or native.get("appearance"),
        "unique": wanted.get("unique"),
        "action": wanted.get("action"),
    }
    return ",".join(f"{name}={value}" for name, value in fields.items() if value is not None)


def build(matrix, root):
    crystal, entries = Crystal(root), callbacks()
    with open(matrix, encoding="utf-8", newline="") as source:
        rows = list(csv.DictReader(source, delimiter="\t", quoting=csv.QUOTE_NONE))
    jumps = {point(r, "from"): point(r, "to") for r in rows if r["kind"] == "map"}
    table, left = [], []
    for row in rows:
        start, end = point(row, "from"), point(row, "to")
        if not start:
            left.append((row["id"], row["game_status"]))
            continue
        kind, trigger = row["kind"], row["trigger"]
        out = dict.fromkeys(COLUMNS, "")
        need, blocked, text, entry = [], [], "", None
        hops = {start}
        if kind == "map":
            # Every teleport on the way moves him on: tile.cpp:1587, movement/teleport.cpp:83.
            while end in jumps and end not in hops:
                hops.add(end)
                end = jumps[end]
        if kind == "callback":
            entry = entries[re.sub(r"(#\d+|@remote|#station\d+)+$", "", row["id"])]
            cited = SCRIPT.findall(" ".join(map(str, entry.get("sources") or [])) + " " + row["source"])
        else:
            cited = SCRIPT.findall(row["source"])
        proof = crystal.landing(start, end, cited)
        if proof:
            text = crystal.text[proof[0]]
        shown, pushed, words = script(text, trigger, end) if text else (None, None, set())
        cues, back_cues, cue_oracle = [], [], "crystal"
        words_to, tile = "", ""
        if kind == "map":
            effect = crystal.items.get(int(row["item"]))
            cues = [f"from:{ITEM_EFFECTS[effect]}", f"to:{ITEM_EFFECTS[effect]}"] if effect else []
        elif shown is not None and not any("?" in cue for cue in shown):
            cues = sorted(shown)
        elif entry:
            cue_oracle = "own"
            effects = entry.get("effects")
            effects = effects if isinstance(effects, dict) else {}
            if effects.get("teleport_effect"):
                cues = [f"to:{effects['teleport_effect']}"]
                if effects.get("teleport_departure_effect"):
                    place = "from" if trigger == "step_in" else "stand"
                    cues.insert(0, f"{place}:{effects['teleport_effect']}")
        else:
            cue_oracle = "own"
        if entry:
            need, blocked = seeds(entry)
            words_to = row["refusal_text"]
            if words and not words_to and len(words) == 1:
                words_to = next(iter(words))
            back_cues = sorted(cue for cue in pushed or [] if "?" not in cue)
            if row["refusal_x"] and point(row, "refusal") != start:
                tile = show(point(row, "refusal"))
            elif trigger != "step_in" or pushed is not None or entry.get("return_on_failure"):
                tile = "stand"
            else:
                tile = "from"
            if "getTemplePosition()" in text and "shrine_exit" in proof[0]:
                tile = "temple"
            if row["defect"].startswith("party lever"):
                blocked = blocked or ["every station of the party lever must be taken"]
        elif kind == "native":
            words_to, tile = row["refusal_text"], "stand"
            if "level>=" in row["condition"]:
                need.append("level=" + re.search(r"level>=(\d+)", row["condition"])[1])
            if row["id"].endswith("soul-war-reward"):
                blocked.append("needs a victory over Goshnar's Megalomania")
            elif "feroxa" in row["id"] or "nightmare" in row["id"]:
                blocked.append(re.search(r'"(.*)"', row["condition"])[1])
            elif "soul war access" in row["condition"]:
                blocked.append("needs the Soul War access of its quest")
        elif kind == "crystal_only":
            for prefix, (wants, refusal, why) in MISSING.items():
                if row["id"].startswith(prefix):
                    need, blocked = list(wants), [why] if why else []
                    if refusal:
                        words_to, tile, cues_text = refusal
                        back_cues = cues_text.split(",") if cues_text else []
        out.update(
            id=row["id"].removeprefix("oteryn:"), kind=kind, trigger=trigger, to=show(end), effects=",".join(cues),
            effect_oracle=cue_oracle, oracle="crystal" if proof else "own",
            source=f"{proof[0]}:{proof[1]}" if proof else row["source"].split(" | ")[0],
            refuse_text=words_to if tile else "", refuse_to=tile if need or blocked else "",
            refuse_effects=",".join(back_cues), seeds=";".join(dict.fromkeys(need)),
            selector=selector(entry) if entry else "", blocked="; ".join(blocked),
        )
        out["from"] = show(start)
        if out["refuse_to"]:
            known = kind == "crystal_only" or pushed is not None or tile == "temple"
            out["refuse_oracle"] = "crystal" if known or words_to and words_to in text else "own"
        else:
            out["refuse_text"] = out["refuse_effects"] = ""
        for boss, statue in STATUES.items():
            if row["id"].endswith("key-" + boss):
                out["selector"] = f"appearance={statue}"
        if row["id"].startswith("missing/roshamuul-prison-golden"):
            # actions/roshamuul/prison/golden.lua:14: the key goes on the lever tile, the player
            # stands on the first of five places and lands on the place that belongs to it.
            out.update({"from": "33607,32362,11", "to": "33526,32341,12"}, selector="at=33606/32362/11")
        table.append(out)
    table.sort(key=lambda r: (("map", "callback", "native", "crystal_only").index(r["kind"]), r["id"]))
    seen = {}
    for row in table:
        seen[row["id"]] = seen.get(row["id"], 0) + 1
        if seen[row["id"]] > 1:
            row["id"] += f"#{seen[row['id']]}"
    ways_back(table)
    return table, left


def ways_back(table):
    """Names the way back on the first teleport of every pair."""
    near = lambda a, b, n: a[2] == b[2] and abs(a[0] - b[0]) <= n and abs(a[1] - b[1]) <= n
    free = [
        (tuple(map(int, r["from"].split(","))), tuple(map(int, r["to"].split(","))), r)
        for r in table
        if r["trigger"] == "step_in" and r["kind"] in ("map", "callback", "native") and not r["blocked"]
        and all(seed.split("=")[0] in ("level", "premium") for seed in r["seeds"].split(";") if seed)
    ]
    taken = set()
    for start, end, row in free:
        if row["id"] in taken:
            continue
        found = [
            (abs(a[0] - end[0]) + abs(a[1] - end[1]), other)
            for a, b, other in free
            if other is not row and near(a, end, 7) and near(b, start, 10)
        ]
        if found:
            other = min(found, key=lambda pair: (pair[0], pair[1]["id"]))[1]
            row["back"] = f"{other['from']}>{other['to']}"
            taken.add(other["id"])


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--matrix", required=True)
    args.add_argument("--crystal", required=True, type=Path)
    args.add_argument("--check", action="store_true")
    args = args.parse_args()
    table, left = build(args.matrix, args.crystal)
    lines = ["\t".join(COLUMNS)] + ["\t".join(r[c] for c in COLUMNS) for r in table]
    if any("\n" in line or len(line.split("\t")) != len(COLUMNS) for line in lines):
        sys.exit("a cell holds a tab or a line break")
    text = "\n".join(lines) + "\n"
    print(len(table), "rows", dict(Counter((r["kind"], r["oracle"]) for r in table)))
    print("effects", dict(Counter((r["kind"], r["effect_oracle"], r["effects"]) for r in table).most_common(25)))
    print("refusals", sum(bool(r["refuse_to"]) for r in table), "with text", sum(bool(r["refuse_text"]) for r in table))
    print("ways back", sum(bool(r["back"]) for r in table), "blocked", sum(bool(r["blocked"]) for r in table))
    for name, why in left:
        print("without a known trigger tile:", name, why)
    if args.check:
        if TABLE.read_text(encoding="utf-8") != text:
            sys.exit(f"{TABLE} is stale")
    else:
        TABLE.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()

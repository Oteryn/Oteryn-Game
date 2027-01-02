#!/usr/bin/env python3
"""Write a33_use.tsv: what using, turning, breaking, eating, stepping on or throwing at the things
fixed on the map does in Crystal 201189f8.

The ids, results, texts and times come from the Crystal scripts and items.xml; the counts of placed
things only choose the ids. The test finds a sample of each id in the served map by itself.

  python3 -I a33_use.py --mapids use_work/mapids.json --crystal CRYSTAL [--check]
"""

import argparse
import json
import pathlib
import re
import sys
import xml.etree.ElementTree as ElementTree

COLUMNS = "family name tool before after product ground effect text back note source".split()
# Crystal's names with the numbers that our own cue data uses for them; src/utils is not in the copy.
POFF, HITAREA, MAGIC_GREEN = 3, 10, 15
NOTES = {"CONST_ME_SOUND_GREEN": 19, "CONST_ME_SOUND_RED": 20, "CONST_ME_SOUND_YELLOW": 22,
         "CONST_ME_SOUND_BLUE": 24}
TRASH = {"redspark": 1, "bluebubble": 2, "poff": 3, "greenbubble": 9, "fire": 16}
ACTIONS = "data/scripts/actions/"
GLOBAL = "data-global/scripts/"
TOOLS = GLOBAL + "lib/register_actions.lua"
FALLS = {"down": "0/0/1", "north": "0/-1/-1", "south": "0/1/-1", "east": "1/0/-1",
         "west": "-1/0/-1", "southalt": "0/2/-1", "eastalt": "2/0/-1"}


class Crystal:
    def __init__(self, root):
        self.root = pathlib.Path(root)
        self.items = {}
        tree = ElementTree.parse(self.root / "data/items/items.xml")
        for node in tree.getroot().iter("item"):
            fields = {
                child.get("key").lower(): child.get("value")
                for child in node
                if child.tag == "attribute"
            }
            first = int(node.get("id") or node.get("fromid"))
            last = int(node.get("id") or node.get("toid"))
            for number in range(first, last + 1):
                self.items[number] = (node.get("name") or "", fields)

    def read(self, path):
        return (self.root / path).read_text(encoding="utf-8", errors="replace")

    def line(self, path, needle):
        """`path:line` of the first line with the needle; a moved script stops the run."""
        for number, text in enumerate(self.read(path).splitlines(), 1):
            if needle in text:
                return f"{path}:{number}"
        sys.exit(f"{path} no longer holds {needle!r}")

    def pairs(self, path):
        """Every `[id] = id` of a script that is not commented out."""
        text = re.sub(r"--.*", "", self.read(path))
        return {int(a): int(b) for a, b in re.findall(r"\[(\d+)\]\s*=\s*(\d+)", text)}

    def field(self, number, name):
        return self.items.get(number, ("", {}))[1].get(name)

    def back(self, number, origin):
        """Seconds until the changed thing is the first one again, where its decay says so."""
        seconds, step, seen = 0, number, set()
        while step not in seen and self.field(step, "decayto") not in (None, "0"):
            seen.add(step)
            seconds += int(self.field(step, "duration") or 0)
            step = int(self.field(step, "decayto"))
            if step == origin:
                return seconds
        return ""


def build(crystal, placed):
    rows = []

    def add(family, before, after, source, **more):
        name = more.pop("name", f"{family}-{before}")
        row = dict.fromkeys(COLUMNS, "")
        row.update(family=family, name=name, before=before, after=after, source=source, tool=0)
        row.update(more)
        rows.append(row)

    # Lamps, torches, ovens, tables and the rest: both poses are in the map, both are tried.
    decay = ACTIONS + "items/decay_to.lua"
    voices = dict(re.findall(r'\[(\d+)\]\s*=\s*"([^"]+)"', crystal.read(decay)))
    switches = crystal.pairs(decay)
    at = {number: crystal.line(decay, f"[{number}] = {after}") for number, after in switches.items()}
    trap = GLOBAL + "actions/other/trap.lua"
    switches[3482] = 3481
    at[3482] = crystal.line(trap, "item:transform")
    for number, (_, fields) in crystal.items.items():
        if "transformonuse" in fields and number not in switches:
            switches[number] = int(fields["transformonuse"])
            at[number] = f"data/items/items.xml id {number} transformOnUse"
    windows = "data/libs/tables/windows.lua"
    for a, b in re.findall(
        r"openWindow\s*=\s*(\d+)\s*,\s*closedWindow\s*=\s*(\d+)", crystal.read(windows)
    ) or [
        (b, a)
        for a, b in re.findall(
            r"closedWindow\s*=\s*(\d+)\s*,\s*openWindow\s*=\s*(\d+)", crystal.read(windows)
        )
    ]:
        for before, after in ((a, b), (b, a)):
            # windows.lua:46-57 takes the first row that names the window.
            if int(before) not in switches:
                switches[int(before)] = int(after)
                at[int(before)] = crystal.line(windows, before)
    # Crystal leaves one pair of Venore street lamps out; TibiaWiki "Street Lamp (Venorean)" and
    # "(Venorean Lit)" say USE turns it on and off like the other.
    for before, after in ((17410, 17409), (17409, 17410)):
        switches[before] = after
        at[before] = "TibiaWiki Street Lamp (Venorean)"
    for before, after in sorted(switches.items()):
        if before in placed:
            add("switch", before, after, at[before],
                # What the next use makes of it, to put the sample back.
                product=switches.get(after, ""),
                effect=f"at:{POFF}" if before == 3482 else "",
                text=voices.get(str(before), ""), back=crystal.back(after, before))

    for before in sorted(crystal.items):
        target = crystal.field(before, "rotateto")
        if target and before in placed:
            # The way round, until the first pose comes back.
            chain, step = [], before
            while crystal.field(step, "rotateto") and step not in chain:
                chain.append(step)
                step = int(crystal.field(step, "rotateto"))
            add("rotate", before, "/".join(map(str, chain[1:] + [step])),
                f"src/game/game.cpp:4564 items.xml id {before} rotateTo")

    add("rotate_refused", 0, 0, "src/game/game.cpp:4521", name="rotate-unique",
        text="Sorry, not possible.")

    bush = ACTIONS + "items/blueberry_bush.lua"
    add("tool", 3699, 3700, crystal.line(bush, "item:transform(3700)"), name="pick-blueberries",
        ground="3588*3", back=crystal.back(3700, 3699))
    for name, tool, before, after, needle, more in (
        ("machete-grass-3702", 3308, 3702, 3701, "target.itemid - 1", {}),
        ("machete-spice-17153", 3308, 17153, 17151, "17151 or", {}),
        ("machete-wood-3635", 3308, 3635, 0, "target:remove()", {"effect": f"at:{POFF}"}),
        ("machete-reed-30623", 3308, 30623, 30624, "target:transform(30624)", {"ground": "30975*1"}),
        ("scythe-reed-30623", 3453, 30623, 30624, "target:transform(30624)", {"ground": "30975*1"}),
        ("scythe-wheat-3653", 3453, 3653, 3651, "target:transform(3651)", {"ground": "3605*1"}),
        ("pick-stone-593", 3456, 593, 594, "target:transform(594)", {"effect": f"at:{HITAREA}"}),
        ("pick-stone-606", 3456, 606, 615, "target:transform(615)", {"effect": f"at:{HITAREA}"}),
        ("pick-stone-608", 3456, 608, 609, "target:transform(609)", {"effect": f"at:{HITAREA}"}),
        ("pick-stone-867", 3456, 867, 868, "target:transform(868)", {"effect": f"at:{HITAREA}"}),
        ("pick-stone-21341", 3456, 21341, 21342, "target:transform(21342)", {"effect": f"at:{HITAREA}"}),
    ):
        if before in placed:
            back = crystal.back(after, before) if after else ""
            # Six hours are beyond a test; the change and its effect are checked.
            add("tool", before, after, crystal.line(TOOLS, needle), name=name, tool=tool,
                back=back if back and back <= 1200 else "", **more)
    fruits = re.search(r"local fruits = \{([^}]*)\}", crystal.read(TOOLS)).group(1)
    for fruit in map(int, re.findall(r"\d+", fruits)):
        if fruit in placed:
            add("tool", fruit, 0, crystal.line(TOOLS, "player:removeItem(6277, 1)"),
                name=f"knife-fruit-{fruit}", tool=3469, product="6278*1", effect=f"me:{MAGIC_GREEN}",
                note="carry=6277*1")
    for before in (16306, 8716, 15047, 16300):
        # The digging timeout of a week is one for all swamps: every later dig shows a puff.
        add("swamp", before, before, crystal.line(TOOLS, "17950, 15047"), tool=3457,
            effect="at:9", note=f"later={POFF}",
            text="|".join(f"You dug up a {crystal.items[i][0]}." for i in (3998, 3028, 17858)),
            product="3998*1|3028*1|17858*1")
    vein = crystal.line(TOOLS, "target.itemid == 22075")
    add("vein", 22075, "4464", vein, tool=3456, product="22058*1", back=600, text="|".join((
        "Even after a thorough and frustrating search you could not find enough liquified silver"
        " in this vein to fill a flask.",
        "Carefully you gather some of the liquified silver from this vein in a small flask."
        " You now feel strangely affected to the moon.",
        "You are still exhausted from earlier attempts. Getting liquid silver out of the mountain"
        " needs concentration and a steady hand.")))
    chest = crystal.line(TOOLS, "target.itemid == 19068")
    # CONST_ME_BLUE_FIREWORKS and CONST_ME_WHITE_SMOKES have no number in the copy.
    add("squelcher", 19068, 19068, chest, tool=7452, product="16251*1", note="at=33276/31797/6",
        text="Success! Within the chest, you discover the fabled golem grench."
             "|The spiked squelcher vanishes into the chest's abyss.")

    # One blow breaks with the chance attack / 80, so the test swings the heaviest listed weapon.
    destroy = GLOBAL + "actions/other/destroy.lua"
    block = re.search(r"weaponIds = \{(.*?)\}", crystal.read(destroy), re.S).group(1)
    weapons = [int(n) for n in re.findall(r"^\s*(\d+)", block, re.M)]
    weapon = max(
        (n for n in weapons if crystal.field(n, "attack") and not crystal.field(n, "decayto")
         and not crystal.field(n, "charges")
         and crystal.field(n, "weapontype") in ("sword", "axe", "club")),
        key=lambda n: (int(crystal.field(n, "attack")), -n),
    )
    cut = re.search(r"local cutItems = \{(.*?)\n\}", crystal.read(TOOLS), re.S).group(1)
    for before, after in sorted((int(a), int(b)) for a, b in re.findall(r"\[(\d+)\] = (\d+)", cut)):
        if before in placed:
            add("break", before, after, crystal.line(TOOLS, f"[{before}] = {after}"), tool=weapon,
                effect=f"at:{POFF}", note=f"attack={crystal.field(weapon, 'attack')}")

    foods = ACTIONS + "items/foods.lua"
    for number, seconds, word in re.findall(
        r'\[(\d+)\] = \{ (\d+), "([^"]+)" \}', crystal.read(foods)
    ):
        if int(number) in placed:
            add("food", int(number), 0, crystal.line(foods, f"[{number}] ="), text=word,
                note=f"sound=2803,seconds={int(seconds) * 12}")

    mirror = ACTIONS + "objects/wall_mirror.lua"
    sayings = re.findall(r'^\t"(.*)",$', crystal.read(mirror), re.M)
    for before in re.findall(r"\d+", re.search(r"wallMirror:id\((.*?)\)", crystal.read(mirror)).group(1)):
        if int(before) in placed:
            add("mirror", int(before), int(before), crystal.line(mirror, "player:say(setting"),
                text="|".join(sayings), note="Don't be so vain about your appearance.")
    music = GLOBAL + "actions/other/music.lua"
    for number, effect in re.findall(r"^\t\[(\d+)\] = (CONST_ME_\w+)", crystal.read(music), re.M):
        if int(number) in placed:
            add("music", int(number), int(number), crystal.line(music, f"[{number}] ="),
                effect=f"at:{NOTES[effect]}")

    traps = "data/scripts/movements/trap.lua"
    for number, body in re.findall(r"^\t\[(\d+)\] = \{(.*)\},$", crystal.read(traps), re.M):
        if int(number) not in placed:
            continue
        after = re.search(r"transformTo = (\d+)", body)
        damage = re.search(r"damage = \{ -(\d+), -(\d+) \}", body)
        add("trap", int(number), after.group(1) if after else number,
            crystal.line(traps, f"[{number}] ="),
            # Stepping off shuts 2146, 2148, 3945 and 44530 again (trap.lua, stepout).
            product=number if after and int(after.group(1)) in (2146, 2148, 3945, 44530) else "",
            note=f"damage={damage.group(1)}-{damage.group(2)}" if damage else "damage=0-0")

    for number, (_, fields) in sorted(crystal.items.items()):
        if fields.get("type") == "trashholder" and number in placed:
            effect = fields.get("effect")
            add("trash", number, number, f"src/items/trashholder.cpp:94 items.xml id {number} effect {effect}",
                effect=f"at:{TRASH[effect]}" if effect else "")

    for direction, shift in FALLS.items():
        ids = sorted(
            (n for n, (_, fields) in crystal.items.items()
             if fields.get("floorchange", "").lower() == direction and n in placed),
            key=lambda n: -placed[n],
        )
        for number in ids[:3]:
            add("fall", number, number, "src/items/tile.cpp:916", note=f"shift={shift}",
                name=f"fall-{direction}-{number}")
    walls = sorted((n for n, (name, fields) in crystal.items.items()
                    if re.fullmatch(r"(stone|brick|wooden|framework)? ?wall", name) and n in placed
                    and not fields.get("floorchange")), key=lambda n: -placed[n])
    for number in walls[:3]:
        add("wall", number, number, "src/items/tile.cpp:855", text="There is not enough room.")
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mapids", required=True)
    parser.add_argument("--crystal", required=True)
    parser.add_argument("--check", action="store_true")
    options = parser.parse_args()
    with open(options.mapids, encoding="utf-8") as source:
        placed = {int(number): count for number, count in json.load(source)["cnt"].items()}
    rows = build(Crystal(options.crystal), placed)
    lines = ["\t".join(COLUMNS)]
    for row in rows:
        values = [str(row[column]) for column in COLUMNS]
        if any("\t" in value or "\n" in value for value in values):
            sys.exit(f"a field of {row['name']} holds a separator")
        lines.append("\t".join(values))
    text = "\n".join(lines) + "\n"
    target = pathlib.Path(__file__).with_suffix(".tsv")
    if options.check:
        if target.read_text(encoding="utf-8") != text:
            sys.exit(f"{target} is not what Crystal gives")
        return
    target.write_text(text, encoding="utf-8")
    counts = {}
    for row in rows:
        counts[row["family"]] = counts.get(row["family"], 0) + 1
    print(counts)


if __name__ == "__main__":
    main()

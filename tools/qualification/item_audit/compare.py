"""Compare every carried Item that the server serves with what the Item should be.

Usage: python3 -I compare.py [-v] [differences.json]
The reference of an Item is the Item page captured from the current Global client; an Item without
a captured page is compared with Crystal (crystal_items.tsv). Prints each kind of difference
with its count and first examples (`-v`: all) as (id, name, ours, reference, source).
"""
import collections
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
ITEMS = ROOT / "content/items/definitions"
CAPTURE = ROOT / "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
SKILLS = {
    "sword fighting": ("SKILL_SWORD", "skillsword"),
    "axe fighting": ("SKILL_AXE", "skillaxe"),
    "club fighting": ("SKILL_CLUB", "skillclub"),
    "distance fighting": ("SKILL_DISTANCE", "skilldist"),
    "fist fighting": ("SKILL_FIST", "skillfist"),
    "shielding": ("SKILL_SHIELD", "skillshield"),
    "magic level": ("MAGIC_LEVEL_POINTS", "magiclevelpoints"),
    "speed": ("SPEED", "speed"),
}
ELEMENTS = {"physical", "fire", "energy", "ice", "earth", "death", "holy"}
SLOTS = {
    "weapon hand": "WEAPON", "both hands": "WEAPON", "shield hand": "SHIELD", "body": "TORSO",
    "head": "HEAD", "neck": "AMULET", "extra slot": "EXTRA", "finger": "RING", "feet": "FEET",
    "container": "CONTAINER", "legs": "LEGS",
}


def known(value):
    while isinstance(value, dict) and value.get("state") == "KNOWN" and "value" in value:
        value = value["value"]
    return None if isinstance(value, dict) and "state" in value else value


def item_id(key):
    match = re.fullmatch(r"oteryn:item\.tibia\.i(\d+)", key or "")
    return int(match[1]) if match else None


def served():
    """The native profile and its later update; the source definition only fills the sections
    that they leave unknown."""
    items = {}
    for name in ("spell-native-profiles.json", "srx1-item-updates.json"):
        for record in json.loads((ITEMS / name).read_bytes())["records"]:
            key = item_id(record["production_binding"]["target"]["key"])
            if key:
                items[key] = (record["admission"]["materializable"], dict(record["semantics"]))
    for path in ITEMS.glob("items-*.json"):
        for record in json.loads(path.read_bytes())["records"]:
            definition = record["definition"]
            key = item_id(definition["identity"]["key"])
            if not key:
                continue
            _, semantics = items.setdefault(key, (False, {}))
            for section, value in definition.get("semantics", {}).items():
                if (semantics.get(section) or {}).get("state", "UNKNOWN") == "UNKNOWN":
                    semantics[section] = value
    return items


def ours(semantics):
    section = lambda name: known(semantics.get(name)) or {}
    weapon, protection = section("weapon"), section("protection")
    elemental = sum(known(e["points"]) or 0 for e in known(weapon.get("elemental")) or [])
    values = {
        "weight": known(section("physical").get("weight")) or 0,
        "attack": (known(weapon.get("attack")) or 0) + elemental,
        "defence": known(weapon.get("defense")) or 0,
        "extra defence": known(weapon.get("extra_defense")) or 0,
        "armor": known(protection.get("armor")) or 0,
        "capacity": known(section("container").get("capacity")) or 0,
    }
    modifiers = {}
    for modifier in known(section("skill_modifiers").get("modifiers")) or []:
        value = known(modifier["parameter"])
        modifiers[modifier["kind"]] = value.get("value") if isinstance(value, dict) else value
    for name, (kind, _) in SKILLS.items():
        values[name] = modifiers.get(kind) or 0
    resistances = collections.Counter()
    for resistance in known(protection.get("resistances")) or []:
        percent = known(resistance["percent"])
        if percent:
            resistances[resistance["kind"].lower()] += percent["numerator"] / percent["denominator"]
    for element in ELEMENTS:
        values["protection " + element] = resistances[element]
    patterns = known(section("equipment").get("patterns")) or []
    values["slot"] = known(patterns[0]["primary_slot"]) if patterns else None
    if patterns:
        values["level"] = known(patterns[0].get("level")) or 0
        vocations = sorted(known(patterns[0].get("vocations")) or [])
        # All five vocations are no restriction; the page then names none.
        values["vocations"] = vocations if len(vocations) < 5 else []
    return values


def captured(basic):
    signed = lambda text: dict(
        (name, int(value)) for name, value in re.findall(r"([a-z ]+?) ([+-]\d+)", text)
    )
    defence = [int(part) for part in re.findall(r"[+-]?\d+", basic.get("Defence", "0"))]
    values = {
        "weight": round(float(basic.get("Weight", "0 oz").split()[0]) * 100),
        "defence": defence[0],
        "extra defence": defence[1] if len(defence) > 1 else 0,
        "armor": int(basic.get("Armor", 0)),
        "capacity": int(basic.get("Capacity", 0)),
        "slot": SLOTS.get(basic.get("Body Position")),
        "level": int(basic.get("Required Level", 0)),
        "vocations": sorted(
            v.strip().upper().removesuffix("S").replace("PLAYERS WITHOUT VOCATION", "NONE") for v in basic.get("Vocations", "").split(",") if v
        ),
    }
    attack = basic.get("Attack", "0")
    if not re.search("chance|field|attack", attack):
        values["attack"] = sum(int(part) for part in re.findall(r"\d+", attack))
    boosts, protection = signed(basic.get("Skill Boost", "")), signed(basic.get("Protection", ""))
    boosts = {name.strip(): value for name, value in boosts.items()}
    protection = {name.strip(): value for name, value in protection.items()}
    values.update((name, boosts.get(name, 0)) for name in SKILLS)
    values.update(("protection " + name, protection.get(name, 0)) for name in ELEMENTS)
    return values


def crystal(attributes):
    number = lambda name: int(float(attributes.get(name) or 0))
    values = {
        "weight": number("weight"),
        "attack": number("attack") + sum(
            int(v) for k, v in attributes.items() if re.fullmatch("element(fire|ice|earth|energy|death|holy)", k)
        ),
        "defence": number("defense"),
        "extra defence": number("extradef"),
        "armor": number("armor"),
        "capacity": number("containersize"),
    }
    values.update((name, number(key)) for name, (_, key) in SKILLS.items())
    for element in ELEMENTS:
        values["protection " + element] = number("absorbpercent" + element) + (
            number("absorbpercentpoison") if element == "earth" else 0
        )
    return values


def main():
    donor = {}
    for line in (HERE / "crystal_items.tsv").read_text(encoding="utf-8").splitlines():
        if line and line[0] != "#":
            key, name, use, *attributes = line.split("\t")
            donor[int(key)] = (name, crystal(dict(a.split("=", 1) for a in attributes)))
    pages = {}
    for line in CAPTURE.read_text(encoding="utf-8").splitlines():
        if line.strip():
            page = json.loads(line)
            pages[page["id"]] = (page["name"], captured(page["basic"]))
    differences = collections.defaultdict(list)
    count = collections.Counter()
    for key, (materializable, semantics) in sorted(served().items()):
        if known((known(semantics.get("physical")) or {}).get("pickupable")) is not True:
            continue
        source = "capture" if key in pages else "crystal" if key in donor else None
        count[source] += 1
        name = known((known(semantics.get("presentation")) or {}).get("name"))
        if not materializable:
            differences["not materializable"].append((key, name))
        if source is None:
            continue
        expected_name, reference = pages.get(key) or donor[key]
        bare = lambda text: re.sub("^(an?|the) ", "", (text or "").lower())
        if bare(name) != bare(expected_name):
            differences["name"].append((key, name, name, expected_name, source))
        values = ours(semantics)
        for field, expected in reference.items():
            if field in values and values[field] != expected:
                differences[field].append((key, name, values[field], expected, source))
    print("carried items by reference:", dict(count))
    for kind, rows in sorted(differences.items()):
        print(kind, len(rows), rows if "-v" in sys.argv else rows[:7])
    for path in sys.argv[1:]:
        if path != "-v":
            Path(path).write_text(json.dumps(differences), encoding="utf-8")


if __name__ == "__main__":
    main()

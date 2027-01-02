"""Items: every attribute of Crystal's items.xml, and the flags of its appearances.dat, against our item data.

The served values come from tools/qualification/item_audit (the native profile, its later update, then
the definition shards). The item page captured from the Global client is the decision record: our
value is deliberate when that page states it.
"""
import collections
import json
import re
import sys
from pathlib import Path

from common import Evidence, Report, fresh, slug

sys.path.append(str(Path(__file__).resolve().parents[1] / "item_audit"))
from compare import ELEMENTS, captured, item_id, known, served  # noqa: E402

NATIVE = "content/items/definitions/spell-native-profiles.json"
LATER = "content/items/definitions/srx1-item-updates.json"
PROFILES = (NATIVE, LATER, "content/items/exact-custody-facts.json", "content/craft/runtime-item-profiles.json")
PAGES = "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
XML = "data/items/items.xml"
DAT = "data/items/appearances.dat"

MODIFIERS = {
    "speed": "SPEED", "skillsword": "SKILL_SWORD", "skillaxe": "SKILL_AXE", "skillclub": "SKILL_CLUB",
    "skilldist": "SKILL_DISTANCE", "skillfist": "SKILL_FIST", "skillshield": "SKILL_SHIELD",
    "magiclevelpoints": "MAGIC_LEVEL_POINTS", "criticalhitchance": "CRITICAL_HIT_CHANCE",
    "criticalhitdamage": "CRITICAL_HIT_DAMAGE", "lifeleechamount": "LIFE_LEECH_AMOUNT", "lifeleechchance": "LIFE_LEECH_CHANCE",
    "manaleechamount": "MANA_LEECH_AMOUNT", "manaleechchance": "MANA_LEECH_CHANCE", "healthgain": "HEALTH_GAIN",
    "healthticks": "HEALTH_TICKS", "managain": "MANA_GAIN", "manaticks": "MANA_TICKS", "mantra": "MANTRA",
    "cleavepercent": "CLEAVE_PERCENT", "reflectdamage": "REFLECT_DAMAGE", "perfectshotdamage": "PERFECT_SHOT_DAMAGE",
    "perfectshotrange": "PERFECT_SHOT_RANGE", "magicshieldcapacityflat": "MAGIC_SHIELD_CAPACITY_FLAT",
    "magicshieldcapacitypercent": "MAGIC_SHIELD_CAPACITY_PERCENT", "suppressdrunk": "SUPPRESS_DRUNK",
    "suppressdrown": "SUPPRESS_DROWN", "manashield": "MANA_SHIELD", "invisible": "INVISIBILITY", "elementalbond": "ELEMENTAL_BOND",
}
MODIFIERS |= {element + "magiclevelpoints": element.upper() + "_MAGIC_LEVEL_POINTS" for element in
              ("fire", "energy", "ice", "earth", "holy", "death", "healing")}
HUNDREDTHS = {"criticalhitchance", "criticalhitdamage", "lifeleechamount", "lifeleechchance", "manaleechamount", "manaleechchance"}
# Crystal writes some of these as whole percents and some as hundredths; both spellings are the same value.
ABSORB = {name: name for name in (*ELEMENTS, "lifedrain", "manadrain", "drown")} | {"poison": "earth"}
FAMILIES = {
    "life leech": "LIFE_LEECH", "mana leech": "MANA_LEECH", "critical hit": "CRITICAL_HIT", "elemental damage": "ELEMENTAL_DAMAGE",
    "paralysis removal": "PARALYSIS_REMOVAL", "increase capacity": "INCREASE_CAPACITY", "increase speed": "INCREASE_SPEED",
}
FAMILIES |= {f"skillboost {name}": f"SKILL_{name.upper().replace(' ', '_')}" for name in
             ("sword", "axe", "club", "distance", "fist", "shielding", "magic level")}
FAMILIES |= {f"elemental protection {name}": f"PROTECTION_{name.upper()}" for name in ("holy", "death", "ice", "earth", "energy", "fire")}
SLOTS = {
    "hand": "WEAPON", "two-handed": "WEAPON", "armor": "TORSO", "body": "TORSO", "head": "HEAD", "shield": "SHIELD", "necklace": "AMULET",
    "ring": "RING", "feet": "FEET", "backpack": "CONTAINER", "legs": "LEGS", "ammo": "EXTRA", "right-hand": "SHIELD",
}
KINDS = {"magicfield": "MAGIC_FIELD", "trashholder": "TRASH_HOLDER"}
FLUIDS = {"water": 1, "wine": 2, "beer": 3, "mud": 4, "blood": 5, "slime": 6, "rum": 13, "lemonade": 12}
# Attributes that only steer the engine, the editor or the analyser and have no value a player meets.
IGNORED = {
    "primarytype", "script", "showattributes", "showduration", "showcount", "showcharges", "loottype", "script/weapontype", "bedpartof", "script/breakchance",
    "leveldoor", "bedpart", "blocking", "movable", "pickupable",
    "script/action", "script/eventtype", "script/unproperly", "script/chain", "script/slot", "script/level", "script/vocation",
    "slottype", "weapontype", "type/rate", "field", "field/ticks", "field/count", "field/start", "field/damage", "script/mana",
    "script/fromdamage", "script/todamage", "script/wandtype", "absorbpercentdrown", "runespellname",
}


NOTES = {
    "shoottype": "no data of ours ties a weapon to a missile",
    "meleeattackeffect": "no data of ours ties a weapon to a hit effect",
}


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        value |= (byte & 127) << shift
        at, shift = at + 1, shift + 7
        if byte < 128:
            return value, at


def message(data):
    """The fields of one protobuf message: number -> last value (an int or bytes)."""
    found, at = {}, 0
    while at < len(data):
        key, at = varint(data, at)
        if key & 7 == 0:
            found[key >> 3], at = varint(data, at)
        else:
            size, at = varint(data, at) if key & 7 == 2 else ({1: 8, 5: 4}[key & 7], at)
            found[key >> 3] = data[at:at + size]
            at += size
    return found


def appearance_flags(data):
    """Object id -> the flags that decide how an item behaves."""
    result, at = {}, 0
    while at < len(data):
        key, at = varint(data, at)
        size, at = varint(data, at)
        if key == 10:  # Appearances.object
            entry = message(data[at:at + size])
            flags = message(entry.get(3, b""))
            tier = message(flags[48]).get(1, 0) if isinstance(flags.get(48), bytes) else 0
            result[entry.get(1)] = {
                "stackable": bool(flags.get(6)), "pickupable": bool(flags.get(18)), "movable": not flags.get(14),
                "blocks movement": bool(flags.get(13)), "classification": tier, "container": bool(flags.get(5)),
            }
        at += size
    return result


def number(text):
    try:
        value = float(text)
        return int(value) if value == int(value) else value
    except (TypeError, ValueError):
        return text


class Their:
    """One `<item>` element: lower-case attribute path -> (value, line is the element's)."""

    def __init__(self, node, line):
        self.line, self.name, self.article, self.values = line, node.get("name"), node.get("article") or "", {}
        self.fill(node, "")

    def fill(self, node, prefix):
        for child in node:
            if child.get("key"):
                path = prefix + child.get("key").lower()
                self.values.setdefault(path, child.get("value"))
                self.fill(child, path + "/")

    def get(self, name, default=None):
        return number(self.values[name]) if name in self.values else default


class Our:
    def __init__(self, semantics, profile):
        self.semantics, self.profile = semantics, profile or {}
        self.modifiers = {}
        for modifier in known(self.section("skill_modifiers").get("modifiers")) or []:
            value = known(modifier["parameter"])
            value = value.get("value") if isinstance(value, dict) else value
            self.modifiers[modifier["kind"]] = value["numerator"] / value["denominator"] if isinstance(value, dict) else value
        self.pattern = next(iter(known(self.section("equipment").get("patterns")) or []), {})
        self.transforms = {}
        for target in known(self.section("use_transform").get("targets")) or []:
            self.transforms[target["kind"]] = item_id((known(target.get("target")) or {}).get("key"))

    def section(self, name):
        value = known(self.semantics.get(name))
        return value if isinstance(value, dict) else {}

    def fact(self, section, name):
        return known(self.section(section).get(name))

    def states(self, section, name):
        """False when our record says that it does not know the value."""
        whole = self.semantics.get(section) or {"state": "UNKNOWN"}
        part = self.section(section).get(name)
        return whole.get("state") == "NOT_APPLICABLE" or isinstance(part, dict) and part.get("state") != "UNKNOWN"


def split_vocations(text):
    found = {slug(part.split(";")[0]) for part in re.split(r",", text or "") if part.strip()}
    return tuple(sorted({"elite_knight": "knight", "royal_paladin": "paladin", "master_sorcerer": "sorcerer",
                         "elder_druid": "druid", "exalted_monk": "monk"}.get(name, name) for name in found))


def side_tables(root):
    """Facts that live outside the definitions."""
    tables = collections.defaultdict(dict)
    folder = root / "content/items"
    for entry in fresh(folder / "look-names.json")["names"]:
        for first, last in entry["ids"]:
            for key in range(first, last + 1):
                tables["name"][key] = (entry["article"], entry["name"])
    for record in fresh(folder / "ranged-profiles.json")["records"]:
        tables["ranged"][item_id(record["item"]["key"])] = record["profile"]
    for record in fresh(folder / "readable-profiles.json")["records"]:
        tables["readable"][item_id(record["item"]["key"])] = record["facts"]
    for record in fresh(folder / "writable-profiles.json")["records"]:
        tables["writable"][item_id(record["item"]["key"])] = record
    for first, last, fluid in fresh(folder / "fluid-actions.json")["sources"]:
        for key in range(first, last + 1):
            tables["fluid"][key] = fluid
    for first, last, target in fresh(root / "content/houses/furniture.json")["wrap_transforms"]:
        for key in range(first, last + 1):
            tables["wrap"][key] = target
    for first, second in fresh(folder / "furniture-switches.json")["pairs"]:
        tables["switch"][first] = second
    for pair in fresh(root / "content/houses/static-rotations.json").values():
        tables["rotate"][pair[0]] = pair[1]
    for pair in fresh(root / "tools/content-schema/native-gameplay/house-decoration-actions.json")["native_transforms"]:
        tables["rotate" if pair["kind"] == "ROTATE" else "switch"].setdefault(pair["item_id"], pair["target"])
    doors = fresh(root / "content/movement/doors.json")
    for name, rows in doors.items():
        if name.endswith("_doors") or name == "door_pairs":
            for closed, opened, *_ in rows:
                tables["door"][closed] = tables["door"].get(closed) or name
                tables["door"][opened] = tables["door"].get(opened) or name
    for name in ("level_doors",):
        for closed, _, *_ in doors[name]:
            tables["level door"][closed] = True
    for key, rule in fresh(root / "content/combat/ranged-weapons.json")["throwing"]:
        tables["break"][item_id(key)] = rule
    barriers = fresh(folder / "barrier-collision.json")
    for name in ("barriers", "blocks_movement"):
        for key in barriers[name]:
            tables["barrier"][key] = True
    pattern = re.compile(r"(?:item\.tibia\.i|item/)(\d+)\"")
    for path in sorted(folder.glob("*.json")):
        if path.name not in ("look-names.json", "index.json", "aliases.json", "forge-prices.json", "identity-cohorts.json", "native-item-batch.json"):
            for key in set(pattern.findall(path.read_text(encoding="utf-8"))):
                tables["files"].setdefault(int(key), []).append(path.name)
    return tables


def page_evidence(root):
    evidence = Evidence()
    names = {"defence": "defense", "extra defence": "extradef", "capacity": "containersize", "sword fighting": "skillsword",
             "axe fighting": "skillaxe", "club fighting": "skillclub", "distance fighting": "skilldist", "fist fighting": "skillfist",
             "shielding": "skillshield", "magic level": "magiclevelpoints"}
    for number_, line in enumerate((root / PAGES).read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        page = json.loads(line)
        basic, reason = page["basic"], f"the Global client's item page states it: {PAGES}:{number_}"
        facts = {names.get(field, field): value for field, value in captured(basic).items()}
        facts["vocations"] = tuple(value.lower() for value in facts.get("vocations", ()))
        facts = {("absorb " + field.split()[1] if field.startswith("protection ") else field): value for field, value in facts.items()}
        facts["imbuementslot"] = int(basic.get("Imbuement Slots", 0))
        facts["charges"] = int(basic["Total Charges"]) if basic.get("Total Charges", "").isdigit() else None
        facts["description"] = (basic.get("Description") or "").strip(" .")
        facts["classification"] = int(basic.get("Classification", 0))
        facts["elementalbond"] = basic.get("Elemental Bond", "").lower()
        facts["name"] = page["name"].lower()
        facts["mantra"] = int(basic.get("Mantra", 0))
        boosts = basic.get("Skill Boost", "")
        for word, field in (("life leech", "lifeleechamount"), ("mana leech", "manaleechamount"), ("critical hit chance", "criticalhitchance"),
                            ("critical extra damage", "criticalhitdamage")):
            match = re.search(word + r" \+(\d+)", boosts)
            facts[field] = int(match[1]) if match else 0
        for field, value in facts.items():
            if value is not None:
                evidence.add(page["id"], field, value, reason)
    return evidence


def facts(key, mine, their, tables):
    """(field, ours, theirs) for every attribute that Crystal or our record states."""
    value = their.get
    fact = mine.fact
    plain = lambda found: found or 0
    reach = lambda cells: 0 if plain(cells) == 1 else plain(cells)  # One tile is what a melee weapon has anyway.
    ranged = tables["ranged"].get(key, {})
    if fact("physical", "pickupable") is not False:
        yield "weight", plain(fact("physical", "weight")), plain(value("weight"))
    elemental = {part["element"].lower(): known(part["points"]) for part in known(mine.section("weapon").get("elemental")) or []}
    yield "attack", plain(fact("weapon", "attack")) or plain(ranged.get("attack")), plain(value("attack"))
    for element in ("fire", "ice", "earth", "energy", "death", "holy"):
        other = plain(value("element" + element))
        own = plain(elemental.get(element)) or (plain(ranged.get("elemental_attack")) if ranged.get("element", "").lower() == element else 0)
        yield "element" + element, own, other
    yield "defense", plain(fact("weapon", "defense")), plain(value("defense"))
    yield "extradef", plain(fact("weapon", "extra_defense")), plain(value("extradef"))
    yield "armor", plain(fact("protection", "armor")), plain(value("armor"))
    yield "range", reach(fact("weapon", "range") or ranged.get("range_cells")), reach(value("range"))
    for field, name in (("hitchance", "hit_chance"), ("maxhitchance", "max_hit_chance")):
        own = fact("weapon", name)
        share = own["numerator"] / own["denominator"] if isinstance(own, dict) else own
        own = round(100 * share if isinstance(own, dict) and share <= 1 else share) if share else 0
        yield field, plain(own) or plain(ranged.get(name)), plain(value(field))
    weapon = (value("weapontype") or value("script/weapontype") or "").upper()
    weapon = {"AMMO": "AMMUNITION", "MISSILE": "DISTANCE", "": None}.get(weapon, weapon)
    yield "weapontype", fact("weapon", "weapon_type"), weapon
    yield "ammotype", str(fact("weapon", "ammunition") or ranged.get("ammunition") or "").lower(), value("ammotype", "")
    yield "containersize", plain(fact("container", "capacity")), plain(value("containersize"))
    yield "charges", plain(fact("charges", "count")), plain(value("charges"))
    if "duration" in their.values or fact("temporal", "duration"):
        own = plain(fact("temporal", "duration")) / 1000
        if not own and re.match(r"(dead|slain|remains)\b", their.name or ""):
            own = 60  # Corpses without a lifetime stay 60 s: apps/game-server/migrations/1357_instance_corpse_mint.sql:164.
        yield "duration s", own, plain(value("duration"))
        target = fact("temporal", "decay_target")
        yield "decayto", plain(item_id((target or {}).get("key"))), plain(value("decayto"))
        yield "stopduration", bool(fact("temporal", "stop_duration")), bool(value("stopduration"))
    yield "rotateto", plain(mine.transforms.get("ROTATE") or tables["rotate"].get(key)), plain(value("rotateto"))
    yield "wrapableto", plain(mine.transforms.get("WRAP") or tables["wrap"].get(key)), plain(value("wrapableto"))
    if value("transformonuse"):  # Ours without a Crystal value come from scripts, not from items.xml.
        yield "transformonuse", plain(mine.transforms.get("USE") or tables["switch"].get(key)), value("transformonuse")
    yield "transformequipto", plain(mine.transforms.get("EQUIP")), plain(value("transformequipto"))
    yield "transformdeequipto", plain(mine.transforms.get("DEEQUIP")), plain(value("transformdeequipto"))
    yield "destroyto", plain(mine.transforms.get("DESTROY")), plain(value("destroyto"))
    for name, side in (("maletransformto", "occupied_male"), ("femaletransformto", "occupied_female")):
        if fact("bed", "part") or name in their.values and value("type") == "bed":
            other = value(name) or value("maletransformto")
            yield name, plain(item_id((fact("bed", side) or {}).get("key"))), plain(other)
    if value("type") == "bed" or fact("bed", "part"):
        yield "bedpart", fact("bed", "part"), {"pillow": "HEAD", "blanket": "FOOT"}.get(value("bedpart"), value("bedpart"))
        yield "partnerdirection", str(fact("bed", "partner_direction") or "").lower(), value("partnerdirection", "")
    writable, readable = tables["writable"].get(key, {}), tables["readable"].get(key, {})
    yield "maxtextlen", plain(fact("readable_writeable", "max_text_length") or writable.get("max_characters")), plain(value("maxtextlen"))
    yield "writeable", bool(fact("readable_writeable", "writeable") or writable.get("writable") or readable.get("writable")), bool(value("writeable"))
    yield "allowdistread", bool(fact("readable_writeable", "distance_read") or readable.get("distance_read")), str(value("allowdistread", "")).lower() in ("1", "true")
    once = fact("readable_writeable", "write_once_target")
    yield "writeonceitemid", plain(item_id((once or {}).get("key")) or writable.get("source_write_once_id")), plain(value("writeonceitemid"))
    resist = collections.Counter()
    for part in known(mine.section("protection").get("resistances")) or []:
        percent = known(part["percent"])
        if percent:
            resist[part["kind"].lower().replace("_", "")] += percent["numerator"] / percent["denominator"]
    absorb = collections.Counter()
    for name, element in ABSORB.items():
        absorb[element] += plain(value("absorbpercent" + name))
    for element in sorted({*resist, *absorb} - {"drown"}):
        yield "absorb " + element, resist[element], absorb[element]
    for name, kind in MODIFIERS.items():
        other, own = plain(value(name)), plain(mine.modifiers.get(kind))
        own = own.lower() if isinstance(own, str) else own
        if name in HUNDREDTHS and other and own and other == own * 100:
            other = own
        elif name in HUNDREDTHS and other >= 100 and not name.endswith("chance"):
            other = other / 100
        elif name.endswith("leechchance") and other == 100 and not own and mine.modifiers.get(kind.replace("CHANCE", "AMOUNT")):
            continue  # Always leeches: our amount without a chance says the same.
        elif name.endswith("hitchance") and other >= 100:
            other = other / 100
        yield name, int(own) if isinstance(own, bool) else own, other
    yield "imbuementslot", plain(fact("imbuement", "slot_count")), plain(value("imbuementslot"))
    families = {part["family"]: part["tier"] for part in known(mine.section("imbuement").get("allowed_family_tiers")) or []}
    tiers = {"One": 1, "Two": 2, "Three": 3, "Ten": 10}
    theirs = {FAMILIES.get(name.split("/")[1], name.split("/")[1]): value(name) for name in their.values if name.startswith("imbuementslot/")}
    for family in sorted({*families, *theirs}):
        yield f"imbuement {family.lower()}", tiers.get(families.get(family), families.get(family)), theirs.get(family)
    level, needed = fact("use_requirements", "min_level"), value("script/level")
    yield "level", plain(known(mine.pattern.get("level")) or level), plain(needed)
    own = known(mine.pattern.get("vocations")) or fact("use_requirements", "vocations") or []
    own = tuple(sorted({name.lower() for name in own}))
    yield "vocations", own if len(own) < 5 else (), split_vocations(value("script/vocation"))
    slot = value("script/slot") or value("slottype")
    yield "slot", known(mine.pattern.get("primary_slot")), SLOTS.get(slot, slot)
    if value("slottype") == "two-handed" or known(mine.pattern.get("additional_reserved_slots")):
        groups = known(mine.pattern.get("mutually_exclusive_groups")) or []  # A bow shares the hands with a quiver only.
        both = known(mine.pattern.get("additional_reserved_slots")) or "oteryn:equipment-group.non_quiver_left_hand" in groups
        yield "two-handed", bool(both), value("slottype") == "two-handed"
    kind = value("type")
    if not (kind == "door" and key in tables["door"]):
        yield "type", fact("classification", "item_type") if kind else None, KINDS.get(kind, kind.upper()) if kind else None
    if value("leveldoor"):
        yield "leveldoor", "level door" if key in tables["level door"] else None, "level door"
    if value("script/breakchance"):
        rule = tables["break"].get(key)
        yield "breakchance", rule.get("Break") if isinstance(rule, dict) else rule, value("script/breakchance")
    yield "fluidsource", plain(tables["fluid"].get(key)), FLUIDS.get(value("fluidsource"), plain(value("fluidsource")))
    yield "floorchange", fact("transform", "floorchange") or ("in the map" if "floorchange" in their.values else None), value("floorchange") and "in the map"
    attributes = mine.profile.get("attributes", {})
    if attributes:
        yield "blockprojectile", bool(attributes.get("blocks_projectile")), bool(value("blockprojectile"))
    field = attributes.get("field_condition")
    if value("field") or field:
        yield "field", ((field or {}).get("condition") or {}).get("element"), value("field")
    if value("script/fromdamage") is not None:
        yield "wand damage", f"{ranged.get('damage_min')}-{ranged.get('damage_max')}" if ranged.get("damage_max") else None, f"{value('script/fromdamage')}-{value('script/todamage')}"
        yield "wand element", str(ranged.get("element") or "").lower(), value("script/wandtype", "")
        yield "wand mana", plain(ranged.get("mana_per_shot")), plain(value("script/mana"))
    augments = {(entry["spell"].lower(), str(entry["value"])) for entry in attributes.get("spell_augments") or ()}
    theirs = {(name.split("/")[1], str(their.values[name])) for name in their.values if re.fullmatch(r"augments/[^/]+/value", name)}
    own_text = " ".join(entry["inspection"].lower() for entry in mine.profile.get("authoring", {}).get("augments", ()))
    if {name for name, _ in theirs} - {name for name, _ in augments} and not all(name in own_text for name, _ in theirs) or augments and augments != theirs:
        yield "augments", sorted(" ".join(pair) for pair in augments), sorted(" ".join(pair) for pair in theirs)
    yield "description", (fact("presentation", "description") or "").strip(" ."), str(their.values.get("description") or "").strip(" .")


HANDLED = {
    "weight", "attack", "defense", "extradef", "armor", "range", "hitchance", "maxhitchance", "ammotype", "containersize", "charges",
    "duration", "decayto", "stopduration", "rotateto", "wrapableto", "transformonuse", "transformequipto", "transformdeequipto",
    "destroyto", "maletransformto", "femaletransformto", "partnerdirection", "maxtextlen", "writeable", "allowdistread",
    "writeonceitemid", "type", "fluidsource", "floorchange", "blockprojectile", "description", "augments", "imbuementslot", *MODIFIERS,
}


def handled(name):
    return name in HANDLED | IGNORED or name.startswith(("absorbpercent", "element", "imbuementslot/", "augments/"))


def compare(root, crystal, items):
    report = Report(page_evidence(root))
    tables = side_tables(root)
    flags = appearance_flags((crystal / DAT).read_bytes())
    profiles, origin = {}, {}
    for name in PROFILES:
        for record in fresh(root / name)["records"]:
            key = item_id(((record.get("production_binding") or {}).get("target") or {}).get("key"))
            if key:
                profiles[key] = record
                origin[key] = name
    ours = served()
    for key, record in profiles.items():
        if key not in ours:
            ours[key] = (record["admission"]["materializable"], record["semantics"])
    rows = collections.OrderedDict()  # Equal rows of one Crystal element are printed once, with the id range.
    parsed = {}

    def add(key, line, field, own, other, grade, reason, source=XML):
        place = f"content/items/definitions/items-{key // 500 * 500:05d}-{key // 500 * 500 + 499:05d}.json"
        rows.setdefault((line, field, str(own), str(other), grade, source), [own, other, reason, origin.get(key, place), []])[4].append(key)

    for key, (node, line) in sorted(items.by_id.items()):
        their = parsed.get(line) or parsed.setdefault(line, Their(node, line))
        flag = flags.get(key, {})
        if key not in ours:
            if their.name and flag:
                add(key, line, "exists", None, their.name, "gap" if flag["pickupable"] else "unclear",
                    "no definition of ours" if flag["pickupable"] else "no definition of ours; an object that nobody can pick up")
            continue
        admitted, semantics = ours[key]
        mine = Our(semantics, profiles.get(key))
        name = mine.fact("presentation", "name")
        name = name or tables["name"].get(key, ("", ""))[1]
        found = [("name", (name or "").lower(), (their.name or "").lower()), *facts(key, mine, their, tables)]
        if key in tables["name"]:
            found.append(("article", tables["name"][key][0], their.article))
        for path in their.values:
            if not handled(path):
                found.append((path, None, number(their.values[path])))
        for field in ("stackable", "pickupable", "movable"):
            section = "stack" if field == "stackable" else "physical"
            if flag and mine.states(section, field):
                found.append((field, mine.fact(section, field), flag[field] or their.get(field) in (1, "true")))
        if flag and key in profiles:
            forge = (profiles[key].get("authoring", {}).get("forge") or {}).get("classification", 0)
            found.append(("classification", forge, flag["classification"]))
            if "blocks_movement" in profiles[key].get("attributes", {}):
                own = profiles[key]["attributes"]["blocks_movement"] or key in tables["barrier"]
                found.append(("blocks movement", own, flag["blocks movement"] or their.get("blocking") == 1))
        if flag.get("pickupable") and not admitted:
            add(key, line, "can be created", None, their.name, "gap", "our item is not materializable: nobody can receive it", DAT)
        for field, own, other in found:
            report.compared["item", field] += 1
            if own == other or not own and not other or field == "name" and name and their.name and slug(name) == slug(their.name):
                continue
            if field == "range" and key not in profiles and not own:
                continue
            reason = report.evidence.reason(key, field, own)
            source = DAT if field in ("stackable", "pickupable", "movable", "classification", "blocks movement") else XML
            if reason:
                grade = "deliberate"
            elif not own and other:
                named = [file for file in tables["files"].get(key, ()) if file not in ("ranged-profiles.json",)]
                grade, reason = "gap", ("" if key in profiles else "the item is outside the served profile; ") + NOTES.get(field, "we have no value") + (f"; {', '.join(named[:3])} names the item" if named else "")
            else:
                grade, reason = "unclear", "no record states our value" if own and other else "only our data has a value"
            add(key, line, field, own, other, grade, reason, source)
    for (line, field, _, _, grade, source), (own, other, reason, place, keys) in rows.items():
        name = items.name(keys[0]) or "?"
        label = f"i{keys[0]}" if len(keys) == 1 else f"i{keys[0]}-i{keys[-1]} ({len(keys)})"
        report.add("item", f"{label} {name}", field, own, other, place, f"{source}:{line}" if source == XML else f"{source}:object {keys[0]}", grade, reason)
    return report

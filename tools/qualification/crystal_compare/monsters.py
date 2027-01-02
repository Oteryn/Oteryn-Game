"""Monsters: every stat, flag, attack, defence, summon, voice and loot entry."""
import collections
import re
from fractions import Fraction

import lua
from common import (
    MONSTER_RULES, REGISTER, Evidence, Report, fresh, item_id, load, ratio, slug,
)

NATIVE = "content/creatures/definitions/spell-native-profiles.json"
LOOT = "tools/content-schema/native-gameplay/loot-tables.json"
RACES = "content/creatures/definitions/creature-races.json"
BALANCE = "content/creatures/official-balance.json"
SAMPLES = "tools/content-schema/monster-authoring/samples/"
PRIORITY = "docs/agents/evidence/monster-wiki-priority-20261004/"
WIKI_BR = "imports/tibiawiki/facts/creatures/"
ELEMENTS = {
    "LIFEDRAIN": "life_drain", "MANADRAIN": "mana_drain", "DROWN": "drowning",
}
RACE_FLUID = {"venom": "slime", "blood": "blood", "ink": "ink", "chocolate": "chocolate", "candy": "candy"}
FIELD_ITEM = {"firefield": 2118, "poisonfield": 105, "energyfield": 2122}
CONDITION = {
    "bleeding": "bleeding", "fire": "fire", "poison": "poison", "energy": "energy", "drown": "drowning",
    "freezing": "freezing", "dazzled": "dazzled", "cursed": "cursed", "paralyze": "paralyze",
    "haste": "haste", "drunk": "drunk", "feared": "feared", "invisible": "invisible", "rooted": "rooted",
}
WIKI_FIELD = {
    "max_health": "health", "experience": "experience", "armor": "armour", "push_items": "push items",
    "pushable": "pushable", "sense_invisible": "sees invisible", "illusionable": "illusion",
    "flee_health": "run-away health",
}


def element(constant):
    match = re.match(r"COMBAT_(\w+?)(?:DAMAGE)?$", str(constant))
    return ELEMENTS.get(match[1], match[1].lower()) if match else None


def constant(value, prefix):
    """CONST_ME_MAGIC_RED -> magic_red; a missing or switched-off effect is None, a bare number stays one."""
    if isinstance(value, int) and not isinstance(value, bool) and value:
        return value
    if not isinstance(value, str) or value.endswith("_NONE"):
        return None
    return value.removeprefix(prefix).lower()


def binding(value):
    return value.rsplit("/", 1)[-1] if value else None


# -- Crystal


def crystal_monsters(root):
    """Every monster type: (slug, name, relative path, {field: (value, line)})."""
    for path in sorted((root / "data-global/monster").rglob("*.lua")):
        assignments, calls = lua.read(path).scan()
        name = next(
            (c.args[0] for c in calls if c.name == "Game.createMonsterType" and c.args), None
        )
        if not isinstance(name, str) or isinstance(name, lua.Sym):
            continue
        fields = {n[8:]: (v, line) for n, v, line in assignments if n.startswith("monster.")}
        yield slug(name), name, path.relative_to(root).as_posix(), fields


def crystal_attack(table):
    """One entry of monster.attacks or monster.defenses, as monsters.cpp deserializeSpell reads it."""
    get = lambda *names, default=None: lua.literal(table.get(*names)) if lua.literal(table.get(*names)) is not None else default
    name = str(table.get("name", "script", default="?")).lower()
    attack = {
        "line": table.line, "name": name, "interval": get("interval", default=2000),
        "chance": min(get("chance", default=100), 100), "range": get("range", default=0),
        "area": None, "effect": constant(table.get("effect"), "CONST_ME_"),
        "missile": constant(table.get("shootEffect", "shooteffect"), "CONST_ANI_"),
        "target": bool(get("target", default=False)), "element": None, "minimum": None, "maximum": None,
        "operation": None, "duration": None, "speed": None, "condition": None, "total": None, "tick": None,
    }
    radius, length = get("radius", default=0), get("length", default=0)
    if length:
        attack["area"] = f"beam {length} spread {max(0, get('spread', default=0))}"
    if radius:
        attack["area"] = f"circle {radius}"
    if attack["area"] == "circle 1":
        attack["area"] = None
    low, high = get("minDamage"), get("maxDamage")
    if isinstance(low, (int, float)) and isinstance(high, (int, float)):
        # The engine orders the signed pair; a monster heals with positive and hits with negative values.
        attack["minimum"], attack["maximum"] = sorted((abs(int(low)), abs(int(high))))
    nested = table.get("condition")
    if isinstance(nested, lua.Table):
        attack["condition"] = CONDITION.get(slug(str(nested.get("type")).removeprefix("CONDITION_")))
        attack["total"] = abs(lua.literal(nested.get("totalDamage")) or 0) or None
        attack["tick"] = lua.literal(nested.get("interval")) or 2000
    if name == "melee":
        attack.update(element="physical", range=1, area=None, target=None, chance=100)
        if get("attack") and get("skill"):
            attack["minimum"] = None
            attack["maximum"] = f"attack {get('attack')} skill {get('skill')}"
    elif name == "combat":
        attack["element"] = element(table.get("type"))
    elif name == "speed":
        change = max(get("speedChange", default=0), -1000)
        attack["operation"] = "haste" if change > 0 else "paralyze"
        attack["speed"] = Fraction(1000 + change, 1000)
    elif name in ("outfit", "invisible", "drunk"):
        attack["operation"] = name
    elif name in ("soulwars fear", "fear"):
        attack["operation"], attack["spell"] = "feared", slug(name)
    elif name in FIELD_ITEM:
        attack["operation"] = "field " + str(FIELD_ITEM[name])
    elif name == "condition":
        attack["condition"] = CONDITION.get(slug(str(table.get("type")).removeprefix("CONDITION_")))
        if attack["maximum"] is not None:
            attack["total"] = attack["maximum"]
            attack["minimum"] = attack["maximum"] = None
        attack["tick"] = get("tickInterval", default=2000) if attack["total"] else None
    elif name == "effect":
        attack["operation"] = "PresentationOnly"
    else:
        attack["spell"] = slug(name)
    if attack["operation"] in ("haste", "paralyze", "outfit", "invisible", "drunk"):
        attack["duration"] = get("duration", default=10000) or 10000
    elif attack["operation"] == "feared":
        attack["duration"] = get("duration", default=6000) or 6000
    return attack


# -- ours


def our_attacks(entries, abilities, effects, formulas, effect_formula):
    for entry in entries or ():
        key = entry["ability"]["key"]
        details = abilities.get(key)
        attack = {
            "key": key, "interval": entry["interval_ms"],
            "chance": Fraction(entry["chance_ppm"], 10000), "range": 0, "area": None, "effect": None,
            "missile": None, "target": None, "element": None, "minimum": None, "maximum": None,
            "operation": None, "duration": None, "speed": None, "condition": None, "total": None,
            "tick": None, "elements": set(), "incomplete": details is None, "encounter": False,
        }
        match = re.search(r"ability\.spell\.(.+)$", key) or re.search(r"ability/spell/(.+)$", key)
        if match:
            attack["spell"] = match[1]
        if "magnitude" in entry:
            attack["minimum"] = entry["magnitude"]["minimum"]
            attack["maximum"] = entry["magnitude"]["maximum"]
        if details:
            attack["range"] = entry.get("range_tiles", details["range_tiles"])
            attack["target"] = details["needs_target"]
            attack["melee"] = details["kind"] == "Melee"
            attack["encounter"] = "encounter" in details
            area = details.get("area")
            if area:
                shape = area["shape"]
                if shape == "Circle":
                    attack["area"] = None if area["radius_tiles"] == 1 else f"circle {area['radius_tiles']}"
                elif shape == "Beam":
                    attack["area"] = f"beam {area['length_tiles']} spread {area['spread_tiles']}"
                else:
                    attack["area"] = "matrix"
            for part in details.get("effects", ()):
                effect = part["effect"]
                look = effect.get("presentation") or {}
                operation = effect.get("operation")
                if operation is None:
                    profile = effects.get(effect["key"], {})
                    look = profile.get("presentation") or {}
                    formula = formulas.get(effect_formula.get(effect["key"]), {})
                    attack["elements"].add(profile.get("damage_type"))
                    if attack["element"] is None:
                        attack["element"] = profile.get("damage_type")
                        if attack["maximum"] is None and formula.get("formula") == "Range":
                            attack["minimum"], attack["maximum"] = sorted(
                                (abs(formula["minimum"]), abs(formula["maximum"]))
                            )
                        elif attack["maximum"] is None and formula.get("formula") == "MeleeAttackSkill":
                            attack["maximum"] = f"attack {formula['attack']} skill {formula['skill']}"
                elif operation["operation"] == "Condition":
                    condition = operation["condition"]
                    kind = condition.get("condition_type")
                    damage = condition.get("damage_over_time")
                    if damage:
                        attack["condition"] = kind
                        attack["total"] = damage.get("total_maximum")
                        attack["tick"] = damage.get("tick_interval_ms")
                    else:
                        attack["operation"] = kind
                        attack["duration"] = operation.get("duration_ms")
                        speed = formulas.get((condition.get("speed_formula") or {}).get("key"))
                        if speed:
                            attack["speed"] = ratio(speed["maximum_multiplier"])
                elif operation["operation"] == "AppearanceTransform":
                    attack["operation"], attack["duration"] = "outfit", operation.get("duration_ms")
                elif operation["operation"] == "CreateItem":
                    attack["operation"] = f"field {item_id(operation['item'])}"
                else:
                    attack["operation"] = attack["operation"] or operation["operation"]
                attack["effect"] = attack["effect"] or binding(look.get("impact_asset_binding"))
                attack["missile"] = attack["missile"] or binding(look.get("projectile_asset_binding"))
        yield attack


def similarity(ours, crystal):
    score = 0
    if ours.get("melee") and crystal["name"] == "melee":
        score += 8
    elif ours.get("melee") or crystal["name"] == "melee":
        return 0
    if crystal.get("spell"):
        if ours.get("spell") == crystal["spell"]:
            score += 10
        elif ours.get("spell"):
            return 0
        else:
            score += 1
    elif ours.get("spell"):
        return 0
    for field, points in (("element", 5), ("operation", 5), ("condition", 3)):
        if crystal[field] is not None and crystal[field] == ours[field]:
            score += points
        elif crystal[field] is not None and ours[field] is not None and field != "condition":
            score -= 4
    if crystal["element"] in ours["elements"] and crystal["element"] != ours["element"]:
        score += 4
    if score <= 0:
        return 0
    for field in ("maximum", "minimum", "area", "chance", "effect", "missile", "interval", "range"):
        score += 1 if crystal[field] == ours[field] else 0
    return score


def pair(ours, crystal):
    """Best matches first; returns (pairs, only ours, only Crystal)."""
    scored = sorted(
        ((similarity(a, b), -abs(i - j), i, j) for i, a in enumerate(ours) for j, b in enumerate(crystal)),
        reverse=True,
    )
    left, right, pairs, changed = set(range(len(ours))), set(range(len(crystal))), [], []
    for score, _, i, j in scored:
        if score >= 5 and i in left and j in right:
            left.discard(i)
            right.discard(j)
            pairs.append((ours[i], crystal[j]))
    # The same schedule on both sides is one attack that became another kind.
    for i in sorted(left):
        a = ours[i]
        for j in sorted(right):
            b = crystal[j]
            if (a["chance"], a["interval"], bool(a.get("melee"))) == (b["chance"], b["interval"], b["name"] == "melee"):
                left.discard(i)
                right.discard(j)
                changed.append((a, b))
                break
    # Then each remaining attack of ours stands in the place of one remaining Crystal attack.
    for i, j in zip(sorted(left), sorted(right)):
        left.discard(i)
        right.discard(j)
        changed.append((ours[i], crystal[j]))
    return pairs, changed, [ours[i] for i in sorted(left)], [crystal[j] for j in sorted(right)]


def describe(attack):
    parts = [attack.get("name") or attack.get("key", "").rsplit("creature.", 1)[-1]]
    parts += [str(attack[f]) for f in ("element", "operation", "condition") if attack[f]]
    if attack["maximum"] is not None:
        parts.append(f"{attack['minimum'] or 0}-{attack['maximum']}")
    parts.append(f"{float(attack['chance']):g}% every {attack['interval']} ms")
    return " ".join(parts)


# -- decision records


def evidence(root):
    found = Evidence()
    key = lambda name: "oteryn:creature." + name
    balance = load(root / BALANCE)
    sensitivity = re.compile(r"(\w+)_sensitivity$")
    for group in ("overrides", "reference_overrides"):
        for row in balance[group]:
            reason = f"{BALANCE} {group}, " + str(
                balance["sources"].get(str(row.get("news_id"))) or row.get("source") or ""
            )
            match = sensitivity.match(row["field"])
            if match:
                found.add(key(row["creature"]), "element " + match[1], 100 - row["after"], reason)
            else:
                found.add(key(row["creature"]), row["field"], row["after"], reason)
    chances = collections.defaultdict(dict)
    names = ("wiki-population-2026-09-27.json", "wiki-population-crystal-00ce02a5-2026-09-27.json")
    for name in names:
        for page in fresh(root / SAMPLES / name)["monsters"]:
            actor = page["monster"]
            for row in page.get("rows") or ():
                if not isinstance(row, dict) or "wiki" not in row:
                    continue
                reason = f"{MONSTER_RULES} D15: TibiaWiki value, {SAMPLES}{name} {actor}"
                field, value = row["field"], row["wiki"]
                if field.startswith("resistance."):
                    found.add(key(actor), "element " + field[11:], value, reason)
                elif field == "paralyze_immune":
                    found.add(key(actor), "immunity paralyze", value, reason)
                elif field == "mitigation_percent" and isinstance(value, (int, float)):
                    found.add(key(actor), "mitigation", Fraction(str(value)), reason)
                elif field in WIKI_FIELD:
                    found.add(key(actor), WIKI_FIELD[field], value, reason)
                elif field in ("summon_mana_cost", "convince_mana_cost"):
                    found.add(key(actor), field, value, reason)
            source = f"{SAMPLES}{name} {actor}"
            for row in page.get("loot_chances") or ():
                if isinstance(row, dict) and row.get("times"):
                    chances[key(actor)][row["item"].lower()] = (row["times"], row["kills"], row.get("wiki_amount"), source)
            stats = page.get("loot_statistics")
            if isinstance(stats, dict) and stats.get("kills"):
                for row in stats.get("items") or ():
                    if isinstance(row, dict) and row.get("times"):
                        entry = (row["times"], stats["kills"], row.get("amount"), source)
                        chances[key(actor)][row["name"].lower()] = entry
                        for identity in (row.get("item_page") or {}).get("item_ids") or ():
                            chances[key(actor)][identity] = entry
    for name in sorted((root / SAMPLES).glob("official-library-*.json")):
        for page in load(name)["monsters"]:
            for field, value in page["fields"].items():
                if field in WIKI_FIELD:
                    reason = f"{MONSTER_RULES} D47: tibia.com library, {page['url']}"
                    found.add(key(page["monster"]), WIKI_FIELD[field], value, reason)
    for page in load(root / SAMPLES / "wiki-br-fill-2026-09-27.json")["monsters"]:
        for field, value in page["fields"].items():
            reason = f"{MONSTER_RULES} D43: TibiaWiki BR page {page['page_id']} revision {page['revision_id']}"
            found.add(key(page["monster"]), WIKI_FIELD[field], value["br"], reason)
    for path in sorted((root / WIKI_BR).glob("creatures-*.json")):
        for page in load(path)["records"]:
            seen, actor = page["observed_fields"], key(slug(page["source_title"]))
            reason = f"{REGISTER}; TibiaWiki BR revision {page['source_revision_id']}"
            for source, field in (("hp", "health"), ("exp", "experience")):
                digits = re.sub(r"[.,\s]", "", seen.get(source, ""))
                if digits.isdigit():
                    found.add(actor, field, int(digits), reason)
            for source, field in (("pushable", "pushable"), ("pushobjects", "push items")):
                answer = {"sim": True, "não": False, "nao": False}.get(seen.get(source, "").lower())
                if answer is not None:
                    found.add(actor, field, answer, reason)
            if re.fullmatch(r"\d+[.,]\d+", seen.get("mitigation", "").rstrip("%").strip()):
                value = Fraction(seen["mitigation"].rstrip("%").strip().replace(",", "."))
                found.add(actor, "mitigation", value, reason)
    names = {"armor": "armour", "health": "health", "experience": "experience", "speed": "speed"}
    for path in sorted((root / PRIORITY).glob("*/proposal.json")):
        for row in load(path).get("rows", ()):
            if not isinstance(row, dict) or "new" not in row:
                continue
            status = row.get("status") or row.get("provenance_classification") or row.get("provenance")
            lane = path.parent.name
            accepted = ("WIKI_CONFIRMED", "WIKI_NORMALIZED_LINEAGE", "ACCEPTED_PROJECT_ESTIMATE")
            reason = f"{PRIORITY}{lane}/proposal.json {status if isinstance(status, str) else ''}".strip()
            actor, field, value = row["target"]["key"], row["field"], row["new"]
            if field == "resistances":
                for entry in value or ():
                    found.add(actor, "element " + entry["damage_type"], ratio(entry["percent"]), reason)
            elif status in accepted and field == "mitigation" and value:
                found.add(actor, field, ratio(value), reason)
            elif status in accepted and field in names:
                found.add(actor, names[field], value, reason)
    return found, chances


# -- comparison


def compare(root, crystal, items):
    found, chances = evidence(root)
    report = Report(found)
    native = {r["profile"]["target"]["key"]: r for r in fresh(root / NATIVE)["records"]}
    by_path = {}
    for record in load(root / RACES)["records"]:
        path = (record.get("source") or {}).get("path") or ""
        if "/monster/" in path:
            by_path[path.split("/monster/", 1)[1]] = record["creature"]["key"]
    registered = {}
    for key, record in native.items():
        shown = record["profile"]["data"]["profile"]["details"].get("display_name")
        for name in (record.get("registration_name"), shown, key.split("creature.")[-1].removesuffix("_creature")):
            registered.setdefault(slug(name or "").replace("_", ""), key)
    loot_document = fresh(root / LOOT)
    tables = {t["identity"]["key"]: t["entries"] for t in loot_document["tables"]}
    loot = {r["creature"]["key"]: tables.get((r["loot"] or {}).get("key"), []) for r in loot_document["creature_loot"]}
    donor, claimed = list(crystal_monsters(crystal)), {}
    for name, _, path, _ in donor:
        own = "oteryn:creature." + name
        if own in native:
            claimed[path] = own
    taken = set(claimed.values())
    for name, _, path, _ in donor:
        if path not in claimed:
            other = by_path.get(path.split("/monster/", 1)[1])
            if other not in native or other in taken:
                other = registered.get(name.replace("_", ""))
            if other in native and other not in taken:
                claimed[path] = other
                taken.add(other)
    for name, title, path, fields in donor:
        key = claimed.get(path)
        if key is None:
            report.compare("monster", "crystal:" + name, "exists", None, title, "-", path + ":1", note="we have no such creature")
            continue
        one_monster(report, key, native[key], fields, path, loot.get(key, []), chances.get(key, {}), items)
    for key in sorted(set(native) - taken):
        if key.startswith("oteryn:"):
            report.add("monster", key, "exists", "present", None, NATIVE, "-", "unclear", "only we have this creature")
    return report


def one_monster(report, key, record, fields, path, loot, chances, items):
    profile = record["profile"]["data"]["profile"]
    behavior = record["behavior"]["data"]["profile"]
    details = profile["details"]
    value = lambda name, default=None: lua.literal(fields[name][0]) if name in fields else default
    line = lambda name: f"{path}:{fields[name][1] if name in fields else 1}"
    table = lambda name: fields[name][0] if name in fields and isinstance(fields[name][0], lua.Table) else lua.Table(1)

    def same(field, ours, theirs, where, label=None, kind="monster"):
        return report.compare(kind, key, field, ours, theirs, NATIVE, where, label)

    same("health", profile["health"], value("maxHealth", value("health")), line("maxHealth"))
    if value("health") != value("maxHealth"):
        same("initial health", profile.get("initial_health", profile["health"]), value("health"), line("health"))
    same("experience", profile["experience"], value("experience", 0), line("experience"))
    same("speed", profile["speed"], value("speed"), line("speed"))
    same("corpse", item_id(details.get("corpse_item")) or None, value("corpse") or None, line("corpse"))
    fluid = (details.get("death_residue") or {}).get("fluid_type")
    same("blood", fluid, RACE_FLUID.get(str(value("race", "blood")).lower()), line("race"))
    same("faction", *faction(behavior, fields), line("faction"))

    defenses = table("defenses")
    same("armour", profile["armor"], lua.literal(defenses.get("armor")) or 0, line("defenses"))
    same("defence", details["defense"], lua.literal(defenses.get("defense")) or 0, line("defenses"))
    mitigation = lua.literal(defenses.get("mitigation"))
    same("mitigation", ratio(profile.get("mitigation")) or 0, Fraction(str(mitigation or 0)), line("defenses"))

    ours = {r["damage_type"]: ratio(r["percent"]) for r in profile.get("resistances") or ()}
    ours.update({kind: Fraction(100) for kind in profile.get("immunities") or ()})
    theirs = {}
    for entry in table("elements").tables():
        percent = lua.literal(entry.get("percent")) or 0
        theirs[element(entry.get("type"))] = (Fraction(str(percent)), entry.line)
    for entry in table("immunities").tables():
        if entry.get("combat") is True:
            theirs[{"lifedrain": "life_drain", "drown": "drowning"}.get(entry.get("type"), entry.get("type"))] = (Fraction(100), entry.line)
    for kind in sorted((set(ours) | set(theirs)) - {None}):
        theirs_value, number = theirs.get(kind, (Fraction(0), fields.get("elements", (0, 1))[1]))
        same("element " + kind, ours.get(kind, Fraction(0)), theirs_value, f"{path}:{number}")
    for name, field in (("heals", "healing_from_damage"), ("reflects", "damage_reflection")):
        mine = {r["damage_type"]: ratio(r["percent"]) for r in details.get(field) or ()}
        other = {element(e.get("type")): Fraction(str(lua.literal(e.get("percent")) or 0)) for e in table(name).tables()}
        for kind in sorted(set(mine) | set(other)):
            same(f"{name} from {kind}", mine.get(kind), other.get(kind), line(name))

    mine = set(details.get("condition_immunities") or ())
    other = {str(e.get("type")): e.line for e in table("immunities").tables() if e.get("condition") is True}
    for kind in sorted(mine | set(other)):
        same("immunity " + kind, kind in mine, kind in other, f"{path}:{other.get(kind, fields.get('immunities', (0, 1))[1])}")

    flags = table("flags")
    flag = lambda name, default=False: lua.literal(flags.get(name, default=default))
    where = lambda name: f"{path}:{flags.line_of(name)}"
    move, target = behavior["movement"], behavior["targeting"]
    for name, field, mine, default in (
        ("attackable", "attackable", details["flags"]["attackable"], True),
        ("healthHidden", "health hidden", details["flags"]["health_hidden"], False),
        ("illusionable", "illusion", details["flags"]["illusionable"], False),
        ("summonable", "summonable", details["summoning"]["summonable"], False),
        ("convinceable", "convinceable", details["summoning"]["convinceable"], False),
        ("rewardBoss", "reward boss", details["system_eligibility"]["reward_boss"], False),
        ("canPushItems", "push items", move["push_items"], False),
        ("canPushCreatures", "push creatures", move["push_creatures"], False),
        ("pushable", "pushable", move["pushable"], True),
        ("canWalkOnEnergy", "walks on energy", move["walks_on_energy"], True),
        ("canWalkOnFire", "walks on fire", move["walks_on_fire"], True),
        ("canWalkOnPoison", "walks on poison", move["walks_on_poison"], True),
        ("hostile", "hostile", target["hostile"], True),
        ("targetDistance", "target distance", target["target_distance_tiles"], 1),
        ("runHealth", "run-away health", target["flee_health"], 0),
    ):
        same(field, mine, flag(name, default), where(name))
    same("static attack chance", Fraction(target["static_attack_chance_ppm"], 10000), flag("staticAttackChance", 95), where("staticAttackChance"))
    if details["summoning"]["summonable"] or details["summoning"]["convinceable"]:
        same("mana cost", details["summoning"].get("mana_cost") or 0, value("manaCost", 0), line("manaCost"))
    change, theirs_change = target.get("change_target") or {}, table("changeTarget")
    mine = (change.get("interval_ms", 0), change.get("chance_ppm", 0) // 10000)
    other = (lua.literal(theirs_change.get("interval")) or 0, lua.literal(theirs_change.get("chance")) or 0)
    same("target change", mine if all(mine) else (0, 0), other if all(other) else (0, 0), line("changeTarget"))

    voices, theirs_voices = behavior.get("voices") or {}, table("voices")
    mine = {(v["text"], v["mode"] == "Yell") for v in voices.get("entries") or ()}
    other = {(str(v.get("text")).strip(), bool(lua.literal(v.get("yell")))): v.line for v in theirs_voices.tables() if v.get("text")}
    for text, yell in sorted(set(other) - mine):
        ours_text = next((t for t, _ in mine if t == text), None)
        report.compare("voice", key, "voice", ours_text and f"{ours_text} (yell {not yell})", f"{text} (yell {yell})", NATIVE, f"{path}:{other[text, yell]}")
    for text, yell in sorted(mine - set(other)):
        if not any(text == t for t, _ in other):
            report.compare("voice", key, "voice", text, None, NATIVE, line("voices"))
    if mine and other:
        pair_of = (voices["interval_ms"], voices["chance_ppm"] // 10000)
        same("voice interval and chance", pair_of, (lua.literal(theirs_voices.get("interval")) or 0, lua.literal(theirs_voices.get("chance")) or 0), line("voices"))

    summon(report, key, behavior, fields, path)
    attacks(report, key, record, behavior, fields, path)
    compare_loot(report, key, loot, table("loot"), path, chances, items)


def faction(behavior, fields):
    mine = (behavior.get("faction") or {}).get("faction")
    other = fields.get("faction", (None, 0))[0]
    normal = lambda v: re.sub(r"[^a-z]", "", str(v).lower().replace("faction_", "")) if v else None
    return normal(mine), None if normal(other) == "default" else normal(other)


def summon(report, key, behavior, fields, path):
    source = next((fields[n][0] for n in ("summon", "summons") if n in fields and isinstance(fields[n][0], lua.Table)), lua.Table(1))
    listed = source.get("summons")
    listed = listed if isinstance(listed, lua.Table) else source
    mine = collections.defaultdict(list)
    for entry in (behavior.get("summons") or {}).get("entries") or ():
        mine[entry["creature"]["key"].split("creature.")[-1]].append(
            (entry["chance_ppm"] // 10000, entry["interval_ms"], entry["count"])
        )
    other = collections.defaultdict(list)
    for entry in listed.tables():
        get = lambda name, default: lua.literal(entry.get(name)) if lua.literal(entry.get(name)) is not None else default
        if not get("chance", 100):
            continue
        other[slug(entry.get("name"))].append((min(get("chance", 100), 100), get("interval", 1000), get("count", get("max", 1)), entry.line))
    for name in sorted(set(mine) | set(other)):
        ours, theirs = sorted(mine.get(name, [])), sorted(other.get(name, []))
        number = theirs[0][3] if theirs else source.line
        report.compare("summon", key, "summon", [f"{name} {a}% every {b} ms, {c}" for a, b, c in ours], [f"{name} {a}% every {b} ms, {c}" for a, b, c, _ in theirs], NATIVE, f"{path}:{number}")
    limit = lua.literal(source.get("maxSummons")) or (lua.literal(fields["maxSummons"][0]) if "maxSummons" in fields else None)
    if mine and other:
        report.compare("summon", key, "maximum summons", behavior["summons"]["max_summons"], limit, NATIVE, f"{path}:{source.line}")


def attacks(report, key, record, behavior, fields, path):
    definitions = record.get("attack_definitions") or {}
    kinds = collections.defaultdict(dict)
    for entry in definitions.get("profiles", ()):
        data = entry["data"]
        kinds[data["kind"]][entry["target"]["key"]] = data["profile"].get("details", data["profile"]) if data["kind"] == "Ability" else data["profile"]
    formula = {r["identity"]["key"]: r["formula"]["key"] for r in definitions.get("records", ()) if r.get("formula")}
    for name, field in (("attacks", "attack"), ("defenses", "defence spell")):
        source = fields[name][0] if name in fields and isinstance(fields[name][0], lua.Table) else lua.Table(1)
        mine = list(our_attacks(behavior.get(name), kinds["Ability"], kinds["Effect"], kinds["Formula"], formula))
        other = [crystal_attack(t) for t in source.tables() if t.get("name", "script")]
        pairs, changed, only_ours, only_crystal = pair(mine, other)
        for ours, theirs in changed:
            where, lost = f"{path}:{theirs['line']}", ours["operation"] == "PresentationOnly"
            if lost and not (theirs["maximum"] or theirs["total"] or theirs["operation"] or theirs.get("spell")):
                continue  # Crystal's attack carries no damage either.
            reason = "ours only shows the effect" if lost else "another attack in its place"
            report.add(field, key, field + " kind", describe(ours), describe(theirs), NATIVE, where, "gap" if lost else "unclear", reason)
        for attack in only_crystal:
            report.compare(field, key, field, None, describe(attack), NATIVE, f"{path}:{attack['line']}", note="no attack of ours matches this one")
        for attack in only_ours:
            reason = "only we have this attack"
            report.add(field, key, field, describe(attack), None, NATIVE, f"{path}:{source.line}", "unclear", reason)
        for ours, theirs in pairs:
            one_attack(report, key, field, ours, theirs, f"{path}:{theirs['line']}")


def one_attack(report, key, kind, ours, theirs, where):
    label = ours["key"].rsplit(".", 1)[-1] if not theirs.get("spell") else theirs["spell"]
    names = ["interval", "chance"]
    if theirs.get("spell"):
        # The script owns area, element and effect; the entry carries the schedule, damage and range.
        names += ["minimum", "maximum"] if theirs["maximum"] is not None and ours["maximum"] is not None else []
    elif not ours["incomplete"]:
        names += ["minimum", "maximum", "range", "area", "effect", "missile", "duration", "speed", "condition", "total", "tick"]
        names += ["element"] if theirs["element"] else []
        names += ["target"] if theirs["target"] is not None else []
    for name in names:
        mine, other = ours[name], theirs[name]
        if name in ("minimum", "maximum"):
            mine, other = mine or 0, other or 0
        if name == "total" and mine is None and ours["condition"] == theirs["condition"]:
            continue
        if name == "area" and mine == "matrix" or isinstance(other, int) and name in ("effect", "missile") and mine:
            continue  # A matrix holds the cells of the same shape; a bare effect number has no name to compare.
        report.compare(kind, key, name, mine, other, NATIVE, where, f"{label} {name}")


def compare_loot(report, key, ours, source, path, chances, items):
    mine = collections.defaultdict(list)
    for entry in ours:
        mine[item_id(entry["item"])].append((entry["probability_ppm"], entry["min_count"], entry["max_count"]))
    other = []
    for entry in flat(source):
        name = entry.get("name")
        ids = items.ids(name) if name else [entry.get("id")]
        chance = min((lua.literal(entry.get("chance")) or 100000) * 10, 1000000)
        low = lua.literal(entry.get("minCount", "mincount")) or 1
        high = lua.literal(entry.get("maxCount", "maxcount")) or 1
        other.append((ids, name or items.name(entry.get("id")) or entry.get("id"), (int(chance), min(low, high), high), entry.line))
    rest = collections.defaultdict(list, {k: sorted(v, reverse=True) for k, v in mine.items()})
    for ids, name, (chance, low, high), number in sorted(other, key=lambda e: -e[2][0]):
        where, held = f"{path}:{number}", next((i for i in ids if rest.get(i)), None)
        if held is None:
            if not any(i in mine for i in ids):
                twin = ids and next((i for i in mine if i and (items.name(i) or "").lower() == (items.name(ids[0]) or "-").lower()), None)
                reason = "the creature does not drop it here" if ids else "Crystal names an item its items.xml lacks"
                if twin:
                    ids, reason = [], f"we drop the other id of the same name, {twin}"
                report.add("loot", key, f"loot {name}", None, f"{chance} ppm, {low}-{high}", LOOT, where, "gap" if ids else "unclear", reason)
            else:
                report.add("loot", key, f"loot {name} entries", len(mine[next(i for i in ids if i in mine)]), "one more entry", LOOT, where, "unclear", "Crystal rolls the item more often")
            continue
        options = rest[held]
        best = min(options, key=lambda o: (abs(o[0] - chance), abs(o[2] - high)))
        options.remove(best)
        loot_fact(report, key, name, held, best, (chance, low, high), where, chances)
    for identity, entries in sorted(rest.items(), key=str):
        for ppm, low, high in entries:
            if identity in mine and any(identity in ids for ids, *_ in other):
                reason = f"we roll the item {len(mine[identity])} times"
                report.add("loot", key, f"loot {items.label(identity)} entries", f"{ppm} ppm, {low}-{high}", None, LOOT, f"{path}:{source.line}", "unclear", reason)
                continue
            wiki = statistics(chances, items.name(identity), identity, ppm)
            report.add("loot", key, f"loot {items.label(identity)}", f"{ppm} ppm, {low}-{high}", None, LOOT, f"{path}:{source.line}", "deliberate" if wiki else "unclear", wiki or "only we drop it")


def flat(source):
    for entry in source.tables():
        yield entry
        children = entry.get("child")
        if isinstance(children, lua.Table):
            yield from flat(children)


def statistics(chances, name, identity, ppm):
    """The D15/D22 record when our probability is the recorded Loot Statistics estimate."""
    entry = chances.get(identity) or chances.get(str(name).lower())
    if not entry:
        return None
    times, kills, _, source = entry
    estimate = Fraction(times * 1000000, kills)
    if abs(estimate - ppm) <= 1:
        return f"{MONSTER_RULES} D15: Loot Statistics {times}/{kills}, {source}"
    for share in range(2, 9):
        if abs(estimate / share - ppm) <= 1:
            return f"{MONSTER_RULES} D22: Loot Statistics {times}/{kills} over {share} ids, {source}"
    return None


def loot_fact(report, key, name, identity, ours, theirs, where, chances):
    for field in ("chance", "count"):
        report.compared["loot", field] += 1
    wiki = statistics(chances, name, identity, ours[0])
    if ours[0] != theirs[0]:
        report.add("loot", key, f"loot {name} chance", ours[0], theirs[0], LOOT, where, "deliberate" if wiki else "unclear", wiki or "no record states our probability")
    if ours[1:] != theirs[1:]:
        entry = chances.get(identity) or chances.get(str(name).lower())
        amounts = [int(n) for n in re.findall(r"\d+", str(entry[2]))] if entry and entry[2] else []
        stated = bool(amounts) and ours[1:] == (min(amounts), max(amounts))
        # A Crystal minimum of 0 or a wider range keeps its own bound (D32); only a stated range is a record.
        reason = f"{MONSTER_RULES} D32: observed amount {entry[2]}, {entry[3]}" if stated else "no record states our count"
        report.add("loot", key, f"loot {name} count", f"{ours[1]}-{ours[2]}", f"{theirs[1]}-{theirs[2]}", LOOT, where, "deliberate" if stated else "unclear", reason)

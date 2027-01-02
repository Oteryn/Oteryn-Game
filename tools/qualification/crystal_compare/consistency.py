"""Consistency inside our own content, with Crystal as the witness of what should exist.

Checks:
- selector:   every live callback points at an object that is in the world;
- appearance: every creature has a way to appear, the held ones included;
- corpse:     a creature with loot leaves a corpse that can hold it;
- progress:   every quest progress value that something requires is written somewhere;
- script:     every Crystal action and movement script has a handler of ours, or is on the exceptions list.
"""
import collections
import json
import re
import xml.etree.ElementTree as ET

import lua
import monsters
import world
from common import Report, fresh, item_id, load, show, slug
from items import DAT, appearance_flags

QUESTS, ENCOUNTERS = "content/quests", "content/encounters"
RAIDS = "content/encounters/raids/catalogue.json"
SPAWNS = "content/world/spawns"
STARTUP = (
    "tools/world-bundle-compiler/data/crystal-startup-bindings.json",
    "tools/content-schema/world-authoring/samples/quest-access-bindings.json",
    "tools/content-schema/world-authoring/samples/quest-key-door-bindings.json",
    "tools/content-schema/world-authoring/samples/classic-quest-startup.json",
)
DEAD = re.compile(r"/(authoring|definitions|definition-pins|definition-predecessors|missions|provenance)/|held|predecessor|candidate|evidence")
TEST = re.compile(r"test|fixture|qualification|_cases|/samples/|witness")


def cell(point):
    if isinstance(point, list) and len(point) == 3 and all(isinstance(part, int) for part in point) and point[0] > 30000:
        return point[0], point[1], abs(point[2])
    return (point["x"], point["y"], abs(point["floor"])) if isinstance(point, dict) and {"x", "y", "floor"} <= set(point) and all(isinstance(point[axis], int) for axis in ("x", "y", "floor")) else None


def walk(value):
    """Every dictionary inside a JSON value."""
    stack = [value]
    while stack:
        value = stack.pop()
        if isinstance(value, dict):
            yield value
            stack.extend(value.values())
        elif isinstance(value, list):
            stack.extend(value)


class Content:
    """The live quest and encounter documents, each read once."""

    def __init__(self, root):
        self.root, self.texts = root, {}
        for folder in (QUESTS, ENCOUNTERS, "content/dialogues", "content/npcs", "content/interactions", "content/movement", "content/items", SPAWNS,
                       "content/world/placements", "content/world/transitions", "content/craft", "content/houses", "content/achievements", "content/cosmetics", "content/combat", "content/creatures", "content/services", "content/weather"):
            for path in sorted((root / folder).rglob("*.json")):
                name = path.relative_to(root).as_posix()
                if path.stat().st_size < 30 << 20:
                    self.texts[name] = path.read_text(encoding="utf-8")
        self.rust = {}
        for path in sorted((root / "crates/gameplay").rglob("*.json")):  # Content that a crate keeps beside its code.
            name = path.relative_to(root).as_posix()
            if not TEST.search(name) and path.stat().st_size < 4 << 20:
                self.texts[name] = path.read_text(encoding="utf-8")
        for top in ("crates", "apps"):
            for path in (root / top).rglob("*.rs"):
                name = path.relative_to(root).as_posix()
                if not TEST.search(name) and "/target/" not in name:
                    self.rust[name] = path.read_text(encoding="utf-8")

    def live(self, *folders):
        for name, text in self.texts.items():
            if name.startswith(folders) and not DEAD.search(name):
                yield name, text


# -- selectors


# Objects that the server code shows at run time without a placement: callback prefix -> the code that does it.
SHOWN = {
    "oteryn:quest-callback/lightbearer/": "crates/gameplay/quests/src/quest/lightbearer.rs",
    "oteryn:quest-callback/nimmersatt-": "crates/gameplay/quests/src/quest/nimmersatt.rs",
    "oteryn:quest-callback/qready1-threatened-raven-herb": "content/quests/raven-herb-bush.json",
    "oteryn:quest-callback/authored-shards/magnolia-": "content/quests/magnolia-escape.json",
    "oteryn:quest-callback/authored-within-the-tides/timira-": "content/quests/native-mechanics/timira-water.json",
    "oteryn:quest-callback/authored-within-the-tides/dawnfire-blossoms": "content/quests/secret-chamber-blooms.json",
    "oteryn:quest-callback/authored-within-the-tides/frost-flowers": "content/quests/secret-chamber-blooms.json",
    "oteryn:quest-callback/authored-within-the-tides/midnight-flowers": "content/quests/secret-chamber-blooms.json",
    "oteryn:quest-callback/grimvale-full-moon-entry": "content/encounters/raids/grimvale.json",
}


def callbacks(content):
    """key -> [(file, callback)]; the same key may be authored in more than one live file."""
    found = collections.defaultdict(list)
    for name, text in content.live(QUESTS, ENCOUNTERS, "crates/"):
        if '"selector"' not in text:
            continue
        for entry in walk(json.loads(text)):
            if isinstance(entry.get("key"), str) and isinstance(entry.get("selector"), dict) and "trigger" in entry:
                found[entry["key"]].append((name, entry))
    return found


def counterparts(content):
    """Native places that replace or join the place of a Crystal selector."""
    found = collections.defaultdict(list)
    for entry in json.loads(content.texts["content/quests/native-world-callback-bindings.json"])["bindings"]:
        found[entry["callback"]].append(entry["selector"])
    for name, text in content.texts.items():
        if name.startswith("content/quests/native-counterparts"):
            for entry in json.loads(text).get("counterparts", ()):
                found[entry["callback"]].append({"position": entry["native"]["position"], "appearance": entry["native"].get("appearance")})
    return found


def created(content, found):
    """Objects that some mechanic or authored prop puts on a tile: cell -> item ids."""
    made = collections.defaultdict(set)

    def put(place, value):
        for number in value if isinstance(value, list) else [value]:
            number = item_id(number) if isinstance(number, str) else number
            if isinstance(number, int) and not isinstance(number, bool):
                made[place].add(number)

    named = {"position", "at", "remove", "ordinal", "appearance", "unique", "action", "floor", "count"}
    for name, text in content.live(QUESTS, ENCOUNTERS, "crates/", "content/movement", "content/interactions", "content/world/placements/authored"):
        authored = "/placements/authored" in name
        for entry in walk(json.loads(text)):
            place = cell(entry.get("position")) or cell(entry.get("at"))
            for field, value in entry.items() if place else ():
                if field == "entries":  # A world change layer: [item, action, unique] per object.
                    put(place, [part[0] for part in value if isinstance(part, list)])
                elif field not in named or authored:
                    put(place, value)
    for copies in found.values():  # A lever or a passage changes the object that the selector itself names.
        for _, entry in copies:
            for place, _ in places(entry["selector"]):
                put(place, entry.get("lever"))
                effects = entry.get("effects")
                for effect in effects if isinstance(effects, list) else [effects or {}]:
                    put(place, effect.get("transform"))
                put(place, (entry.get("item_on_target") or {}).get("target_replacement"))
    return made


def places(selector):
    native = selector.get("native")
    if native:
        return [(cell(native["position"]), native.get("appearance"))]
    if selector.get("position"):
        return [(cell(point), selector.get("appearance")) for point in (selector["position"], *(selector.get("position_aliases") or ()))]
    return []


def run_time_ids(crystal):
    """Action and unique ids that a Crystal script puts on an object while the server runs."""
    found = {}
    for path in sorted((crystal / "data-global/scripts").rglob("*.lua")):
        for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            for value in re.findall(r"set(?:ActionId|UniqueId)\((\d+)|setAttribute\([^,()]*(?:ACTIONID|UNIQUEID)[^,()]*,\s*(\d+)", line):
                found.setdefault(int(value[0] or value[1]), f"{path.relative_to(crystal).as_posix()}:{number}")
    return found


def selectors(report, content, found, board, startup, made, given={}):
    twins = counterparts(content)
    alive = set()  # Tiles where some callback does match: an object that is absent now may appear after it.
    for copies in found.values():
        for _, entry in copies:
            if not unresolved(entry["selector"], board, startup, made):
                alive |= {place for place, _ in places(entry["selector"])}
    for key, copies in sorted(found.items()):
        if any(key.startswith(prefix) and (content.root / owner).exists() for prefix, owner in SHOWN.items()):
            continue
        faults = []
        for name, entry in copies:
            fault = None
            for selector in (entry["selector"], *twins.get(key, ())):
                fault = unresolved(selector, board, startup, made)
                if not fault:
                    break
            if not fault:
                break
            faults.append((name, entry, fault))
        else:
            name, entry, (field, wanted, seen) = faults[0]
            if seen is not None and not entry["selector"].get("native"):
                seen = f"on the tile: {seen}"
            later = any(place in alive for place, _ in places(entry["selector"]))
            step = not later and entry["trigger"].startswith("step") and (isinstance(seen, list) or str(seen).startswith("on the tile"))
            reason = "another callback on this tile does match, this state may follow it" if later else "the tile exists but holds another object than the record names" if step else "nothing in the world matches the selector, so it never runs"
            if field != "position" and wanted in given:
                reason += f"; Crystal gives this id at run time in {given[wanted]}"
            report.add("selector", key, field, seen, wanted, name, cited(entry), "unclear" if later or step else "gap", f"{entry['trigger']}: {reason}")
        report.compared["selector", "callback"] += 1


def unresolved(selector, board, startup, made):
    """(field, wanted, what is there) when the selector matches nothing, else None."""
    listed = places(selector)
    if listed:
        for place, item in listed:
            stack = board.tiles.get(place)
            if stack is not None and (item is None or item in stack) or item in made.get(place, ()) or place in startup["place"]:
                return None
        place, item = listed[0]
        return "position", f"{item or 'a tile'} at {place}", board.tiles.get(place, "no tile")
    for name in ("unique", "action"):
        if selector.get(name) is not None:
            if board.marks.get((name, selector[name])) or selector[name] in startup[name]:
                return None
            return name, selector[name], None
    return None


def cited(entry):
    """Crystal file:line of a record's own source list."""
    for source in entry.get("sources") or entry.get("source_refs") or ():
        match = re.search(r"(data[\w-]*/[^:\s]+):?(\d+)?", str(source))
        if match and str(source).startswith("crystal"):
            return f"{match[1]}:{match[2] or 1}"
    return "-"


def startup_marks(root):
    found = {"action": set(), "unique": set(), "place": set()}
    for name in STARTUP:
        for entry in load(root / name)["bindings"]:
            if entry.get("attribute") in found:
                found[entry["attribute"]].add(entry["value"])
            found["place"].add(tuple(entry["position"]))
    return found


# -- creatures


CREATURE = re.compile(r"(?<![\w:])(?:oteryn:)?creature\.([a-z0-9_]+)")
# Documents that name creatures for another reason than putting them into the world.
LISTS = re.compile(
    r"loot|reward|difficulty|pity|charm|soulpit/|power|deaths|threshold|heal|speech|raids/|achiev|title|spell|cast|null-health|source-death|event-schedule|think"
    r"|bestiar|bosstiar|prey|cyclopedia|corpse|soul-cores|index|announce|kills|journals|balance|races|display|dialogues|npcs/|objectives|completion-binding"
)
RUST_LISTS = re.compile(r"loot|corpse|bestiary|prey|cyclopedia|achievement|charm|title|reward|content_promotion|content-promotion|witness")


def ways(root, content):
    """creature slug -> how it gets into the world."""
    found = collections.defaultdict(list)
    for name, text in content.texts.items():
        if name.startswith(SPAWNS) and "held" not in name and "unsupported" not in name:
            for entry in walk(json.loads(text)):
                if isinstance(entry.get("creature"), str):
                    found[entry["creature"].split("creature.")[-1]].append(name)
    for extra in json.loads(content.texts[SPAWNS + "/index.json"]).get("additional_sources", ()):
        path = root / extra["path"]
        if "held-" not in extra["path"] or "chances" in extra["path"]:
            for creature in CREATURE.findall(path.read_text(encoding="utf-8")) if path.exists() else ():
                found[creature].append(extra["path"])
    for raid in json.loads(content.texts[RAIDS])["records"]:
        for entry in walk(raid["variants"]):
            if isinstance(entry.get("creature"), str):
                found[("" if raid["active"] else "inactive raid ") + entry["creature"].split("creature.")[-1]].append(raid["key"])
    for name, text in content.live(QUESTS, ENCOUNTERS, "crates/", "content/world", "content/interactions", "content/items", "content/movement", "content/cosmetics",
                                   "content/creatures/death-followups"):
        if not LISTS.search(name):
            for creature in set(CREATURE.findall(text)):
                found[creature].append(name)
    for name, text in content.rust.items():
        if not RUST_LISTS.search(name):
            for creature in set(CREATURE.findall(text.split("#[cfg(test)]")[0])):
                found[creature].append(name)
    return found


def crystal_ways(crystal):
    """creature slug -> Crystal file:line that puts it into the world."""
    found = collections.defaultdict(list)
    path = "data-global/world/world-monster.xml"
    for number, line in enumerate((crystal / path).read_text(encoding="utf-8", errors="replace").splitlines(), 1):
        for name in re.findall(r'<monster name="([^"]+)"', line):
            found[slug(ET.fromstring(f'<a b="{name}"/>').get("b"))].append(f"{path}:{number}")
    call = re.compile(r"""(?:createMonster|addMonster|monsterName\s*=|boss\s*=|name\s*=|bossName\s*=|monster\s*=)\s*\(?\s*["']([^"']+)["']""")
    for folder in ("data-global/scripts", "data-global/raids", "data/scripts", "data-global/npc"):
        for path in sorted((crystal / folder).rglob("*")):
            if path.suffix not in (".lua", ".xml") or path.name.startswith("#"):
                continue
            name = path.relative_to(crystal).as_posix()
            for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
                if line.lstrip().startswith("--"):
                    continue
                for creature in call.findall(line):
                    found[slug(creature)].append(f"{name}:{number}")
    return found


def creatures(report, root, crystal, content):
    records = {r["profile"]["target"]["key"].split("creature.")[-1]: r for r in fresh(root / monsters.NATIVE)["records"]}
    here, there = ways(root, content), crystal_ways(crystal)
    summoned = collections.defaultdict(list)
    for name, record in records.items():
        for entry in walk(record["behavior"]["data"]["profile"]):
            creature = entry.get("creature")
            creature = creature.get("key") if isinstance(creature, dict) else creature
            if isinstance(creature, str) and "creature." in creature and not creature.endswith("creature." + name):
                summoned[creature.split("creature.")[-1]].append(name)
    held = collections.defaultdict(list)
    for name, text in content.texts.items():
        if name.startswith(SPAWNS) and ("held" in name or "unsupported" in name):
            for entry in walk(json.loads(text)):
                if isinstance(entry.get("creature"), str):
                    held[entry["creature"].split("creature.")[-1]].append(name)
                elif "spawntime" in entry and entry.get("name"):
                    held[slug(entry["name"])].append(name)
    lines = {name: f"{path}:1" for name, _, path, _ in monsters.crystal_monsters(crystal)}
    alive = set(here)
    while True:  # A summon appears when its master does.
        more = {name for name, masters in summoned.items() if name not in alive and any(master in alive for master in masters)}
        if not more:
            break
        alive |= more
    for name in sorted(records):
        report.compared["appearance", "creature"] += 1
        if name in alive or name.endswith("_familiar"):
            continue
        source = there.get(name, [])
        inactive = here.get("inactive raid " + name)
        notes = ["nothing of ours puts it into the world"]
        if held.get(name):
            notes.append("its spawn is held: " + held[name][0])
        if inactive:
            notes.append("its raid is inactive: " + inactive[0])
        if summoned.get(name):
            notes.append("only summoned by " + ", ".join(summoned[name][:2]) + ", which never appears")
        if not source:
            notes.append("no way was found in Crystal either")
        report.add("appearance", "oteryn:creature." + name, "way to appear", "held" if held.get(name) else None, source[0] if source else None, monsters.NATIVE,
                   source[0] if source else lines.get(name, "-"), "gap" if source else "unclear", "; ".join(notes))
    return records


def corpses(report, root, crystal, records):
    flags = appearance_flags((crystal / DAT).read_bytes())
    loot = fresh(root / monsters.LOOT)
    tables = {table["identity"]["key"]: table["entries"] for table in loot["tables"]}
    owners = {row["creature"]["key"].split("creature.")[-1]: tables.get((row["loot"] or {}).get("key"), []) for row in loot["creature_loot"]}
    files = {name: path for name, _, path, _ in monsters.crystal_monsters(crystal)}
    theirs = {name: fields.get("corpse") for name, _, _, fields in monsters.crystal_monsters(crystal)}
    free = {key.split("creature.")[-1] for key in load(root / "content/creatures/reward-corpses.json")["corpse_free"]}
    capacity = {}
    for record in fresh(root / "content/items/definitions/spell-native-profiles.json")["records"]:
        container = (record["semantics"].get("container") or {}).get("value") or {}
        capacity[item_id(record["production_binding"]["target"]["key"])] = (container.get("capacity") or {}).get("value", 0)
    for name, entries in sorted(owners.items()):
        if name not in records or not entries:
            continue
        report.compared["corpse", "creature with loot"] += 1
        corpse = item_id(records[name]["profile"]["data"]["profile"]["details"].get("corpse_item"))
        if corpse and capacity.get(corpse):
            continue
        if corpse is None:
            fault, reason = None, "the creature has loot but no corpse" + (" (listed as corpse_free)" if name in free else "")
        else:
            fault = f"{corpse}, not a container" if corpse in capacity else f"{corpse}, outside the served item profile"
            reason = "the corpse cannot hold the loot"
        value, line = theirs.get(name) or (None, None)
        value = value or None
        if value is None:
            reason += "; Crystal names no corpse either"
        else:
            # The engine takes a container from the appearance alone; containersize only changes the default of 8 places.
            if not flags.get(value, {}).get("container"):
                value, reason = None, f"{reason}; Crystal's corpse {value} is not a container either"
        source = f"{files[name]}:{line}" if line else files.get(name, "-")
        report.add("corpse", "oteryn:creature." + name, "corpse", fault, value, monsters.NATIVE, source, "gap" if value and name not in free else "unclear", f"{reason}; {len(entries)} loot entries")


# -- quest progress

OPEN = 1 << 62
COUNTERS = re.compile(r"kill|death|objective|counter")
KILL_GOALS = "tools/content-schema/quest-authoring/samples/native-kill-goals.json"


class Track:
    def __init__(self):
        self.needs, self.writes, self.free = {}, {-1, 0}, False


def bounds(entry):
    """The closed interval that a requirement accepts, else None."""
    low, high = entry.get("minimum"), entry.get("maximum")
    if isinstance(low, int) or isinstance(high, int):
        return (low if isinstance(low, int) else -OPEN, high if isinstance(high, int) else OPEN)
    op, value = entry.get("op") or entry.get("comparison") or entry.get("kind"), entry.get("value")
    if not isinstance(value, int):
        return None
    return {"eq": (value, value), "ge": (value, OPEN), "gt": (value + 1, OPEN), "le": (-OPEN, value), "lt": (-OPEN, value - 1)}.get(str(op).lower())


def read_tracks(content):
    """Every reader and writer of a quest progress track."""
    tracks = collections.defaultdict(Track)
    goals = [text for name, text in content.texts.items() if COUNTERS.search(name) and not DEAD.search(name)]
    goals.append((content.root / KILL_GOALS).read_text(encoding="utf-8"))
    for text in goals:  # Kills and deaths count up; the value written is not in the record.
        for key in re.findall(r'"(oteryn:quest-progress/[^"]+)"', text):
            tracks[key].free = True
    for name, text in content.texts.items():
        if "quest-progress/" not in text or DEAD.search(name.replace("/missions/", "/")) or "/journals/" in name:
            continue
        document = json.loads(text)
        for entry in walk(document):
            if entry.get("native_rule"):  # The server code computes the value and writes it.
                for part in entry.get("storage") or ():
                    tracks[part["track"]].free = True
            for track, initial in (entry.get("track_initials") or {}).items():
                tracks[track].writes.add(initial)
            key = entry.get("track")
            if not isinstance(key, str):
                for field, value in entry.items():  # Named links such as `gate` or `counter_track`.
                    if isinstance(value, str) and "quest-progress/" in value:
                        tracks[value].free = True
                continue
            track = tracks[key]
            if isinstance(entry.get("initial"), int):
                track.writes.add(entry["initial"])
            operation = str(entry.get("kind", "")).lower()
            effect = entry.get("effect")
            if isinstance(effect, dict):
                operation, value = str(effect.get("kind")).lower(), effect.get("value")
                if operation == "set" and isinstance(value, int):
                    track.writes.add(value)
                else:
                    track.free = True
                wanted = bounds(entry["from"]) if isinstance(entry.get("from"), dict) else None
                if wanted and "missions/quest-state.json" not in name:
                    track.needs.setdefault(wanted, (name, entry))
            elif operation in ("set", "add") or set(entry) <= {"track", "value"}:
                if operation != "add" and isinstance(entry.get("value"), int):
                    track.writes.add(entry["value"])
                else:
                    track.free = True
            else:
                wanted = bounds(entry) or (bounds(entry["from"]) if isinstance(entry.get("from"), dict) else None)
                if wanted:
                    track.needs.setdefault(wanted, (name, entry))
                if entry.get("increment") or "add" in entry:
                    track.free = True
                elif isinstance(entry.get("set"), int) and not entry.get("preserve") and not entry.get("read_only"):
                    track.writes.add(entry["set"])
                elif not wanted:
                    track.free = True
    return tracks


def progress(report, content):
    tracks = read_tracks(content)
    code = "\n".join(content.rust.values())
    for key, track in sorted(tracks.items()):
        for (low, high), (name, entry) in sorted(track.needs.items()):
            report.compared["progress", "requirement"] += 1
            if track.free or any(low <= value <= high for value in track.writes):
                continue
            if "legacy" in str(entry.get("key", "")) or name.endswith("m09-treasure.json"):
                continue  # Keeps an older saved state working; new characters never have it.
            if key in code:
                continue  # Read or written by a mechanic in Rust; its values are not in the content.
            wanted = str(low) if low == high else f"{'' if low == -OPEN else low}..{'' if high == OPEN else high}"
            values = sorted(track.writes - {-1, 0})
            report.add("progress", key, "required value", values or None, wanted, name, cited(entry), "gap",
                       "something requires this value and nothing writes it" if not values else "something requires this value and only the listed ones are written")


# -- Crystal action and movement ids

# The exceptions list: scripts that our own code or content handles without naming them.
# Path prefix below scripts/ -> the handler. An entry counts only while that file exists.
HANDLED = {
    "actions/doors/custom_door.lua": "content/movement/doors.json",
    "actions/items/change_gold.lua": "crates/gameplay/economy/src/coin_exchange.rs",
    "actions/items/gold_converter.lua": "content/items/coin-converters.json",
    "actions/items/check_bless.lua": "crates/gameplay/items/src/novelty_items/item_uses.rs",
    "actions/items/etcher.lua": "crates/gameplay/items/src/imbuement.rs",
    "actions/items/imbuement_scrolls.lua": "crates/gameplay/items/src/imbuement.rs",
    "actions/items/explosive_present.lua": "crates/gameplay/items/src/novelty_items.rs",
    "actions/items/voodoo_doll.lua": "crates/gameplay/items/src/novelty_items.rs",
    "actions/items/glooth_bag.lua": "crates/gameplay/items/src/reward_bag/event_containers.rs",
    "actions/items/reward_bags.lua": "crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs",
    "actions/items/surprise_bags.lua": "crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs",
    "actions/items/surprise_music_box.lua": "crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs",
    "actions/items/usable_mount_items.lua": "crates/gameplay/content/src/content/native_gameplay/mount_taming.rs",
    "actions/items/wheel_scrolls.lua": "crates/gameplay/dispatch-core/src/gameplay_transport/item_use/facts.rs",
    "actions/objects/exaltation_forge.lua": "crates/gameplay/dispatch-items/src/gameplay_transport/forge_world_open.rs",
    "actions/objects/offline_training_book.lua": "crates/gameplay/dispatch-core/src/gameplay_transport/world_map.rs",
    "actions/objects/skill_trainer.lua": "crates/gameplay/dispatch-core/src/gameplay_transport/loop_training.rs",
    "quests/the_way_of_the_monk/actions_mainland_shrines.lua": "content/quests/native-facts/monk-shrines.json",
    "movements/fields/": "content/combat/field-damage.json",
    "movements/dough.lua": "crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs",
}
# Live content whose records give an item its use; an item id named there has a handler.
USES = re.compile(
    r"content/(?:craft/(?:recipes|gathering-use)|combat/field-contact|movement/(?:doors|special-tiles|quest-callbacks)"
    r"|interactions/(?:terrain-tools|terrain-use|rope-holes|daily-rewards|sand-digging|field-removal)"
    r"|items/(?:skinning-tools|temple-scroll-use|party-animal|gem-crusher|furniture-switches|secret-agent|event-container-rules|imbuement-shrines|lottery-ticket|consume-transforms)"
    r"|quests/(?:hot-cuisine-batch3|carried-item-use|carried-recipes|tool-bindings|dreamer-death-ring|native-mechanics/spike-mound))\.json$"
)
SCRIPT = re.compile(r"(?:data(?:-[\w-]+)?/)?scripts/([\w./-]+?\.lua)|([\w-]+\.lua)")
SCRIPT_TEXTS = ("tools/world-bundle-compiler", "tools/content-schema")


def plain(value):
    """A position as "x, y, z"; any other value as it is, a table as its words."""
    if isinstance(value, lua.Table):
        axes = [value.get(axis) for axis in "xyz"]
        return ", ".join(map(str, axes)) if all(isinstance(axis, int) for axis in axes) else "a table"
    match = re.fullmatch(r"Position \( (\d+) , (\d+) , (\d+) \)", str(value))
    return ", ".join(match.groups()) if match else value


def registrations(crystal):
    """(script below scripts/, full path, line, "aid"|"uid"|"id"|"position", value) of every action and movement."""
    for folder in ("data/scripts", "data-global/scripts"):
        for path in sorted((crystal / folder).rglob("*.lua")):
            if path.name.startswith("#"):
                continue
            text = path.read_text(encoding="utf-8", errors="replace")
            if "Action()" not in text and "MoveEvent()" not in text:
                continue
            assignments, calls = lua.read(path).scan()
            handlers = {match[1] for match in re.finditer(r"(\w+)\s*=\s*(?:Action|MoveEvent)\(\)", text)}
            full = path.relative_to(crystal).as_posix()
            short = full.split("scripts/", 1)[1]
            loops = [(text.count("\n", 0, m.start()) + 1, m[1], m[2]) for m in re.finditer(r"for\s+(\w+)[\s,\w]*\sin\s+i?pairs\((\w+)\)", text)]
            tables = {name: value for name, value, _ in assignments if isinstance(value, lua.Table)}
            for call in calls:
                owner, _, method = call.name.rpartition(":")
                if owner not in handlers or method not in ("aid", "uid", "id", "position"):
                    continue
                arguments = call.args
                loop = next((loop for loop in reversed(loops) if loop[0] <= call.line), None)
                if loop and len(arguments) == 1 and str(arguments[0]) == loop[1] and loop[2] in tables:  # for id in pairs(config)
                    arguments = [key for key in tables[loop[2]].named if isinstance(key, int)] or arguments
                for value in arguments:
                    for part in value.array or [value] if isinstance(value, lua.Table) else [value]:
                        yield short, full, call.line, method, plain(part)


def citations(root, content):
    """(scripts that live content or code cites, scripts that only held or preparatory records cite)."""
    live, idle = set(), set()
    texts = [(name, text, bool(DEAD.search(name))) for name, text in content.texts.items()] + [(name, text, False) for name, text in content.rust.items()]
    for top in SCRIPT_TEXTS:
        for path in sorted((root / top).rglob("*")):
            if path.suffix in (".json", ".rs") and path.stat().st_size < 30 << 20:
                name = path.relative_to(root).as_posix()
                texts.append((name, path.read_text(encoding="utf-8", errors="replace"), not name.startswith("tools/world-bundle-compiler")))
    for _, text, dead in texts:
        if ".lua" in text:
            (idle if dead else live).update(whole or bare for whole, bare in SCRIPT.findall(text))
    return live, idle


def spots(content):
    """Every tile that live content gives a mechanic on."""
    found = set()
    for name, text in content.live(QUESTS, ENCOUNTERS, "crates/", "content/movement", "content/interactions", "content/items", "content/world/transitions"):
        for entry in walk(json.loads(text)):
            for value in (entry, *entry.values()):
                for point in value if isinstance(value, list) and value and isinstance(value[0], list) else [value]:
                    found.add(cell(point))
    for text in content.rust.values():
        for x, y, z in re.findall(r"\(?\b(3\d_?\d{3}),\s*(3\d_?\d{3}),\s*-?(\d{1,2})\b", text):
            found.add((int(x.replace("_", "")), int(y.replace("_", "")), int(z)))
    return found - {None}


def coordinates(path):
    text = path.read_text(encoding="utf-8", errors="replace")
    found = re.findall(r"Position\((\d+),\s*(\d+),\s*(\d+)\)", text) + re.findall(r"x\s*=\s*(\d+),\s*y\s*=\s*(\d+),\s*z\s*=\s*(\d+)", text)
    return {tuple(map(int, point)) for point in found}


def letters(name):
    return re.sub(r"[^a-z0-9/.]", "", name.lower()).replace(".", "/")


def states(path):
    """The quest states that a script sets, as comparable names."""
    text = path.read_text(encoding="utf-8", errors="replace")
    return {letters(name) for name in re.findall(r"setStorageValue\(\s*Storage\.([\w.]+)", text)}


def scripts(report, root, crystal, content, found, marked):
    live, idle = citations(root, content)
    wanted, used = {"aid": set(), "uid": set()}, set()
    for copies in found.values():
        for _, entry in copies:
            wanted["aid"].add(entry["selector"].get("action"))
            wanted["uid"].add(entry["selector"].get("unique"))
            used.add(entry["selector"].get("appearance"))
            used.add(item_id((entry.get("item_on_target") or {}).get("item")))
    usable = set()
    for name, text in content.texts.items():
        if USES.search(name):
            usable |= {int(number) for number in re.findall(r"(?<![\d.])\d{3,5}(?![\d.])|(?<=tibia\.i)\d+", text)}
    rows = list(registrations(crystal))
    ours, near, same = spots(content), {}, {}
    written = {letters(re.sub(r"^oteryn:quest-progress/(crystalserver/)?", "", key)) for key, track in read_tracks(content).items() if track.free or track.writes - {-1, 0}}
    names = collections.Counter(short.rsplit("/", 1)[-1] for short in {row[0] for row in rows})
    handled = tuple(prefix for prefix, owner in HANDLED.items() if (root / owner).exists())
    for short, full, line, method, value in rows:
        base = short.rsplit("/", 1)[-1]
        known = {short} | ({base} if names[base] == 1 else set())
        report.compared["script", method] += 1
        number = value if isinstance(value, int) else None
        if known & live or short.startswith(handled) or number is not None and (number in wanted.get(method, ()) or method == "id" and number in usable):
            continue
        if short not in near:
            near[short] = sorted(coordinates(crystal / full) & ours)
            same[short] = sorted(states(crystal / full) & written)
        grade, seen, reason = "gap", None, "no live content or code of ours names this script or handles its id"
        if known & idle:
            reason += "; only a preparatory or held record names it"
        if short.startswith("custom/"):
            grade, reason = "unclear", reason + "; the script is Crystal's own extra (scripts/custom)"
        elif near[short]:
            grade, seen, reason = "unclear", f"a mechanic at {near[short][0]}", "no record names this script, but ours has a mechanic on a tile that it uses"
        elif same[short]:
            grade, seen, reason = "unclear", f"quest state {same[short][0]}", "no record names this script, but live content writes the quest state that it sets"
        elif method == "id" and number in used:
            grade, seen, reason = "unclear", "a quest callback uses the item", "no record names this script, but a live quest callback uses the same item"
        if grade == "gap" and method in ("aid", "uid") and ({"aid": "action", "uid": "unique"}[method], number) not in marked:
            reason += "; no object of our map or startup records carries the id, so Crystal sets it in a startup table that is not in the copy, or nowhere"
        report.add("script", short, method, seen, number if number is not None else show(value), "-", f"{full}:{line}", grade, reason)


def compare(root, crystal, items):
    report = Report()
    content = Content(root)
    found = callbacks(content)
    wanted = {place for copies in found.values() for _, entry in copies for place, _ in places(entry["selector"])}
    wanted |= {place for twins in counterparts(content).values() for selector in twins for place, _ in places(selector)}
    board, startup = world.Map(root, wanted), startup_marks(root)
    selectors(report, content, found, board, startup, created(content, found), run_time_ids(crystal))
    records = creatures(report, root, crystal, content)
    corpses(report, root, crystal, records)
    progress(report, content)
    scripts(report, root, crystal, content, found, set(board.marks) | {(name, value) for name in ("action", "unique") for value in startup[name]})
    return report

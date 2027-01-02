"""NPCs: shops, travel, services, taught spells, talk, walk radius, position, voices and outfit."""
import collections
import json
import re
import unicodedata
import xml.etree.ElementTree as ET

import lua
from common import Report, fresh, item_id, load, records, slug

NPC = "content/npcs/definitions"
TRADE = "content/services/trade"
TRAVEL = "content/services/travel"
TALK = "content/dialogues/definitions"
SCHEMA = "docs/architecture/OTERYN_NPC_AUTHORING_SCHEMA_V1.md"
SPELL_RULES = "docs/architecture/OTERYN_SPELL_AUTHORING_SCHEMA_V1.md S16: spells unlock free at their level, trainers teach nothing"
BR = "imports/tibiawiki/npc-br/2026-09-28/tibiawiki-br-npc-facts.json"
PL = "imports/tibiawiki/npc-tibiopedia/2026-09-28/tibiopedia-npc-facts.json"
CAPTURE = "docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl"
ROUTES = "crates/gameplay/content/src/content/npc_catalogue/travel_routes.json"
CONDITIONS = ("required_quest_tracks", "quest_tracks", "quest_gate", "yalahar_town_gate", "ticket", "world_change", "partial_quest_callback")
# Holds that crates/gameplay/content/src/content/npc_catalogue/subtype_trades.rs turns into offers.
RESTORED = {
    "FLUID_SOURCE_ENUM_IS_NOT_NATIVE_TRANSACTION_QUANTITY", "FLUID_WATER_VARIANT_NATIVE_BINDING_UNQUALIFIED",
    "SOURCE_FLUID_SUBTYPE_NATIVE_BINDING_UNQUALIFIED", "VARIANT_SAME_TUPLE_TWO_WIKI_NOT_PROVEN",
}
NPC_KEY = re.compile(r"^oteryn:npc\.[a-z0-9_]+$")
SERVICE_KEY = re.compile(r"^oteryn:service\.[a-z0-9_.]+")
COORDINATE = re.compile(r"Position\s*\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)")
SPAWN_WORDS = {"yes", "no", "hi", "hello", "bye", "trade"}


def words(text):
    """Text without highlighting, case, quotes and spacing, so that only its wording is compared."""
    text = unicodedata.normalize("NFKC", str(text)).replace("’", "'").replace("‘", "'")
    return re.sub(r"[^\w|$%+'-]+", " ", text.replace("{", "").replace("}", "")).strip().lower()


class Ours:
    def __init__(self, root):
        self.root, self.npcs, self.by_service, self.by_file = root, {}, {}, {}
        self.offers, self.held = collections.defaultdict(list), collections.defaultdict(list)
        self.routes, self.talk, self.lines = collections.defaultdict(list), {}, collections.defaultdict(set)
        self.places, self.move, self.look = collections.defaultdict(list), {}, {}
        self.corpus, self.files = set(), None
        for path, record in records(root / NPC, "npcs"):
            declared = record["declaration"]
            key = declared["identity"]["key"]
            self.npcs[key] = (declared, path.relative_to(root).as_posix())
            for service in declared["services"]:
                self.by_service[service["key"]] = key
            for bound in record.get("source_bindings", ()):
                if bound["identity_namespace"] == "crystalserver/npc-file":
                    self.by_file.setdefault(bound["external_id"], key)
        for path, record in records(root / "content/behaviors", "behaviors"):
            key = record["definition"]["identity"]["key"]
            if ".npc." in key:
                self.move[key] = (record["authoring"]["profile"]["movement"], path.relative_to(root).as_posix())
        for path, record in records(root / "content/presentations/definitions", "presentations"):
            key = record["definition"]["identity"]["key"]
            if ".npc." in key:
                self.look[key] = (record["authoring"]["profile"], path.relative_to(root).as_posix())
        for path, record in records(root / TALK, "dialogues"):
            declared = record["declaration"]
            self.talk[declared["identity"]["key"]] = (declared, path.relative_to(root).as_posix())
        for path, record in records(root / "content/world/npc-placements", "placements"):
            declared = record["declaration"]
            cell = declared["cell"]
            self.places[declared["npc"]].append(((cell["x"], cell["y"], abs(cell["floor"])), path.relative_to(root).as_posix()))
        # Shops whose held offers open at a quest value (npc_catalogue/quest_access.rs).
        gated = {r["npc"] for r in load(root / "content/quests/native-service-access.json")["rules"]}
        fluids = {item_id(k) for k in load(root / "content/npcs/trade-subtypes.json")["containers"]}
        self.restored = lambda npc, held, item: npc in gated or held in RESTORED and item in fluids
        for path, record in [*records(root / TRADE, "trade"), *records(root / TRAVEL, "travel")]:
            declared = record["declaration"]
            npc, name = self.by_service.get(declared["identity"]["key"]), path.relative_to(root).as_posix()
            self.walk(declared, npc, name)
            for field in declared["fields"]:
                if "held" in field["field_path"]:
                    self.hold(field, npc, name)

        for path in sorted((root / "content").rglob("*.json")):
            relative = path.relative_to(root).as_posix()
            if "/definitions/" in relative or "/world/p" in relative or "/world/terrain" in relative or "/assets/" in relative:
                continue
            if path.stat().st_size > 30_000_000:
                continue
            text = path.read_text(encoding="utf-8")
            if "oteryn:npc." in text or "dialogues" in relative or "/npcs/" in relative or "/quests/" in relative or "trade" in relative or "travel" in relative:
                self.walk(json.loads(text), None, relative)
        self.walk(load(root / ROUTES), None, ROUTES)
        grizzly = "content/quests/killing-in-the-name-of.json"
        self.walk(load(root / grizzly), load(root / "content/npcs/grizzly-vendor.json")["npc"], grizzly)
        source = re.compile(r'"((?:[^"\\]|\\.){1,2000})"')
        for folder in ("crates", "apps"):
            for path in sorted((root / folder).rglob("*")):
                if path.suffix not in (".rs", ".json") or "fixture" in path.as_posix() or path.stat().st_size > 30_000_000:
                    continue
                text = path.read_text(encoding="utf-8", errors="replace")
                if "npc" not in text and "npc" not in path.as_posix():
                    continue
                relative = path.relative_to(root).as_posix()
                quoted = {words(t.replace('\\"', '"').replace("\\n", " ")) for t in source.findall(text)}
                self.corpus |= quoted
                for key in set(re.findall(r"oteryn:npc\.[a-z0-9_]+", text)):
                    self.lines[key] |= quoted

    def near(self, key, word):
        """A content or gameplay file outside the definition shards that holds both the NPC and the word."""
        if self.files is None:
            self.files = []
            for folder in ("content/npcs", "content/quests", "content/dialogues", "content/encounters", "crates/gameplay"):
                for path in sorted((self.root / folder).rglob("*")):
                    relative = path.relative_to(self.root).as_posix()
                    if path.suffix in (".json", ".rs") and "/definitions/" not in relative and path.stat().st_size < 1_000_000:
                        self.files.append((relative, path.read_text(encoding="utf-8", errors="replace").lower()))
        name, whole = key.rsplit(".", 1)[-1], re.compile(rf"\b{re.escape(word)}\b")
        return next((path for path, text in self.files if name in text and word in text and whole.search(text)), None)

    def hold(self, field, npc, name):
        try:
            held = json.loads(field["value"]["value"])
        except ValueError:
            return
        offer = held.get("old_native_offer") or held.get("native_offer") or {}
        if offer.get("item"):
            reason = held.get("reason") or held.get("disposition") or held.get("access_state")
            item = item_id(offer["item"])
            if self.restored(npc, reason, item):
                self.offers[npc].append((item, offer["direction"], offer["unit_price"], offer.get("count") or 1, offer.get("sub_type"), 3031, name, True))
            else:
                self.held[npc].append((item, offer.get("direction"), offer.get("unit_price"), reason, name))

    def walk(self, value, npc, name):
        """Collect offers, routes and text of any overlay shape, with the NPC that owns them."""
        if isinstance(value, list):
            for entry in value:
                self.walk(entry, npc, name)
            # Compact rows: [npc or service key, ...]
            heads = [v for v in value if isinstance(v, str)]
            owner = next((v for v in heads if NPC_KEY.match(v)), None)
            if owner:
                self.lines[owner] |= {words(v) for v in strings(value)}
            return
        if isinstance(value, str):
            text = words(value)
            self.corpus.add(text)
            if npc:
                self.lines[npc].add(text)
            return
        if not isinstance(value, dict):
            return
        named = value.get("npc") or value.get("npc_key") or value.get("key") or ""
        if isinstance(named, dict):
            named = named.get("key", "")
        if isinstance(named, str):
            if NPC_KEY.match(named):
                npc = named
            elif SERVICE_KEY.match(named):
                service = named.split("/")[0]
                npc = self.by_service.get(service) or next((k for k in ["oteryn:npc." + service.rsplit(".", 1)[-1]] if k in self.npcs), npc)
            elif "oteryn:npc." + named in self.npcs and "npc" in value:
                npc = "oteryn:npc." + named
        service = value.get("service")
        if isinstance(service, str) and service in self.by_service:
            npc = self.by_service[service]
        if value.get("direction") in ("SellToPlayer", "BuyFromPlayer") and "item" in value:
            item = value["item"] if isinstance(value["item"], int) else item_id(value["item"])
            currency = value.get("currency")
            self.offers[npc].append((item, value["direction"], value.get("unit_price"), value.get("count") or 1, value.get("sub_type"), item_id(currency) if currency else 3031, name, bool(value.get("requirements"))))
        place = value.get("destination") if isinstance(value.get("destination"), dict) else value
        if isinstance(place.get("x"), int) and isinstance(place.get("floor"), int) and ("price" in value or "destination" in value):
            word = value.get("keyword") or value.get("key")
            self.routes[npc].append(((place["x"], place["y"], abs(place["floor"])), str(word), value.get("price"), value.get("premium"), value.get("min_level"), any(value.get(k) for k in CONDITIONS), value.get("held"), name))
        for key, entry in value.items():
            if key == "fields" and isinstance(entry, list):
                continue
            owner = npc
            if NPC_KEY.match(key):
                owner = key
            elif SERVICE_KEY.match(key):
                owner = self.by_service.get(key, npc)
            elif "oteryn:npc." + key in self.npcs and isinstance(entry, dict):
                owner = "oteryn:npc." + key
            if owner:
                self.lines[owner].add(words(key))
            self.walk(entry, owner, name)


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for key, entry in value.items():
            yield key
            yield from strings(entry)
    elif isinstance(value, list):
        for entry in value:
            yield from strings(entry)


# -- Crystal


def shop_entries(value, seen):
    """Every offer row in an assigned table, also in per-category tables."""
    if not isinstance(value, lua.Table) or id(value) in seen:
        return
    seen.add(id(value))
    if value.get("clientId", "clientid") is not None and (value.get("buy") is not None or value.get("sell") is not None):
        yield value
        return
    for entry in [*value.named.values(), *value.array]:
        yield from shop_entries(entry, seen)


def travel_entries(path, calls):
    """(keyword, price, destination, premium, conditional, line) of every route the file builds."""
    source = path.read_text(encoding="utf-8", errors="replace")
    helper = re.search(r"^([ \t]*)local function addTravelKeyword\(([^)]*)\)(.*?)^\1end", source, re.M | re.S)
    names = [n.strip() for n in helper[2].split(",")] if helper else []
    body = helper[3] if helper else ""
    premium = bool(re.search(r"StdModule\.travel, \{[^}]*premium = true", body))
    found = []
    for call in calls:
        if call.name.split(":")[-1] == "addTravelKeyword" and call.args and isinstance(call.args[0], str) and not isinstance(call.args[0], lua.Sym):
            args = dict(zip(names, call.args))
            place = target(args.get("destination"))
            if place:
                price = lua.literal(args.get("cost"))
                fixed = re.findall(r"StdModule\.travel, \{[^}]*cost = (\d+)", body)
                if "cost" not in names:
                    price = max(map(int, fixed), default=0)
                found.append((call.args[0], price, place, premium, args.get("condition") is not None, call.line))
        elif len(call.args) > 2 and str(call.args[1]) == "StdModule.travel" and isinstance(call.args[2], lua.Table):
            table, place = call.args[2], target(call.args[2].get("destination"))
            if place:
                found.append((None, lua.literal(table.get("cost")) or 0, place, bool(lua.literal(table.get("premium"))), False, call.line))
    return found


def target(value):
    if isinstance(value, lua.Call) and value.name == "Position" and len(value.args) == 3:
        return tuple(value.args)
    match = COORDINATE.search(str(value))
    return tuple(int(n) for n in match.groups()) if match else None


def text_of(value):
    """The fixed text of a reply, or None when a script builds it."""
    if isinstance(value, lua.Table):
        parts = [text_of(v) for v in value.array]
        return " ".join(parts) if parts and all(parts) else None
    return value if isinstance(value, str) and not isinstance(value, lua.Sym) else None


def prices_of_wikis(root):
    """(npc, direction, item name) -> {wiki: prices}; an item may have several quoted prices."""
    found = collections.defaultdict(dict)
    for name, wiki in ((BR, "TibiaWiki BR"), (PL, "Tibiopedia")):
        pages = load(root / name)["pages"]
        for page in pages.values() if isinstance(pages, dict) else pages:
            for direction, offers in (page.get("trades") or {}).items():
                for item, values in offers.items():
                    numbers = {v for v in (values if isinstance(values, list) else [values]) if isinstance(v, int)}
                    found[slug(page["name"]), direction, item.lower()][wiki] = numbers
    for line in (root / CAPTURE).read_text(encoding="utf-8").splitlines():
        page = json.loads(line)
        for field, direction in (("npc_buy_from", "SellToPlayer"), ("npc_sell_to", "BuyFromPlayer")):
            for offer in page.get(field) or ():
                found[slug(offer["npc"]), direction, page["id"]].setdefault("the Global client", set()).add(offer["price"])
    return found


def price_record(wiki, title, direction, identity, items, price=None):
    """The record that states our offer, and our price when one is given."""
    who = re.sub(r"_(day|night)$", "", slug(title))
    client = wiki.get((who, direction, identity), {}).get("the Global client", ())
    if client and (price is None or price in client):
        return f"Global client capture lists it{'' if price is None else f' at {price}'}: {CAPTURE} id {identity}"
    quotes = wiki.get((who, direction, (items.name(identity) or "").lower()), {})
    stated = sorted(w for w, values in quotes.items() if price is None or price in values)
    if len(stated) == 2:
        return f"{SCHEMA} D12/D13/D16: {' and '.join(stated)} list it{'' if price is None else f' at {price}'} ({BR}; {PL})"
    return None


def placements(path):
    found, number = collections.defaultdict(list), 0
    lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    centre = (0, 0)
    for number, line in enumerate(lines, 1):
        entry = dict(re.findall(r'(\w+)="([^"]*)"', line))
        if "centerx" in entry:
            centre = (int(entry["centerx"]), int(entry["centery"]))
        elif "name" in entry and "spawntime" in entry:
            found[slug(ET.fromstring("<a b=\"" + entry["name"] + "\"/>").get("b"))].append(((centre[0] + int(entry["x"]), centre[1] + int(entry["y"]), int(entry["z"])), number))
    return found


# -- comparison


def compare(root, crystal, items):
    ours, report, wiki = Ours(root), Report(), prices_of_wikis(root)
    library = []
    for name in ("shops.lua",):
        for path in sorted(crystal.rglob(name)):
            library.append((path.relative_to(crystal).as_posix(), {n: v for n, v, _ in lua.read(path).scan()[0]}))
    spawned = placements(crystal / "data-global/world/world-npc.xml")
    seen = set()
    for path in sorted((crystal / "data-global/npc").rglob("*.lua")):
        script = lua.read(path)
        assignments, calls = script.scan()
        fields = {n: (v, line) for n, v, line in assignments}
        name = fields.get("npcConfig.name", (None, 0))[0]
        created = next((c.args[0] for c in calls if c.name == "Game.createNpcType" and c.args), None)
        title = next((str(v) for v in (created, fields.get("internalNpcName", (None,))[0], name) if isinstance(v, str) and not isinstance(v, lua.Sym)), path.stem)
        where = path.relative_to(crystal).as_posix()
        key = next((k for k in (ours.by_file.get(path.stem), "oteryn:npc." + slug(title), "oteryn:npc." + slug(path.stem)) if k in ours.npcs), None)
        if key is None:
            placed = spawned.get(slug(title))
            reason = "we have no such NPC" if placed else "we have no such NPC; Crystal's world file does not place it either"
            report.add("npc", "crystal:" + (slug(title) or title), "exists", None, title, "-", where + ":1", "gap" if placed else "unclear", reason)
            continue
        seen.add(key)
        shop(report, ours, key, title, assignments, fields, library, where, items, wiki, path.read_text(encoding="utf-8", errors="replace"))
        travel(report, ours, key, path, calls, where)
        services(report, ours, key, path, calls, where)
        talk(report, ours, key, path, calls, fields, where)
        body(report, ours, key, fields, where, spawned.get(slug(title), []))
    for key in sorted(set(ours.npcs) - seen):
        report.add("npc", key, "exists", "present", None, ours.npcs[key][1], "-", "unclear", "only we have this NPC")
    return report


def shop(report, ours, key, title, assignments, fields, library, where, items, wiki, source):
    seen, rows = set(), []
    for _, value, _ in assignments:
        rows += [(row, where) for row in shop_entries(value, seen)]
    for path, values in library:
        # The shared config is built from its table of categories when the server starts.
        for shared in re.findall(r"\b(\w+ShopConfig)(?:Table)?\b", source):
            rows += [(row, path) for row in shop_entries(values.get(shared + "Table"), seen)]
    mine = collections.defaultdict(list)
    for offer in ours.offers.get(key, []):
        mine[offer[0], offer[1]].append(offer)
    money = lua.literal(fields["npcConfig.currency"][0]) if "npcConfig.currency" in fields else 3031
    done, touched = set(), set()
    for row, path in rows:
        identity = lua.literal(row.get("clientId", "clientid"))
        place = f"{path}:{row.line}"
        for side, direction in (("buy", "SellToPlayer"), ("sell", "BuyFromPlayer")):
            price = lua.literal(row.get(side))
            kind = lua.literal(row.get("subType", "subtype")) or lua.literal(row.get("count")) or 1
            if not isinstance(price, (int, float)) or (identity, direction, price, kind) in done:
                continue
            done.add((identity, direction, price, kind))
            touched.add((identity, direction))
            field = f"{'sells' if side == 'buy' else 'buys'} {items.label(identity)}"
            offers = mine.get((identity, direction), [])
            report.compared["offer", "offer"] += 1
            if not offers:
                hold = next((h for h in ours.held.get(key, []) if h[:2] == (identity, direction)), None)
                twin = next((o for (i, d), group in mine.items() for o in group if d == direction and i and (items.name(i) or "").lower() == (items.name(identity) or "-").lower()), None)
                if hold:
                    report.add("offer", key, field, f"held at {hold[2]}", price, hold[4], place, "gap", "we hold the offer back: " + str(hold[3]))
                elif kit := next((o for (i, d), group in mine.items() for o in group if d == direction and i and o[2] == price and (items.name(identity) or "-").lower().split()[0] in (items.name(i) or "").lower().split() and "kit" in (items.name(i) or "").lower()), None):
                    report.add("offer", key, field, f"{items.label(kit[0])} at {kit[2]}", price, kit[6], place, "unclear", "we trade the kit of the same furniture at that price")
                elif slip := next((o for i in items.ids(row.get("itemName", "itemname")) for o in mine.get((i, direction), []) if i != identity), None):
                    report.add("offer", key, field, f"{items.label(slip[0])} at {slip[2]}", price, slip[6], place, "unclear", "Crystal's row names that item but gives another id")
                elif twin:
                    report.add("offer", key, field, f"{items.label(twin[0])} at {twin[2]}", price, twin[6], place, "unclear", "we trade another id of the same name")
                elif identity not in items.by_id:
                    report.add("offer", key, field, None, price, TRADE, place, "gap", "no such offer; the item is absent from Crystal's items.xml")
                else:
                    report.add("offer", key, field, None, price, TRADE, place, "gap", "no such offer" if mine else "this NPC has no shop")
                continue
            if any(o[2] == price for o in offers):
                same = [o for o in offers if o[2] == price]
                if all(o[5] != money for o in same):
                    report.add("offer", key, field + " currency", items.label(same[0][5]), items.label(money), same[0][6], place, "unclear", "no record states our currency")
                continue
            best = min(offers, key=lambda o: (o[3] != kind and o[4] != kind, abs((o[2] or 0) - price)))
            record = price_record(wiki, title, direction, identity, items, best[2])
            report.add("offer", key, field + " price", best[2], price, best[6], place, "deliberate" if record else "unclear", record or "no record states our price")
    for (identity, direction), offers in sorted(mine.items(), key=str):
        if (identity, direction) not in touched and identity:
            if any((items.name(i) or "").lower() == (items.name(identity) or "-").lower() and d == direction for i, d in touched):
                continue
            record = price_record(wiki, title, direction, identity, items)
            field = f"{'sells' if direction == 'SellToPlayer' else 'buys'} {items.label(identity)}"
            report.add("offer", key, field, offers[0][2], None, offers[0][6], where + ":1", "deliberate" if record else "unclear", record or "only we have this offer")


def travel(report, ours, key, path, calls, where):
    mine, matched = ours.routes.get(key, []), set()
    for keyword, price, place, premium, conditional, line in travel_entries(path, calls):
        report.compared["travel", "route"] += 1
        near = [r for r in mine if r[0][2] == place[2] and abs(r[0][0] - place[0]) + abs(r[0][1] - place[1]) <= 6]
        near = near or [r for r in mine if keyword and slug(r[1]) == slug(keyword)]
        field = f"route {keyword or place}"
        if not near:
            held = next((f["value"]["value"] for f in ours.npcs[key][0]["fields"] if f["field_path"].endswith("travel.unadmitted_routes")), "")
            reason = "we hold the route back" if re.search(rf"Position\({place[0]}, {place[1]}, {place[2]}\)", held) else "no such destination"
            report.add("travel", key, field, None, f"{place} for {price}", TRAVEL, f"{where}:{line}", "gap", reason)
            continue
        matched |= {r[0] for r in near}
        best = next((r for r in near if r[2] == price), near[0])
        for name, a, b in (("place", best[0], place), ("price", best[2], price), ("premium", bool(best[3]), premium)):
            if a != b and not (name == "price" and not isinstance(b, (int, float))):
                report.add("travel", key, f"{field} {name}", a, b, best[7], f"{where}:{line}", "unclear", f"no record states our {name}")
        if best[6]:
            report.add("travel", key, field, "held", place, best[7], f"{where}:{line}", "gap", "we hold the route back")
        if conditional and not best[5] and not any(r[5] for r in near):
            report.add("travel", key, f"{field} condition", None, "the script checks a condition", best[7], f"{where}:{line}", "unclear", "our route record has no condition; code may check it")


def services(report, ours, key, path, calls, where):
    declared, name = ours.npcs[key]
    mine = {s["key"].split("service.")[1].split(".")[0] for s in declared["services"]}
    source = path.read_text(encoding="utf-8", errors="replace")
    line = lambda needle: source[: source.find(needle)].count("\n") + 1
    lines = " ".join(ours.lines.get(key, ()))
    for service, needle in (("bank", "parseBank"), ("blessing", "StdModule.bless"), ("promotion", "StdModule.promotePlayer")):
        report.compared["service", service] += 1
        if needle in source and service not in mine and service not in lines:
            report.add("service", key, service, None, "offered", name, f"{where}:{line(needle)}", "gap", "the NPC has no such service")
        if service in mine and needle not in source and service not in source.lower():
            report.add("service", key, service, "offered", None, name, where + ":1", "unclear", "only we offer it here")
    taught = collections.OrderedDict()
    for call in calls:
        if len(call.args) > 2 and str(call.args[1]) == "StdModule.learnSpell" and isinstance(call.args[2], lua.Table):
            table = call.args[2]
            taught[str(table.get("spellName"))] = (f"{lua.literal(table.get('price'))} gold, level {lua.literal(table.get('level'))}", call.line)
    for spell, (terms, number) in taught.items():
        report.compared["service", "taught spell"] += 1
        report.add("service", key, f"teaches {spell}", None, terms, name, f"{where}:{number}", "deliberate", SPELL_RULES)


def talk(report, ours, key, path, calls, fields, where):
    declared = ours.npcs[key][0]
    dialogue, name = ours.talk.get((declared["dialogue"] or {}).get("key"), ({}, TALK))
    mine = collections.defaultdict(set)

    def collect(entries):
        for entry in entries:
            for trigger in entry["triggers"]:
                mine[trigger.lower().strip()].add(words(" ".join(entry["reply"])))
            collect(entry.get("children", ()))

    collect(dialogue.get("keywords", ()))
    lines = ours.lines.get(key, set())
    said = {v for group in mine.values() for v in group}
    done, taught = set(), any("StdModule.learnSpell" in map(str, c.args[1:2]) for c in calls)
    greeted = set()
    for call in calls:
        kind = call.name.split(":")[-1]
        if kind == "npcHandler" or call.name == "npcHandler:setMessage" and len(call.args) == 2:
            field = {"MESSAGE_GREET": "greet", "MESSAGE_FAREWELL": "farewell", "MESSAGE_WALKAWAY": "walkaway", "MESSAGE_SENDTRADE": "send_trade"}.get(str(call.args[0]))
            text = text_of(call.args[1])
            if field and text:
                later, _ = field in greeted, greeted.add(field)
                ours_text = dialogue.get(field)
                value = " ".join(ours_text) if isinstance(ours_text, list) else ours_text
                if words(text) in lines or words(text) in ours.corpus:
                    continue
                if words(value or "") != words(text) and (later or value):
                    # A later message of the same kind is the one for another quest state.
                    grade = "gap" if later else "unclear"
                    reason = "we lack this line of a quest state" if later else "another text, no record states which"
                    report.add("talk", key, f"{field} for a quest state" if later else field, None if later else value, text, name, f"{where}:{call.line}", grade, reason)
                elif not value:
                    report.compare("talk", key, field, value, text, name, f"{where}:{call.line}", note="the NPC has no such line")
        if kind not in ("addKeyword", "addAliasKeyword") or not call.args or not isinstance(call.args[0], lua.Table):
            continue
        handler = str(call.args[1]) if len(call.args) > 1 else ""
        if kind == "addKeyword" and handler != "StdModule.say":
            continue
        triggers = [str(t).lower().strip() for t in call.args[0].array if isinstance(t, str) and not isinstance(t, lua.Sym)]
        text = text_of(call.args[2].get("text")) if kind == "addKeyword" and len(call.args) > 2 and isinstance(call.args[2], lua.Table) else None
        for trigger in triggers[:1] if len(triggers) > 1 and kind == "addKeyword" else triggers:
            report.compared["talk", "keyword"] += 1
            if trigger in done or trigger in SPAWN_WORDS:
                continue
            done.add(trigger)
            if trigger in mine:
                reply = words(text) if text else None
                if reply and reply not in mine[trigger] and reply not in said and reply not in lines and reply not in ours.corpus:
                    report.add("talk", key, f"reply to {trigger}", sorted(mine[trigger])[0], text, name, f"{where}:{call.line}", "unclear", "another text, no record states which")
                continue
            if words(trigger) in lines or any(words(trigger) == t for t in lines):
                continue
            if text and words(text) in ours.corpus and words(text) in said | lines:
                report.add("talk", key, f"keyword {trigger}", None, text, name, f"{where}:{call.line}", "gap", "we have the reply under another word only")
                continue
            if text and re.search(r"\b(spells?|runes?|learn)\b", text) and taught:
                report.add("talk", key, f"keyword {trigger}", None, text or "(script)", name, f"{where}:{call.line}", "deliberate", SPELL_RULES)
                continue
            report.add("talk", key, f"keyword {trigger}", None, text or "(script)", name, f"{where}:{call.line}", "gap", "the NPC does not answer this word" if mine or lines else "the NPC has no talk at all")
    source = re.sub(r"--[^\n]*", "", path.read_text(encoding="utf-8", errors="replace"))
    blob = None
    for match in re.finditer(r'MsgContains\(\s*message\s*,\s*"([^"]+)"\s*\)|message(?::lower\(\))? == "([^"]+)"', source):
        word = (match[1] or match[2]).lower().strip()
        if word in done or word in SPAWN_WORDS or word in mine or len(word) < 4:
            continue
        done.add(word)
        report.compared["talk", "script word"] += 1
        if blob is None:
            blob = " | ".join([*lines, *mine, *said])
        if words(word) not in blob:
            number = source[: match.start()].count("\n") + 1
            if re.search(r"bank|balance|deposit|withdraw|transfer|change", word) or "spell" in word:
                continue
            beside = ours.near(key, word)
            reason = f"the script answers it; {beside} names both" if beside else "the script answers it; no text or code of ours that names this NPC holds the word"
            report.add("talk", key, f"script word {word}", None, word, name, f"{where}:{number}", "unclear" if beside else "gap", reason)
    voices(report, key, dialogue, declared, fields, where, name, lines, ours)


def voices(report, key, dialogue, declared, fields, where, name, lines, ours):
    value = fields.get("npcConfig.voices", (None, 0))[0]
    theirs = {str(v.get("text")): v.line for v in value.tables() if v.get("text")} if isinstance(value, lua.Table) else {}
    mine = {v["text"] for v in (dialogue.get("voices") or {}).get("entries", ())}
    for field in declared["fields"]:
        if field["field_path"].endswith("npc.voice_lines"):
            mine |= {v["text"] for v in json.loads(field["value"]["value"])}
    known = {words(v) for v in mine}
    for text, line in theirs.items():
        report.compared["talk", "voice"] += 1
        if words(text) not in known and words(text) not in lines:
            report.add("talk", key, "voice", None, text, name, f"{where}:{line}", "gap", "we have no such line" if mine else "the NPC has no voice lines")
    for text in sorted(mine):
        if words(text) not in {words(t) for t in theirs}:
            report.add("talk", key, "voice", text, None, name, where + ":1", "unclear", "only we have this line")


def body(report, ours, key, fields, where, spawned):
    declared = ours.npcs[key][0]
    move, name = ours.move.get((declared["behavior"] or {}).get("key"), ({}, "-"))
    wander = move.get("wander") or {}
    radius, line = fields.get("npcConfig.walkRadius", (None, 1))
    if not wander and lua.literal(radius) and lua.literal(fields.get("npcConfig.walkInterval", (0,))[0]):
        report.add("body", key, "walk radius", None, lua.literal(radius), name, f"{where}:{line}", "gap", "the NPC never walks")
        fields = {k: v for k, v in fields.items() if not k.startswith("npcConfig.walk")}
    for field, mine in (("walkRadius", wander.get("radius_tiles", 0)), ("walkInterval", wander.get("interval_ms", 0))):
        value, line = fields.get("npcConfig." + field, (None, 1))
        value = lua.literal(value)
        if isinstance(value, (int, float)) and not (field == "walkInterval" and not mine and not wander):
            report.compare("body", key, {"walkRadius": "walk radius", "walkInterval": "walk interval"}[field], mine, value, name, f"{where}:{line}")
    outfit, line = fields.get("npcConfig.outfit", (None, 1))
    look, name = ours.look.get((declared["presentation"] or {}).get("key"), ({}, "-"))
    if isinstance(outfit, lua.Table) and outfit.get("lookType"):
        mine = re.search(r"outfit/(\d+)", look.get("asset_binding") or "")
        report.compare("body", key, "outfit", int(mine[1]) if mine else None, lua.literal(outfit.get("lookType")), name, f"{where}:{line}")
        colors = look.get("outfit_colors") or look.get("colors") or look.get("outfit") or {}
        if colors:
            keys = ("head", "body", "legs", "feet")
            pair = [tuple(colors.get(k, 0) for k in keys), tuple(lua.literal(outfit.get("look" + k.title())) or 0 for k in keys)]
            report.compare("body", key, "outfit colours", *pair, name, f"{where}:{line}")
            report.compare("body", key, "outfit addons", colors.get("addons", 0), lua.literal(outfit.get("lookAddons")) or 0, name, f"{where}:{line}")
    mine = ours.places.get(key, [])
    source = "data-global/world/world-npc.xml"
    for place, number in spawned:
        report.compared["body", "position"] += 1
        close = [p for p, _ in mine if p[2] == place[2] and max(abs(p[0] - place[0]), abs(p[1] - place[1])) <= 1]
        if place in [p for p, _ in mine]:
            continue
        if close:
            report.add("body", key, "position", close[0], place, mine[0][1], f"{source}:{number}", "unclear", "one tile apart")
        elif mine:
            report.add("body", key, "position", [p for p, _ in mine][:3], place, mine[0][1], f"{source}:{number}", "unclear", "no record states our position")
        else:
            other = any(str(place[0]) in t for t in ours.lines.get(key, ()))
            report.add("body", key, "position", None, place, "content/world/npc-placements", f"{source}:{number}", "unclear" if other else "gap", "another file places it" if other else "the NPC stands nowhere")

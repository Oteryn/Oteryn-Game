"""Apply W4 donor facts before the native World writer seals the package."""

import hashlib
import json

SOURCE = "imports/canary/w4-content.json"
ROOTTHINGS = ("rootthing_amber_shaper", "rootthing_nutshell")
# Crystal 201189f8 data/scripts/lib/shops.lua:1-156, the SupplyShopConfigTable that
# Battlemart opens, lists no exercise wraps; the Canary capture does.
CRYSTAL_ABSENT_OFFERS = {"battlemart": frozenset({50293, 50294, 50295})}
# cael.lua:34-35 names the dragon statue and throne kits but gives the ids of the built
# furniture, which cannot be carried. The client capture item-cyclopedia-capture-1 has the
# kits as 10216 and 10288; construction_kits.lua:48-50 builds the furniture from them.
KIT_OFFERS = {"cael": {10212: 10216, 10286: 10288}}
# Crystal 201189f8 poor_soul.lua:19 drops corpse 33891, "some mortal essence"
# (items.xml:63498), which is no container. Crystal puts none of the
# poor_soul.lua:69-86 loot into it.
CRYSTAL_NO_LOOT = frozenset({"poor_soul"})
# Crystal 201189f8 michael_the_stalwart.lua:24 names corpse 44832 as unconfirmed,
# and Crystal items.xml has no row for 44832.
CRYSTAL_ABSENT_CORPSES = frozenset({"michael_the_stalwart"})


def read(root):
    data = json.loads((root / SOURCE).read_bytes())
    for name in CRYSTAL_NO_LOOT:
        del data["loot"][name]
    for name in CRYSTAL_ABSENT_CORPSES:
        del data["corpses"][name]
    return data


def item(number):
    return dict(
        family="Item", key=f"oteryn:item.tibia.i{number}", revision="definition-r1"
    )


def install(root, package):
    data = read(root)
    declarations = package / "definitions/declarations.json"
    reference = package / "definitions/reference.json"
    doc = json.loads(declarations.read_bytes())
    refs = json.loads(reference.read_bytes())
    profiles = {r["target"]["key"]: r["data"] for r in doc["authoring_profiles"]}
    for name, xp in data["experience"].items():
        profiles["oteryn:creature." + name]["profile"]["experience"] = xp
    records = {r["identity"]["key"]: r for r in refs["records"]}
    for name, rolls in data["loot"].items():
        table = records["oteryn:loot.creature." + name]
        table["entries"] = [
            dict(item=item(i), min_count=1, max_count=count, probability_ppm=ppm)
            for i, count, ppm in rolls
        ]
    by_key = {r["identity"]["key"]: r for r in doc["records"]}
    for name, shop in data["shops"].items():
        key = "oteryn:service.trade." + name
        identity = dict(key=key, revision="definition-r1")
        npc = by_key["oteryn:npc." + name]
        service = dict(family="Service", **identity)
        if service not in npc["services"]:
            npc["services"].append(service)
        offers = [
            dict(
                item=item(KIT_OFFERS.get(name, {}).get(i, i)),
                direction=shop["direction"],
                unit_price=price,
            )
            for i, price in shop["prices"]
            if i not in CRYSTAL_ABSENT_OFFERS.get(name, ())
        ]
        offers.sort(key=lambda offer: offer["item"]["key"])
        row = dict(kind="Service", identity=identity, offers=offers, fields=[])
        if key in by_key:
            if by_key[key] != row:
                raise ValueError(f"W4 shop conflicts with {key}")
        else:
            doc["records"].append(row)
    for target, document in ((declarations, doc), (reference, refs)):
        target.write_text(
            json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n"
        )


def extend_corpses(root, records):
    from boss_conditional_item_reference import definition

    known = {row["identity"]["key"] for row in records}
    for number in read(root)["corpses"].values():
        key = item(number)["key"]
        if key not in known:
            records.append(definition(key))


def bind_corpses(root, profiles):
    data = read(root)
    for name, number in data["corpses"].items():
        profile = profiles[("Creature", "oteryn:creature." + name, "definition-r1")]
        profile["profile"]["details"]["corpse_item"] = item(number)


def bind_native(root, creatures, *, rootthings_only=False):
    data = read(root)
    records = {r["profile"]["target"]["key"]: r for r in creatures["records"]}
    if not rootthings_only:
        for name, xp in data["experience"].items():
            records["oteryn:creature." + name]["profile"]["data"]["profile"]["experience"] = xp
    names = ROOTTHINGS if rootthings_only else data["corpses"]
    for name in names:
        record = records["oteryn:creature." + name]
        profile = record["profile"]
        profile["data"]["profile"]["details"]["corpse_item"] = item(data["corpses"][name])
        if closure := record.get("attack_definitions"):
            index, = (
                i for i, bound in enumerate(closure["profiles"])
                if bound["target"] == profile["target"]
            )
            closure["profiles"][index] = profile


def admit_rootthings(root, items, order):
    from srx1_profile_updates import same_projected_record

    # Crystal's previous bodies are the second stages of the Canary decay chains.
    # Michael's unconfirmed 44832 has ground flags only. Never admit it as a container.
    data = read(root)
    xml = (root / "imports/canary/items-xml/items.xml").read_bytes()
    expected = {data["corpses"][name] for name in ROOTTHINGS}
    xml_digest = hashlib.sha256(xml).hexdigest()
    existing = {
        row["production_definition"]["production_key"]: row for row in items["records"]
    }
    for capture in data["rootthing_bodies"]:
        record = capture["record"]
        binding = record["production_binding"]
        number = int(binding["external_id"])
        if (
            capture["xml_sha256"] != xml_digest
            or binding["target"] != item(number)
            or record["admission"]["legal_destinations"] != ["Ground"]
        ):
            raise ValueError(f"Invalid W4 corpse capture for {number}")
        expected.remove(number)
        key = binding["target"]["key"]
        if key not in existing:
            items["records"].append(record)
            existing[key] = record
        elif existing[key] != record and not same_projected_record(existing[key], record):
            raise ValueError(f"Conflicting W4 corpse Item {key}")
    if expected:
        raise ValueError(f"Missing W4 bodies {expected}")
    items["records"].sort(key=order)

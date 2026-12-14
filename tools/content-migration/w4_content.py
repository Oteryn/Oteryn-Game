"""Apply W4 donor facts before the native World writer seals the package."""

import hashlib
import json

SOURCE = "imports/canary/w4-content.json"


def read(root):
    return json.loads((root / SOURCE).read_bytes())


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
            dict(item=item(i), direction=shop["direction"], unit_price=price)
            for i, price in shop["prices"]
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


def bind_native(root, creatures):
    data = read(root)
    profiles = {
        r["profile"]["target"]["key"]: r["profile"]["data"]["profile"]
        for r in creatures["records"]
    }
    for name, xp in data["experience"].items():
        profiles["oteryn:creature." + name]["experience"] = xp
    for name, number in data["corpses"].items():
        profiles["oteryn:creature." + name]["details"]["corpse_item"] = item(number)


def admit_rootthings(root, items, order):
    # Crystal's previous bodies are the second stages of the Canary decay chains.
    # Michael's unconfirmed 44832 has ground flags only. Never admit it as a container.
    # The amber shaper keeps Crystal's 48401 body, which the W01 death witness pins.
    data = read(root)
    xml = (root / "imports/canary/items-xml/items.xml").read_bytes()
    expected = {data["corpses"]["rootthing_nutshell"]}
    for capture in data["rootthing_bodies"]:
        record = capture["record"]
        binding = record["production_binding"]
        number = int(binding["external_id"])
        if (
            capture["xml_sha256"] != hashlib.sha256(xml).hexdigest()
            or binding["target"] != item(number)
            or record["admission"]["legal_destinations"] != ["Ground"]
        ):
            raise ValueError(f"Invalid W4 corpse capture for {number}")
        expected.remove(number)
        items["records"].append(record)
    if expected:
        raise ValueError(f"Missing W4 bodies {expected}")
    items["records"].sort(key=order)

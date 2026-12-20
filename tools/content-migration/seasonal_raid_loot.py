"""Add the retained seasonal Jester items to the current native loot owner."""
import hashlib
import json

CAPTURE = "docs/reference/content-prep/prey-content-1/creature-source-profiles/undead_jester.json"
CAPTURE_SHA256 = "aeb4d776f8a06310c4fbd73b9fadc19c0156c7fd42976812c391f13e495decbd"
LOOT = "tools/content-schema/native-gameplay/loot-tables.json"
JESTER = "oteryn:creature.undead_jester"
# The retained Oteryn seasonal reward mapping translates the Forgotten Server
# donor IDs. Current canonical rolls (fish and stone skin amulet) retain precedence.
ITEM_IDS = {9108: 8853, 9694: 8779, 9695: 8780, 9696: 8781, 9697: 8782, 9698: 8783, 9699: 8784}


def source_monster(root):
    raw = (root / CAPTURE).read_bytes()
    if hashlib.sha256(raw).hexdigest() != CAPTURE_SHA256:
        raise ValueError("Undead Jester source capture digest")
    return json.loads(raw)["tfs16_source_definition"]["root"]


def apply(root, generated, profile_path, manifest_path, canonical):
    from build_full_spell_artifact import native_loot_yield_facts

    monster = source_monster(root)
    loot, = [row for row in monster["children"] if row["tag"] == "loot"]
    drops = {}
    for row in loot["children"]:
        attributes = row["attributes"]
        item = ITEM_IDS.get(int(attributes["id"]))
        if item is not None:
            chance = int(attributes["chance"])
            if item in drops or row["children"] or not 0 < chance <= 100_000:
                raise ValueError("Undead Jester seasonal source loot changed")
            drops[item] = chance * 10
    if set(drops) != set(ITEM_IDS.values()):
        raise ValueError("Undead Jester seasonal loot set changed")

    document = json.loads(generated[LOOT])
    profiles = {row["production_definition"]["production_key"]: row
                for row in json.loads(generated[profile_path])["records"]}
    binding, = [row for row in document["creature_loot"] if row["creature"]["key"] == JESTER]
    table, = [row for row in document["tables"] if row["identity"] == binding["loot"]]
    entries = {row["item"]["key"]: row for row in table["entries"]}
    items = {row["item"]["key"]: row for row in document["items"]}
    for item, probability in drops.items():
        key = f"oteryn:item.tibia.i{item}"
        ref = {"family": "Item", "key": key, "revision": "definition-r1"}
        facts = native_loot_yield_facts(ref, profiles[key])
        if facts is None:
            raise ValueError(f"Undead Jester loot custody unavailable: {key}")
        if key not in entries:
            table["entries"].append({
                "item": ref, "min_count": 1, "max_count": 1, "probability_ppm": probability,
            })
        if key not in items or not items[key]["materializable"]:
            items[key] = facts
    document["items"] = [items[key] for key in sorted(items)]
    raw = canonical(document)
    generated[LOOT] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["loot_tables"]["sha256"] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)


def jester_corpse_id(root):
    monster = source_monster(root)
    look, = [row["attributes"] for row in monster["children"] if row["tag"] == "look"]
    if look["corpse"] != "20522":
        raise ValueError("Undead Jester source corpse changed")
    # The retained 20522 corpse maps to Global Item 18241.
    return 18241


def admit_jester_corpse(root, creatures, items, order):
    from encounter_corpse_items import source_policies
    import ordinary_corpse_cohort as corpse
    from qengine_reward_item_profiles import CLIENT, CLIENT_SHA, source

    body = jester_corpse_id(root)
    policies = source_policies(root, roots=(body,))
    raw = (root / CLIENT).read_bytes()
    if hashlib.sha256(raw).hexdigest() != CLIENT_SHA:
        raise ValueError("Undead Jester corpse appearance bank changed")
    appearances = source.engine_items.load_appearance_objects(raw)
    bindings = source.binding_index((root / "imports/crystalserver/bindings/items.json").read_bytes())
    present = {row["production_definition"]["production_key"]: row for row in items["records"]}
    for item, (capacity, duration, target) in policies.items():
        flags = appearances[item]["flags"]
        if not flags.get("flags.corpse") or flags.get("flags.take") or flags.get("flags.cumulative"):
            raise ValueError(f"Invalid seasonal corpse appearance custody: {item}")
        solid = bool(flags.get("flags.unpass"))
        movable = not flags.get("flags.unmove")
        facts = {
            "capacity": capacity,
            "duration_millis": duration,
            "target": target,
            "weight": 0,
            "movable": movable,
            "pickupable": False,
            "has_height": bool(flags.get("flags.height")),
            "blocks_movement": solid,
            "blocks_projectile": bool(flags.get("flags.unsight")),
            "immovable_block_solid": solid and not movable,
        }
        profile = corpse.item_profile(item, facts, bindings)
        key = profile["production_definition"]["production_key"]
        if incumbent := present.get(key):
            if incumbent["admission"]["materializable"]:
                raise ValueError(f"Seasonal corpse already has an admitted owner: {key}")
            items["records"].remove(incumbent)
        items["records"].append(profile)
    items["records"].sort(key=order)
    corpse.bind_creatures((row["profile"] for row in creatures["records"]),
                          {"undead_jester": {"corpse": body}})

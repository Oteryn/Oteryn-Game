"""Keep the current Global Phosphorus reward in the native loot registration."""
import hashlib
import json

LOOT = "tools/content-schema/native-gameplay/loot-tables.json"
CREATURE = "oteryn:creature.phosphorus"
TABLE = "oteryn:loot.creature.phosphorus"
ORIGINAL_SHA256 = "8ca3abe08cc9fc5e4733ce8f12345c142f9d9c56270e4e796d255a0704342bc1"
SCRAP = {"family": "Item", "key": "oteryn:item.tibia.i54640", "revision": "definition-r1"}

# TibiaWiki BR 67547/440733 places Phosphorus among the difficulty-five sources.
# Crystal 201189f8: maior_domus.lua:94 and mimar_haffar.lua:77 give both siblings
# a 20% chance for one scrap. Use that rate until Global publishes a specific rate.
DROP = {"item": SCRAP, "min_count": 1, "max_count": 1, "probability_ppm": 200000}


def apply(root, generated, _profile_path, manifest_path, canonical):
    raw = generated[LOOT] if LOOT in generated else (root / LOOT).read_bytes()
    loot = json.loads(raw)
    candidates = [table for table in loot["tables"] if table["identity"]["key"] == TABLE]
    if len(candidates) != 1:
        raise ValueError("PHOSPHORUS_SCRAP_TABLE")
    table, = candidates
    owners = [row["loot"] for row in loot["creature_loot"] if row["creature"]["key"] == CREATURE]
    if owners != [table["identity"]]:
        raise ValueError("PHOSPHORUS_SCRAP_OWNER")
    items = [row for row in loot["items"] if row["item"] == SCRAP]
    if len(items) != 1 or items[0]["materializable"] is not True:
        raise ValueError("PHOSPHORUS_SCRAP_ITEM")
    entries = [row for row in table["entries"] if row["item"] != SCRAP]
    original = dict(table, entries=entries)
    digest = hashlib.sha256(json.dumps(original, sort_keys=True, separators=(",", ":")).encode())
    if digest.hexdigest() != ORIGINAL_SHA256:
        raise ValueError("PHOSPHORUS_SCRAP_SOURCE_TABLE")
    existing = [row for row in table["entries"] if row["item"] == SCRAP]
    if existing and existing != [DROP]:
        raise ValueError("PHOSPHORUS_SCRAP_CONFLICT")
    if not existing:
        table["entries"].append(DROP)
    generated[LOOT] = canonical(loot)
    manifest = json.loads(generated[manifest_path])
    manifest["loot_tables"]["sha256"] = hashlib.sha256(generated[LOOT]).hexdigest()
    generated[manifest_path] = canonical(manifest)

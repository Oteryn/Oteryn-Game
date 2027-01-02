"""Check published map fields directly, or test the next native provider composition."""
import json
import sys
import unittest
from collections import Counter

import campfire_item_profiles as fields
from inventory_grant_profiles import ROOT, profile_index

# Crystal 201189f8 data/items/items.xml:4370,4420,4455.
EXCEPTIONS = {2129: "magic wall (barrier)", 2136: "smoke", 2140: "ashes (zero damage)"}


def missing_fields(records):
    recipes = json.loads((ROOT / fields.FIELDS).read_bytes())["profiles"]
    ids = {recipe["source"]["server_item_id"] for recipe in recipes} - EXCEPTIONS.keys()
    covered = {
        (row["production_definition"]["production_key"], recipe["source"]["server_item_id"])
        for row in records if (recipe := row["attributes"].get("field_condition"))
    }
    index = json.loads((ROOT / "content/world/placements/index.json").read_bytes())
    missing = {i: item["source_item_id"] for i, item in enumerate(index["palette"])
               if item and item["source_item_id"] in ids
               and (item["key"], item["source_item_id"]) not in covered}
    if not missing:
        return {}

    # The palette is append-only. Count actual top-level placements of missing IDs.
    sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
    try:
        import world_region_codec
    finally:
        sys.path.pop(0)

    counts = Counter()
    for region in index["regions"]:
        sectors = world_region_codec.decode_region((ROOT / region["path"]).read_bytes())[3]
        counts.update(missing[i] for _, tiles in sectors for *_, items in tiles
                      for i, depth, _ in items if not depth and i in missing)
    return dict(sorted(counts.items()))


class MapFieldProfiles(unittest.TestCase):
    def test_map_fields_have_native_profiles(self):
        _, published = profile_index(ROOT)
        document = {"records": []}
        fields.admit_map_fields(ROOT, document, lambda row: row["production_definition"]["production_key"])
        recipes = {r["source"]["server_item_id"]: r
                   for r in json.loads((ROOT / fields.FIELDS).read_bytes())["profiles"]
                   if r["source"]["server"] == "canary"}
        records = list(published.values())
        for row in document["records"]:
            definition = row["production_definition"]
            key = (definition["production_key"], definition["revision_ref"])
            item = int(key[0].removeprefix(fields.PREFIX))
            self.assertEqual(row["attributes"]["field_condition"], recipes[item])
            if key in published:
                self.assertEqual(published[key]["attributes"]["field_condition"],
                                 row["attributes"]["field_condition"])
            else:
                records.append(row)
        self.assertEqual(missing_fields(records), {})


if __name__ == "__main__":
    if "--published" in sys.argv:
        gaps = missing_fields(profile_index(ROOT)[1].values())
        print(json.dumps(gaps))
        sys.exit(bool(gaps))
    unittest.main()

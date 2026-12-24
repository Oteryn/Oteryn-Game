import copy
import json
import unittest
from pathlib import Path

import creature_reference_corrections as subject

ROOT = Path(__file__).resolve().parents[2]


def committed_world():
    definitions = ROOT / "content/world/definitions"
    return tuple(
        json.loads((definitions / name).read_bytes())
        for name in ("reference.json", "declarations.json")
    )


class CreatureReferenceCorrectionsTest(unittest.TestCase):
    def test_applies_to_the_committed_world_and_is_idempotent(self):
        reference, declarations = committed_world()
        facts = subject.load_facts(ROOT)
        subject.apply(reference, declarations, facts)
        once = copy.deepcopy((reference, declarations))
        subject.apply(reference, declarations, facts)
        self.assertEqual(once, (reference, declarations))

    def test_refuses_a_changed_upstream_value(self):
        profile = {"speed": 90}
        with self.assertRaises(ValueError):
            subject._set(profile, ["speed"], 160, 0, "oteryn:creature.x")
        self.assertEqual({"speed": 90}, profile)

    def test_official_balance_creatures_stay_untouched(self):
        ledger = json.loads(
            (ROOT / "content/creatures/official-balance.json").read_bytes()
        )
        official = {
            "oteryn:creature." + row["creature"]
            for name in ("overrides", "reference_overrides")
            for row in ledger[name]
        }
        for change in subject.load_facts(ROOT)["set"]:
            if change["target"][0] == "Creature" and change["path"][0] in (
                "health",
                "experience",
                "armor",
                "resistances",
                "immunities",
            ):
                self.assertNotIn(change["target"][1], official)

    def test_each_creature_value_is_set_once_and_sourced(self):
        reference, declarations = committed_world()
        facts = subject.load_facts(ROOT)
        subject.apply(reference, declarations, facts)
        profiles = {
            row["target"]["key"]: row["data"]["profile"]
            for row in declarations["authoring_profiles"]
            if row["target"]["family"] == "Creature"
        }
        seen = set()
        for change in facts["set"]:
            if change["target"][0] != "Creature":
                continue
            key, field = change["target"][1], change["path"][0]
            if field == "details":
                continue
            self.assertNotIn((key, field), seen)
            seen.add((key, field))
            self.assertTrue(change["source"])
            self.assertEqual(profiles[key].get(field), change["after"])
            if field == "resistances":
                kinds = [row["damage_type"] for row in change["after"]]
                self.assertEqual(kinds, sorted(set(kinds)))
                immune = set(profiles[key].get("immunities", []))
                neutral_or_partial = {
                    row["damage_type"]
                    for row in change["after"]
                    if row["percent"]["numerator"] != 100
                }
                self.assertFalse(immune & neutral_or_partial)

    def test_links_an_added_loot_table_to_its_creature(self):
        reference, declarations = committed_world()
        subject.apply(reference, declarations, subject.load_facts(ROOT))
        records = {
            (r["identity"]["family"], r["identity"]["key"]): r
            for r in reference["records"]
        }
        loot = records[("Creature", "oteryn:creature.glitterscale")]["loot"]
        entries = records[("Loot", loot["key"])]["entries"]
        added, = (
            row
            for row in subject.load_facts(ROOT)["add"]
            if row.get("loot_for") == "oteryn:creature.glitterscale"
        )
        self.assertEqual(added["records"][0]["entries"], entries)

    def test_ability_references_stay_sorted_and_unique(self):
        reference, declarations = committed_world()
        subject.apply(reference, declarations, subject.load_facts(ROOT))
        for row in declarations["authoring_profiles"]:
            if row["target"]["family"] != "Creature":
                continue
            keys = [
                (ref["family"], ref["key"], ref["revision"])
                for ref in row["data"]["profile"].get("abilities", [])
            ]
            self.assertEqual(sorted(set(keys)), keys, row["target"]["key"])

    def test_loot_details_stay_beside_their_entries(self):
        reference, declarations = committed_world()

        def skipping():
            entries = {
                r["identity"]["key"]: r["entries"]
                for r in reference["records"]
                if r["identity"]["family"] == "Loot"
            }
            result = {}
            for row in declarations["authoring_profiles"]:
                if row["target"]["family"] != "Loot":
                    continue
                key = row["target"]["key"]
                pairs = zip(
                    entries[key], row["data"]["profile"]["entries"], strict=True
                )
                result[key] = [
                    entry["item"]["key"]
                    for entry, detail in pairs
                    if detail["skip_later_same_item_after_success"]
                ]
            return result

        before = skipping()
        subject.apply(reference, declarations, subject.load_facts(ROOT))
        self.assertEqual(before, skipping())

    def test_a_pinned_source_cohort_takes_only_its_own_corrections(self):
        packet = json.loads(
            (
                ROOT / "tools/content-schema/native-gameplay/cake-creature-admission.json"
            ).read_bytes()
        )["staged"]
        source = copy.deepcopy(packet)
        records, profiles = subject.corrected(
            packet["records"], packet["authoring_profiles"], subject.load_facts(ROOT)
        )
        self.assertEqual(source, packet)
        self.assertEqual(profiles, packet["authoring_profiles"])
        changed = [
            (a, b) for a, b in zip(packet["records"], records, strict=True) if a != b
        ]
        ((before, after),) = changed
        self.assertEqual(after["identity"]["key"], "oteryn:loot.creature.cake_golem")
        self.assertEqual(before["entries"][0]["probability_ppm"], 500000)
        self.assertEqual(after["entries"][0]["probability_ppm"], 1000000)


if __name__ == "__main__":
    unittest.main()

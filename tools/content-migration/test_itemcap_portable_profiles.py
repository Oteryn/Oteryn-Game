import copy
import json
import unittest
from pathlib import Path
from subprocess import check_output
from tempfile import TemporaryDirectory

import itemcap_portable_profiles as itemcap


class ItemcapPortableProfilesTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.outcomes = {}
        cls.profiles = {
            row["production_definition"]["production_key"]: row
            for row in itemcap.plan(itemcap.ROOT, None, cls.outcomes)
        }

    def test_closed_cohort_replays_exact_identities_and_core_custody(self):
        self.assertEqual(len(self.outcomes), 1821)
        self.assertEqual(len(self.profiles), 1245)
        self.assertEqual(len(self.outcomes) - len(self.profiles), 576)
        definitions = {
            row["identity"]["key"]: row
            for row in itemcap.definitions(itemcap.ROOT, self.profiles)
        }
        for key, row in self.profiles.items():
            self.assertEqual(
                row["production_binding"]["target"], definitions[key]["identity"]
            )
            self.assertEqual(
                row["admission"]["legal_destinations"], ["CharacterInventory", "Ground"]
            )
            self.assertTrue(row["admission"]["materializable"])

    def test_reference_and_crystal_supply_the_typed_values(self):
        map_profile = self.profiles["oteryn:item.tibia.i10011"]
        self.assertEqual(
            itemcap.known_value(itemcap.group_value(map_profile, "physical"), "weight"),
            680,
        )
        self.assertEqual(
            itemcap.group_value(map_profile, "classification")["item_type"], itemcap.NA
        )
        charged = self.profiles["oteryn:item.tibia.i28540"]
        self.assertEqual(
            itemcap.known_value(itemcap.group_value(charged, "charges"), "count"), 50
        )

    def test_expiry_requires_the_complete_exact_crystal_chain(self):
        profiles, *_ = itemcap.sources(itemcap.ROOT)
        source = self.profiles["oteryn:item.tibia.i14030"]
        self.assertEqual(
            itemcap.known_value(
                itemcap.group_value(source, "temporal"), "decay_target"
            ),
            {"key": "oteryn:item.tibia.i14031", "revision": "definition-r1"},
        )
        self.assertTrue(
            itemcap.has_closed_decay_chain(source, profiles | self.profiles)
        )
        profiles.pop("oteryn:item.tibia.i14031")
        self.assertFalse(
            itemcap.has_closed_decay_chain(source, profiles | self.profiles)
        )

    def test_published_native_and_reference_custody_match(self):
        from lower_global_item_admissions import PORTABLE_CUSTODY_GROUPS

        published, *_ = itemcap.sources(itemcap.ROOT)
        definitions = {
            row["identity"]["key"]: row
            for row in itemcap.definitions(itemcap.ROOT, self.outcomes)
        }
        for key, outcome in self.outcomes.items():
            with self.subTest(item=key):
                if outcome != "admitted":
                    self.assertNotIn(key, published)
                    self.assertFalse(definitions[key]["materializable"])
                    continue
                row = definitions[key]
                self.assertTrue(row["materializable"])
                for group in (*PORTABLE_CUSTODY_GROUPS, "physical", "stack"):
                    self.assertEqual(
                        row["semantics"][group], published[key]["semantics"][group]
                    )

    def test_staged_registration_reuses_published_typed_custody(self):
        from world_project_v2_to_tree import seed_item_prerequisites

        key = "oteryn:item.tibia.i6106"
        path = "content/items/definitions/items-29500-29999.json"
        staging = json.loads(
            check_output(["git", "show", f"{itemcap.BASE}:{path}"], cwd=itemcap.ROOT)
        )
        (before,) = (
            row["definition"]
            for row in staging["records"]
            if row["definition"]["identity"]["key"] == key
        )
        (published,) = itemcap.definitions(itemcap.ROOT, {key})
        self.assertFalse(before["materializable"])
        seed_item_prerequisites([before])
        self.assertEqual(before, published)

    def test_quest_capture_permits_only_independently_proven_custody(self):
        from quest_batch3_item_profiles import PATH
        from refresh_item_overlay_inputs import qualify_portable_custody, refresh

        def captured(path):
            return check_output(
                ["git", "show", f"{itemcap.BASE}:{path}"], cwd=itemcap.ROOT
            )

        key = "oteryn:item.tibia.i6106"
        packet = json.loads(captured(PATH))
        profile = next(
            row
            for row in packet["records"]
            if row["production_definition"]["production_key"] == key
        )
        with TemporaryDirectory(dir=itemcap.ROOT) as directory:
            root = Path(directory)
            for path in [PATH, *(row["path"] for row in packet["canonical_inputs"])]:
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(captured(path))
            for descriptor in packet["canonical_inputs"]:
                path = root / descriptor["path"]
                shard = itemcap.read(path)
                row = next(
                    (
                        row
                        for row in shard["records"]
                        if row["definition"]["identity"]["key"] == key
                    ),
                    None,
                )
                if row is not None:
                    break
            assert row is not None
            row["definition"] = qualify_portable_custody(row["definition"], profile)
            path.write_text(json.dumps(shard))

            with self.assertRaisesRegex(ValueError, "ITEM_OVERLAY_SELECTED_FACT_DRIFT"):
                refresh(PATH, root=root, base=itemcap.BASE)
            approved = json.loads(
                refresh(PATH, root=root, base=itemcap.BASE, portable_custody_keys={key})
            )
            self.assertNotEqual(
                approved.pop("canonical_inputs"), packet.pop("canonical_inputs")
            )
            self.assertEqual(approved, packet)

            row["definition"]["materializable"] = False
            path.write_text(json.dumps(shard))
            with self.assertRaisesRegex(ValueError, "ITEM_OVERLAY_SELECTED_FACT_DRIFT"):
                refresh(PATH, root=root, base=itemcap.BASE, portable_custody_keys={key})

    def test_exact_source_and_retained_conflicts_fail_closed(self):
        target = "oteryn:item.tibia.i10011"
        (definition,) = itemcap.definitions(itemcap.ROOT, {target})
        row = self.profiles[target]
        binding = row["production_binding"]
        flags = {"flags.take": True}
        facts = {"weight": "680"}
        options = {"routed": False, "protected": None}
        updated = copy.deepcopy(definition)
        updated["semantics"]["physical"]["value"]["weight"]["value"] = 679
        for current, exact, hold in (
            (definition, None, "missing_exact_crystal_binding"),
            (updated, binding, "retained_physical_conflict"),
        ):
            with self.subTest(reason=hold):
                self.assertEqual(
                    itemcap.profile(current, flags, exact, facts, None, **options),
                    (None, hold),
                )


if __name__ == "__main__":
    unittest.main()

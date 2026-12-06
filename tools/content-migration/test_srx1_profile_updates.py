"""Strict owner coalescing of initialized House source metadata."""
import copy
import json
import unittest
from pathlib import Path

import dispenser_item_profiles as dispenser
import house_decoration_actions as house
import radiant_loot_custody_profiles as radiant
from native_profile_composition import require_item_record_bound
from srx1_profile_updates import PATH, coalesce_dispenser_top_order

ROOT = Path(__file__).resolve().parents[2]


class ComposedItemProviderBoundary(unittest.TestCase):
    def test_counts_distinct_keys_after_replacement_and_supplement(self):
        def record(key):
            return {'production_definition': {'production_key': f'test:item.{key}'}}

        base = {'records': [record(key) for key in range(12_637)]}
        updates = {'records': [record(0), record(12_637)]}
        starter = {'records': [record(12_638)]}
        require_item_record_bound(base, updates, starter)
        starter['records'].append(record(12_639))
        with self.assertRaisesRegex(ValueError, r'ITEM_PROFILE_RECORD_BOUND 12640 > 12639'):
            require_item_record_bound(base, updates, starter)


class RadiantLootCustody(unittest.TestCase):
    def test_exact_profiles_are_shipped_as_portable_loot(self):
        updates = json.loads((ROOT / PATH).read_bytes())["records"]
        expected = {
            51442: (250, "Documents and Papers", False),
            51443: (150, "Others", True),
            54355: (230, "Creature Products", True),
            54356: (90, "Creature Products", True),
            54357: (270, "Creature Products", True),
            54358: (310, "Creature Products", True),
            54359: (140, "Creature Products", True),
            54360: (160, "Creature Products", True),
            54362: (80, "Creature Products", True),
        }
        records = {
            int(row["production_binding"]["external_id"]): row
            for row in radiant.records(ROOT)
        }
        self.assertEqual(records.keys(), expected.keys())
        for item, (weight, category, stackable) in expected.items():
            with self.subTest(item=item):
                record = records[item]
                self.assertIn(record, updates)
                self.assertEqual(record["authoring"]["taxonomy"], {"primary": category})
                self.assertEqual(
                    record["admission"],
                    {
                        "materializable": True,
                        "stack_class": "StackCapable" if stackable else "NonStackable",
                        "legal_destinations": ["CharacterInventory", "Ground"],
                    },
                )
                semantics = record["semantics"]
                self.assertEqual(
                    semantics["physical"]["value"],
                    {
                        "weight": {"state": "KNOWN", "value": weight},
                        "movable": {"state": "KNOWN", "value": True},
                        "pickupable": {"state": "KNOWN", "value": True},
                    },
                )
                self.assertEqual(
                    semantics["stack"]["value"]["stack_max"],
                    {"state": "KNOWN", "value": 100} if stackable else {"state": "NOT_APPLICABLE"},
                )
                self.assertEqual(semantics["use_transform"], {"state": "UNKNOWN"})
                self.assertEqual(semantics["imbuement"], {"state": "UNKNOWN"})


class SourceOwnerCoalescing(unittest.TestCase):
    def setUp(self):
        self.source = json.loads((ROOT / dispenser.PATH).read_bytes())['records']
        self.house = json.loads((ROOT / house.PROFILES).read_bytes())

    def admit(self, row):
        document = {'records': [row]}
        coalesce_dispenser_top_order(document, self.source, self.house)
        generated = {'items': house.encode(document), 'manifest': house.encode({'item_profiles': {}})}
        dispenser.admit(ROOT, generated, 'items', 'manifest',
                        lambda record: record['production_definition']['production_key'], house.encode)
        return json.loads(generated['items'])

    def test_exact_source_plus_verified_top_metadata_coalesces(self):
        row = copy.deepcopy(self.source[0])
        house.apply_top_order([row], self.house)
        document = self.admit(row)
        self.assertEqual(len(document['records']), len(self.source))
        self.assertIn(self.source[0], document['records'])

    def test_changed_owner_fact_still_refuses(self):
        row = copy.deepcopy(self.source[0])
        house.apply_top_order([row], self.house)
        row['semantics']['physical']['value']['weight'] = {'state': 'KNOWN', 'value': 999_999}
        with self.assertRaisesRegex(ValueError, 'DISPENSER_EXISTING_OWNER_CONFLICT'):
            self.admit(row)

    def test_unverified_top_metadata_still_refuses(self):
        row = copy.deepcopy(self.source[0])
        house.apply_top_order([row], self.house)
        row['attributes']['always_on_top_order'] = 255
        with self.assertRaisesRegex(ValueError, 'DISPENSER_EXISTING_OWNER_CONFLICT'):
            self.admit(row)

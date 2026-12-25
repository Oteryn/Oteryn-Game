"""Ordinary loot follows exact active native custody without changing drop tables."""
import copy
import json
import unittest
from pathlib import Path
from unittest.mock import patch

import quest_loot_profiles as loot
import build_full_spell_artifact as artifact


class NativeQuestLootFacts(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.creatures = json.loads((loot.ROOT / loot.corpse.CREATURES).read_bytes())
        cls.tables = {}
        for path in sorted(artifact.LOOT_DEFINITIONS.glob('loot-*.json')):
            for row in json.loads(path.read_bytes())['records']:
                cls.tables[row['definition']['identity']['key']] = row['definition']
        cls.facts = artifact.item_facts()
        cls.profiles = json.loads((loot.ROOT / loot.PROFILE).read_bytes())
        cls.native = {row['production_definition']['production_key']: row for row in cls.profiles['records']}
        cls.bindings = {row['target']['key']: row for row in json.loads(
            (loot.ROOT / 'imports/crystalserver/bindings/items.json').read_bytes())['bindings']}

    def test_conditional_native_drops_preserve_the_ordinary_loot_cohort(self):
        root = loot.ROOT
        requirements_path = root / loot.corpse.REQUIREMENTS
        rules_path = root / loot.corpse.RULES
        requirements = json.loads(requirements_path.read_bytes())
        native_drops = requirements.pop("native_drop_corpses")
        self.assertTrue(native_drops)
        rules = json.loads(rules_path.read_bytes())
        rules["rules"] = [rule for rule in rules["rules"] if rule["objective"] not in native_drops]
        read = Path.read_bytes
        without_conditional_drops = {
            requirements_path: json.dumps(requirements).encode(),
            rules_path: json.dumps(rules).encode(),
        }
        with patch.object(Path, "read_bytes", lambda path: (
            without_conditional_drops[path] if path in without_conditional_drops else read(path)
        )):
            baseline = loot.required_items(root, self.creatures, self.tables)
        self.assertEqual(loot.required_items(root, self.creatures, self.tables), baseline)

    def test_quest_loot_bridge_applies_pinned_rates_and_preserves_one_count_ring(self):
        required = loot.required_items(loot.ROOT, self.creatures, self.tables)
        expected = {f'oteryn:item.tibia.i{number}' for number in
                    [7398, 3413, 3410, 9657, 9689, 3336, 3355, 3277]}
        animal_expected = expected.copy()
        expected |= {f'oteryn:item.tibia.i{number}' for number in
                     [281, 3006, 3036, 3037, 3038, 5809, 5892, 5904, 7414, 7427, 23529, 23531, 23533, 23542, 23543, 23544, 25759, 30192, 30195, 30275, 30276, 30277, 30278, 30279, 30280, 30281, 30282, 30283, 30284, 30285, 30318, 30319, 30320, 30321, 30322]}
        ring = 'oteryn:item.tibia.i7924'
        expected.add(ring)
        expected |= {
            f"oteryn:item.tibia.i{number}"
            for number in [
                3120,
                3741,
                5901,
                9686,
                12517,
                12551,
                12552,
                12553,
                12554,
                12555,
                12556,
            ]
        }
        spike_drops = {
            f"oteryn:item.tibia.i{number}"
            for number in [
                814,
                7452,
                10305,
                10422,
                12600,
                15793,
                16122,
                16123,
                16124,
                16133,
                16135,
                16138,
                16142,
            ]
        }
        expected |= spike_drops
        # The four quest reward bosses bring their complete native loot tables.
        expected |= {
            f"oteryn:item.tibia.i{number}"
            for number in [
                813,
                816,
                818,
                819,
                822,
                826,
                828,
                829,
                830,
                3065,
                3067,
                3069,
                3070,
                3274,
                3326,
                6558,
                7386,
                7426,
                7456,
                8043,
                8044,
                8082,
                8084,
                8092,
                8896,
                8899,
                14040,
                14042,
                16119,
                16120,
                16121,
                16125,
                16126,
                21169,
                21974,
                21975,
                21981,
                22193,
                31323,
                31324,
                37002,
                37003,
                38634,
            ]
        }
        # Main admits most of these canonical Items before native projection (the
        # native goal loot cohort, 180 source tables, admits all but four).
        # Model the pre-projection admission view this bridge test exercises,
        # retaining every source quantity and all unrelated canonical facts.
        baseline = copy.deepcopy(self.facts)
        still_bridged = {f'oteryn:item.tibia.i{number}' for number in [3741, 5901, 6558, 7924]}
        self.assertEqual({key for key in required if not baseline[key]['materializable']}, still_bridged)
        already_admitted = expected - still_bridged
        self.assertTrue(all(baseline[key]['materializable'] for key in already_admitted))
        for key in already_admitted:
            baseline[key]['materializable'] = False
        missing = {key for key in required if not baseline[key]['materializable']}
        self.assertEqual(missing, expected)
        facts, tables = copy.deepcopy(baseline), copy.deepcopy(self.tables)
        loot.apply_loot_facts(facts, loot.ROOT, self.creatures, tables, self.profiles)
        self.assertTrue(all(facts[key]['materializable'] for key in required))
        expected_tables = copy.deepcopy(self.tables)
        weakened = expected_tables['oteryn:loot.creature.the_weakened_count']['entries']
        duplicate = weakened.pop(2)
        self.assertEqual(duplicate, weakened[1])
        self.assertEqual(duplicate['item']['key'], ring)
        self.assertEqual(
            (duplicate['min_count'], duplicate['max_count'], duplicate['probability_ppm']),
            (1, 1, 1_000_000),
        )
        for creature, rates in [
            (
                "feverish_citizen",
                {
                    12551: 16600,
                    12552: 17200,
                    12553: 22900,
                    12554: 20060,
                    12555: 20600,
                    12556: 22900,
                },
            ),
            ("swamp_troll", {12517: 21600}),
        ]:
            for entry in expected_tables[f"oteryn:loot.creature.{creature}"]["entries"]:
                item = int(entry["item"]["key"].rsplit(".i", 1)[1])
                if item in rates:
                    entry["probability_ppm"] = rates[item]
        self.assertEqual(tables, expected_tables)
        changed = {key for key in facts if facts[key] != baseline[key]}
        self.assertEqual(changed, expected)
        for key in animal_expected:
            expected_fact = copy.deepcopy(baseline[key])
            expected_fact['materializable'] = True
            self.assertEqual(facts[key], expected_fact)
        before = copy.deepcopy(facts)
        loot.apply_loot_facts(facts, loot.ROOT, self.creatures, tables, self.profiles)
        self.assertEqual(facts, before)
        self.assertEqual(tables, expected_tables)

    def test_full_typed_identity_binding_and_native_qualification_are_mandatory(self):
        key = 'oteryn:item.tibia.i7398'
        for mutation in ['revision', 'binding', 'admission', 'physical', 'stack', 'container', 'charges']:
            fact, native, binding = copy.deepcopy(self.facts[key]), copy.deepcopy(self.native[key]), copy.deepcopy(self.bindings[key])
            if mutation == 'revision':
                native['production_definition']['revision_ref'] = 'definition-r2'
            elif mutation == 'binding':
                binding['disposition'] = 'HYPOTHESIS'
            elif mutation == 'admission':
                native['admission']['materializable'] = False
            elif mutation == 'physical':
                native['semantics']['physical']['value']['pickupable']['value'] = False
            elif mutation == 'stack':
                native['semantics']['stack']['value']['stackable']['value'] = True
            elif mutation == 'container':
                native['semantics']['container'] = {'state': 'UNKNOWN'}
            else:
                native['semantics']['charges'] = {'state': 'UNKNOWN'}
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                loot.project(fact, native, binding)

    def test_missing_native_admission_refuses_without_partial_cohort_mutation(self):
        # i9689 is now admitted canonically, so remove a profile the bridge
        # still projects (Crystal loot item 3741 has no canonical admission).
        key = 'oteryn:item.tibia.i3741'
        self.assertIn(key, self.native)
        self.assertFalse(self.facts[key]['materializable'])
        profiles = copy.deepcopy(self.profiles)
        profiles['records'] = [row for row in profiles['records']
                               if row['production_definition']['production_key'] != key]
        facts = copy.deepcopy(self.facts)
        with self.assertRaisesRegex(ValueError, 'NATIVE_ADMISSION_MISSING'):
            loot.apply_loot_facts(facts, loot.ROOT, self.creatures, self.tables, profiles)
        self.assertEqual(facts, self.facts)

    def test_source_table_identity_substitution_is_refused(self):
        tables = copy.deepcopy(self.tables)
        tables['oteryn:loot.creature.cyclops']['identity']['revision'] = 'definition-r2'
        with self.assertRaisesRegex(ValueError, 'EXACT_TABLE_BINDING'):
            loot.required_items(loot.ROOT, self.creatures, tables)

    def test_charge_projection_requires_the_exact_qualified_full_definition(self):
        key = 'oteryn:item.tibia.i3054'
        fact = copy.deepcopy(self.facts[key])
        projected = loot.project(fact, self.native[key], self.bindings[key])
        self.assertEqual(projected['charges'], 200)
        fact['charges'] = 199
        with self.assertRaisesRegex(ValueError, 'ACCEPTED_CHARGE_CONFLICT'):
            loot.project(fact, self.native[key], self.bindings[key])

    def test_ordinary_source_charge_absence_cannot_replace_an_existing_charge_fact(self):
        key = 'oteryn:item.tibia.i30318'
        fact = copy.deepcopy(self.facts[key])
        with self.assertRaisesRegex(ValueError, 'CHARGE_POLICY_CONFLICT'):
            loot.project(fact, self.native[key], self.bindings[key])
        projected = loot.project(fact, self.native[key], self.bindings[key], source_charges_absent=True)
        self.assertTrue(projected['materializable'])
        self.assertNotIn('charges', projected)
        fact['charges'] = 1
        with self.assertRaisesRegex(ValueError, 'CHARGE_POLICY_CONFLICT'):
            loot.project(fact, self.native[key], self.bindings[key], source_charges_absent=True)


if __name__ == '__main__':
    unittest.main()

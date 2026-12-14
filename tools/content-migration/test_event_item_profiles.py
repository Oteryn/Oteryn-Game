"""Event admission must preserve definitions admitted by established owners."""
import copy
import json
from pathlib import Path
import unittest
from unittest.mock import patch

import event_item_profiles
import hireling_item_profiles
import house_decoration_actions

import crystal_equipment_quarter_1
import register_spell_families
from srx1_profile_updates import compact_item_record

ROOT = Path(__file__).resolve().parents[2]
PROFILE = 'content/items/definitions/spell-native-profiles.json'


class EventItemProfilePrecedence(unittest.TestCase):
    def test_client_weight_override_evidence_retains_the_raw_donor(self):
        evidence = json.loads((ROOT / event_item_profiles.PATH).read_bytes())['client_weight_override']
        self.assertEqual((evidence['item_ids'], evidence['primary_weight'], evidence['client_weight']),
                         ([37448, 37452, 37459], 20, 100))

    def test_client_weight_override_is_closed_to_the_three_rockets(self):
        primary = 'crystal-201189f/data/items/items.xml'
        for item in (37448, 37452, 37459):
            with self.subTest(item=item):
                self.assertEqual(event_item_profiles.client_weight(item, primary, 20), 100)
        self.assertEqual(event_item_profiles.client_weight(37449, primary, 20), 20)

    def test_client_weight_override_rejects_drifted_primary(self):
        for item in (37448, 37452, 37459):
            for donor, weight in (('crystal-201189f/data/items/items.xml', 100),
                                  ('canary-47dfd51f/data/items/items.xml', 20)):
                with self.subTest(item=item, donor=donor, weight=weight):
                    with self.assertRaisesRegex(ValueError, f'EVENT_CLIENT_WEIGHT_PRIMARY:{item}'):
                        event_item_profiles.client_weight(item, donor, weight)

    def test_event_admission_preserves_hireling_and_ranged_profiles(self):
        admit = event_item_profiles.admit

        def checked_admit(root, generated, profile_path, *args):
            before = {row['production_definition']['production_key']: row
                      for row in json.loads(generated[profile_path])['records']}
            hireling = json.loads((root / hireling_item_profiles.PATH).read_bytes())
            for row in hireling['records']:
                self.assertIn(row['production_definition']['production_key'], before)
            self.assertIn('ranged', before['oteryn:item.tibia.i3447']['authoring'])
            admit(root, generated, profile_path, *args)
            after = {row['production_definition']['production_key']: row
                     for row in json.loads(generated[profile_path])['records']}
            for key, row in before.items():
                self.assertEqual(after[key], row, key)
            events = json.loads((root / event_item_profiles.PATH).read_bytes())
            for row in events['records']:
                self.assertIn(row['production_definition']['production_key'], after)
            for item in (37448, 37452, 37459):
                key = f'oteryn:item.tibia.i{item}'
                self.assertNotIn(key, before)
                event = next(row for row in events['records']
                             if row['production_definition']['production_key'] == key)
                self.assertEqual(after[key], event)
                self.assertEqual(after[key]['semantics']['physical']['value']['weight'],
                                 {'state': 'KNOWN', 'value': 100})

        with patch.object(event_item_profiles, 'admit', side_effect=checked_admit) as admission:
            register_spell_families.outputs(ROOT)
        admission.assert_called_once()

    def test_task_board_weapon_semantics_survive_event_registration(self):
        source = json.loads((ROOT / 'tools/content-schema/native-gameplay/task-board-item-profiles.json').read_bytes())
        original_semantics = {row['production_definition']['production_key']: copy.deepcopy(row['semantics'])
                              for row in source['records']}
        # Crystal items.cpp:203-208 adds the initialized source top-order facts
        # globally. Preserve the exact prior weapon semantics while expecting
        # those verified physical attributes in the final full-row comparison.
        house_decoration_actions.apply_top_order(
            source['records'], json.loads((ROOT / house_decoration_actions.PROFILES).read_bytes()))
        expected = {row['production_definition']['production_key']: row
                    for row in source['records']}
        generated = register_spell_families.outputs(ROOT)
        actual = {row['production_definition']['production_key']: row
                  for row in json.loads(generated[PROFILE])['records']}
        taxonomy = {row['target']['key']: row['source_taxonomy'] for row in
                    json.loads((ROOT / 'content/items/taxonomy/items.json').read_bytes())['records']}
        for item in (21178, 21179, 21180):
            key = f'oteryn:item.tibia.i{item}'
            # The hireling owner installs source taxonomy before event admission.
            expected[key]['authoring']['taxonomy'] = taxonomy[key]
            self.assertEqual(expected[key]['semantics'], original_semantics[key], key)
            self.assertEqual(compact_item_record(actual[key]), compact_item_record(expected[key]), key)

    def test_yasir_doors_keep_exact_source_geometry_without_global_item_admission(self):
        source = json.loads((ROOT / 'tools/content-schema/native-gameplay/event-item-profiles.json').read_bytes())
        families = source['world_door_families']
        self.assertEqual([(row['locked'], row['closed'], row['open']) for row in families],
                         [(4912, 5007, 4911), (4913, 5006, 4914)])
        self.assertEqual([row['donor'] for row in families],
                         ['data/libs/tables/doors.lua:17', 'data/libs/tables/doors.lua:18'])
        records = {row['production_definition']['production_key']: row for row in source['records']}
        physical = {row['server_item_id']: row for row in source['world_map_physical']}
        generated = register_spell_families.outputs(ROOT)
        native = {row['production_definition']['production_key']
                  for row in json.loads(generated[PROFILE])['records']}
        for item in [4911, 4912, 4913, 4914, 5006, 5007]:
            key = f'oteryn:item.tibia.i{item}'
            self.assertNotIn(key, records)
            if item in (4912, 5006):
                # Both placed door definitions have UNKNOWN native physical policy
                # on the exact base; source geometry must not promote that policy.
                self.assertNotIn(key, native)
            self.assertIn(item, source['projection_only_item_ids'])
            self.assertEqual(physical[item]['dynamic_kind'], 'door')
            self.assertFalse(physical[item]['pickupable'])
            self.assertFalse(physical[item]['movable'])
            self.assertIn({'key': 'type', 'value': 'door'}, physical[item]['xml_attributes'])

    def test_every_pinned_world_layer_item_has_a_physical_profile_or_explicit_gap(self):
        layers = json.loads((ROOT / 'content/encounters/world-changes/layers.json').read_bytes())
        expected = {entry[0] for layer in layers['layers']
                    for tile in layer['tiles'] for entry in tile['entries']}
        self.assertEqual(len(layers['layers']), 16)
        self.assertEqual(len(expected), 492)
        source = json.loads((ROOT / 'tools/content-schema/native-gameplay/event-item-profiles.json').read_bytes())
        self.assertEqual(source['world_layer_item_ids'], sorted(expected))
        records = {int(row['production_definition']['production_key'].removeprefix('oteryn:item.tibia.i'))
                   for row in source['records']}
        gaps = {row['item_id']: row for row in source['unavailable']}
        projection = set(source['projection_only_item_ids'])
        self.assertFalse(records & gaps.keys())
        self.assertFalse(records & projection)
        self.assertTrue(expected <= records | projection | gaps.keys())
        self.assertEqual(source['native_item_profile_ids'], sorted(records))
        for item in expected & gaps.keys():
            self.assertEqual(gaps[item]['reason'], 'EVENT_ITEM_PHYSICAL_DEFINITION_UNAVAILABLE')
            self.assertTrue(any('.otbm@' in donor for donor in gaps[item]['donor']))
        novelty = json.loads((ROOT / 'tools/content-schema/native-gameplay/novelty-item-actions.json').read_bytes())
        events = json.loads((ROOT / 'tools/content-schema/native-gameplay/event-item-actions.json').read_bytes())
        self.assertEqual(events['seasonal_inventory_item_ids'],
                         [12143, 14756, 20347, 20350, 28484, 28485, 28486])
        self.assertEqual(events['seasonal_item_ids'],
                         sorted(set(events['seasonal_inventory_item_ids']) | set(events['seasonal_map_item_ids'])))
        self.assertTrue(set(events['seasonal_inventory_item_ids']) <= records)
        self.assertEqual(novelty['map_action_item_ids'],
                         [306, 324, 330, 647, 3588, 3699, 3700, 13842, 13843, 13844, 14029, 14031, 14032])
        self.assertTrue(set(novelty['map_action_item_ids']) <= records)
        self.assertTrue({row[field] for row in novelty['house_transforms']
                         for field in ('item_id', 'target')} <= records)
        expected_map = event_item_profiles.world_map_item_ids(ROOT)
        physical = source['world_map_physical']
        self.assertEqual([row['server_item_id'] for row in physical], sorted(expected_map - gaps.keys()))
        for row in physical:
            self.assertTrue({'ground', 'ground_speed', 'block_solid', 'block_projectile',
                             'block_pathfind', 'movable', 'pickupable', 'container', 'floor_change',
                             'floor_change_kind', 'has_height', 'dynamic_kind', 'magic_field',
                             'xml_attributes'} <= row.keys())
            if row['pickupable']:
                self.assertIn(row['server_item_id'], records)
            if row['server_item_id'] in projection:
                self.assertFalse(row['pickupable'])
        # Both actual pickupable daily appearances retain full native policy, even
        # while the other daily source objects retain map-only source facts.
        for item in [3020, 3655]:
            record = next(row for row in source['records']
                          if row['production_definition']['production_key'] == f'oteryn:item.tibia.i{item}')
            self.assertTrue(record['admission']['materializable'])
            self.assertIn('CharacterInventory', record['admission']['legal_destinations'])

    def test_horse_return_floor_uses_pinned_station_source_and_physical_profile(self):
        actions = json.loads((ROOT / 'tools/content-schema/native-gameplay/novelty-item-actions.json').read_bytes())
        self.assertIn(31159, actions['map_item_ids'])
        self.assertTrue(any(row['path'] == 'data-global/scripts/globalevents/others/horse_station.lua'
                            and len(row['sha256']) == 64 for row in actions['sources']))
        source = json.loads((ROOT / 'tools/content-schema/native-gameplay/event-item-profiles.json').read_bytes())
        self.assertFalse(any(row['production_definition']['production_key'] == 'oteryn:item.tibia.i31159'
                             for row in source['records']))
        self.assertIn(31159, source['projection_only_item_ids'])
        physical = next(row for row in source['world_map_physical'] if row['server_item_id'] == 31159)
        self.assertFalse(physical['pickupable'])
        self.assertFalse(physical['movable'])
        self.assertFalse(any(row['item_id'] == 31159 for row in source['unavailable']))

    def test_cake_bridge_exact_binding_admits_map_facts_without_inventory(self):
        key = 'oteryn:item.tibia.i48227'
        bindings = json.loads((ROOT / 'imports/crystalserver/bindings/items.json').read_bytes())
        binding, = (row for row in bindings['bindings'] if row['external_id'] == '48227')
        self.assertEqual(binding['disposition'], 'EXACT')
        self.assertEqual(binding['target']['key'], key)

        source = json.loads((ROOT / event_item_profiles.PATH).read_bytes())
        self.assertFalse(any(row['item_id'] == 48227 for row in source['unavailable']))
        self.assertFalse(any(row['item_id'] == 48227
                             for row in source['canonical_identity_unavailable_evidence']))
        self.assertIn(48227, source['projection_only_item_ids'])
        captured, = source['appearance_only_items']
        self.assertEqual(captured['item_id'], 48227)
        physical, = (row for row in source['world_map_physical'] if row['server_item_id'] == 48227)
        self.assertEqual(physical, captured['physical'])
        self.assertTrue(physical['ground'])
        self.assertEqual(physical['ground_speed'], 150)
        for flag in ('movable', 'pickupable', 'block_solid', 'block_projectile'):
            self.assertFalse(physical[flag], flag)
        self.assertFalse(any(row['production_definition']['production_key'] == key
                             for row in source['records']))
        keys = json.loads((ROOT / 'tools/content-schema/native-gameplay/item-keys.json').read_bytes())
        self.assertEqual([row for row in keys['records'] if row[0] == key], [[key, 'definition-r1']])
        current, = (row['definition']
                    for shard in (ROOT / 'content/items/definitions').glob('items-*.json')
                    for row in json.loads(shard.read_bytes())['records']
                    if row['definition']['identity']['key'] == key)
        self.assertFalse(current['materializable'])
        self.assertEqual(current['semantics']['physical'], {'state': 'KNOWN', 'value': {
            'movable': {'state': 'KNOWN', 'value': False},
            'pickupable': {'state': 'KNOWN', 'value': False},
            'weight': {'state': 'KNOWN', 'value': 0},
        }})
        self.assertEqual(current['semantics']['stack'], {'state': 'KNOWN', 'value': {
            'stackable': {'state': 'KNOWN', 'value': False},
            'stack_max': {'state': 'NOT_APPLICABLE'},
        }})
        self.assertEqual(current['semantics']['presentation'], {'state': 'UNKNOWN'})

    def test_spiritual_horseshoe_source_rule_survives_without_invented_item_profile(self):
        source = json.loads((ROOT / 'tools/content-schema/native-gameplay/event-item-profiles.json').read_bytes())
        unavailable = source['unavailable']
        self.assertEqual([row['item_id'] for row in unavailable], [44048])
        self.assertEqual(unavailable[0]['reason'], 'EVENT_ITEM_PHYSICAL_DEFINITION_UNAVAILABLE')
        self.assertTrue(unavailable[0]['appearance_present'])
        self.assertFalse(any(row['production_definition']['production_key'] == 'oteryn:item.tibia.i44048'
                             for row in source['records']))
        actions = json.loads((ROOT / 'tools/content-schema/native-gameplay/item-cosmetic-actions.json').read_bytes())
        self.assertTrue(any(row['item_id'] == 44048 for row in actions['rules']))

    def test_firewalker_boots_keep_canonical_semantics_during_registration(self):
        key = 'oteryn:item.tibia.i9019'
        definitions = []
        for path in sorted((ROOT / 'content/items/definitions').glob('items-*.json')):
            definitions.extend(row['definition'] for row in json.loads(path.read_bytes())['records']
                               if row['definition']['identity']['key'] == key)
        self.assertEqual(len(definitions), 1)
        generated = register_spell_families.outputs(ROOT)
        records = [row for row in json.loads(generated[PROFILE])['records']
                   if row['production_definition']['production_key'] == key]
        self.assertEqual(len(records), 1)
        source = json.loads((ROOT / event_item_profiles.PATH).read_bytes())
        expected = next(row for row in source['records']
                        if row['production_definition']['production_key'] == key)
        # Main's complete Item closure fills unknown facts from the pinned source.
        # Preserve canonical armor, market policy and the EQUIP transformation.
        for group in ('protection', 'trade_restrictions', 'use_transform'):
            expected['semantics'][group] = definitions[0]['semantics'][group]
        capture = json.loads((ROOT / crystal_equipment_quarter_1.FACTS).read_bytes())
        boots = next(row['attributes'] for row in capture['records'] if row['id'] == 9019)
        protection = expected['semantics']['protection']['value']
        self.assertEqual(protection['armor'], {'state': 'KNOWN', 'value': int(boots['armor'])})
        self.assertFalse(boots.keys() & crystal_equipment_quarter_1.RESISTANCES.keys())
        protection['resistances'] = {'state': 'KNOWN', 'value': []}
        self.assertEqual(compact_item_record(records[0])['semantics'],
                         compact_item_record(expected)['semantics'])
        self.assertEqual(records[0]['production_binding']['disposition'], 'EXACT')
        self.assertEqual(records[0]['admission']['materializable'], True)


if __name__ == '__main__':
    unittest.main()

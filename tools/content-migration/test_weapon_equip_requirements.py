import copy
import json
import unittest

import weapon_equip_requirements as weapons


def record(key, level, vocations):
    unknown = {'state': 'UNKNOWN'}
    return {'production_definition': {'production_key': key}, 'semantics': {'equipment': {
        'state': 'KNOWN', 'value': {'patterns': {'state': 'KNOWN', 'value': [{
            'pattern_id': 1, 'primary_slot': {'state': 'KNOWN', 'value': 'WEAPON'},
            'level': level or unknown, 'vocations': vocations or unknown}]}}}}}


class WeaponEquipRequirements(unittest.TestCase):
    def setUp(self):
        self.profiles = {'records': [record('a', None, None), record('b', {'state': 'KNOWN', 'value': 25}, None),
                                     record('c', None, {'state': 'KNOWN', 'value': ['KNIGHT']})]}
        self.facts = {'schema': weapons.SCHEMA, 'records': [
            {'key': 'a', 'level': 0, 'vocations': []}, {'key': 'b', 'level': 25, 'vocations': []},
            {'key': 'c', 'level': 0, 'vocations': ['KNIGHT']}]}

    def test_fills_only_unknown_fields_and_is_idempotent(self):
        before = copy.deepcopy(self.profiles)
        result = weapons.complete(self.profiles, self.facts)
        self.assertEqual(self.profiles, before)
        for row in result['records']:
            pattern = row['semantics']['equipment']['value']['patterns']['value'][0]
            self.assertEqual(pattern['level']['state'], 'KNOWN')
            self.assertEqual(pattern['vocations']['state'], 'KNOWN')
        self.assertEqual(weapons.complete(result, self.facts), result)

    def test_known_conflict_refuses(self):
        self.facts['records'][1]['level'] = 30
        with self.assertRaisesRegex(ValueError, 'KNOWN_CONFLICT'):
            weapons.complete(self.profiles, self.facts)

    def test_shipped_profile_carries_every_fact(self):
        facts = json.loads((weapons.ROOT / weapons.FACTS).read_bytes())
        profiles = json.loads((weapons.ROOT / weapons.PROFILE).read_bytes())
        self.assertEqual(len(facts['records']), 91)
        self.assertEqual(weapons.complete(profiles, facts), profiles)
        by_key = {r['production_definition']['production_key']: r for r in profiles['records']}
        for source_id in (3276, 3274):
            pattern = by_key[f'oteryn:item.tibia.i{source_id}']['semantics']['equipment']['value']['patterns']['value'][0]
            self.assertEqual((pattern['level'], pattern['vocations']),
                             ({'state': 'KNOWN', 'value': 0}, {'state': 'KNOWN', 'value': []}))


class EnchantedElementalWeapons(unittest.TestCase):
    """Source: TibiaWiki hands/levelrequired/vocrequired (items-stats.json)."""

    def test_every_enchanted_weapon_is_wearable_and_two_handed_ones_stay_so(self):
        overlay = json.loads((weapons.ROOT / 'tools/content-schema/native-gameplay/enchanting-item-profiles.json').read_bytes())
        by_id = {int(r['production_binding']['external_id']): r['semantics'] for r in overlay['records']}
        wiki = json.loads((weapons.ROOT / 'imports/tibiawiki/facts/items-stats.json').read_bytes())['records']
        ids = [*range(660, 675), *range(679, 694), *range(779, 799), *range(801, 811)]
        two_handed = []
        for item in ids:
            fields = wiki[f'oteryn:item.tibia.i{item}']['observations'][-1]['fields']
            pattern = by_id[item]['equipment']['value']['patterns']['value'][0]
            self.assertEqual(pattern['primary_slot']['value'], 'WEAPON', item)
            self.assertEqual(pattern['level']['value'], int(fields.get('levelrequired') or 0), item)
            self.assertEqual(pattern['vocations']['value'],
                             ['KNIGHT'] if fields.get('vocrequired') == 'knights' else [], item)
            self.assertEqual(pattern['additional_reserved_slots']['value'],
                             ['SHIELD'] if fields['hands'] == 'Two' else [], item)
            if fields['hands'] == 'Two':
                two_handed.append(item)
            self.assertEqual(by_id[item]['charges']['value']['count']['value'], 1000, item)
        self.assertEqual((len(ids), len(two_handed)), (60, 24))


class CarriedCharmedAmulets(unittest.TestCase):
    """Source: client cyclopedia capture item-cyclopedia-capture-1, ids 53197-53206."""

    def test_the_five_carried_amulets_are_wearable_with_their_mantra(self):
        import cloot3_item_profiles as cloot3

        facts = json.loads((weapons.ROOT / weapons.SLOT_FACTS).read_bytes())
        keys = {f'oteryn:item.tibia.i{i}' for i in cloot3.AMULET_DISCHARGE}
        facts['records'] = [f for f in facts['records'] if f['key'] in keys]
        profiles = json.loads((weapons.ROOT / weapons.PROFILE).read_bytes())
        rows = {'records': [r for r in profiles['records']
                            if r['production_definition']['production_key'] in keys]}
        done = {r['production_definition']['production_key']: r
                for r in weapons.complete(rows, facts)['records']}
        self.assertEqual((len(facts['records']), len(done)), (5, 5))
        for row in done.values():
            pattern = row['semantics']['equipment']['value']['patterns']['value'][0]
            self.assertEqual(pattern['mutually_exclusive_groups'], {'state': 'KNOWN', 'value': []})
            self.assertEqual(pattern['level']['value'], 270)
        packet = json.loads((weapons.ROOT / cloot3.CAPTURE).read_bytes())
        lowered = {r['production_definition']['production_key']: r for r in packet['records']}
        cloot3.add_amulet_mantra(lowered)
        cloot3.add_amulet_mantra(lowered)
        modifiers = lowered['oteryn:item.tibia.i53205']['semantics']['skill_modifiers']['value']['modifiers']['value']
        self.assertEqual([m['parameter']['value']['value'] for m in modifiers if m['kind'] == 'MANTRA'], [4])


class SweepEquipmentRequirements(unittest.TestCase):
    def test_zaoan_helmet_keeps_its_vocations_with_no_minimum_level(self):
        profiles = json.loads((weapons.ROOT / weapons.PROFILE).read_bytes())
        facts = {'schema': weapons.SCHEMA, 'records': [
            {'key': 'oteryn:item.tibia.i10385', 'slot': 'HEAD', 'level': 0,
             'vocations': ['KNIGHT', 'PALADIN']},
            {'key': 'oteryn:item.tibia.i10387', 'slot': 'LEGS', 'level': 0, 'vocations': []},
            {'key': 'oteryn:item.tibia.i10412', 'slot': 'AMULET', 'level': 0, 'vocations': []},
        ]}
        keys = {fact['key'] for fact in facts['records']}
        selected = {'records': [
            row for row in profiles['records']
            if row['production_definition']['production_key'] in keys
        ]}
        self.assertEqual(weapons.complete(selected, facts), selected)

    def test_off_hand_group_covers_shields_and_spellbooks_but_no_quiver(self):
        records = []
        for key in ('content/items/definitions/spell-native-profiles.json',
                    'content/items/definitions/starting-loadout-profiles.json'):
            records += json.loads((weapons.ROOT / key).read_bytes())['records']
        before = copy.deepcopy(records)
        weapons.apply_off_hand_group(records)
        self.assertEqual(records, before)
        by_id = {int(r['production_definition']['production_key'].rsplit('.i', 1)[1]): r for r in records}
        for item, expected in [(i, [weapons.OFF_HAND_GROUP]) for i in (3412, 8077, 34099, 21400, 39152)] + [
                (i, []) for i in (35524, 39150, 45644)]:
            patterns = by_id[item]['semantics']['equipment']['value']['patterns']['value']
            shield = [p for p in patterns if p['primary_slot']['value'] == 'SHIELD']
            self.assertEqual(shield[0]['mutually_exclusive_groups']['value'], expected, item)


if __name__ == '__main__':
    unittest.main()

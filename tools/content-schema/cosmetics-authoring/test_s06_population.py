"""Check the generated acquisition rows against the source catalogues."""
import json
import unittest

import s06_population as audit


class CosmeticPopulation(unittest.TestCase):
    def test_manifest_matches_the_captured_catalogues_and_live_bindings(self):
        self.assertEqual(audit.OUTPUT.read_text(encoding='utf-8'), audit.render())
        rows = json.loads(audit.render())['rows']
        by_slot = {(row['kind'], row['name'], row.get('addon')): row for row in rows}
        self.assertEqual(len(by_slot), len(rows))
        snapshot = audit.read(audit.SNAPSHOT)
        for page, title in snapshot['Montarias']:
            self.assertIn(f'https://tibiawiki.com.br/?curid={page}',
                          by_slot['mount', title, None]['reference'])
        for page, title in snapshot['Outfits']:
            for kind, addon in (('outfit', None), ('addon', 1), ('addon', 2)):
                self.assertIn(f'https://tibiawiki.com.br/?curid={page}',
                              by_slot[kind, title, addon]['reference'])

        for kind, name, addon, expected in (
            ('outfit', 'Citizen Outfits', None, 'starter'),
            ('addon', 'Ceremonial Garb Outfits', 2, 'store'),
            ('addon', 'Wayfarer Outfits', 1, 'npc'),
            ('mount', 'Widow Queen', None, 'taming'),
            ('mount', 'Antelope', None, 'task_board'),
        ):
            self.assertIn(expected, {route['kind'] for route in by_slot[kind, name, addon]['oteryn']})
        self.assertEqual(by_slot['outfit', 'Gamemaster Outfits', None]['oteryn'], 'MISSING')
        for row in rows:
            if row['oteryn'] != 'MISSING':
                self.assertTrue(row['oteryn'])
                for route in row['oteryn']:
                    self.assertTrue((audit.ROOT / route['file']).is_file(), route)

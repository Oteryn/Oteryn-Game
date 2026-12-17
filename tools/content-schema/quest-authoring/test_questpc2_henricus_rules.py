import json
from pathlib import Path
import unittest

import questpc2_henricus_rules as source

ROOT = Path(__file__).resolve().parents[3]


class HenricusRules(unittest.TestCase):
    def test_pinned_source_reproduces_the_exact_runtime_program(self):
        for path, text in source.outputs(ROOT).items():
            self.assertEqual((ROOT / path).read_text(), text)

    def test_report_requires_every_source_guard_and_cannot_complete_the_quest(self):
        document = json.loads(source.outputs(ROOT)[source.OUTPUT])
        rule = next(r for r in document['rules'] if r['key'].endswith('/report-accept'))
        self.assertEqual({g['track'].removeprefix(source.PREFIX) for g in rule['guards']},
                         {'walter_guard', 'kulag_guard', 'grof_guard', 'miles_guard', 'tim_guard'})
        self.assertTrue(all(g['op'] == 'eq' and g['value'] == 1 for g in rule['guards']))
        writes = {e['track']: e['value'] for e in rule['effects'] if e['kind'] == 'set'}
        self.assertEqual(writes, {source.PREFIX+'questline': 3, source.PREFIX+'mission01': 7})
        self.assertFalse(any(e.get('value') == 25 for r in document['rules'] for e in r['effects']))

    def test_final_addon_supplies_all_ward_reward_chest_requirements(self):
        document = json.loads(source.outputs(ROOT)[source.OUTPUT])
        addon = next(row for row in document['rules'] if row['key'].endswith('/final-addon'))
        self.assertEqual(addon['keywords'], ['outfit', 'addon'])
        self.assertEqual(addon['guards'], [
            {'kind': 'storage', 'track': source.PREFIX + 'questline', 'op': 'eq', 'value': 23},
        ])
        writes = {effect['track']: effect['value'] for effect in addon['effects']
                  if effect['kind'] == 'set'}
        self.assertEqual(writes[source.PREFIX + 'reward_door'], 1)
        wards = json.loads((ROOT / 'content/quests/world-callbacks/inquisition-wards.json').read_bytes())
        rewards = [row for row in wards['callbacks'] if row['trigger'] == 'use']
        self.assertEqual({row['selector']['unique'] for row in rewards}, set(range(1300, 1310)))
        for reward in rewards:
            for track in ('questline', 'mission07'):
                guard = next(state for state in reward['storage'] if state['track'] == source.PREFIX + track)
                self.assertEqual(guard['minimum'], writes[guard['track']])
                self.assertEqual(guard['maximum'], writes[guard['track']])

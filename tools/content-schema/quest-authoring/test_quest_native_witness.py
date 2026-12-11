"""Fixture-only tests for the post-SOURCE native witness projection."""
import copy
import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import quest_tree_authoring as tree
from quest_completion_authoring import digest
from quest_native_witness import source_shard_digest
from test_quest_tree_authoring import source_claim, source_quest

QUEST_HOLD = {'code': 'quest_native_lowering_missing'}
AUTHORED_HOLD = {'code': 'authored_trigger_and_delivery_bindings_missing'}
NATIVE = 'content/quests/authored-bindings/r4_fixture.json'
REWARD_CLAIMS = 'content/interactions/reward_claims/reward-claims-00000-00099.json'
HERE = Path(__file__).resolve().parent


class NativeWitnessTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.packets = self.root / 'fixtures'
        self.packets.mkdir()
        native = self.root / NATIVE
        native.parent.mkdir(parents=True)
        native.write_text('{"entries":[{"id":"fixture-entry"}]}', encoding='utf-8')
        quest = source_quest()
        quest['kind'] = 'script_only'
        self.claim = source_claim()
        self.claim['readiness'] = 'waiting_implementation'
        self.rows = tree.build_records([quest], [self.claim])
        self.definition = self.rows[0]['definition']
        self.recipe = {'stages': [{'key': 's1'}], 'reward_intents': []}
        self.definition['oteryn_recipe'] = {'payload': {'recipe': self.recipe}}
        self.claim_hold = {'code': 'claim_native_lowering_missing',
                           'source_key': self.claim['provenance']['pilot_key']}

    def witness(self, kind='quest', identity=None, hold=None):
        return {
            'subject': {'kind': kind, **(identity or self.definition['identity'])},
            'hold': QUEST_HOLD if hold is None else hold,
            'recipe_digest': 'sha256:' + digest(self.recipe),
            'native': {'path': NATIVE, 'entry': 'fixture-entry'},
            'admitted': {'kind': 'delivery' if kind == 'claim' else 'event', 'id': 'fixture'},
            'pg_case': 'test_fixture_pg',
            'commit': 'a' * 40,
        }

    def write(self, *witnesses, **overrides):
        identity = self.definition['identity']
        suffix = identity['key'].removeprefix('oteryn:quest.')
        packet = {
            'schema': 'OTERYN_QUEST_NATIVE_WITNESS/v1', 'quest_key': identity['key'],
            'quest_revision': identity['revision'], 'witnesses': witnesses,
        }
        (self.packets / f'{suffix}.json').write_text(
            json.dumps(packet | overrides), encoding='utf-8')

    def apply(self):
        from quest_native_witness import apply
        return apply(self.root, self.rows, [self.claim], directory=self.packets)

    def validate_projected_shard(self):
        tree.tree_validator().validate({
            'schema': 'OTERYN_QUEST_TREE_SHARD/v1', 'family': 'Quest',
            'shard': {'index': 0, 'start': 0, 'end': 0, 'count': 1}, 'records': self.rows,
        })

    def test_quest_hold_clears_and_source_projection_restores_it(self):
        before = copy.deepcopy(self.rows)
        witness = self.witness()
        self.write(witness)
        self.apply()
        self.assertEqual(self.definition['missing_data'], [self.claim_hold])
        self.assertEqual(self.definition['readiness'], 'waiting_data')
        self.assertEqual(self.definition['native_witness']['witnesses'],
                         [witness | {'status': 'applied'}])
        self.assertEqual(tree.source_projection(self.root, self.rows), before)

    def test_claim_hold_clears_and_promotes_when_last_hold(self):
        self.write(self.reward_claim_witness(REWARD_CLAIMS, None))
        self.apply()
        self.assertEqual(self.definition['missing_data'], [])
        self.assertEqual(self.definition['readiness'], 'definition_ready')

    def test_published_citation_ignores_only_native_witness_projection(self):
        shard = {'records': self.rows}
        raw = json.dumps(shard, indent=2).encode('utf-8')
        self.assertEqual(source_shard_digest(raw), hashlib.sha256(raw).hexdigest())

        self.definition['missing_data'] = [QUEST_HOLD]
        source_bytes = tree.compact(shard).encode('utf-8')
        source_digest = hashlib.sha256(source_bytes).hexdigest()
        self.write(self.witness())
        self.apply()
        self.assertEqual(self.definition['readiness'], 'definition_ready')
        self.assertEqual(source_shard_digest(tree.compact(shard).encode('utf-8')), source_digest)

        self.recipe['stages'].append({'key': 's2'})
        self.assertNotEqual(source_shard_digest(tree.compact(shard).encode('utf-8')), source_digest)

    def write_reward_shard(self, path, *definitions):
        shard = self.root / path
        shard.parent.mkdir(parents=True, exist_ok=True)
        shard.write_text(json.dumps({
            'schema': 'OTERYN_REWARD_CLAIM_SHARD/v1', 'family': 'RewardClaim',
            'records': [{'definition': definition} for definition in definitions],
        }), encoding='utf-8')

    def claim_delivery(self):
        return self.claim | {
            'readiness': 'ready',
            'claim': {'per': 'character', 'repeat': {'kind': 'once'}},
            'placements': [{
                'appearance_tibia_id': 23740,
                'reward': {'items': [{'count': 1, 'item': {
                    'family': 'Item', 'key': 'oteryn:item.tibia.i23986', 'revision': 'definition-r1',
                }}]},
                'source_binding': {
                    'legacy_unique_ids': [{'server': 'crystalserver', 'unique_id': 6001}],
                    'project_position': {'x': 32349, 'y': 32194, 'z': 9},
                },
            }],
        }

    def reward_claim_witness(self, path, entry):
        claim_key = self.claim['identity']['key']
        self.write_reward_shard(path, self.claim_delivery())
        self.definition['missing_data'] = [self.claim_hold]
        witness = self.witness('claim', self.claim['identity'], self.claim_hold)
        entry = claim_key if entry is None else entry
        witness['native'] = {'path': path, 'entry': entry}
        witness['admitted'] = {'kind': 'delivery', 'id': entry}
        return witness

    def test_reward_claim_shard_witness_accepts_existing_entry(self):
        self.write(self.reward_claim_witness(REWARD_CLAIMS, None))
        self.apply()
        self.assertEqual(self.definition['missing_data'], [])
        self.assertEqual(self.definition['readiness'], 'definition_ready')

    def test_reward_claim_shard_witness_rejects_missing_entry(self):
        self.write(self.reward_claim_witness(REWARD_CLAIMS, 'absent'))
        with self.assertRaisesRegex(ValueError, 'native entry missing'):
            self.apply()

    def test_reward_claim_witness_for_one_claim_cannot_clear_another_hold(self):
        witness = self.reward_claim_witness(REWARD_CLAIMS, 'oteryn:reward-claim.other')
        other = self.claim_delivery() | {
            'identity': self.claim['identity'] | {'key': witness['native']['entry']},
        }
        self.write_reward_shard(REWARD_CLAIMS, self.claim_delivery(), other)
        self.write(witness)
        before = copy.deepcopy(self.rows)
        with self.assertRaisesRegex(ValueError, 'native claim entry does not match subject'):
            self.apply()
        self.assertEqual(self.rows, before)

    def test_reward_claim_shard_rejects_wrong_revision_and_unadmitted_delivery(self):
        witness = self.reward_claim_witness(REWARD_CLAIMS, None)
        delivery = self.claim_delivery()
        before = copy.deepcopy(self.rows)
        cases = (
            (delivery | {'identity': self.claim['identity'] | {'revision': 'reward-claim-r2'}},
             witness, 'native claim entry does not match subject'),
            (delivery | {'readiness': 'waiting_implementation'},
             witness, 'native claim delivery is not admitted'),
            ({'identity': self.claim['identity']},
             witness, 'native claim delivery is not admitted'),
            (delivery, witness | {'admitted': {'kind': 'event', 'id': witness['native']['entry']}},
             'native claim delivery is not admitted'),
        )
        for definition, candidate, message in cases:
            with self.subTest(message=message):
                self.write_reward_shard(REWARD_CLAIMS, definition)
                self.write(candidate)
                with self.assertRaisesRegex(ValueError, message):
                    self.apply()
                self.assertEqual(self.rows, before)

    def test_reward_claim_witness_rejects_other_content_path(self):
        self.write(self.reward_claim_witness('content/interactions/reward_claims/index.json', None))
        with self.assertRaisesRegex(ValueError, 'not valid under any of the given schemas'):
            self.apply()

    def test_banshee_reconciled_charge_keeps_native_hold_pending(self):
        from quest_native_witness import DIRECTORY, restore
        root = HERE.parents[2]
        packet = tree.read(root, f'{DIRECTORY}/the_queen_of_the_banshees_quest.json')
        witness, = packet['witnesses']
        path = witness['native']['path']
        self.claim, = (row['definition'] for row in tree.read(root, path)['records']
                       if row['definition']['identity']['key'] == witness['subject']['key'])
        self.definition['claims'] = [self.claim['identity']]
        self.definition['missing_data'] = [QUEST_HOLD]
        self.definition['data_reconciliation'] = {'resolutions': [{
            'hold': 'claim_item_semantics_missing', 'target': witness['hold']['source_key'],
        }]}
        witness['recipe_digest'] = 'sha256:' + digest(self.recipe)
        self.write_reward_shard(path, self.claim)
        before = copy.deepcopy(self.rows)
        self.write(witness | {'commit': 'a' * 40})
        with self.assertRaisesRegex(ValueError, 'hold not present'):
            self.apply()
        self.write(witness)
        altered = copy.deepcopy(self.claim)
        altered['native_contents']['placements'][0]['root_charges_remaining'] = 2
        self.write_reward_shard(path, altered)
        with self.assertRaisesRegex(ValueError, 'native claim delivery is not admitted'):
            self.apply()
        self.assertEqual(self.rows, before)
        self.write_reward_shard(path, self.claim)
        self.apply()
        self.assertEqual(self.definition['missing_data'], [QUEST_HOLD, witness['hold']])
        self.assertEqual(self.definition['native_witness']['witnesses'], [witness | {'status': 'pending'}])
        restore(self.definition)
        self.assertEqual(self.rows, before)

    def test_pending_pg_records_provenance_and_keeps_hold(self):
        self.definition['missing_data'] = [QUEST_HOLD]
        witness = self.witness() | {'commit': 'PENDING_PG'}
        self.write(witness)
        self.apply()
        self.assertEqual(self.definition['missing_data'], [QUEST_HOLD])
        self.assertEqual(self.definition['readiness'], 'waiting_data')
        self.assertEqual(self.definition['native_witness']['witnesses'],
                         [witness | {'status': 'pending'}])

    def test_pending_pg_still_validates_native_entry(self):
        self.write(self.witness() | {
            'commit': 'PENDING_PG', 'native': {'path': NATIVE, 'entry': 'absent'},
        })
        with self.assertRaisesRegex(ValueError, 'native entry missing'):
            self.apply()

    def test_stage_witness_preserves_donor_quest_hold(self):
        stage = {'key': 's1', 'revision': self.definition['identity']['revision']}
        self.write(self.witness('stage', stage))
        self.apply()
        self.assertIn(QUEST_HOLD, self.definition['missing_data'])
        self.assertEqual(self.definition['native_witness']['witnesses'][0]['status'], 'recorded')

    def test_promoted_donor_with_no_claims_validates_as_canonical_content(self):
        root = HERE.parents[2]
        index = tree.read(root, tree.DIRECTORY + 'index.json')
        row = next(row for path in index['shards'] for row in tree.read(root, path)['records']
                   if row['definition']['missing_data'] == [QUEST_HOLD]
                   and not row['definition'].get('claims')
                   and 'oteryn_recipe' in row['definition'])
        self.rows = [row]
        self.definition = row['definition']
        self.recipe = self.definition['oteryn_recipe']['payload']['recipe']
        self.write(self.witness())
        self.apply()
        self.assertEqual(self.definition['readiness'], 'definition_ready')
        self.validate_projected_shard()

    def test_authored_requires_every_stage_and_reward(self):
        from authored_quest_authoring import build_records
        original = next(row for row in build_records(HERE.parents[2])
                        if len(row['definition']['recipe']['reward_intents']) > 1)
        for omission in ('stage', 'claim', 'pending', None):
            with self.subTest(omission=omission):
                self.rows = [copy.deepcopy(original)]
                self.definition = self.rows[0]['definition']
                self.recipe = self.definition['recipe']
                revision = self.definition['identity']['revision']
                stages = [self.witness('stage', {'key': stage['key'], 'revision': revision}, AUTHORED_HOLD)
                          for stage in self.recipe['stages']]
                rewards = [
                    self.witness('claim', {'key': f'/reward_intents/{index}', 'revision': revision}, AUTHORED_HOLD)
                    for index, reward in enumerate(self.recipe['reward_intents']) if reward['kind'] != 'none'
                ]
                if omission == 'stage':
                    stages.pop()
                elif omission == 'claim':
                    rewards.pop()
                elif omission == 'pending':
                    rewards[-1]['commit'] = 'PENDING_PG'
                self.write(self.witness(), *stages, *rewards)
                self.apply()
                self.assertEqual(self.definition['missing_data'],
                                 [QUEST_HOLD, AUTHORED_HOLD] if omission else [])
                self.assertEqual(self.definition['readiness'],
                                 'waiting_native_bindings' if omission else 'definition_ready')
                self.validate_projected_shard()

    def test_refuses_invalid_witness_without_mutating_records(self):
        cases = (
            ('unknown subject', {'subject': {'kind': 'stage', 'key': 's2', 'revision': 'quest-r1'}}),
            ('unknown subject', {'subject': {'kind': 'quest', **self.definition['identity'], 'revision': 'quest-r0'}}),
            ('hold not present', {'hold': {'code': 'authored_trigger_and_delivery_bindings_missing'}}),
            ('native path missing', {'native': {'path': NATIVE.replace('fixture', 'absent'), 'entry': 'fixture-entry'}}),
            ('native entry missing', {'native': {'path': NATIVE, 'entry': 'absent'}}),
            ('recipe digest mismatch', {'recipe_digest': 'sha256:' + '0' * 64}),
        )
        before = copy.deepcopy(self.rows)
        for message, change in cases:
            with self.subTest(change=change):
                self.write(self.witness() | change)
                with self.assertRaisesRegex(ValueError, message):
                    self.apply()
                self.assertEqual(self.rows, before)
        self.write(self.witness(), self.witness())
        with self.assertRaisesRegex(ValueError, 'duplicate'):
            self.apply()
        self.assertEqual(self.rows, before)

    def test_refuses_mismatched_packet_revision(self):
        self.write(self.witness(), quest_revision='quest-r0')
        with self.assertRaisesRegex(ValueError, 'unknown quest key or revision'):
            self.apply()

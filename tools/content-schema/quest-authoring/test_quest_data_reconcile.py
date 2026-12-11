"""Reviewed data reconciliation packets never change the historical SOURCE view."""
import copy
import hashlib
import json
import shutil
import tempfile
import unittest
from pathlib import Path

import quest_tree_authoring as tree
from quest_data_reconcile import DIRECTORY, apply
from source_fix_guard import COMPILER_SNAPSHOTS, verify_file

BASE = Path(__file__).resolve().parent
FIXTURES = BASE / 'samples' / 'data-reconcile-fixtures'


class DataReconcileTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.directory = self.root / DIRECTORY
        self.directory.mkdir(parents=True)
        for fixture in FIXTURES.glob('*.json'):
            shutil.copyfile(fixture, self.directory / fixture.name)
        self.requirement = {'code': 'requirement_unknown', 'field': 'min_level'}
        self.native = {'code': 'quest_native_lowering_missing'}
        self.source_gap = {'code': 'reported_source_gap', 'field': 'unresolved_items', 'count': 2}
        self.rows = [
            self.row('fixture_finished', self.requirement),
            self.row('fixture_held', self.requirement, self.native, self.source_gap),
        ]

    def row(self, suffix, *holds):
        return {'definition': {'identity': {'key': 'oteryn:quest.' + suffix},
                               'requirements': {'premium': False},
                               'readiness': 'waiting_data',
                               'missing_data': list(holds)}}

    def edit(self, change):
        path = self.directory / 'fixture_finished.json'
        packet = json.loads(path.read_text())
        change(packet)
        path.write_text(json.dumps(packet))

    def assert_rejected(self, change, message):
        old = copy.deepcopy(self.rows)
        self.edit(change)
        with self.assertRaisesRegex(ValueError, message):
            apply(self.root, self.rows)
        self.assertEqual(self.rows, old)

    def test_clears_only_exact_holds_and_preserves_reversible_provenance(self):
        old = copy.deepcopy(self.rows)
        inputs = apply(self.root, self.rows)
        self.assertEqual(len(inputs), 2)
        finished, held = (row['definition'] for row in self.rows)
        self.assertEqual(finished['readiness'], 'definition_ready')
        self.assertEqual(finished['requirements'], {'premium': False, 'min_level': 12})
        self.assertEqual(finished['missing_data'], [])
        provenance = finished['data_reconciliation']
        self.assertEqual(provenance['resolutions'][0]['source']['field'], 'lvl')
        self.assertEqual(provenance['packet']['path'], DIRECTORY + '/fixture_finished.json')
        self.assertEqual(held['readiness'], 'waiting_data')
        self.assertEqual(held['missing_data'], [self.native, self.source_gap])
        self.assertEqual(tree.source_projection(self.root, self.rows), old)

    def test_missing_source_is_rejected(self):
        self.assert_rejected(lambda p: p['resolutions'][0].pop('source'), 'source')

    def test_source_path_cannot_escape_the_repository(self):
        self.assert_rejected(lambda p: p['resolutions'][0].update(source={
            'repository': 'Oteryn/Oteryn-Game', 'revision': '1' * 40, 'path': '../fixture.json', 'line': 1,
        }), 'invalid source repository or path')

    def test_unknown_hold_is_rejected(self):
        self.assert_rejected(lambda p: p['resolutions'][0].update(target='premium'), 'matching hold')

    def test_duplicate_resolution_is_rejected(self):
        self.assert_rejected(lambda p: p['resolutions'].append(p['resolutions'][0]), 'duplicate')

    def test_native_resolution_is_rejected(self):
        self.assert_rejected(lambda p: p['resolutions'][0].update(
            hold='quest_native_lowering_missing', target=None), 'native')

    def test_invalid_requirement_type_is_rejected(self):
        self.assert_rejected(lambda p: p['resolutions'][0].update(value=True), 'nonnegative integer')

    def test_archived_compiler_still_requires_its_reviewed_bytes(self):
        relative, snapshot = next(iter(COMPILER_SNAPSHOTS.items()))
        base = BASE.parents[2]
        original = (base / snapshot).read_bytes()
        path = self.root / snapshot
        path.parent.mkdir(parents=True)
        path.write_bytes(original)
        descriptor = {'path': relative, 'sha256': hashlib.sha256(original).hexdigest()}
        verify_file(self.root, descriptor, compiler_input=True)
        path.write_bytes(original + b'\n')
        with self.assertRaisesRegex(ValueError, 'SHA mismatch'):
            verify_file(self.root, descriptor, compiler_input=True)

    def test_empty_directory_is_inert(self):
        for path in self.directory.iterdir():
            path.unlink()
        old = copy.deepcopy(self.rows)
        self.assertEqual(apply(self.root, self.rows), [])
        self.assertEqual(self.rows, old)

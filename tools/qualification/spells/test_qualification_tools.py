"""Regression coverage for provisioning refusal and complete scenario mapping."""
import copy
import importlib.util
import hashlib
import json
import subprocess
import sys
from pathlib import Path
import tempfile
import unittest

from build_scenarios import build, read_json
from prepare_test_manifest import prepare, PINS, REQUIRED_V5_PINS

ROOT = Path(__file__).resolve().parents[3]
ARTIFACT = ROOT / 'docs/reference/spells/r21-local-candidate/active-artifact'


class ProvisioningTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        data = b'{}'
        (self.root / 'input.json').write_bytes(data)
        pin = {'path': 'input.json', 'sha256': hashlib.sha256(data).hexdigest()}
        self.manifest = {'schema': 'OTERYN_NATIVE_GAMEPLAY_MANIFEST/v5'}
        self.manifest.update({key: dict(pin) for key in REQUIRED_V5_PINS})
        self.manifest['build_training']['content_revision'] = 'test-1'

    def run_prepare(self, policy='strict'):
        path = self.root / 'manifest.json'
        path.write_text(json.dumps(self.manifest))
        return prepare(path, self.root / 'output', policy, None)

    def assert_refused(self):
        with self.assertRaises(ValueError):
            self.run_prepare()
        self.assertFalse((self.root / 'output').exists())

    def test_missing_required_providers_refused_before_output(self):
        for key in REQUIRED_V5_PINS:
            with self.subTest(key=key):
                value = self.manifest.pop(key)
                self.assert_refused()
                self.manifest[key] = value

    def test_bad_path_types_empty_and_traversal(self):
        for value in (None, 7, [], '', '../input.json', '/tmp/input.json'):
            with self.subTest(path=value):
                self.manifest['catalog']['path'] = value
                self.assert_refused()

    def test_pin_symlink_escape_refused(self):
        with tempfile.TemporaryDirectory() as outside:
            target = Path(outside) / 'input.json'
            target.write_bytes(b'{}')
            (self.root / 'escape.json').symlink_to(target)
            self.manifest['catalog']['path'] = 'escape.json'
            self.assert_refused()

    def test_digest_and_training_revision_refused(self):
        self.manifest['catalog']['sha256'] = '0' * 64
        self.assert_refused()
        self.manifest['catalog']['sha256'] = hashlib.sha256(b'{}').hexdigest()
        for value in (None, '', 'é', 1, 'a' * 129):
            self.manifest['build_training']['content_revision'] = value
            self.assert_refused()

    def test_unknown_policy_refused(self):
        with self.assertRaises(ValueError):
            self.run_prepare('typo')
        self.assertFalse((self.root / 'output').exists())

    def test_unknown_manifest_and_pin_fields_refused(self):
        self.manifest['extra'] = True
        self.assert_refused()
        del self.manifest['extra']
        self.manifest['catalog']['extra'] = True
        self.assert_refused()

    def test_oversized_payload_refused_before_output(self):
        (self.root / 'input.json').write_bytes(b' ' * (8 * 1024 * 1024 + 1))
        self.assert_refused()

    def test_item_section_provisioning_accepts_v2_bound(self):
        source = self.root / 'items.json'
        raw = b' ' * (24 * 1024**2 - 2) + b'{}'
        source.write_bytes(raw)
        pin = {'path': source.name, 'sha256': hashlib.sha256(raw).hexdigest()}
        self.manifest['item_profiles'] = pin
        self.run_prepare()
        self.assertEqual((self.root / 'output/item_profiles.json').read_bytes(), raw)
        raw += b' '
        source.write_bytes(raw)
        pin['sha256'] = hashlib.sha256(raw).hexdigest()
        (self.root / 'manifest.json').write_text(json.dumps(self.manifest))
        with self.assertRaisesRegex(ValueError, 'input exceeds provisioning bound'):
            prepare(self.root / 'manifest.json', self.root / 'oversize', 'strict', None)
    def test_valid_pins_and_exclusive_output(self):
        result = self.run_prepare()
        self.assertFalse(result['runtime_activation'])
        with self.assertRaises(FileExistsError):
            self.run_prepare()


    def test_v7_progression_and_item_key_pins_are_prepared(self):
        pin = dict(self.manifest['catalog'])
        self.manifest.update(progression=dict(pin), item_keys=dict(pin))
        result = self.run_prepare()
        manifest = json.loads((self.root / 'output/manifest.json').read_text())
        self.assertEqual(manifest['item_keys']['path'], 'item_keys.json')
        self.assertEqual(manifest['progression']['path'], 'progression.json')
        self.assertTrue((self.root / 'output/item_keys.json').is_file())
        self.assertEqual(result['pinned_payloads'], len(REQUIRED_V5_PINS) + 2)


class StagingTests(unittest.TestCase):
    def test_node_boot_stages_every_file_the_canonical_manifest_pins(self):
        provision_stack = (ROOT / 'tools/qualification/node_boot/provision_stack.sh').read_text()
        script = provision_stack.split("<<'PY_STAGE'\n", 1)[1].split('\nPY_STAGE', 1)[0]
        manifest = ROOT / 'content/spells.manifest.json'
        document = json.loads(manifest.read_bytes())
        pinned = {k: v for k, v in document.items() if isinstance(v, dict) and 'sha256' in v}
        with tempfile.TemporaryDirectory() as temp:
            staged = Path(temp) / 'staged'
            subprocess.run([sys.executable, '-', str(manifest), str(ROOT), str(staged)],
                           input=script, text=True, capture_output=True, check=True)
            for field, pin in pinned.items():
                source = (manifest.parent / pin['path']).resolve()
                target = staged / source.relative_to(ROOT.resolve())
                self.assertTrue(target.is_file(), f'{field} is pinned but not staged by node boot')
                self.assertEqual(hashlib.sha256(target.read_bytes()).hexdigest(), pin['sha256'])

    def test_full_manifest_stages_cosmetics_authoring_and_source_shards(self):
        manifest = ROOT / 'content/spells.manifest.json'
        document = json.loads(manifest.read_bytes())
        descriptor_path = manifest.parent / document['cosmetics']['path']
        descriptor = json.loads(descriptor_path.read_bytes())
        authoring = (descriptor_path.parent / descriptor['authoring']['path']).resolve()
        source = (descriptor_path.parent / descriptor['source_manifest']['path']).resolve()
        dependencies = [(authoring, descriptor['authoring']['sha256']),
                        (source, descriptor['source_manifest']['sha256'])]
        dependencies += [(source.parent / pin['path'], pin['sha256'])
                         for pin in json.loads(source.read_bytes())['files']]
        provision_stack = (ROOT / 'tools/qualification/node_boot/provision_stack.sh').read_text()
        script = provision_stack.split("<<'PY_STAGE'\n", 1)[1].split('\nPY_STAGE', 1)[0]
        for consumer in ('node_boot', 'deployment'):
            with self.subTest(consumer=consumer), tempfile.TemporaryDirectory() as temp:
                staged = Path(temp) / 'staged'
                if consumer == 'node_boot':
                    subprocess.run([sys.executable, '-', str(manifest), str(ROOT), str(staged)],
                                   input=script, text=True, capture_output=True, check=True)
                else:
                    subprocess.run([sys.executable, str(ROOT / 'deploy/synology-game/stage_gameplay.py'),
                                    str(manifest), str(ROOT), str(staged)], check=True)
                for path, digest in dependencies:
                    target = staged / path.relative_to(ROOT.resolve())
                    self.assertTrue(target.is_file(), f'{consumer} omitted cosmetics dependency {path}')
                    self.assertEqual(hashlib.sha256(target.read_bytes()).hexdigest(), digest)

    def test_cosmetics_dependency_refusals_leave_no_staged_generation(self):
        spec = importlib.util.spec_from_file_location(
            'stage_gameplay', ROOT / 'deploy/synology-game/stage_gameplay.py')
        stage = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(stage)
        for mutation in ('authoring_digest', 'shard_digest', 'escape', 'symlink_escape', 'shard_path'):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temp:
                root = Path(temp) / 'repo'
                root.mkdir()
                def pin(name, data):
                    raw = json.dumps(data).encode()
                    (root / name).write_bytes(raw)
                    return {'path': name, 'sha256': hashlib.sha256(raw).hexdigest()}
                authoring = pin('authoring.json', {})
                shard = pin('shard.json', {})
                if mutation == 'authoring_digest':
                    authoring['sha256'] = '0' * 64
                elif mutation == 'shard_digest':
                    shard['sha256'] = '0' * 64
                elif mutation in ('escape', 'symlink_escape'):
                    outside = Path(temp) / 'outside.json'
                    outside.write_bytes(b'{}')
                    if mutation == 'escape':
                        authoring['path'] = '../outside.json'
                    else:
                        (root / 'link.json').symlink_to(outside)
                        authoring['path'] = 'link.json'
                else:
                    shard['path'] = '../shard.json'
                source = pin('source.json', {'files': [shard]})
                cosmetics = pin('cosmetics.json', {
                    'schema': 'OTERYN_NATIVE_COSMETICS_INPUT/v1',
                    'authoring': authoring, 'source_manifest': source,
                })
                (root / 'manifest.json').write_text(json.dumps({'cosmetics': cosmetics}))
                with self.assertRaises(ValueError):
                    stage.main(['stage', 'manifest.json', str(root), str(root / 'staged')])
                self.assertFalse((root / 'staged').exists())

    def test_both_stagers_select_every_manifest_pin_including_item_keys(self):
        spec = importlib.util.spec_from_file_location(
            'stage_gameplay', ROOT / 'deploy/synology-game/stage_gameplay.py')
        stage = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(stage)
        self.assertEqual(set(stage.FIELDS), set(PINS))
        provision_stack = (ROOT / 'tools/qualification/node_boot/provision_stack.sh').read_text()
        fields = provision_stack.split('fields = {', 1)[1].split('}', 1)[0]
        self.assertEqual({name.strip().strip('"') for name in fields.split(',') if name.strip()},
                         set(stage.FIELDS))
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            pins = {}
            for field in ('catalog', 'progression', 'item_keys'):
                data = field.encode()
                (root / f'{field}.json').write_bytes(data)
                pins[field] = {'path': f'{field}.json', 'sha256': hashlib.sha256(data).hexdigest()}
            (root / 'manifest.json').write_text(json.dumps(pins))
            stage.main(['stage', 'manifest.json', str(root), str(root / 'staged')])
            self.assertEqual((root / 'staged/item_keys.json').read_bytes(), b'item_keys')
            self.assertEqual((root / 'staged/progression.json').read_bytes(), b'progression')

    def test_stager_stages_every_file_the_canonical_manifest_pins(self):
        spec = importlib.util.spec_from_file_location(
            'stage_gameplay', ROOT / 'deploy/synology-game/stage_gameplay.py')
        stage = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(stage)
        manifest = ROOT / 'content/spells.manifest.json'
        document = json.loads(manifest.read_bytes())
        pinned = {k: v for k, v in document.items() if isinstance(v, dict) and 'sha256' in v}
        self.assertIn('loot_tables', pinned)
        with tempfile.TemporaryDirectory() as temp:
            staged = Path(temp) / 'staged'
            stage.main(['stage', str(manifest.relative_to(ROOT)), str(ROOT), str(staged)])
            for field, pin in pinned.items():
                source = (manifest.parent / pin['path']).resolve()
                target = staged / source.relative_to(ROOT.resolve())
                self.assertTrue(target.is_file(), f'{field} is pinned but not staged')
                self.assertEqual(hashlib.sha256(target.read_bytes()).hexdigest(), pin['sha256'])


class ScenarioTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.catalog, cls.digest = read_json(ARTIFACT / 'catalog.json')
        cls.selection, _ = read_json(ARTIFACT / 'source-selection.json')

    def test_full_catalog_aliases_and_index_order(self):
        result = build(self.catalog, self.selection, self.digest)
        self.assertEqual(result['summary']['definitions'], 246)
        self.assertEqual(result['summary']['selected'], 241)
        rows = result['scenarios']
        self.assertEqual([x['canonical_book_index'] for x in rows], list(range(1, 247)))
        self.assertEqual([x['key'] for x in rows], sorted(x['key'] for x in rows))
        self.assertTrue(all(x['execution_evidence'] is None for x in rows))
        aliases = {x['key'] for x in rows if not x['selected']}
        self.assertIn('candidate:spell/practise_magic_missile', aliases)
        self.assertTrue(all(not x['positive']['execute'] for x in rows if not x['selected']))

    def test_premium_house_target_and_cost_cases(self):
        rows = {x['key']: x for x in build(self.catalog, self.selection, self.digest)['scenarios']}
        energy = rows['candidate:spell/energy_strike']
        self.assertIn({'condition': 'mana_below_required_cost', 'expected': 'NotEnoughMana'}, energy['refusals'])
        self.assertIn('current_facing_and_occupied_effect_footprint', energy['positive']['fixtures'])
        house = next(x for x in rows.values() if x['native_behavior'] == 'house_access')
        self.assertIn('physical_world_house_interior_owner_not_composed', house['runtime_owner_requirements'])
        fiend = rows['candidate:spell/find_fiend']
        self.assertEqual(fiend['planning_status'], 'requires_runtime_owner_integration')
        self.assertIn('physical_cast_dispatcher_missing_for_nearest_fiendish', fiend['runtime_owner_requirements'])

    def test_missing_duplicate_and_unselected_alias_inputs_refused(self):
        for mutation in ('missing', 'duplicate', 'selection'):
            c, s = copy.deepcopy(self.catalog), copy.deepcopy(self.selection)
            if mutation == 'missing':
                c['bundles'].pop()
            elif mutation == 'duplicate':
                c['bundles'][1] = c['bundles'][0]
            else:
                s['selections'].pop()
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                build(c, s, self.digest)

    def test_wrong_source_pin_refused(self):
        with self.assertRaises(ValueError):
            build(self.catalog, self.selection, '0' * 64)


if __name__ == '__main__':
    unittest.main()

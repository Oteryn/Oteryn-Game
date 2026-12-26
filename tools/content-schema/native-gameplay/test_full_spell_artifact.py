"""Source pin and actual artifact composition regressions; no runtime authority."""
import argparse
import copy
import importlib.util
import itertools
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('full_spell_artifact', Path(__file__).with_name('build_full_spell_artifact.py'))
full = importlib.util.module_from_spec(spec)
spec.loader.exec_module(full)
FAMILIARS = Path('/workspace/spells-r21-implemented/familiar-profiles')


class CorpseSourceCohortTests(unittest.TestCase):
    capture_path = full.ROOT / 'tools/content-schema/native-gameplay/boss-corpse-item-profiles.json'
    pin_path = full.ROOT / 'tools/content-schema/native-gameplay/boss-corpse-item-profiles-pin.json'

    @classmethod
    def setUpClass(cls):
        cls.capture = json.loads(cls.capture_path.read_bytes())

    def test_current_complete_capture_qualifies_without_changing_source(self):
        checked = full.checked_boss_corpse_capture()
        self.assertEqual(checked, self.capture)
        self.assertEqual(len(checked['roots']), 56)
        self.assertEqual(len(checked['records']), 203)
        terminal = [row for row in checked['records']
                    if row['production_binding']['external_id'] == '43666']
        self.assertEqual(len(terminal), 1)
        self.assertEqual(terminal[0]['production_definition'], {
            'family': 'Item', 'production_key': 'oteryn:item.tibia.i43666',
            'revision_ref': 'definition-r1'})

    def test_actual_elder_reference_retains_its_complete_source_profile_gate(self):
        terminal = next(row for row in self.capture['records']
                        if row['production_binding']['external_id'] == '43666')
        catalog = {'bundles': [terminal['authoring']['item']]}
        closure = full.qualify_item_closure(catalog, {'records': [terminal]})
        self.assertEqual(closure['item_ref_count'], 1)
        self.assertEqual(closure['exact_used_bindings'], [{
            'authoring': terminal['authoring']['item'],
            'binding': terminal['production_binding'],
            'production_definition': terminal['production_definition']}])
        changed = copy.deepcopy(terminal)
        changed['semantics']['container'] = {
            'state': 'KNOWN', 'value': {'capacity': {'state': 'KNOWN', 'value': 8}}}
        with self.assertRaisesRegex(ValueError, 'Boss reward Item full source profile'):
            full.qualify_item_closure(catalog, {'records': [changed]})

    def reject_capture(self, capture, *, matching_pin=True):
        raw = full.encoded(capture)
        pin = full.encoded({'path': str(self.capture_path.relative_to(full.ROOT)),
                            'sha256': full.digest(raw) if matching_pin else '0' * 64})
        read_bytes = Path.read_bytes

        def changed(path):
            if path == self.capture_path:
                return raw
            if path == self.pin_path:
                return pin
            return read_bytes(path)

        with (
            patch.object(Path, 'read_bytes', changed),
            self.assertRaisesRegex(ValueError, 'Elder terminal source capture authority mismatch'),
        ):
            full.checked_boss_corpse_capture()

    def test_changed_capture_pin_is_rejected(self):
        self.reject_capture(self.capture, matching_pin=False)

    def test_matching_pin_cannot_substitute_the_complete_source_cohort(self):
        for mutation in ('missing_record', 'duplicate_record', 'wrong_root',
                         'duplicate_chain', 'missing_descendant', 'cycle',
                         'foreign_record', 'source_digest', 'source_revision', 'schema'):
            with self.subTest(mutation=mutation):
                changed = copy.deepcopy(self.capture)
                if mutation == 'missing_record':
                    changed['records'].pop()
                elif mutation == 'duplicate_record':
                    changed['records'][-1] = copy.deepcopy(changed['records'][0])
                elif mutation == 'wrong_root':
                    changed['roots'][0] = 112
                elif mutation == 'duplicate_chain':
                    changed['decay_chains'][-1] = copy.deepcopy(changed['decay_chains'][0])
                elif mutation == 'missing_descendant':
                    changed['decay_chains'][0].pop()
                elif mutation == 'cycle':
                    changed['decay_chains'][0].append(changed['decay_chains'][0][0])
                elif mutation == 'foreign_record':
                    changed['records'][0]['production_binding']['external_id'] = '999999'
                elif mutation == 'source_digest':
                    changed['sources'][0]['sha256'] = '0' * 64
                elif mutation == 'source_revision':
                    changed['source_revision'] = '0' * 40
                elif mutation == 'schema':
                    changed['schema'] = 'UNQUALIFIED'
                self.reject_capture(changed)


@unittest.skipUnless(FAMILIARS.exists(), 'requires the explicit local Familiar source export')
class SourceCompositionTests(unittest.TestCase):
    def test_actual_source_identity_and_custom_operation_preserved(self):
        creatures, presentations, proof = full.merged_profiles(FAMILIARS)
        self.assertEqual(6, len(creatures['records']))
        self.assertTrue(all(r['profile']['target']['revision'] == 'canary-47dfd51f' for r in creatures['records']))
        closure = full.dependency_report(creatures, presentations, FAMILIARS, proof)
        self.assertEqual(83, closure['declared_dependency_count'])
        self.assertEqual(2, len(closure['unresolved_source_operations']))
        self.assertIn({'family': 'Ability', 'key': 'canary:ability/spell/summon_challenge', 'revision': 'canary-47dfd51f'}, closure['missing_exact_declarations'])

    def test_skeleton_exact_formal_source_and_all_dependencies_preserved(self):
        skeleton = Path('/workspace/spells-r21-implemented/skeleton-profiles')
        creatures, presentations, proof = full.merged_profiles(FAMILIARS)
        source = full.merge_skeleton(creatures, presentations, skeleton)
        self.assertEqual(7, len(creatures['records']))
        self.assertEqual(full.FORMAL, source['unchanged_full_definitions'][0]['definition_revision'])
        self.assertEqual(('Creature', 'canary:creature/skeleton', 'canary-47dfd51f'),
            full.identity(creatures['records'][-1]['profile']['target']))
        closure = full.dependency_report(creatures, presentations, FAMILIARS, proof, skeleton)
        self.assertEqual(89, closure['declared_dependency_count'])
        self.assertFalse(any(ref['key'].startswith('canary:ability/skeleton/') for ref in closure['missing_exact_declarations']))

    def test_complete_illusionable_appearance_closure_is_generated_from_actual_source(self):
        import build_spell_appearances
        creatures, presentations, _ = full.merged_profiles(FAMILIARS)
        full.merge_skeleton(creatures, presentations, Path('/workspace/spells-r21-implemented/skeleton-profiles'))
        provider = build_spell_appearances.build(Path('/workspace/spell-sources/canary'), creatures)
        closure = full.qualify_appearance_closure(creatures, presentations, provider)
        self.assertEqual(2, closure['illusionable_creature_count'])
        skeleton = next(row for row in provider['records'] if row['creature'] and row['creature']['key']=='canary:creature/skeleton')
        self.assertEqual(33, skeleton['look_type'])
        self.assertEqual('22b05bff44dddfdd71e743fa7ecf7884cc1b6b01', skeleton['source']['git_blob'])
        self.assertEqual('canary-47dfd51f', skeleton['creature']['revision'])
        stale = copy.deepcopy(provider)
        stale['records'].remove(skeleton)
        with self.assertRaisesRegex(ValueError, 'Missing exact illusionable'):
            full.qualify_appearance_closure(creatures, presentations, stale)
        substituted = copy.deepcopy(provider)
        next(row for row in substituted['records'] if row['creature']==skeleton['creature'])['look_type']=21
        with self.assertRaisesRegex(ValueError, 'differs from exact Creature Presentation'):
            full.qualify_appearance_closure(creatures, presentations, substituted)

    def test_all_246_exact_item_refs_require_independent_production_bindings(self):
        _, catalog = full.read(full.SAMPLES/'executable-spell-catalog.json')
        _, provider = full.read(Path('/workspace/spells-r21-implemented/item-profiles/item-profiles.json'))
        closure = full.qualify_item_closure(catalog, provider)
        self.assertEqual(85, closure['item_ref_count'])
        used = closure['exact_used_bindings'][0]['authoring']
        changed = copy.deepcopy(provider)
        row = next(row for row in changed['records'] if row['authoring']['item'] == used)
        row['production_definition']['revision_ref'] = 'forged-revision'
        with self.assertRaisesRegex(ValueError, 'production definition/binding mismatch'):
            full.qualify_item_closure(catalog, changed)
        row['authoring']['item']['revision'] = 'spell-p2-r20'
        with self.assertRaisesRegex(ValueError, 'Missing exact authored Item'):
            full.qualify_item_closure(catalog, changed)

    def test_complete_40450_qualification_packet_cannot_be_truncated(self):
        _, catalog = full.read(full.SAMPLES/'executable-spell-catalog.json')
        _, provider = full.read(Path('/workspace/spells-r21-implemented/item-profiles/item-profiles.json'))
        provider = copy.deepcopy(provider)
        row = next(row for row in provider['records'] if row['authoring']['item']['key'] == 'candidate:item/40450')
        row['production_binding_qualification']['qualification']['sources'].pop()
        with self.assertRaisesRegex(ValueError, 'changed or truncated'):
            full.qualify_item_closure(catalog, provider)

    def test_changed_source_export_pin_rejects(self):
        original = full.read
        def changed(path):
            raw, value = original(path)
            if path.name == 'familiar-profile-source-proof.json':
                value = copy.deepcopy(value)
                value['outputs']['familiar-creature-profiles.json'] = '0' * 64
            return raw, value
        with (
            patch.object(full, 'read', side_effect=changed),
            self.assertRaisesRegex(ValueError, 'export pin mismatch'),
        ):
            full.merged_profiles(FAMILIARS)

    def test_unchanged_blob_without_definition_revision_rejects(self):
        original = full.read
        def changed(path):
            raw, value = original(path)
            if path.name == 'familiar-profile-source-proof.json':
                value = copy.deepcopy(value)
                value['unchanged_full_definitions'][0]['definition_revision'] = full.CANARY
            return raw, value
        with (
            patch.object(full, 'read', side_effect=changed),
            self.assertRaisesRegex(ValueError, 'unchanged source proof mismatch'),
        ):
            full.merged_profiles(FAMILIARS)


class NativeItemProviderBoundaryTests(unittest.TestCase):
    # Use the checked-in, pinned export for both actual build cases.
    familiars = full.ROOT / 'docs/reference/spells/r21-local-candidate/familiar-profiles'

    def test_pins_bind_exact_utf8_provider_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            catalog = {'bundles': [{'identity': 'test'}], 'revision': 'r1'}
            cat_raw = full.encoded(catalog)
            (base / 'catalog.json').write_bytes(cat_raw)
            (base / 'selection.json').write_bytes(full.encoded({'revision': 'r1', 'catalog_sha256': full.digest(cat_raw), 'selections': []}))
            item_raw = b'{ "schema":"OTERYN_NATIVE_ITEM_PROFILES/v1", "records":[{"production_definition":{"production_key":"test:item"},"proof":"source bytes"}] }\n'
            (base / 'items.json').write_bytes(item_raw)
            args = argparse.Namespace(out=base/'out', catalog=base/'catalog.json', selection=base/'selection.json', expected_spells=1, familiars=self.familiars, items=base/'items.json', build_revision='build-content-r1', appearances=full.NATIVE/'spell_appearances.json', training=full.NATIVE/'build-training.json', familiar_config=full.NATIVE/'familiar-config.json', familiar_defenses=full.NATIVE/'familiar-defenses.json', wheel=full.NATIVE/'wheel-profile.json', source_world=None, native_map_profile='accepted-entry-r1')
            proof = full.build(args)
            self.assertEqual(item_raw, (args.out/'item-profiles.json').read_bytes())
            manifest = json.loads((args.out/'manifest.json').read_bytes())
            self.assertEqual(full.digest(item_raw), manifest['item_profiles']['sha256'])
            self.assertEqual(full.digest((args.out/'manifest.json').read_bytes()), proof['manifest_sha256'])
            self.assertEqual(6, proof['creature_count'])

    def test_actual_build_preserves_item_provider_bytes_through_production_bound(self):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            catalog = {'bundles': [{'identity': 'test'}], 'revision': 'r1'}
            cat_raw = full.encoded(catalog)
            (base / 'catalog.json').write_bytes(cat_raw)
            (base / 'selection.json').write_bytes(full.encoded({
                'revision': 'r1', 'catalog_sha256': full.digest(cat_raw), 'selections': []}))
            args = argparse.Namespace(
                out=base/'out', catalog=base/'catalog.json', selection=base/'selection.json',
                expected_spells=1, familiars=self.familiars, items=base/'items.json',
                build_revision='build-content-r1', appearances=full.NATIVE/'spell_appearances.json',
                training=full.NATIVE/'build-training.json', familiar_config=full.NATIVE/'familiar-config.json',
                familiar_defenses=full.NATIVE/'familiar-defenses.json', wheel=full.NATIVE/'wheel-profile.json',
                source_world=None, native_map_profile='accepted-entry-r1')
            item_json = b'{ "schema":"OTERYN_NATIVE_ITEM_PROFILES/v1", "records":[{"production_definition":{"production_key":"test:item"},"proof":"source bytes"}] }\n'
            # JSON whitespace exercises exact byte preservation through the v2 limit.
            for size in (8 * 1024**2 + 1, 16 * 1024**2 + 1, 24 * 1024**2):
                with self.subTest(accepted_bytes=size):
                    raw = item_json + b' ' * (size - len(item_json))
                    args.items.write_bytes(raw)
                    proof = full.build(args)
                    self.assertEqual((args.out/'item-profiles.json').read_bytes(), raw)
                    manifest_bytes = (args.out/'manifest.json').read_bytes()
                    manifest = json.loads(manifest_bytes)
                    self.assertEqual(manifest['item_profiles']['sha256'], full.digest(raw))
                    self.assertEqual(proof['manifest_sha256'], full.digest(manifest_bytes))
            raw = item_json + b' ' * (24 * 1024**2 + 1 - len(item_json))
            args.items.write_bytes(raw)
            with self.assertRaisesRegex(ValueError, 'Native input exceeds bounded provider size: item_profiles'):
                full.build(args)

            provider = {'schema': 'OTERYN_NATIVE_ITEM_PROFILES/v1', 'records': [
                {'production_definition': {'production_key': f'test:item.{index}'}}
                for index in range(12_700)
            ]}
            args.items.write_bytes(full.encoded(provider))
            full.build(args)
            provider['records'].append({'production_definition': {'production_key': 'test:item.extra'}})
            args.items.write_bytes(full.encoded(provider))
            with self.assertRaisesRegex(ValueError, r'ITEM_PROFILE_RECORD_BOUND 12701 > 12700'):
                full.build(args)


class ItemKeySetTests(unittest.TestCase):
    """MAP-ITEM-REF-1: the pinned Item key set is generated from the Item definitions."""

    def test_checked_in_key_set_is_generated_byte_ordered_unique_and_bounded(self):
        raw = full.item_keys()
        self.assertEqual(raw, full.ITEM_KEYS.read_bytes())
        document = json.loads(raw)
        self.assertEqual('OTERYN_NATIVE_ITEM_KEYS/v1', document['schema'])
        keys = [key.encode('utf-8') for key, _ in document['records']]
        self.assertTrue(keys)
        self.assertTrue(all(a < b for a, b in itertools.pairwise(keys)))
        self.assertLessEqual(len(raw), full.LIMITS['item_keys'])

    def test_non_item_record_and_duplicate_key_are_refused(self):
        def shard(records, family='Item'):
            return {'family': family, 'records': [
                {'definition': {'identity': {'family': f, 'key': k, 'revision': 'r1'}}} for f, k in records]}
        for shards in ([shard([('Item', 'a:b'), ('Item', 'a:b')])],
                       [shard([('Terrain', 'a:b')])],
                       [shard([('Item', 'a:b')], family='Terrain')]):
            with tempfile.TemporaryDirectory() as directory:
                for at, value in enumerate(shards):
                    (Path(directory) / f'items-{at}.json').write_text(json.dumps(value))
                with self.assertRaises(ValueError):
                    full.item_keys(Path(directory))

class LootTablesTests(unittest.TestCase):
    """ARCH-KILL-REWARD-LOGOUT-1 §1.1: the loot section is generated from the Content definitions."""

    def test_arbaziloth_multi_count_yields_keep_their_stack_facts(self):
        _, creatures = full.read(full.CREATURE_PROFILES)
        document = json.loads(full.loot_tables(creatures))
        facts = {row['item']['key']: row for row in document['items']}
        for item in (3043, 7642, 23373, 7643, 23375, 23374, 3041, 3037):
            with self.subTest(item=item):
                self.assertIs(facts[f'oteryn:item.tibia.i{item}'].get('stackable'), True)

    def test_corruptor_projects_current_items_and_native_corpse_without_changing_source(self):
        _, creatures = full.read(full.CREATURE_PROFILES)
        document = json.loads(full.loot_tables(creatures))
        table = next(row for row in document['tables']
                     if row['identity']['key'] == 'oteryn:loot.creature.the_corruptor')
        entries = {row['item']['key']: row for row in table['entries']}
        expected = {3031: (13, 46, 1000000), 266: (1, 3, 238100),
                    268: (1, 3, 238100), 3338: (1, 1, 142900),
                    3359: (1, 1, 47600), 7991: (1, 1, 47600),
                    3375: (1, 1, 47600), 3074: (1, 1, 47600),
                    3723: (1, 2, 47600), 51760: (1, 1, 47600)}
        self.assertEqual({f'oteryn:item.tibia.i{item}' for item in expected}, set(entries))
        for item, counts in expected.items():
            row = entries[f'oteryn:item.tibia.i{item}']
            self.assertEqual(counts, (row['min_count'], row['max_count'], row['probability_ppm']))
        items = {row['item']['key']: row for row in document['items']}
        for item in expected:
            self.assertTrue(items[f'oteryn:item.tibia.i{item}']['materializable'], item)
        for item in (3359, 3285, 3375, 3571, 51760, 3074, 7991, 3066, 50195, 51119):
            self.assertTrue(items[f'oteryn:item.tibia.i{item}']['materializable'])
        for item in (52113, 52114, 52115):
            self.assertTrue(items[f'oteryn:item.tibia.i{item}']['materializable'])
            self.assertEqual(48, items[f'oteryn:item.tibia.i{item}']['container_capacity'])
        self.assertIsNone(items['oteryn:item.tibia.i52116']['container_capacity'])
        # Reference shards retain their identities and source admission. Only
        # the native projection supplies these production reward facts.
        source = full.item_facts()
        self.assertFalse(source['oteryn:item.tibia.i52113']['materializable'])
        for path in full.LOOT_DEFINITIONS.glob('loot-*.json'):
            _, shard = full.read(path)
            for row in shard['records']:
                if row['definition']['identity'] == table['identity']:
                    self.assertEqual(9, len(row['definition']['entries']))
                    self.assertIn('oteryn:item.tibia.i8820',
                                  {entry['item']['key'] for entry in row['definition']['entries']})

    def test_checked_in_section_is_generated_from_the_production_profiles(self):
        sys.path.insert(0, str(full.ROOT / 'tools/content-migration'))
        from register_spell_families import outputs

        generated = outputs(full.ROOT, include_prey=False)
        raw = generated[full.LOOT_TABLES.relative_to(full.ROOT).as_posix()]
        creatures = json.loads(generated[full.CREATURE_PROFILES.relative_to(full.ROOT).as_posix()])
        self.assertEqual(raw, full.LOOT_TABLES.read_bytes())
        self.assertLessEqual(len(raw), full.LIMITS['loot_tables'])
        document = json.loads(raw)
        self.assertEqual('OTERYN_NATIVE_LOOT_TABLES/v1', document['schema'])
        bindings = {row['creature']['key']: row['loot'] for row in document['creature_loot']}
        self.assertEqual({r['profile']['target']['key'] for r in creatures['records']}, set(bindings))
        rat = {'family': 'Loot', 'key': 'oteryn:loot.creature.rat', 'revision': 'definition-r1'}
        self.assertEqual(rat, bindings['oteryn:creature.rat'])
        self.assertIsNone(bindings['canary:creature/rat'])
        tables = {row['identity']['key'] for row in document['tables']}
        self.assertEqual({ref['key'] for ref in bindings.values() if ref}, tables)
        items = {row['item']['key']: row for row in document['items']}
        self.assertEqual(16, items['oteryn:item.tibia.i5964']['container_capacity'])
        self.assertTrue(items['oteryn:item.tibia.i3031']['materializable'])
        self.assertTrue(items['oteryn:item.tibia.i3607']['materializable'])
        self.assertTrue(items['oteryn:item.tibia.i37109']['materializable'])

        # Crystal Lloyd rolls 3100 (lloyd.lua:78), and Item::CreateItem
        # normalizes it to the inactive ring (src/items/item.cpp:56,107-109).
        lloyd = next(t for t in document['tables'] if t['identity']['key'] == 'oteryn:loot.creature.lloyd')
        healing_rings = [
            (entry['item']['key'], entry['probability_ppm'], entry['min_count'], entry['max_count'])
            for entry in lloyd['entries']
            if entry['item']['key'] in ('oteryn:item.tibia.i3098', 'oteryn:item.tibia.i3100')
        ]
        self.assertEqual(healing_rings, [('oteryn:item.tibia.i3098', 1_000_000, 1, 1)])

    def write(self, directory, creatures, loot, items):
        base = Path(directory)
        for name, family, records in (('creatures', 'Creature', creatures), ('loot', 'Loot', loot), ('items', 'Item', items)):
            (base/name).mkdir()
            (base/name/f'{name}-0.json').write_text(json.dumps({'family': family, 'records': [{'definition': r} for r in records]}))
        return base/'creatures', base/'loot', base/'items'

    def test_forge_resource_uses_exact_native_admission_without_promoting_legacy(self):
        ref = {'family': 'Item', 'key': 'oteryn:item.tibia.i37109', 'revision': 'r1'}
        definition = {'identity': ref, 'materializable': False}
        profile = {'production_definition': {'family': 'Item', 'production_key': ref['key'],
                                             'revision_ref': 'r1'},
                   'admission': {'materializable': True}}
        with tempfile.TemporaryDirectory() as directory:
            paths = self.write(directory, [], [], [definition])
            native = paths[2] / 'spell-native-profiles.json'
            for materializable in (True, False):
                profile['admission']['materializable'] = materializable
                native.write_text(json.dumps({'records': [profile]}))
                actual = json.loads(full.loot_tables({'records': []}, *paths))
                self.assertEqual(actual['items'][0]['materializable'], materializable)
            self.assertFalse(full.item_facts(paths[2])[ref['key']]['materializable'])
            native.write_text(json.dumps({'records': [profile, profile]}))
            with self.assertRaisesRegex(ValueError, 'one exact native Item profile'):
                full.loot_tables({'records': []}, *paths)
            profile['production_definition']['revision_ref'] = 'wrong'
            native.write_text(json.dumps({'records': [profile]}))
            with self.assertRaisesRegex(ValueError, 'one exact native Item profile'):
                full.loot_tables({'records': []}, *paths)
            native.write_text(json.dumps({'records': []}))
            with self.assertRaisesRegex(ValueError, 'one exact native Item profile'):
                full.loot_tables({'records': []}, *paths)

    def test_null_binding_is_explicit_and_a_missing_item_refuses(self):
        ref = lambda family, key: {'family': family, 'key': key, 'revision': 'r1'}
        corpse, coin = ref('Item', 'a:corpse'), ref('Item', 'a:coin')
        creature = lambda key, loot: {'identity': ref('Creature', key), 'loot': loot}
        profile = lambda key: {'profile': {'target': ref('Creature', key),
                                           'data': {'profile': {'details': {'corpse_item': corpse}}}}}
        table = {'identity': ref('Loot', 'a:loot'), 'kind': 'Loot', 'algorithm': 'IndependentBernoulliPpm',
                 'entries': [{'item': coin, 'min_count': 1, 'max_count': 1, 'probability_ppm': 1}]}
        unused = dict(table, identity=ref('Loot', 'a:unused'))
        item = lambda r: {'identity': r, 'materializable': True}
        pinned = {'records': [profile('a:looted'), profile('a:plain')]}
        with tempfile.TemporaryDirectory() as directory:
            paths = self.write(directory, [creature('a:looted', ref('Loot', 'a:loot')), creature('a:plain', None)],
                               [table, unused], [item(corpse), item(coin)])
            document = json.loads(full.loot_tables(pinned, *paths))
            self.assertEqual([None, ref('Loot', 'a:loot')][::-1], [r['loot'] for r in document['creature_loot']])
            self.assertEqual([ref('Loot', 'a:loot')], [t['identity'] for t in document['tables']])
            self.assertEqual([coin, corpse], [i['item'] for i in document['items']])
            self.assertIsNone(document['items'][0]['container_capacity'])
        with tempfile.TemporaryDirectory() as directory:
            paths = self.write(directory, [creature('a:looted', ref('Loot', 'a:loot'))], [table], [item(corpse)])
            with self.assertRaisesRegex(ValueError, 'not an exact Item definition'):
                full.loot_tables({'records': [profile('a:looted')]}, *paths)
        with tempfile.TemporaryDirectory() as directory:
            paths = self.write(directory, [creature('a:looted', ref('Loot', 'a:missing'))], [table], [item(corpse), item(coin)])
            with self.assertRaisesRegex(ValueError, 'no exact loot table'):
                full.loot_tables({'records': [profile('a:looted')]}, *paths)


class CreatureProductFactsTests(unittest.TestCase):
    """W22b: Gut counts the client's "Creature Products" market category, read from the pin."""

    def test_market_category_marks_creature_products_only(self):
        products = full.creature_products()
        self.assertIn(5878, products)  # minotaur leather
        self.assertIn(5894, products)  # bat wing
        self.assertNotIn(3031, products)  # gold coin
        self.assertNotIn(3607, products)  # cheese
        facts = json.loads(full.LOOT_TABLES.read_bytes())['items']
        marked = {row['item']['key'] for row in facts if row.get('creature_product')}
        self.assertIn('oteryn:item.tibia.i5878', marked)
        self.assertNotIn('oteryn:item.tibia.i3031', marked)
        self.assertTrue(all(row.get('creature_product') is True for row in facts if 'creature_product' in row))

    def test_an_appearances_file_that_differs_from_its_pin_refuses(self):
        with tempfile.TemporaryDirectory() as directory:
            forged = Path(directory) / full.APPEARANCES.name
            forged.write_bytes(b'not the pinned client')
            with self.assertRaisesRegex(ValueError, 'differ from their digest'):
                full.creature_products(forged)


if __name__ == '__main__':
    unittest.main()

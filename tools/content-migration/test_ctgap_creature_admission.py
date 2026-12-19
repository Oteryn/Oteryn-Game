"""Exercise the World installer against the pinned CTGAP inputs."""

import hashlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from decimal import Decimal
from pathlib import Path

from ctgap_creature_admission import (
    BATCH, CHAYENNE, DIRECTORIES, REVISION, SOURCE, admit_row, bundles, foreign_loot_keys, identity, install,
    stage,
)
from native_world_canonicalization import read_documents

ROOT = Path(__file__).resolve().parents[2]
IMPORTS = 'content/world/provenance/imports.json'
RESIDUALS = 'docs/agents/evidence/CTRAIN2-2026-12-03-residuals.json'
# Canonical (creature, reason, page, page ID, revision, line) rows from the
# reviewed CTRAIN2 evidence at 33d4f95edfd634a466fc2c983dbdd7aa3cb3685d.
RESIDUAL_PROVENANCE_SHA256 = '31a48d1d462b1e349b354726329b760ff71a41234972e6d8127963339090090b'
RARITY_FIELDS = {
    'lootsemiraro': 'semi-rare',
    'lootraro': 'rare',
    'lootmuitoraro': 'very rare',
}
LOOT_CALIBRATION = 'receipts/loot/loot-rarity-calibration.json'
ADMISSION = re.compile(
    r'English TibiaWiki revision (\d+) lists (.+?) as (.+)\. '
    r'The existing Oteryn rarity calibration supplies (\d+) ppm as a balance estimate\.'
)
PROBABILITY_FIELD = re.compile(r'/monster/loot/entries/(\d+)/probability_percent')


def copy_inputs(root):
    for directory in DIRECTORIES:
        shutil.copytree(ROOT / directory, root / directory)
    for locator in (IMPORTS, 'imports/crystalserver/bindings/items.json',
                    'tools/content-migration/creature_admission_stage.py',
                    'crates/gameplay/content/src/content/project/v2.rs'):
        target = root / locator
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / locator, target)


class CTGAPCreatureAdmission(unittest.TestCase):
    def test_outfit_and_loot_residuals_match_authoring_and_native_providers(self):
        def read(path):
            return json.loads(path.read_bytes(), parse_float=Decimal)

        residuals = read(ROOT / RESIDUALS)
        receipt, = (row for row in read(ROOT / IMPORTS)['batches'] if row['batch_id'] == BATCH)
        cohort, _ = stage(ROOT, expected_digest=receipt['source_artifact_sha256'])
        mapper = cohort.mapper
        wiki_pages = {}
        outfits = {}
        loot_keys = {}
        sourced = set()
        expected_admissions = {}
        rarity_rates = {}
        authored_zeroes = []
        for _, bundle in bundles(ROOT, read):
            monster = bundle['monster']
            creature = mapper.key('Creature', monster['creature']['identity']['key'])
            if creature == CHAYENNE:
                continue
            manifest = bundle['manifest']
            wiki = next(row for row in manifest['sources'] if row.get('kind') == 'mediawiki')
            wiki_pages[creature] = (wiki['title'], wiki['page_id'], wiki['revision_id'])
            presentation = monster['presentation']
            outfits[mapper.key('Presentation', presentation['identity']['key'])] = (
                creature, presentation['appearance'].get('selection') == 'invisible',
            )
            if (table := monster.get('loot')) is not None:
                loot_keys[creature] = mapper.key('Loot', table['identity']['key'])
                for index, entry in enumerate(table['entries']):
                    if entry['probability_percent'] == 0:
                        authored_zeroes.append((creature, index, entry['item']['key']))
                for field in manifest['entries']:
                    if field.get('source_field') == 'times/kills':
                        sourced.add(creature)
                    if field.get('source_file') == LOOT_CALIBRATION and field['source_field'] in RARITY_FIELDS:
                        calibration = manifest['sources'][field['source_index']]
                        self.assertEqual(calibration['kind'], 'oteryn_balance_estimate')
                        self.assertEqual(calibration['qualification'], 'OWNER_ACCEPTED_NON_GLOBAL_ESTIMATE')
                        rarity = RARITY_FIELDS[field['source_field']]
                        median = int(re.match(r'Established median (\d+) ppm', field['resolution'])[1])
                        self.assertEqual(rarity_rates.setdefault(rarity, median), median)
                    if match := ADMISSION.fullmatch(field.get('resolution', '')):
                        index = int(PROBABILITY_FIELD.fullmatch(field['destination'])[1])
                        revision, title, rarity, ppm = match.groups()
                        self.assertEqual(manifest['sources'][field['source_index']], wiki)
                        self.assertEqual(field['source_file'], wiki['title'])
                        self.assertEqual(int(revision), wiki['revision_id'])
                        entry = table['entries'][index]
                        key = (creature, index, entry['item']['key'])
                        self.assertNotIn(key, expected_admissions)
                        expected_admissions[key] = (title, rarity, field['source_line'], int(ppm),
                                                    entry['probability_percent'])

        expected_outfits = [row['creature'] for row in residuals['outfits']]
        expected_zeroes = [
            (group['creature'], index, item)
            for group in residuals['loot'] for index, item in group['entries']
        ]
        self.assertCountEqual([key for key, invisible in outfits.values() if invisible], expected_outfits)
        self.assertCountEqual(authored_zeroes, expected_zeroes)
        self.assertEqual(len(expected_admissions), 15)
        self.assertCountEqual(
            [(row['creature'], row['index'], row['item']) for row in residuals['admitted_loot']],
            expected_admissions.keys(),
        )
        provenance_fields = ('creature', 'reason', 'wiki_title', 'wiki_page_id', 'wiki_revision', 'wiki_line')
        provenance = {
            group: sorted(tuple(row[field] for field in provenance_fields) for row in residuals[group])
            for group in ('outfits', 'loot')
        }
        provenance_bytes = json.dumps(provenance, sort_keys=True, separators=(',', ':')).encode()
        self.assertEqual(hashlib.sha256(provenance_bytes).hexdigest(), RESIDUAL_PROVENANCE_SHA256)
        for row in residuals['outfits'] + residuals['loot'] + residuals['admitted_loot']:
            self.assertEqual(
                (row['wiki_title'], row['wiki_page_id'], row['wiki_revision']),
                wiki_pages[row['creature']],
                row['creature'],
            )
        for row in residuals['admitted_loot']:
            key = (row['creature'], row['index'], row['item'])
            title, rarity, line, ppm, probability = expected_admissions[key]
            self.assertEqual((row['item_title'], row['rarity'], row['wiki_line']), (title, rarity, line), key)
            self.assertEqual(row['ppm'], rarity_rates[rarity], key)
            self.assertEqual(ppm, rarity_rates[rarity], key)
            self.assertEqual(probability * 10_000, rarity_rates[rarity], key)

        presentations = read(ROOT / 'content/presentations/definitions/spell-native-profiles.json')
        # admit_drome_outfits joins the five Tibiadrome pool creatures to their
        # named source outfits, so they leave the Invisible residual set.
        drome = {
            'oteryn:creature.' + row['name'].lower(): row['asset_binding']
            for row in read(ROOT / 'tools/content-schema/native-gameplay/tibiadrome-source-profile.json')['pool']
        }
        self.assertEqual(len(drome), 5)
        self.assertLessEqual(drome.keys(), set(expected_outfits))
        self.assertCountEqual(
            [outfits[row['target']['key']][0] for row in presentations['records']
             if row['target']['key'] in outfits
             and row['data']['profile'].get('selection') == 'Invisible'],
            [creature for creature in expected_outfits if creature not in drome],
        )
        self.assertEqual(
            {outfits[row['target']['key']][0]: row['data']['profile'].get('asset_binding')
             for row in presentations['records']
             if row['target']['key'] in outfits and outfits[row['target']['key']][0] in drome},
            drome,
        )
        creatures = sourced | {
            row['creature'] for group in ('loot', 'admitted_loot') for row in residuals[group]
        }
        affected_tables = {loot_keys[creature] for creature in creatures if ('Loot', loot_keys[creature]) in cohort.records}
        # Tables another source owns keep their installed chances (the installer skips them).
        affected_tables -= foreign_loot_keys(
            json.loads((ROOT / 'content/world/definitions/reference.json').read_bytes())['records'],
            json.loads((ROOT / 'content/world/provenance/sources.json').read_bytes())['source_identity_bindings'],
        )
        staged_tables = [cohort.records['Loot', key] for key in sorted(affected_tables)]
        staged_profiles = [cohort.profiles['Loot', key] for key in sorted(affected_tables)
                           if ('Loot', key) in cohort.profiles]
        for locator, field, identity_field, expected in (
            ('content/world/definitions/reference.json', 'records', 'identity', staged_tables),
            ('content/world/definitions/declarations.json', 'authoring_profiles', 'target', staged_profiles),
            ('tools/content-schema/native-gameplay/loot-tables.json', 'tables', 'identity',
             [{key: value for key, value in row.items() if key != 'kind'} for row in staged_tables]),
        ):
            with self.subTest(provider=locator):
                document = json.loads((ROOT / locator).read_bytes())
                actual = [row for row in document[field]
                          if row[identity_field]['family'] == 'Loot' and row[identity_field]['key'] in affected_tables]
                actual.sort(key=lambda row: row[identity_field]['key'])
                self.assertEqual(json.dumps(actual, sort_keys=True), json.dumps(expected, sort_keys=True))

    def test_install_needs_only_standard_library(self):
        with tempfile.TemporaryDirectory() as directory:
            world = Path(directory)
            for locator, data in read_documents(ROOT / 'content/world').items():
                path = world / locator
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            sources_path = world / 'provenance/sources.json'
            sources = json.loads(sources_path.read_bytes())
            sources['sources'] = [row for row in sources['sources'] if row['import_batch_id'] != BATCH]
            sources_path.write_text(json.dumps(sources), encoding='utf-8')

            result = subprocess.run(
                [sys.executable, '-S', '-c',
                 'from pathlib import Path\n'
                 'import sys\n'
                 'sys.modules.update(jsonschema=None, referencing=None)\n'
                 'from ctgap_creature_admission import install\n'
                 'install(Path(sys.argv[1]), Path(sys.argv[2]))\n',
                 str(ROOT), str(world)],
                cwd=Path(__file__).resolve().parent, capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)

            imports = json.loads((ROOT / IMPORTS).read_bytes())
            pinned, = (row for row in imports['batches'] if row['batch_id'] == BATCH)
            sources = json.loads(sources_path.read_bytes())
            source, = (row for row in sources['sources'] if row['import_batch_id'] == BATCH)
            self.assertEqual(source['sha256'], pinned['source_artifact_sha256'])
            self.assertEqual(sum(
                row['source_revision'] == REVISION for row in sources['source_identity_bindings']
            ), 246)

    def test_changed_loot_replaces_installed_identity_and_other_conflicts_refuse(self):
        def row(family, chance):
            return {'identity': {'family': family, 'key': 'oteryn:x', 'revision': 'r'}, 'chance': chance}

        def profile(family, chance):
            return {'target': {'family': family, 'key': 'oteryn:x', 'revision': 'r'}, 'chance': chance}

        installed = {identity(row('Loot', 0)['identity']): row('Loot', 0)}
        admit_row(installed, row('Loot', 1), 'identity', lambda _: None)
        self.assertEqual(list(installed.values()), [row('Loot', 1)])
        admit_row(installed, row('Loot', 1), 'identity', lambda _: None)
        self.assertEqual(list(installed.values()), [row('Loot', 1)])

        loot_profiles = {identity(profile('Loot', 0)['target']): profile('Loot', 0)}
        admit_row(loot_profiles, profile('Loot', 2), 'target', lambda _: 'same source')
        self.assertEqual(list(loot_profiles.values()), [profile('Loot', 2)])

        for field, make in (('identity', row), ('target', profile)):
            with self.subTest(field=field):
                other = {identity(make('Creature', 0)[field]): make('Creature', 0)}
                with self.assertRaisesRegex(ValueError, 'conflicts with an existing'):
                    admit_row(other, make('Creature', 1), field, lambda value: value['chance'])
                self.assertEqual(list(other.values()), [make('Creature', 0)])

    def test_loot_another_source_owns_is_skipped_before_any_write(self):
        def ref(family, key):
            return {'family': family, 'key': key, 'revision': 'r'}

        def creature(key):
            return {'identity': ref('Creature', key), 'loot': ref('Loot', 'oteryn:loot.x')}

        def binding(revision, family, key, source=SOURCE):
            return {'source_key': source, 'source_revision': revision, 'target': ref(family, key)}

        loot = {'identity': ref('Loot', 'oteryn:loot.x')}
        mine = binding(REVISION, 'Creature', 'oteryn:creature.mine')
        self.assertEqual(foreign_loot_keys([loot, creature('oteryn:creature.mine')], [mine]), set())
        for name, reference, bindings in (
            ('creature also bound by another batch', [loot, creature('oteryn:creature.mine')],
             [mine, binding('canary', 'Creature', 'oteryn:creature.mine')]),
            ('creature bound by another source with this revision string',
             [loot, creature('oteryn:creature.mine')],
             [mine, binding(REVISION, 'Creature', 'oteryn:creature.mine', 'oteryn:source.canary')]),
            ('loot bound by another batch', [loot], [binding('other', 'Loot', 'oteryn:loot.x')]),
            ('creature of another batch', [loot, creature('oteryn:creature.other')], [mine]),
        ):
            with self.subTest(name):
                self.assertEqual(foreign_loot_keys(reference, bindings), {'oteryn:loot.x'})
        # A foreign table that is not installed is not foreign: the cohort adds it.
        self.assertEqual(foreign_loot_keys([], [binding('other', 'Loot', 'oteryn:loot.x')]), set())

    def test_install_keeps_foreign_loot_and_profile_untouched(self):
        with tempfile.TemporaryDirectory() as directory:
            world = Path(directory)
            for locator, data in read_documents(ROOT / 'content/world').items():
                path = world / locator
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            sources_path = world / 'provenance/sources.json'
            sources = json.loads(sources_path.read_bytes())
            reference_path = world / 'definitions/reference.json'
            reference = json.loads(reference_path.read_bytes())
            receipt, = (row for row in json.loads((ROOT / IMPORTS).read_bytes())['batches']
                        if row['batch_id'] == BATCH)
            # Another source shares this batch's import receipt; install must keep its row.
            canary_source = {
                'key': 'oteryn:source.canary', 'import_batch_id': BATCH, 'revision': REVISION,
                'sha256': receipt['source_artifact_sha256'], 'evidence': 'Derived',
            }
            sources['sources'] = [
                row for row in sources['sources'] if row['import_batch_id'] != BATCH
            ] + [canary_source]
            sources_path.write_text(json.dumps(sources), encoding='utf-8')
            cohort, _ = stage(ROOT, expected_digest=receipt['source_artifact_sha256'])
            installed = {row['identity']['key']: row for row in reference['records']
                         if row['identity']['family'] == 'Loot'}
            candidates = sorted(
                key for family, key in cohort.records if family == 'Loot' and key in installed
            )
            self.assertTrue(candidates)
            key = next((key for key in candidates if ('Loot', key) in cohort.profiles), candidates[0])
            if installed[key] == cohort.records['Loot', key]:
                # Regenerated content already installs the staged chances: make this table
                # differ, so an overwrite or a profile insertion changes the result.
                entry = installed[key]['entries'][0]
                entry['probability_ppm'] = entry['probability_ppm'] % 1_000_000 + 1
                reference_path.write_text(json.dumps(reference), encoding='utf-8')
            self.assertNotEqual(installed[key], cohort.records['Loot', key])
            # Another source carrying this batch's revision string binds the table; no profile is installed.
            canary = {
                'source_key': 'oteryn:source.canary', 'source_revision': REVISION,
                'identity_namespace': 'test', 'external_id': 'loot-x',
                'target': {'family': 'Loot', 'key': key, 'revision': 'definition-r1'},
                'disposition': 'EXACT',
            }
            sources['source_identity_bindings'].append(canary)
            sources_path.write_text(json.dumps(sources), encoding='utf-8')
            declarations_path = world / 'definitions/declarations.json'
            declarations = json.loads(declarations_path.read_bytes())
            declarations['authoring_profiles'] = [
                row for row in declarations['authoring_profiles']
                if (row['target']['family'], row['target']['key']) != ('Loot', key)]
            declarations_path.write_text(json.dumps(declarations), encoding='utf-8')
            before = installed[key]

            skipped = install(ROOT, world)

            after = json.loads(reference_path.read_bytes())
            self.assertIn(before, after['records'])
            profiles = json.loads(declarations_path.read_bytes())['authoring_profiles']
            self.assertFalse([row for row in profiles if row['target']['key'] == key])
            self.assertTrue(skipped)
            installed_sources = json.loads(sources_path.read_bytes())
            self.assertIn(canary, installed_sources['source_identity_bindings'])
            self.assertIn(canary_source, installed_sources['sources'])
            self.assertEqual(skipped, sorted(skipped))

    def test_install_refuses_changed_cohort_before_writing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            copy_inputs(root)
            world = root / 'output'
            world.mkdir()
            for field, before, after in (
                ('experience', b'"experience": 2250', b'"experience": 2251'),
                ('loot chance type', b'"probability_percent": 50.5',
                 b'"probability_percent": "50.5"'),
            ):
                with self.subTest(field=field):
                    path = root / DIRECTORIES[0] / 'albino_dragon.json'
                    original = (ROOT / DIRECTORIES[0] / path.name).read_bytes()
                    self.assertIn(before, original)
                    path.write_bytes(original.replace(before, after, 1))
                    with self.assertRaisesRegex(ValueError, 'CTGAP Creature cohort digest mismatch'):
                        install(root, world)
                    self.assertEqual(list(world.iterdir()), [])

    def test_install_rejects_type_only_manifest_edit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            copy_inputs(root)
            world = root / 'output'
            for locator, raw in read_documents(ROOT / 'content/world').items():
                path = world / locator
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(raw)
            before = read_documents(world)

            manifest = root / 'content/creatures/authoring/ctgap-crev-b/gloombringer.manifest.json'
            original = manifest.read_bytes()
            self.assertIn(b'"resolution": "8.50"', original)
            manifest.write_bytes(original.replace(b'"resolution": "8.50"', b'"resolution": 8.50', 1))

            with self.assertRaisesRegex(ValueError, 'CTGAP Creature cohort digest mismatch'):
                install(root, world)
            self.assertEqual(read_documents(world), before)


if __name__ == '__main__':
    unittest.main()

"""Exercise the World installer against the pinned CTGAP inputs."""

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from decimal import Decimal
from pathlib import Path

from ctgap_creature_admission import (
    BATCH, CHAYENNE, DIRECTORIES, REVISION, bundles, install, stage,
)
from native_world_canonicalization import read_documents

ROOT = Path(__file__).resolve().parents[2]
IMPORTS = 'content/world/provenance/imports.json'
RESIDUALS = 'docs/agents/evidence/CTRAIN2-2026-12-03-residuals.json'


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
        loot = {}
        authored_loot = {}
        authored_zeroes = []
        staged_zeroes = []
        for _, bundle in bundles(ROOT, read):
            monster = bundle['monster']
            creature = mapper.key('Creature', monster['creature']['identity']['key'])
            if creature == CHAYENNE:
                continue
            wiki = next(row for row in bundle['manifest']['sources'] if row.get('kind') == 'mediawiki')
            wiki_pages[creature] = (wiki['title'], wiki['page_id'], wiki['revision_id'])
            presentation = monster['presentation']
            outfits[mapper.key('Presentation', presentation['identity']['key'])] = (
                creature, presentation['appearance'].get('selection') == 'invisible',
            )
            if (table := monster.get('loot')) is not None:
                loot[mapper.key('Loot', table['identity']['key'])] = creature
                for index, entry in enumerate(table['entries']):
                    authored_loot[(creature, index, entry['item']['key'])] = entry['probability_percent']
                    if entry['probability_percent'] == 0:
                        item = entry['item']['key']
                        authored_zeroes.append((creature, index, item))
                        # A zero-quantity zero-chance observation never becomes a runtime row.
                        if entry['min_count']:
                            staged_zeroes.append((creature, mapper.key('Item', item)))

        expected_outfits = [row['creature'] for row in residuals['outfits']]
        expected_zeroes = [
            (group['creature'], index, item)
            for group in residuals['loot'] for index, item in group['entries']
        ]
        self.assertCountEqual([key for key, invisible in outfits.values() if invisible], expected_outfits)
        self.assertCountEqual(authored_zeroes, expected_zeroes)
        for row in residuals['outfits'] + residuals['loot'] + residuals['admitted_loot']:
            self.assertEqual(
                (row['wiki_title'], row['wiki_page_id'], row['wiki_revision']),
                wiki_pages[row['creature']],
                row['creature'],
            )
        admitted_loot = []
        for row in residuals['admitted_loot']:
            key = (row['creature'], row['index'], row['item'])
            self.assertEqual(authored_loot[key] * 10_000, row['ppm'], key)
            admitted_loot.append((row['creature'], mapper.key('Item', row['item']), row['ppm']))

        presentations = read(ROOT / 'content/presentations/definitions/spell-native-profiles.json')
        self.assertCountEqual(
            [outfits[row['target']['key']][0] for row in presentations['records']
             if row['target']['key'] in outfits
             and row['data']['profile'].get('selection') == 'Invisible'],
            expected_outfits,
        )
        for locator, records in (
            ('content/world/definitions/reference.json', 'records'),
            ('tools/content-schema/native-gameplay/loot-tables.json', 'tables'),
        ):
            with self.subTest(provider=locator):
                entries = [(loot[row['identity']['key']], entry['item']['key'], entry['probability_ppm'])
                           for row in read(ROOT / locator)[records] if row['identity']['key'] in loot
                           for entry in row['entries']]
                self.assertCountEqual(
                    [(creature, item) for creature, item, ppm in entries if ppm == 0],
                    staged_zeroes,
                )
                expected_admissions = set(admitted_loot)
                self.assertCountEqual(
                    [entry for entry in entries if entry in expected_admissions], admitted_loot,
                )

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
            ), 244)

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

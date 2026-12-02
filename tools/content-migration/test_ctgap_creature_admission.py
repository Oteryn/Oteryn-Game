"""Exercise the World installer against the pinned CTGAP inputs."""

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from ctgap_creature_admission import BATCH, DIRECTORIES, REVISION, install
from native_world_canonicalization import read_documents

ROOT = Path(__file__).resolve().parents[2]
IMPORTS = 'content/world/provenance/imports.json'


class CTGAPCreatureAdmission(unittest.TestCase):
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
            for source in DIRECTORIES:
                shutil.copytree(ROOT / source, root / source)
            (root / IMPORTS).parent.mkdir(parents=True)
            shutil.copyfile(ROOT / IMPORTS, root / IMPORTS)
            world = root / 'output'
            world.mkdir()
            for field, before, after, error in (
                ('experience', b'"experience": 2250', b'"experience": 2251',
                 'CTGAP Creature cohort digest mismatch'),
                ('loot chance type', b'"probability_percent": 50.5',
                 b'"probability_percent": "50.5"', 'CTGAP loot probability must be a number'),
            ):
                with self.subTest(field=field):
                    path = root / DIRECTORIES[0] / 'albino_dragon.json'
                    original = (ROOT / DIRECTORIES[0] / path.name).read_bytes()
                    self.assertIn(before, original)
                    path.write_bytes(original.replace(before, after, 1))
                    with self.assertRaisesRegex(ValueError, error):
                        install(root, world)
                    self.assertEqual(list(world.iterdir()), [])


if __name__ == '__main__':
    unittest.main()

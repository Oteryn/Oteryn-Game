import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from PIL import Image
from offline_panel import capture, changes, prepare, sweep


class PanelTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    @patch.dict('os.environ', {'OTERYN_UI_ASSETS': 'explicit'})
    def test_native_sidebar_and_explicit_assets(self):
        profile = self.root / 'profile'
        (profile / 'hud-preview/ui-assets').mkdir(parents=True)
        (profile / 'sidebar.otui').write_text("current")
        (profile / 'sidebar-preview.otui').write_text("legacy")
        env = prepare(profile, self.root, 'tibia.task_tracker')
        self.assertEqual(env['OTERYN_UI_ASSETS'], 'explicit')
        self.assertEqual(env['OTERYN_PREVIEW_SCALE'], '100')
        sidebar = Path(env['OTERYN_LIVE_SIDEBAR'])
        self.assertEqual(sidebar.read_text(), 'current')
        self.assertEqual(sidebar.parent, self.root)
        self.assertEqual(json.loads((self.root / 'preview-toolbar.json').read_text()),
                         ['tibia.task_tracker'])

    @patch.dict('os.environ', {}, clear=True)
    def test_legacy_or_native_asset_discovery(self):
        profile = self.root / 'profile'
        profile.mkdir()
        (profile / 'sidebar-preview.otui').write_text("legacy")
        env = prepare(profile, self.root, None)
        self.assertNotIn('OTERYN_UI_ASSETS', env)
        self.assertEqual(Path(env['OTERYN_LIVE_SIDEBAR']).read_text(), 'legacy')
        assets = profile / 'hud-preview/ui-assets'
        assets.mkdir(parents=True)
        self.assertEqual(prepare(profile, self.root, None)['OTERYN_UI_ASSETS'], str(assets))

    def test_bounds_ignore_launcher(self):
        a, b = self.root / 'a.png', self.root / 'b.png'
        image = Image.new('RGB', (1270, 1205))
        image.save(a)
        image.putpixel((1112, 364), (255, 0, 0))
        image.save(b)
        self.assertIsNone(changes(a, b))
        image.putpixel((45, 50), (255, 0, 0))
        image.save(b)
        self.assertEqual(changes(a, b), (45, 50, 46, 51))
        image.crop((0, 0, 80, 80)).save(b)
        with self.assertRaises(ValueError):
            changes(a, b)

    def test_unknown_action_does_not_launch(self):
        with self.assertRaises(ValueError):
            capture(None, None, self.root / 'invalid.png', 'no.such.action', 1)

    @patch('offline_panel.changes', return_value=None)
    @patch('offline_panel.capture', side_effect=[None, RuntimeError('missing'), None])
    def test_failure_does_not_skip_next(self, run, bounds):
        out = self.root / 'report'
        with self.assertRaises(RuntimeError):
            sweep(None, None, out, ['battle', 'prey'], 1)
        self.assertEqual(run.call_count, 3)
        rows = (out / 'results.jsonl').read_text().splitlines()
        self.assertIn('missing', rows[0])
        self.assertIn('"changed_bounds": null', rows[1])

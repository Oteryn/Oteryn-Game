"""Small synthetic pixel grids for the crop math and gallery contract."""
import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image
from hud_regions import DIALOGS, read_png, region


class Regions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.capture = root / "input.png"
        self.styles = root / "widget-styles.json"
        self.refs = root / "refs"
        self.refs.mkdir()
        self.out = root / "gallery"
        frame = Image.new("RGB", (11, 9))
        frame.putpixel((3, 3), (255, 0, 0))
        frame.save(self.capture)
        frame.crop((3, 3, 7, 5)).save(self.refs / "prey.png")
        self.styles.write_text(json.dumps({"window.prey": {"width": 4, "height": 2}}))

    def crop(self, at=None, panel="prey"):
        return region(self.capture, self.refs, self.styles, panel, self.out, at)

    def test_center_and_explicit_coordinates(self):
        self.assertEqual(self.crop(), (3, 3, 4, 2))
        self.assertIsNone(read_png(self.out / "prey/diff.png").getbbox())
        self.assertEqual(read_png(self.out / "prey/comparison.png").size, (12, 2))
        self.assertEqual(read_png(self.out / "hud.png").size, (11, 9))
        self.assertIn("prey/bevy.png", (self.out / "index.html").read_text("utf8"))
        self.assertEqual(self.crop((0, 0)), (0, 0, 4, 2))
        self.assertEqual(read_png(self.out / "prey/diff.png").getbbox(), (0, 0, 1, 1))

    def test_never_resizes_or_pads(self):
        for at in [(-1, 0), (0, -1), (8, 0), (0, 8)]:
            with self.assertRaises(ValueError):
                self.crop(at)
        for rule in [None, {}, {"width": True, "height": 2}, {"width": 5, "height": 2}]:
            self.styles.write_text(json.dumps({"window.prey": rule}))
            with self.assertRaises(ValueError):
                self.crop()
        self.assertFalse(self.out.exists())

    def test_rejects_missing_sources(self):
        with self.assertRaises(ValueError):
            self.crop(panel="battle")
        with self.assertRaisesRegex(ValueError, "Missing style"):
            self.crop(panel="communicationwindow")
        (self.refs / "prey.png").unlink()
        with self.assertRaises(FileNotFoundError):
            self.crop()
        self.assertFalse(self.out.exists())

    def test_reference_aliases(self):
        self.assertEqual(DIALOGS["game_highscore"], "window.highscores")
        self.assertEqual(DIALOGS["t_imbui"], "window.imbuing")
        self.assertEqual(DIALOGS["channelswindow"], "channelsWindow")

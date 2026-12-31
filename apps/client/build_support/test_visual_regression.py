import unittest

from PIL import Image, ImageDraw

from visual_regression import compare


class VisualTests(unittest.TestCase):
    def setUp(self):
        self.ref = Image.new("RGB", (100, 72), "#444444")
        pen = ImageDraw.Draw(self.ref)
        for x in range(0, 72, 4):
            pen.line((x, 0, x, 71), fill="green")
        pen.rectangle((80, 5, 90, 14), fill="orange")
        pen.rectangle((76, 24, 98, 36), outline="white")
        self.current = self.ref.copy()
        self.regions = dict(icons=[(76, 0, 20, 20)], panels=[(75, 22, 25, 16)])

    def check(self, **kwargs):
        return compare(self.ref, self.current, **self.regions, **kwargs)

    def test_map_ignores_actor_but_detects_missing_terrain(self):
        world = (0, 0, 72, 72)
        self.current.paste("red", (32, 32, 40, 40))
        self.assertEqual(self.check(world=world), [])
        self.current.paste("#444444", world)
        self.current.paste("red", (32, 32, 40, 40))
        self.assertIn("map", self.check(world=world)[0])
        self.assertEqual(self.check(offline=True), [])

    def test_offline_missing_icon_and_one_pixel_panel_shift(self):
        self.current.paste("#444444", (76, 0, 96, 20))
        self.current.paste(self.ref.crop((75, 22, 100, 38)), (75, 23))
        self.assertEqual([e.split()[0] for e in self.check(offline=True)], ["icon", "panel"])

    def test_invalid_baseline_and_modes(self):
        with self.assertRaises(ValueError):
            self.check()
        with self.assertRaises(ValueError):
            self.check(offline=True, world=(0, 0, 72, 72))
        for rect in [(90, 10, 11, 10), (0, 0, 0, 0), (80, 50, 10, 10)]:
            self.regions["icons"] = [rect]
            with self.assertRaises(ValueError):
                self.check(offline=True)

    def test_resolution_mismatch(self):
        self.current = self.current.resize((99, 72))
        self.assertIn("Resolution", self.check(offline=True)[0])

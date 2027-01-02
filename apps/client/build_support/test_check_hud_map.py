import unittest

from PIL import Image

from check_hud_map import inspect_map


class MapCaptureTests(unittest.TestCase):
    def test_map_sizes_and_origin(self):
        for tile in (16, 32, 40, 64):
            image = Image.new("RGB", (15 * tile + 12, 11 * tile + 20), "gray")
            image.paste("black", (5, 9, 5 + tile * 15, 9 + tile * 11))
            self.assertEqual(inspect_map(image, 5, 9, tile), (0, None))
            image.paste("gray", (5, 9, 5 + tile, 9 + tile))
            self.assertEqual(
                inspect_map(image, 5, 9, tile),
                (tile * tile, (5, 9, 5 + tile, 9 + tile)),
            )

    def test_single_blue_pixel_at_last_corner(self):
        image = Image.new("RGBA", (600, 440), "black")
        image.putpixel((599, 439), (0, 0, 1, 255))
        self.assertEqual(inspect_map(image, 0, 0, 40), (1, (599, 439, 600, 440)))

    def test_marker_check_keeps_corner_regressions_visible(self):
        image = Image.new("RGB", (600, 440))
        with self.assertRaises(ValueError):
            inspect_map(image, 0, 0, 40, player=True)
        image.paste((220, 40, 40), (292, 213, 307, 227))
        self.assertEqual(inspect_map(image, 0, 0, 40, player=True), (0, None))
        self.assertEqual(inspect_map(image, 0, 0, 40)[0], 210)
        image.paste("gray", (0, 0, 40, 40))
        self.assertEqual(inspect_map(image, 0, 0, 40, player=True), (1600, (0, 0, 40, 40)))
        image.putpixel((300, 220), (0, 0, 0))
        with self.assertRaises(ValueError):
            inspect_map(image, 0, 0, 40, player=True)

    def test_invalid_bounds_must_not_pass_by_padding_with_black(self):
        image = Image.new("RGB", (600, 440))
        for args in ((1, 0, 40), (0, 1, 40), (-1, 0, 40), (0, 0, 0)):
            with self.assertRaises(ValueError):
                inspect_map(image, *args)

"""Check the first-party lobby overlay against a minimal, independently built region."""

import json
import unittest

import maior_domus_lobby_surface as surface
import world_region_codec as codec

XY = ((33679, 32684), (33679, 32685), (33680, 32685), (33681, 32685))
PALETTE = [
    {
        "source_item_id": 53910,
        "key": "donor:crystalserver@00ce02a5:item/53910",
        "provisional": True,
    },
    *(
        {
            "source_item_id": item,
            "key": f"oteryn:item.tibia.i{item}",
            "provisional": False,
        }
        for item in (53882, 53874, 37000, 19946, 19955)
    ),
]


def region(return_x=33975):
    stacks = [
        [(0, 0, None), (2, 0, None), (3, 0, {"teleport": (return_x, 32636, 1)})],
        [(0, 0, None), (4, 0, None), (2, 0, None)],
        [(0, 0, None), (5, 0, None), (2, 0, None)],
        [(1, 0, None), (2, 0, None)],
    ]
    z, rx, ry = 15, 131, 127
    tiles = [(x, y, 0, 0, (), stack) for (x, y), stack in zip(XY, stacks, strict=True)]
    # A peer's unrelated tile in the same sector retains its full contents.
    tiles.append((33682, 32685, 0, 0, (), [(1, 0, {"text": "ordinary cell"})]))
    sx, sy = codec.sector_key(*XY[0])
    local = (sy - ry * codec.SECTORS_PER_SIDE) * codec.SECTORS_PER_SIDE
    local += sx - rx * codec.SECTORS_PER_SIDE
    return codec.encode_region(
        z, rx, ry, {local: codec.encode_sector_tiles(sx, sy, tiles)}
    )


def outputs(raw):
    source = {"files": [{"path": "pinned Crystal evidence", "sha256": "unchanged"}]}
    index = {
        "source": source,
        "palette": PALETTE,
        "regions": [{"path": surface.REGION, "sha256": surface.digest(raw)}],
    }
    summary = {
        "source": source,
        "bytes_on_disk": len(raw),
        "palette": {
            "families": {"item": {"occurrences": 100}},
            "provisional": {
                "occurrences": 10,
                "in_items_xml": {"occurrences": 4},
                "appearance_only": {"occurrences": 6},
            },
        },
    }
    return {
        surface.REGION: raw,
        surface.INDEX: surface.canonical(index),
        surface.SUMMARY: surface.canonical(summary),
    }


class MaiorDomusLobbySurfaceTest(unittest.TestCase):
    def test_exact_ground_replacement_and_idempotence(self):
        raw = region()
        generated = outputs(raw)
        surface.overlay_outputs(generated, declared=set())
        final = generated[surface.REGION]
        before = codec.decode_region(raw)[3][0][1]
        after = codec.decode_region(final)[3][0][1]
        for original, repaired in zip(before, after, strict=True):
            with self.subTest(cell=original[:2]):
                if original[:2] in XY[:3]:
                    self.assertEqual(original[:5], repaired[:5])
                    self.assertEqual(repaired[5], [(1, 0, None), *original[5][1:]])
                else:
                    self.assertEqual(original, repaired)
        index = json.loads(generated[surface.INDEX])
        summary = json.loads(generated[surface.SUMMARY])
        self.assertEqual(index["regions"][0]["sha256"], surface.digest(final))
        self.assertEqual(summary["bytes_on_disk"], len(final))
        self.assertEqual(index["source"], summary["source"])
        self.assertEqual(
            index["source"]["files"],
            json.loads(outputs(raw)[surface.INDEX])["source"]["files"],
        )
        self.assertEqual(index["source"][surface.PROVENANCE_KEY], surface.PROVENANCE)
        self.assertEqual(summary["palette"]["provisional"]["occurrences"], 7)
        self.assertEqual(
            summary["palette"]["provisional"]["appearance_only"]["occurrences"], 3
        )
        self.assertEqual(summary["palette"]["families"]["item"]["occurrences"], 103)
        once = generated.copy()
        surface.overlay_outputs(generated, declared=set())
        self.assertEqual(generated, once)

    def test_refuses_unexpected_portal_attribute_without_writing(self):
        generated = outputs(region(return_x=33976))
        unchanged = generated.copy()
        with self.assertRaisesRegex(ValueError, "lobby stack differs"):
            surface.overlay_outputs(generated, declared=set())
        self.assertEqual(generated, unchanged)


if __name__ == "__main__":
    unittest.main()

"""Focused terrain tests for the standalone #3631 authoring candidate."""

import hashlib
import json
import unittest

from banner_survey_room import (
    ENTRY,
    INDEX,
    INSPECT,
    LANDING,
    RETURN,
    RETURN_DESTINATION,
    ROOM,
    ROOT,
    SOURCE,
    SUMMARY,
    SURVEY_CALLBACKS,
    build_room,
    overlay_outputs,
    region_path,
    validate_topology,
)
from convert_world_base import world_otbm_totals
from convert_world_metadata import canonical
from world_region_codec import decode_region


class BannerSurveyRoomTest(unittest.TestCase):
    def test_candidate_round_trips_against_accepted_world(self):
        path, data = build_room(ROOT)
        self.assertEqual((ROOT / path).read_bytes(), data)
        z, _, _, sectors = decode_region(data)
        decoded = {
            (x, y, z): (flags, house, zones, stack)
            for _, tiles in sectors
            for x, y, flags, house, zones, stack in tiles
        }
        self.assertEqual(decoded.keys(), ROOM.keys())
        self.assertTrue(all(tile[:3] == (0, 0, ()) for tile in decoded.values()))
        self.assertEqual(len(decoded[LANDING][3]), 1)
        self.assertEqual(len(decoded[RETURN][3]), 2)
        self.assertTrue(
            all(
                depth == 0 and attrs is None
                for tile in decoded.values()
                for _, depth, attrs in tile[3]
            )
        )

    def test_landing_never_triggers_either_seam(self):
        self.assertNotIn(LANDING, {ENTRY, RETURN})
        self.assertNotIn(RETURN_DESTINATION, {ENTRY, RETURN})

    def test_walkable_return_is_rejected(self):
        room = {**ROOM, RETURN: "."}
        with self.assertRaisesRegex(ValueError, "return must be blocked"):
            validate_topology(room)

    def test_blocked_inspection_is_rejected(self):
        with self.assertRaisesRegex(
            ValueError, "inspection must use an existing walkable floor"
        ):
            validate_topology({**ROOM, INSPECT: "#"})

    def test_gap_in_perimeter_is_rejected(self):
        room = dict(ROOM)
        del room[next(cell for cell, mark in ROOM.items() if mark == "#")]
        with self.assertRaisesRegex(ValueError, "unenclosed"):
            validate_topology(room)

    def test_disconnected_landing_is_rejected(self):
        room = dict(ROOM)
        for cell in ROOM:
            if (
                cell[2] == LANDING[2]
                and sum(abs(cell[i] - LANDING[i]) for i in (0, 1)) == 1
            ):
                room[cell] = "#"
        with self.assertRaisesRegex(ValueError, "disconnected"):
            validate_topology(room)


class BannerSurveyOverlayTest(unittest.TestCase):
    def setUp(self):
        self.target = region_path(LANDING).as_posix()
        self.stag = region_path(ENTRY).as_posix()

    def base_outputs(self):
        # Reconstruct the converter's pre-overlay state from the resident capture.
        index = json.loads((ROOT / INDEX).read_bytes())
        capture = json.loads((ROOT / SUMMARY).read_bytes())
        raw = (ROOT / self.target).read_bytes()
        z, _, _, sectors = decode_region(raw)
        (row,) = [row for row in index["regions"] if row["path"] == self.target]
        index["regions"].remove(row)
        index["shards"].remove(self.target)
        for key, delta in {
            "regions": 1,
            "sectors": len(sectors),
            "tiles": row["tiles"],
            "items": row["items"],
        }.items():
            index["totals"][key] -= delta
        del index["source"][SOURCE]
        capture["source"] = index["source"]
        capture["totals"] = index["totals"].copy()
        capture["bytes_on_disk"] -= len(raw)
        capture["tiles_by_floor"][str(z)] -= row["tiles"]
        capture["palette"]["families"]["item"]["occurrences"] -= row["items"]
        return {INDEX: canonical(index), SUMMARY: canonical(capture)}

    def test_exact_projection_and_byte_identical_replay(self):
        raw_stag = (ROOT / self.stag).read_bytes()
        base = self.base_outputs()
        outputs = {**base, self.stag: raw_stag}
        overlay_outputs(outputs)
        self.assertEqual(set(outputs), {INDEX, SUMMARY, self.stag, self.target})
        self.assertEqual(outputs[self.stag], raw_stag)
        base_index, base_capture = (json.loads(base[path]) for path in (INDEX, SUMMARY))
        for path in (INDEX, SUMMARY, self.target):
            self.assertEqual(outputs[path], (ROOT / path).read_bytes())
        resident = {}
        overlay_outputs(resident)
        self.assertEqual(resident, {})
        index, capture = (json.loads(outputs[path]) for path in (INDEX, SUMMARY))
        rows = {row["path"]: row for row in index["regions"]}
        new = rows.pop(self.target)
        self.assertEqual(rows, {row["path"]: row for row in base_index["regions"]})
        self.assertEqual(
            new["sha256"], hashlib.sha256(outputs[self.target]).hexdigest()
        )
        self.assertEqual(index["palette"], base_index["palette"])
        z, _, _, sectors = decode_region(outputs[self.target])
        tiles = [tile for _, sector in sectors for tile in sector]
        items = sum(len(tile[5]) for tile in tiles)
        self.assertEqual({(*tile[:2], z) for tile in tiles}, ROOM.keys())
        self.assertEqual((new["items"], new["tiles"]), (items, len(tiles)))
        self.assertEqual(index["totals"], capture["totals"])
        self.assertEqual(
            world_otbm_totals(index["totals"], capture),
            world_otbm_totals(base_index["totals"], base_capture),
        )
        delta = {
            "regions": 1,
            "sectors": len(sectors),
            "tiles": len(tiles),
            "items": items,
        }
        for key, count in delta.items():
            self.assertEqual(index["totals"][key] - base_index["totals"][key], count)
        self.assertEqual(
            capture["bytes_on_disk"] - base_capture["bytes_on_disk"],
            len(outputs[self.target]),
        )
        self.assertEqual(
            capture["tiles_by_floor"][str(z)] - base_capture["tiles_by_floor"][str(z)],
            len(tiles),
        )
        self.assertEqual(
            capture["palette"]["families"]["item"]["occurrences"]
            - base_capture["palette"]["families"]["item"]["occurrences"],
            items,
        )
        self.assertEqual(capture["source"][SOURCE], index["source"][SOURCE])
        before = outputs.copy()
        overlay_outputs(outputs)
        self.assertEqual(outputs, before)

    def raw_converter_outputs(self):
        outputs = self.base_outputs()
        index = json.loads(outputs[INDEX])
        del index["authored_props"]
        outputs[INDEX] = canonical(index)
        return outputs

    def test_raw_converter_index_without_authored_props(self):
        outputs = self.raw_converter_outputs()
        overlay_outputs(outputs)
        self.assertEqual(outputs[self.target], (ROOT / self.target).read_bytes())
        installed = json.loads((ROOT / INDEX).read_bytes())
        del installed["authored_props"]
        self.assertEqual(outputs[INDEX], canonical(installed))

    def test_raw_converter_reserves_questpc7_props(self):
        outputs = self.raw_converter_outputs()
        x, y, z = LANDING
        outputs["content/world/placements/authored-questpc7.json"] = canonical(
            {"props": [{"position": {"x": x, "y": y, "floor": -z}}]}
        )
        self.assert_refusal(outputs, "reserved cells.*authored-questpc7")

    def test_malformed_authored_props_is_rejected(self):
        for props in (None, [{}]):
            with self.subTest(props=props):
                outputs = self.base_outputs()
                index = json.loads(outputs[INDEX])
                index["authored_props"] = props
                outputs[INDEX] = canonical(index)
                self.assert_refusal(outputs, "invalid authored_props")

    def test_unowned_candidate_region_even_with_matching_bytes_is_rejected(self):
        _, raw = build_room()
        self.assert_refusal(
            {**self.base_outputs(), self.target: raw}, "unowned candidate survey region"
        )

    def test_changed_stag_bytes_are_rejected(self):
        self.assert_refusal({self.stag: b"replaced"}, "Stag region bytes")

    def test_external_owner_binding_is_rejected(self):
        x, y, z = LANDING
        for path in (
            "content/quests/native-world-callback-bindings.json",
            "content/quests/native-scene-callbacks.json",
            "content/quests/shared-access-callbacks.json",
            "content/quests/shared-outfit-callbacks.json",
            "content/quests/questpc7-world-callbacks.json",
            "content/quests/world-callbacks.json",
        ):
            for binding in (
                {"selector": {"position": {"x": x, "y": y, "floor": -z}}},
                {"sources": [self.target]},
            ):
                with self.subTest(path=path, binding=binding):
                    self.assert_refusal(
                        {path: json.dumps(binding).encode()},
                        "reserved cells|external region binding",
                    )

    def test_only_the_owned_inspection_selector_may_use_the_survey_floor(self):
        manifest = json.loads((ROOT / SURVEY_CALLBACKS).read_bytes())
        overlay_outputs({SURVEY_CALLBACKS: canonical(manifest)})
        (callback,) = manifest["callbacks"]
        position = callback["selector"]["position"]
        self.assertEqual((position["x"], position["y"], -position["floor"]), INSPECT)
        for changes in (
            {"key": "other/inspect"},
            {"trigger": "use"},
            {"teleport": position},
        ):
            with self.subTest(changes=changes):
                self.assert_refusal(
                    {
                        SURVEY_CALLBACKS: canonical(
                            {"callbacks": [{**callback, **changes}]}
                        )
                    },
                    "reserved cells.*windward-survey",
                )

    def test_installed_region_drift_is_rejected(self):
        outputs = {self.target: (ROOT / self.target).read_bytes() + b"drift"}
        self.assert_refusal(outputs, "installed survey region drift")

    def test_capture_drift_is_rejected_on_replay(self):
        outputs = {}
        capture = json.loads((ROOT / SUMMARY).read_bytes())
        capture["bytes_on_disk"] -= 1
        outputs[SUMMARY] = json.dumps(capture).encode()
        self.assert_refusal(outputs, "capture accounting drift")

    def assert_refusal(self, outputs, message):
        prior = outputs.copy()
        with self.assertRaisesRegex(ValueError, message):
            overlay_outputs(outputs)
        self.assertEqual(outputs, prior)


if __name__ == "__main__":
    unittest.main()

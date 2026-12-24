"""Tests for convert_spawns.py: the canonical spawn family is the pinned CrystalServer file minus
the held groups (SPAWN-ADMIT-1)."""

import hashlib
import json
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import convert_spawns as cs


class ConvertSpawnsTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = cs.convert(cs.XML.read_bytes())
        cls.index = json.loads(cls.files["index.json"])
        cls.records = [
            r
            for name, text in sorted(cls.files.items())
            if name.startswith("spawns-")
            for r in json.loads(text)["records"]
        ]
        cls.held = json.loads(cs.HELD.read_text())["records"]

    def test_counts(self):
        # Includes Crystal 201189f8 Koshei from world-monster.xml:155927–155929.
        weighted = json.loads(self.files[cs.WEIGHTED_SHARD])["records"]
        released = json.loads(self.files[cs.HELD_FIXED_SHARD])["records"]
        warrens = json.loads(self.files[cs.WARRENS_SHARD])["records"]
        quarry = json.loads(self.files[cs.QUARRY_SHARD])["records"]
        # Marapur wedding (1 source, 1 point), q115 spectral scum (1, 5) and Crystal
        # a9d2094 Yalahar Cemetery (2, 2) are authored shards.
        wedding = json.loads(self.files[cs.MARAPUR_WEDDING_SHARD])["records"]
        scum = json.loads(self.files["spawns-q115-spectral-scum.json"])["records"]
        yalahar = json.loads(self.files[cs.YALAHAR_SHARD])["records"]
        supplemental = weighted + released + warrens + quarry + wedding + scum + yalahar
        self.assertEqual(len(self.records) - len(supplemental), 55092)
        self.assertEqual(
            sum(len(r["declaration"]["points"]) for r in self.records)
            - sum(len(r["declaration"]["points"]) for r in supplemental),
            88494,
        )
        self.assertEqual(len(self.records), 55145)
        self.assertEqual(self.index["point_count"], 88904)
        self.assertEqual(self.index["record_count"], len(self.records))
        self.assertEqual(
            self.index["point_count"],
            sum(len(r["declaration"]["points"]) for r in self.records)
        )

    def test_original_drift_watch_warrens_have_two_fixed_rat_spawns(self):
        shard = "spawns-drift-watch-warrens.json"
        packet = cs.ROOT / "tools/world-bundle-compiler/drift-watch-warrens-spawns.json"
        records = json.loads(self.files[shard])["records"]
        self.assertIn(f"content/world/spawns/{shard}", self.index["shards"])
        self.assertIn(
            {
                "path": packet.relative_to(cs.ROOT).as_posix(),
                "sha256": hashlib.sha256(packet.read_bytes()).hexdigest(),
                "record_count": 2,
            },
            self.index["additional_sources"],
        )
        self.assertEqual(len(records), 2)
        for record, (x, y, floor) in zip(
            records, [(32523, 31026, 8), (32519, 31029, 9)], strict=True
        ):
            declaration = record["declaration"]
            cell = {"x": x, "y": y, "floor": floor}
            self.assertEqual(declaration["centre"], cell)
            self.assertEqual(declaration["provenance"]["kind"], "ORIGINAL_OTERYN")
            self.assertEqual(
                declaration["points"],
                [{
                    "cell": cell,
                    "creature": "oteryn:creature.rat",
                    "direction": "north",
                    "respawn_ms": 90000,
                }],
            )

    def test_original_warrens_reject_unknown_creatures_and_overlapping_cells(self):
        packet = json.loads(cs.WARRENS.read_bytes())
        known = {packet["creature"]}
        with self.assertRaisesRegex(ValueError, "invalid Drift Watch"):
            cs.warrens_spawns(packet, set(), [])
        with self.assertRaisesRegex(ValueError, "overlapping Drift Watch"):
            cs.warrens_spawns(packet, known, cs.warrens_spawns(packet, known, []))

    def test_original_quarry_survey_emits_a_separate_fixed_rat_shard(self):
        shard = "spawns-quarry-survey.json"
        packet = cs.ROOT / "tools/world-bundle-compiler/quarry-survey-spawns.json"
        records = json.loads(self.files[shard])["records"]
        source = json.loads(packet.read_bytes())
        self.assertIn(f"content/world/spawns/{shard}", self.index["shards"])
        self.assertIn(
            {
                "path": packet.relative_to(cs.ROOT).as_posix(),
                "sha256": hashlib.sha256(packet.read_bytes()).hexdigest(),
                "record_count": len(source["cells"]),
            },
            self.index["additional_sources"],
        )
        self.assertEqual(len(records), 2)
        reserved = {(32516, 31028, 10), (32516, 31030, 10), (32525, 31025, 10)}
        occupancy = Counter(
            (cell["x"], cell["y"], cell["floor"])
            for record in self.records
            for point in record["declaration"]["points"]
            for cell in (point["cell"],)
        )
        for record, (x, y, floor) in zip(records, source["cells"], strict=True):
            declaration = record["declaration"]
            cell = {"x": x, "y": y, "floor": floor}
            self.assertNotIn((x, y, floor), reserved)
            self.assertEqual(occupancy[x, y, floor], 1)
            self.assertEqual(declaration["centre"], cell)
            self.assertEqual(
                declaration["identity"]["key"],
                f"oteryn:spawn.quarry_survey.x{x}_y{y}_z{floor}",
            )
            self.assertEqual(declaration["provenance"], {
                "kind": "ORIGINAL_OTERYN",
                "path": packet.relative_to(cs.ROOT).as_posix(),
            })
            self.assertEqual(declaration["points"], [{
                "cell": cell,
                "creature": "oteryn:creature.rat",
                "direction": "west",
                "respawn_ms": source["respawn_ms"],
            }])

    def test_quarry_rejects_existing_spawn_cells_and_source_keys(self):
        source = json.loads(cs.QUARRY.read_bytes())
        known = {source["creature"]}
        existing = cs.original_fixed_spawns(source, known, [], "quarry_survey", cs.QUARRY)
        elsewhere = {"x": 1, "y": 1, "floor": 10}
        for change in (
            {"identity": {"key": "oteryn:spawn.other"}},
            {"points": [{"cell": elsewhere}]},
        ):
            with self.subTest(change=change):
                conflict = {"declaration": existing[0]["declaration"] | change}
                with self.assertRaisesRegex(ValueError, "overlapping Quarry Survey"):
                    cs.original_fixed_spawns(
                        source, known, [conflict], "quarry_survey", cs.QUARRY
                    )

    def test_crystal_revision_delta_accounts_for_every_exact_source_point(self):
        capture = cs.crystal_capture()
        delta = json.loads(self.files[cs.DELTA_SHARD])["records"]
        unsupported = json.loads(self.files["unsupported-crystal-201189f8.json"])[
            "records"
        ]
        self.assertEqual(len(delta), 386)
        self.assertEqual(len(unsupported), 26)

        def key(source, creature, cell, direction, ms):
            return source, creature, cell["x"], cell["y"], cell["floor"], direction, ms

        observed = Counter(
            key(
                record["declaration"]["identity"]["key"],
                point["creature"],
                point["cell"],
                point["direction"],
                point.get("respawn_ms")
                or point["boss_policy"]["respawn"]["min_s"] * 1000,
            )
            for record in delta
            for point in record["declaration"]["points"]
        )
        observed.update(
            key(
                row["source"],
                row["point"]["creature"],
                row["point"]["cell"],
                row["point"]["direction"],
                row["point"]["respawn_ms"],
            )
            for row in unsupported
        )
        expected = Counter(
            key(
                f"oteryn:spawn.crystal_201189f8.g{group['group']:05d}",
                "oteryn:creature." + cs.slug(point["name"]),
                dict(zip(("x", "y", "floor"), point["cell"], strict=True)),
                cs.DIRECTIONS[str(point["direction"])],
                point["respawn_s"] * 1000,
            )
            for group in capture["groups"]
            for point in group["points"]
        )
        self.assertEqual(observed, expected)
        self.assertEqual(
            Counter(row["reason"] for row in unsupported),
            {"unsupported-source-behavior": 26},
        )

    def test_provenance_is_crystalserver(self):
        self.assertEqual(
            self.index["source"]["source_key"], "oteryn:source.crystalserver"
        )
        self.assertEqual(
            self.index["source"]["revision"], "00ce02a57ca5a12e48f32a3476e37471167e4c3f"
        )
        self.assertEqual(self.index["coordinate_frame"], "global-target-2026-09-27")

    def test_only_reviewed_fixed_groups_reuse_held_source_keys(self):
        self.assertEqual(len(self.held), 25)
        self.assertEqual(sum(h["point_count"] for h in self.held), 417)
        released = json.loads(self.files[cs.HELD_FIXED_SHARD])["records"]
        released_keys = {r["declaration"]["identity"]["key"] for r in released}
        self.assertEqual(len(released_keys), 24)
        self.assertEqual(sum(len(r["declaration"]["points"]) for r in released), 321)
        keys = {r["declaration"]["identity"]["key"] for r in self.records}
        self.assertEqual(keys & {h["key"] for h in self.held}, released_keys - {
            "oteryn:spawn.x33801_y31548_z8.fixed_boss",
        })

    def test_weighted_shard_releases_only_audited_alternatives(self):
        weighted = json.loads(self.files[cs.WEIGHTED_SHARD])["records"]
        expected = {
            group["key"] + ".weighted": group
            for group in self.held
            if "SAME_CELL_SELECTION_REQUIRES_OWNING_CONTRACT" in group["reasons"]
        }
        self.assertEqual(len(weighted), 21)
        self.assertEqual(sum(len(r["declaration"]["points"]) for r in weighted), 77)
        self.assertEqual({r["declaration"]["identity"]["key"] for r in weighted}, expected.keys())
        remaining = {
            group["key"]: group["raw_points"]
            for group in json.loads(self.files["held-groups.json"])["records"]
        }
        weighted_cells = set()
        for record in weighted:
            declaration = record["declaration"]
            held = expected[declaration["identity"]["key"]]
            rows = cs.weighted_rows(held["raw_points"])
            self.assertTrue(all(row not in remaining.get(held["key"], []) for row in rows))
            self.assertEqual(len(declaration["points"]), len(rows))
            centre = held["raw_attributes"]
            choices = Counter()
            for point, row in zip(declaration["points"], rows, strict=True):
                cell = point["cell"]
                choices[cell["x"], cell["y"], cell["floor"]] += 1
                self.assertEqual(cell, {
                    "x": int(centre["centerx"]) + int(row["x"]),
                    "y": int(centre["centery"]) + int(row["y"]),
                    "floor": int(row["z"]),
                })
                self.assertEqual(point["direction"], cs.DIRECTIONS[row.get("direction")])
                self.assertEqual(point["weight"], int(row.get("weight", 1)))
                self.assertEqual(point["respawn_ms"], 1000 * int(row["spawntime"]))
                self.assertEqual(point["creature"], "oteryn:creature." + cs.slug(row["name"]))
            self.assertTrue(all(count >= 2 for count in choices.values()))
            self.assertTrue(weighted_cells.isdisjoint(choices))
            weighted_cells.update(choices)
        for record in self.records:
            declaration = record["declaration"]
            if declaration["identity"]["key"] in expected:
                continue
            for point in declaration["points"]:
                cell = point["cell"]
                self.assertNotIn((cell["x"], cell["y"], cell["floor"]), weighted_cells)

    def test_held_input_is_pinned_and_recorded(self):
        donor_path = cs.HELD.relative_to(cs.ROOT).as_posix()
        (donor,) = (
            source for source in self.index["additional_sources"]
            if source["path"] == donor_path
        )
        self.assertEqual(donor["sha256"], cs.HELD_SHA256)
        self.assertEqual(donor["record_count"], 25)
        hold_index = self.index["held_groups"]
        hold_text = self.files[Path(hold_index["path"]).name]
        remaining = json.loads(hold_text)["records"]
        self.assertEqual(hold_index["sha256"], hashlib.sha256(hold_text.encode()).hexdigest())
        # Train 8 removes the released weighted points from the held residual.
        self.assertEqual(hold_index["group_count"], 9)
        self.assertEqual(hold_index["point_count"], 19)
        self.assertEqual(len(remaining), 9)
        self.assertEqual(sum(len(group["raw_points"]) for group in remaining), 19)

    def test_canonical_tree_is_the_conversion(self):
        have = {p.name: p.read_text() for p in cs.OUT.glob("*.json")}
        self.assertEqual(have, self.files)

    def test_boss_spawn1_sources_are_provenance_bound_and_have_one_policy(self):
        bosses = json.loads(cs.BOSSES.read_bytes())["records"]
        self.assertEqual(len(bosses), 10)
        for record in bosses:
            declaration = record["declaration"]
            self.assertEqual(declaration["provenance"]["kind"], "canary-pin")
            self.assertEqual(
                declaration["provenance"]["commit"],
                "47dfd51f45280a59a1d3e50ba7edd573d7234446",
            )
            for point in declaration["points"]:
                self.assertEqual(len(point["boss_policy"]), 1)
                self.assertNotIn("respawn_ms", point)
        self.assertEqual(self.index["additional_sources"][0]["record_count"], 10)
        held = json.loads(self.files["held-bosses.json"])["records"]
        # Admitted Crystal 201189f8 Koshei from world-monster.xml:155927–155929.
        self.assertEqual(len(held), 17)
        self.assertEqual(self.index["held_bosses"]["point_count"], 17)
        self.assertTrue(all("boss_policy" not in row["point"] for row in held))

    def test_renegade_orc_has_the_source_fixed_spawn_and_respawn(self):
        points = [
            point
            for record in self.records
            for point in record["declaration"]["points"]
            if point["creature"] == "oteryn:creature.renegade_orc"
        ]
        self.assertEqual(len(points), 1)
        self.assertEqual(points[0]["cell"], {"floor": 7, "x": 33059, "y": 31299})
        self.assertEqual(
            points[0]["boss_policy"], {"respawn": {"min_s": 90, "max_s": 90}}
        )
        self.assertNotIn("respawn_ms", points[0])

    def test_enusat_resolves_its_source_hold_as_a_fixed_boss(self):
        held = next(
            row for row in self.held
            if row["reasons"] == ["UNBOUND_CREATURE:Enusat the Onyx Wing"]
        )
        points = [
            (record["declaration"]["identity"]["key"], point)
            for record in self.records
            for point in record["declaration"]["points"]
            if point["creature"] == "oteryn:creature.enusat_the_onyx_wing"
        ]
        self.assertEqual(len(points), 1)
        key, point = points[0]
        self.assertEqual(key, f"{held['key']}.fixed_boss")
        self.assertEqual(point["cell"], {
            axis: int(held["raw_attributes"][attribute])
            for axis, attribute in (("floor", "centerz"), ("x", "centerx"), ("y", "centery"))
        })
        seconds = int(held["raw_points"][0]["spawntime"])
        self.assertEqual(point["boss_policy"], {"respawn": {"min_s": seconds, "max_s": seconds}})
        self.assertNotIn("respawn_ms", point)

    def test_public_pharaohs_retain_their_exact_spawn_and_respawn(self):
        points = [
            point
            for record in self.records
            for point in record["declaration"]["points"]
            if point["creature"] in cs.PHARAOHS
        ]
        self.assertEqual(len(points), 7)
        for point in points:
            x, y, z, _ = cs.FIXED_PUBLIC_BOSSES[point["creature"]]
            self.assertEqual(point["cell"], {"floor": z, "x": x, "y": y})
            self.assertEqual(
                point["boss_policy"], {"respawn": {"min_s": 90, "max_s": 90}}
            )
            self.assertNotIn("respawn_ms", point)

    def test_frontier_mine_leader_is_a_public_respawn(self):
        points = [
            point
            for record in self.records
            for point in record["declaration"]["points"]
            if point["creature"] == cs.FRONTIER_MINE_LEADER
        ]
        self.assertEqual(
            points,
            [
                {
                    "cell": {"floor": 15, "x": 33072, "y": 31434},
                    "creature": cs.FRONTIER_MINE_LEADER,
                    "direction": "north",
                    "boss_policy": {"respawn": {"min_s": 90, "max_s": 90}},
                }
            ],
        )

    def test_other_hash_fails_closed(self):
        with self.assertRaises(SystemExit):
            cs.convert(b"<monsters/>")

    def test_held_world_bosses_are_scheduled_except_encounter_bound(self):
        held = json.loads(self.files["held-bosses.json"])["records"]
        self.assertTrue(all(row["reason"] == "encounter-bound" for row in held))
        scheduled = [
            r["declaration"]
            for r in self.records
            if r["declaration"].get("provenance", {}).get("kind")
            == "CHOSEN_OTERYN_APPROXIMATION"
        ]
        self.assertTrue(scheduled)
        for declaration in scheduled:
            for point in declaration["points"]:
                self.assertEqual(
                    point["boss_policy"],
                    {"at_reset": {"chance": {"numerator": 1, "denominator": 50}}},
                )
        self.assertTrue(
            any(row["point"]["creature"] == "oteryn:creature.gaffir" for row in held)
        )

    def test_world_boss_chance_comes_from_per_boss_configuration(self):
        configured = json.loads(cs.BOSS_CHANCES.read_text())
        configured["bosses"]["oteryn:creature.heoni"]["at_reset"]["chance"][
            "numerator"
        ] = 0
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "chances.json"
            path.write_text(json.dumps(configured))
            with patch.object(cs, "BOSS_CHANCES", path):
                files = cs.convert(cs.XML.read_bytes())
        points = [
            point
            for name, text in files.items()
            if name.startswith("spawns-")
            for row in json.loads(text)["records"]
            for point in row["declaration"]["points"]
            if point["creature"] == "oteryn:creature.heoni"
        ]
        self.assertEqual(len(points), 1)
        self.assertEqual(
            points[0]["boss_policy"]["at_reset"]["chance"],
            {"numerator": 0, "denominator": 50},
        )


if __name__ == "__main__":
    unittest.main()

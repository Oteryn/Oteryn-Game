"""Check the generated acquisition rows against the source catalogues."""

import json
import unittest

import s06_population as audit


class CosmeticPopulation(unittest.TestCase):
    def test_task_board_routes_match_pre_move_manifest(self):
        def task_board_routes(rows):
            return [
                (row["kind"], row["name"], row.get("addon"), route)
                for row in rows
                if isinstance(row["oteryn"], list)
                for route in row["oteryn"]
                if route["kind"] == "task_board"
            ]

        expected = task_board_routes(audit.read(audit.OUTPUT)["rows"])
        self.assertTrue(expected)
        self.assertEqual(task_board_routes(audit.generate()["rows"]), expected)

    def test_manifest_matches_the_captured_catalogues_and_live_bindings(self):
        manifest = audit.OUTPUT.read_text(encoding="utf-8")
        self.assertEqual(manifest, audit.render())
        rows = json.loads(manifest)["rows"]
        by_slot = {(row["kind"], row["name"], row.get("addon")): row for row in rows}
        self.assertEqual(len(by_slot), len(rows))
        snapshot = audit.read(audit.SNAPSHOT)
        for page, title in snapshot["Montarias"]:
            self.assertIn(
                f"https://tibiawiki.com.br/?curid={page}",
                by_slot["mount", title, None]["reference"],
            )
        for page, title in snapshot["Outfits"]:
            for kind, addon in (("outfit", None), ("addon", 1), ("addon", 2)):
                self.assertIn(
                    f"https://tibiawiki.com.br/?curid={page}",
                    by_slot[kind, title, addon]["reference"],
                )

        for kind, name, addon, expected in (
            ("outfit", "Citizen Outfits", None, "starter"),
            ("addon", "Ceremonial Garb Outfits", 2, "store"),
            ("addon", "Wayfarer Outfits", 1, "npc"),
            ("mount", "Widow Queen", None, "taming"),
            ("mount", "Antelope", None, "task_board"),
        ):
            self.assertIn(
                expected,
                {route["kind"] for route in by_slot[kind, name, addon]["oteryn"]},
            )
        for kind, archived in audit.read(audit.FANDOM).items():
            references = {
                url for row in rows if row["kind"] == kind for url in row["reference"]
            }
            for page in archived:
                self.assertIn(
                    f"https://tibia.fandom.com/?curid={page['page']}", references
                )

        self.assertEqual(
            by_slot["outfit", "Gamemaster Outfits", None]["oteryn"], "MISSING"
        )
        self.assertEqual(
            by_slot["addon", "Retro Citizen Outfits", 1]["reference_availability"],
            "UNAVAILABLE",
        )
        self.assertEqual(
            by_slot["addon", "Retro Citizen Outfits", 1]["status"], "UNAVAILABLE"
        )
        self.assertEqual(
            by_slot["addon", "Ceremonial Garb Outfits", 2]["status"], "STORE"
        )
        self.assertEqual(
            by_slot["outfit", "Recruiter Outfits", None]["status"], "STORE"
        )
        self.assertEqual(by_slot["addon", "Monk Outfits", 1]["status"], "UNAVAILABLE")
        for colour in ("Bright", "Cold", "Dark"):
            sleigh = by_slot["mount", f"{colour} Percht Sleigh", None]
            self.assertEqual(sleigh["status"], "GAME")
            self.assertEqual(
                sleigh["oteryn"][0]["key"],
                f"oteryn:quest-reward/frosty-{colour.lower()}-sleigh",
            )
        stampor = by_slot["mount", "Stampor (Mount)", None]
        self.assertIn("[[Chondur]]", stampor["global_acquisition"]["taming_method"])
        self.assertEqual(stampor["status"], "GAME")
        self.assertEqual(
            stampor["oteryn"][0]["key"], "oteryn:quest-reward/chondur-stampor"
        )
        rift = by_slot["mount", "Rift Runner", None]
        self.assertEqual(rift["status"], "GAME")
        self.assertEqual(
            rift["oteryn"][0]["key"], "oteryn:quest-reward/ferumbras-rift-runner"
        )
        gloothomotive = by_slot["mount", "Gloothomotive", None]
        self.assertTrue(
            any(route["kind"] == "construction" for route in gloothomotive["oteryn"])
        )

        for row in rows:
            if isinstance(row["oteryn"], list):
                self.assertTrue(row["oteryn"])
                for route in row["oteryn"]:
                    self.assertTrue((audit.ROOT / route["file"]).is_file(), route)

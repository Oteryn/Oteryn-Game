"""Exercise the CLI against committed content, including a dirty working tree."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().with_name("content_diff.py")


class ContentDiffTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.git("init", "-q")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True)

    def write(self, path, data):
        target = self.root / "content" / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(json.dumps(data), encoding="utf-8")

    def commit(self):
        self.git("add", "content")
        self.git(
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
            "commit",
            "-qm",
            "snapshot",
        )

    def diff(self, *args):
        return subprocess.check_output(
            [sys.executable, SCRIPT, *args], cwd=self.root, text=True
        )

    def test_identity_across_shards_and_revisions(self):
        def item(key, value):
            return {"definition": {"identity": {"key": key}, "materializable": value}}

        first = "items/definitions/items-000.json"
        second = "items/definitions/items-001.json"
        self.write(
            first, {"records": [item("a", False), item("b", True), item("c", True)]}
        )
        self.commit()
        (self.root / "content" / first).unlink()
        self.write(
            second,
            {
                "records": [
                    item("z", True),
                    item("c", True),
                    item("a", True),
                    item("d", True),
                ]
            },
        )
        self.commit()
        self.write(second, {})
        result = json.loads(self.diff("HEAD~", "--kind", "items", "--json"))
        self.assertEqual(
            result,
            {
                "items": {
                    "added": ["d", "z"],
                    "removed": ["b"],
                    "changed": {
                        "a": {"definition.materializable": {"old": False, "new": True}}
                    },
                }
            },
        )
        limited = self.diff("HEAD~", "HEAD", "--limit", "1", "--kind", "items")
        self.assertIn("+ d", limited)
        self.assertNotIn("+ z", limited)
        self.assertIn("false -> true", limited)
        self.assertEqual(
            self.diff("HEAD", "HEAD~", "--json"), self.diff("HEAD", "HEAD~", "--json")
        )
        self.assertEqual(
            json.loads(self.diff("HEAD", "HEAD~", "--json"))["items"]["removed"],
            ["d", "z"],
        )
        self.assertEqual(json.loads((self.root / "content" / second).read_text()), {})

    def test_catalogues_and_nested_changes(self):
        for value in [1, 2]:

            def record(key, value=value):
                return {"identity": {"key": key}, "value": value}

            for kind in ["creatures", "quests"]:
                self.write(
                    f"{kind}/definitions/{kind}-0.json",
                    {"records": [{"definition": record(kind)}]},
                )
            self.write(
                "loot/loot-0.json", {"records": [{"definition": record("loot")}]}
            )
            self.write(
                "abilities/definitions/player-spells.json",
                {"bundles": [{"bundle": {"spell": record("spells")}}]},
            )
            for path, key in [
                ("dialogues/definitions/dialogues", "npc-dialogue"),
                ("services/trade/trade", "npc-shops"),
                ("world/spawns/spawns", "spawns"),
            ]:
                self.write(
                    path + "-0.json", {"records": [{"declaration": record(key)}]}
                )
            self.write(
                "quests/world-callbacks/test.json",
                {"callbacks": [{"key": "callbacks", "actions": [{"count": value}]}]},
            )
            self.write(
                "world/areas/regions/areas-0.json", {"areas": [record("map-regions")]}
            )
            self.commit()
        report = json.loads(self.diff("HEAD~", "--json"))
        self.assertEqual(len(report), 10)
        for kind, group in report.items():
            if kind != "items":
                self.assertEqual(list(group["changed"]), [kind])
        self.assertEqual(
            report["callbacks"]["changed"]["callbacks"]["actions[0].count"],
            {"old": 1, "new": 2},
        )

    def test_region_blob_and_missing_fields(self):
        path = "world/placements/region-z00-x005-y012.b3"
        for version in (1, 2):
            self.write(
                "world/placements/index.json",
                {"regions": [{"path": "content/" + path, "tiles": version}]},
            )
            (self.root / "content" / path).write_bytes(bytes([version]))
            fields = {"greet": None} if version == 1 else {"reply": None}
            self.write(
                "dialogues/quest-rules/example.json",
                {"rules": [{"key": "talk", **fields}]},
            )
            self.commit()
        report = json.loads(
            self.diff(
                "HEAD~", "--json", "--kind", "map-regions", "--kind", "npc-dialogue"
            )
        )
        region = report["map-regions"]["changed"]["content/" + path]
        self.assertEqual(region["tiles"], {"old": 1, "new": 2})
        self.assertNotEqual(region["blob"]["old"], region["blob"]["new"])
        self.assertEqual(
            report["npc-dialogue"]["changed"]["talk"],
            {"greet": {"old": None}, "reply": {"new": None}},
        )


if __name__ == "__main__":
    unittest.main()

"""Check Store mount identity and the two non-Store outfit sources."""

import hashlib
import unittest

import s06_population as audit


class StoreGoods(unittest.TestCase):
    def test_djinntaur_matches_the_archived_store_mount_and_client(self):
        authoring = audit.read(audit.AUTHORING)
        document = authoring["document"]
        (mount,) = [
            row
            for row in document["mounts"]
            if row["key"] == "oteryn:content.mount.djinntaur"
        ]
        (page,) = [
            row
            for row in audit.read(audit.FANDOM)["mount"]
            if row["title"] == "Djinntaur"
        ]
        self.assertEqual([mount["look"]["id"]], page["looks"])
        client = audit.ROOT / "imports/cipsoft-appearances/outfits"
        manifest = audit.read(client / "manifest.json")
        self.assertEqual(manifest["client_version"], authoring["client_version"])
        (record,) = [
            row
            for shard in manifest["files"]
            for row in audit.read(client / shard["path"])["records"]
            if row["source_id"] == mount["look"]["id"]
        ]
        self.assertEqual(
            mount["look"]["source_record_sha256"], record["source_record_sha256"]
        )
        self.assertEqual(
            mount["speed_bonus"], authoring["profile"]["mount_speed_bonus"]
        )
        self.assertFalse(mount["premium"])
        self.assertEqual(
            mount["source"]["reference"],
            f"https://tibia.fandom.com/?curid={page['page']}",
        )
        self.assertEqual(mount["source"]["revision"], page["revised"])

    def test_unlock_citations_resolve_to_the_confirmed_acquisitions(self):
        document = audit.read(audit.AUTHORING)["document"]
        outfits = {row["key"]: row for row in document["outfits"]}
        for slug, method in (
            ("dragon_slayer", "QUEST_STAGE"),
            ("lion_of_war", "TIBIADROME_NPC"),
        ):
            (source,) = outfits[f"oteryn:outfit.{slug}"]["unlock_sources"]
            path, pointer = source["reference"].split("#/records/")
            index, field = pointer.split("/", 1)
            self.assertEqual(field, "facts/base_acquisition")
            self.assertEqual(
                source["sha256"],
                hashlib.sha256((audit.ROOT / path).read_bytes()).hexdigest(),
            )
            record = audit.read(path)["records"][int(index)]
            acquisition = record["facts"]["base_acquisition"]
            self.assertEqual(source["revision"], acquisition["sources"][0]["source"])
            self.assertEqual(record["key"], f"oteryn:content.outfit.{slug}_outfits")
            self.assertEqual(acquisition["value"]["method"], method)

    def test_non_store_sources_cover_the_base_and_both_addons(self):
        rows = audit.generate()["rows"]
        for name in ("Dragon Slayer Outfits", "Lion of War Outfits"):
            parts = [row for row in rows if row["name"] == name]
            self.assertEqual({row.get("addon") for row in parts}, {None, 1, 2})
            for row in parts:
                with self.subTest(name=name, addon=row.get("addon")):
                    self.assertIn(row["status"], {"GAME", "UNIMPLEMENTED"})
                    if isinstance(row["oteryn"], list):
                        self.assertNotIn(
                            "store", {route["kind"] for route in row["oteryn"]}
                        )
                    source = row["global_acquisition"]
                    if name == "Lion of War Outfits":
                        self.assertEqual(
                            source["currency"], "[[Tibiadrome|Drome Points]]"
                        )
                        self.assertEqual(source["fulloutfitprice"], "12,500")
                    else:
                        self.assertIn(
                            "Dragon Slayer Outfits Quest",
                            source["addons" if row.get("addon") else "outfit"],
                        )

from __future__ import annotations

import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from producer import (
    KNOWN_CAPABILITIES,
    PUBLIC_VIEW_PROFILE,
    CatalogValidationError,
    build_snapshot,
    verify_snapshot,
)
from test_producer import valid_source


class TaxonomyTests(unittest.TestCase):
    def test_proposed_area_revision_is_not_enabled_in_v1(self) -> None:
        source = valid_source()
        source["capability_manifest"].append({"capability_id": "area", "support": "unsupported"})
        source["completeness_manifest"].append({"capability_id": "area", "state": "unknown"})
        with self.assertRaisesRegex(CatalogValidationError, "unknown v1 capability"):
            build_snapshot(source)
        snapshot = build_snapshot(valid_source())
        snapshot["schema_version"] = "1.1.0"
        with self.assertRaisesRegex(CatalogValidationError, "unsupported schema_version"):
            verify_snapshot(snapshot)

    def test_unknown_v1_capability_is_rejected(self) -> None:
        source = valid_source()
        source["capability_manifest"].append(
            {"capability_id": "made_up", "support": "supported"}
        )
        source["completeness_manifest"].append(
            {"capability_id": "made_up", "state": "complete"}
        )
        with self.assertRaisesRegex(CatalogValidationError, "unknown v1 capability"):
            build_snapshot(source)

    @staticmethod
    def town_source() -> dict:
        source = valid_source()
        source.update(
            authority_epoch="testing-1",
            content_profile_id=PUBLIC_VIEW_PROFILE,
            required_capabilities=[],
            capability_manifest=[
                {"capability_id": cap, "support": "unsupported"}
                for cap in KNOWN_CAPABILITIES
            ] + [{"capability_id": "town", "support": "supported"}],
            completeness_manifest=[
                {"capability_id": cap, "state": "unknown"} for cap in KNOWN_CAPABILITIES
            ] + [{"capability_id": "town", "state": "complete"}],
            entities=[{
                "type": "town",
                "content_key": "oteryn:town.thais",
                "capability_id": "town",
                "data": {
                    "payload_revision": 1,
                    "definition_revision": "definition-r1",
                    "town_id": 8,
                    "name": "Thais",
                    "area_key": "oteryn:content.area.city.thais",
                },
            }],
        )
        return source

    def test_optional_town_is_validated_in_the_public_view(self) -> None:
        self.assertNotIn("town", KNOWN_CAPABILITIES)
        snapshot = build_snapshot(self.town_source())
        verify_snapshot(snapshot)
        self.assertEqual(len(snapshot["capability_manifest"]), 9)
        for change in (
            {"hometown": True},
            {"town_id": True},
            {"town_id": -1},
            {"town_id": 65536},
            {"name": "x" * 257},
            {"area_key": None},
            {"area_key": "oteryn:content.area.street.thais"},
            {"area_key": "oteryn:content.area.city.Thais"},
            {"name": " Thais"},
            {"payload_revision": 2},
            {"temple": {"x": 1, "y": 2, "z": 7}},
        ):
            with self.subTest(change=change):
                source = self.town_source()
                source["entities"][0]["data"].update(change)
                with self.assertRaises(CatalogValidationError):
                    build_snapshot(source)

    def test_town_identity_belongs_to_one_town(self) -> None:
        def two_towns(**same) -> dict:
            source = self.town_source()
            first = source["entities"][0]
            data = {
                "payload_revision": 1,
                "definition_revision": "definition-r1",
                "town_id": 36,
                "name": "Home",
            }
            source["entities"].append(
                {**first, "content_key": "oteryn:town.home", "data": {**data, **same}}
            )
            return source

        verify_snapshot(build_snapshot(two_towns()))
        for same in (
            {"town_id": 8},
            {"name": "Thais"},
            {"area_key": "oteryn:content.area.city.thais"},
        ):
            with self.subTest(same=same), self.assertRaisesRegex(
                CatalogValidationError, "duplicate public town"
            ):
                build_snapshot(two_towns(**same))
        source = self.town_source()
        source["entities"][0]["content_key"] = "oteryn:content.area.city.thais"
        with self.assertRaisesRegex(CatalogValidationError, "invalid public town key"):
            build_snapshot(source)

    def test_optional_town_never_replaces_or_pads_the_v1_vocabulary(self) -> None:
        source = self.town_source()
        for manifest in ("capability_manifest", "completeness_manifest"):
            source[manifest] = [
                row for row in source[manifest] if row["capability_id"] != "quest"
            ]
        with self.assertRaisesRegex(CatalogValidationError, "all v1 capabilities"):
            build_snapshot(source)
        source = self.town_source()
        source["entities"] = []
        with self.assertRaisesRegex(CatalogValidationError, "must match emitted"):
            build_snapshot(source)
        source = self.town_source()
        source["entities"] = []
        for row in source["capability_manifest"]:
            if row["capability_id"] == "town":
                row["support"] = "unsupported"
        for row in source["completeness_manifest"]:
            if row["capability_id"] == "town":
                row["state"] = "unknown"
        with self.assertRaisesRegex(CatalogValidationError, "supported and complete"):
            build_snapshot(source)
        source = self.town_source()
        for row in source["completeness_manifest"]:
            if row["capability_id"] == "town":
                row["state"] = "partial"
        with self.assertRaisesRegex(CatalogValidationError, "supported and complete"):
            build_snapshot(source)
        source = self.town_source()
        source["authority_epoch"] = "native-epoch-1"
        source["content_profile_id"] = "oteryn:profile.reference_v1"
        with self.assertRaisesRegex(CatalogValidationError, "belongs to the public view"):
            build_snapshot(source)


if __name__ == "__main__":
    unittest.main(verbosity=2)

"""Check the Wiki loot projection before world materialization."""

import json
import unittest
from decimal import Decimal
from pathlib import Path

from ctgap_creature_admission import BATCH, bundles, stage

ROOT = Path(__file__).resolve().parents[2]


class WikiLootTest(unittest.TestCase):
    def test_stages_exactly_the_rolls_with_a_positive_rate(self):
        def read(path):
            return json.loads(path.read_bytes(), parse_float=Decimal)

        imports = read(ROOT / "content/world/provenance/imports.json")
        (receipt,) = (r for r in imports["batches"] if r["batch_id"] == BATCH)
        cohort, _ = stage(ROOT, expected_digest=receipt["source_artifact_sha256"])
        for path, bundle in bundles(ROOT, read):
            table = bundle["monster"].get("loot")
            if not table:
                continue
            key = cohort.mapper.key("Loot", table["identity"]["key"])
            with self.subTest(source=path):
                expected = [
                    (
                        cohort.mapper.ref(e["item"]),
                        max(1, e["min_count"]),
                        e["max_count"],
                        e["probability_percent"] * 10000,
                    )
                    for e in table["entries"]
                    if e["probability_percent"] > 0
                ]
                if any(
                    e["min_count"] or e["probability_percent"] for e in table["entries"]
                ):
                    self.assertIn(("Loot", key), cohort.records)
                staged = cohort.records.get(("Loot", key), {})
                self.assertEqual(
                    expected,
                    [
                        (
                            e["item"],
                            e["min_count"],
                            e["max_count"],
                            e["probability_ppm"],
                        )
                        for e in staged.get("entries", [])
                    ],
                )

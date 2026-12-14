"""Conformance tests for the S-5 v2 price-list vectors."""

import json
from pathlib import Path
import unittest

from jsonschema import Draft202012Validator

from export_pair import compact, paired_price_lists, semantic_checks


FIXTURES = Path(__file__).parent
V1 = FIXTURES.with_name("store-price-list-v1")
PREY_KEYS = {
    "store:permanent-prey-slot",
    "store:prey-wildcard",
    "store:prey-wildcard-pack-5",
}
SEMANTIC_INVALID = {"amount-overflow", "duplicate-offer", "version-overflow"}


def load(path):
    raw = path.read_bytes()
    document = json.loads(raw)
    if raw != compact(document):
        raise ValueError(f"Noncanonical fixture: {path.name}")
    return document


class StorePriceListV2Fixtures(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        schema = json.loads((FIXTURES / "price-list.schema.json").read_bytes())
        Draft202012Validator.check_schema(schema)
        cls.validator = Draft202012Validator(schema)
        cls.v1_validator = Draft202012Validator(
            json.loads((V1 / "price-list.schema.json").read_bytes())
        )

    def test_valid_fixture_pairs_with_v1(self):
        v1 = load(V1 / "price-list.valid.json")
        v2 = load(FIXTURES / "price-list.valid.json")
        self.validator.validate(v2)
        self.assertTrue(semantic_checks(v2))
        self.assertFalse(self.v1_validator.is_valid(v2))
        self.assertFalse(self.validator.is_valid(v1))
        prey = [offer for offer in v2["offers"] if offer["offer_key"] in PREY_KEYS]
        self.assertEqual({offer["offer_key"] for offer in prey}, PREY_KEYS)
        self.assertTrue(all(offer["purchasable"] is False for offer in prey))
        self.assertEqual([offer for offer in v2["offers"] if offer not in prey], v1["offers"])

    def test_export_pairs_live_catalogue_with_default_off_prey(self):
        active = FIXTURES.parents[3] / "rulesets/economy/store/platform-catalogue.json"
        original = active.read_bytes()
        v1, v2 = paired_price_lists(original)
        self.assertEqual(v1, original)
        v2_document = json.loads(v2)
        self.validator.validate(v2_document)
        expected = load(FIXTURES / "price-list.valid.json")
        prey = [row for row in expected["offers"] if row["offer_key"] in PREY_KEYS]
        self.assertEqual(v2_document["offers"], json.loads(v1)["offers"] + prey)

    def test_invalid_fixtures_mirror_v1_and_cover_prey_bindings(self):
        name_prefix = "price-list.invalid-"
        inherited = {path.name for path in V1.glob(f"{name_prefix}*.json")}
        additional = {f"{name_prefix}{case}.json" for case in (
            "prey-binding", "prey-quantity", "prey-batch", "prey-kind-on-unknown-offer",
            "prey-purchasable", "prey-price", "prey-product-on-unknown-offer",
        )}
        self.assertEqual(
            {path.name for path in FIXTURES.glob(f"{name_prefix}*.json")},
            inherited | additional,
        )
        for name in sorted(inherited | additional):
            with self.subTest(name=name):
                document = load(FIXTURES / name)
                if Path(name).stem.removeprefix(name_prefix) in SEMANTIC_INVALID:
                    self.validator.validate(document)
                    self.assertFalse(semantic_checks(document))
                else:
                    self.assertFalse(self.validator.is_valid(document))


if __name__ == "__main__":
    unittest.main()

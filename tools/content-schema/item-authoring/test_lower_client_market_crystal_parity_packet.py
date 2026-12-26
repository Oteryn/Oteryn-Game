"""Market parity: the Oteryn marketable set equals Crystal's market set on defined Items."""

import hashlib
import json
import sys
import unittest
from pathlib import Path

import lower_client_market_crystal_parity_packet as parity

ROOT = Path(__file__).resolve().parents[3]

# Crystal market ids (flags.market, zimbadev/crystalserver@201189f) with no Oteryn Item
# definition. E06 (owner decision 2026-10-31) minted the last 68 from the pinned client
# (OTV2-20261031-item-client-market-mint-v1.json), so none remain.
NO_DEFINITION = ()

# Wave 1 Wiki `marketable: false` facts that Crystal's market flag supersedes (owner decision
# 2026-10-31): the parity row names the superseded fact.
SUPERSEDED_WAVE1_FALSE = {3321}


def global_market_admissions():
    """Only admitted client Items with their own affirmative Global market flag."""
    sys.path.insert(0, str(ROOT / "tools/content-migration"))
    try:
        from import_cyclopedia_global import load_capture
    finally:
        sys.path.pop(0)

    native = ROOT / "tools/content-schema/native-gameplay"
    client = json.loads((native / "client-item-admissions.json").read_bytes())
    wares = json.loads((native / "market-ware-item-profiles.json").read_bytes())
    return tradeable_admissions(client, wares, load_capture(ROOT))


def tradeable_admissions(client, wares, capture):
    admitted = set(client["definitions"]) | {
        int(i) for i in wares["additional_client"]["items"]
    }
    return {
        i: "admitted client Item tradeable in the Global Cyclopedia"
        for i in admitted
        if capture[i]["tradeable_in_market"] is True
    }


OTERYN_ONLY = {
    54640: "newer client appearance; absent from the pinned Crystal appearances.dat",
    **global_market_admissions(),
}


def content_marketable():
    """Item id -> True/False for every definition whose marketable state is KNOWN."""
    index = json.loads((ROOT / "content/items/index.json").read_text())
    defined, known = set(), {}
    for shard in index["shards"]:
        for record in json.loads((ROOT / shard).read_text())["records"]:
            definition = record["definition"]
            item_id = int(definition["identity"]["key"].rsplit("i", 1)[1])
            defined.add(item_id)
            group = definition.get("semantics", {}).get("trade_restrictions", {})
            marketable = group.get("value", {}).get("marketable", {})
            if marketable.get("state") == "KNOWN":
                known[item_id] = marketable["value"]
    return defined, known


class MarketCrystalParity(unittest.TestCase):
    def setUp(self):
        self.packet = json.loads(parity.OUTPUT.read_text())
        self.crystal = set(self.packet["crystal_market_ids"])

    def test_global_flag_and_packet_membership_are_both_required(self):
        client = {"definitions": [1, 2]}
        wares = {"additional_client": {"items": {"3": {}, "4": {}}}}
        capture = {i: {"tradeable_in_market": i in (1, 3, 5)} for i in range(1, 6)}
        self.assertEqual(set(tradeable_admissions(client, wares, capture)), {1, 3})

    def test_content_marketable_equals_crystal_market_on_defined_items(self):
        defined, known = content_marketable()
        true_ids = {i for i, value in known.items() if value}
        self.assertEqual(true_ids - self.crystal, set(OTERYN_ONLY))
        self.assertEqual(
            true_ids & self.crystal, {i for i in self.crystal if i in defined}
        )
        self.assertEqual(self.crystal - defined, set(NO_DEFINITION))
        self.assertEqual(
            {i for i, value in known.items() if not value} & self.crystal, set()
        )

    def test_generated_fixture_contains_every_pinned_donor_market_item(self):
        """The generator reads every flags.market object from Crystal appearances.dat.

        Crystal 201189f has no wareId attribute in data/items/items.xml; its authoritative
        equivalent is flags.market in data/items/appearances.dat (generator lines 1-12, 63-74).
        This digest pins the complete ordered 5,095-id donor list, not only promoted rows.
        """
        ordered = self.packet["crystal_market_ids"]
        self.assertEqual(len(ordered), 5_095)
        self.assertEqual(len(set(ordered)), len(ordered))
        self.assertEqual(ordered, sorted(ordered))
        self.assertEqual(
            hashlib.sha256(",".join(map(str, ordered)).encode()).hexdigest(),
            "2f1090ea923e6f3b27a6e25240692b68a08cd7a3e8795b7004f63251d7149cb4",
        )

    def test_packet_exceptions_and_counts_match_the_explicit_lists(self):
        reasons = {e["source_item_id"]: e["reason"] for e in self.packet["exceptions"]}
        self.assertEqual(reasons, {i: parity.NO_DEFINITION for i in NO_DEFINITION})
        self.assertEqual(
            {
                r["source_item_id"]: r["supersedes"]
                for r in self.packet["promotions"]
                if "supersedes" in r
            },
            {i: parity.SUPERSEDES_WAVE1_FALSE for i in SUPERSEDED_WAVE1_FALSE},
        )
        counts = self.packet["counts"]
        self.assertEqual(counts["crystal_market_ids"], len(self.crystal))
        self.assertEqual(counts["promotions"], len(self.packet["promotions"]))
        self.assertEqual(counts["exceptions"], len(reasons))
        self.assertTrue(
            {r["source_item_id"] for r in self.packet["promotions"]} <= self.crystal
        )


if __name__ == "__main__":
    unittest.main()

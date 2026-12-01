"""Exercise custody normalization and exact snapshot comparison."""
from contextlib import redirect_stdout
import io
import json
import sys
import unittest
from unittest.mock import patch

from inventory_snapshot import differences, item_instances, main


def item(identity, count=1, location=None):
    return {
        "item_instance_id": identity,
        "definition_family": "Item",
        "definition_production_key": "oteryn:item.tibia.i3031",
        "definition_revision_ref": "definition-r1",
        "quantity": count,
        "location": location or {"kind": "equipment", "slot": 1},
        "cycle": False,
        "lifecycle": 1,
    }


class InventorySnapshotTests(unittest.TestCase):
    def test_equal_snapshots_ignore_row_order(self):
        before = {"items": item_instances([item("first"), item("second")]), "balances": {"bank_gold": 0}}
        after = {"balances": {"bank_gold": 0}, "items": item_instances([item("second"), item("first")])}
        self.assertEqual(differences(before, after), [])

    def test_exact_delta_identifies_purchase_and_coin_debit(self):
        before = {"items": {}, "balances": {"coins_available": 250, "bank_gold": 100}}
        bought = item_instances([item("purchase", 2, {"kind": "inbox", "ordinal": 1})])
        after = {"items": bought, "balances": {"coins_available": 225, "bank_gold": 100}}
        self.assertEqual(differences(before, after), [
            {"section": "balances", "key": "coins_available", "before": 250, "after": 225},
            {"section": "items", "key": "purchase", "before": None, "after": bought["purchase"]},
        ])

    def test_equal_totals_cannot_hide_a_replaced_item_or_changed_custody(self):
        before = item_instances([item("moved"), item("removed")])
        after = item_instances([item("moved", location={"kind": "depot", "box": 1}), item("replacement")])
        self.assertEqual(differences({"items": before}, {"items": after}), [
            {"section": "items", "key": "moved", "before": before["moved"], "after": after["moved"]},
            {"section": "items", "key": "removed", "before": before["removed"], "after": None},
            {"section": "items", "key": "replacement", "before": None, "after": after["replacement"]},
        ])

    def test_same_instance_checked_for_type_and_count_drift(self):
        before = item_instances([item("changed", 12)])
        after = item_instances([{**item("changed", 2), "definition_production_key": "oteryn:item.tibia.i3035"}])
        self.assertEqual(differences({"items": before}, {"items": after}), [
            {"section": "items", "key": "changed", "before": before["changed"], "after": after["changed"]},
        ])

    def test_duplicate_cyclic_and_non_live_instances_fail_closed(self):
        for rows in ([item("same"), item("same")],
                     [{**item("cyclic"), "cycle": True}],
                     [{**item("retired"), "lifecycle": 2}]):
            with self.subTest(rows=rows), self.assertRaisesRegex(ValueError, "invalid_item_custody"):
                item_instances(rows)

    def test_relogin_drift_reports_assertion_and_exact_entries(self):
        delta = {"section": "balances", "key": "bank_gold", "before": 100, "after": 101}
        output = io.StringIO()
        with (patch.object(sys, "argv", ["inventory_snapshot.py", "/private-work", "relogin"]),
              patch("inventory_snapshot.checkpoint", return_value=[delta]), redirect_stdout(output)):
            self.assertEqual(main(), 1)
        summary, detail = output.getvalue().splitlines()
        self.assertEqual(summary, "GAME_PLATFORM_EVIDENCE flow=native_entry step=inventory_currency "
                                  "result=FAIL cause=assertion root=relogin/inventory-currency-drift")
        self.assertEqual(json.loads(detail.split(" detail=", 1)[1]), delta)

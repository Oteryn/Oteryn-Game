"""Global Item admission lowering and existing-owner guards."""

import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from lower_global_item_admissions import (
    PREFIX,
    ROOT,
    apply_admissions,
    header_holds,
    portable_custody_keys,
    qualify,
)


def known(value):
    return {"state": "KNOWN", "value": value}


class GlobalAdmissionTests(unittest.TestCase):
    def setUp(self):
        self.identity = {
            "family": "Item",
            "key": "oteryn:item.tibia.i282",
            "revision": "definition-r1",
        }
        self.definition = {
            "kind": "Item",
            "identity": self.identity,
            "materializable": False,
            "stack_class": "Unknown",
            "semantics": {"protection": {"state": "UNKNOWN"}},
        }
        self.profile = {
            "production_definition": {
                "family": "Item",
                "production_key": self.identity["key"],
                "revision_ref": self.identity["revision"],
            },
            "production_binding": {
                "disposition": "EXACT",
                "external_id": "282",
                "target": self.identity,
            },
            "admission": {
                "materializable": True,
                "legal_destinations": ["CharacterInventory", "Ground"],
                "stack_class": "StackCapable",
            },
            "semantics": {
                "physical": known(
                    {
                        "movable": known(True),
                        "pickupable": known(True),
                        "weight": known(80),
                    }
                ),
                "stack": known({"stackable": known(True), "stack_max": known(100)}),
            },
        }
        self.flags = {"flags.take": True, "flags.cumulative": True}

    def qualify(self, **kwargs):
        inputs = {
            "flags": self.flags,
            "profile": self.profile,
            "global_weight": 80,
            "routed": False,
            **kwargs,
        }
        return qualify(self.definition, **inputs)

    def test_exact_native_inventory_admission_lowers_reference_header_and_core(self):
        lowered, reason = self.qualify()
        self.assertIsNone(reason)
        self.assertTrue(lowered["materializable"])
        self.assertEqual(lowered["stack_class"], "StackCapable")
        self.assertEqual(lowered["semantics"]["physical"]["value"]["weight"], known(80))
        self.assertEqual(
            lowered["semantics"]["stack"]["value"]["stack_max"], known(100)
        )
        self.assertEqual(lowered["semantics"]["protection"], {"state": "UNKNOWN"})
        self.assertFalse(self.definition["materializable"])

    def test_capture_weight_and_flags_cannot_supply_runtime_inventory_admission(self):
        self.assertEqual(self.qualify(profile=None), (None, "missing_native_profile"))
        self.profile["admission"]["legal_destinations"] = ["Ground"]
        self.assertEqual(self.qualify(), (None, "native_inventory_not_admitted"))

    def test_existing_world_owner_wins(self):
        self.assertEqual(self.qualify(routed=True), (None, "world_owned"))

    def test_sealed_navigation_state_is_held(self):
        self.assertEqual(
            self.qualify(header_hold="sealed_navigation_header"),
            (None, "sealed_navigation_header"),
        )

    def test_native_revision_must_match_exactly(self):
        self.profile["production_definition"]["revision_ref"] = "definition-r2"
        self.assertEqual(self.qualify(), (None, "native_identity_mismatch"))

    def test_available_sources_must_agree_on_weight_and_stack(self):
        self.assertEqual(
            self.qualify(global_weight=81), (None, "native_weight_conflict")
        )
        self.assertEqual(
            self.qualify(flags={"flags.take": True}),
            (None, "appearance_stack_conflict"),
        )

    def test_explicit_retained_state_is_preserved(self):
        self.definition["semantics"]["stack"] = known({"stackable": known(False)})
        self.assertEqual(self.qualify(), (None, "retained_stack_conflict"))

    def test_positive_native_stack_requires_a_bounded_maximum(self):
        self.profile["semantics"]["stack"]["value"]["stack_max"] = known(101)
        self.assertEqual(self.qualify(), (None, "native_stack_unresolved"))

    def test_callback_reference_keeps_the_task_board_admission(self):
        # Liquid Black takes the Drowned Library key as its item_on_target tool.
        # The task board pins that key's lowered definition, so it is not held.
        holds = header_holds(ROOT, set())
        self.assertNotIn("oteryn:item.tibia.i14009", holds)

    def test_railway_references_keep_their_global_admission(self):
        # Beregar's railway takes the golem parts and pick it names; each keeps
        # the Global admission it had before the railway referenced it.
        holds = header_holds(ROOT, set())
        for number in (3460, 9114, 9115):
            self.assertNotIn(f"oteryn:item.tibia.i{number}", holds)

    def test_replay_is_idempotent(self):
        source = (
            {self.identity["key"]: self.profile},
            set(),
            {282: {"flags": self.flags}},
            {282: 80},
            {},
        )
        with (
            TemporaryDirectory() as directory,
            patch("lower_global_item_admissions.sources", return_value=source),
        ):
            root = Path(directory)
            self.assertEqual(apply_admissions(iter([self.definition]), root), (1, {}))
            self.assertEqual(apply_admissions([self.definition], root), (0, {}))

    def test_authored_callback_seal_leaves_other_owners_headers(self):
        migration = str(ROOT / "tools/content-migration")
        if migration not in sys.path:
            sys.path.append(migration)
        from quest_callback_profiles import _requested_inputs

        holds = header_holds(ROOT, set())
        cohort = portable_custody_keys(ROOT)
        _, authored, _ = _requested_inputs(ROOT)
        self.assertFalse(cohort & authored)
        for key in ("12206", "12207", "12226", "12227", "18339", "36836"):
            self.assertIn(f"{PREFIX}{key}", cohort)
            self.assertNotIn(f"{PREFIX}{key}", holds)
        self.assertNotIn(f"{PREFIX}5876", holds)
        self.assertEqual(holds[f"{PREFIX}10159"], "sealed_owner_header")


if __name__ == "__main__":
    unittest.main()

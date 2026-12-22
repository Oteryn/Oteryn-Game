"""Contract advertisements against Platform a2be8f5606203bfa9d276dee7c53e547e9c500c3."""

import re
import tomllib
import unittest

from tools.agents.tests.test_gpo0_disposition_fixtures import ROOT
from tools.agents.tests.test_gpo0_pinned_sequences import (
    OPT_IN_PROFILES,
    OTHER_HELLO_OPERATIONS,
    PHASE2_OPERATIONS,
    hello_response,
    result_error,
)


REGISTERED = {"status": 200, "body": {"status": "registered"}}


class Gpo0PinnedCatalogueTests(unittest.TestCase):
    def test_catalogue_missing_operations_stay_out_of_hello(self):
        profiles = {
            **OPT_IN_PROFILES,
            "adm-g7": "db.backup.list",
            "gpo-3": "character.session.disconnect",
            "gpo-5": "character.rescue.teleport",
            "gpo-7": "character.rename.staff",
            "README": "sanction.namelock",
        }
        for profile, operation in sorted(profiles.items()):
            with self.subTest(profile=profile, operation=operation):
                path = ROOT / f"{profile}.md"
                paragraphs = path.read_text(encoding="utf-8").split("\n\n")
                baseline = [("admin.policy.get", 1), ("world.state.set", 1)]
                enabled = [*baseline, (operation, 1)]

                # Platform catalog.rs:19-42,220-240,264-270,304-318,387-393.
                # The phase-2 skip in http.rs:348-360 requires a known name.
                # Unknown names fail the entire hello before registration
                # (http.rs:142-144,393,409-424), even with a known phase-2 entry.
                rejected = result_error(400, "ADM_UNKNOWN_OPERATION")
                for allowlist in (frozenset(), PHASE2_OPERATIONS):
                    self.assertEqual(hello_response(enabled, allowlist), rejected)
                omit = f"Omit `{operation}` from the agent policy for the pinned Platform receiver."
                rollout = next((" ".join(p.split()) for p in paragraphs if omit in p), "")
                advertised = baseline if rollout else enabled
                self.assertEqual(
                    hello_response(advertised, PHASE2_OPERATIONS),
                    REGISTERED,
                    f"{path.name} permits advertising {operation}/1 against the pin",
                )
                self.assertRegex(rollout, r"supports (?:that|the) operation and (?:its )?version")
                self.assertIn("`400 ADM_UNKNOWN_OPERATION`", rollout)

    def test_documented_live_operation_names_are_in_pinned_catalogue(self):
        # README.md:62-83,114-116,308-324 and policy.example.toml:8.
        # The README's schema inventory also lists operations without executors.
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        reads = readme.split("| Operation | Game source and unavailable fields |", 1)[1]
        reads = reads.split("\n\n", 1)[0]
        sanctions = readme.split("### Sanction executors", 1)[1].split("Enable each", 1)[0]
        node = readme.split("## Local GameNode socket", 1)[1].split(
            "- Every successful preview", 1
        )[0]
        example = tomllib.loads((ROOT / "policy.example.toml").read_text(encoding="utf-8"))
        operations = set(example["operations"])
        for section in (reads, sanctions, node):
            operations.update(re.findall(r"`([a-z_]+(?:\.[a-z_]+)+)`", section))
        # adm-g4r.md:29-34 and adm-g14.md:60-65,95-98 use these same names.
        self.assertTrue({"world.state.set", "analytics.query"} <= operations)
        for operation in sorted(operations):
            with self.subTest(operation=operation):
                self.assertIn(operation, PHASE2_OPERATIONS | OTHER_HELLO_OPERATIONS)
                # This checks name eligibility at v1. Game's kick v2 is skipped
                # by the pin (catalog.rs:264-270, store.rs:108-118, http.rs:348-353).
                self.assertEqual(hello_response([(operation, 1)], PHASE2_OPERATIONS), REGISTERED)

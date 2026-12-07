"""Check GPO-0 recovery decision tables against the contract's sequence vectors."""

import base64
import hashlib
import json
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CONTRACT = ROOT / "docs/contracts/admin-control/v1/delivery-dispositions.md"


class Gpo0RecoveryContractTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.contract = CONTRACT.read_text(encoding="utf-8")

    def vector(self, name):
        _, heading, section = self.contract.partition("### Recovery sequence vectors\n")
        self.assertTrue(heading, "missing recovery sequence vectors")
        block = re.search(r"^```json\n(.*?)\n```$", section, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(block, "missing recovery sequence JSON")
        vectors = json.loads(block[1])
        canonical = json.dumps(vectors, sort_keys=True, separators=(",", ":")).encode()
        header = section[:block.start()]
        self.assertIn(f"SHA-256 `{hashlib.sha256(canonical).hexdigest()}`", header)
        self.assertIn(name, vectors)
        return vectors[name]

    def rule(self, first_column, keys):
        header = f"| {first_column} |"
        _, separator, body = self.contract.partition(header)
        self.assertTrue(separator, f"missing {first_column} decision table")
        rows = body.split("\n\n", 1)[0].splitlines()[2:]
        entries = [tuple(part.strip().strip("`") for part in row.split("|")[1:-1]) for row in rows]
        matches = [entry[len(keys):] for entry in entries if entry[:len(keys)] == keys]
        self.assertEqual(len(matches), 1, (first_column, keys))
        return matches[0]

    def check_lookup(self, vector):
        lookup = vector["lookup"]
        keys = (lookup["state"], lookup["requester"], lookup["authorization"])
        self.assertEqual(
            self.rule("Exact replay lookup state", keys), (lookup["expected"],)
        )

    def check_frame(self, vector):
        frames = re.findall(r"^```json\n([^\n]+)\n```$", self.contract, re.MULTILINE)
        histories = [
            body for body in frames
            if json.loads(body).get("dispatch_ref") == vector["dispatch_ref"]
            and json.loads(body).get("kind") == "historical_replay"
        ]
        self.assertEqual(len(histories), 1)
        body = histories[0]
        frame = json.loads(body)
        self.assertEqual(frame["dispatch_ref"], vector["dispatch_ref"])
        self.assertEqual(frame["disposition_id"], vector["disposition_id"])
        digest = base64.urlsafe_b64encode(hashlib.sha256(body.encode()).digest()).decode().rstrip("=")
        self.assertEqual(digest, vector["frame_sha256"])

    def check_disposition_posts(self, vector):
        outcomes = [
            self.rule("Disposition settlement", (state,)) for state in vector["post_states"]
        ]
        self.assertEqual([outcome for outcome, _ in outcomes], vector["post_outcomes"])
        self.assertEqual(sum(int(delta) for _, delta in outcomes), 1)
        self.assertEqual(vector["terminal_transitions"], 1)

    def test_ack_lost_after_accept(self):
        vector = self.vector("ack_lost_after_accept")
        self.assertEqual(
            vector["timeline"],
            ["accept_exact_post", "lose_ack", "revalidate_accepted", "retry_exact_post"],
        )
        self.assertFalse(vector["ordinary_poll_eligible"])
        self.assertEqual(vector["lookup"]["state"], "accepted")
        self.assertEqual(vector["lookup"]["expected"], "same_bundle_for_ack")
        self.assertEqual(vector["post_states"], ["unsettled", "exact_frame_accepted"])
        self.assertEqual(vector["post_outcomes"], ["settle", "stored_ack"])
        self.check_lookup(vector)
        self.check_frame(vector)
        self.check_disposition_posts(vector)

    def test_rollover_between_ingress_and_staging(self):
        vector = self.vector("rollover_between_ingress_and_staging")
        self.assertEqual(
            vector["timeline"],
            ["commit_ingress", "roll_owner", "authorize_ingress_lookup",
             "revalidate_unstaged", "stage_frame", "authorize_frame_post", "accept_exact_post"],
        )
        self.assertIsNone(vector["disposition_id_at_lookup"])
        self.assertGreater(vector["publisher_epoch"], vector["assigned_epoch"])
        self.assertEqual(vector["lookup"]["expected"], "same_bundle_for_staging")
        self.assertEqual(vector["lookup"]["authorization"], "ingress_continuation")
        self.assertEqual(vector["post_authorization"], "frame_recovery")
        self.assertEqual(vector["post_outcomes"], ["settle"])
        self.check_lookup(vector)
        self.check_frame(vector)
        self.check_disposition_posts(vector)

    def test_install_failure_after_mapping_commit_then_fallback_retry_settles(self):
        vector = self.vector("install_failure_after_mapping_commit_then_fallback_retry_settles")
        self.assertEqual(
            vector["timeline"],
            ["commit_game_completion", "lose_bare_post", "commit_mapping", "fail_install",
             "confirm_revision_zero", "reopen_revision_zero", "retry_bare_post", "retry_bare_post"],
        )
        self.assertEqual(vector["fence"], "prepared")
        self.assertEqual(vector["authority_revision"], 0)
        self.assertEqual(vector["dispatch_ref_before_retry"], vector["dispatch_ref_after_retry"])
        outcomes = [
            self.rule("Bare mapping fence", (vector["fence"], state))
            for state in vector["post_states"]
        ]
        self.assertEqual([outcome for outcome, _ in outcomes], ["settle_and_link", "stored_ack"])
        self.assertEqual([outcome for outcome, _ in outcomes], vector["post_outcomes"])
        self.assertEqual(sum(int(delta) for _, delta in outcomes), 1)
        self.assertEqual(vector["terminal_transitions"], 1)
        self.assertEqual(self.rule("Bare mapping fence", ("confirmed", "unsettled")), ("fenced", "0"))
        self.assertEqual(
            self.rule("Disposition settlement", ("matching_bare_terminal",)),
            ("record_recovery_ack", "0"),
        )

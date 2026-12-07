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
        fixtures = CONTRACT.parent / "fixtures/delivery-dispositions"
        cls.machine_vectors = json.loads((fixtures / "recovery.json").read_text(encoding="utf-8"))

    def vector(self, name):
        _, heading, section = self.contract.partition("### Recovery sequence vectors\n")
        self.assertTrue(heading, "missing recovery sequence vectors")
        block = re.search(r"^```json\n(.*?)\n```$", section, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(block, "missing recovery sequence JSON")
        vectors = json.loads(block[1])
        canonical = json.dumps(vectors, sort_keys=True, separators=(",", ":")).encode()
        header = section[:block.start()]
        digest = base64.urlsafe_b64encode(hashlib.sha256(canonical).digest()).decode().rstrip("=")
        self.assertIn(f"SHA-256 `{digest}`", header)
        self.assertIn(name, vectors)
        self.assertIn(name, self.machine_vectors)
        self.assertEqual(self.machine_vectors[name], vectors[name], name)
        return self.machine_vectors[name]

    def rule(self, first_column, keys):
        header = f"| {first_column} |"
        _, separator, body = self.contract.partition(header)
        self.assertTrue(separator, f"missing {first_column} decision table")
        rows = body.split("\n\n", 1)[0].splitlines()[2:]
        entries = [tuple(part.strip().strip("`") for part in row.split("|")[1:-1]) for row in rows]
        matches = [
            entry[len(keys):] for entry in entries
            if all(cell in (key, "any") for cell, key in zip(entry[:len(keys)], keys, strict=True))
        ]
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
        return frame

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
            self.rule("Bare mapping fence", (vector["fence"], state, "matches"))
            for state in vector["post_states"]
        ]
        self.assertEqual([outcome for outcome, _ in outcomes], ["settle_and_link", "stored_ack"])
        self.assertEqual([outcome for outcome, _ in outcomes], vector["post_outcomes"])
        self.assertEqual(sum(int(delta) for _, delta in outcomes), 1)
        self.assertEqual(vector["terminal_transitions"], 1)
        self.assertEqual(self.rule("Bare mapping fence", ("confirmed", "unsettled", "matches")), ("fenced", "0"))
        self.assertEqual(
            self.rule("Disposition settlement", ("matching_bare_terminal",)),
            ("record_recovery_ack", "0"),
        )

    def test_prepared_bare_post_requires_attested_receipt(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])
        evidence = frame["payload"]["evidence"]
        receipt_bytes = base64.urlsafe_b64decode(frame["payload"]["receipt_base64url"] + "===")
        receipt = json.loads(receipt_bytes)

        def digest(body):
            return base64.urlsafe_b64encode(hashlib.sha256(body).digest()).decode().rstrip("=")

        def canonical(body):
            return json.dumps(body, sort_keys=True, separators=(",", ":")).encode()

        self.assertEqual(digest(receipt_bytes), evidence["receipt_sha256"])
        self.assertEqual(vector["original_request_fingerprint"], evidence["original_request_fingerprint"])
        self.assertEqual(vector["original_owner_epoch"], evidence["original_owner_epoch"])
        self.assertEqual(receipt["result"]["operation"], "world.state.set")
        expected_fields = {
            "request_id": receipt["request_id"],
            "admin_operation_id": receipt["operation_id"],
            "agent_id": evidence["original_agent_id"],
            "game_ledger_id": receipt["ledger_id"],
            "completed_at": receipt["completed_at"],
            "status": "succeeded",
            "error": None,
            "progress": None,
            "dry_run_preview": receipt["preview"],
            "effective_revision": receipt["operation_id"],
        }
        result_digest = digest(canonical(receipt["result"]["result"]))
        self.assertEqual(result_digest, vector["attested_result_sha256"])

        settlement = "unsettled"
        terminal_transitions = 0
        self.assertEqual(vector["post_order"], ["signed_rejection", "wrong_result_digest", "matching_success"])
        for name in vector["post_order"]:
            case = vector["posts"][name]
            with self.subTest(case=name):
                body = case["body"]
                self.assertEqual(digest(canonical(body)), case["body_sha256"])
                actual_digest = digest(canonical(body["result"]))
                self.assertEqual(actual_digest, case["result_sha256"])
                self.assertEqual(
                    {key: body[key] for key in ("request_id", "admin_operation_id", "agent_id")},
                    {key: expected_fields[key] for key in ("request_id", "admin_operation_id", "agent_id")},
                )
                fields_match = all(body[key] == value for key, value in expected_fields.items())
                agreement = "matches" if fields_match and actual_digest == result_digest else "mismatch"
                self.assertEqual(agreement, case["receipt_agreement"])
                decision, delta = self.rule("Bare mapping fence", ("prepared", settlement, agreement))
                self.assertEqual((decision, int(delta)), (case["decision"], case["terminal_transitions"]))
                terminal_transitions += int(delta)
                if decision == "settle_and_link":
                    settlement = "matching_bare_terminal"
                self.assertEqual(settlement, case["settlement_after"])
                self.assertEqual(vector["dispatch_ref"], case["dispatch_ref_after"])
                if name == "signed_rejection":
                    self.assertEqual(body["status"], "rejected")
                elif name == "wrong_result_digest":
                    self.assertTrue(fields_match)
                    self.assertNotEqual(actual_digest, result_digest)
                if agreement == "mismatch":
                    error = {"error": {"code": "ADM_IDEMPOTENCY_CONFLICT", "retryable": False}}
                    self.assertEqual(case["response"], {"status": 422, "body": error})
                    self.assertEqual(case["v1_response"], {"status": 409, "body": error})
                    self.assertEqual(case["fence_after"], "prepared")
                    self.assertEqual(self.rule("Disposition settlement", (settlement,)), ("settle", "1"))
                else:
                    self.assertEqual(case["response"], {"status": 200, "body": {"status": "recorded"}})
                    self.assertEqual(case["v1_response"], case["response"])
        self.assertEqual(terminal_transitions, 1)

    def test_bare_dispatch_706_uses_audited_phase_two_v1_issuance(self):
        fixtures = CONTRACT.parent / "fixtures/delivery-dispositions"
        wire = json.loads((fixtures / "wire.json").read_text(encoding="utf-8"))
        exchanges = json.loads((fixtures / "control.json").read_text(encoding="utf-8"))
        sequence = self.vector("prepared_bare_post_requires_attested_receipt")
        fallback = self.vector("install_failure_after_mapping_commit_then_fallback_retry_settles")
        original = wire[sequence["attested_history"]["dispatch_ref"]]
        request = original["historical_request"]
        lookup = exchanges["lookup_bare_issuance"]
        bridge = exchanges["bridge_bare_delivery"]["response"]
        recovery_frame = exchanges["recover_bare_disposition"]["frame"]
        self.assertEqual(lookup["response"]["request"], request)
        self.assertEqual(request["operation"], "world.state.set")
        self.assertEqual(request["operation_version"], 1)
        self.assertEqual(request["request_id"], request["admin_operation_id"])
        self.assertIn("historical_signing_audit", original)
        self.assertEqual(original["historical_signing_audit"], {
            "actor": request["actor"]["admin_id"], "action": "admin.control.phase2.signed",
            "target": request["request_id"], "before": None, "after": None, "request_id": request["request_id"],
        })
        self.assertEqual(bridge["dispatch_ref"], "706")
        self.assertEqual(fallback["dispatch_ref_before_retry"], bridge["dispatch_ref"])
        self.assertEqual(sequence["dispatch_ref"], bridge["dispatch_ref"])
        self.assertEqual(recovery_frame["dispatch_ref"], bridge["dispatch_ref"])
        self.assertEqual(recovery_frame["request_id"], request["request_id"])
        self.assertEqual(recovery_frame["request_fingerprint"], bridge["request_fingerprint"])
        self.assertEqual(sequence["original_request_fingerprint"], bridge["request_fingerprint"])
        match = sequence["posts"]["matching_success"]
        self.assertEqual(match["body"]["request_id"], request["request_id"])
        self.assertEqual(match["body"]["admin_operation_id"], request["admin_operation_id"])
        self.assertEqual(match["body"]["result"]["state"], request["params"]["state"])
        self.assertEqual(match["v1_response"], {"status": 200, "body": {"status": "recorded"}})
        self.assertEqual(match["terminal_transitions"], 1)
        self.assertIn("The pinned `/results` path qualifies the bare POST using that audit", self.contract)

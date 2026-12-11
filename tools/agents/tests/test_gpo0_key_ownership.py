"""Exercise result-key selection through the GPO-0 receiver consumers."""

import unittest
from copy import deepcopy
from unittest.mock import Mock, patch

from tools.agents.tests import test_gpo0_disposition_fixtures as dispositions
from tools.agents.tests import test_gpo0_pinned_sequences as pinned
from tools.agents.tests import test_gpo0_successor_authority as successor
from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

MUTATIONS = ("null", "missing", "off-registry", "ambiguous")


def change_selector(policies, selector, field, entry, mutation):
    keys = policies["key_examples"]
    if mutation == "null":
        selector[field] = None
    elif mutation == "missing":
        del selector[field]
    elif mutation == "off-registry":
        selector[field] = "off-registry"
        copy = deepcopy(keys[entry])
        other = "agent" if entry == "successor_agent" else "successor_agent"
        copy.update(key_id="off-registry", public_key=keys[other]["public_key"])
        policies["off-registry"] = copy
    else:
        keys["duplicate"] = deepcopy(keys[entry])


class Gpo0KeyOwnershipTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dispositions = dispositions.Gpo0DispositionFixtureTests()
        cls.bare = pinned.Gpo0PinnedSequencesTests()
        cls.successor = successor.Gpo0SuccessorAuthorityTests()
        for consumer in (cls.dispositions, cls.bare, cls.successor):
            type(consumer).setUpClass()

    def test_705_requires_unique_registered_selector(self):
        for mutation in MUTATIONS:
            with self.subTest(mutation=mutation):
                policies = deepcopy(self.dispositions.policies)
                change_selector(policies, policies["negotiation"], "result_key_id", "agent", mutation)
                with patch.object(self.dispositions, "policies", policies):
                    with assert_stage_error(self, "Signer trust", "publication authority"):
                        self.dispositions.check_705_disposition_proof(self.dispositions.wire["705"])

    def test_705_history_requires_unique_registered_selector(self):
        bundle = self.dispositions.wire["705"]["poll_item"]["history"]
        for mutation in MUTATIONS:
            with self.subTest(mutation=mutation):
                policies = deepcopy(self.dispositions.policies)
                selectors = policies.setdefault("result_key_ids", {"agent-a": {"10": "fixture-result-a"}})
                change_selector(policies, selectors["agent-a"], "10", "agent", mutation)
                with self.assertRaisesRegex(AssertionError, "untrusted historical agent receipt key"):
                    self.dispositions.check_historical_receipt(bundle, replay_ref="705", policies=policies)

    def test_bare_706_requires_unique_registered_selector(self):
        request_id = self.bare.issuance["request"]["request_id"]
        epochs = {(request_id, "agent-a"): (10,)}
        case = self.bare.vector["posts"]["signed_rejection"]
        for mutation in MUTATIONS:
            with self.subTest(mutation=mutation):
                records = deepcopy(self.bare.qualification.authority_records)
                policies = records["policies.json"]
                change_selector(policies, policies["bare_result_binding"], "result_key", "agent", mutation)
                work = {"status": "delivered", "recorded": None}
                with patch.object(self.bare.qualification, "authority_records", records):
                    reply = self.bare.post_bare_terminal(case, epochs, work)
                self.assertEqual(reply, pinned.result_error(403, "ADM_SIGNER_UNTRUSTED"))
                self.assertEqual(work, {"status": "delivered", "recorded": None})

    def test_negotiated_706_requires_unique_registered_selector(self):
        consumer = self.bare.qualification
        for mutation in (*MUTATIONS, "stale copy"):
            with self.subTest(mutation=mutation):
                vector, case, frame = consumer.post_context("matching_success")
                vector = deepcopy(vector)
                records = deepcopy(consumer.authority_records)
                policies = records["policies.json"]
                if mutation == "stale copy":
                    keys = policies["key_examples"]
                    policies["off-registry"] = deepcopy(keys["agent"])
                    keys["agent"]["public_key"] = keys["successor_agent"]["public_key"]
                else:
                    change_selector(policies, policies["negotiation"], "result_key_id", "agent", mutation)
                if mutation in ("off-registry", "stale copy"):
                    vector["negotiated"]["result_key_ref"] = "policies.json#/off-registry"
                if mutation == "off-registry":
                    case["body"]["signature"] = dispositions._sign_fixture(case["body"], "33")
                    proof = case["publication"]["proof"]
                    case["body_sha256"] = proof["body_sha256"] = dispositions._digest(dispositions._jcs(case["body"]))
                    proof["signature"] = dispositions._sign_fixture(proof, "33")
                    case["publication"]["header_base64url"] = dispositions._b64(dispositions._jcs(proof))
                compare = Mock(return_value=(True, "match"))
                stage, reason = ("Signature", "result proof signature") if mutation == "stale copy" else (
                    "Signer trust", "publication authority",
                )
                with assert_stage_error(self, stage, reason):
                    consumer.compare_prepared_post(vector, case, frame, records, compare)
                compare.assert_not_called()

    def test_recovery_requires_unique_registered_selector(self):
        checks = {
            "701": lambda: self.successor.check_701(self.successor.control["recover_disposition"]),
            "704": lambda: self.successor.check_704(
                self.successor.control["continue_ingress"], self.successor.rollover, self.successor.wire["704"],
            ),
            "706": lambda: self.successor.check_706(self.successor.control),
        }
        for mutation in MUTATIONS:
            policies = deepcopy(self.successor.policies)
            selectors = policies.setdefault("result_key_ids", {"agent-b": {"11": "fixture-result-b"}})
            change_selector(policies, selectors["agent-b"], "11", "successor_agent", mutation)
            for ref, check in checks.items():
                with self.subTest(mutation=mutation, dispatch=ref):
                    with patch.object(self.successor, "policies", policies):
                        with assert_stage_error(self, "Signer trust", "publication authority"):
                            check()

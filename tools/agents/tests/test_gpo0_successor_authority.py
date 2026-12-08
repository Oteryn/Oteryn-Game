"""Check successor authority in the GPO-0 disposition rollover fixtures."""

import unittest
from copy import deepcopy
from unittest.mock import patch

from tools.agents.tests import test_gpo0_disposition_fixtures as disposition_fixtures
from tools.agents.tests.test_gpo0_disposition_fixtures import (
    FIXTURES,
    _assert_disposition_proof,
    _b64,
    _digest,
    _jcs,
    _load,
    _noncanonical_publications,
)
from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error
from tools.agents.tests.test_gpo0_publication_signatures import verify_control_exchange_signature

# The section around the canonical proofs and the bare recovery example in
# delivery-dispositions.md specify these route-owner transitions.
WORLD_ROUTE = "world/019a5620-0000-7000-8000-000000000011"
ROLLOVER_ROUTES = {"701": "global", "704": WORLD_ROUTE, "706": WORLD_ROUTE}
ORIGINAL_OWNER = ("agent-a", 10)
CURRENT_OWNER = ("agent-b", 11)
PUBLISHER_FIELDS = ("publisher_agent_id", "publishing_epoch")
FRAME_GRANT_FIELDS = ("dispatch_ref", "disposition_id", "body_sha256", *PUBLISHER_FIELDS)


class Gpo0SuccessorAuthorityTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.control = _load(FIXTURES / "control.json")
        cls.wire = _load(FIXTURES / "wire.json")
        cls.policies = _load(FIXTURES / "policies.json")
        cls.rollover = _load(FIXTURES / "recovery.json")["rollover_between_ingress_and_staging"]

    def check_original_owner(self, ref, dispatch, agent_field, epoch_field):
        route = ROLLOVER_ROUTES[ref]
        owner = self.policies["route_owners"][route]
        self.assertEqual((owner["agent_id"], owner["owner_epoch"]), ORIGINAL_OWNER, route)
        self.assertEqual((dispatch["dispatch_ref"], dispatch["route"]), (ref, route))
        self.assertEqual((dispatch[agent_field], dispatch[epoch_field]), ORIGINAL_OWNER, ref)

    def check_frame_recovery(self, ref, exchange, frame):
        request = exchange["request"]
        publisher = {field: request[field] for field in PUBLISHER_FIELDS}
        self.assertEqual(tuple(publisher.values()), CURRENT_OWNER, f"{ref} recovery requester")
        statement = request["recovery"]
        self.assertTrue(verify_control_exchange_signature(exchange, "recovery", self.policies),
                        "invalid control signature")
        binding = {
            "dispatch_ref": ref,
            "route": ROLLOVER_ROUTES[ref],
            "request_fingerprint": frame["request_fingerprint"],
            "disposition_id": frame["disposition_id"],
            "body_sha256": _digest(_jcs(frame)),
        }
        self.assertEqual({field: statement[field] for field in binding}, binding,
                         f"{ref} recovery statement must identify the exact staged frame")
        self.assertEqual(exchange["response"], {"status": "recorded"})
        # 701 and 704 represent the issued grant by its successful control exchange.
        return {field: value for field, value in (statement | publisher).items()
                if field in FRAME_GRANT_FIELDS}

    def check_successor_post(self, publication, frame, dispatch, grant, *, now=None):
        proof = _assert_disposition_proof(publication, frame, dispatch, *CURRENT_OWNER,
                                          policies=self.policies, now=now)
        for field in ("dispatch_ref", "body_sha256", *PUBLISHER_FIELDS):
            self.assertEqual(proof[field], grant[field], f"POST does not match frame grant {field}")
        self.assertEqual(frame["disposition_id"], grant["disposition_id"])

    def check_701(self, exchange):
        item = self.wire["701"]
        assignment = item["poll_item"]["assignment"]
        self.check_original_owner("701", assignment, "agent_id", "owner_epoch")
        grant = self.check_frame_recovery("701", exchange, item["frame"])
        self.check_successor_post(item["publication"][1], item["frame"], assignment, grant)

    def check_704(self, continuation, vector, item):
        assignment = item["poll_item"]["assignment"]
        self.check_original_owner("704", assignment, "agent_id", "owner_epoch")
        self.assertEqual(vector["lookup"], {
            "state": "ingress_committed_unstaged",
            "requester": "successor",
            "authorization": "ingress_continuation",
            "expected": "same_bundle_for_staging",
        })
        self.assertIsNone(vector["disposition_id_at_lookup"])
        self.assertEqual(vector["assigned_epoch"], ORIGINAL_OWNER[1])
        generation = self.policies["negotiation"]["admission_generation"]
        self.assertEqual(assignment["admission_generation"], generation)
        ingress = continuation["request"]["ingress"]
        self.assertTrue(
            verify_control_exchange_signature(continuation, "ingress", self.policies),
            "invalid control signature",
        )
        expected = {
            "dispatch_ref": "704",
            "route": ROLLOVER_ROUTES["704"],
            "request_fingerprint": assignment["request_fingerprint"],
            "history_ref": assignment["history_ref"],
            "original_agent_id": ORIGINAL_OWNER[0],
            "original_owner_epoch": ORIGINAL_OWNER[1],
            "publisher_agent_id": CURRENT_OWNER[0],
            "publishing_epoch": CURRENT_OWNER[1],
            "admission_generation": generation,
        }
        for field, value in expected.items():
            self.assertEqual(ingress[field], value, f"704 ingress continuation {field}")
        self.assertEqual(continuation["response"], {"status": "recorded"})

        frame = item["frame"]
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(self, frame["payload"])
        grant = self.check_frame_recovery("704", vector["recover_disposition"], frame)
        self.assertEqual(vector["post_authorization"], "frame_recovery")
        self.assertEqual(vector["publisher_epoch"], CURRENT_OWNER[1])
        for field in ("dispatch_ref", "disposition_id"):
            self.assertEqual(vector[field], grant[field])
        self.assertEqual(vector["frame_sha256"], grant["body_sha256"])
        self.check_successor_post(item["publication"][1], frame, assignment, grant)

    def check_706(self, exchanges):
        mapping = exchanges["bridge_bare_delivery"]["response"]
        self.check_original_owner("706", mapping, "original_agent_id", "original_owner_epoch")
        recovery = exchanges["recover_bare_disposition"]
        frame = recovery["frame"]
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(
            self, exchanges["bridge_bare_delivery"]["request"],
        )
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(self, frame["payload"])
        expected_grant = self.check_frame_recovery("706", recovery, frame)
        handler = recovery["handler_request"]
        self.assertEqual(tuple(handler[field] for field in PUBLISHER_FIELDS), CURRENT_OWNER,
                         "706 recovery handler publisher")
        grant = recovery["grant"]
        self.assertEqual({field: grant[field] for field in FRAME_GRANT_FIELDS}, expected_grant,
                         "706 committed frame grant")
        self.check_successor_post(recovery["publication"], frame, mapping, grant, now=recovery["db_now"])

    def test_rollover_authority(self):
        with self.subTest(dispatch="701"):
            self.check_701(self.control["recover_disposition"])
        with self.subTest(dispatch="704"):
            self.check_704(self.control["continue_ingress"], self.rollover, self.wire["704"])
        with self.subTest(dispatch="706"):
            self.check_706(self.control)

    def test_rollover_control_acceptance_precedes_publication(self):
        policies = deepcopy(self.policies)
        policies["key_examples"]["control"]["validity"]["not_after"] = "2026-11-05T12:00:20Z"
        with patch.object(self, "policies", policies):
            with self.subTest(dispatch="701"):
                self.check_701(self.control["recover_disposition"])
            with self.subTest(dispatch="704"):
                self.check_704(self.control["continue_ingress"], self.rollover, self.wire["704"])

    def test_rollover_requires_trusted_successor_key(self):
        for mutation in ({"validity": {"revoked": True}},
                         {"validity": {"not_after": "2026-11-05T12:00:20Z"}},
                         {"agent_id": "agent-c"}, {"owner_epoch": 12}):
            with self.subTest(mutation=mutation):
                policies = deepcopy(self.policies)
                key = policies["key_examples"]["successor_agent"]
                key.update({**mutation, "validity": key["validity"] | mutation.get("validity", {})})
                for ref, post in (
                    ("701", lambda: self.check_701(self.control["recover_disposition"])),
                    ("704", lambda: self.check_704(self.control["continue_ingress"], self.rollover, self.wire["704"])),
                    ("706", lambda: self.check_706(self.control)),
                ):
                    with self.subTest(dispatch=ref):
                        with patch.object(self, "policies", policies):
                            with assert_stage_error(self, "Signer trust", "publication authority"):
                                post()

    def test_rollover_refuses_corrupt_control_statements(self):
        for check, original, member in (
            (self.check_701, self.control["recover_disposition"], "recovery"),
            (lambda exchange: self.check_704(exchange, self.rollover, self.wire["704"]),
             self.control["continue_ingress"], "ingress"),
        ):
            with self.subTest(member=member):
                exchange = deepcopy(original)
                statement = exchange["request"][member]
                statement["signature"] = disposition_fixtures._flip_signature(statement["signature"])
                with self.assertRaisesRegex(AssertionError, "invalid control signature"):
                    check(exchange)

    def test_701_rejects_wrong_grantee(self):
        for field, value in (("publisher_agent_id", "agent-c"), ("publishing_epoch", 12)):
            with self.subTest(field=field):
                exchange = deepcopy(self.control["recover_disposition"])
                exchange["request"][field] = value
                with self.assertRaisesRegex(AssertionError, "701 recovery requester"):
                    self.check_701(exchange)

    def test_704_rejects_misbound_ingress_continuation(self):
        # Ed25519 signatures over the modified JCS statements, using fixture seed 44.
        cases = (
            ("publisher_agent_id", "agent-c",
             "_KRL9QWK28HbAcS8DOx-b27_oRWI92OELEoIRkBrNVvBhob7R0C1bO-1Vx4P-3c_xApqPQFO5NftI-El8lY9Aw"),
            ("route", "global",
             "VXUUDONYkX2rSXivANu4jd14a8fj1PzZVtWz2wOyDKBXjG1VMzojUtAg9xTXFO5ZvOk1r14gESTFspN2ymE5CA"),
            ("publishing_epoch", 12,
             "1gWJ0rLUUGhXbkqnDNXUzKxzrDKLGMzMBrnxjn_BM25LUy_fRBs-txLq6nTx4RJhtTcANlwcxO0DkKLitUkOBg"),
        )
        for field, value, signature in cases:
            with self.subTest(field=field):
                continuation = deepcopy(self.control["continue_ingress"])
                continuation["request"]["ingress"].update({field: value, "signature": signature})
                with self.assertRaisesRegex(AssertionError, f"704 ingress continuation {field}"):
                    self.check_704(continuation, self.rollover, self.wire["704"])

    def test_704_rejects_coordinated_frame_recovery_epoch_change(self):
        continuation = self.control["continue_ingress"]
        vector = deepcopy(self.rollover)
        item = deepcopy(self.wire["704"])
        vector["publisher_epoch"] = 12
        vector["recover_disposition"]["request"]["publishing_epoch"] = 12
        publication = item["publication"][1]
        # Re-signed over the changed epoch with fixture seed 33.
        publication["proof"].update(
            publishing_epoch=12,
            signature="6nNlo724mqaAPG9844fwBTA3HJl7zWZqoRHk0H5xEnEENArZno8iBb0_r0DhQBiC4S_QclfcOFwLPlN-zwUSDQ",
        )
        publication["header_base64url"] = _b64(_jcs(publication["proof"]))
        with self.assertRaisesRegex(AssertionError, "704 recovery requester"):
            self.check_704(continuation, vector, item)

    def test_706_rejects_coordinated_recovery_epoch_change(self):
        exchanges = deepcopy(self.control)
        recovery = exchanges["recover_bare_disposition"]
        for record in ("request", "handler_request", "grant"):
            recovery[record]["publishing_epoch"] = 12
        publication = recovery["publication"]
        # Re-signed over the changed epoch with fixture seed 33.
        publication["proof"].update(
            publishing_epoch=12,
            signature="RS9NWOL_wKQwP-XAnyUV7c2vRs6u_MebMOpapEPcZ9_nqJYcVSrk05lxMU9H1DzKeJb2qvYkMRGNmg1V5Y5aCg",
        )
        publication["header_base64url"] = _b64(_jcs(publication["proof"]))
        with self.assertRaisesRegex(AssertionError, "706 recovery requester"):
            self.check_706(exchanges)

    def test_706_rejects_noncanonical_settlement_proof(self):
        recovery = self.control["recover_bare_disposition"]
        for field, mutation, publication in _noncanonical_publications(recovery["publication"]):
            with self.subTest(field=field, mutation=mutation):
                exchanges = {**self.control, "recover_bare_disposition": {**recovery, "publication": publication}}
                stage = "Outer header decode" if field == "header" else "Signature"
                with assert_stage_error(self, stage, "invalid .* encoding"):
                    self.check_706(exchanges)

    def test_704_rejects_invalid_outer_publication_encoding(self):
        original = self.wire["704"]
        for field, mutation, publication in _noncanonical_publications(original["publication"][1]):
            with self.subTest(field=field, mutation=mutation):
                item = deepcopy(original)
                item["publication"][1] = publication
                stage = "Outer header decode" if field == "header" else "Signature"
                with assert_stage_error(self, stage, "invalid .* encoding"):
                    self.check_704(self.control["continue_ingress"], self.rollover, item)

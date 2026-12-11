"""State and catalogue checks for Platform a2be8f5606203bfa9d276dee7c53e547e9c500c3."""

import json
import unittest
from copy import deepcopy
from unittest.mock import Mock, patch

from tools.agents.tests import test_gpo0_recovery_contract as recovery
from tools.agents.tests.test_gpo0_disposition_fixtures import _jcs, _load, _sign_fixture
from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error, receive_post

# portal-rs/crates/admin/src/control/catalog.rs:220-240,263-271
PHASE2_OPERATIONS = frozenset("""
    analytics.query node.drain ops.alerts.ack ops.alerts.list ops.logs.tail
    ops.metrics.series player.kick player.message player.teleport sanction.ban.account
    sanction.ban.character sanction.mute sanction.notation.add sanction.revoke
    sanction.unmute world.broadcast world.motd.set world.restart world.save_now world.state.set
""".split())
# portal-rs/crates/admin/src/control/catalog.rs:19-42,304-318,387-393
OTHER_HELLO_OPERATIONS = frozenset("""
    admin.ledger.query admin.policy.get db.migrations.list db.status node.get
    node.list ops.overview.get player.character.get player.inventory.get player.search
    sanction.list world.get world.list staff.warning staff.notation staff.namelock
    staff.ban staff.unban
""".split())

OPT_IN_PROFILES = {
    "gpo-6": "character.deletion.status.get",
    "gpo-10": "incident.evidence.timeline.list",
    "gpo-14-a": "bazaar.custody.status.get",
    "adm-g15": "db.query.read",
}

RECORDED = {"status": 200, "body": {"status": "recorded"}}


def result_error(status, code):
    return {"status": status, "body": {"error": {"code": code, "retryable": False}}}


def game_result_error_action(reply):
    # Game 4c1055a9 crates/admin/agent/src/channel.rs:97-105,694-705.
    code = json.loads(reply["body_utf8"])["error"]["code"]
    closes = reply["status"] == 409 and code == "ADM_AGENT_SUPERSEDED"
    return "close_delivery" if closes else "retain"


def record_bare_terminal(body, work, request, db_now):
    """Apply the pinned store transition after receiver qualification."""
    # portal-rs/crates/admin/src/control/store.rs:1138-1166
    if work["recorded"] is not None and _jcs(body) == _jcs(work["recorded"]):
        return RECORDED
    # The sequence submits Rejected or Succeeded after a confirmed delivery audit.
    # portal-rs/crates/admin/src/control/store.rs:51-66,1168-1188,1553-1584
    instant = recovery._rfc3339_instant
    expires = instant(request["expires_at"])
    completed = body["completed_at"]
    reconciles = completed is not None and instant(request["issued_at"]) <= instant(completed) < expires
    if work["status"] == "expired":
        permitted = work["recorded"] is None and reconciles
    else:
        permitted = work["status"] == "delivered" and (instant(db_now) < expires or reconciles)
    if not permitted:
        # portal-rs/crates/admin/src/control/http.rs:159-161,168-172
        return result_error(409, "ADM_PRECONDITION_FAILED")
    # portal-rs/crates/admin/src/control/store.rs:1189-1208
    work.update(status=body["status"], recorded=body)
    # portal-rs/crates/admin/src/control/http.rs:550-574
    return RECORDED


def hello_response(operations, phase2_allowlist):
    # portal-rs/crates/admin/src/control/http.rs:340-368,393
    # portal-rs/crates/admin/src/control/store.rs:108-118
    for name, version in operations:
        if name in PHASE2_OPERATIONS:
            if name not in phase2_allowlist or version != 1:
                continue
        elif name not in OTHER_HELLO_OPERATIONS or version != 1:
            # portal-rs/crates/admin/src/control/http.rs:142-144,168-172
            return result_error(400, "ADM_UNKNOWN_OPERATION")
    # portal-rs/crates/admin/src/control/http.rs:409-424
    return {"status": 200, "body": {"status": "registered"}}


class Gpo0PinnedSequencesTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.http = _load(recovery.FIXTURES / "http.json")
        cls.qualification = recovery.Gpo0RecoveryContractTests()
        type(cls.qualification).setUpClass()
        cls.vector = cls.qualification.machine_vectors["prepared_bare_post_requires_attested_receipt"]
        cls.issuance = cls.qualification.authority_records["control.json"]["lookup_bare_issuance"]["response"]

    def qualified_body(self, case, delivered_epochs):
        records = self.qualification.authority_records
        policies = records["policies.json"]
        binding = policies["bare_result_binding"]
        request = None

        def authority(body):
            nonlocal request
            # http.rs:520-522 and store.rs:1594-1604 consult the delivery audit
            # after signature verification. The sequence supplies those rows.
            epochs = delivered_epochs.get((body["request_id"], body["agent_id"]), ())
            issuance, phase2 = self.qualification.check_bare_publication_authority(
                body, records, binding, delivered_epochs=epochs,
            )
            request = issuance["request"]
            self.assertTrue(phase2)
            self.assertEqual((request["operation"], request["operation_version"], request["dry_run"]),
                             ("world.state.set", 1, False))
            return request, binding["db_now"], phase2

        body, _ = receive_post(
            "results", _jcs(case["body"]), bare_result_policies=policies, result_authority=authority,
            result_store=self.qualification.validate_result_store, result_params=self.qualification.qualify_prepared_result,
        )
        return body, request, binding["db_now"]

    def post_bare_terminal(self, case, delivered_epochs, work):
        try:
            body, request, db_now = self.qualified_body(case, delivered_epochs)
        except recovery.ReceiverError as error:
            return {"status": error.response["status"], "body": json.loads(error.response["body_utf8"])}
        return record_bare_terminal(body, work, request, db_now)

    def test_bare_706_sequence_uses_the_bound_key_validity(self):
        records = deepcopy(self.qualification.authority_records)
        records["policies.json"]["key_examples"]["agent"]["validity"]["revoked"] = True
        with patch.object(self.qualification, "authority_records", records):
            with assert_stage_error(self, "Signer trust", "inactive result key"):
                self.qualified_body(self.vector["posts"]["matching_success"], {})

    def test_bare_706_sequence_refuses_before_recording(self):
        for mutation, status, code in (
            ("transaction at not_after", 403, "ADM_SIGNER_UNTRUSTED"),
            ("out of scope", 409, "ADM_AGENT_SUPERSEDED"),
        ):
            with self.subTest(mutation=mutation):
                records = deepcopy(self.qualification.authority_records)
                binding = records["policies.json"]["bare_result_binding"]
                if status == 403:
                    binding["db_now"] = "2026-11-05T12:00:21Z"
                    records["policies.json"]["key_examples"]["agent"]["validity"]["not_after"] = binding["db_now"]
                else:
                    binding["allowed_worlds"] = []
                request_id = self.issuance["request"]["request_id"]
                epochs = {(request_id, self.issuance["original_agent_id"]): (self.issuance["original_owner_epoch"],)}
                for name in self.vector["post_order"]:
                    with self.subTest(post=name):
                        work = {"status": "delivered", "recorded": None}
                        with patch.object(self.qualification, "authority_records", records):
                            response = self.post_bare_terminal(self.vector["posts"][name], epochs, work)
                        self.assertEqual(response, result_error(status, code))
                        self.assertEqual(work, {"status": "delivered", "recorded": None})

    def test_bare_706_sequence_refuses_another_agents_key(self):
        epochs = {(self.issuance["request"]["request_id"], "agent-a"): (10,)}
        for mutation in ("changed owner", "swapped records", "revoked registration"):
            records = deepcopy(self.qualification.authority_records)
            keys = records["policies.json"]["key_examples"]
            if mutation == "changed owner":
                keys["agent"]["agent_id"] = "agent-c"
            elif mutation == "swapped records":
                keys["agent"] = {**keys["successor_agent"], "key_id": keys["agent"]["key_id"]}
            else:
                keys["agent"]["validity"]["revoked"] = True
            work = {"status": "delivered", "recorded": None}
            for name in self.vector["post_order"]:
                with self.subTest(mutation=mutation, post=name):
                    case = deepcopy(self.vector["posts"][name])
                    if mutation == "swapped records":
                        case["body"]["signature"] = _sign_fixture(case["body"], "33")
                    with patch.object(self.qualification, "authority_records", records):
                        response = self.post_bare_terminal(case, epochs, work)
                    self.assertEqual(response, result_error(403, "ADM_SIGNER_UNTRUSTED"))
                    self.assertEqual(work, {"status": "delivered", "recorded": None})

    def test_bare_706_retry_at_expiry_keeps_recorded_ack(self):
        request = self.issuance["request"]
        epochs = {(request["request_id"], "agent-a"): (10,)}
        case = self.vector["posts"]["signed_rejection"]
        work = {"status": "delivered", "recorded": None}
        self.assertEqual(self.post_bare_terminal(case, epochs, work), RECORDED)
        records = deepcopy(self.qualification.authority_records)
        binding = records["policies.json"]["bare_result_binding"]
        binding["receiver_now"] = binding["db_now"] = request["expires_at"]
        with patch.object(self.qualification, "authority_records", records):
            with self.subTest(post="exact retry"):
                self.assertEqual(self.post_bare_terminal(case, epochs, work), RECORDED)
                self.assertEqual(work, {"status": "rejected", "recorded": case["body"]})
            with self.subTest(post="changed body"):
                response = self.post_bare_terminal(self.vector["posts"]["matching_success"], epochs, work)
                self.assertEqual(response, result_error(409, "ADM_PRECONDITION_FAILED"))
                self.assertEqual(work, {"status": "rejected", "recorded": case["body"]})
            with self.subTest(post="new refusal completed at expiry"):
                fresh = {"status": "delivered", "recorded": None}
                late = deepcopy(case)
                late["body"]["completed_at"] = request["expires_at"]
                late["body"]["signature"] = _sign_fixture(late["body"], "22")
                self.assertEqual(self.post_bare_terminal(late, epochs, fresh),
                                 result_error(409, "ADM_PRECONDITION_FAILED"))
                self.assertEqual(fresh, {"status": "delivered", "recorded": None})
            with self.subTest(post="new refusal completed before expiry"):
                fresh = {"status": "delivered", "recorded": None}
                self.assertEqual(self.post_bare_terminal(case, epochs, fresh), RECORDED)
                self.assertEqual(fresh, {"status": "rejected", "recorded": case["body"]})

    def test_bare_706_late_first_receipt_reconciles_expire_due(self):
        request = self.issuance["request"]
        epochs = {(request["request_id"], "agent-a"): (10,)}
        records = deepcopy(self.qualification.authority_records)
        binding = records["policies.json"]["bare_result_binding"]
        binding["receiver_now"] = binding["db_now"] = request["expires_at"]
        case = self.vector["posts"]["matching_success"]
        work = {"status": "expired", "recorded": None}
        with patch.object(self.qualification, "authority_records", records):
            self.assertEqual(self.post_bare_terminal(case, epochs, work), RECORDED)
            self.assertEqual(work, {"status": "succeeded", "recorded": case["body"]})
            self.assertEqual(self.post_bare_terminal(case, epochs, work), RECORDED)
            expiry = deepcopy(case["body"])
            expiry.update(status="expired", completed_at=request["expires_at"], result=None, effective_revision=None)
            expiry["signature"] = _sign_fixture(expiry, "22")
            original_expiry = deepcopy(expiry)
            recorded_expiry = {"status": "expired", "recorded": expiry}
            self.assertEqual(self.post_bare_terminal(case, epochs, recorded_expiry),
                             result_error(409, "ADM_PRECONDITION_FAILED"))
            self.assertEqual(recorded_expiry, {"status": "expired", "recorded": original_expiry})

    def test_bare_706_records_rejection_before_both_successes(self):
        agent = self.issuance["original_agent_id"]
        epoch = self.issuance["original_owner_epoch"]
        request_id = self.issuance["request"]["request_id"]
        # The original claimant still owns this route at its delivered epoch
        # (portal-rs/crates/admin/src/control/http.rs:522,583-595).
        epochs = {(request_id, agent): (epoch,)}
        work = {"status": "delivered", "recorded": None}
        for name in self.vector["post_order"]:
            with self.subTest(post=name):
                case = self.vector["posts"][name]
                response = self.post_bare_terminal(case, epochs, work)
                self.assertEqual(response, case["v1_response"])
                wire_case = "bare_ack" if response == RECORDED else "legacy_illegal_transition"
                fixture = self.http[wire_case]
                self.assertEqual(fixture, {"status": response["status"],
                                           "body_utf8": _jcs(response["body"]).decode()})
        rejection = self.vector["posts"]["signed_rejection"]["body"]
        self.assertEqual(work, {"status": "rejected", "recorded": rejection})
        self.assertEqual(self.post_bare_terminal(self.vector["posts"]["signed_rejection"], epochs, work), RECORDED)
        self.assertEqual(work, {"status": "rejected", "recorded": rejection})
        different_success = self.vector["posts"]["wrong_result_digest"]
        fresh_work = {"status": "delivered", "recorded": None}
        self.assertEqual(self.post_bare_terminal(different_success, epochs, fresh_work), RECORDED)
        self.assertEqual(fresh_work, {"status": "succeeded", "recorded": different_success["body"]})

    def test_bare_unknown_and_foreign_requests_close_game_delivery(self):
        case = self.vector["posts"]["matching_success"]
        foreign = {(case["body"]["request_id"], "agent-b"): (self.issuance["original_owner_epoch"],)}
        for kind, epochs in (("unknown", {}), ("foreign", foreign)):
            with self.subTest(request=kind):
                work = {"status": "delivered", "recorded": None}
                response = self.post_bare_terminal(case, epochs, work)
                negotiated = self.http[f"{kind}_dispatch"]
                self.assertEqual(negotiated, {
                    "status": 404, "body_utf8": _jcs(result_error(404, "ADM_TARGET_NOT_FOUND")["body"]).decode(),
                })
                fixture = self.http.get(f"legacy_{kind}_request", negotiated)
                self.assertEqual({"status": response["status"],
                                  "body_utf8": _jcs(response["body"]).decode()}, fixture)
                for reply, expected in ((fixture, "close_delivery"), (negotiated, "retain")):
                    self.assertEqual(game_result_error_action(reply), expected)
                self.assertEqual(work, {"status": "delivered", "recorded": None})

    def test_readme_documents_bare_retry_ack_and_closed_binding(self):
        readme = recovery.CONTRACT.with_name("README.md").read_text(encoding="utf-8")
        prose = " ".join(readme.split())
        self.assertTrue(
            'A successful bare `/results` response closes delivery only when its body is '
            '`{"status":"recorded"}`.' in prose,
            "README.md lacks the exact bare result acknowledgement requirement",
        )
        self.assertTrue("sets `retry_at` to `infinity`" in prose,
                        "README.md lacks the retained closed delivery binding")
        self.assertTrue("Other `/results` 409 responses leave the pending retry open" in prose,
                        "README.md lacks retry guidance for other bare conflicts")

    def test_readme_documents_bare_missing_audit_retry_closure(self):
        vector, case, frame = self.qualification.post_context("matching_success")
        del case["publication"]
        records = deepcopy(self.qualification.authority_records)
        compare_receipt = Mock()

        # Keep the signed result and its claimant. Remove only the audit required
        # by portal-rs/crates/admin/src/control/store.rs:1594-1604.
        del records["control.json"]["lookup_bare_issuance"]["response"]["delivered_event_id"]
        # portal-rs/crates/admin/src/control/http.rs:500-522 checks the signature
        # before delivery lookup, then exits before ownership and receipt checks.
        with self.assertRaisesRegex(recovery.ReceiverError, "missing delivered audit") as caught:
            self.qualification.compare_prepared_post(
                vector, case, frame, records, compare_receipt, negotiated=False,
            )
        compare_receipt.assert_not_called()
        self.assertEqual(caught.exception.stage, "Delivery ownership")
        reply = caught.exception.response
        error = json.loads(reply["body_utf8"])["error"]
        # portal-rs/crates/admin/src/control/http.rs:156,168-172
        self.assertEqual(reply["status"], 409)
        self.assertEqual(error, {"code": "ADM_AGENT_SUPERSEDED", "retryable": False})
        action = game_result_error_action(reply)
        self.assertEqual(action, "close_delivery")

        readme = recovery.CONTRACT.with_name("README.md").read_text(encoding="utf-8")
        retryable = json.dumps(error["retryable"])
        expected = (
            f"When the delivery audit is missing, bare `/results` returns "
            f"`{reply['status']} {error['code']}` with `retryable: {retryable}` and Game calls "
            f"`{action}` on the pending retry."
        )
        self.assertTrue(expected in " ".join(readme.split()),
                        "README.md lacks the modeled bare missing-audit retry closure")

    def test_opt_in_hello_profiles_fit_pinned_catalogue(self):
        for profile, operation in OPT_IN_PROFILES.items():
            with self.subTest(profile=profile):
                path = recovery.CONTRACT.with_name(f"{profile}.md")
                doc = path.read_text(encoding="utf-8")
                compatible = "admin.policy.get", 1
                # A documented opt-in policy entry is advertised when its scope
                # is configured (Game 4c1055a9 channel.rs:146-218).
                omitted = f"Omit `{operation}` from the agent policy for the pinned Platform receiver." in doc
                advertised = [compatible]
                if not omitted or f'[operations."{operation}"]' in doc:
                    advertised.append((operation, 1))
                self.assertEqual(hello_response(advertised, PHASE2_OPERATIONS),
                                 {"status": 200, "body": {"status": "registered"}})
                # The pin skips a known phase-2 entry outside the allowlist,
                # while an unknown entry aborts registration even alongside known entries.
                self.assertEqual(hello_response([compatible, ("world.state.set", 1)], ()),
                                 {"status": 200, "body": {"status": "registered"}})
                self.assertEqual(hello_response([compatible, (operation, 1)], ()),
                                 result_error(400, "ADM_UNKNOWN_OPERATION"))

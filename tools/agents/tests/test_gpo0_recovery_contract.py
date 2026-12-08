"""Check GPO-0 recovery decision tables against the contract's sequence vectors."""

import base64
import hashlib
import json
import re
import subprocess
import unicodedata
import unittest
from calendar import monthrange
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

from tools.agents.tests import test_gpo0_disposition_fixtures as disposition_fixtures
from tools.agents.tests.test_gpo0_disposition_fixtures import (
    _assert_disposition_proof,
    _b64,
    _check_schema,
    _digest,
    _jcs,
    _sign_fixture,
    _unb64,
)
from tools.agents.tests.test_gpo0_error_stage_conformance import (
    RESULT_WIRE_LIMIT,
    _ADVERTISED_V1,
    ReceiverError,
    assert_stage_error,
    authenticate_publication_session,
    check_result_ingress,
    receive_post,
    require_current_route_owner,
    trusted_registry_key,
    visible_original_dispatch_refs,
)
from tools.agents.tests.test_gpo0_publication_signatures import verify_control_exchange_signature, verify_signed_object

ROOT = Path(__file__).resolve().parents[3]
CONTRACT = ROOT / "docs/contracts/admin-control/v1/delivery-dispositions.md"
FIXTURES = CONTRACT.parent / "fixtures/delivery-dispositions"
RESULT_STORE_LIMIT = 1_048_576


def _canonical_json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def _signature_message(signed):
    return _jcs({key: value for key, value in signed.items() if key != "signature"})


def _corrupt_signature(signed):
    signature = _unb64(signed["signature"])
    signed["signature"] = _b64(bytes([signature[0] ^ 1]) + signature[1:])


def _sign_with_original_fixture_key(signed):
    with TemporaryDirectory() as directory:
        key = Path(directory) / "agent-a.pkcs8"
        message = Path(directory) / "message"
        # Ed25519 PKCS#8 wrapper around the contract's synthetic agent-a seed.
        key.write_bytes(bytes.fromhex("302e020100300506032b657004220420" + "22" * 32))
        message.write_bytes(_signature_message(signed))
        signature = subprocess.check_output([
            "openssl", "pkeyutl", "-sign", "-rawin", "-keyform", "DER",
            "-inkey", str(key), "-in", str(message),
        ])
    signed["signature"] = _b64(signature)


def _rebind_result_proof(case):
    publication = case["publication"]
    proof = publication["proof"]
    case["body_sha256"] = proof["body_sha256"] = _digest(_jcs(case["body"]))
    _sign_with_original_fixture_key(proof)
    publication["header_base64url"] = _b64(_jcs(proof))


def _check_historical_settlement_proof(exchanges, policies):
    recovery = exchanges["recover_bare_disposition"]
    request = recovery["request"]
    dispatch = exchanges["bridge_bare_delivery"]["response"]
    _assert_disposition_proof(recovery.get("publication", {}), recovery["frame"], dispatch,
                              request["publisher_agent_id"], request["publishing_epoch"],
                              policies=policies, now=recovery["db_now"],
                              signature_label="historical proof")

    assert verify_control_exchange_signature(recovery, "recovery", policies), "invalid control signature"
    publication = recovery["publication"]
    proof = publication["proof"]
    assert proof["contract"] == "oteryn.admin-publication.v1", "historical proof contract mismatch"
    assert proof["body_sha256"] == _digest(_jcs(recovery["frame"])), "historical proof body mismatch"
    assert publication["header_base64url"] == _b64(_jcs(proof)), "historical proof header mismatch"
    # The contract assigns the 706 successor to agent-b/11 and publishes its test key.
    assert (proof["publisher_agent_id"], proof["publishing_epoch"]) == ("agent-b", 11)


def _authority_record(records, ref):
    assert isinstance(ref, str), f"publication authority: invalid reference {ref!r}"
    filename, separator, pointer = ref.partition("#/")
    assert separator and pointer, f"publication authority: invalid reference {ref!r}"
    record = records.get(filename)
    for field in pointer.split("/"):
        if not isinstance(record, dict) or field not in record:
            raise AssertionError(f"publication authority: unresolved reference {ref!r}")
        record = record[field]
    assert isinstance(record, dict), f"publication authority: invalid record at {ref!r}"
    return record


def _enforce_integer_formats(schema):
    # The pinned receiver promotes these annotations to numeric constraints.
    if isinstance(schema, dict):
        bounds = {
            "uint16": (0, 2**16 - 1),
            "uint32": (0, 2**32 - 1),
            "int32": (-2**31, 2**31 - 1),
        }.get(schema.get("format"))
        if bounds is not None:
            schema.setdefault("minimum", bounds[0])
            schema.setdefault("maximum", bounds[1])
        for value in schema.values():
            _enforce_integer_formats(value)
    elif isinstance(schema, list):
        for value in schema:
            _enforce_integer_formats(value)


def _rfc3339_instant(stamp):
    # time 0.3.55 consumes exactly one UTF-8 byte as the separator.
    match = re.fullmatch(
        r"([0-9]{4})(-[0-9]{2}-[0-9]{2})[\x00-\x7f]([0-9]{2}:[0-9]{2}):([0-5][0-9]|60)"
        r"(?:\.([0-9]+))?([Zz]|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])",
        stamp,
    )
    if match is None:
        raise ValueError("expected RFC3339 date, time with seconds, and offset")
    year, month_day, minute, second, fraction, offset = match.groups()
    leap_second = second == "60"
    second = "59" if leap_second else second
    # Use an equivalent Gregorian cycle so datetime can handle year 0000
    # and UTC offsets that cross the ends of Python's supported year range.
    cycle, year_in_cycle = divmod(int(year) - 2000, 400)
    date = f"{2000 + year_in_cycle}{month_day}"
    instant = datetime.fromisoformat(f"{date}T{minute}:{second}{offset.upper()}").astimezone(timezone.utc)
    utc_day = instant.toordinal() + cycle * 146_097
    utc_second = utc_day * 86_400 + instant.hour * 3600 + instant.minute * 60 + instant.second
    if leap_second:
        # The receiver represents a leap second as the last nanosecond of its UTC month.
        if (instant.hour, instant.minute, instant.day) != (23, 59, monthrange(instant.year, instant.month)[1]):
            raise ValueError("invalid RFC3339 leap second")
        return utc_second, 999_999_999
    return utc_second, int((fraction or "").ljust(9, "0")[:9])


def _require_valid_result(condition, reason, *, stage="Params"):
    if not condition:
        raise ReceiverError(stage, reason)


class Gpo0RecoveryContractTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.contract = CONTRACT.read_text(encoding="utf-8")
        cls.machine_vectors = json.loads((FIXTURES / "recovery.json").read_text(encoding="utf-8"))
        cls.wire = json.loads((FIXTURES / "wire.json").read_text(encoding="utf-8"))
        cls.http = json.loads((FIXTURES / "http.json").read_text(encoding="utf-8"))
        cls.authority_records = {
            "wire.json": cls.wire,
            **{
                name: json.loads((FIXTURES / name).read_text(encoding="utf-8"))
                for name in ("policies.json", "control.json")
            },
        }
        cls.result_schema = json.loads((CONTRACT.parent / "result.schema.json").read_text(encoding="utf-8"))
        cls.world_state_result_schema = json.loads(
            (CONTRACT.parent / "world.state.set.result.schema.json").read_text(encoding="utf-8")
        )
        cls.game_error_codes = set(cls.result_schema["$defs"]["ErrorCode"]["enum"])
        qualification = cls.machine_vectors["prepared_bare_post_requires_attested_receipt"]["qualification"]
        cls.result_schema["$defs"]["ErrorCode"]["enum"] = qualification["error_codes"]
        _enforce_integer_formats(cls.result_schema)
        _enforce_integer_formats(cls.world_state_result_schema)
        cls.schema = json.loads((FIXTURES / "contract.schema.json").read_text(encoding="utf-8"))["$defs"]

    def vector(self, name):
        _, heading, section = self.contract.partition("### Recovery sequence vectors\n")
        self.assertTrue(heading, "missing recovery sequence vectors")
        block = re.search(r"^```json\n(.*?)\n```$", section, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(block, "missing recovery sequence JSON")
        vectors = json.loads(block[1])
        header = section[:block.start()]
        digest = _digest(_canonical_json(vectors))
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
        frame = self.check_frame(vector)
        self.check_disposition_posts(vector)
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(
            self, frame["payload"], policies=self.authority_records["policies.json"],
        )
        publications = self.wire[vector["dispatch_ref"]]["publication"]
        matches = [entry for entry in publications
                   if (entry["proof"]["publisher_agent_id"], entry["proof"]["publishing_epoch"]) == ("agent-a", 10)]
        self.assertEqual(len(matches), 1, "lost-ack retry requires the original agent-a/10 proof")
        dispatch = self.wire[vector["dispatch_ref"]]["poll_item"]["assignment"]
        _assert_disposition_proof(matches[0], frame, dispatch, "agent-a", 10,
                                  policies=self.authority_records["policies.json"])
        proof = matches[0]["proof"]
        self.assertEqual(proof["purpose"], "disposition")
        self.assertEqual(proof["body_sha256"], vector["frame_sha256"])
        for field in ("dispatch_ref", "route", "request_fingerprint"):
            self.assertEqual(proof[field], frame[field])

    def test_recovery_traces_refuse_revoked_evidence(self):
        records = deepcopy(self.authority_records)
        records["policies.json"]["key_examples"]["control"]["validity"]["revoked"] = True
        for check in (self.test_ack_lost_after_accept, self.test_rollover_between_ingress_and_staging):
            with self.subTest(trace=check.__name__), patch.object(self, "authority_records", records):
                with self.assertRaisesRegex(AssertionError, "invalid historical evidence signature"):
                    check()

    def test_rollover_trace_uses_each_control_acceptance_clock(self):
        records = deepcopy(self.authority_records)
        policies = records["policies.json"]
        cutoff = "2026-11-05T12:00:20Z"
        policies["key_examples"]["control"]["validity"]["not_after"] = cutoff
        with patch.object(self, "authority_records", records):
            self.test_rollover_between_ingress_and_staging()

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
        frame = self.check_frame(vector)
        self.check_disposition_posts(vector)
        policies = self.authority_records["policies.json"]
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(
            self, frame["payload"], policies=policies,
        )
        self.assertIn("recover_disposition", vector)
        exchange = vector["recover_disposition"]
        self.assertTrue(_check_schema(exchange, self.schema["recover_disposition_exchange"], self.schema),
                        "rollover recovery exchange must match the contract schema")
        request = exchange["request"]
        statement = request["recovery"]
        continuation = self.authority_records["control.json"]["continue_ingress"]
        for accepted, member in ((continuation, "ingress"), (exchange, "recovery")):
            self.assertTrue(verify_control_exchange_signature(accepted, member, policies),
                            "invalid control signature")
        self.assertEqual(statement["body_sha256"], vector["frame_sha256"])
        for field in ("dispatch_ref", "route", "request_fingerprint", "disposition_id"):
            self.assertEqual(statement[field], frame[field])
        self.assertEqual(request["publishing_epoch"], vector["publisher_epoch"])
        expected = {
            "purpose": "disposition", "publisher_agent_id": request["publisher_agent_id"],
            "publishing_epoch": request["publishing_epoch"], "body_sha256": statement["body_sha256"],
            "dispatch_ref": frame["dispatch_ref"], "route": frame["route"],
            "request_fingerprint": frame["request_fingerprint"],
        }
        item = self.wire[vector["dispatch_ref"]]
        matches = [entry for entry in item["publication"]
                   if all(entry["proof"][field] == value for field, value in expected.items())]
        self.assertTrue(matches, "rollover recovery requires a successor disposition proof for the staged frame")
        publisher = request["publisher_agent_id"], request["publishing_epoch"]
        for publication in matches:
            _assert_disposition_proof(publication, frame, item["poll_item"]["assignment"], *publisher,
                                      policies=policies)

    def bare_post_decision(self, fence, settlement, agreement, body, recorded_body):
        recorded_agreement = "not_recorded"
        if recorded_body is not None:
            recorded_agreement = "matches" if _canonical_json(body) == _canonical_json(recorded_body) else "differs"
        return self.rule("Bare mapping fence", (fence, settlement, agreement, recorded_agreement))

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
        prepared = self.vector("prepared_bare_post_requires_attested_receipt")
        self.assertEqual(vector["post_body_sha256"], prepared["posts"]["matching_success"]["body_sha256"])
        body = prepared["posts"]["matching_success"]["body"]
        recorded_body = vector["recorded_body"]
        self.assertEqual(recorded_body, body)
        outcomes = [
            self.bare_post_decision(
                vector["fence"], state, "matches", body,
                recorded_body if state == "matching_bare_terminal" else None,
            )
            for state in vector["post_states"]
        ]
        self.assertEqual([outcome for outcome, _ in outcomes], ["settle_and_link", "stored_ack"])
        self.assertEqual([outcome for outcome, _ in outcomes], vector["post_outcomes"])
        self.assertEqual(sum(int(delta) for _, delta in outcomes), 1)
        self.assertEqual(vector["terminal_transitions"], 1)
        self.assertEqual(
            self.bare_post_decision("confirmed", "unsettled", "matches", body, None), ("fenced", "0"),
        )
        self.assertEqual(
            self.rule("Disposition settlement", ("matching_bare_terminal",)),
            ("record_recovery_ack", "0"),
        )

    def test_prepared_bare_post_requires_attested_receipt(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        self.check_prepared_bare_post_requires_attested_receipt(vector)

    def test_706_resigned_rejection_with_rfc3339_variants_reaches_comparison(self):
        for completed_at in (
            "2026-11-05 12:00:00Z",
            "2026-11-05t12:00:00.1234567890z",
            "2026-11-05_12:00:00Z",
        ):
            with self.subTest(completed_at=completed_at):
                vector = deepcopy(self.vector("prepared_bare_post_requires_attested_receipt"))
                case = vector["posts"]["signed_rejection"]
                case["body"]["completed_at"] = completed_at
                _sign_with_original_fixture_key(case["body"])
                _rebind_result_proof(case)
                self.check_prepared_bare_post_requires_attested_receipt(vector)

    def check_prepared_bare_post_requires_attested_receipt(self, vector):
        frame = self.check_frame(vector["attested_history"])
        evidence = frame["payload"]["evidence"]
        receipt_bytes = _unb64(frame["payload"]["receipt_base64url"])
        receipt = disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(
            self, frame["payload"], policies=self.authority_records["policies.json"],
            world_state_result_schema=self.world_state_result_schema,
        )
        self.assertEqual(receipt_bytes, _jcs(receipt), "historical node receipt canonical bytes")
        definitions = json.loads((FIXTURES / "node-admin.reply.schema.json").read_text(encoding="utf-8"))["$defs"]
        definitions.update(self.world_state_result_schema["$defs"], WorldStateResult=self.world_state_result_schema)
        self.assertTrue(_check_schema(receipt, definitions["NodeReceipt"], definitions), "historical node receipt schema")
        self.assertRegex(receipt["completed_at"], r"\.[0-9]{6}Z\Z")

        self.assertEqual(_digest(receipt_bytes), evidence["receipt_sha256"])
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
        result_digest = _digest(_canonical_json(receipt["result"]["result"]))
        self.assertEqual(result_digest, vector["attested_result_sha256"])

        settlement = "unsettled"
        recorded_body = None
        terminal_transitions = 0
        self.assertEqual(vector["post_order"], ["signed_rejection", "wrong_result_digest", "matching_success"])
        def compare_receipt(body, actual_digest):
            self.assertEqual(
                {key: body[key] for key in ("request_id", "admin_operation_id", "agent_id")},
                {key: expected_fields[key] for key in ("request_id", "admin_operation_id", "agent_id")},
            )
            fields_match = all(body[key] == value for key, value in expected_fields.items())
            agreement = "matches" if fields_match and actual_digest == result_digest else "mismatch"
            return fields_match, agreement

        for name in vector["post_order"]:
            case = vector["posts"][name]
            with self.subTest(case=name):
                body = case["body"]
                fields_match, agreement = self.compare_prepared_post(
                    vector, case, frame, self.authority_records, compare_receipt,
                )
                self.assertEqual(agreement, case["receipt_agreement"])
                decision, delta = self.bare_post_decision("prepared", settlement, agreement, body, recorded_body)
                self.assertEqual((decision, int(delta)), (case["decision"], case["terminal_transitions"]))
                terminal_transitions += int(delta)
                if decision == "settle_and_link":
                    settlement = "matching_bare_terminal"
                    recorded_body = body
                self.assertEqual(settlement, case["settlement_after"])
                self.assertEqual(vector["dispatch_ref"], case["dispatch_ref_after"])
                if name == "signed_rejection":
                    legacy = {"status": 200, "body": {"status": "recorded"}}
                else:
                    legacy = {"status": 409, "body": {
                        "error": {"code": "ADM_PRECONDITION_FAILED", "retryable": False},
                    }}
                self.assertEqual(case["v1_response"], legacy)
                if name == "signed_rejection":
                    self.assertEqual(body["status"], "rejected")
                elif name == "wrong_result_digest":
                    self.assertTrue(fields_match)
                    self.assertNotEqual(case["result_sha256"], result_digest)
                if agreement == "mismatch":
                    error = {"error": {"code": "ADM_IDEMPOTENCY_CONFLICT", "retryable": False}}
                    self.assertEqual(case["response"], {"status": 422, "body": error})
                    self.assertEqual(case["fence_after"], "prepared")
                    self.assertEqual(self.rule("Disposition settlement", (settlement,)), ("settle", "1"))
                else:
                    self.assertEqual(case["response"], {"status": 200, "body": {"status": "recorded"}})
        self.assertEqual(terminal_transitions, 1)

    def check_prepared_dispatch(self, vector, frame, records, hello):
        state = vector["negotiated"]
        owners, issuance, audit, bridge = (
            _authority_record(records, state[field]) for field in (
                "route_owners_ref", "issuance_ref", "signing_audit_ref", "bridge_ref",
            )
        )
        request = issuance["request"]
        evidence = frame["payload"]["evidence"]
        agent = evidence["original_agent_id"]
        epoch = evidence["original_owner_epoch"]
        world = request["target"]["world_id"]
        route = f"world/{world}"
        fingerprint = _digest(_jcs(request))
        self.assertIn(world, hello["world_scope"], "publication authority: route scope")
        self.assertEqual((frame["route"], evidence["route"]), (route, route),
                         "publication authority: original route")
        require_current_route_owner(owners, route, (agent, epoch))
        self.assertEqual(
            (state["method"], state["path"], state["expected_publication_authority"]),
            ("POST", "/internal/v1/admin-control/results", "original_publication_fence"),
            "publication authority: original result endpoint",
        )
        if state["settlement_before"] == "matching_bare_terminal":
            self.assertIn(state["fence_before"], ("prepared", "confirmed"), "publication authority: mapping fence")
            self.assertIs(state["install_confirmed"], state["fence_before"] == "confirmed",
                          "publication authority: install confirmation")
            self.assertEqual(state["work_status_before"], "Succeeded", "publication authority: settled original work")
            self.assertEqual(len(state["results_before"]), 1, "publication authority: recorded terminal result")
            self.assertEqual(state["results_before"][0]["status"], "succeeded",
                             "publication authority: successful terminal result")
        else:
            self.assertEqual(
                (state["fence_before"], state["settlement_before"], state["work_status_before"], state["results_before"]),
                ("prepared", "unsettled", "Delivered", []),
                "publication authority: eligible original work",
            )
            self.assertIs(state["install_confirmed"], False, "publication authority: install already confirmed")
        self.assertIsNone(state["delivery_admission_generation"], "publication authority: fabricated generation")
        self.assertEqual(
            (request["request_id"], request["admin_operation_id"], request["operation"],
             request["operation_version"], fingerprint, issuance["original_agent_id"], issuance["original_owner_epoch"]),
            (evidence["original_request_id"], evidence["admin_operation_id"], "world.state.set",
             1, evidence["original_request_fingerprint"], agent, epoch),
            "publication authority: original signed request",
        )
        self.assertEqual(audit, {
            "actor": request["actor"]["admin_id"], "action": "admin.control.phase2.signed",
            "target": request["request_id"], "before": None, "after": None, "request_id": request["request_id"],
        }, "publication authority: original signing audit")
        self.assertEqual(bridge["request"], {
            "kind": "bridge_bare_delivery", "delivered_event_id": issuance["delivered_event_id"],
            **frame["payload"],
        }, "publication authority: bridge source evidence")
        self.assertEqual(bridge["response"], {
            "dispatch_ref": vector["dispatch_ref"], "request_fingerprint": fingerprint,
            "route": route, "original_agent_id": agent, "original_owner_epoch": epoch,
        }, "publication authority: original publication fence")
        return bridge["response"], request

    def check_bare_publication_authority(self, body, records, binding, *, delivered_epochs=None):
        # portal-rs/crates/admin/src/control/http.rs:520-522
        # portal-rs/crates/admin/src/control/store.rs:1594-1604
        issuance = records["control.json"].get("lookup_bare_issuance", {}).get("response", {})
        request = issuance.get("request", {})
        agent, epoch = issuance.get("original_agent_id"), issuance.get("original_owner_epoch")
        _require_valid_result(
            (body["request_id"], body["agent_id"]) == (request.get("request_id"), agent)
            and issuance.get("delivered_event_id") and epoch is not None
            and (delivered_epochs is None or delivered_epochs == (epoch,)),
            "publication authority: missing delivered audit for request and claimant",
            stage="Delivery ownership",
        )
        # portal-rs/crates/admin/src/control/http.rs:522,583-593
        route = f"world/{request['target']['world_id']}"
        owner = _authority_record(records, "policies.json#/route_owners").get(route)
        _require_valid_result(
            owner == {"agent_id": agent, "owner_epoch": epoch},
            "publication authority: bare route owner", stage="Delivery ownership",
        )
        # portal-rs/crates/admin/src/control/http.rs:523-530,98-107
        for target, scope in (("world_id", "allowed_worlds"), ("node_id", "allowed_nodes")):
            value = request["target"][target]
            _require_valid_result(
                value is None or value in binding[scope],
                "publication authority: bare target outside authenticated scope", stage="Delivery ownership",
            )

        # portal-rs/crates/admin/src/control/store.rs:1607-1612
        # portal-rs/crates/admin/src/control/http.rs:531-534
        audit = records["wire.json"]["704"].get("historical_signing_audit", {})
        phase2 = (audit.get("request_id"), audit.get("action")) == (
            request["request_id"], "admin.control.phase2.signed",
        )
        # portal-rs/crates/admin/src/control/result_schema.rs:126-139
        # portal-rs/crates/admin/src/control/catalog.rs:11-42,304-318,387-394
        qualified_read = (request["kind"] == "query" and not request["dry_run"]
                          and request["operation_version"] == 1
                          and request["operation"] in _ADVERTISED_V1
                          and not request["operation"].startswith("staff."))
        _require_valid_result(
            phase2 or qualified_read, "missing phase-2 signing audit for an operation outside qualified reads",
            stage="Operation",
        )
        return issuance, phase2

    def check_bare_prepared_mapping(self, vector, frame, records, issuance):
        request = issuance["request"]
        agent, epoch = issuance["original_agent_id"], issuance["original_owner_epoch"]
        route = f"world/{request['target']['world_id']}"
        # The prepared mapping is a contract extension after the bare delivery lookup.
        bridge = _authority_record(records, "control.json#/bridge_bare_delivery")
        self.assertEqual(bridge["request"], {
            "kind": "bridge_bare_delivery", "delivered_event_id": issuance["delivered_event_id"],
            **frame["payload"],
        }, "publication authority: bare bridge source")
        dispatch = bridge["response"]
        self.assertEqual(dispatch, {
            "dispatch_ref": vector["dispatch_ref"], "request_fingerprint": _digest(_jcs(request)),
            "route": route, "original_agent_id": agent, "original_owner_epoch": epoch,
        }, "publication authority: bare prepared mapping")

    def compare_prepared_post(self, vector, case, frame, records, compare_receipt, *, negotiated=True):
        wire_body = case["wire_body"] if "wire_body" in case else _jcs(case["body"])
        state = vector.get("negotiated", {}) if negotiated else {}
        policies = records["policies.json"]
        issuance = hello = None

        def publication_authority():
            nonlocal hello
            self.assertIn("negotiated", vector, "publication authority: missing negotiated state")
            hello = _authority_record(records, state["hello_ref"])
            environment = frame["payload"]["evidence"]["issuer"].removeprefix("platform/")
            return authenticate_publication_session(
                hello, policies["key_examples"], claimant=state["authenticated_agent_id"], environment=environment,
                generation=state["current_admission_generation"],
                now=state["db_now"],
            )

        def dispatch_visibility(publisher):
            bridge = _authority_record(records, "control.json#/bridge_bare_delivery/response")
            return bridge, visible_original_dispatch_refs(records["wire.json"], bridge, publisher,
                                                          hello.get("world_scope"))

        def authority(body):
            nonlocal issuance
            if not negotiated:
                binding = policies["bare_result_binding"]
                issuance, phase2 = self.check_bare_publication_authority(body, records, binding)
                return issuance["request"], binding["db_now"], phase2
            dispatch, request = self.check_prepared_dispatch(vector, frame, records, hello)
            _require_valid_result(
                (body["request_id"], body["admin_operation_id"], body["agent_id"]) ==
                (request["request_id"], request["admin_operation_id"], dispatch["original_agent_id"]),
                "publication authority: result IDs and claimant",
            )
            return request, state["db_now"], True

        body, body_digest = receive_post(
            "results", wire_body, negotiated=negotiated, publication=case.get("publication"),
            claimant=state.get("authenticated_agent_id"),
            publication_authority=publication_authority, dispatch_visibility=dispatch_visibility,
            bare_result_policies=policies, result_authority=authority,
            result_params=self.qualify_prepared_result, result_store=self.validate_result_store,
        )
        if not negotiated:
            self.check_bare_prepared_mapping(vector, frame, records, issuance)
        if body["status"] in ("accepted", "in_progress"):
            stage = "Precondition" if negotiated else "Legacy precondition"
            raise ReceiverError(stage, "prepared mapping forbids progress publication")
        self.assertEqual(body_digest, case["body_sha256"])
        result_digest = _digest(_canonical_json(body["result"]))
        self.assertEqual(result_digest, case["result_sha256"])
        if negotiated and state["settlement_before"] == "matching_bare_terminal":
            recorded_body, = state["results_before"]
            if _jcs(body) != _jcs(recorded_body):
                raise ReceiverError("Precondition", "original result already settled")
            self.assertIs(case.get("receipt_comparison_reached"), False,
                          "receipt comparison flag disagrees with the observed path")
            return {"status": 200, "body": {"status": "recorded"}}
        agreement = compare_receipt(body, result_digest)
        self.assertIs(case.get("receipt_comparison_reached"), True,
                      "receipt comparison flag disagrees with the observed path")
        return agreement

    def qualify_prepared_result(self, body, request, db_now, *, frame_only=False):
        # portal-rs/crates/admin/src/control/result_schema.rs:193-231
        invalid = "result qualification"
        _require_valid_result(
            (body["request_id"], body["admin_operation_id"]) == (request["request_id"], request["admin_operation_id"]),
            f"{invalid}: result IDs do not match the stored request",
        )
        _require_valid_result(
            _check_schema({**body, "result": None}, self.result_schema, self.result_schema["$defs"]),
            "typed result envelope does not match the ADM result schema",
        )
        _require_valid_result(body["dry_run_preview"] is None, f"{invalid}: live command forbids a dry-run preview")
        completed = None
        if body["completed_at"] is not None:
            try:
                completed = _rfc3339_instant(body["completed_at"])
            except (ValueError, OverflowError) as exc:
                raise ReceiverError("Params", f"{invalid}: invalid RFC3339 completion") from exc
            issued = _rfc3339_instant(request["issued_at"])
            # Whole-second Game completions can share a fractional issuance's second.
            _require_valid_result(
                completed >= issued or completed == (issued[0], 0),
                f"{invalid}: completion is before issuance",
            )
            _require_valid_result(completed <= _rfc3339_instant(db_now),
                                  f"{invalid}: completion is after the fixture clock")

        status, result, error, progress = (body[key] for key in ("status", "result", "error", "progress"))
        if status == "succeeded":
            # 706 is a live world.state.set v1 command in Delivered, without prior admission.
            _require_valid_result(completed is not None, f"{invalid}: success requires a completion time")
            _require_valid_result(completed < _rfc3339_instant(request["expires_at"]),
                                  f"{invalid}: success completed at or after expiry")
        if frame_only:
            return
        # portal-rs/crates/admin/src/control/result_schema.rs:143-190,253-285
        if status == "succeeded":
            _require_valid_result(error is None, f"{invalid}: success forbids an error")
            _require_valid_result(progress is None, f"{invalid}: success forbids progress")
            schema = self.world_state_result_schema
            _require_valid_result(_check_schema(result, schema, schema["$defs"]),
                                  f"{invalid}: world-state result does not match the stored operation schema")
            _require_valid_result(result["state"] == request["params"]["state"],
                                  f"{invalid}: state must match the request")
        elif status in ("accepted", "in_progress"):
            _require_valid_result(error is None and result is None and completed is None,
                                  f"{invalid}: nonterminal status forbids an error, result, or completion")
            if status == "accepted":
                _require_valid_result(progress is None, f"{invalid}: accepted status forbids progress")
            else:
                _require_valid_result(
                    progress is not None and 0 < progress["of"] and progress["step"] <= progress["of"],
                    f"{invalid}: invalid progress",
                )
        else:
            if status == "rejected":
                _require_valid_result(error is not None, f"{invalid}: rejection requires an error")
            elif status == "failed":
                _require_valid_result(error is not None, f"{invalid}: failure requires an error")
            _require_valid_result(result is None, f"{invalid}: terminal refusal forbids a result")
            _require_valid_result(progress is None, f"{invalid}: terminal refusal forbids progress")

    def validate_result_store(self, body):
        # portal-rs/crates/admin/src/control/store.rs:1062-1079,1409-1419
        agent = body["agent_id"]
        _require_valid_result(
            body["request_id"] != "00000000-0000-0000-0000-000000000000"
            and agent.strip() and len(agent.encode("utf-8")) <= 128
            and not any(unicodedata.category(char) == "Cc" for char in agent),
            "invalid result request or agent ID", stage="Store",
        )
        if body["error"] is not None:
            _require_valid_result(
                re.fullmatch(r"ADM_[A-Z0-9_]{1,100}", body["error"]["code"]),
                "invalid store result error code", stage="Store",
            )
        _require_valid_result(
            len(_canonical_json(body)) <= RESULT_STORE_LIMIT,
            "compact result payload exceeds 1 MiB", stage="Store",
        )
        ledger = body["game_ledger_id"]
        if ledger is not None:
            _require_valid_result(
                ledger.strip() and len(ledger.encode("utf-8")) <= 256
                and not any(unicodedata.category(char) == "Cc" for char in ledger),
                "invalid game_ledger_id", stage="Store",
            )

    def post_context(self, name):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        return vector, deepcopy(vector["posts"][name]), self.check_frame(vector["attested_history"])

    def assert_post_refused_before_comparison(self, vector, case, frame, stage, reason, *, negotiated=True):
        compare_receipt = Mock(return_value=(False, "mismatch"))
        with assert_stage_error(self, stage, reason):
            self.compare_prepared_post(
                vector, case, frame, self.authority_records, compare_receipt, negotiated=negotiated,
            )
        compare_receipt.assert_not_called()

    def test_706_rejects_invalid_ledger_before_comparison(self):
        vector, _, frame = self.post_context("signed_rejection")
        for ledger in ("", " \u2003", "ledger\x00", "ledger\u0085", "é" * 128 + "x"):
            with self.subTest(ledger=ledger):
                case = deepcopy(vector["posts"]["signed_rejection"])
                case["body"]["game_ledger_id"] = ledger
                _sign_with_original_fixture_key(case["body"])
                _rebind_result_proof(case)
                self.assert_post_refused_before_comparison(
                    vector, case, frame, "Store", "invalid game_ledger_id",
                )

    def exact_limit_post(self):
        vector, case, frame = self.post_context("signed_rejection")
        body = case["body"]
        body["game_ledger_id"] = "é" * 128
        # Count the whole signed envelope, using a multibyte message to pin the byte limit.
        remaining = RESULT_WIRE_LIMIT - len(_jcs(body)) + len(body["error"]["message"].encode("utf-8"))
        body["error"]["message"] = "é" * (remaining // 2) + "x" * (remaining % 2)
        _sign_with_original_fixture_key(body)
        _rebind_result_proof(case)
        self.assertEqual(len(_jcs(body)), 1_048_576)
        return vector, case, frame

    def test_706_rejects_oversized_wire_body_at_ingress(self):
        vector, case, frame = self.exact_limit_post()
        case["body"]["error"]["message"] += "x"
        _sign_with_original_fixture_key(case["body"])
        _rebind_result_proof(case)
        self.assertEqual(len(_jcs(case["body"])), 1_048_577)
        with assert_stage_error(self, "Ingress guard", "wire body exceeds"):
            check_result_ingress(_jcs(case["body"]), guard_only=True)
        for negotiated in (False, True):
            with self.subTest(negotiated=negotiated):
                self.assert_post_refused_before_comparison(
                    vector, case, frame, "Ingress body limit", "wire body exceeds", negotiated=negotiated,
                )

    def test_706_rejects_whitespace_beyond_wire_limit(self):
        vector, case, frame = self.exact_limit_post()
        for negotiated in (False, True):
            with self.subTest(negotiated=negotiated):
                compare_receipt = Mock(return_value=(False, "mismatch"))
                self.compare_prepared_post(
                    vector, case, frame, self.authority_records, compare_receipt, negotiated=negotiated,
                )
                compare_receipt.assert_called_once()

        case["wire_body"] = _jcs(case["body"]) + b" "
        self.assertEqual(len(case["wire_body"]), 1_048_577)
        self.assertEqual(json.loads(case["wire_body"]), case["body"])
        for negotiated in (False, True):
            with self.subTest(negotiated=negotiated):
                self.assert_post_refused_before_comparison(
                    vector, case, frame, "Ingress body limit", "wire body exceeds", negotiated=negotiated,
                )

    def test_706_results_rejects_invalid_outer_publication_encoding(self):
        vector, case, frame = self.post_context("matching_success")
        case["publication"]["header_base64url"] += "!!!!"
        self.assert_post_refused_before_comparison(
            vector, case, frame, "Outer header decode", "invalid publication header encoding",
        )

    def test_706_results_reject_duplicate_json_before_signature(self):
        for negotiated in (False, True):
            for member in (b'"status":"failed",', b'"status":"succeeded",'):
                with self.subTest(negotiated=negotiated, member=member):
                    vector, case, frame = self.post_context("matching_success")
                    case["wire_body"] = b"{" + member + _jcs(case["body"])[1:]
                    self.assert_post_refused_before_comparison(
                        vector, case, frame, "Params", "duplicate JSON member", negotiated=negotiated,
                    )

    def test_706_results_reject_untyped_json_before_signature(self):
        for negotiated in (False, True):
            for field, replacement in (
                ("signature", ...), ("signature", 7), ("audit_event_ids", ...),
                ("agent_build", 7), ("effective_revision", ...),
            ):
                with self.subTest(negotiated=negotiated, field=field, replacement=replacement):
                    vector, case, frame = self.post_context("matching_success")
                    _corrupt_signature(case["body"])
                    if replacement is ...:
                        del case["body"][field]
                    else:
                        case["body"][field] = replacement
                    self.assert_post_refused_before_comparison(
                        vector, case, frame, "Params", "typed result envelope", negotiated=negotiated,
                    )

    def test_706_results_reject_oversized_header_before_outer_decode(self):
        vector, case, frame = self.post_context("matching_success")
        case["publication"]["header_base64url"] = "!" * 2048
        self.assert_post_refused_before_comparison(
            vector, case, frame, "Outer header decode", "invalid publication header encoding",
        )
        case["publication"]["header_base64url"] += "!"
        self.assert_post_refused_before_comparison(
            vector, case, frame, "Ingress body limit", "publication header exceeds 2048 bytes",
        )

    def test_706_bare_refuses_unknown_or_foreign_delivery(self):
        vector, case, frame = self.post_context("matching_success")
        for foreign in (False, True):
            with self.subTest(foreign=foreign):
                records = deepcopy(self.authority_records)
                changed = deepcopy(case)
                if foreign:
                    records["control.json"]["lookup_bare_issuance"]["response"]["original_agent_id"] = "agent-b"
                else:
                    changed["body"]["request_id"] = "019a5620-0000-7000-8000-000000000999"
                    _sign_with_original_fixture_key(changed["body"])
                    changed["body_sha256"] = _digest(_jcs(changed["body"]))
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, changed, frame, records, compare, negotiated=False)
                self.assertEqual(caught.exception.response, self.http["ADM_AGENT_SUPERSEDED"])
                compare.assert_not_called()

    def test_706_bare_refuses_expired_or_revoked_result_key(self):
        vector, case, frame = self.post_context("matching_success")
        for state, validity in (
            ("expired", {"not_after": "2026-11-05T12:00:20Z"}),
            ("revoked", {"revoked": True}),
            ("expires during transaction", {"not_after": "2026-11-05T12:00:21Z"}),
            ("not yet valid", {"not_before": "2026-11-05T12:00:21Z"}),
        ):
            with self.subTest(state=state):
                records = deepcopy(self.authority_records)
                policies = records["policies.json"]
                binding = policies["bare_result_binding"]
                key = trusted_registry_key(
                    policies["key_examples"], environment=binding["environment"], purpose="agent_result",
                    key_id=binding["result_key"], owner=(binding["agent_id"], None), now=binding["receiver_now"],
                )
                binding["db_now"] = "2026-11-05T12:00:21Z"
                policies["key_examples"]["agent"]["validity"].update(validity)
                self.assertTrue(verify_signed_object(case["body"], key))
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare, negotiated=False)
                self.assertEqual(caught.exception.response, self.http["ADM_SIGNER_UNTRUSTED"])
                compare.assert_not_called()

    def test_706_bare_refuses_missing_key_before_decoding_signature(self):
        vector, case, frame = self.post_context("matching_success")
        records = deepcopy(self.authority_records)
        del records["policies.json"]["key_examples"]["agent"]["public_key"]
        case["body"]["signature"] = "!"
        compare = Mock()
        with self.assertRaises(ReceiverError) as caught:
            self.compare_prepared_post(vector, case, frame, records, compare, negotiated=False)
        self.assertEqual(caught.exception.response, self.http["ADM_SIGNER_UNTRUSTED"])
        compare.assert_not_called()

    def test_706_refuses_another_agents_key_before_comparison(self):
        for negotiated in (False, True):
            for mutation in ("changed owner", "swapped records", "revoked registration"):
                with self.subTest(negotiated=negotiated, mutation=mutation):
                    vector, case, frame = self.post_context("matching_success")
                    records = deepcopy(self.authority_records)
                    keys = records["policies.json"]["key_examples"]
                    if mutation == "changed owner":
                        keys["agent"]["agent_id"] = "agent-c"
                    elif mutation == "swapped records":
                        keys["agent"] = {**keys["successor_agent"], "key_id": keys["agent"]["key_id"]}
                        body = case["body"]
                        body["signature"] = _sign_fixture(body, "33")
                        case["body_sha256"] = _digest(_jcs(body))
                    else:
                        keys["agent"]["validity"]["revoked"] = True
                    compare = Mock(return_value=(True, "match"))
                    with self.assertRaises(ReceiverError) as caught:
                        self.compare_prepared_post(vector, case, frame, records, compare, negotiated=negotiated)
                    self.assertEqual(caught.exception.response, self.http["ADM_SIGNER_UNTRUSTED"])
                    compare.assert_not_called()

    def test_706_negotiated_requires_publication_header(self):
        vector, case, frame = self.post_context("matching_success")
        case["publication"] = None
        self.assert_post_refused_before_comparison(
            vector, case, frame, "Outer header decode", "invalid publication header encoding",
        )

    def test_706_bare_refuses_noncurrent_or_out_of_scope_owner(self):
        vector, case, frame = self.post_context("matching_success")
        for field in ("owner_epoch", "allowed_worlds"):
            with self.subTest(field=field):
                records = deepcopy(self.authority_records)
                if field == "owner_epoch":
                    records["policies.json"]["route_owners"][frame["route"]][field] += 1
                else:
                    records["policies.json"]["bare_result_binding"][field].clear()
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare, negotiated=False)
                self.assertEqual(caught.exception.response, self.http["ADM_AGENT_SUPERSEDED"])
                compare.assert_not_called()

    def test_706_bare_refuses_command_without_phase2_audit(self):
        vector, case, frame = self.post_context("matching_success")
        records = deepcopy(self.authority_records)
        del records["wire.json"]["704"]["historical_signing_audit"]
        compare = Mock()
        with assert_stage_error(self, "Operation", "phase-2 signing audit"):
            self.compare_prepared_post(vector, case, frame, records, compare, negotiated=False)
        compare.assert_not_called()

    def test_706_negotiated_resolves_dispatch_visibility_before_conflict(self):
        for ref, foreign, code in (
            ("999", False, "ADM_TARGET_NOT_FOUND"),
            ("704", True, "ADM_TARGET_NOT_FOUND"),
            ("704", False, "ADM_IDEMPOTENCY_CONFLICT"),
        ):
            with self.subTest(ref=ref, foreign=foreign):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                if foreign:
                    records["wire.json"]["704"]["poll_item"]["assignment"]["agent_id"] = "agent-b"
                case["publication"]["proof"]["dispatch_ref"] = ref
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http[code])
                compare.assert_not_called()

    def test_706_authenticates_key_window_before_dispatch_visibility(self):
        for field, value in (("revoked", True), ("not_after", None)):
            for ref in ("704", "999"):
                with self.subTest(field=field, ref=ref):
                    vector, case, frame = self.post_context("matching_success")
                    state = vector["negotiated"]
                    records = deepcopy(self.authority_records)
                    key = records["policies.json"]["key_examples"]["agent"]
                    key["validity"][field] = state["db_now"] if value is None else value
                    case["publication"]["proof"]["dispatch_ref"] = ref
                    _rebind_result_proof(case)
                    compare = Mock()
                    with self.assertRaises(ReceiverError) as caught:
                        self.compare_prepared_post(vector, case, frame, records, compare)
                    self.assertEqual(caught.exception.response, self.http["ADM_SIGNER_UNTRUSTED"])
                    compare.assert_not_called()

    def test_706_uses_the_authenticated_key_record_for_revocation(self):
        vector, case, frame = self.post_context("matching_success")
        records = deepcopy(self.authority_records)
        records["policies.json"]["key_examples"]["successor_agent"]["validity"]["revoked"] = True
        compare = Mock(return_value=(True, "match"))
        self.assertEqual(self.compare_prepared_post(vector, case, frame, records, compare), (True, "match"))
        compare.assert_called_once()

        records["policies.json"]["key_examples"]["successor_agent"]["validity"]["revoked"] = False
        key = records["policies.json"]["key_examples"]["agent"]
        key["validity"]["revoked"] = True
        compare.reset_mock()
        with self.assertRaises(ReceiverError) as caught:
            self.compare_prepared_post(vector, case, frame, records, compare)
        self.assertEqual(caught.exception.response, self.http["ADM_SIGNER_UNTRUSTED"])
        compare.assert_not_called()

    def test_706_requires_explicit_boolean_revocation_status(self):
        vector, case, frame = self.post_context("matching_success")
        records = deepcopy(self.authority_records)
        key = records["policies.json"]["key_examples"]["agent"]
        validity = key["validity"]
        for revoked in (None, 0, ...):
            with self.subTest(revoked=revoked):
                if revoked is ...:
                    del validity["revoked"]
                else:
                    validity["revoked"] = revoked
                with patch.object(self, "authority_records", records):
                    self.assert_post_refused_before_comparison(
                        vector, case, frame, "Signer trust", "inactive result key",
                    )

    def test_706_uses_authenticated_hello_scope_before_receipt_comparison(self):
        for scope in (None, []):
            with self.subTest(scope=scope):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                hello = records["policies.json"]["negotiation"]
                if scope is None:
                    del hello["world_scope"]
                else:
                    hello["world_scope"] = scope
                compare = Mock(return_value=(True, "matches"))
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_TARGET_NOT_FOUND"])
                compare.assert_not_called()

    def test_706_missing_negotiated_scope_hides_assigned_refs(self):
        for ref in ("704", "701", "999"):
            with self.subTest(ref=ref):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                del records["policies.json"]["negotiation"]["world_scope"]
                case["publication"]["proof"]["dispatch_ref"] = ref
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_TARGET_NOT_FOUND"])
                compare.assert_not_called()

    def test_706_authenticates_key_epoch_before_dispatch_visibility(self):
        for ref in ("704", "999"):
            with self.subTest(ref=ref):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                records["policies.json"]["negotiation"]["session_epoch"] = 11
                case["publication"]["proof"]["dispatch_ref"] = ref
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_FORBIDDEN"])
                compare.assert_not_called()

    def test_706_out_of_scope_and_unknown_refs_have_identical_404s(self):
        for ref in ("706", "999"):
            with self.subTest(ref=ref):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                records["policies.json"]["negotiation"]["world_scope"] = []
                case["publication"]["proof"]["dispatch_ref"] = ref
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_TARGET_NOT_FOUND"])
                compare.assert_not_called()

    def test_706_visible_dispatch_conflict_precedes_operation_id_mismatch(self):
        for field, value in (("request_fingerprint", self.wire["705"]["frame"]["request_fingerprint"]),
                             ("route", "global")):
            with self.subTest(field=field):
                vector, case, frame = self.post_context("matching_success")
                case["body"]["admin_operation_id"] = self.wire["705"]["frame"]["admin_operation_id"]
                _sign_with_original_fixture_key(case["body"])
                case["publication"]["proof"][field] = value
                _rebind_result_proof(case)
                compare = Mock()
                with assert_stage_error(self, "Fingerprint/idempotency", f"result proof {field} mismatch"):
                    self.compare_prepared_post(vector, case, frame, self.authority_records, compare)
                compare.assert_not_called()

    def test_706_visible_global_dispatch_is_a_conflict(self):
        ref = self.wire["701"]["poll_item"]["assignment"]["dispatch_ref"]
        for clear_world_scope in (False, True):
            with self.subTest(clear_world_scope=clear_world_scope):
                vector, case, frame = self.post_context("matching_success")
                records = deepcopy(self.authority_records)
                if clear_world_scope:
                    records["policies.json"]["negotiation"]["world_scope"] = []
                case["publication"]["proof"]["dispatch_ref"] = ref
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaises(ReceiverError) as caught:
                    self.compare_prepared_post(vector, case, frame, records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_IDEMPOTENCY_CONFLICT"])
                compare.assert_not_called()

    def test_706_bare_checks_store_before_invalid_success_frame(self):
        vector, case, frame = self.post_context("matching_success")
        case["body"].update(completed_at=None, game_ledger_id="")
        _sign_with_original_fixture_key(case["body"])
        case["body_sha256"] = _digest(_jcs(case["body"]))
        self.assert_post_refused_before_comparison(
            vector, case, frame, "Store", "invalid game_ledger_id", negotiated=False,
        )

    def test_706_revision_zero_compares_without_negotiated_hello(self):
        vector, case, frame = self.post_context("matching_success")
        vector = deepcopy(vector)
        del vector["negotiated"]
        records = deepcopy(self.authority_records)
        del records["policies.json"]["negotiation"]
        case["publication"]["header_base64url"] = "!" * 2049
        compare = Mock(return_value=(True, "matches"))
        self.assertEqual(
            self.compare_prepared_post(vector, case, frame, records, compare, negotiated=False),
            (True, "matches"),
        )
        compare.assert_called_once_with(case["body"], case["result_sha256"])

    def test_706_store_rejects_compact_envelope_over_limit(self):
        vector, case, frame = self.exact_limit_post()
        body = case["body"]
        self.validate_result_store(body)
        body["error"]["message"] += "x"
        _sign_with_original_fixture_key(body)
        hello = _authority_record(self.authority_records, vector["negotiated"]["hello_ref"])
        dispatch, request = self.check_prepared_dispatch(vector, frame, self.authority_records, hello)
        key = trusted_registry_key(
            self.authority_records["policies.json"]["key_examples"], environment=hello["environment"],
            purpose="agent_result", key_id=hello["result_key_id"],
            owner=(dispatch["original_agent_id"], dispatch["original_owner_epoch"]), now=vector["negotiated"]["db_now"],
        )
        self.assertEqual(len(_jcs(body)), 1_048_577)
        self.assertTrue(verify_signed_object(body, key))
        self.qualify_prepared_result(body, request, vector["negotiated"]["db_now"])
        with assert_stage_error(self, "Store", "compact result payload exceeds"):
            self.validate_result_store(body)

    def test_706_uses_platform_error_enum_before_comparison(self):
        vector, case, frame = self.post_context("signed_rejection")
        qualification = vector["qualification"]
        source = (
            "https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/"
            "portal-rs/crates/admin/src/control/fixtures/admin-control-v1/result.schema.json#L713-L735"
        )
        self.assertEqual(qualification["source"], source)
        self.assertIn(f"[platform-result-error-enum]: {source}", self.contract)
        codes = qualification["error_codes"]
        self.assertIn(", ".join(f"`{code}`" for code in codes), self.contract)
        allowed = set(codes)
        self.assertTrue({"CASE_SCOPE_REQUIRED", "SCOPE_DENIED"}.isdisjoint(allowed))
        for code in sorted(self.game_error_codes | allowed | {"ADM_UNKNOWN_ERROR"}):
            with self.subTest(code=code):
                case["body"]["error"]["code"] = code
                _sign_with_original_fixture_key(case["body"])
                _rebind_result_proof(case)
                if code in allowed:
                    compare_receipt = Mock(return_value=(False, "mismatch"))
                    self.compare_prepared_post(vector, case, frame, self.authority_records, compare_receipt)
                    compare_receipt.assert_called_once()
                else:
                    self.assert_post_refused_before_comparison(
                        vector, case, frame, "Params", "typed result envelope",
                    )

    def assert_only_exact_recorded_body_returns_ack(self, fence):
        vector, case, frame = self.post_context("matching_success")
        fallback = self.vector("install_failure_after_mapping_commit_then_fallback_retry_settles")
        recorded_body = fallback["recorded_body"]
        self.assertEqual(recorded_body, case["body"])
        settlement = "matching_bare_terminal"
        compare_receipt = Mock(return_value=(True, "matches"))
        for build, outcome in ((recorded_body["agent_build"], "stored_ack"), ("other-build", "fenced")):
            with self.subTest(build=build):
                body = case["body"]
                body["agent_build"] = build
                _sign_with_original_fixture_key(body)
                _rebind_result_proof(case)
                _, agreement = self.compare_prepared_post(
                    vector, case, frame, self.authority_records, compare_receipt,
                )
                self.assertEqual(
                    self.bare_post_decision(fence, settlement, agreement, body, recorded_body),
                    (outcome, "0"),
                )

    def test_706_negotiated_retry_uses_settled_work_state(self):
        for fence in ("prepared", "confirmed"):
            with self.subTest(fence=fence):
                vector, case, frame = self.post_context("matching_success")
                vector = deepcopy(vector)
                state = vector["negotiated"]
                state.update(fence_before=fence, install_confirmed=fence == "confirmed",
                             settlement_before="matching_bare_terminal", work_status_before="Succeeded",
                             results_before=[deepcopy(case["body"])])
                case["receipt_comparison_reached"] = False
                before = deepcopy(state)
                compare = Mock()
                self.assertEqual(self.compare_prepared_post(vector, case, frame, self.authority_records, compare),
                                 {"status": 200, "body": {"status": "recorded"}})
                compare.assert_not_called()
                self.assertEqual(state, before)

                case["body"]["agent_build"] = "other-build"
                _sign_with_original_fixture_key(case["body"])
                _rebind_result_proof(case)
                with self.assertRaisesRegex(ReceiverError, "already settled") as caught:
                    self.compare_prepared_post(vector, case, frame, self.authority_records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_PRECONDITION_FAILED"])
                compare.assert_not_called()
                self.assertEqual(state, before)

    def test_706_prepared_settled_retry_requires_recorded_body(self):
        self.assert_only_exact_recorded_body_returns_ack("prepared")

    def test_706_confirmed_settled_retry_requires_recorded_body(self):
        self.assert_only_exact_recorded_body_returns_ack("confirmed")

    def test_706_rejects_noncanonical_result_signature(self):
        vector, case, frame = self.post_context("matching_success")
        signature = case["body"]["signature"]
        for encoded in (signature + "==", signature[:-1] + "R"):
            with self.subTest(encoded=encoded):
                self.assertEqual(base64.urlsafe_b64decode(encoded.rstrip("=") + "=="), _unb64(signature))
                case["body"]["signature"] = encoded
                _rebind_result_proof(case)
                for negotiated in (False, True):
                    with self.subTest(negotiated=negotiated):
                        self.assert_post_refused_before_comparison(
                            vector, case, frame, "Signature", "result body signature", negotiated=negotiated,
                        )

    def test_706_rejects_noncanonical_publication_signature(self):
        vector, case, frame = self.post_context("matching_success")
        publication = case["publication"]
        proof = publication["proof"]
        signature = proof["signature"]
        for encoded in (signature + "==", signature[:-1] + "B"):
            with self.subTest(encoded=encoded):
                self.assertEqual(base64.urlsafe_b64decode(encoded.rstrip("=") + "=="), _unb64(signature))
                proof["signature"] = encoded
                publication["header_base64url"] = _b64(_jcs(proof))
                self.assert_post_refused_before_comparison(vector, case, frame, "Signature", "result proof signature")

    def test_706_rejects_noncanonical_historical_settlement_signature(self):
        exchanges = deepcopy(self.authority_records["control.json"])
        publication = exchanges["recover_bare_disposition"]["publication"]
        proof = publication["proof"]
        signature = proof["signature"]
        for encoded in (signature + "==", signature[:-1] + "x"):
            with self.subTest(encoded=encoded):
                self.assertEqual(base64.urlsafe_b64decode(encoded.rstrip("=") + "=="), _unb64(signature))
                proof["signature"] = encoded
                publication["header_base64url"] = _b64(_jcs(proof))
                with assert_stage_error(self, "Signature", "disposition proof signature encoding"):
                    _check_historical_settlement_proof(exchanges, self.authority_records["policies.json"])

    def test_recovery_vector_digest_hashes_utf8_json(self):
        name = "synthetic_recovery"
        vectors = {name: {"timeline": ["réessayer"]}}
        canonical = '{"synthetic_recovery":{"timeline":["réessayer"]}}'
        self.contract = (
            f"### Recovery sequence vectors\nSHA-256 `{_digest(canonical.encode('utf-8'))}`"
            f"\n\n```json\n{canonical}\n```\n"
        )
        self.machine_vectors = vectors
        self.assertEqual(self.vector(name), vectors[name])

    def test_attested_result_digest_hashes_utf8_json(self):
        vector = deepcopy(self.vector("prepared_bare_post_requires_attested_receipt"))
        frame = self.check_frame(vector["attested_history"])
        payload = frame["payload"]
        receipt = json.loads(_unb64(payload["receipt_base64url"]))
        result_json = '{"previous_state":"réservé","sessions_kicked":0,"state":"maintenance"}'
        receipt["result"]["result"] = json.loads(result_json)
        receipt_bytes = json.dumps(receipt, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
        payload["receipt_base64url"] = _b64(receipt_bytes)
        evidence = payload["evidence"]
        evidence["receipt_sha256"] = _digest(receipt_bytes)
        evidence["signature"] = _sign_fixture(evidence, "44")
        vector["attested_result_sha256"] = _digest(result_json.encode("utf-8"))

        case = vector["posts"]["matching_success"]
        case["body"]["result"] = receipt["result"]["result"]
        case["result_sha256"] = vector["attested_result_sha256"]
        _sign_with_original_fixture_key(case["body"])
        _rebind_result_proof(case)

        # Give this synthetic receipt a non-ASCII state without changing the pinned schema.
        schema = deepcopy(self.world_state_result_schema)
        schema["$defs"]["WorldState"]["enum"].append("réservé")
        records = deepcopy(self.authority_records)
        bridge = _authority_record(records, vector["negotiated"]["bridge_ref"])
        bridge["request"].update(payload)
        with (
            patch.object(self, "check_frame", return_value=frame),
            patch.object(self, "world_state_result_schema", schema),
            patch.object(self, "authority_records", records),
        ):
            self.check_prepared_bare_post_requires_attested_receipt(vector)

    def test_706_negotiated_superseded_route_is_typed(self):
        vector, case, frame = self.post_context("matching_success")
        records = deepcopy(self.authority_records)
        owners = records["policies.json"]["route_owners"]
        for owner in ({"agent_id": "agent-b", "owner_epoch": 11}, {"agent_id": "agent-a", "owner_epoch": 11}):
            with self.subTest(owner=owner):
                owners[frame["route"]] = owner
                compare = Mock()
                with assert_stage_error(self, "Delivery ownership", "publication authority: current route owner"):
                    self.compare_prepared_post(vector, case, frame, records, compare)
                compare.assert_not_called()

    def test_706_negotiated_mapped_progress_is_typed(self):
        for status, progress in (("accepted", None), ("in_progress", {"step": 1, "of": 2, "text": "applying"})):
            with self.subTest(status=status):
                vector, case, frame = self.post_context("matching_success")
                body = case["body"]
                body.update(status=status, progress=progress, result=None, completed_at=None)
                _sign_with_original_fixture_key(body)
                _rebind_result_proof(case)
                compare = Mock()
                with self.assertRaisesRegex(ReceiverError, "prepared mapping forbids progress") as caught:
                    self.compare_prepared_post(vector, case, frame, self.authority_records, compare)
                self.assertEqual(caught.exception.response, self.http["ADM_PRECONDITION_FAILED"])
                compare.assert_not_called()

    def test_706_authority_mutations_block_receipt_comparison(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])
        route = frame["route"]
        mutations = (
            ("revoked key", ("policies.json", "key_examples", "agent", "validity", "revoked"), True),
            ("expired key", ("policies.json", "key_examples", "agent", "validity", "not_after"),
             vector["negotiated"]["db_now"]),
            ("wrong generation", ("negotiated", "current_admission_generation"), 8),
            ("dangling hello", ("negotiated", "hello_ref"), "policies.json#/absent"),
            ("dangling owners", ("negotiated", "route_owners_ref"), "policies.json#/absent"),
            ("dangling key", ("policies.json", "negotiation", "result_key_id"), "absent"),
            ("wrong key use", ("policies.json", "negotiation", "result_key_id"), "fixture-control"),
            ("dangling issuance", ("negotiated", "issuance_ref"), "control.json#/absent"),
            ("wrong signing audit", ("negotiated", "signing_audit_ref"),
             "wire.json#/705/historical_signing_audit"),
            ("dangling bridge", ("negotiated", "bridge_ref"), "control.json#/absent"),
            ("wrong principal", ("negotiated", "authenticated_agent_id"), "agent-b"),
            ("wrong scope", ("policies.json", "negotiation", "world_scope"), []),
            ("fabricated generation", ("negotiated", "delivery_admission_generation"), 7),
            ("install confirmed", ("negotiated", "install_confirmed"), True),
            ("wrong work status", ("negotiated", "work_status_before"), "Pending"),
            ("wrong route", ("control.json", "bridge_bare_delivery", "response", "route"), "global"),
            ("wrong owner", ("policies.json", "route_owners", route, "agent_id"), "agent-b"),
            ("wrong owner epoch", ("policies.json", "route_owners", route, "owner_epoch"), 11),
            ("disabled hello", ("policies.json", "negotiation", "feature_enabled"), False),
            ("wrong environment", ("policies.json", "negotiation", "environment"), "test"),
            ("wrong session epoch", ("policies.json", "negotiation", "session_epoch"), 11),
            ("wrong key ID", ("policies.json", "negotiation", "result_key_id"), "fixture-result-b"),
            ("wrong delivered event", ("control.json", "bridge_bare_delivery", "request",
                                       "delivered_event_id"), "misbound"),
            ("wrong original ID", ("control.json", "lookup_bare_issuance", "response",
                                   "request", "admin_operation_id"), "misbound"),
            ("missing authority", ("negotiated",), None),
        )
        for name in vector["post_order"]:
            for mutation, path, replacement in mutations:
                with self.subTest(post=name, mutation=mutation):
                    changed = deepcopy(vector)
                    case = changed["posts"][name]
                    records = deepcopy(self.authority_records)
                    record = changed if path[0] == "negotiated" else records
                    for field in path[:-1]:
                        record = record[field]
                    if replacement is None:
                        del record[path[-1]]
                        case["receipt_comparison_reached"] = False
                    else:
                        record[path[-1]] = replacement

                    compare_receipt = Mock()
                    if mutation == "wrong scope":
                        refusal = assert_stage_error(self, "Dispatch visibility", "result proof dispatch_ref is not visible")
                    elif mutation in ("wrong owner", "wrong owner epoch"):
                        refusal = assert_stage_error(self, "Delivery ownership", "publication authority: current route owner")
                    elif mutation == "wrong route":
                        refusal = assert_stage_error(self, "Fingerprint/idempotency", "result proof route mismatch")
                    else:
                        refusal = self.assertRaisesRegex(AssertionError, "publication authority")
                    with refusal:
                        self.compare_prepared_post(changed, case, frame, records, compare_receipt)
                    compare_receipt.assert_not_called()

    def test_706_receipt_comparison_flag_records_the_observed_path(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])
        for name in vector["post_order"]:
            with self.subTest(post=name):
                case = deepcopy(vector["posts"][name])
                case["receipt_comparison_reached"] = False
                compare_receipt = Mock()
                with self.assertRaisesRegex(AssertionError, "receipt comparison flag"):
                    self.compare_prepared_post(
                        vector, case, frame, self.authority_records, compare_receipt,
                    )
                compare_receipt.assert_called_once()

    def test_706_result_signature_mutations_block_receipt_comparison(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])
        for name in vector["post_order"]:
            for target in ("proof", "body"):
                with self.subTest(post=name, signature=target):
                    case = deepcopy(vector["posts"][name])
                    publication = case["publication"]
                    proof = publication["proof"]
                    if target == "proof":
                        _corrupt_signature(proof)
                        publication["header_base64url"] = _b64(_jcs(proof))
                    else:
                        _corrupt_signature(case["body"])
                        _rebind_result_proof(case)

                    compare_receipt = Mock()
                    with assert_stage_error(self, "Signature", f"result {target} signature"):
                        self.compare_prepared_post(vector, case, frame, self.authority_records, compare_receipt)
                    compare_receipt.assert_not_called()

    def test_706_resigned_untyped_result_blocks_receipt_comparison(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])
        for name in vector["post_order"]:
            with self.subTest(post=name):
                case = deepcopy(vector["posts"][name])
                body = case["body"]
                body["agent_build"] = 7
                _sign_with_original_fixture_key(body)
                _rebind_result_proof(case)

                compare_receipt = Mock()
                with assert_stage_error(self, "Params", "typed result envelope"):
                    self.compare_prepared_post(
                        vector, case, frame, self.authority_records, compare_receipt,
                    )
                compare_receipt.assert_not_called()

    def test_706_result_qualification_rejects_resigned_invalid_bodies(self):
        vector = self.vector("prepared_bare_post_requires_attested_receipt")
        frame = self.check_frame(vector["attested_history"])

        wrong_state = deepcopy(vector["posts"]["wrong_result_digest"])
        wrong_state["body"]["result"]["state"] = "closed"
        wrong_state["result_sha256"] = _digest(_jcs(wrong_state["body"]["result"]))
        missing_error = deepcopy(vector["posts"]["signed_rejection"])
        del missing_error["body"]["error"]

        for name, case, reason in (
            ("wrong_result_digest", wrong_state, "result qualification: state must match the request"),
            ("signed_rejection", missing_error, r"typed result envelope lacks required members \['error'\]"),
        ):
            with self.subTest(post=name):
                _sign_with_original_fixture_key(case["body"])
                _rebind_result_proof(case)

                compare_receipt = Mock()
                with assert_stage_error(self, "Params", reason):
                    self.compare_prepared_post(
                        vector, case, frame, self.authority_records, compare_receipt,
                    )
                compare_receipt.assert_not_called()

    def test_706_resigned_invalid_posts_are_refused_before_comparison(self):
        vector = deepcopy(self.vector("prepared_bare_post_requires_attested_receipt"))
        frame = self.check_frame(vector["attested_history"])
        request = _authority_record(self.authority_records, vector["negotiated"]["issuance_ref"])["request"]
        before_issuance = datetime.fromisoformat(request["issued_at"]) - timedelta(seconds=1)
        expiry = datetime.fromisoformat(request["expires_at"])
        after_expiry = expiry + timedelta(seconds=1)
        # Isolate the expiry check from the future-completion check.
        vector["negotiated"]["db_now"] = (after_expiry + timedelta(seconds=1)).isoformat()

        progress = {"step": 1, "of": 2, "text": "applying"}
        error = vector["posts"]["signed_rejection"]["body"]["error"]
        world_result = vector["posts"]["matching_success"]["body"]["result"]
        restart_result = {
            "state": world_result["state"],
            "restarted_node_ids": [],
            "save_receipt": {"save_receipt_id": "fixture", "saved_at": request["issued_at"]},
        }
        for mutation, name, path, replacement in (
            ("missing nullable member", "signed_rejection", ("effective_revision",), ...),
            ("missing required result member", "matching_success", ("result", "previous_state"), ...),
            ("forbidden result member", "matching_success", ("result", "extra"), 0),
            ("result for another operation", "wrong_result_digest", ("result",), restart_result),
            ("uint32 overflow", "matching_success", ("result", "sessions_kicked"), 4294967296),
            ("rejection with result", "signed_rejection", ("result",), world_result),
            ("rejection with progress", "signed_rejection", ("progress",), progress),
            ("success with error", "matching_success", ("error",), error),
            ("success with progress", "wrong_result_digest", ("progress",), progress),
            ("success without result", "matching_success", ("result",), None),
            ("success without completion", "matching_success", ("completed_at",), None),
            ("before issuance", "signed_rejection", ("completed_at",), before_issuance.isoformat()),
            ("at expiry", "matching_success", ("completed_at",), request["expires_at"]),
            ("after expiry", "matching_success", ("completed_at",), after_expiry.isoformat()),
            ("timestamp without seconds", "wrong_result_digest", ("completed_at",),
             datetime.fromisoformat(request["issued_at"]).isoformat(timespec="minutes")),
            ("dry-run preview", "matching_success", ("dry_run_preview",), {"effects": [], "digest": "fixture"}),
        ):
            with self.subTest(mutation=mutation):
                case = deepcopy(vector["posts"][name])
                body = case["body"]
                parent = body
                for member in path[:-1]:
                    parent = parent[member]
                if replacement is ...:
                    del parent[path[-1]]
                else:
                    parent[path[-1]] = replacement
                case["result_sha256"] = _digest(_jcs(body["result"]))
                _sign_with_original_fixture_key(body)
                _rebind_result_proof(case)

                compare_receipt = Mock(side_effect=AssertionError("receipt comparator called"))
                with assert_stage_error(self, "Params", "typed result envelope|result qualification"):
                    self.compare_prepared_post(
                        vector, case, frame, self.authority_records, compare_receipt,
                    )
                compare_receipt.assert_not_called()

    def test_706_result_qualification_rejects_future_completion(self):
        vector = deepcopy(self.vector("prepared_bare_post_requires_attested_receipt"))
        frame = self.check_frame(vector["attested_history"])
        first_completion = min(
            datetime.fromisoformat(vector["posts"][name]["body"]["completed_at"])
            for name in vector["post_order"]
        )
        vector["negotiated"]["db_now"] = (first_completion - timedelta(microseconds=1)).isoformat()

        for name in vector["post_order"]:
            with self.subTest(post=name):
                compare_receipt = Mock()
                with assert_stage_error(self, "Params", "result qualification: completion is after the fixture clock"):
                    self.compare_prepared_post(
                        vector, vector["posts"][name], frame, self.authority_records, compare_receipt,
                    )
                compare_receipt.assert_not_called()

    def test_706_historical_settlement_rejects_corrupt_proof_signature(self):
        exchanges = json.loads((FIXTURES / "control.json").read_text(encoding="utf-8"))
        publication = exchanges["recover_bare_disposition"]["publication"]
        _corrupt_signature(publication["proof"])
        publication["header_base64url"] = _b64(_jcs(publication["proof"]))
        with assert_stage_error(self, "Signature", "historical proof signature"):
            _check_historical_settlement_proof(exchanges, self.authority_records["policies.json"])

    def test_706_historical_settlement_requires_trusted_successor_key(self):
        records = deepcopy(self.authority_records)
        records["policies.json"]["key_examples"]["successor_agent"]["validity"]["revoked"] = True
        with patch.object(self, "authority_records", records):
            with assert_stage_error(self, "Signer trust", "publication authority"):
                self.test_bare_dispatch_706_uses_audited_phase_two_v1_issuance()

    def test_bare_dispatch_706_uses_audited_phase_two_v1_issuance(self):
        exchanges = json.loads((FIXTURES / "control.json").read_text(encoding="utf-8"))
        _check_historical_settlement_proof(exchanges, self.authority_records["policies.json"])
        sequence = self.vector("prepared_bare_post_requires_attested_receipt")
        fallback = self.vector("install_failure_after_mapping_commit_then_fallback_retry_settles")
        original = self.wire[sequence["attested_history"]["dispatch_ref"]]
        request = original["historical_request"]
        lookup = exchanges["lookup_bare_issuance"]
        bridge = exchanges["bridge_bare_delivery"]["response"]
        recovery_frame = exchanges["recover_bare_disposition"]["frame"]
        disposition_fixtures.Gpo0DispositionFixtureTests.check_historical_receipt(
            self, recovery_frame["payload"], policies=self.authority_records["policies.json"],
        )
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
        self.assertEqual(match["v1_response"], {
            "status": 409, "body": {"error": {"code": "ADM_PRECONDITION_FAILED", "retryable": False}},
        })
        self.assertEqual(match["terminal_transitions"], 1)
        self.assertIn("The pinned `/results` path qualifies the bare POST using that audit", self.contract)

    def test_706_historical_settlement_rejects_result_purpose(self):
        exchanges = json.loads((FIXTURES / "control.json").read_text(encoding="utf-8"))
        mutated = deepcopy(exchanges)
        publication = mutated["recover_bare_disposition"]["publication"]
        proof = publication["proof"]
        proof["purpose"] = "result"
        proof["signature"] = _sign_fixture(proof, "33")
        publication["header_base64url"] = _b64(_jcs(proof))
        with assert_stage_error(self, "Params", "disposition proof purpose"):
            _check_historical_settlement_proof(mutated, self.authority_records["policies.json"])

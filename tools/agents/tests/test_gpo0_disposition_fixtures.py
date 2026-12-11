"""Contract fixture, boundary and canonical-byte checks for ADM dispositions."""

import base64
import hashlib
import json
import re
import subprocess
import unittest
from copy import deepcopy
from datetime import datetime, time, timedelta
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from uuid import UUID

ROOT = Path(__file__).resolve().parents[3] / "docs/contracts/admin-control/v1"
FIXTURES = ROOT / "fixtures/delivery-dispositions"
MAX_EPOCH = 2**53 - 1


def _load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def _jcs(value):
    # These fixture values have ASCII keys and interoperable integers.
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")


def _b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def _unb64(encoded):
    if not isinstance(encoded, str) or not encoded.isascii():
        raise ValueError("invalid base64url")
    try:
        decoded = base64.urlsafe_b64decode(encoded + "=" * (-len(encoded) % 4))
    except ValueError as error:
        raise ValueError("invalid base64url") from error
    if _b64(decoded) != encoded:
        raise ValueError("noncanonical base64url")
    return decoded


def _digest(data):
    return _b64(hashlib.sha256(data).digest())


def _control_statement_is_fresh(attested_at, db_now):
    delta = datetime.fromisoformat(attested_at) - datetime.fromisoformat(db_now)
    # The Successor clause in delivery-dispositions.md sets these inclusive limits.
    return timedelta(seconds=-300) <= delta <= timedelta(seconds=30)


def _sign_fixture(signed, seed):
    # PKCS#8 DER wrapping the contract's synthetic Ed25519 seed.
    private_key = bytes.fromhex("302e020100300506032b657004220420") + bytes.fromhex(seed * 32)
    with TemporaryDirectory() as temp_dir:
        message = Path(temp_dir) / "unsigned.json"
        key_file = Path(temp_dir) / "key.der"
        message.write_bytes(_jcs({name: value for name, value in signed.items() if name != "signature"}))
        key_file.write_bytes(private_key)
        result = subprocess.run(
            ["openssl", "pkeyutl", "-sign", "-rawin", "-keyform", "DER",
             "-inkey", str(key_file), "-in", str(message)],
            check=True, capture_output=True,
        )
    return _b64(result.stdout)


def _sign_platform_fixture(request):
    return _sign_fixture(request, "11")


def _flip_signature(signature):
    raw = bytearray(_unb64(signature))
    raw[32] ^= 1
    return _b64(raw)


def _noncanonical_base64url_cases(encoded):
    alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"
    # The selected vectors end with unused bits, all zero in the canonical form.
    trailing_bits = alphabet[alphabet.index(encoded[-1]) + 1]
    return (
        ("padding", encoded + "=" * (-len(encoded) % 4)),
        ("trailing bits", encoded[:-1] + trailing_bits),
        ("outside alphabet", encoded + "!!!!"),
    )


def _noncanonical_publications(publication):
    for field, encoded in (("signature", publication["proof"]["signature"]),
                           ("header", publication["header_base64url"])):
        for mutation, replacement in _noncanonical_base64url_cases(encoded):
            changed = deepcopy(publication)
            if field == "signature":
                changed["proof"]["signature"] = replacement
                changed["header_base64url"] = _b64(_jcs(changed["proof"]))
            else:
                changed["header_base64url"] = replacement
            yield field, mutation, changed


def _assert_disposition_proof(publication, frame, dispatch, publisher_agent_id, publishing_epoch,
                              *, policies, now=None, signature_label=None):
    from tools.agents.tests.test_gpo0_error_stage_conformance import (
        receive_post, result_key_id_for_epoch, trusted_registry_key,
    )

    publisher = (publisher_agent_id, publishing_epoch)

    def publication_authority():
        return publisher, trusted_registry_key(
            policies["key_examples"], environment=policies["negotiation"]["environment"],
            purpose="agent_result", now=now or policies["publication_now"], owner=publisher,
            key_id=result_key_id_for_epoch(policies, *publisher),
        )

    # Isolated proof vectors supply an already authorized dispatch, including recovery grants.
    return receive_post(
        "disposition", _jcs(frame), negotiated=True, publication=publication, dispatch=dispatch,
        publisher=publisher, publication_authority=publication_authority,
        signature_label=signature_label, visible_dispatch_refs={dispatch["dispatch_ref"]},
    )


def _check_schema(value, shape, definitions):
    """Match the assertion keywords used by the copied and fixture schemas."""
    if "$ref" in shape:
        return _check_schema(value, definitions[shape["$ref"].removeprefix("#/$defs/")], definitions)
    if "oneOf" in shape:
        return sum(_check_schema(value, option, definitions) for option in shape["oneOf"]) == 1
    if "anyOf" in shape:
        return any(_check_schema(value, option, definitions) for option in shape["anyOf"])
    if "const" in shape and (type(value) is not type(shape["const"]) or value != shape["const"]):
        return False
    if "enum" in shape and value not in shape["enum"]:
        return False
    json_types = {"object": dict, "array": list, "integer": int, "boolean": bool, "string": str, "null": type(None)}
    if "type" in shape:
        kinds = shape["type"] if isinstance(shape["type"], list) else [shape["type"]]
        if type(value) not in [json_types[kind] for kind in kinds]:
            return False
    if isinstance(value, dict):
        properties = shape.get("properties", {})
        if not set(shape.get("required", ())) <= value.keys():
            return False
        if shape.get("additionalProperties") is False and not value.keys() <= properties.keys():
            return False
        return all(_check_schema(field, properties[key], definitions)
                   for key, field in value.items() if key in properties)
    if isinstance(value, list):
        return (shape.get("minItems", 0) <= len(value) <= shape.get("maxItems", len(value))
                and all(_check_schema(item, shape.get("items", {}), definitions) for item in value))
    if type(value) is int:
        return shape.get("minimum", value) <= value <= shape.get("maximum", value)
    if isinstance(value, str):
        return (shape.get("minLength", 0) <= len(value) <= shape.get("maxLength", len(value))
                and ("pattern" not in shape or bool(re.search(shape["pattern"], value))))
    return True


class Gpo0DispositionFixtureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.contract = (ROOT / "delivery-dispositions.md").read_text(encoding="utf-8")
        cls.schema = _load(FIXTURES / "contract.schema.json")["$defs"]
        cls.wire = _load(FIXTURES / "wire.json")
        cls.http = _load(FIXTURES / "http.json")
        cls.policies = _load(FIXTURES / "policies.json")
        cls.bridge = _load(FIXTURES / "control.json")["bridge_bare_delivery"]["response"]

    def check(self, name, value):
        return _check_schema(value, self.schema[name], self.schema)

    def test_request_evidence_result_and_publication_use_utf8(self):
        from tools.agents.tests.test_gpo0_publication_signatures import verify_ed25519

        item = deepcopy(self.wire["705"])
        bundle = item["frame"]["payload"]
        result = json.loads(_unb64(bundle["receipt_base64url"]))
        proof = item["publication"][0]["proof"]
        item["request"]["reason"]["text"] = "café"
        bundle["evidence"]["original_agent_id"] = "café"
        result["error"]["message"] = "café"
        proof["publisher_agent_id"] = "café"

        def expected_utf8(value):
            ascii_json = json.dumps(value, sort_keys=True, separators=(",", ":")).encode("ascii")
            return ascii_json.replace(rb"\u00e9", b"\xc3\xa9")

        keys = self.policies["key_examples"]
        for use, value, seed, key in (
            ("request", item["request"], "11", "0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc"),
            ("evidence", bundle["evidence"], "44", keys["control"]["public_key"]),
            ("result", result, "22", keys["agent"]["public_key"]),
            ("publication", proof, "22", keys["agent"]["public_key"]),
        ):
            signature = value["signature"] = _sign_fixture(value, seed)
            unsigned = {name: field for name, field in value.items() if name != "signature"}
            with self.subTest(use=use, check="signature"):
                self.assertTrue(verify_ed25519(_unb64(key), expected_utf8(unsigned), _unb64(signature)),
                                "signature does not verify over UTF-8 JSON")
            with self.subTest(use=use, check="digest"):
                self.assertEqual(_digest(_jcs(value)), _digest(expected_utf8(value)), "UTF-8 JSON digest")

    def test_dispatch_storage_and_negotiated_owner(self):
        state = self.policies["storage"]
        world = self.wire["704"]
        self.assertEqual(state["table"], "admin_control_deliveries")
        self.assertIn(f'`{state["table"]}`', self.contract)
        self.assertIn("`logical_request_id` without uniqueness", self.contract)
        self.assertEqual(state["non_unique_reference"], "logical_request_id")
        self.assertEqual(state["independent_uniques"], ["dispatch_ref", "delivery_id"])
        self.assertEqual(state["logical_request_id"], world["historical_request"]["request_id"])
        self.assertEqual(state["delivery_id"], world["request"]["request_id"])
        self.assertNotEqual(state["logical_request_id"], state["delivery_id"])
        self.assertEqual(state["admin_operation_id"], world["historical_request"]["admin_operation_id"])
        self.assertEqual(state["admin_operation_id"], world["request"]["admin_operation_id"])
        hello = self.policies["negotiation"]
        self.assertEqual(hello["header"], {"Oteryn-Admin-Dispatch": hello["version"]})
        self.assertIn("active result-key ID, and admission generation", self.contract)
        self.assertEqual(hello["result_key_id"], self.policies["key_examples"]["agent"]["key_id"])
        for item in (self.wire[ref]["poll_item"] for ref in ("701", "704", "705")):
            assignment = item["assignment"]
            holder = self.policies["route_owners"][assignment["route"]]
            self.assertEqual(assignment["admission_generation"], hello["admission_generation"])
            self.assertEqual(assignment["owner_epoch"], holder["owner_epoch"])
            self.assertEqual(assignment["agent_id"], holder["agent_id"])

    def test_game_only_decode_vectors(self):
        for ref, bad_id in (("702", "request_id"), ("703", "admin_operation_id")):
            case = self.wire[ref]
            self.assertEqual(case["scope"], "game_decode_only")
            self.assertNotIn("poll_item", case)
            self.assertNotIn("publication", case)
            self.assertFalse(self.check("disposition_frame", case["frame"]))
            self.assertEqual(case["frame"][bad_id], case["request"][bad_id])
            self.assertEqual(case["frame"]["request_fingerprint"], _digest(_jcs(case["request"])))
        self.assertIn("702 and 703 decode fixtures have no Platform dispatch", self.contract)

    def documented_request_fingerprints(self):
        fingerprint_table = self.contract.split("| Fixture | Request fingerprint", 1)[1].split("\n\n", 1)[0]
        return dict(re.findall(
            r'\| `([a-z_]+)` \| `([A-Za-z0-9_-]{43})`', fingerprint_table
        ))

    def test_wire_bundles_match_schema_markdown_and_header_bytes(self):
        templates = self.documented_request_fingerprints()
        for ref, name in zip(("701", "702", "703", "704", "705"),
                             ("collision", "bad_request", "bad_operation", "world_replay", "ban_replay"),
                             strict=True):
            item = self.wire[ref]
            frame = item["frame"]
            self.assertEqual(frame["request_fingerprint"], templates[name])
            self.assertEqual(frame["request_fingerprint"], _digest(_jcs(item["request"])))
            self.assertIn(f"`{_digest(_jcs(frame))}`", self.contract)
            if item["scope"] == "game_decode_only":
                continue
            self.assertTrue(self.check("disposition_frame", frame))
            poll = item["poll_item"]
            self.assertTrue(self.check("poll_item", poll))
            self.assertEqual(poll["request"], item["request"])
            request_schema = _load(ROOT / "request.schema.json")
            self.assertTrue(_check_schema(poll["request"], request_schema, request_schema["$defs"]))
            self.assertEqual(poll["assignment"]["request_fingerprint"], frame["request_fingerprint"])
            if ref == "704":
                self.check_704_publication_binding(item)
            if poll["history"] is not None:
                bundle = poll["history"]
                self.assertEqual(bundle["evidence"], frame["payload"]["evidence"])
                self.assertEqual(bundle["receipt_base64url"], frame["payload"]["receipt_base64url"])
                self.check_historical_receipt(bundle, replay_ref=ref)
                self.check_replay_disclosure_grant(poll, frame)
            for index, publication in enumerate(item["publication"]):
                proof = publication["proof"]
                self.assertTrue(self.check("publication_proof", proof))
                self.assertEqual(publication["header_base64url"], _b64(_jcs(proof)))
                self.assertLessEqual(len(publication["header_base64url"]), 2048)
                self.assertEqual(proof["body_sha256"], _digest(_jcs(frame)))
                self.assertEqual(proof["dispatch_ref"], ref)

                assignment = poll["assignment"]
                # The fixture's first publisher owns the assignment. Its rollover POST is agent-b/11.
                publisher = ("agent-b", 11) if index else (assignment["agent_id"], assignment["owner_epoch"])
                if ref == "705":
                    self.check_705_disposition_proof(item)
                else:
                    _assert_disposition_proof(publication, frame, assignment, *publisher, policies=self.policies)

    def check_historical_receipt(
        self, bundle, *, replay_ref="704", policies=None, world_state_result_schema=None, accepting_db_now=None,
    ):
        from tools.agents.tests.test_gpo0_error_stage_conformance import (
            ReceiverError, decode_retained_receipt, result_key_id_for_epoch, trusted_registry_key,
        )
        from tools.agents.tests.test_gpo0_publication_signatures import (
            verify_control_signature,
            verify_signed_object,
        )

        evidence = bundle["evidence"]
        receipt_bytes = decode_retained_receipt(bundle["receipt_base64url"])
        self.assertEqual(evidence["receipt_sha256"], _digest(receipt_bytes), "receipt hash mismatch")
        if policies is None:
            policies = self.policies
        environment = policies["negotiation"]["environment"]
        self.assertEqual(evidence["issuer"], f"platform/{environment}")
        registry = policies["key_examples"]
        key_clock = evidence["attested_at"] if accepting_db_now is None else accepting_db_now
        self.assertTrue(verify_control_signature(evidence, policies, now=key_clock),
                        "invalid historical evidence signature")

        # The control exchanges and 706 settlement reuse the 704 original issuance.
        original = self.wire[replay_ref]["historical_request"]
        # portal-rs/crates/admin/src/control/http.rs:520-529 and
        # portal-rs/crates/admin/src/control/store.rs:1594-1604 bind to the delivered request and claimant epoch.
        if replay_ref == "704":
            issuance = _load(FIXTURES / "control.json")["lookup_bare_issuance"]["response"]
            original_agent = issuance["original_agent_id"]
            original_epoch = issuance["original_owner_epoch"]
        else:
            # 705's original delivery is the agent-a/10 issuance in the conformance vector.
            original_agent, original_epoch = "agent-a", 10
        for field, expected in (
            ("route", f"world/{original['target']['world_id']}"),
            ("original_agent_id", original_agent),
            ("original_owner_epoch", original_epoch),
            ("original_request_id", original["request_id"]),
            ("admin_operation_id", original["admin_operation_id"]),
            ("original_request_fingerprint", _digest(_jcs(original))),
            ("receipt_kind", {"704": "node_receipt", "705": "agent_result"}[replay_ref]),
        ):
            self.assertEqual(evidence[field], expected, f"historical evidence {field} mismatch")

        # The results route uses portal-rs/crates/admin/src/control/http.rs:249-251 and
        # portal-rs/crates/internal-api/src/guard.rs:356-359 for object validation.
        # portal-rs/crates/admin/src/control/canonical.rs:6-15,60-65 defines JCS and
        # rejects duplicates. Retained-byte equality also rejects collapsed duplicates.
        try:
            receipt = json.loads(receipt_bytes.decode("utf-8"))
            canonical = _jcs(receipt)
        except ValueError as error:
            self.fail(f"invalid historical receipt JSON: {error}")
        self.assertEqual(receipt_bytes, canonical, "historical receipt canonical bytes")

        if evidence["receipt_kind"] == "node_receipt":
            # Game b0dc1d21 crates/admin/contracts/src/node_admin.rs:86-102 defines the
            # closed completed node receipt. Its claimant is recorded in delivery evidence.
            definitions = _load(FIXTURES / "node-admin.reply.schema.json")["$defs"]
            if world_state_result_schema is not None:
                definitions.update(world_state_result_schema["$defs"], WorldStateResult=world_state_result_schema)
            recorded = _load(FIXTURES / "node-reply.json")["receipt"]
            self.assertTrue(_check_schema(receipt, definitions["NodeReceipt"], definitions),
                            "historical node receipt schema")
            self.assertEqual(receipt.keys(), recorded.keys(), "historical node receipt schema")
            # portal-rs/crates/admin/src/control/result_schema.rs:193-222 checks the IDs
            # and completion. portal-rs/crates/admin/src/control/result_schema.rs:284-294
            # echoes the requested World state in a success.
            expected_fields = {
                "request_id": original["request_id"],
                "operation_id": original["admin_operation_id"],
                "ledger_id": recorded["ledger_id"],
                "completed_at": recorded["completed_at"],
                "preview": None,
            }
            self.assertEqual(receipt["result"]["operation"], original["operation"],
                             "historical receipt operation mismatch")
            self.assertEqual(receipt["result"]["result"]["state"], original["params"]["state"],
                             "historical receipt state mismatch")
        else:
            # portal-rs/crates/admin/src/control/signer.rs:156-181 defines the closed result
            # envelope. portal-rs/crates/admin/src/control/http.rs:501-511 binds the claimant
            # and portal-rs/crates/admin/src/control/signer.rs:348-371 verifies its signature.
            schema = _load(ROOT / "result.schema.json")
            self.assertTrue(_check_schema(receipt, schema, schema["$defs"]), "historical agent receipt schema")
            self.assertEqual(receipt["agent_id"], original_agent, "historical receipt claimant mismatch")
            try:
                public_key = trusted_registry_key(
                    registry, environment=environment, purpose="agent_result",
                    key_id=result_key_id_for_epoch(policies, original_agent, original_epoch),
                    owner=(original_agent, original_epoch), now=receipt["completed_at"],
                )
            except ReceiverError as error:
                self.fail(f"untrusted historical agent receipt key: {error}")
            self.assertTrue(verify_signed_object(receipt, public_key),
                            "invalid historical agent receipt signature")

            # portal-rs/crates/admin/src/control/result_schema.rs:185-222 binds the terminal
            # result to the original request. portal-rs/crates/admin/src/control/store.rs:1129-1136
            # binds the ledger and status.
            # The original 705 ops.alerts.ack dispatch records this specific refusal.
            expected_fields = {
                "request_id": original["request_id"],
                "admin_operation_id": original["admin_operation_id"],
                "game_ledger_id": "019a5620-0000-7000-8000-000000000034",
                "audit_event_ids": [],
                "effective_revision": None,
                "completed_at": "2026-11-05T12:00:00Z",
                "status": "rejected",
                "result": None,
                "error": {"code": "ADM_TARGET_NOT_FOUND", "message": "AdmTargetNotFound", "retryable": False},
                "dry_run_preview": None,
                "progress": None,
            }
        for field, expected in expected_fields.items():
            self.assertIn(field, receipt, f"historical receipt {field} missing")
            self.assertEqual(receipt[field], expected, f"historical receipt {field} mismatch")
        return receipt

    def test_705_checks_agent_key_at_original_completion(self):
        bundle = self.wire["705"]["poll_item"]["history"]
        for validity in ({"not_before": "2026-11-05T12:00:01Z"},
                         {"not_after": "2026-11-05T12:00:00Z"}, {"revoked": True}):
            with self.subTest(validity=validity):
                policies = deepcopy(self.policies)
                policies["key_examples"]["agent"]["validity"].update(validity)
                with self.assertRaisesRegex(AssertionError, "untrusted historical agent receipt key"):
                    self.check_historical_receipt(bundle, replay_ref="705", policies=policies)

    def test_historical_evidence_consumers_refuse_revoked_control_key(self):
        control = _load(FIXTURES / "control.json")
        policies = deepcopy(self.policies)
        policies["key_examples"]["control"].setdefault("validity", {})["revoked"] = True
        for ref, bundle in (
            ("704", self.wire["704"]["poll_item"]["history"]),
            ("705", self.wire["705"]["poll_item"]["history"]),
            ("704", control["attest_receipt"]["request"]),
            ("704", control["bridge_bare_delivery"]["request"]),
            ("704", control["recover_bare_disposition"]["frame"]["payload"]),
        ):
            with self.subTest(ref=ref, bundle_kind=bundle.get("kind")):
                with self.assertRaisesRegex(AssertionError, "invalid historical evidence signature"):
                    self.check_historical_receipt(bundle, replay_ref=ref, policies=policies)

    def test_historical_evidence_rejects_one_bit_signature_changes(self):
        control = _load(FIXTURES / "control.json")
        cases = {
            "704 replay": ("704", self.wire["704"]["frame"]["payload"]),
            "705 replay": ("705", self.wire["705"]["frame"]["payload"]),
            "attestation": ("704", control["attest_receipt"]["request"]),
            "bridge": ("704", control["bridge_bare_delivery"]["request"]),
            "706 settlement": ("704", control["recover_bare_disposition"]["frame"]["payload"]),
        }
        for name, (replay_ref, original) in cases.items():
            with self.subTest(bundle=name):
                bundle = deepcopy(original)
                evidence = bundle["evidence"]
                evidence["signature"] = _flip_signature(evidence["signature"])
                with self.assertRaisesRegex(AssertionError, "invalid historical evidence signature"):
                    self.check_historical_receipt(bundle, replay_ref=replay_ref)

    def test_705_rejects_one_bit_agent_receipt_signature_change(self):
        bundle = deepcopy(self.wire["705"]["frame"]["payload"])
        receipt = json.loads(_unb64(bundle["receipt_base64url"]))
        receipt["signature"] = _flip_signature(receipt["signature"])
        receipt_bytes = _jcs(receipt)
        bundle["receipt_base64url"] = _b64(receipt_bytes)
        # Refresh and re-sign the enclosing evidence to isolate the receipt signature.
        evidence = bundle["evidence"]
        evidence["receipt_sha256"] = _digest(receipt_bytes)
        evidence["signature"] = _sign_fixture(evidence, "44")
        with self.assertRaisesRegex(AssertionError, "invalid historical agent receipt signature"):
            self.check_historical_receipt(bundle, replay_ref="705")

    def check_704_publication_binding(self, item):
        poll = item["poll_item"]
        assignment = poll["assignment"]
        frame = item["frame"]
        self.assertEqual(len(item["publication"]), 2)
        self.assertEqual(assignment["dispatch_ref"], frame["dispatch_ref"], "704 assignment dispatch_ref")
        world_id = poll["request"]["target"]["world_id"]
        self.assertIsNotNone(world_id)
        self.assertEqual(assignment["route"], f"world/{world_id}", "704 assignment route")
        self.assertEqual(frame["route"], assignment["route"])
        for publication, publisher in zip(item["publication"], (("agent-a", 10), ("agent-b", 11)), strict=True):
            proof = _assert_disposition_proof(
                publication, frame, assignment, *publisher, policies=self.policies,
            )
            for field in ("dispatch_ref", "route"):
                self.assertEqual(proof[field], assignment[field], f"704 publication {field}")

    def check_replay_disclosure_grant(self, poll, frame):
        assignment = poll["assignment"]
        history = poll["history"]
        grant = history["grant"]
        for field in ("dispatch_ref", "request_fingerprint", "history_ref"):
            self.assertEqual(grant[field], assignment[field], f"grant {field} must match the assignment")
        self.assertEqual(grant["history_ref"], _digest(_jcs(history["evidence"])),
                         "grant history_ref must match the signed evidence")

        issued_at = datetime.fromisoformat(grant["issued_at"])
        expires_at = datetime.fromisoformat(grant["expires_at"])
        recorded_at = datetime.fromisoformat(frame["recorded_at"])
        request_expires_at = datetime.fromisoformat(poll["request"]["expires_at"])
        self.assertLess(issued_at, expires_at, "grant interval must be non-empty")
        self.assertLessEqual(issued_at, recorded_at, "grant must be live at the fixture recording time")
        self.assertLess(recorded_at, expires_at, "grant must be live at the fixture recording time")
        self.assertLessEqual(expires_at, request_expires_at)
        self.assertLessEqual(expires_at - issued_at, timedelta(seconds=self.policies["bounds"]["grant_seconds"]))
        if assignment["dispatch_ref"] == "705":
            # The conformance case issues both together and keeps the reader session live past request expiry.
            self.assertEqual(issued_at, datetime.fromisoformat(poll["request"]["issued_at"]))
            self.assertEqual(expires_at, request_expires_at)

    def test_704_rejects_assignment_dispatch_or_route_mismatch(self):
        for field, replacement in (("dispatch_ref", "999"), ("route", "global")):
            with self.subTest(field=field):
                item = deepcopy(self.wire["704"])
                item["poll_item"]["assignment"][field] = replacement
                with self.assertRaisesRegex(AssertionError, f"704 assignment {field}"):
                    self.check_704_publication_binding(item)

    def check_705_first_posts(self, contract, poll):
        marker = "- `disposition_replay_grant_expires_and_revocation_fences_acceptance`"
        case = next(line for line in contract.splitlines() if line.startswith(marker))
        clock = r"`([0-9]{2}:[0-9]{2}:[0-9]{2}Z)`"
        session = re.search(r"reader session live through " + clock, case)
        accepted = re.search(r"first POST at " + clock + r" returns HTTP (\d+) and settles once", case)
        denied = re.search(
            r"first POST at " + clock + r" returns HTTP (\d+) `(ADM_[A-Z_]+)`"
            r" with `retryable:(false|true)` and zero terminal transitions",
            case,
        )
        self.assertIsNotNone(session)
        self.assertIsNotNone(accepted)
        self.assertIsNotNone(denied)
        grant = poll["history"]["grant"]
        issued_at = datetime.fromisoformat(grant["issued_at"])
        expires_at = datetime.fromisoformat(grant["expires_at"])
        session_expires_at = datetime.combine(issued_at.date(), time.fromisoformat(session[1]))
        self.assertEqual(expires_at, min(
            issued_at + timedelta(seconds=self.policies["bounds"]["grant_seconds"]),
            datetime.fromisoformat(poll["request"]["expires_at"]),
            session_expires_at,
        ))
        accepted_at = datetime.combine(issued_at.date(), time.fromisoformat(accepted[1]))
        denied_at = datetime.combine(issued_at.date(), time.fromisoformat(denied[1]))
        self.assertLessEqual(issued_at, accepted_at)
        self.assertLess(accepted_at, expires_at, "705 successful first POST must have a live grant")
        self.assertEqual(accepted_at, expires_at - timedelta(seconds=1))
        self.assertEqual(denied_at, expires_at)
        self.assertEqual(int(accepted[2]), self.http["bare_ack"]["status"])
        refusal = self.http["ADM_FORBIDDEN"]
        self.assertEqual(int(denied[2]), refusal["status"])
        self.assertEqual({"error": {"code": denied[3], "retryable": json.loads(denied[4])}},
                         json.loads(refusal["body_utf8"]))
        return accepted_at

    def test_705_first_post_outcomes_follow_effective_grant_expiry(self):
        item = self.wire["705"]
        accepted_at = self.check_705_first_posts(self.contract, item["poll_item"])
        self.assertEqual(datetime.fromisoformat(item["first_post_at"]), accepted_at)

    def test_705_rejects_first_post_after_grant_expiry(self):
        changed = self.contract.replace("first POST at `12:00:59Z`", "first POST at `12:05:09Z`", 1)
        self.assertNotEqual(changed, self.contract)
        with self.assertRaisesRegex(AssertionError, "705 successful first POST"):
            self.check_705_first_posts(changed, self.wire["705"]["poll_item"])

    def test_replay_disclosure_grants_reject_misbindings_and_invalid_intervals(self):
        for ref, other in (("704", "705"), ("705", "704")):
            other_grant = self.wire[other]["poll_item"]["history"]["grant"]
            item = self.wire[ref]
            grant = item["poll_item"]["history"]["grant"]
            recorded_at = datetime.fromisoformat(item["frame"]["recorded_at"])
            for field, replacement, message in (
                ("dispatch_ref", other_grant["dispatch_ref"], "grant dispatch_ref"),
                ("request_fingerprint", other_grant["request_fingerprint"], "grant request_fingerprint"),
                ("history_ref", other_grant["history_ref"], "grant history_ref"),
                ("expires_at", grant["issued_at"], "grant interval must be non-empty"),
                ("expires_at", item["frame"]["recorded_at"], "grant must be live"),
                ("issued_at", (recorded_at + timedelta(seconds=1)).isoformat().replace("+00:00", "Z"),
                 "grant must be live"),
            ):
                with self.subTest(dispatch=ref, field=field, replacement=replacement):
                    changed = deepcopy(item)
                    changed["poll_item"]["history"]["grant"][field] = replacement
                    with self.assertRaisesRegex(AssertionError, message):
                        self.check_replay_disclosure_grant(changed["poll_item"], changed["frame"])

    def collision_proofs(self):
        section = self.contract.split("Canonical publication proofs before header", 1)[1]
        section = section.split("Canonical successor grant evidence", 1)[0]
        proofs = [json.loads(body) for body in re.findall(r"```json\n([^\n]+)\n```", section)]
        self.assertEqual(len(proofs), 2)
        return proofs

    def check_701_disposition_proofs(self, item, successor):
        publications = item.get("publication", [])
        self.assertEqual(len(publications), 2, "701 requires original and successor disposition proofs")
        dispatch = item["poll_item"]["assignment"]
        changed = item["changed_bytes"]
        _assert_disposition_proof(publications[0], item["frame"], dispatch,
                                  dispatch["agent_id"], dispatch["owner_epoch"], policies=self.policies)
        _assert_disposition_proof(publications[1], item["frame"], dispatch,
                                  successor["publisher_agent_id"], successor["publishing_epoch"],
                                  policies=self.policies)
        _assert_disposition_proof(changed, changed["frame"], dispatch,
                                  dispatch["agent_id"], dispatch["owner_epoch"], policies=self.policies)

    def test_successor_proof_keeps_the_collision_body(self):
        item = self.wire["701"]
        proofs = self.collision_proofs()
        self.check_701_disposition_proofs(item, proofs[1])
        self.assertEqual(item["publication"], [
            {"proof": proof, "header_base64url": _b64(_jcs(proof))} for proof in proofs
        ])
        self.assertEqual([(p["publisher_agent_id"], p["publishing_epoch"]) for p in proofs],
                         [("agent-a", 10), ("agent-b", 11)])
        self.assertEqual({p["body_sha256"] for p in proofs}, {_digest(_jcs(item["frame"]))})
        self.assertNotEqual(proofs[0]["signature"], proofs[1]["signature"])

    def test_701_disposition_posts_reject_result_purpose(self):
        successor = self.collision_proofs()[1]
        for index, post in enumerate(("original", "successor", "changed_body")):
            with self.subTest(post=post):
                item = deepcopy(self.wire["701"])
                publication = (*item["publication"], item["changed_bytes"])[index]
                publication["proof"]["purpose"] = "result"
                publication["proof"]["signature"] = _sign_fixture(publication["proof"], "33" if index == 1 else "22")
                publication["header_base64url"] = _b64(_jcs(publication["proof"]))
                with self.assertRaisesRegex(AssertionError, "disposition proof purpose"):
                    self.check_701_disposition_proofs(item, successor)

    def test_701_collision_is_a_preseeded_receiver_only_vector(self):
        item = self.wire["701"]
        self.assertEqual(item["scope"], "synthetic_receiver_only")
        self.assertIn("Seed the receivers with the conflicting `policy_original` binding", self.contract)
        poll = item["poll_item"]
        self.assertEqual(poll["request"], item["request"])
        request = item["request"]
        self.assertEqual(request["request_id"], request["admin_operation_id"])
        self.assertNotEqual(request["nonce"], _b64(UUID(request["request_id"]).bytes))
        self.assertEqual(poll["assignment"]["request_fingerprint"], _digest(_jcs(request)))
        self.assertEqual(item["frame"]["kind"], "binding_conflict")

    def test_705_requests_have_pinned_issuer_shape(self):
        item = self.wire["705"]
        poll = item["poll_item"]
        for name, request in (("fresh", item["request"]), ("poll", poll["request"]),
                              ("original", item["historical_request"])):
            with self.subTest(envelope=name):
                actor = request["actor"]
                self.assertRegex(actor["admin_id"], r"\A[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\Z")
                self.assertEqual(request["nonce"], _b64(UUID(request["request_id"]).bytes))
                for field in ("ip_hash", "session_ref"):
                    self.assertRegex(actor[field], r"\A[0-9a-f]{64}\Z")
                self.assertEqual((request["operation"], request["operation_version"]), ("ops.alerts.ack", 1))
                target = request["target"]
                for field in ("world_id", "node_id"):
                    self.assertEqual(str(UUID(target[field])), target[field])
                self.assertEqual(poll["assignment"]["route"], f"world/{target['world_id']}")
        original = item["historical_request"]
        self.assertEqual(original["admin_operation_id"], original["request_id"])
        self.assertEqual(item["request"]["target"], original["target"])
        self.assertEqual(item["frame"]["route"], poll["assignment"]["route"])

    def test_705_historical_refusal_has_pinned_error(self):
        payload = self.wire["705"]["frame"]["payload"]
        self.check_historical_receipt(payload, replay_ref="705")

    def test_705_rejects_resigned_historical_receipt_mismatches(self):
        from unittest.mock import patch

        original = self.wire["705"]
        replay_id = original["request"]["request_id"]
        for field, changes, suffix, message in (
            ("request_id", {"request_id": replay_id}, b"", "receipt request_id"),
            ("admin_operation_id", {"admin_operation_id": replay_id}, b"", "receipt admin_operation_id"),
            ("game_ledger_id", {"game_ledger_id": replay_id}, b"", "receipt game_ledger_id"),
            ("audit_event_ids", {"audit_event_ids": [replay_id]}, b"", "receipt audit_event_ids"),
            ("effective_revision", {"effective_revision": replay_id}, b"", "receipt effective_revision"),
            ("completed_at", {"completed_at": "2026-11-05T12:00:01Z"}, b"", "receipt completed_at"),
            ("nonterminal", {"status": "accepted"}, b"", "receipt status"),
            ("different terminal status", {"status": "failed"}, b"", "receipt status"),
            ("different refusal", {"error": {"code": "ADM_FORBIDDEN", "message": "Forbidden",
                                             "retryable": False}}, b"", "receipt error"),
            ("open envelope", {"extra": True}, b"", "agent receipt schema"),
            ("non-null result", {"result": {
                "alert_id": original["historical_request"]["params"]["alert_id"],
                "acknowledged_at": "2026-11-05T12:00:00Z",
            }}, b"", "receipt result"),
            ("progress", {"progress": {"step": 0, "of": 1, "text": "unexpected"}}, b"", "receipt progress"),
            ("noncanonical bytes", {}, b" ", "receipt canonical bytes"),
        ):
            with self.subTest(field=field):
                item = deepcopy(original)
                frame = item["frame"]
                payload = frame["payload"]
                receipt = json.loads(_unb64(payload["receipt_base64url"]))
                receipt.update(changes)
                receipt["signature"] = _sign_fixture(receipt, "22")
                receipt_bytes = _jcs(receipt) + suffix
                evidence = payload["evidence"]
                evidence["receipt_sha256"] = _digest(receipt_bytes)
                evidence["signature"] = _sign_fixture(evidence, "44")
                payload["receipt_base64url"] = _b64(receipt_bytes)

                poll = item["poll_item"]
                poll["history"].update(deepcopy(payload))
                history_ref = _digest(_jcs(evidence))
                poll["assignment"]["history_ref"] = history_ref
                poll["history"]["grant"]["history_ref"] = history_ref
                frame_digest = _digest(_jcs(frame))
                for publication in item["publication"]:
                    proof = publication["proof"]
                    proof["body_sha256"] = frame_digest
                    proof["signature"] = _sign_fixture(proof, "22")
                    publication["header_base64url"] = _b64(_jcs(proof))
                ack = json.loads(self.http["disposition_ack_705"]["body_utf8"])
                ack["body_sha256"] = frame_digest
                http = {**self.http, "disposition_ack_705": {"status": 200, "body_utf8": _jcs(ack).decode()}}
                contract = self.contract.replace(_digest(_jcs(original["frame"])), frame_digest)
                with (patch.object(self, "wire", {**self.wire, "705": item}),
                      patch.object(self, "contract", contract), patch.object(self, "http", http)):
                    self.test_disposition_ack_bytes_bind_each_accepted_frame()
                    with self.assertRaisesRegex(AssertionError, message):
                        self.test_wire_bundles_match_schema_markdown_and_header_bytes()

    def test_node_receipt_consumers_reject_resigned_evidence_for_other_issuance(self):
        control = _load(FIXTURES / "control.json")
        for consumer, original in (
            ("704 replay", self.wire["704"]["poll_item"]["history"]),
            ("attestation", control["attest_receipt"]["request"]),
            ("bridge", control["bridge_bare_delivery"]["request"]),
            ("706 settlement", control["recover_bare_disposition"]["frame"]["payload"]),
        ):
            for field, replacement in (
                ("original_request_id", self.wire["704"]["request"]["request_id"]),
                ("admin_operation_id", self.wire["705"]["historical_request"]["admin_operation_id"]),
                ("original_request_fingerprint", _digest(_jcs(self.wire["704"]["request"]))),
            ):
                with self.subTest(consumer=consumer, field=field):
                    bundle = deepcopy(original)
                    bundle["evidence"][field] = replacement
                    bundle["evidence"]["signature"] = _sign_fixture(bundle["evidence"], "44")
                    with self.assertRaisesRegex(AssertionError, f"historical evidence {field}"):
                        self.check_historical_receipt(bundle)

    def test_node_receipt_consumers_reject_resigned_receipt_for_replay(self):
        control = _load(FIXTURES / "control.json")
        replay = self.wire["704"]
        for consumer, original in (
            ("704 replay", replay["poll_item"]["history"]),
            ("attestation", control["attest_receipt"]["request"]),
            ("bridge", control["bridge_bare_delivery"]["request"]),
            ("706 settlement", control["recover_bare_disposition"]["frame"]["payload"]),
        ):
            with self.subTest(consumer=consumer):
                bundle = deepcopy(original)
                receipt = json.loads(_unb64(bundle["receipt_base64url"]))
                receipt["request_id"] = replay["request"]["request_id"]
                receipt_bytes = _jcs(receipt)
                bundle["receipt_base64url"] = _b64(receipt_bytes)
                evidence = bundle["evidence"]
                evidence["receipt_sha256"] = _digest(receipt_bytes)
                evidence["signature"] = _sign_fixture(evidence, "44")
                with self.assertRaisesRegex(AssertionError, "historical receipt request_id mismatch"):
                    self.check_historical_receipt(bundle)

    def test_node_receipt_rejects_resigned_shape_and_outcome_mismatches(self):
        replay = self.wire["704"]
        original = replay["frame"]["payload"]
        replay_id = replay["request"]["request_id"]
        for field, changes, suffix, message in (
            ("operation_id", {"operation_id": replay_id}, b"", "receipt operation_id mismatch"),
            ("ledger_id", {"ledger_id": replay_id}, b"", "receipt ledger_id mismatch"),
            ("completed_at", {"completed_at": "2026-11-05T12:00:01.000000Z"}, b"", "receipt completed_at mismatch"),
            ("open envelope", {"agent_id": "agent-a"}, b"", "node receipt schema"),
            ("nonterminal", {"result": None}, b"", "node receipt schema"),
            ("dry_run", {"preview": {"digest": _digest(b"[]"), "effects": []}}, b"", "receipt preview mismatch"),
            ("wrong operation", {"result": {"operation": "world.motd.set", "result": {
                "text": "Maintenance",
            }}}, b"", "receipt operation mismatch"),
            ("wrong result state", {"result": {"operation": "world.state.set", "result": {
                "state": "closed", "previous_state": "open", "sessions_kicked": 0,
            }}}, b"", "receipt state mismatch"),
            ("noncanonical bytes", {}, b" ", "receipt canonical bytes"),
            ("invalid UTF-8", {}, b"\xff", "invalid historical receipt JSON"),
        ):
            with self.subTest(field=field):
                bundle = deepcopy(original)
                receipt = json.loads(_unb64(bundle["receipt_base64url"]))
                receipt.update(changes)
                receipt_bytes = _jcs(receipt) + suffix
                bundle["receipt_base64url"] = _b64(receipt_bytes)
                evidence = bundle["evidence"]
                evidence["receipt_sha256"] = _digest(receipt_bytes)
                evidence["signature"] = _sign_fixture(evidence, "44")
                with self.assertRaisesRegex(AssertionError, message):
                    self.check_historical_receipt(bundle)

    def test_node_receipt_rejects_resigned_evidence_for_other_claimant(self):
        original = self.wire["704"]["frame"]["payload"]
        for field, value in (
            ("original_agent_id", "agent-b"), ("original_owner_epoch", 11), ("route", "global"),
        ):
            with self.subTest(field=field):
                bundle = deepcopy(original)
                evidence = bundle["evidence"]
                evidence[field] = value
                evidence["signature"] = _sign_fixture(evidence, "44")
                with self.assertRaisesRegex(AssertionError, f"historical evidence {field} mismatch"):
                    self.check_historical_receipt(bundle)

    def check_issued_request_bytes(self, request, fingerprint):
        self.assertEqual(request["signer_key_id"], "platform-admin-signer-1", "issuer key ID")
        self.assertEqual(request["signature"], _sign_platform_fixture(request), "issuer signature")
        self.assertEqual(_digest(_jcs(request)), fingerprint, "signed request fingerprint")

    def test_platform_issuer_key_and_signed_bytes_match_all_seven_requests(self):
        fingerprints = self.documented_request_fingerprints()
        for ref, name in (("704", "world"), ("705", "ban")):
            item = self.wire[ref]
            poll = item["poll_item"]
            replay = fingerprints[f"{name}_replay"]
            original = fingerprints[f"{name}_original"]
            for label, request, fingerprint in (
                ("fresh", item["request"], replay),
                ("poll", poll["request"], replay),
                ("original", item["historical_request"], original),
            ):
                with self.subTest(dispatch=ref, envelope=label):
                    self.check_issued_request_bytes(request, fingerprint)
            self.assertEqual(poll["assignment"]["request_fingerprint"], replay)
            self.assertEqual(poll["history"]["evidence"]["original_request_fingerprint"], original)

        exchanges = _load(FIXTURES / "control.json")
        lookup = exchanges["lookup_bare_issuance"]["response"]["request"]
        evidence = exchanges["bridge_bare_delivery"]["request"]["evidence"]
        self.check_issued_request_bytes(lookup, fingerprints["world_original"])
        self.assertEqual(evidence["original_request_fingerprint"], fingerprints["world_original"])

    def test_705_rejects_historical_request_resigned_with_old_issuer_id(self):
        item = deepcopy(self.wire["705"])
        original = item["historical_request"]
        self.assertEqual(original["signature"], _sign_platform_fixture(original))
        original["signer_key_id"] = "fixture-platform"
        original["signature"] = _sign_platform_fixture(original)
        with self.assertRaisesRegex(AssertionError, "issuer key ID"):
            self.check_issued_request_bytes(original, self.documented_request_fingerprints()["ban_original"])
        with self.assertRaisesRegex(AssertionError, "fingerprint"):
            self.check_705_original_signing_audit(item)

    def check_705_original_signing_audit(self, item):
        original = item["historical_request"]
        evidence = item["poll_item"]["history"]["evidence"]
        self.assertEqual(evidence["original_request_fingerprint"], _digest(_jcs(original)),
                         "705 original signed request fingerprint")
        self.assertEqual(item.get("historical_signing_audit"), {
            "actor": original["actor"]["admin_id"],
            "action": "admin.control.phase2.signed",
            "target": original["request_id"],
            "before": None,
            "after": None,
            "request_id": original["request_id"],
        }, "705 original signing audit must match the original issuance")

    def test_705_signing_audit_matches_original_issuance(self):
        self.check_705_original_signing_audit(self.wire["705"])

    def test_705_rejects_missing_or_misbound_signing_audit(self):
        for field in ("removed", "request_id", "target", "actor"):
            with self.subTest(field=field):
                item = deepcopy(self.wire["705"])
                if field == "removed":
                    del item["historical_signing_audit"]
                else:
                    request = item["request"]
                    replacement = (item["poll_item"]["history"]["grant"]["principal_admin_id"]
                                   if field == "actor" else request["request_id"])
                    item["historical_signing_audit"][field] = replacement
                with self.assertRaisesRegex(AssertionError, "705 original signing audit"):
                    self.check_705_original_signing_audit(item)

    def check_705_disposition_proof(self, item, *, authenticated_publisher=None):
        from tools.agents.tests.test_gpo0_error_stage_conformance import (
            ReceiverError,
            authenticate_publication_session,
            receive_post,
            require_current_route_owner,
            result_key_id_for_epoch,
            visible_original_dispatch_refs,
        )

        publications = item.get("publication", [])
        if not isinstance(publications, list) or len(publications) != 1:
            raise ReceiverError("Outer header decode", "705 requires exactly one disposition proof")
        dispatch = item["poll_item"]["assignment"]
        hello = self.policies["negotiation"]
        claimant = "agent-a"
        if authenticated_publisher is None:
            authenticated_hello = hello
        else:
            # The agent-b probes model a separately authenticated session with its own key.
            claimant, epoch = authenticated_publisher
            authenticated_hello = dict(hello, verified_agent_id=claimant, session_epoch=epoch,
                                       result_key_id=result_key_id_for_epoch(self.policies, claimant, epoch),
                                       world_scope=[])

        def publication_authority():
            return authenticate_publication_session(
                authenticated_hello, self.policies["key_examples"], claimant=claimant, environment="staging",
                generation=self.policies["current_admission_generation"],
                now=item["first_post_at"],
            )

        def dispatch_visibility(publisher):
            return dispatch, visible_original_dispatch_refs(self.wire, self.bridge, publisher,
                                                            authenticated_hello.get("world_scope"))

        def disposition_authority(publisher):
            require_current_route_owner(self.policies["route_owners"], dispatch["route"], publisher)

        receive_post(
            "disposition", _jcs(item["frame"]), negotiated=True, publication=publications[0],
            dispatch=dispatch, publisher=(dispatch["agent_id"], dispatch["owner_epoch"]),
            publication_authority=publication_authority, dispatch_visibility=dispatch_visibility,
            disposition_authority=disposition_authority,
        )

    def test_705_superseded_route_owner_refuses_original_publisher(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        item = self.wire["705"]
        policies = deepcopy(self.policies)
        route = item["poll_item"]["assignment"]["route"]
        for owner in ({"agent_id": "agent-b", "owner_epoch": 11}, {"agent_id": "agent-a", "owner_epoch": 11}):
            with self.subTest(owner=owner), patch.object(self, "policies", policies):
                policies["route_owners"][route] = owner
                with assert_stage_error(self, "Delivery ownership", "current route owner"):
                    self.check_705_disposition_proof(item)

    def test_705_first_publication_checks_key_at_post_time(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        item = self.wire["705"]
        expires = datetime.fromisoformat(item["poll_item"]["history"]["grant"]["expires_at"])
        post_time = expires - timedelta(seconds=1)
        policies = deepcopy(self.policies)
        validity = policies["key_examples"]["agent"]["validity"]
        with patch.object(self, "policies", policies):
            validity["not_after"] = expires.isoformat()
            self.check_705_disposition_proof(item)
            validity["not_after"] = post_time.isoformat()
            with assert_stage_error(self, "Signer trust", "inactive result key"):
                self.check_705_disposition_proof(item)

    def test_disposition_missing_required_member_precedes_body_hash(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        for member in ("request_id", "admin_operation_id", "payload"):
            with self.subTest(member=member):
                item = deepcopy(self.wire["705"])
                del item["frame"][member]
                with assert_stage_error(self, "Params", "typed disposition"):
                    self.check_705_disposition_proof(item)

    def test_705_disposition_proof_is_bound_to_its_dispatch(self):
        self.check_705_disposition_proof(self.wire["705"])

    def test_705_binds_proof_publisher_to_authenticated_signing_key(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        wire = deepcopy(self.wire)
        assignment = wire["701"]["poll_item"]["assignment"]
        assignment.update(agent_id="agent-b", owner_epoch=11)
        item = wire["705"]
        publication = item["publication"][0]
        proof = publication["proof"]
        # Give the authenticated signer a visible reference while the proof declares agent-a/10.
        proof["dispatch_ref"] = assignment["dispatch_ref"]
        proof["signature"] = _sign_fixture(proof, "33")
        publication["header_base64url"] = _b64(_jcs(proof))
        with patch.object(self, "wire", wire):
            with assert_stage_error(self, "Authority/scope", "disposition proof publisher_agent_id"):
                self.check_705_disposition_proof(item, authenticated_publisher=("agent-b", 11))

    def test_705_requires_non_null_publication_header(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        item = {**self.wire["705"], "publication": [None]}
        with assert_stage_error(self, "Outer header decode", "invalid publication header encoding"):
            self.check_705_disposition_proof(item)

    def test_705_rejects_corrupt_disposition_proof_signature(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        item = deepcopy(self.wire["705"])
        publication = item["publication"][0]
        proof = publication["proof"]
        signature = bytearray(_unb64(proof["signature"]))
        signature[0] ^= 1
        proof["signature"] = _b64(signature)
        publication["header_base64url"] = _b64(_jcs(proof))
        with assert_stage_error(self, "Signature", "705 publication signature"):
            self.check_705_disposition_proof(item)

    def test_705_rejects_noncanonical_disposition_proof(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        original = self.wire["705"]
        for field, mutation, publication in _noncanonical_publications(original["publication"][0]):
            with self.subTest(field=field, mutation=mutation):
                item = {**original, "publication": [publication]}
                stage = "Outer header decode" if field == "header" else "Signature"
                with assert_stage_error(self, stage, "invalid .* encoding"):
                    self.check_705_disposition_proof(item)

    def test_705_rejects_missing_or_mismatched_disposition_proof(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        collision = self.wire["701"]
        dispatch = self.wire["705"]["poll_item"]["assignment"]
        for field, replacement in (
            ("removed", None),
            ("purpose", "result"),
            ("route", collision["poll_item"]["assignment"]["route"]),
            ("request_fingerprint", _digest(_jcs(collision["request"]))),
            ("publisher_agent_id", self.collision_proofs()[1]["publisher_agent_id"]),
            ("publishing_epoch", dispatch["owner_epoch"] + 1),
        ):
            with self.subTest(mutation=field):
                item = deepcopy(self.wire["705"])
                if field == "removed":
                    item["publication"].clear()
                    stage = "Outer header decode"
                    message = "requires exactly one disposition proof"
                else:
                    publication = item["publication"][0]
                    publication["proof"][field] = replacement
                    publication["proof"]["signature"] = _sign_fixture(publication["proof"], "22")
                    publication["header_base64url"] = _b64(_jcs(publication["proof"]))
                    stage = {
                        "route": "Fingerprint/idempotency",
                        "request_fingerprint": "Fingerprint/idempotency",
                        "publisher_agent_id": "Authority/scope",
                        "publishing_epoch": "Authority/scope",
                        "purpose": "Params",
                    }[field]
                    message = f"disposition proof {field}"
                with assert_stage_error(self, stage, message):
                    self.check_705_disposition_proof(item)

    def test_705_visible_dispatch_fingerprint_conflict(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError

        item = deepcopy(self.wire["705"])
        publication = item["publication"][0]
        proof = publication["proof"]
        proof["request_fingerprint"] = _digest(_jcs(self.wire["701"]["request"]))
        proof["signature"] = _sign_fixture(proof, "22")
        publication["header_base64url"] = _b64(_jcs(proof))
        with self.assertRaisesRegex(ReceiverError, "disposition proof request_fingerprint") as caught:
            self.check_705_disposition_proof(item)
        self.assertEqual(caught.exception.response, self.http["ADM_IDEMPOTENCY_CONFLICT"])

    def test_705_visible_sibling_dispatch_is_a_conflict(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError

        item = deepcopy(self.wire["705"])
        publication = item["publication"][0]
        proof = publication["proof"]
        proof["dispatch_ref"] = self.wire["704"]["poll_item"]["assignment"]["dispatch_ref"]
        proof["signature"] = _sign_fixture(proof, "22")
        publication["header_base64url"] = _b64(_jcs(proof))
        with self.assertRaises(ReceiverError) as caught:
            self.check_705_disposition_proof(item)
        self.assertEqual(caught.exception.response, self.http["ADM_IDEMPOTENCY_CONFLICT"])

    def test_705_authenticates_negotiated_publisher_before_dispatch_visibility(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError

        for mutation, code in (
            ("revoked", "ADM_SIGNER_UNTRUSTED"),
            ("expired", "ADM_SIGNER_UNTRUSTED"),
            ("stale key epoch", "ADM_FORBIDDEN"),
            ("missing scope", "ADM_TARGET_NOT_FOUND"),
        ):
            for ref in ("704", "999"):
                with self.subTest(mutation=mutation, ref=ref):
                    policies = deepcopy(self.policies)
                    hello = policies["negotiation"]
                    if mutation == "missing scope":
                        hello.pop("world_scope", None)
                    elif mutation == "stale key epoch":
                        hello["session_epoch"] = 11
                    else:
                        validity = policies["key_examples"]["agent"]["validity"]
                        if mutation == "revoked":
                            validity["revoked"] = True
                        else:
                            validity["not_after"] = self.wire["705"]["first_post_at"]
                    item = deepcopy(self.wire["705"])
                    publication = item["publication"][0]
                    proof = publication["proof"]
                    proof["dispatch_ref"] = ref
                    proof["signature"] = _sign_fixture(proof, "22")
                    publication["header_base64url"] = _b64(_jcs(proof))
                    with patch.object(self, "policies", policies):
                        with self.assertRaises(ReceiverError) as caught:
                            self.check_705_disposition_proof(item)
                    self.assertEqual(caught.exception.response, self.http[code])

    def test_705_foreign_and_unknown_refs_have_identical_404s(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError

        for ref in ("705", "999"):
            item = deepcopy(self.wire["705"])
            publication = item["publication"][0]
            proof = publication["proof"]
            proof.update(dispatch_ref=ref, publisher_agent_id="agent-b", publishing_epoch=11)
            proof["signature"] = _sign_fixture(proof, "33")
            publication["header_base64url"] = _b64(_jcs(proof))
            for revoked in (False, True):
                with self.subTest(ref=ref, original_key_revoked=revoked):
                    policies = deepcopy(self.policies)
                    policies["key_examples"]["agent"]["validity"]["revoked"] = revoked
                    with patch.object(self, "policies", policies):
                        with self.assertRaises(ReceiverError) as caught:
                            self.check_705_disposition_proof(item, authenticated_publisher=("agent-b", 11))
                    self.assertEqual(caught.exception.response, self.http["ADM_TARGET_NOT_FOUND"])

    def test_705_distinguishes_publisher_mismatch_from_foreign_dispatch(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError

        item = deepcopy(self.wire["705"])
        publication = item["publication"][0]
        proof = publication["proof"]
        proof["publisher_agent_id"] = self.collision_proofs()[1]["publisher_agent_id"]
        proof["signature"] = _sign_fixture(proof, "22")
        publication["header_base64url"] = _b64(_jcs(proof))
        with self.assertRaisesRegex(ReceiverError, "disposition proof publisher_agent_id") as caught:
            self.check_705_disposition_proof(item)
        self.assertEqual(caught.exception.response, self.http["ADM_FORBIDDEN"])

        successor = self.collision_proofs()[1]
        proof["publishing_epoch"] = successor["publishing_epoch"]
        proof["request_fingerprint"] = _digest(_jcs(self.wire["701"]["request"]))
        proof["signature"] = _sign_fixture(proof, "33")
        publication["header_base64url"] = _b64(_jcs(proof))
        with self.assertRaisesRegex(ReceiverError, "disposition proof dispatch_ref is not visible") as caught:
            self.check_705_disposition_proof(
                item, authenticated_publisher=(successor["publisher_agent_id"], successor["publishing_epoch"]),
            )
        self.assertEqual(caught.exception.response, self.http["ADM_TARGET_NOT_FOUND"])

    def test_changed_bytes_keep_id_and_refuse_the_second_body(self):
        item = self.wire["701"]
        self.assertIn("changed_bytes", item)
        changed = item["changed_bytes"]
        section = self.contract.split("For the changed-bytes vector, ", 1)[1].split("\n", 1)[0]
        expected = re.search(
            r"to `([^`]+)`.*frame hash is `([^`]+)`.*proof signature is `([^`]+)`", section
        )
        self.assertIsNotNone(expected)
        changed_at, body_hash, signature = expected.groups()
        self.assertEqual(changed["frame"], {**item["frame"], "recorded_at": changed_at})
        self.assertEqual(_digest(_jcs(changed["frame"])), body_hash)
        original = item["publication"][0]["proof"]
        self.assertNotEqual(original["body_sha256"], body_hash)
        self.assertEqual(changed["proof"], {**original, "body_sha256": body_hash, "signature": signature})
        self.assertEqual(changed["header_base64url"], _b64(_jcs(changed["proof"])))
        self.assertIn("the changed frame returns 422", section)
        self.assertEqual(self.http["ADM_IDEMPOTENCY_CONFLICT"]["status"], 422)

    def test_exact_http_mapping_and_revision_zero(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import documented_responses

        rows = documented_responses()
        self.assertEqual([stage for _, _, _, stage in rows if stage != "—"], [
            "Ingress guard", "Ingress body limit", "Outer header decode", "Signature", "Params", "Store",
            "Operation", "Signer trust", "Dispatch visibility", "Delivery ownership",
        ])
        cases = [(status, code, retryable) for status, code, retryable, _ in rows if code]
        self.assertEqual({code for _, code, _ in cases}, {key for key in self.http if key.startswith("ADM_")})
        self.assertEqual([code for status, code, _ in cases if status == "409"], ["ADM_AGENT_SUPERSEDED"])
        for status, code, retryable in cases:
            fixture = self.http[code]
            body = {"error": {"code": code, "retryable": retryable == "true"}}
            self.assertTrue(self.check("error", body))
            self.assertEqual(fixture, {"status": int(status), "body_utf8": _jcs(body).decode()})
        self.assertEqual(self.http["unknown_dispatch"], self.http["foreign_dispatch"])
        self.assertEqual(self.http["ADM_CONTROL_MISSING"]["status"], 404)
        self.assertEqual(self.http["ADM_TARGET_UNAVAILABLE"]["status"], 503)
        self.assertEqual(self.http["bare_ack"], {"status": 200, "body_utf8": '{"status":"recorded"}'})
        self.assertTrue(self.check("disposition_ack", json.loads(self.http["disposition_ack"]["body_utf8"])))
        recovery = _load(FIXTURES / "recovery.json")
        sequence = recovery["prepared_bare_post_requires_attested_receipt"]
        for index, name in enumerate(sequence["post_order"]):
            post = sequence["posts"][name]
            negotiated = self.http["bare_ack"] if post["receipt_agreement"] == "matches" else self.http["ADM_IDEMPOTENCY_CONFLICT"]
            legacy = self.http["legacy_illegal_transition"] if index else self.http["bare_ack"]
            for expected, key in ((negotiated, "response"), (legacy, "v1_response")):
                self.assertEqual(post[key], {"status": expected["status"], "body": json.loads(expected["body_utf8"])})

    def test_701_rejects_invalid_outer_publication_encoding(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        original = self.wire["701"]
        successor = original["publication"][1]["proof"]
        for index in range(3):
            with self.subTest(post=index):
                item = deepcopy(original)
                publication = (*item["publication"], item["changed_bytes"])[index]
                publication["header_base64url"] += "!!!!"
                with assert_stage_error(self, "Outer header decode", "invalid publication header encoding"):
                    self.check_701_disposition_proofs(item, successor)

                publication["proof"]["signature"] += "!!!!"
                publication["header_base64url"] = _b64(_jcs(publication["proof"]))
                with assert_stage_error(self, "Signature", "invalid disposition proof signature encoding"):
                    self.check_701_disposition_proofs(item, successor)

    def test_disposition_ack_bytes_bind_each_accepted_frame(self):
        control = _load(FIXTURES / "control.json")
        for ref, item in (("701", self.wire["701"]), ("704", self.wire["704"]), ("705", self.wire["705"]),
                          ("706", control["recover_bare_disposition"])):
            with self.subTest(dispatch=ref):
                frame = item["frame"]
                ack = {
                    "body_sha256": _digest(_jcs(frame)), "dispatch_ref": ref,
                    "disposition_id": frame["disposition_id"], "status": "recorded",
                }
                self.assertEqual(frame["dispatch_ref"], ref)
                self.assertTrue(self.check("disposition_ack", ack))
                ack_key = "disposition_ack" if ref == "701" else f"disposition_ack_{ref}"
                self.assertEqual(self.http.get(ack_key), {
                    "status": 200, "body_utf8": _jcs(ack).decode(),
                })

    def test_node_receipt_timestamp_uses_six_fractional_digits(self):
        receipt = _load(FIXTURES / "node-reply.json")["receipt"]
        self.assertRegex(receipt["completed_at"], r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{6}Z\Z")

    def check_control_receipt_exchange(self, exchange, *, policies=None):
        return self.check_historical_receipt(exchange["request"], policies=policies,
                                             accepting_db_now=exchange["db_now"])

    def test_attest_and_bridge_check_key_at_accepting_transaction_time(self):
        exchanges = _load(FIXTURES / "control.json")
        for name in ("attest_receipt", "bridge_bare_delivery"):
            with self.subTest(exchange=name):
                exchange = exchanges[name]
                attested_at = exchange["request"]["evidence"]["attested_at"]
                accepted_at = exchange["db_now"]
                self.assertLess(datetime.fromisoformat(attested_at), datetime.fromisoformat(accepted_at))
                policies = deepcopy(self.policies)
                validity = policies["key_examples"]["control"]["validity"]
                original_end = validity["not_after"]
                validity["not_after"] = accepted_at
                with self.assertRaisesRegex(AssertionError, "invalid historical evidence signature"):
                    self.check_control_receipt_exchange(exchange, policies=policies)
                self.check_historical_receipt(exchange["request"], policies=policies)
                validity.update(not_before=accepted_at, not_after=original_end)
                self.check_control_receipt_exchange(exchange, policies=policies)

    def test_decoded_receipt_cap_is_inclusive_and_precedes_digest(self):
        from tools.agents.tests.test_gpo0_error_stage_conformance import assert_stage_error

        size = 512 * 1024
        bundle = deepcopy(self.wire["704"]["frame"]["payload"])
        bundle["receipt_base64url"] = _b64(b"x" * size)
        self.assertEqual(len(bundle["receipt_base64url"]), 699_051)
        with self.assertRaisesRegex(AssertionError, "receipt hash mismatch"):
            self.check_historical_receipt(bundle)
        bundle["receipt_base64url"] = _b64(b"x" * (size + 1))
        with assert_stage_error(self, "Ingress body limit", "decoded receipt exceeds 512 KiB"):
            self.check_historical_receipt(bundle)
        item = deepcopy(self.wire["705"])
        item["frame"]["payload"]["receipt_base64url"] = bundle["receipt_base64url"]
        with assert_stage_error(self, "Ingress body limit", "decoded receipt exceeds 512 KiB"):
            self.check_705_disposition_proof(item)

    def test_control_exchanges_and_copied_node_reply_schema(self):
        section = self.contract.split("## Agent-initiated control evidence exchange", 1)[1].split("## Retention", 1)[0]
        names = set(re.findall(r"^\| `([a-z_]+)` \|", section, re.MULTILINE))
        exchanges = _load(FIXTURES / "control.json")
        self.assertEqual((names - {"kind"}) | {"recover_bare_disposition"}, set(exchanges))
        self.assertIn("Platform needs no outbound client.", section)
        for name in names - {"kind"}:
            self.assertTrue(self.check(f"{name}_exchange", exchanges[name]), name)
        history = self.wire["704"]["frame"]["payload"]
        for name in ("attest_receipt", "bridge_bare_delivery"):
            with self.subTest(exchange=name):
                self.check_control_receipt_exchange(exchanges[name])
        self.assertEqual(exchanges["attest_receipt"]["request"]["evidence"], history["evidence"])
        self.assertEqual(exchanges["attest_receipt"]["request"]["receipt_base64url"], history["receipt_base64url"])
        self.assertEqual(exchanges["bridge_bare_delivery"]["request"]["receipt_base64url"], history["receipt_base64url"])
        self.assertEqual(exchanges["continue_ingress"]["request"]["ingress"]["history_ref"],
                         _digest(_jcs(history["evidence"])))
        schema_file = "node-admin.reply.schema.json"
        self.assertEqual((FIXTURES / schema_file).read_bytes(), (ROOT / schema_file).read_bytes())
        schema = _load(FIXTURES / schema_file)
        node = _load(FIXTURES / "node-reply.json")
        self.assertTrue(_check_schema(node, schema, schema["$defs"]))
        self.assertEqual(_jcs(node["receipt"]), _unb64(history["receipt_base64url"]))
        self.assertFalse(_check_schema({**node, "extra": True}, schema, schema["$defs"]))

    def test_bare_lookup_uses_phase_two_world_v1_issuance(self):
        world = self.wire["704"]
        original = world["historical_request"]
        exchanges = _load(FIXTURES / "control.json")
        lookup = exchanges["lookup_bare_issuance"]
        bridge = exchanges["bridge_bare_delivery"]
        self.assertEqual(lookup["response"]["request"], original)
        self.assertEqual(lookup["request"]["original_request_id"], original["request_id"])
        self.assertEqual(lookup["response"]["delivered_event_id"], bridge["request"]["delivered_event_id"])
        self.assertEqual(lookup["response"]["original_agent_id"], bridge["response"]["original_agent_id"])
        self.assertEqual(lookup["response"]["original_owner_epoch"], bridge["response"]["original_owner_epoch"])
        self.assertEqual(bridge["response"]["request_fingerprint"], _digest(_jcs(original)))
        self.assertEqual(bridge["request"]["evidence"]["original_request_fingerprint"], _digest(_jcs(original)))
        catalogue = (ROOT / "README.md").read_text(encoding="utf-8")
        entry = re.search(
            r"^\| `world\.state\.set` \| C \| R3 \| `([^`]+)` \| 2 \|$", catalogue, re.MULTILINE
        )
        self.assertIsNotNone(entry, "world.state.set must be a phase-2 command")
        self.assertIn("The Platform issuer stamps wire version 1, which Game accepts.", self.contract)
        for request in (original, world["request"]):
            self.assertEqual(request["operation"], "world.state.set")
            self.assertEqual(request["operation_version"], 1)
            self.assertEqual(request["actor"]["permission"], entry[1])
            actor = request["actor"]["admin_id"]
            self.assertEqual(str(UUID(actor)), actor)
            self.assertEqual(request["nonce"], _b64(UUID(request["request_id"]).bytes))
            params = request["params"]
            self.assertEqual(params["preview_digest"], _digest(_jcs([
                request["target"]["world_id"], params["expected_revision"], params["state"], [],
            ])))
            self.assertEqual(str(UUID(params["expected_revision"])), params["expected_revision"])
            self.assertFalse(request["dry_run"])
            approval, = request["approvals"]
            self.assertNotEqual(approval["admin_id"], actor)
            for field in ("admin_id", "approval_id"):
                self.assertEqual(str(UUID(approval[field])), approval[field])
            approved_at = datetime.fromisoformat(approval["approved_at"])
            issued_at = datetime.fromisoformat(request["issued_at"])
            self.assertGreaterEqual(issued_at, approved_at)
            self.assertLess((issued_at - approved_at).total_seconds(), 1800)
        self.assertEqual(original["request_id"], original["admin_operation_id"])
        self.assertEqual(world["request"]["admin_operation_id"], original["admin_operation_id"])
        self.assertEqual(world["request"]["actor"], original["actor"])
        self.assertEqual(world["request"]["params"], original["params"])
        params = dict(original["params"])
        preview = params.pop("preview_digest", None)
        intent = _digest(_jcs([
            "oteryn.adm-effect-intent.v1", original["operation"], original["operation_version"],
            original["actor"]["admin_id"], original["actor"]["permission"], original["reason"],
            original["risk_class"], original["target"], params,
        ]))
        evidence = world["frame"]["payload"]["evidence"]
        self.assertEqual(evidence["intent_digest"], _digest(_jcs([
            "oteryn.adm-effect-command.v1", intent, original["dry_run"], preview,
        ])))
        receipt = _load(FIXTURES / "node-reply.json")["receipt"]
        self.assertEqual(receipt["request_id"], original["request_id"])
        self.assertEqual(receipt["operation_id"], original["admin_operation_id"])

    def test_706_operator_action_and_authorization_rows_reference_a_staff_session_uuid(self):
        recovery = _load(FIXTURES / "control.json")["recover_bare_disposition"]
        for row in ("operator_action", "authorization", "authorization_after"):
            with self.subTest(row=row):
                self.assertRegex(recovery[row]["session_id"],
                                 r"\A[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\Z")

    def test_bare_recovery_consumes_exact_operator_authorization(self):
        self.check_bare_recovery_operator_authorization(_load(FIXTURES / "control.json"))

    def test_bare_operator_recovery_requires_trusted_publication(self):
        policies = deepcopy(self.policies)
        policies["key_examples"]["successor_agent"]["validity"]["revoked"] = True
        with patch.object(self, "policies", policies):
            with self.assertRaisesRegex(AssertionError, "inactive result key"):
                self.test_bare_recovery_consumes_exact_operator_authorization()

    def test_706_rejects_invalid_or_misbound_staff_session_hash(self):
        for id_hash, message in (
            ("invalid", "706 staff session id_hash must encode 32 bytes"),
            ("\\x" + "00" * 31, "706 staff session id_hash must encode 32 bytes"),
            ("\\x" + "00" * 32, "706 staff session id_hash must match the seeded session"),
        ):
            with self.subTest(id_hash=id_hash):
                exchanges = _load(FIXTURES / "control.json")
                exchanges["recover_bare_disposition"]["staff_session"]["id_hash"] = id_hash
                with self.assertRaisesRegex(AssertionError, message):
                    self.check_bare_recovery_operator_authorization(exchanges)

    def check_bare_recovery_operator_authorization(self, exchanges):
        from tools.agents.tests.test_gpo0_publication_signatures import verify_control_exchange_signature

        recovery = exchanges["recover_bare_disposition"]
        original = exchanges["lookup_bare_issuance"]["response"]["request"]
        mapping = exchanges["bridge_bare_delivery"]["response"]
        action = recovery["operator_action"]
        authorization = recovery["authorization"]
        consumed = recovery["authorization_after"]
        session = recovery.get("staff_session")
        request = recovery["request"]
        handler = recovery["handler_request"]
        frame = recovery["frame"]
        grant = recovery["grant"]
        self.assertEqual(action, {
            "method": "POST", "path": f"/console/commands/{original['request_id']}/authorize-recovery",
            "dispatch_ref": mapping["dispatch_ref"], "session_id": authorization["session_id"],
            "step_up": {
                "verifier": "pinned_console_step_up", "factors": ["password", "totp"],
                "confirmation": "record_sudo_confirmation", "under_account_lock": True,
            },
            "csrf_required": True, "status": 204, "audit_action": "console.command.recovery_authorized", "rows_created": 1,
        })
        self.assertTrue(self.check("bare_recovery_authorization", authorization))
        self.assertTrue(self.check("bare_recovery_authorization", consumed))
        self.assertIsNotNone(session)
        self.assertEqual(session["session_id"], authorization["session_id"])
        self.assertEqual(session["account_id"], authorization["admin_id"])
        id_hash = session.get("id_hash", "")
        self.assertRegex(id_hash, r"\A\\x[0-9a-f]{64}\Z", "706 staff session id_hash must encode 32 bytes")
        # Platform hashes the ASCII cookie ID. The synthetic 706 cookie uses 32 repetitions of hex 73.
        seeded_hash = hashlib.sha256(b"73" * 32).digest()
        self.assertEqual(bytes.fromhex(id_hash[2:]), seeded_hash,
                         "706 staff session id_hash must match the seeded session")
        self.assertEqual(authorization["request_id"], original["request_id"])
        self.assertEqual(authorization["capability"], original["actor"]["permission"])
        self.assertNotEqual(authorization["admin_id"], original["actor"]["admin_id"])
        self.assertEqual(authorization["dispatch_digest"], _digest(_jcs([
            "oteryn.admin-bare-recovery-target.v1", original["operation"],
            original["operation_version"], original["params"], original["target"]["world_id"],
        ])))
        created = datetime.fromisoformat(authorization["created_at"])
        expires = datetime.fromisoformat(authorization["expires_at"])
        now = datetime.fromisoformat(recovery["db_now"])
        session_created = datetime.fromisoformat(session["created_at"])
        session_expires = min(datetime.fromisoformat(session[field])
                              for field in ("idle_expires_at", "absolute_expires_at"))
        self.assertLessEqual(session_created, created, "staff session must exist at authorization creation")
        self.assertLess(created, session_expires, "staff session must be live at authorization creation")
        self.assertLess(now, session_expires, "staff session must be live at authorization consumption")
        self.assertLessEqual(created, now)
        self.assertLess(now, expires)
        self.assertEqual(expires, min(created + timedelta(minutes=5), session_expires),
                         "authorization expiry must respect the five-minute and staff session limits")
        self.assertIsNone(authorization["consumed_at"])
        self.assertEqual(consumed, {**authorization, "consumed_at": recovery["db_now"]})
        exchange = {field: recovery[field] for field in ("request", "response", "db_now")}
        self.assertTrue(self.check("recover_disposition_exchange", exchange))
        self.assertFalse(self.check("recover_disposition_exchange", {**exchange, "request": handler}))
        self.assertTrue(self.check("bare_recovery_handler_request", handler))
        self.assertEqual(handler, {**request, "authorization_id": authorization["id"]})
        self.assertTrue(self.check("disposition_frame", frame))
        self.assertEqual(frame["dispatch_ref"], mapping["dispatch_ref"])
        self.assertEqual(frame["request_fingerprint"], _digest(_jcs(original)))
        self.assertEqual(frame["request_id"], original["request_id"])
        self.check_historical_receipt(frame["payload"])
        self.assertEqual(frame["payload"], self.wire["704"]["frame"]["payload"])
        attestation = request["recovery"]
        self.assertTrue(verify_control_exchange_signature(exchange, "recovery", self.policies),
                        "invalid control signature")
        self.assertEqual(attestation["body_sha256"], _digest(_jcs(frame)))
        for field in ("dispatch_ref", "request_fingerprint", "route", "disposition_id"):
            self.assertEqual(attestation[field], frame[field])
        publication = recovery["publication"]
        proof = publication["proof"]
        self.assertTrue(self.check("publication_proof", proof))
        self.assertEqual(publication["header_base64url"], _b64(_jcs(proof)))
        for field in ("body_sha256", "dispatch_ref", "request_fingerprint", "route"):
            self.assertEqual(proof[field], attestation[field])
        self.assertEqual(grant, {
            "authorization_id": authorization["id"], "dispatch_ref": frame["dispatch_ref"],
            "disposition_id": frame["disposition_id"], "body_sha256": attestation["body_sha256"],
            "publisher_agent_id": proof["publisher_agent_id"], "publishing_epoch": proof["publishing_epoch"],
            "expires_at": authorization["expires_at"],
        })
        self.assertEqual(request["publisher_agent_id"], proof["publisher_agent_id"])
        self.assertEqual(request["publishing_epoch"], proof["publishing_epoch"])
        self.assertGreater(proof["publishing_epoch"], mapping["original_owner_epoch"])
        _assert_disposition_proof(publication, frame, mapping, "agent-b", 11,
                                  policies=self.policies, now=recovery["db_now"])
        self.assertEqual(set(recovery["refusals"]["cases"]), {
            "missing", "ambiguous", "wrong_request", "wrong_dispatch_digest", "wrong_capability",
            "expires_at_db_now", "already_consumed", "inactive_admin", "lost_capability",
            "revoked_session", "session_owner_mismatch",
        })
        denied = self.http["ADM_FORBIDDEN"]
        self.assertEqual(recovery["refusals"]["response"], {
            "status": denied["status"], "body": json.loads(denied["body_utf8"]), "authorizations_consumed": 0,
            "grants_created": 0, "terminal_transitions": 0,
        })
        self.assertEqual(self.policies["bare_recovery_lock_order"], self.policies["ownership_lock_order"] + [
            "operator_account_lock", "admin_control_recovery_authorizations_row", "grant_and_outcome_rows",
        ])
        section = self.contract.split("#### Platform operator authorization for bare recovery", 1)[1]
        section = section.split("## Agent-initiated control evidence exchange", 1)[0]
        for phrase in ("pinned console step-up (password and TOTP)", "`record_sudo_confirmation`",
                       "Under the account lock", "sole live candidate",
                       "its own transaction", "row `FOR UPDATE`", "unexpired, unconsumed row",
                       "still-active admin with current RBAC", "unexpired, unrevoked session",
                       "No authorization ID, operator session credential or bearer token goes to Game",
                       "`consumed_at` and record the frame-bound recovery grant in the same transaction",
                       "operator account lock → `admin_control_recovery_authorizations` row → grant and outcome rows"):
            self.assertIn(phrase, section)
        for value in (grant["body_sha256"], authorization["dispatch_digest"], attestation["signature"], proof["signature"]):
            self.assertIn(f"`{value}`", self.contract)

    def test_epoch_key_retention_payload_and_database_clock_bounds(self):
        for good in (1, MAX_EPOCH):
            self.assertTrue(self.check("epoch", good))
        for bad in (0, MAX_EPOCH + 1, True):
            self.assertFalse(self.check("epoch", bad))
        bounds = self.policies["bounds"]
        self.assertEqual(bounds["max_epoch"], MAX_EPOCH)
        self.assertEqual(bounds["key_history_days"], 30)
        self.assertEqual(bounds["payload_retention_days"], 30)
        self.assertEqual(bounds["expired_grant_hours"], 24)
        self.assertEqual(bounds["grant_seconds"], 300)
        self.assertEqual(bounds["publication_header_bytes"], 2048)
        encoded_receipt_bytes = (4 * bounds["receipt_bytes"] + 2) // 3
        self.assertEqual(encoded_receipt_bytes, 699051)
        self.assertLessEqual(bounds["request_bytes"] + encoded_receipt_bytes + bounds["envelope_overhead_bytes"],
                             bounds["body_bytes"])
        keys = self.policies["key_examples"]
        self.assertEqual(keys["control"]["purpose"], "control_evidence")
        self.assertEqual(keys["agent"]["purpose"], "agent_result")
        self.assertNotEqual(keys["control"]["public_key"], keys["agent"]["public_key"])
        self.assertNotEqual(keys["control"]["key_id"], keys["agent"]["key_id"])
        for phrase in ("30-day window starting at retirement", "24 hours after expiry or revocation",
                       "db_now - 300s <= attested_at <= db_now + 30s"):
            self.assertIn(phrase, self.contract)

    def test_control_clock_skew_pins_inclusive_boundaries(self):
        clock = self.policies["clock"]
        now = datetime.fromisoformat(clock["db_now"])
        self.assertEqual(clock["db_now"], "2026-11-05T12:08:00Z")
        edges = [(-301, False), (-300, True), (30, True), (31, False)]
        self.assertEqual(len(clock["cases"]), len(edges))
        for case, (offset, allowed) in zip(clock["cases"], edges, strict=True):
            self.assertEqual((datetime.fromisoformat(case["attested_at"]) - now).total_seconds(), offset)
            self.assertIs(case["accepted"], allowed)
            self.assertIs(_control_statement_is_fresh(case["attested_at"], clock["db_now"]), allowed)

    def test_mapped_progress_and_stream_rows_preserve_settlement(self):
        mapped = self.policies["mapped_nonterminal"]
        for status in ("accepted", "in_progress"):
            with self.subTest(status=status):
                self.assertIn(status, mapped)
                self.assertEqual(mapped[status], {
                    "negotiated": "ADM_PRECONDITION_FAILED", "legacy": "legacy_mapped_progress",
                    "terminal_transitions": 0,
                })
        for case, legacy in (
            ("new_stream_chunk", "legacy_new_stream_chunk"),
            ("changed_stream_chunk", "legacy_changed_stream_chunk"),
            ("exact_stream_duplicate", "exact_stream_duplicate"),
        ):
            with self.subTest(case=case):
                self.assertIn(case, mapped)
                self.assertEqual(mapped[case], {"legacy": legacy, "terminal_transitions": 0})

    def test_mapped_invalid_result_commits_only_refusal_audit(self):
        mapped = self.policies["mapped_nonterminal"]
        self.assertIn("invalid_result", mapped)
        self.assertEqual(mapped["invalid_result"], {
            "negotiated": "ADM_INVALID_PARAMS", "legacy": "mapped_invalid_result", "terminal_transitions": 0,
            "committed_audit": ["console.command.result_refused"], "request_status_after": "delivered",
            "results_after": [], "mapping_after": {"fence": "prepared", "settlement": "unsettled"},
        })
        self.assertEqual(self.http["mapped_invalid_result"], {
            "status": 400, "body_utf8": '{"error":{"code":"ADM_INVALID_PARAMS","retryable":false}}',
        })
        section = self.contract.split("### Prepared mappings, progress and streams", 1)[1]
        self.assertIn("Commit only the `console.command.result_refused` audit", section)
        self.assertIn("stays Delivered with an empty result list", section)
        self.assertIn("refusal produces zero terminal transitions", section)

    def test_lock_order_mapped_progress_and_platform_questions(self):
        self.assertEqual(self.policies["ownership_lock_order"],
                         ["ownership_lock", "ingress_lock", "lock_request", "dispatch_row"])
        self.assertIn("`ownership_lock` → `ingress_lock` → `lock_request` on the original logical request → dispatch row", self.contract)
        self.assertIn("before any principal/session or grant row mutation", self.contract)
        for case in self.policies["mapped_nonterminal"].values():
            self.assertEqual(case["terminal_transitions"], 0)
            self.assertIn(case["legacy"], self.http)
            if "negotiated" in case:
                self.assertIn(case["negotiated"], self.http)
        question_text = self.contract.split("## Platform questions", 1)[1].split("## Conformance", 1)[0]
        self.assertIn("channel.rs:77–83", question_text)
        self.assertIn("channel.rs:644–655", question_text)
        self.assertIn("`actor.step_up_at` are signed delivery authorization fields outside that digest", question_text)
        self.assertIn("[Pinned claim gate][platform-claim]", question_text)

    def test_contract_lock_matches_every_file(self):
        lock = ROOT / "LOCK.md"
        expected = sorted(
            (file.relative_to(ROOT).as_posix(), hashlib.sha256(file.read_bytes()).hexdigest())
            for file in ROOT.rglob("*") if file.is_file() and file != lock
        )
        rows = lock.read_text(encoding="utf-8").split("|---|---|\n", 1)[1].splitlines()
        self.assertEqual(rows, [f"| `{path}` | `{digest}` |" for path, digest in expected])

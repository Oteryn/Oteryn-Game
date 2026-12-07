"""Contract fixture, boundary and canonical-byte checks for ADM dispositions."""

import base64
import hashlib
import json
import re
import unittest
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3] / "docs/contracts/admin-control/v1"
FIXTURES = ROOT / "fixtures/delivery-dispositions"
MAX_EPOCH = 2**53 - 1


def _load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def _jcs(value):
    # These fixture values have ASCII keys and strings, with interoperable integers.
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode()


def _b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def _unb64(encoded):
    return base64.urlsafe_b64decode(encoded + "=" * (-len(encoded) % 4))


def _digest(data):
    return _b64(hashlib.sha256(data).digest())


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

    def check(self, name, value):
        return _check_schema(value, self.schema[name], self.schema)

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

    def test_wire_bundles_match_schema_markdown_and_header_bytes(self):
        fingerprint_table = self.contract.split("| Fixture | Request fingerprint", 1)[1].split("\n\n", 1)[0]
        templates = dict(re.findall(
            r'\| `([a-z_]+)` \| `([A-Za-z0-9_-]{43})`', fingerprint_table
        ))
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
            if poll["history"] is not None:
                bundle = poll["history"]
                self.assertEqual(bundle["evidence"], frame["payload"]["evidence"])
                self.assertEqual(bundle["receipt_base64url"], frame["payload"]["receipt_base64url"])
                self.assertEqual(bundle["grant"]["history_ref"], _digest(_jcs(bundle["evidence"])))
                self.assertEqual(bundle["grant"]["history_ref"], poll["assignment"]["history_ref"])
                self.assertEqual(bundle["evidence"]["receipt_sha256"], _digest(_unb64(bundle["receipt_base64url"])))
                self.assertLessEqual(bundle["grant"]["expires_at"], poll["request"]["expires_at"])
            for publication in item["publication"]:
                proof = publication["proof"]
                self.assertTrue(self.check("publication_proof", proof))
                self.assertEqual(publication["header_base64url"], _b64(_jcs(proof)))
                self.assertLessEqual(len(publication["header_base64url"]), 2048)
                self.assertEqual(proof["body_sha256"], _digest(_jcs(frame)))
                self.assertEqual(proof["dispatch_ref"], ref)

    def test_exact_http_mapping_and_revision_zero(self):
        table = self.contract.split("## HTTP errors and retry", 1)[1].split("## Conformance", 1)[0]
        cases = re.findall(r"^\| (\d{3}) \| `(ADM_[A-Z_]+)` \| (true|false) \|", table, re.MULTILINE)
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
        for post in recovery["prepared_bare_post_requires_attested_receipt"]["posts"].values():
            negotiated = self.http["bare_ack"] if post["receipt_agreement"] == "matches" else self.http["ADM_IDEMPOTENCY_CONFLICT"]
            legacy = self.http["bare_ack"] if post["receipt_agreement"] == "matches" else self.http["legacy_receipt_mismatch"]
            for expected, key in ((negotiated, "response"), (legacy, "v1_response")):
                self.assertEqual(post[key], {"status": expected["status"], "body": json.loads(expected["body_utf8"])})

    def test_control_exchanges_and_copied_node_reply_schema(self):
        section = self.contract.split("## Agent-initiated control evidence exchange", 1)[1].split("## Retention", 1)[0]
        names = set(re.findall(r"^\| `([a-z_]+)` \|", section, re.MULTILINE))
        exchanges = _load(FIXTURES / "control.json")
        self.assertEqual(names - {"kind"}, set(exchanges))
        self.assertIn("Platform needs no outbound client.", section)
        for name, item in exchanges.items():
            self.assertTrue(self.check(f"{name}_exchange", item), name)
        history = self.wire["704"]["frame"]["payload"]
        self.assertEqual(exchanges["attest_receipt"]["request"]["evidence"], history["evidence"])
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
        now = datetime.fromisoformat(self.policies["clock"]["db_now"])
        for case in self.policies["clock"]["cases"]:
            skew = (datetime.fromisoformat(case["attested_at"]) - now).total_seconds()
            self.assertEqual(-300 <= skew <= 30, case["accepted"])
        for phrase in ("30-day window starting at retirement", "24 hours after expiry or revocation",
                       "db_now - 300s <= attested_at <= db_now + 30s"):
            self.assertIn(phrase, self.contract)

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

    def test_machine_fixtures_are_covered_by_contract_lock(self):
        locked = dict(re.findall(r"^\| `([^\n]+)` \| `([a-f0-9]{64})` \|",
                                 (ROOT / "LOCK.md").read_text(encoding="utf-8"), re.MULTILINE))
        for file in [ROOT / "delivery-dispositions.md", *sorted(FIXTURES.glob("*.json"))]:
            self.assertEqual(locked[file.relative_to(ROOT).as_posix()], hashlib.sha256(file.read_bytes()).hexdigest())

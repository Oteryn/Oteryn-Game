"""Verify the signed ADM disposition publication and control fixtures."""

import hashlib
import json
import unittest
from datetime import datetime

_WIRE = "fixtures/delivery-dispositions/wire.json"
_CONTRACT = "delivery-dispositions.md"
_CONTROL = "fixtures/delivery-dispositions/control.json"
_POLICIES = "fixtures/delivery-dispositions/policies.json"
_RECOVERY = "fixtures/delivery-dispositions/recovery.json"

# Public result keys from the contract's fixture keys (seeds 22 and 33).
# The lookup takes the expected authenticated publisher/epoch from the caller.
FIXTURE_RESULT_KEYS = {
    ("agent-a", 10): "oJql9HpnWYAv-VX43C0qFKXJnSO-l_hkEn_5ODRVpPA",
    ("agent-b", 11): "F8t5-ytBIPKx7GXkGY1uCLKOgT_rAeSkAIObheGAgM4",
}

# The 701/704 POST order and authenticated publisher/epoch come from the
# contract's conformance vectors, independently of the proofs under test.
_POSTS = (
    ("701", "original", 0, "agent-a", 10),
    ("701", "successor", 1, "agent-b", 11),
    ("701", "changed_body", None, "agent-a", 10),
    ("704", "original", 0, "agent-a", 10),
    ("704", "successor", 1, "agent-b", 11),
)

_CONTROL_STATEMENTS = {
    "701 recovery": (_CONTROL, ("recover_disposition",), "recovery"),
    "704 ingress continuation": (_CONTROL, ("continue_ingress",), "ingress"),
    "704 frame recovery": (
        _RECOVERY, ("rollover_between_ingress_and_staging", "recover_disposition"), "recovery",
    ),
    "706 bare recovery": (_CONTROL, ("recover_bare_disposition",), "recovery"),
    "install confirmation": (_CONTROL, ("confirm_install",), "install"),
}

# RFC 8032 Edwards25519 parameters. Affine arithmetic suffices for fixture tests.
_FIELD = 2**255 - 19
_ORDER = 2**252 + 27742317777372353535851937790883648493
_D = -121665 * pow(121666, -1, _FIELD) % _FIELD
_SQRT_MINUS_ONE = pow(2, (_FIELD - 1) // 4, _FIELD)
_IDENTITY = (0, 1)


def _decode_point(encoded):
    compressed = int.from_bytes(encoded, "little")
    sign = compressed >> 255
    y = compressed & (2**255 - 1)
    if y >= _FIELD:
        raise ValueError("noncanonical Ed25519 point")
    y_squared = y * y % _FIELD
    x_squared = (y_squared - 1) * pow(_D * y_squared + 1, -1, _FIELD) % _FIELD
    x = pow(x_squared, (_FIELD + 3) // 8, _FIELD)
    if x * x % _FIELD != x_squared:
        x = x * _SQRT_MINUS_ONE % _FIELD
    if x * x % _FIELD != x_squared or (x == 0 and sign):
        raise ValueError("invalid Ed25519 point")
    if x % 2 != sign:
        x = _FIELD - x
    return x, y


_BASE_POINT = _decode_point(bytes.fromhex("58" + "66" * 31))


def _add_points(left, right):
    x1, y1 = left
    x2, y2 = right
    product = _D * x1 * x2 * y1 * y2 % _FIELD
    x = (x1 * y2 + x2 * y1) * pow(1 + product, -1, _FIELD) % _FIELD
    y = (y1 * y2 + x1 * x2) * pow(1 - product, -1, _FIELD) % _FIELD
    return x, y


def _multiply_point(scalar, point):
    result = _IDENTITY
    while scalar:
        if scalar & 1:
            result = _add_points(result, point)
        point = _add_points(point, point)
        scalar >>= 1
    return result


def verify_ed25519(public_key, message, signature):
    """Verify raw Ed25519 bytes with the prime-order RFC 8032 equation."""
    if len(public_key) != 32 or len(signature) != 64:
        return False
    encoded_r = signature[:32]
    s = int.from_bytes(signature[32:], "little")
    if s >= _ORDER:
        return False
    try:
        public_point = _decode_point(public_key)
        r = _decode_point(encoded_r)
    except ValueError:
        return False
    if public_point == _IDENTITY or _multiply_point(_ORDER, public_point) != _IDENTITY:
        return False
    if _multiply_point(_ORDER, r) != _IDENTITY:
        return False

    digest = hashlib.sha512(encoded_r + public_key + message).digest()
    challenge = int.from_bytes(digest, "little") % _ORDER
    return _multiply_point(s, _BASE_POINT) == _add_points(r, _multiply_point(challenge, public_point))


def verify_signed_object(value, public_key):
    """Verify an ADM fixture object using a trusted unpadded base64url public key."""
    # Other fixture tests can import this verifier during unittest discovery.
    from tools.agents.tests.test_gpo0_disposition_fixtures import _b64, _jcs, _unb64

    unsigned = dict(value)
    encoded_signature = unsigned.pop("signature", None)
    if not isinstance(encoded_signature, str):
        return False
    try:
        key = _unb64(public_key)
        signature = _unb64(encoded_signature)
    except ValueError:
        return False
    if _b64(key) != public_key or _b64(signature) != encoded_signature:
        return False
    return verify_ed25519(key, _jcs(unsigned), signature)


def verify_control_signature(statement, policies, *, now):
    """Resolve the control-evidence key for the authenticated environment."""
    from tools.agents.tests.test_gpo0_error_stage_conformance import ReceiverError, trusted_registry_key

    key_id = statement.get("signer_key_id")
    if not key_id:
        return False
    try:
        key = trusted_registry_key(
            policies["key_examples"], environment=policies["negotiation"]["environment"],
            purpose="control_evidence", key_id=key_id, now=now,
        )
    except ReceiverError:
        return False
    return verify_signed_object(statement, key)


def verify_control_exchange_signature(exchange, member, policies):
    # The negotiated exchange records its own acceptance time. The pin obtains
    # its transaction time after ownership checks at http.rs:520-539.
    return verify_control_signature(exchange["request"][member], policies, now=exchange["db_now"])


def _publication(wire, dispatch, index):
    item = wire[dispatch]
    if index is None:
        changed = item["changed_bytes"]
        return changed, changed["frame"]
    return item["publication"][index], item["frame"]


def _lock_row(path, data):
    return f"| `{path}` | `{hashlib.sha256(data).hexdigest()}` |"


def _control_exchange(documents, path, exchange_path):
    exchange = json.loads(documents[path])
    for field in exchange_path:
        exchange = exchange[field]
    return exchange


class Gpo0PublicationSignatureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        from tools.agents.tests import test_gpo0_disposition_fixtures as checks

        cls.checks = checks
        cls.documents = {path: (checks.ROOT / path).read_bytes() for path in (_WIRE, _CONTRACT, _POLICIES)}
        cls.control_documents = {
            path: (checks.ROOT / path).read_bytes() for path in (_CONTROL, _RECOVERY, _POLICIES, _WIRE, _CONTRACT)
        }
        # The contract lock test checks the on-disk manifest against every file.
        # Use a local manifest to track the signed documents in mutation tests.
        cls.lock = "\n".join(_lock_row(path, data) for path, data in cls.control_documents.items())
        cls.schema = checks._load(checks.FIXTURES / "contract.schema.json")["$defs"]

    def check_publication(self, documents, lock, dispatch, index, agent_id, epoch):
        checks = self.checks
        for path, data in documents.items():
            self.assertIn(_lock_row(path, data), lock.splitlines())
        wire = json.loads(documents[_WIRE])
        publication, frame = _publication(wire, dispatch, index)
        proof = publication["proof"]
        self.assertTrue(checks._check_schema(proof, self.schema["publication_proof"], self.schema))
        self.assertEqual(publication["header_base64url"], checks._b64(checks._jcs(proof)))
        self.assertEqual(proof["body_sha256"], checks._digest(checks._jcs(frame)))
        self.assertEqual(proof["dispatch_ref"], dispatch)
        self.assertEqual((proof["publisher_agent_id"], proof["publishing_epoch"]), (agent_id, epoch))
        mirror = checks._jcs(proof) if dispatch == "701" and index is not None else (
            f'`{proof["signature"]}`'.encode()
        )
        self.assertIn(mirror, documents[_CONTRACT])
        checks._assert_disposition_proof(
            publication, frame, wire[dispatch]["poll_item"]["assignment"], agent_id, epoch,
            policies=json.loads(documents[_POLICIES]), signature_label="invalid publication",
        )

    def test_701_and_704_publications_refuse_revoked_keys(self):
        for dispatch, name, index, agent, epoch in _POSTS:
            with self.subTest(dispatch=dispatch, post=name):
                policies = json.loads(self.control_documents[_POLICIES])
                entry = "agent" if agent == "agent-a" else "successor_agent"
                policies["key_examples"][entry]["validity"]["revoked"] = True
                documents = {**self.documents, _POLICIES: self.checks._jcs(policies)}
                with self.assertRaisesRegex(AssertionError, "inactive result key"):
                    self.check_publication(documents, self.updated_control_lock(documents),
                                           dispatch, index, agent, epoch)

    def test_701_and_704_proofs_verify(self):
        for dispatch, post, index, agent_id, epoch in _POSTS:
            with self.subTest(dispatch=dispatch, post=post):
                self.check_publication(self.documents, self.lock, dispatch, index, agent_id, epoch)

    def test_one_bit_change_fails_with_refreshed_header_mirror_and_lock(self):
        checks = self.checks
        for dispatch, post, index, agent_id, epoch in _POSTS:
            with self.subTest(dispatch=dispatch, post=post):
                publication, _ = _publication(json.loads(self.documents[_WIRE]), dispatch, index)
                proof = publication["proof"]
                original_signature = proof["signature"]
                signature = bytearray(checks._unb64(original_signature))
                signature[32] ^= 1
                proof["signature"] = checks._b64(signature)
                header = checks._b64(checks._jcs(proof))

                documents = {
                    path: data.replace(original_signature.encode(), proof["signature"].encode())
                    for path, data in self.documents.items()
                }
                documents[_WIRE] = documents[_WIRE].replace(
                    publication["header_base64url"].encode(), header.encode()
                )
                lock = self.lock
                for path, data in documents.items():
                    lock = lock.replace(_lock_row(path, self.documents[path]), _lock_row(path, data))

                with self.assertRaisesRegex(AssertionError, "invalid publication signature"):
                    self.check_publication(documents, lock, dispatch, index, agent_id, epoch)

    def check_control_statement(self, documents, lock, name):
        for path, data in documents.items():
            self.assertIn(_lock_row(path, data), lock.splitlines())
        path, exchange_path, member = _CONTROL_STATEMENTS[name]
        exchange = _control_exchange(documents, path, exchange_path)
        statement = exchange["request"][member]
        if member == "recovery":
            self.assertIn(statement["signature"].encode(), documents[_CONTRACT])
        if name == "706 bare recovery":
            self.assertEqual(exchange["handler_request"][member], statement)
        policies = json.loads(documents[_POLICIES])
        negotiated = policies["negotiation"]
        db_now = exchange["db_now"]
        self.assertTrue(
            verify_control_exchange_signature(exchange, member, policies),
            "invalid control signature",
        )
        if name in ("704 ingress continuation", "704 frame recovery"):
            grant = json.loads(documents[_WIRE])["704"]["poll_item"]["history"]["grant"]
            now = datetime.fromisoformat(db_now)
            self.assertTrue(
                datetime.fromisoformat(grant["issued_at"]) <= now
                < datetime.fromisoformat(grant["expires_at"]),
                "704 disclosure grant must be live at the database clock",
            )
        self.assertTrue(
            self.checks._control_statement_is_fresh(statement["attested_at"], db_now),
            f"{name} control statement violates database clock freshness",
        )
        if member == "install":
            for field in ("environment", "admission_generation"):
                self.assertEqual(statement[field], negotiated[field], f"install {field} mismatch")
        self.assertEqual(exchange["response"], {"status": "recorded"})

    def test_control_statements_verify(self):
        for name in _CONTROL_STATEMENTS:
            with self.subTest(statement=name):
                self.check_control_statement(self.control_documents, self.lock, name)

    def test_control_statements_use_recorded_acceptance_clock(self):
        for name in ("701 recovery", "704 ingress continuation", "704 frame recovery", "install confirmation"):
            path, exchange_path, _ = _CONTROL_STATEMENTS[name]
            for now, accepted in (("2026-11-05T12:00:10Z", True), ("2026-11-05T12:00:20Z", False)):
                with self.subTest(statement=name, db_now=now):
                    document = json.loads(self.control_documents[path])
                    exchange = document
                    for field in exchange_path:
                        exchange = exchange[field]
                    exchange["db_now"] = now
                    policies = json.loads(self.control_documents[_POLICIES])
                    policies["key_examples"]["control"]["validity"]["not_after"] = "2026-11-05T12:00:20Z"
                    documents = {**self.control_documents, path: self.checks._jcs(document),
                                 _POLICIES: self.checks._jcs(policies)}
                    lock = self.updated_control_lock(documents)
                    if accepted:
                        self.check_control_statement(documents, lock, name)
                    else:
                        with self.assertRaisesRegex(AssertionError, "invalid control signature"):
                            self.check_control_statement(documents, lock, name)

    def control_statement_mutation(self, name, *, db_now=None, **changes):
        checks = self.checks
        path, exchange_path, member = _CONTROL_STATEMENTS[name]
        document = json.loads(self.control_documents[path])
        exchange = document
        for field in exchange_path:
            exchange = exchange[field]
        if db_now is not None:
            exchange["db_now"] = db_now
        statement = exchange["request"][member]
        original_signature = statement["signature"]
        statement.update(changes)
        if "signature" not in changes:
            # The contract specifies seed 44 for synthetic control statements.
            statement["signature"] = checks._sign_fixture(statement, "44")
        if name == "706 bare recovery":
            exchange["handler_request"][member] = statement
        documents = dict(self.control_documents)
        documents[path] = checks._jcs(document)
        documents[_CONTRACT] = documents[_CONTRACT].replace(
            original_signature.encode(), statement["signature"].encode()
        )
        if path == _RECOVERY:
            old_digest = checks._digest(checks._jcs(json.loads(self.control_documents[_RECOVERY])))
            new_digest = checks._digest(documents[_RECOVERY])
            self.assertIn(f"SHA-256 `{old_digest}`".encode(), documents[_CONTRACT])
            documents[_CONTRACT] = documents[_CONTRACT].replace(old_digest.encode(), new_digest.encode())
        return documents, self.updated_control_lock(documents)

    def updated_control_lock(self, documents):
        lock = self.lock
        for path, data in documents.items():
            lock = lock.replace(_lock_row(path, self.control_documents[path]), _lock_row(path, data))
        return lock

    def assert_control_signature_flip_rejected(self, name):
        path, exchange_path, member = _CONTROL_STATEMENTS[name]
        exchange = _control_exchange(self.control_documents, path, exchange_path)
        signature = self.checks._flip_signature(exchange["request"][member]["signature"])
        documents, lock = self.control_statement_mutation(name, signature=signature)
        with self.assertRaisesRegex(AssertionError, "invalid control signature"):
            self.check_control_statement(documents, lock, name)

    def test_control_statements_require_trusted_key_window(self):
        for name in _CONTROL_STATEMENTS:
            for validity in ({"revoked": True}, {"not_after": "2026-11-05T12:00:10Z"},
                             {"not_before": "2026-11-05T12:01:11Z"}):
                with self.subTest(statement=name, validity=validity):
                    policies = json.loads(self.control_documents[_POLICIES])
                    policies["key_examples"]["control"].setdefault("validity", {}).update(validity)
                    documents = {**self.control_documents, _POLICIES: self.checks._jcs(policies)}
                    with self.assertRaisesRegex(AssertionError, "invalid control signature"):
                        self.check_control_statement(documents, self.updated_control_lock(documents), name)

    def test_control_rejects_mutated_key_registry(self):
        for field, replacement in (
            ("public_key", FIXTURE_RESULT_KEYS["agent-a", 10]),
            ("key_id", "unknown-control"),
            ("environment", "test"),
            ("purpose", "agent_result"),
        ):
            with self.subTest(field=field):
                policies = json.loads(self.control_documents[_POLICIES])
                policies["key_examples"]["control"][field] = replacement
                documents = {**self.control_documents, _POLICIES: self.checks._jcs(policies)}
                lock = self.updated_control_lock(documents)
                with self.assertRaisesRegex(AssertionError, "invalid control signature"):
                    self.check_control_statement(documents, lock, "701 recovery")

    def assert_initial_control_freshness_window(self, name):
        for attested_at, fresh in (
            ("2026-11-05T11:55:10Z", True),   # 300 s past
            ("2026-11-05T12:00:40Z", True),   # 30 s future
            ("2026-11-05T11:55:09Z", False),  # 301 s past
            ("2026-11-05T12:00:41Z", False),  # 31 s future
        ):
            with self.subTest(attested_at=attested_at, fresh=fresh):
                documents, lock = self.control_statement_mutation(name, attested_at=attested_at)
                if fresh:
                    self.check_control_statement(documents, lock, name)
                else:
                    with self.assertRaisesRegex(AssertionError, "database clock freshness"):
                        self.check_control_statement(documents, lock, name)

    def test_701_initial_recovery_grant_requires_fresh_attestation(self):
        self.assert_initial_control_freshness_window("701 recovery")

    def test_initial_install_confirmation_requires_fresh_attestation(self):
        self.assert_initial_control_freshness_window("install confirmation")

    def test_resigned_704_control_statements_accept_fresh_attestations(self):
        for name in ("704 ingress continuation", "704 frame recovery"):
            for attested_at, db_now in (
                ("2026-11-05T11:59:59Z", "2026-11-05T12:00:10Z"),
                ("2026-11-05T12:01:00Z", "2026-11-05T12:00:45Z"),
                ("2026-11-05T12:00:14Z", "2026-11-05T12:00:45Z"),
                ("2026-11-05T12:00:05Z", "2026-11-05T12:00:45Z"),
                ("2026-11-05T11:55:45Z", "2026-11-05T12:00:45Z"),  # 300 s past
                ("2026-11-05T12:01:15Z", "2026-11-05T12:00:45Z"),  # 30 s future
            ):
                with self.subTest(statement=name, attested_at=attested_at):
                    documents, lock = self.control_statement_mutation(name, db_now=db_now, attested_at=attested_at)
                    self.check_control_statement(documents, lock, name)

    def test_resigned_704_control_statements_reject_attestations_outside_freshness_window(self):
        for name in ("704 ingress continuation", "704 frame recovery"):
            for attested_at in (
                "2026-11-05T11:55:44Z",  # 301 s past
                "2026-11-05T12:01:16Z",  # 31 s future
            ):
                with self.subTest(statement=name, attested_at=attested_at):
                    documents, lock = self.control_statement_mutation(
                        name, db_now="2026-11-05T12:00:45Z", attested_at=attested_at,
                    )
                    with self.assertRaisesRegex(AssertionError, "database clock freshness"):
                        self.check_control_statement(documents, lock, name)

    def test_resigned_control_statements_reject_stale_or_misbound_values(self):
        cases = (
            ("704 ingress continuation", "attested_at", "2026-11-05T11:54:59Z", "database clock freshness"),
            ("704 frame recovery", "attested_at", "2026-11-05T11:54:59Z", "database clock freshness"),
            ("706 bare recovery", "attested_at", "2026-11-05T11:55:00Z", "database clock freshness"),
            ("install confirmation", "admission_generation", 8, "install admission_generation"),
            ("install confirmation", "environment", "test", "install environment"),
        )
        for name, field, value, message in cases:
            with self.subTest(statement=name, field=field):
                documents, lock = self.control_statement_mutation(name, **{field: value})
                with self.assertRaisesRegex(AssertionError, message):
                    self.check_control_statement(documents, lock, name)

    def test_701_recovery_rejects_signature_flip(self):
        self.assert_control_signature_flip_rejected("701 recovery")

    def test_704_ingress_continuation_rejects_signature_flip(self):
        self.assert_control_signature_flip_rejected("704 ingress continuation")

    def test_704_frame_recovery_rejects_signature_flip(self):
        self.assert_control_signature_flip_rejected("704 frame recovery")

    def test_706_bare_recovery_rejects_signature_flip(self):
        self.assert_control_signature_flip_rejected("706 bare recovery")

    def test_install_confirmation_rejects_signature_flip(self):
        self.assert_control_signature_flip_rejected("install confirmation")

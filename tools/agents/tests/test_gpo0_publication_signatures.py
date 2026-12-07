"""Verify the signed ADM disposition publication fixtures."""

import hashlib
import json
import unittest

_WIRE = "fixtures/delivery-dispositions/wire.json"
_CONTRACT = "delivery-dispositions.md"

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


def _publication(wire, dispatch, index):
    item = wire[dispatch]
    if index is None:
        changed = item["changed_bytes"]
        return changed, changed["frame"]
    return item["publication"][index], item["frame"]


def _lock_row(path, data):
    return f"| `{path}` | `{hashlib.sha256(data).hexdigest()}` |"


class Gpo0PublicationSignatureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        from tools.agents.tests import test_gpo0_disposition_fixtures as checks

        cls.checks = checks
        cls.documents = {path: (checks.ROOT / path).read_bytes() for path in (_WIRE, _CONTRACT)}
        cls.lock = (checks.ROOT / "LOCK.md").read_text(encoding="utf-8")
        cls.schema = checks._load(checks.FIXTURES / "contract.schema.json")["$defs"]

    def check_publication(self, documents, lock, dispatch, index, agent_id, epoch):
        checks = self.checks
        for path, data in documents.items():
            self.assertIn(_lock_row(path, data), lock.splitlines())
        publication, frame = _publication(json.loads(documents[_WIRE]), dispatch, index)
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
        key = FIXTURE_RESULT_KEYS[agent_id, epoch]
        self.assertTrue(verify_signed_object(proof, key), "invalid publication signature")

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

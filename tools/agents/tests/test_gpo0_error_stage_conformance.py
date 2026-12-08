"""Receiver stage checks shared by the GPO-0 contract conformance tests."""

import json
import math
import re
import unicodedata
import unittest
from contextlib import contextmanager
from functools import cache, partial
from pathlib import Path
from uuid import UUID

CONTRACT = Path(__file__).resolve().parents[3] / "docs/contracts/admin-control/v1/delivery-dispositions.md"
HTTP_FIXTURES = CONTRACT.parent / "fixtures/delivery-dispositions/http.json"
DISPOSITION_SCHEMA = HTTP_FIXTURES.with_name("contract.schema.json")
RESULT_WIRE_LIMIT = 1_048_576
PUBLICATION_HEADER_LIMIT = 2048
RETAINED_RECEIPT_LIMIT = 512 * 1024


@cache
def documented_responses():
    section = CONTRACT.read_text(encoding="utf-8").split("## HTTP errors and retry\n", 1)[1]
    section = section.split("\n## ", 1)[0]
    return tuple(re.findall(
        r"^\| (\d{3}) \| (?:`(ADM_[A-Z_]+)`|—) \| (true|false|—) \| ([^|]+?) \|",
        section, re.MULTILINE,
    ))


_STAGE_CODES = {
    "Ingress body limit": "ADM_LIMIT_EXCEEDED",
    "Outer header decode": "ADM_INVALID_PARAMS",
    "Signer trust": "ADM_SIGNER_UNTRUSTED",
    "Signature": "ADM_BAD_SIGNATURE",
    "Authority/scope": "ADM_FORBIDDEN",
    "Dispatch visibility": "ADM_TARGET_NOT_FOUND",
    "Delivery ownership": "ADM_AGENT_SUPERSEDED",
    "Authority unavailable": "ADM_TARGET_UNAVAILABLE",
    "Fingerprint/idempotency": "ADM_IDEMPOTENCY_CONFLICT",
    "Operation": "ADM_UNKNOWN_OPERATION",
    "Registration conflict": "ADM_AGENT_SUPERSEDED",
    "Params": "ADM_INVALID_PARAMS",
    "Store": "ADM_INVALID_PARAMS",
    "Precondition": "ADM_PRECONDITION_FAILED",
    "Legacy precondition": "legacy_mapped_progress",
}


class ReceiverError(AssertionError):
    """A validation failure with the response produced by the receiver model."""

    def __init__(self, stage, reason):
        super().__init__(reason)
        self.stage = stage
        self.response = ({"status": 413, "body_utf8": ""} if stage == "Ingress guard"
                         else _response_fixture(_STAGE_CODES[stage]))


@cache
def _response_fixture(code):
    return json.loads(HTTP_FIXTURES.read_text(encoding="utf-8"))[code]


@cache
def _disposition_schema():
    return json.loads(DISPOSITION_SCHEMA.read_text(encoding="utf-8"))["$defs"]


def decode_retained_receipt(encoded):
    from tools.agents.tests.test_gpo0_disposition_fixtures import _unb64

    try:
        receipt = _unb64(encoded)
    except ValueError as error:
        raise ReceiverError("Params", "invalid retained receipt encoding") from error
    if len(receipt) > RETAINED_RECEIPT_LIMIT:
        raise ReceiverError("Ingress body limit", "decoded receipt exceeds 512 KiB")
    return receipt


def require_current_route_owner(owners, route, publisher):
    owner = owners.get(route)
    if owner is None:
        raise ReceiverError("Authority unavailable", "publication authority: missing current route owner")
    agent, epoch = publisher
    if owner["agent_id"] != agent or owner["owner_epoch"] > epoch:
        raise ReceiverError("Delivery ownership", "publication authority: current route owner superseded")
    if owner["owner_epoch"] < epoch:
        raise ReceiverError("Authority unavailable", "publication authority: inconsistent current route owner")


@contextmanager
def assert_stage_error(test, stage, reason):
    with test.assertRaisesRegex(ReceiverError, reason) as caught:
        yield
    error = caught.exception
    test.assertEqual(error.stage, stage)
    rows = documented_responses()
    matching_stages = [row for row in rows if row[3] == stage]
    (row,) = matching_stages or [row for row in rows if row[1] == _STAGE_CODES[stage]]
    status, code, retryable, _ = row
    body = ""
    if code:
        body = json.dumps({"error": {"code": code, "retryable": retryable == "true"}}, separators=(",", ":"))
    test.assertEqual(error.response, {"status": int(status), "body_utf8": body})


def _unique_members(pairs):
    # portal-rs/crates/admin/src/control/canonical.rs:60-67
    value = {}
    for name, member in pairs:
        if name in value:
            raise ValueError(f"duplicate JSON member {name!r}")
        name.encode("utf-8")
        value[name] = member
    return value


def _check_wire_value(value, depth=32):
    # portal-rs/crates/admin/src/control/canonical.rs:18-44,104-118
    if isinstance(value, (dict, list)):
        if depth <= 1:
            raise ValueError("JSON nesting exceeds the wire limit")
        members = value.values() if isinstance(value, dict) else value
        for member in members:
            _check_wire_value(member, depth - 1)
    elif type(value) in (int, float):
        if abs(value) > 2**53 or not math.isfinite(value):
            raise ValueError("number outside the ADM wire range")
    elif isinstance(value, str):
        value.encode("utf-8")


def _decode_object(raw, *, integers_only=False):
    def reject_fraction(number):
        raise ValueError(f"non-integer JSON number {number}")

    # portal-rs/crates/internal-api/src/canonical.rs:39-75,175-205
    parse_float = reject_fraction if integers_only else float
    value = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique_members, parse_float=parse_float)
    if not isinstance(value, dict):
        raise ValueError("expected a JSON object")
    _check_wire_value(value)
    return value


def _members_match(value, fields):
    return (isinstance(value, dict) and value.keys() == fields.keys()
            and all(type(value[field]) in kinds for field, kinds in fields.items()))


def _type_result(body):
    # portal-rs/crates/admin/src/control/signer.rs:131-181
    strings = ("request_id", "admin_operation_id", "status", "agent_id", "agent_build", "signature")
    nullable_strings = ("game_ledger_id", "effective_revision", "completed_at")
    json_types = (dict, list, str, int, float, bool, type(None))
    fields = {
        **dict.fromkeys(strings, (str,)),
        **dict.fromkeys(nullable_strings, (str, type(None))),
        "result": json_types, "dry_run_preview": json_types, "audit_event_ids": (list,),
        "error": (dict, type(None)), "progress": (dict, type(None)),
    }
    if missing := fields.keys() - body.keys():
        raise ValueError(f"lacks required members {sorted(missing)}")
    if not _members_match(body, fields):
        raise ValueError("unknown or mistyped member")
    # portal-rs/crates/admin/src/control/signer.rs:42-51
    for name in ("request_id", "admin_operation_id"):
        if str(UUID(body[name])) != body[name]:
            raise ValueError(f"noncanonical UUID in {name}")
    if body["status"] not in ("accepted", "in_progress", "succeeded", "failed", "rejected", "expired", "cancelled"):
        raise ValueError("unknown result status")
    if not all(isinstance(event, str) for event in body["audit_event_ids"]):
        raise ValueError("mistyped audit_event_ids entry")
    error, progress = body["error"], body["progress"]
    if error is not None and not _members_match(error, {"code": (str,), "message": (str,), "retryable": (bool,)}):
        raise ValueError("mistyped result error")
    if progress is not None and (
        not _members_match(progress, {"step": (int,), "of": (int,), "text": (str,)})
        or not all(0 <= progress[field] < 2**32 for field in ("step", "of"))
    ):
        raise ValueError("mistyped result progress")


def _type_hello(body):
    # portal-rs/crates/admin/src/control/http.rs:322-339
    if not _members_match(body, {
        **dict.fromkeys(("agent_id", "build_revision", "catalog_digest", "clock"), (str,)),
        **dict.fromkeys(("operations", "worlds", "nodes"), (list,)),
        "owner_epoch": (int,),
    }):
        raise ValueError("missing, unknown or mistyped member")
    if not all(isinstance(item, str) for item in body["worlds"] + body["nodes"]):
        raise ValueError("mistyped served world or node")
    if not all(
        _members_match(op, {"operation": (str,), "version": (int,)}) and -2**31 <= op["version"] < 2**31
        for op in body["operations"]
    ):
        raise ValueError("mistyped advertised operation")


# portal-rs/crates/admin/src/control/catalog.rs:204-240,264-270
_PHASE2 = frozenset("""
    analytics.query node.drain ops.alerts.ack ops.alerts.list ops.logs.tail ops.metrics.series
    player.kick player.message player.teleport sanction.ban.account sanction.ban.character
    sanction.mute sanction.notation.add sanction.revoke sanction.unmute world.broadcast
    world.motd.set world.restart world.save_now world.state.set
""".split())
# portal-rs/crates/admin/src/control/catalog.rs:11-42,304-318,387-393
_ADVERTISED_V1 = frozenset("""
    admin.ledger.query admin.policy.get db.migrations.list db.status node.get node.list
    ops.overview.get player.character.get player.inventory.get player.search sanction.list
    world.get world.list staff.warning staff.notation staff.namelock staff.ban staff.unban
""".split())


def _check_result_key_window(validity, now):
    from tools.agents.tests.test_gpo0_recovery_contract import _rfc3339_instant

    # portal-rs/crates/admin/src/control/signer.rs:200-207
    # Revocation removes the configured key from the current binding.
    try:
        active = validity["revoked"] is False and (
            _rfc3339_instant(validity["not_before"])[0] <= _rfc3339_instant(now)[0]
            < _rfc3339_instant(validity["not_after"])[0]
        )
    except (KeyError, TypeError, ValueError):
        active = False
    if not active:
        raise ReceiverError("Signer trust", "publication authority: inactive result key")


def _check_current_result_key(public_key, validity, now):
    from tools.agents.tests.test_gpo0_disposition_fixtures import _unb64
    from tools.agents.tests.test_gpo0_publication_signatures import _decode_point, _IDENTITY, _multiply_point

    # portal-rs/crates/admin/src/control/http.rs:90-96,505-509
    try:
        raw = _unb64(public_key)
        if len(raw) != 32 or _multiply_point(8, _decode_point(raw)) == _IDENTITY:
            raise ValueError("invalid or weak key")
    except (TypeError, ValueError) as error:
        raise ReceiverError("Signer trust", "publication authority: missing or weak result key") from error
    _check_result_key_window(validity, now)


def trusted_registry_key(registry, *, environment, purpose, key_id, now, owner=None,
                         epoch_stage="Signer trust"):
    # portal-rs/crates/admin/src/control/http.rs:82-96,136-137,501-511,757-783
    # Revision one stores key material in the registry. Bindings carry only selectors.
    if not isinstance(key_id, str) or not key_id:
        raise ReceiverError("Signer trust", "publication authority: missing key selector")
    keys = [
        key for key in registry.values()
        if (key.get("environment"), key.get("key_id")) == (environment, key_id)
    ]
    if len(keys) != 1:
        raise ReceiverError("Signer trust", "publication authority: missing or ambiguous key binding")
    key = keys[0]
    if key.get("purpose") != purpose:
        raise ReceiverError("Signer trust", "publication authority: wrong key purpose")
    if owner is not None:
        agent_id, epoch = owner
        registered_epoch = key.get("owner_epoch")
        if key.get("agent_id") != agent_id:
            raise ReceiverError("Signer trust", "publication authority: wrong key owner")
        if type(registered_epoch) is not int or (epoch is not None and registered_epoch != epoch):
            raise ReceiverError(epoch_stage, "publication authority: result key epoch differs from current session")
        if sum(
            (row.get("environment"), row.get("purpose"), row.get("agent_id"), row.get("owner_epoch"))
            == (environment, purpose, agent_id, registered_epoch)
            for row in registry.values()
        ) != 1:
            raise ReceiverError("Signer trust", "publication authority: ambiguous result key epoch")
    public_key = key.get("public_key")
    _check_current_result_key(public_key, key.get("validity", {}), now)
    return public_key


def result_key_id_for_epoch(policies, agent_id, epoch):
    return policies.get("result_key_ids", {}).get(agent_id, {}).get(str(epoch))


def authenticate_publication_session(hello, registry, *, claimant, environment, generation, now):
    # portal-rs/crates/admin/src/control/http.rs:82-96,218-223,275-286,379-391,501-511
    # Revision one also binds the current publisher to the persisted hello and key registry.
    version = "oteryn.admin-dispatch.v1"
    epoch = hello["session_epoch"]
    if (hello["header"] != {"Oteryn-Admin-Dispatch": version}
            or hello["version"] != version or hello["feature_enabled"] is not True
            or hello["verified_agent_id"] != claimant or hello["environment"] != environment
            or hello["admission_generation"] != generation
            or type(epoch) is not int or not 1 <= epoch < 2**53):
        raise ReceiverError("Authority/scope", "publication authority: negotiated hello binding")
    public_key = trusted_registry_key(
        registry, environment=environment, purpose="agent_result", key_id=hello.get("result_key_id"),
        owner=(claimant, epoch), now=now, epoch_stage="Authority/scope",
    )
    return (claimant, epoch), public_key


def visible_original_dispatch_refs(wire, bridge, publisher, world_scope):
    # delivery-dispositions.md, Authenticated dispatch record and poll / HTTP errors and retry.
    # The pin's claimant/epoch and target checks are at http.rs:520-530,583-593.
    if world_scope is None:
        return set()
    assert isinstance(world_scope, list), "publication authority: invalid scope"
    routes = {"global", *(f"world/{world}" for world in world_scope)}
    refs = {
        assignment["dispatch_ref"]
        for item in wire.values()
        if (assignment := item.get("poll_item", {}).get("assignment"))
        and (assignment["agent_id"], assignment["owner_epoch"]) == publisher
        and assignment["route"] in routes
    }
    if (bridge["original_agent_id"], bridge["original_owner_epoch"]) == publisher and bridge["route"] in routes:
        refs.add(bridge["dispatch_ref"])
    return refs


def receive_post(endpoint, wire_body, *, negotiated=False, publication=None, claimant=None,
                 dispatch=None, visible_dispatch_refs=(), publisher=None, publication_authority=None,
                 dispatch_visibility=None, disposition_authority=None,
                 signature_label=None, bare_result_policies=None, result_authority=None, result_params=None,
                 result_store=None, hello_scope=((), ()), phase2_allowlist=(), competing_owner=False,
                 registered_hello=None,
                 content_type="application/json", content_encoding=None, transfer_encoding=None,
                 content_length=None, ingress_only=False, guard_only=False):
    """Model authenticated POST validation in the pinned receiver and negotiated extension."""
    from tools.agents.tests.test_gpo0_disposition_fixtures import _check_schema, _digest, _jcs, _unb64
    from tools.agents.tests.test_gpo0_publication_signatures import verify_signed_object

    # portal-rs/crates/admin/src/control/http.rs:225-253,290-299
    # portal-rs/crates/internal-api/src/guard.rs:253-262,324-331
    if (content_type != "application/json" or transfer_encoding is not None
            or content_encoding not in (None, "identity")):
        raise ReceiverError("Params", "invalid JSON transport headers")
    # portal-rs/crates/internal-api/src/guard.rs:263-285,332-345
    if (len(wire_body) > RESULT_WIRE_LIMIT or content_length is not None and
            (not re.fullmatch(r"0|[1-9][0-9]{0,9}", content_length)
             or int(content_length) > RESULT_WIRE_LIMIT)):
        stage = "Ingress guard" if guard_only else "Ingress body limit"
        raise ReceiverError(stage, "result wire body exceeds 1 MiB")
    if ingress_only or guard_only:
        return None

    # portal-rs/crates/admin/src/control/http.rs:244-268,496-512
    # Publication header size and outer decoding extend the pinned routes in revision one.
    proof = None
    if negotiated:
        encoded = publication.get("header_base64url") if isinstance(publication, dict) else None
        if isinstance(encoded, str) and len(encoded.encode("utf-8", errors="surrogatepass")) > PUBLICATION_HEADER_LIMIT:
            raise ReceiverError("Ingress body limit", "publication header exceeds 2048 bytes")
        try:
            raw = _unb64(encoded)
            proof = _decode_object(raw)
            if _jcs(proof) != raw:
                raise ValueError("publication header must encode a canonical JSON object")
        except (ValueError, TypeError, RecursionError) as error:
            raise ReceiverError("Outer header decode", "invalid publication header encoding") from error
        assert raw == _jcs(publication.get("proof")), "publication header mismatch"

    # portal-rs/crates/internal-api/src/guard.rs:348-359
    # portal-rs/crates/admin/src/control/canonical.rs:60-67,104-118
    try:
        body = _decode_object(wire_body, integers_only=endpoint == "hello")
    except (ValueError, RecursionError) as error:
        raise ReceiverError("Params", f"invalid {endpoint} JSON: {error}") from error

    # portal-rs/crates/admin/src/control/http.rs:310-339,379-393
    if endpoint == "hello":
        try:
            _type_hello(body)
        except ValueError as error:
            raise ReceiverError("Params", f"typed hello envelope: {error}") from error
        # portal-rs/crates/admin/src/control/http.rs:301-308,380-391
        if body["agent_id"] != claimant:
            raise ReceiverError("Authority/scope", "hello claimant does not match the authenticated agent")
        if not 1 <= body["owner_epoch"] <= 2**53:
            raise ReceiverError("Params", "invalid hello owner epoch")
        if not (set(body["worlds"]) <= set(hello_scope[0]) and set(body["nodes"]) <= set(hello_scope[1])):
            raise ReceiverError("Authority/scope", "hello scope is outside the authenticated binding")
        # portal-rs/crates/admin/src/control/http.rs:340-374,392-396
        from tools.agents.tests.test_gpo0_recovery_contract import _rfc3339_instant

        accepted = []
        try:
            _rfc3339_instant(body["clock"])
            if len(body["operations"]) > 1024:
                raise ValueError("too many advertised operations")
            for entry in body["operations"]:
                op, version = entry["operation"], entry["version"]
                if op in _PHASE2:
                    if version != 1 or op not in phase2_allowlist:
                        continue
                elif op not in _ADVERTISED_V1 or version != 1:
                    raise ReceiverError("Operation", f"unknown advertised operation {op}/{version}")
                accepted.append((op, version))
            digest = _unb64(body["catalog_digest"])
        except (ValueError, OverflowError) as error:
            raise ReceiverError("Params", f"invalid hello parameters: {error}") from error
        # portal-rs/crates/admin/src/control/http.rs:156,397-424
        if competing_owner:
            raise ReceiverError("Registration conflict", "competing hello owner")
        # portal-rs/crates/admin/src/control/store.rs:324-354,366-371,1409-1411
        def bounded(value, limit):
            return (bool(value.strip()) and len(value.encode("utf-8")) <= limit
                    and not any(unicodedata.category(char) == "Cc" for char in value))

        routes = body["worlds"] + body["nodes"]
        if (not bounded(body["agent_id"], 128) or not bounded(body["build_revision"], 256)
                or len(digest) != 32 or len(routes) > 1024
                or not all(bounded(route, 256) for route in routes)
                or len(accepted) != len(set(accepted))):
            raise ReceiverError("Store", "invalid hello registration")
        # portal-rs/crates/admin/src/control/store.rs:366-389
        if registered_hello is not None:
            epoch = body["owner_epoch"]
            previous = registered_hello["owner_epoch"]
            if epoch < previous or (epoch == previous and any(
                body[field] != registered_hello[field] for field in ("worlds", "nodes")
            )):
                raise ReceiverError("Registration conflict", "stale or changed hello registration")
        return {"status": "registered"}

    purpose = "result" if endpoint == "results" else "disposition"
    public_key = None
    if endpoint == "disposition":
        definitions = _disposition_schema()
        if not _check_schema(body, definitions["disposition_frame"], definitions):
            raise ReceiverError("Params", "invalid typed disposition frame")
        if body["kind"] == "historical_replay":
            decode_retained_receipt(body["payload"]["receipt_base64url"])
    if endpoint == "results":
        # portal-rs/crates/admin/src/control/http.rs:310-318,500-504
        try:
            _type_result(body)
        except ValueError as error:
            raise ReceiverError("Params", f"typed result envelope {error}") from error
        if not negotiated:
            binding = bare_result_policies["bare_result_binding"]
            claimant = binding["agent_id"]
        if body["agent_id"] != claimant:
            raise ReceiverError("Authority/scope", "publication authority: result claimant")
        # portal-rs/crates/admin/src/control/http.rs:505-509
        if not negotiated:
            result_key = partial(
                trusted_registry_key, bare_result_policies["key_examples"],
                key_id=binding.get("result_key"), environment=binding["environment"],
                purpose="agent_result", owner=(claimant, None),
            )
            public_key = result_key(now=binding["receiver_now"])

    # portal-rs/crates/admin/src/control/http.rs:244-268
    # The negotiated extension has its own closed publication proof type.
    if proof is not None and not _members_match(proof, {
        **dict.fromkeys(("contract", "purpose", "dispatch_ref", "route", "request_fingerprint",
                         "body_sha256", "publisher_agent_id", "signature"), (str,)),
        "publishing_epoch": (int,),
    }):
        raise ReceiverError("Params", "invalid typed publication proof")

    authenticated_publisher = None
    # portal-rs/crates/admin/src/control/http.rs:501-511
    # portal-rs/crates/admin/src/control/signer.rs:348-371
    if proof is not None:
        authenticated_publisher, public_key = publication_authority()
        label = signature_label or ("result proof" if endpoint == "results" else f"{dispatch['dispatch_ref']} publication")
        try:
            if len(_unb64(proof["signature"])) != 64:
                raise ValueError("expected a 64-byte Ed25519 signature")
        except (KeyError, ValueError, TypeError) as error:
            raise ReceiverError("Signature", f"invalid {purpose} proof signature encoding") from error
        if not verify_signed_object(proof, public_key):
            raise ReceiverError("Signature", f"{label} signature verification failed")
    if endpoint == "results" and not verify_signed_object(body, public_key):
        raise ReceiverError("Signature", "result body signature verification failed")
    if endpoint == "results":
        # portal-rs/crates/admin/src/control/http.rs:512-513
        body_digest = _digest(_jcs(body))
    else:
        body_digest = _digest(wire_body)
    if proof is not None and proof.get("body_sha256") != body_digest:
        raise ReceiverError("Signature", f"{purpose} proof body hash mismatch")

    if proof is not None:
        # delivery-dispositions.md, Publishing proof: bind the proof to the authenticated signer.
        if authenticated_publisher is not None:
            for field, expected in zip(("publisher_agent_id", "publishing_epoch"), authenticated_publisher, strict=True):
                if proof[field] != expected:
                    raise ReceiverError("Authority/scope", f"{purpose} proof {field} mismatch")
        # delivery-dispositions.md, HTTP errors and retry: lookup is scoped to visible dispatches.
        if dispatch_visibility is not None:
            dispatch, visible_dispatch_refs = dispatch_visibility(authenticated_publisher)
        if proof["dispatch_ref"] not in visible_dispatch_refs:
            raise ReceiverError("Dispatch visibility", f"{purpose} proof dispatch_ref is not visible")
        if proof["dispatch_ref"] != dispatch["dispatch_ref"]:
            raise ReceiverError("Fingerprint/idempotency", f"{purpose} proof dispatch_ref mismatch")

    if proof is not None:
        # portal-rs/crates/admin/src/control/http.rs:244-268
        # Visible dispatch scope and fingerprint responses are revision-one contract rules.
        for field in ("dispatch_ref", "route", "request_fingerprint"):
            if proof[field] != dispatch[field] or (endpoint == "disposition" and body.get(field) != dispatch[field]):
                raise ReceiverError("Fingerprint/idempotency", f"{purpose} proof {field} mismatch")
        if endpoint == "results":
            publisher = dispatch["original_agent_id"], dispatch["original_owner_epoch"]
        for field, expected in zip(("publisher_agent_id", "publishing_epoch"), publisher, strict=True):
            if proof[field] != expected:
                raise ReceiverError("Authority/scope", f"{purpose} proof {field} mismatch")
        if proof["purpose"] != purpose:
            raise ReceiverError("Params", f"{purpose} proof purpose must be {purpose}")
        if proof["contract"] != "oteryn.admin-publication.v1":
            raise ReceiverError("Params", f"invalid {purpose} publication proof parameters")

    if endpoint == "results":
        # portal-rs/crates/admin/src/control/http.rs:514-539
        # portal-rs/crates/admin/src/control/store.rs:1594-1612
        request, db_now, phase2 = result_authority(body)
        if not negotiated:
            result_key(now=db_now)
        # portal-rs/crates/admin/src/control/http.rs:541-549
        if negotiated or not phase2 or request["dry_run"]:
            result_params(body, request, db_now)
        # portal-rs/crates/admin/src/control/http.rs:550-555
        # portal-rs/crates/admin/src/control/commands.rs:1828-1841,1860-1875,1899-1913
        elif (request["kind"] == "command" and body["status"] == "succeeded"
              and body["error"] is None and body["progress"] is None):
            try:
                result_params(body, request, db_now, frame_only=True)
            except ReceiverError:
                pass  # An invalid frame cannot reach the audited refusal of a live 706 success.
            else:
                result_params(body, request, db_now)

        # portal-rs/crates/admin/src/control/http.rs:556-574
        # portal-rs/crates/admin/src/control/store.rs:1062-1079,1099,1156-1162
        result_store(body)
        if not negotiated and phase2:
            result_params(body, request, db_now)
        return body, body_digest
    if disposition_authority is not None:
        disposition_authority(authenticated_publisher)
    return proof


def check_result_ingress(wire_body, *, guard_only=False):
    # The guard probe tests only transport and collection, before decoding.
    receive_post("results", wire_body, ingress_only=True, guard_only=guard_only)


class Gpo0HelloConformanceTests(unittest.TestCase):
    def test_hello_validates_before_registration(self):
        from tools.agents.tests.test_gpo0_disposition_fixtures import _b64, _jcs

        body = {
            "agent_id": "agent-a", "build_revision": "fixture",
            "catalog_digest": _b64(bytes(32)), "owner_epoch": 10,
            "worlds": ["world-a"], "nodes": [], "clock": "2026-11-05T12:00:20Z",
            "operations": [{"operation": "world.list", "version": 1},
                           {"operation": "world.state.set", "version": 1}],
        }
        binding = {"claimant": "agent-a", "hello_scope": (("world-a",), ())}
        self.assertEqual(receive_post("hello", _jcs(body), **binding), {"status": "registered"})

        oversized = str(RESULT_WIRE_LIMIT + 1)
        with assert_stage_error(self, "Params", "invalid JSON transport"):
            receive_post("hello", b"", content_type="text/plain", content_length=oversized, **binding)
        with assert_stage_error(self, "Ingress body limit", "wire body exceeds"):
            receive_post("hello", b"", content_length=oversized, **binding)

        duplicate = b'{"agent_id":"agent-a",' + _jcs(body)[1:]
        with assert_stage_error(self, "Params", "duplicate JSON member"):
            receive_post("hello", duplicate, **binding)
        with assert_stage_error(self, "Params", "typed hello envelope"):
            receive_post("hello", _jcs({**body, "worlds": [7]}), **binding)
        with assert_stage_error(self, "Authority/scope", "hello scope"):
            receive_post("hello", _jcs({**body, "worlds": ["other"]}), **binding)
        with assert_stage_error(self, "Operation", "unknown advertised operation"):
            unknown = {"operation": "no.such.operation", "version": 1}
            receive_post("hello", _jcs({**body, "operations": [unknown]}), **binding)
        with assert_stage_error(self, "Store", "invalid hello registration"):
            receive_post("hello", _jcs({**body, "catalog_digest": "AA"}), **binding)
        with assert_stage_error(self, "Registration conflict", "stale or changed hello registration"):
            receive_post("hello", _jcs(body), registered_hello={**body, "owner_epoch": 11}, **binding)

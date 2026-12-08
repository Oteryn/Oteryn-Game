"""Receiver stage checks shared by the GPO-0 contract conformance tests."""

import json
import re
from contextlib import contextmanager
from functools import cache
from pathlib import Path

CONTRACT = Path(__file__).resolve().parents[3] / "docs/contracts/admin-control/v1/delivery-dispositions.md"
HTTP_FIXTURES = CONTRACT.parent / "fixtures/delivery-dispositions/http.json"
RESULT_WIRE_LIMIT = 1_048_576


@cache
def documented_responses():
    section = CONTRACT.read_text(encoding="utf-8").split("## HTTP errors and retry\n", 1)[1]
    section = section.split("\n## ", 1)[0]
    return tuple(re.findall(
        r"^\| (\d{3}) \| (?:`(ADM_[A-Z_]+)`|—) \| (true|false|—) \| ([^|]+?) \|",
        section, re.MULTILINE,
    ))


class ReceiverError(AssertionError):
    """A validation failure with the response produced by the receiver model."""

    def __init__(self, stage, reason):
        super().__init__(reason)
        self.stage = stage
        if stage == "Ingress guard":
            self.response = {"status": 413, "body_utf8": ""}
        else:
            code = {
                "Ingress body limit": "ADM_LIMIT_EXCEEDED",
                "Outer header decode": "ADM_INVALID_PARAMS",
                "Signature": "ADM_BAD_SIGNATURE",
                "Params": "ADM_INVALID_PARAMS",
                "Store": "ADM_INVALID_PARAMS",
            }[stage]
            self.response = _response_fixture(code)


@cache
def _response_fixture(code):
    return json.loads(HTTP_FIXTURES.read_text(encoding="utf-8"))[code]


@contextmanager
def assert_stage_error(test, stage, reason):
    with test.assertRaisesRegex(ReceiverError, reason) as caught:
        yield
    error = caught.exception
    test.assertEqual(error.stage, stage)
    (row,) = [row for row in documented_responses() if row[3] == stage]
    status, code, retryable, _ = row
    body = ""
    if code:
        body = json.dumps({"error": {"code": code, "retryable": retryable == "true"}}, separators=(",", ":"))
    test.assertEqual(error.response, {"status": int(status), "body_utf8": body})


def check_result_ingress(wire_body, *, guard_only=False):
    if len(wire_body) > RESULT_WIRE_LIMIT:
        # Both the v1 dispatcher and the negotiated mapper wrap the guard's 413.
        stage = "Ingress guard" if guard_only else "Ingress body limit"
        raise ReceiverError(stage, "result wire body exceeds 1 MiB")


def decode_publication(publication):
    from tools.agents.tests.test_gpo0_disposition_fixtures import _jcs, _unb64

    try:
        raw = _unb64(publication.get("header_base64url"))
        decoded = json.loads(raw)
        if not isinstance(decoded, dict) or _jcs(decoded) != raw:
            raise ValueError("publication header must encode a canonical JSON object")
    except (ValueError, TypeError) as error:
        raise ReceiverError("Outer header decode", "invalid publication header encoding") from error
    assert raw == _jcs(publication.get("proof")), "publication header mismatch"
    return decoded

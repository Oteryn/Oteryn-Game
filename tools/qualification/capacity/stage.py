#!/usr/bin/env python3
"""Loopback-only OAuth and Gateway login for disposable Oteryn capacity players."""
import argparse
import base64
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
from html.parser import HTMLParser
from http.cookiejar import CookieJar
import json
import math
import os
from pathlib import Path
import re
import secrets
import ssl
import subprocess
import sys
import tempfile
from threading import Event, Lock
import time
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit
from urllib.request import (HTTPCookieProcessor, HTTPRedirectHandler, HTTPSHandler,
                            ProxyHandler, Request, build_opener)
import uuid

STAGES = (1, 2, 10, 20, 50, 100, 250, 500, 750, 1000, 1250, 1500)
MAX_BODY = 262144
GAME_ALPN = "oteryn-game/1"


class Refused(Exception):
    """Carries sanitized stage and optional HTTP status, never a body or URL."""

    def __init__(self, step, status=None):
        self.status = status
        self.label = f"{step}:{status}" if status is not None else step
        super().__init__(self.label)


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Forms(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.forms = []
        self.current = None

    def handle_starttag(self, tag, attrs):
        fields = dict(attrs)
        if tag == "form" and self.current is None:
            self.current = [fields.get("action") or "", (fields.get("method") or "get").lower(), {}, False]
        elif self.current is not None and tag in ("input", "button"):
            name, value = fields.get("name"), fields.get("value", "")
            if name == "decision" and value == "approve":
                self.current[3] = True
            if tag == "input" and name and fields.get("type", "").lower() == "hidden":
                if name in self.current[2]:
                    raise Refused("duplicate_form_field")
                self.current[2][name] = value

    def handle_endtag(self, tag):
        if tag == "form" and self.current is not None:
            self.forms.append(self.current)
            self.current = None


def origin(value, scheme):
    parsed = urlsplit(value)
    if (parsed.scheme != scheme or parsed.hostname not in ("localhost", "127.0.0.1")
            or parsed.netloc not in (f"localhost:{parsed.port}", f"127.0.0.1:{parsed.port}")
            or not parsed.port or parsed.path not in ("", "/") or parsed.query or parsed.fragment):
        raise Refused("non_fixture_origin")
    return f"{scheme}://{parsed.netloc}"


def local_url(base, value):
    url = urljoin(base + "/", value)
    parsed = urlsplit(url)
    if f"{parsed.scheme}://{parsed.netloc}" != base or parsed.fragment:
        raise Refused("foreign_redirect")
    return url


def form(body, url, base, expected_path, approve=False):
    parser = Forms()
    parser.feed(body.decode("utf-8", errors="strict"))
    matches = []
    for action, method, fields, has_approval in parser.forms:
        destination = urljoin(url, action)
        parsed = urlsplit(destination)
        if method != "post" or parsed.path != expected_path or (approve and not has_approval):
            continue
        matches.append((local_url(base, destination), fields))
    if len(matches) != 1:
        raise Refused("unexpected_form")
    return matches[0]


def attempt_ref():
    value = bytearray(secrets.token_bytes(16))
    value[:6] = (time.time_ns() // 1_000_000).to_bytes(6, "big")
    value[6] = (value[6] & 15) | 112
    value[8] = (value[8] & 63) | 128
    return str(uuid.UUID(bytes=bytes(value)))


def uuid7(value):
    parsed = uuid.UUID(value)
    if parsed.version != 7 or str(parsed) != value:
        raise Refused("invalid_fixture_id")
    return value


def body_json(body, step):
    try:
        value = json.loads(body)
    except (ValueError, UnicodeError):
        raise Refused(step) from None
    if not isinstance(value, dict):
        raise Refused(step)
    return value


class IdentityPacer:
    """Reserve shared IdentityLoginSource slots without altering server policy."""

    def __init__(self, spacing_ms, deadline, abort):
        self.spacing = spacing_ms / 1000
        self.deadline = deadline
        self.abort = abort
        self.lock = Lock()
        self.next = time.monotonic()

    def wait(self):
        with self.lock:
            start = max(time.monotonic(), self.next)
            self.next = start + self.spacing
        if start >= self.deadline or self.abort.wait(max(0.0, start - time.monotonic())):
            raise Refused("identity_budget_cancelled_or_deadline")


class Session:
    def __init__(self, ca_file, pacer):
        self.pacer = pacer
        tls = ssl.create_default_context(cafile=str(ca_file))
        self.opener = build_opener(ProxyHandler({}), NoRedirect(), HTTPCookieProcessor(CookieJar()),
                                   HTTPSHandler(context=tls))

    def call(self, step, base, path, *, data=None, json_data=None, bearer=None, expected=(200,)):
        if step in {"sign_in", "authorize", "approve", "exchange"}:
            self.pacer.wait()
        headers = {"Accept": "*/*"}
        if data is not None:
            data = urlencode(data).encode()
            headers.update({"Content-Type": "application/x-www-form-urlencoded", "Origin": base})
        if json_data is not None:
            data = json.dumps(json_data, separators=(",", ":")).encode()
            headers.update({"Content-Type": "application/json", "Origin": base})
        if bearer is not None:
            headers["Authorization"] = "Bearer " + bearer
        request = Request(local_url(base, path), data=data, headers=headers)
        try:
            try:
                reply = self.opener.open(request, timeout=15)
            except HTTPError as error:
                reply = error
            with reply:
                if reply.code not in expected:
                    raise Refused(step, reply.code)
                body = reply.read(MAX_BODY + 1)
                if len(body) > MAX_BODY:
                    raise Refused(step + "_size")
                return reply.code, reply.headers.get("Location", ""), body
        except (URLError, TimeoutError, OSError):
            raise Refused(step + "_transport") from None


def roster_ready(owner, character_id, world):
    # The v1 URL namespace carries roster payload protocol 2 at the pinned Platform.
    roster = owner.get("characters")
    if not isinstance(roster, list) or type(owner.get("protocol_version")) is not int or owner["protocol_version"] != 2:
        raise Refused("roster_shape")
    if not roster:
        return False
    if not any(
        isinstance(c, dict) and c.get("character_id") == character_id
        and c.get("world_id") == world and c.get("availability") == "AVAILABLE" for c in roster
    ):
        raise Refused("character_not_available")
    return True


def grant_for(account, fixture, ca, client_id, pacer):
    portal, gateway, world, channel, game_port = fixture
    session = Session(ca, pacer)
    _, _, login = session.call("login_form", portal, "/en/login")
    action, fields = form(login, portal + "/en/login", portal, "/en/login")
    _, location, _ = session.call("sign_in", portal, action, data={
        **fields, "email": account["email"], "password": account["password"],
    }, expected=(302, 303))
    if not location or urlsplit(local_url(portal, location)).path == "/en/login":
        raise Refused("sign_in_redirect")

    redirect = f"http://127.0.0.1:{urlsplit(portal).port}/callback"
    verifier, state = secrets.token_urlsafe(48), secrets.token_urlsafe(32)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    path = "/oauth/authorize?" + urlencode({
        "response_type": "code", "client_id": client_id, "redirect_uri": redirect,
        "scope": "game:ticket", "state": state, "code_challenge": challenge,
        "code_challenge_method": "S256",
    })
    code, location, consent_form = session.call("authorize", portal, path, expected=(200, 302, 303))
    if code == 200:
        action, fields = form(consent_form, portal + path, portal, "/oauth/authorize", approve=True)
        _, location, _ = session.call("approve", portal, action, data={**fields, "decision": "approve"},
                                      expected=(302, 303))
    fields = oauth_callback(redirect, state, location)
    _, _, token_response = session.call("exchange", portal, "/oauth/token", data={
        "grant_type": "authorization_code", "client_id": client_id, "redirect_uri": redirect,
        "code": fields, "code_verifier": verifier,
    })
    access = body_json(token_response, "token_json").get("access_token")
    if not isinstance(access, str) or not re.fullmatch(r"[!-~]{1,8192}", access):
        raise Refused("token_value")

    for poll in range(4):
        try:
            _, _, owner_response = session.call(
                "roster", portal, "/api/v1/game-auth/native-characters", bearer=access
            )
        except Refused as failure:
            if failure.status != 503 or poll == 3:
                raise
        else:
            if roster_ready(body_json(owner_response, "roster_json"), account["characterId"], world):
                break
            if poll == 3:
                raise Refused("character_roster_empty")
        time.sleep(2.5)

    _, _, ticket_response = session.call("ticket", portal, "/api/v1/game-auth/tickets", bearer=access,
                                          json_data={"protocol_version": 1})
    ticket_data = body_json(ticket_response, "ticket_json")
    ticket = ticket_data.get("ticket")
    if (ticket_data.get("protocol_version") != 1 or not isinstance(ticket, str)
            or not re.fullmatch(r"[!-~]{1,256}", ticket)
            or type(ticket_data.get("expires_in")) is not int or ticket_data["expires_in"] < 1):
        raise Refused("ticket_value")
    attempt = attempt_ref()
    _, _, grant_response = session.call("gateway", gateway, "/v1/login", json_data={
        "protocol_version": 2, "game_login_ticket": ticket, "attempt_ref": attempt,
        "character_id": account["characterId"], "channel_id": channel,
        "offer": {"client_build": "oteryn-capacity-driver", "client_platform": "windows",
                  "transports": [{"protocol_major": 1, "transport_profile": 1, "alpn": GAME_ALPN}]},
    })
    return checked_grant(body_json(grant_response, "gateway_json"), attempt, world, channel, game_port)


def oauth_callback(redirect, state, location):
    u = urlsplit(location)
    if location.partition("?")[0] != redirect or u.fragment:
        raise Refused("oauth_callback")
    query = parse_qs(u.query)
    codes = query.get("code", [])
    if query.get("state") != [state] or len(codes) != 1 or "error" in query:
        raise Refused("oauth_state")
    return codes[0]


def checked_grant(data, attempt, world, channel, port):
    if (data.get("protocol_version"), data.get("attempt_ref"), data.get("world_id"), data.get("channel_id")) != (
        2, attempt, world, channel
    ):
        raise Refused("gateway_scope")
    endpoint, grant = data.get("endpoint"), data.get("grant")
    if not isinstance(endpoint, dict) or not isinstance(grant, dict):
        raise Refused("gateway_shape")
    if endpoint != {"host": "127.0.0.1", "port": port, "tls_server_name": "localhost",
                    "alpn": GAME_ALPN, "protocol_major": 1, "transport_profile": 1}:
        raise Refused("gateway_route")
    token = grant.get("token")
    if (grant.get("profile") != "oteryn-pre-admission-v1" or type(grant.get("valid_for_seconds")) is not int
            or grant["valid_for_seconds"] < 1 or not isinstance(token, str) or len(token) > 4096
            or not re.fullmatch(r"[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+", token)):
        raise Refused("gateway_grant")
    return token


def private_write(path, text):
    fd, temp = tempfile.mkstemp(dir=path.parent, prefix=".write-")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(text)
        os.replace(temp, path)
    finally:
        Path(temp).unlink(missing_ok=True)


def fixture_inputs(work, stage):
    if not work.is_dir() or work.stat().st_uid != os.getuid() or work.stat().st_mode & 0o077:
        raise Refused("non_private_fixture")
    identity = json.loads((work / "capacity-identity.json").read_text())
    project = os.environ.get("COMPOSE_PROJECT_NAME", "")
    if (not re.fullmatch(r"ofs-capacity-[a-z0-9-]+", project)
            or identity.get("schema") != "oteryn.capacity.identity.v1"
            or identity.get("project") != project
            or identity.get("runNonce") != (work / "run-nonce").read_text().strip()):
        raise Refused("fixture_ownership")
    report = json.loads((work / "portal-report.json").read_text())
    route = report["seed"]["route"]
    portal = origin(json.loads((work / "portal-extra.json").read_text())["OTERYN_PUBLIC_ORIGIN"], "https")
    gateway = origin(report["baseUrls"]["gateway"], "http")
    world, channel, port = uuid7(route["worldId"]), uuid7(route["channelId"]), route["port"]
    if (route["host"] != "127.0.0.1" or route["tlsServerName"] != "localhost"
            or world != uuid7(identity["worldId"]) or type(port) is not int or not 1 <= port <= 65535):
        raise Refused("fixture_route")
    accounts = identity["accounts"][:stage]
    if len(accounts) != stage:
        raise Refused("fixture_count")
    identities = [uuid7(account["characterId"]) for account in accounts]
    if len(set(identities)) != stage or len({account["accountId"] for account in accounts}) != stage:
        raise Refused("fixture_duplicates")
    client = json.loads((work / "identity.json").read_text())["client"]
    return (portal, gateway, world, channel, port), accounts, client


def checked_parking_reply(mark):
    key_bounds = {"step_index": (1, 352), "latency_ms": (0, 60_000),
                  "server_wait_ms": (0, 60_000), "previous_accepted_wait_ms": (0, 60_000)}
    if (not isinstance(mark, dict)
            or set(mark) != set(key_bounds) | {"direction", "disposition"}
            or any(type(mark[k]) is not int or not lo <= mark[k] <= hi
                   for k, (lo, hi) in key_bounds.items())
            or mark["direction"] not in ("north", "east", "south", "west")
            or mark["disposition"] not in ("busy", "blocked", "too_early",
                                           "rejected", "accepted_moved", "mismatched")):
        raise Refused("parking_reply_shape")
    return mark


def safe_receipt(data, requested, parking_canary=False):
    scalars = {"target", "measured_seconds", "min_concurrent_admitted", "unexpected_disconnects",
               "admitted", "planned_seconds", "command_attempts", "rejected_steps", "join_failures",
               "scheduler_lag_max_ms", "admission_failures", "failed_players", "warmup_accepted_steps",
               "parking_players_verified", "parking_steps_verified", "clean_logout_count",
               "newhaven_entry_steps_verified"}
    arrays = {"accepted_steps_by_player", "accepted_step_latency_ms", "server_pacing_ms"}
    result = {"target": requested}
    for key in scalars & data.keys():
        value = data[key]
        if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
            raise Refused("driver_receipt_type")
        result[key] = value
    for key in arrays & data.keys():
        values = data[key]
        if (not isinstance(values, list) or len(values) > 2_500_000 or
                any(type(v) not in (int, float) or not math.isfinite(v) or v < 0 for v in values)):
            raise Refused("driver_receipt_samples")
        result[key] = values
    for key in {"passed", "generator_saturated"} & data.keys():
        if type(data[key]) is not bool:
            raise Refused("driver_receipt_flag")
        result[key] = data[key]
    if "players" in data:
        failures, wire_codes = Counter(), Counter()
        observed_frames, expected_frames, frame_phases = Counter(), Counter(), Counter()
        # Exact oteryn_protocol_oteryn::MessageType repr for the pinned Game.
        allowed_frames = set(range(1, 15)) | {6440}
        accepted_before_failure = 0
        players = data["players"]
        if not isinstance(players, list) or len(players) > requested:
            raise Refused("driver_players_shape")
        parking_diagnostics = []
        diagnostic = data.get("scenario") == "native_admission_diagnostic"
        diagnostic_players = []
        for player in players:
            if not isinstance(player, dict):
                raise Refused("driver_player_shape")
            pacing = player.get("last_parking_reply")
            if parking_canary and pacing is not None:
                parking_diagnostics.append(checked_parking_reply(pacing))
            reason = player.get("failure")
            allowed = {"grant_deadline", "malformed_grant_file", "grant_file_unreadable",
                       "admission_failed", "admission_deadline", "stage_not_started",
                       "unexpected_disconnect", "step_transport_or_protocol_error",
                       "step_reply_timeout", "liveness_error", "task_aborted",
                       "game_connect_timeout", "game_connect_io", "game_tls", "game_tls_server_name",
                       "game_alpn", "game_wire_refusal", "game_premium_required", "game_snapshot_timeout",
                       "game_admit_timeout", "game_snapshot_io", "game_admit_io", "game_unexpected_entry_frame",
                       "game_snapshot_invalid", "game_admit_protocol", "game_bootstrap_join_unavailable",
                       "pre_measurement_disconnect", "pre_measurement_liveness_error",
                       "warmup_actor_outside_lane", "warmup_map_missing", "warmup_map_lane_unverified",
                       "warmup_unexpected_landing", "warmup_step_protocol", "warmup_step_timeout",
                       "warmup_no_committed_movement", "ramp_wrong_server_route",
                       "parking_deadline", "parking_map_missing", "parking_map_lane_unverified",
                       "parking_step_error", "parking_step_refused", "parking_position_mismatch",
                       "parking_pacing_capability_missing", "parking_pacing_receipt_missing",
                       "parking_liveness_error", "parking_disconnect", "parking_ramp_missing",
                       "parking_warmup_missing", "parking_plan_count", "parking_transit_order_violation",
                       "parking_progress_write_failed", "parking_cleanup_logout_unconfirmed",
                       "newhaven_entry_wrong_bundle", "newhaven_entry_wrong_spawn",
                       "newhaven_entry_step_refused", "newhaven_entry_position_mismatch",
                       "newhaven_entry_deadline", "newhaven_entry_liveness",
                       "ramp_unexpected_extra_player", "ramp_fresh_probe_missing"}
            if diagnostic:
                index = player.get("index")
                attempted = player.get("wire_attempted")
                admitted = player.get("admitted")
                if (type(index) is not int or not 0 <= index < requested
                        or type(attempted) is not bool or type(admitted) is not bool
                        or (admitted and not attempted)):
                    raise Refused("diagnostic_player_shape")
                native = {"ordinal": index + 1, "wire_attempted": attempted, "snapshot_accepted": admitted,
                          "server_accepted_before_failure": player.get("server_accepted_before_failure") is True,
                          "failure": None if reason is None else (
                              reason if isinstance(reason, str) and reason in allowed else "other")}
                for name in ("failure_entry_message", "failure_expected_entry_message"):
                    value = player.get(name)
                    if type(value) is int and value in allowed_frames:
                        native[name] = value
                code = player.get("failure_wire_code")
                if type(code) is int and 1000 <= code <= 9999:
                    native["wire_code"] = code
                diagnostic_players.append(native)
            if reason is None:
                continue
            failures[reason if isinstance(reason, str) and reason in allowed else "other"] += 1
            code = player.get("failure_wire_code")
            if type(code) is int and 1000 <= code <= 9999:
                wire_codes[str(code)] += 1
            accepted = player.get("server_accepted_before_failure") is True
            if accepted:
                accepted_before_failure += 1
            if isinstance(reason, str) and reason in allowed:
                actual = player.get("failure_entry_message")
                expected = player.get("failure_expected_entry_message")
                if type(actual) is int and actual in allowed_frames:
                    observed_frames[str(actual)] += 1
                    frame_phases["after_server_accepted" if accepted else "before_server_accepted"] += 1
                if type(expected) is int and expected in allowed_frames:
                    expected_frames[str(expected)] += 1
        if diagnostic:
            diagnostic_players.sort(key=lambda row: row["ordinal"])
            if ([row["ordinal"] for row in diagnostic_players] != list(range(1, requested + 1))
                    or data.get("passed") is not False or data.get("measured_seconds") != 0
                    or data.get("min_concurrent_admitted") != 0):
                raise Refused("diagnostic_receipt_incomplete")
            result["diagnostic_players"] = diagnostic_players
            result["qualification"] = False
        result["player_failure_counts"] = dict(failures)
        if parking_diagnostics:
            result["parking_last_replies"] = parking_diagnostics
        result["native_wire_refusal_counts"] = dict(wire_codes)
        result["native_accepted_before_failure"] = accepted_before_failure
        result["native_entry_frame_counts"] = dict(observed_frames)
        result["native_expected_entry_frame_counts"] = dict(expected_frames)
        result["native_entry_frame_phase_counts"] = dict(frame_phases)
    if "native_ramp_marks" in data:
        raw = data["native_ramp_marks"]
        expected = ramp_thresholds(requested, parking_canary)
        if not isinstance(raw, list) or len(raw) > len(expected):
            raise Refused("ramp_receipt_marks")
        result["native_ramp_marks"] = [checked_ramp_mark(mark, threshold)
                                       for mark, threshold in zip(raw, expected)]
    failure = data.get("native_ramp_failure")
    if failure in ("ramp_native_prefix_mismatch", "ramp_progress_write_failed", "ramp_incomplete_live_cohort"):
        result["native_ramp_failure"] = failure
    if data.get("scenario") in ("movement", "native_login_ramp", "newhaven_entry_probe",
                                "native_admission_diagnostic"):
        result["scenario"] = data["scenario"]
    if result["target"] != requested:
        raise Refused("driver_receipt_target")
    return result


def verify_newhaven_entry_probe(receipt):
    counters = {
        "target": 1, "admitted": 1, "newhaven_entry_steps_verified": 5,
        "measured_seconds": 0, "unexpected_disconnects": 0,
        "admission_failures": 0, "failed_players": 0,
    }
    if (receipt.get("scenario") != "newhaven_entry_probe" or receipt.get("passed") is not True
            or any(type(receipt.get(k)) is not int or receipt[k] != v for k, v in counters.items())):
        raise Refused("newhaven_entry_probe_incomplete")


def verify_completed_stage(receipt, requested, seconds):
    counters = ("unexpected_disconnects", "admission_failures", "failed_players")
    cohort = ("target", "admitted", "min_concurrent_admitted")
    accepted = receipt.get("accepted_steps_by_player")
    latencies = receipt.get("accepted_step_latency_ms")
    pacing = receipt.get("server_pacing_ms")
    if (
        receipt.get("passed") is not True or receipt.get("measured_seconds") != seconds
        or any(type(receipt.get(key)) is not int or receipt[key] != requested for key in cohort)
        or any(type(receipt.get(key)) is not int or receipt[key] != 0 for key in counters)
        or not isinstance(accepted, list) or len(accepted) != requested
        or any(type(value) is not int or value < 1 for value in accepted)
        or not isinstance(latencies, list) or not isinstance(pacing, list)
        or not len(latencies) == len(pacing) == sum(accepted)
    ):
        raise Refused("driver_incomplete_pass_receipt")


RAMP_THRESHOLDS = (10, 20, 50, 100, 250)


def ramp_thresholds(target, parking_canary=False):
    if parking_canary:
        if target not in (1, 2):
            raise Refused("parking_canary_target")
        return tuple(range(1, target + 1))
    return tuple(value for value in RAMP_THRESHOLDS if value <= target)


def checked_ramp_mark(mark, threshold, hold=None):
    if not isinstance(mark, dict) or set(mark) != {
        "threshold", "held_seconds", "continuously_connected", "route_bound_snapshots", "fresh_probe_acks",
    }:
        raise Refused("ramp_receipt_mark_shape")
    if any(type(mark[key]) is not int or mark[key] != threshold
           for key in ("threshold", "continuously_connected", "route_bound_snapshots", "fresh_probe_acks")):
        raise Refused("ramp_receipt_incomplete")
    duration = mark["held_seconds"]
    if type(duration) is not int or not 20 <= duration <= 120 or (hold is not None and duration != hold):
        raise Refused("ramp_receipt_hold")
    return mark


def verify_completed_ramp(receipt, target, hold, parking_canary=False):
    if (receipt.get("scenario") != "native_login_ramp" or receipt.get("passed") is not True
            or any(type(receipt.get(key)) is not int or receipt[key] != target
                   for key in ("target", "admitted", "min_concurrent_admitted"))
            or any(type(receipt.get(key)) is not int or receipt[key] != 0
                   for key in ("measured_seconds", "unexpected_disconnects", "admission_failures", "failed_players"))):
        raise Refused("ramp_receipt_incomplete")
    expected = ramp_thresholds(target, parking_canary)
    proofs = receipt.get("native_ramp_marks")
    if not expected or not isinstance(proofs, list) or len(proofs) != len(expected):
        raise Refused("ramp_receipt_marks")
    for mark, threshold in zip(proofs, expected, strict=True):
        checked_ramp_mark(mark, threshold, hold)


def verify_completed_parking(receipt, target, plan):
    paths = plan["parking_paths"]
    expected = {"parking_players_verified": target,
                "newhaven_entry_steps_verified": 5 * target,
                "parking_steps_verified": sum(len(path) + 2 for path in paths),
                "clean_logout_count": target}
    if (len(paths) != target or
            any(type(receipt.get(key)) is not int or receipt[key] != value for key, value in expected.items())):
        raise Refused("parking_final_receipt_incomplete")


def wait_ramp_mark(directory, threshold, hold, deadline, driver):
    path = directory / f"{threshold}.json"
    while time.monotonic() < deadline:
        try:
            with path.open("rb") as handle:
                body = handle.read(4097)
        except FileNotFoundError:
            if driver.poll() is not None:
                raise Refused("ramp_driver_exited_before_gate")
            time.sleep(0.1)
            continue
        if len(body) > 4096:
            raise Refused("ramp_receipt_mark_size")
        return checked_ramp_mark(body_json(body, "ramp_receipt_mark_json"), threshold, hold)
    raise Refused("ramp_gate_deadline")


def warmup_manifest(path, requested):
    with path.open("rb") as handle:
        raw = handle.read(262_145)
    if len(raw) > 262_144:
        raise Refused("warmup_manifest_size")
    data = body_json(raw, "warmup_manifest_json")
    if set(data) != {"bundle_digest", "interval_seconds", "lanes"}:
        raise Refused("warmup_manifest_shape")
    digest, interval, lanes = data["bundle_digest"], data["interval_seconds"], data["lanes"]
    if not isinstance(digest, str) or not re.fullmatch(r"[a-fA-F0-9]{64}", digest):
        raise Refused("warmup_manifest_bundle")
    if type(interval) is not int or not 60 <= interval <= 360 or not isinstance(lanes, list) or len(lanes) != requested:
        raise Refused("warmup_manifest_scope")
    for lane in lanes:
        if not isinstance(lane, list) or len(lane) != 2:
            raise Refused("warmup_manifest_lane")
        for point in lane:
            if (not isinstance(point, list) or len(point) != 3
                    or any(type(value) is not int for value in point)
                    or not 0 <= point[0] <= 0x7fffffff or not 0 <= point[1] <= 0x7fffffff
                    or not 0 <= point[2] <= 15):
                raise Refused("warmup_manifest_lane")
        a, b = lane
        if a[2] != b[2] or abs(a[0] - b[0]) + abs(a[1] - b[1]) != 1:
            raise Refused("warmup_manifest_lane")
    return data


PINNED_NEWHAVEN = "400534beb7fde4cf8ae9593ed2a5e90c4909fc2d701a226247ccbdae623dbf3e"
PINNED_PARK_PLAN = "3db623fb5a7fb6bb260f21786e3ce19c8dbb0d035db2695fdef7701ef5ecf4f2"
NEWHAVEN_LANDING = (32544, 32515)
CARDINAL = {"N": (0, -1), "E": (1, 0), "S": (0, 1), "W": (-1, 0)}


def checked_position(value):
    if (not isinstance(value, (list, tuple)) or len(value) != 2
            or any(type(coord) is not int for coord in value)
            or not 32506 <= value[0] <= 32634 or not 32405 <= value[1] <= 32522):
        raise Refused("park_plan_coordinate")
    return tuple(value)


def move_position(current, direction):
    if direction not in CARDINAL:
        raise Refused("park_plan_direction")
    dx, dy = CARDINAL[direction]
    return checked_position((current[0] + dx, current[1] + dy))


def parse_parking_plan(data, requested):
    if (data.get("schema") != "oteryn-capacity-newhaven-source-candidate/v1"
            or data.get("game_map_source") != "ca4a171c35e4e3715a3048a95e7ea4a5ac605b92"
            or data.get("world_bundle_digest") != PINNED_NEWHAVEN or data.get("floor") != 7):
        raise Refused("park_plan_wrong_bundle")
    # Validate the immutable offline plan's annotation. The driver uses its
    # separately proven EESEE ingress; both reach the same portal and landing.
    if data.get("entry") != {"start": [32534, 32513], "steps": "EEESE",
                              "authored_portal": [32538, 32514], "expected_landing": [32544, 32515]}:
        raise Refused("park_plan_wrong_entry")
    routes = data.get("lanes")
    if not isinstance(routes, list) or not requested <= len(routes) <= 250:
        raise Refused("park_plan_scope")
    paths, lanes, occupied = [], [], set()
    for route in routes[:requested]:
        if not isinstance(route, dict) or set(route) != {"a", "b", "approach", "step"}:
            raise Refused("park_plan_route_shape")
        a, b = map(checked_position, (route["a"], route["b"]))
        walk, step = route["approach"], route["step"]
        if (not isinstance(walk, str) or not 1 <= len(walk) <= 350 or not isinstance(step, str)
                or len(step) != 1 or move_position(a, step) != b
                or a in occupied or b in occupied or NEWHAVEN_LANDING in (a, b)):
            raise Refused("park_plan_lane")
        current, visited, path = NEWHAVEN_LANDING, {NEWHAVEN_LANDING}, []
        for direction in walk:
            current = move_position(current, direction)
            if current in occupied or current in visited:
                raise Refused("park_plan_transit")
            visited.add(current)
            path.append([*current, 7])
        if current != a:
            raise Refused("park_plan_endpoint")
        occupied.update((a, b))
        paths.append(path)
        lanes.append([[*a, 7], [*b, 7]])
    return {"bundle_digest": PINNED_NEWHAVEN, "interval_seconds": 240,
            "lanes": lanes, "parking_paths": paths}


def parking_manifest(path, requested):
    with path.open("rb") as handle:
        raw = handle.read(786_433)
    if len(raw) > 786_432 or hashlib.sha256(raw).hexdigest() != PINNED_PARK_PLAN:
        raise Refused("park_plan_size_or_hash")
    return parse_parking_plan(body_json(raw, "park_plan_json"), requested)


def checked_parked_mark(data, index, walk_steps):
    fixed = {"index": index, "entry_steps": 5, "approach_steps": walk_steps,
             "reciprocal_steps": 2}
    timing = {"elapsed_ms", "remaining_enrollment_ms"}
    if (not isinstance(data, dict) or set(data) != set(fixed) | timing
            or any(type(data.get(k)) is not int or data[k] != expected for k, expected in fixed.items())
            or any(type(data.get(k)) is not int or data[k] <= 0 for k in timing)):
        raise Refused("parked_receipt_mismatch")
    return data


def wait_parked_mark(directory, index, steps, deadline, driver):
    path = directory / f"parked-{index}.json"
    while time.monotonic() < deadline:
        try:
            with path.open("rb") as handle:
                body = handle.read(4097)
        except FileNotFoundError:
            if driver.poll() is not None:
                raise Refused("parking_driver_exited_before_receipt")
            time.sleep(0.1)
            continue
        if len(body) > 4096:
            raise Refused("parked_receipt_size")
        return checked_parked_mark(body_json(body, "parked_receipt_json"), index, steps)
    raise Refused("parking_enrollment_deadline")


def parking_budget_seconds(warmup, requested_pace_ms):
    paths = warmup["parking_paths"]
    # Five entry steps have a separate 700ms floor. Apply the configured
    # approach floor and an ACK/projection allowance to the remaining steps.
    entry_ms = 5 * max(700, requested_pace_ms) + 5 * 150
    approach_ms = sum(len(path) + 2 for path in paths) * max(400, requested_pace_ms + 150)
    return (entry_ms * len(paths) + approach_ms + 999) // 1000 + 12 * len(paths)


def run(args):
    fixture, accounts, client = fixture_inputs(args.work, args.stage)
    ca = args.work / "config/ca.pem"
    begin = time.monotonic()
    abort = Event()
    pacer = IdentityPacer(args.auth_spacing_ms, begin + args.admission_timeout, abort)
    with tempfile.TemporaryDirectory(prefix="capacity-issuer-", dir=args.work) as temp:
        private = Path(temp)
        grants = [private / f"grant-{i}.txt" for i in range(len(accounts))]
        config = private / "driver.json"
        payload = {
            "address": f"127.0.0.1:{fixture[4]}", "server_name": "localhost", "ca_file": str(ca),
            "players": [{"character_id": account["characterId"], "grant_file": str(file)}
                        for account, file in zip(accounts, grants, strict=True)],
            "admission_timeout_seconds": args.admission_timeout,
            "measured_seconds": args.measured_seconds, "step_delay_ms": args.step_delay_ms,
        }
        if args.newhaven_entry_probe:
            payload["newhaven_entry_probe"] = True
        if args.parking_pacing_diagnostics:
            payload["parking_pacing_diagnostics"] = True
        if args.parking is not None:
            payload["warmup"] = args.parking
        elif args.warmup_lanes is not None:
            payload["warmup"] = warmup_manifest(args.warmup_lanes, args.stage)
        progress = private / "ramp"
        if args.native_ramp or args.native_admission_diagnostic:
            progress.mkdir(mode=0o700)
            payload["ramp"] = {"world_id": fixture[2], "channel_id": fixture[3],
                               "hold_seconds": args.ramp_hold_seconds, "progress_directory": str(progress),
                               "parking_canary": args.parking_canary}
        if args.native_admission_diagnostic:
            payload["diagnostic_native_admission"] = True
        private_write(config, json.dumps(payload))
        with (private / "driver.out").open("w+") as output, (private / "driver.err").open("w") as errors:
            driver = subprocess.Popen([str(args.driver.resolve()), "--config", str(config)],
                                      stdout=output, stderr=errors)

            def issue(index):
                if (driver.poll() is not None or abort.is_set()
                        or time.monotonic() - begin >= args.admission_timeout):
                    return "admission_cancelled_or_deadline"
                try:
                    token = grant_for(accounts[index], fixture, ca, client, pacer)
                    private_write(grants[index], token)
                    return "issued"
                except Refused as failure:
                    if not args.native_admission_diagnostic:
                        abort.set()
                    return failure.label
                except (KeyError, TypeError, ValueError, UnicodeError, OSError):
                    if not args.native_admission_diagnostic:
                        abort.set()
                    return "fixture_or_response_invalid"

            def receipt():
                output.seek(0)
                data = body_json(output.read(), "driver_receipt_invalid")
                return safe_receipt(data, args.stage, args.parking_canary)

            try:
                first = 0
                marks = []
                diagnostic_issuance = []
                gates = (ramp_thresholds(args.stage, args.parking_canary)
                         if args.native_ramp else (args.stage,))
                with ThreadPoolExecutor(max_workers=args.auth_workers) as pool:
                    for threshold in gates:
                        if args.parking is None:
                            outcomes = list(pool.map(issue, range(first, threshold)))
                            results = Counter(outcomes)
                            if args.native_admission_diagnostic:
                                diagnostic_issuance.extend(outcomes)
                        else:
                            results = Counter()
                            for index in range(first, threshold):
                                # Reserve and exchange only one real grant, then wait for its
                                # authoritative park receipt before enrolling the next account.
                                outcome = issue(index)
                                results[outcome] += 1
                                if outcome != "issued":
                                    break
                                mark = wait_parked_mark(progress, index, len(args.parking["parking_paths"][index]),
                                                        begin + args.admission_timeout, driver)
                                print(json.dumps({"parking_progress": mark}), file=sys.stderr, flush=True)
                        if (not args.native_admission_diagnostic
                                and results.get("issued", 0) != threshold - first):
                            print(json.dumps({"stage": threshold, "issuance": dict(results)}), file=sys.stderr)
                            raise Refused("ramp_or_stage_issuance_incomplete")
                        if args.native_ramp:
                            mark = wait_ramp_mark(progress, threshold, args.ramp_hold_seconds,
                                                  begin + args.admission_timeout, driver)
                            marks.append(mark)
                            print(json.dumps({"native_ramp_milestone": mark}), file=sys.stderr, flush=True)
                        first = threshold
                # The cohort proof is complete before staggered normal Logout.
                tail = 130 if args.parking is not None else (20 if args.native_ramp else args.measured_seconds + 20)
                code = driver.wait(timeout=max(5.0, args.admission_timeout + tail
                                               - (time.monotonic() - begin)))
                report = receipt()
                if args.native_admission_diagnostic:
                    if (code != 1 or report.get("scenario") != "native_admission_diagnostic"
                            or len(diagnostic_issuance) != args.stage
                            or len(report.get("diagnostic_players", [])) != args.stage):
                        raise Refused("diagnostic_receipt_incomplete")
                    for row, issuance in zip(report["diagnostic_players"], diagnostic_issuance):
                        row["issuance"] = {
                            "issued": "issued",
                            "admission_cancelled_or_deadline": "cancelled_or_deadline",
                            "identity_budget_cancelled_or_deadline": "cancelled_or_deadline",
                        }.get(issuance, "refused")
                    print(json.dumps(report))
                    return 0
                if code == 0:
                    if args.newhaven_entry_probe:
                        verify_newhaven_entry_probe(report)
                    elif args.native_ramp:
                        verify_completed_ramp(report, args.stage, args.ramp_hold_seconds, args.parking_canary)
                        if report["native_ramp_marks"] != marks:
                            raise Refused("ramp_receipt_progress_mismatch")
                        if args.parking is not None:
                            verify_completed_parking(report, args.stage, args.parking)
                    else:
                        verify_completed_stage(report, args.stage, args.measured_seconds)
                if args.newhaven_entry_probe or args.parking is not None:
                    # Provenance is separate from this run's measured counters/status.
                    report["newhaven_entry_route"] = {
                        "steps": "EESEE", "minimum_step_wait_ms": max(700, args.step_delay_ms),
                        "stock_single_player_reference_run": 50695670854,
                    }
                print(json.dumps(report))
                return code if code >= 0 else 1
            except Refused:
                if driver.poll() is not None:
                    try:
                        report = receipt()
                    except Refused:
                        pass
                    else:
                        print(json.dumps(report))
                if args.native_ramp and driver.poll() is None:
                    print(json.dumps({"scenario": "native_login_ramp", "target": args.stage,
                                      "passed": False, "native_ramp_marks": marks}))
                raise
            finally:
                if driver.poll() is None:
                    driver.terminate()
                    try:
                        driver.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        driver.kill()
                        driver.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--stage", type=int, choices=STAGES, required=True)
    parser.add_argument("--warmup-lanes", type=Path, help=(
        "Optional pinned manifest of already verified reciprocal edges, one per local fixture player."
    ))
    parser.add_argument("--park-plan", type=Path, help=(
        "Pinned Newhaven route/parking manifest. Exactly one admitted actor is in transit at a time."
    ))
    parser.add_argument("--native-admission-diagnostic", action="store_true", help=(
        "CI-only ten-attempt attribution without a ramp, measurement, or qualification."
    ))
    parser.add_argument("--native-ramp", action="store_true", help=(
        "Prove live World/Channel admissions at exact 10/20/50/100/250 gates; do not score movement."
    ))
    parser.add_argument("--parking-canary", action="store_true", help=(
        "Opt into one or two real serial Newhaven parks with exact 1 then 2 live gates; requires pinned park plan."
    ))
    parser.add_argument("--newhaven-entry-probe", action="store_true", help=(
        "Run the five ordinary native entry steps for one account; no movement or ramp score."
    ))
    parser.add_argument("--ramp-hold-seconds", type=int, default=30)
    parser.add_argument("--auth-workers", type=int, choices=range(1, 17), default=4)
    parser.add_argument("--admission-timeout", type=int)
    parser.add_argument("--auth-spacing-ms", type=int, default=3300)
    parser.add_argument("--measured-seconds", type=int, default=120)
    parser.add_argument("--step-delay-ms", type=int, default=250)
    parser.add_argument("--parking-pacing-diagnostics", action="store_true")
    args = parser.parse_args()
    if args.native_admission_diagnostic and (
        os.environ.get("GITHUB_ACTIONS") != "true" or args.stage != 10
        or args.native_ramp or args.parking_canary or args.newhaven_entry_probe
        or args.warmup_lanes is not None or args.park_plan is not None
        or args.auth_workers != 1 or args.auth_spacing_ms != 3300
    ):
        parser.error("native admission diagnostic is restricted to the stock CI ten-attempt fixture")
    if args.newhaven_entry_probe and (args.stage != 1 or args.native_ramp or args.warmup_lanes or args.park_plan):
        parser.error("Newhaven preflight is exclusive to stage 1")
    if (args.warmup_lanes is not None or args.park_plan is not None) and not args.native_ramp:
        parser.error("position plans are supported only in native login ramp")
    if args.warmup_lanes is not None and args.park_plan is not None:
        parser.error("choose either a park plan or an externally preverified lane manifest")
    if args.parking_pacing_diagnostics and not args.parking_canary:
        parser.error("parking pacing diagnostics require the isolated parking canary")
    if args.parking_canary:
        if not (args.native_ramp and args.stage in (1, 2) and args.park_plan is not None
                and args.warmup_lanes is None and not args.newhaven_entry_probe):
            parser.error("parking canary requires native ramp, pinned park plan, and stage 1 or 2")
    elif args.stage == 2 or (args.native_ramp and args.stage not in RAMP_THRESHOLDS):
        parser.error("stage 2 is exclusive to the parking canary; native ramp requires an approved threshold")
    if args.native_ramp and (not 20 <= args.ramp_hold_seconds <= 120
                             or (args.stage >= 100 and args.park_plan is None)):
        parser.error("native ramp requires a supported hold and ordered parking routes for 100/250")
    try:
        args.parking = parking_manifest(args.park_plan, args.stage) if args.park_plan is not None else None
    except (Refused, OSError):
        parser.error("invalid pinned Newhaven parking plan")
    extra_boot = parking_budget_seconds(args.parking, args.step_delay_ms) if args.parking is not None else 0
    hold_budget = (len(ramp_thresholds(args.stage, args.parking_canary)) * (args.ramp_hold_seconds + 3)
                   if args.native_ramp else 0)
    if args.admission_timeout is None:
        args.admission_timeout = args.stage * 14 + 150 + hold_budget + extra_boot
    pacing_floor = (4 * args.stage - 1) * args.auth_spacing_ms / 1000 + hold_budget + extra_boot
    if args.admission_timeout < pacing_floor + 15:
        parser.error("admission deadline cannot fit paced identity requests and login completion")
    if not (10 <= args.admission_timeout <= 21600 and 10 <= args.measured_seconds <= 600
            and 100 <= args.step_delay_ms <= 5000 and 3300 <= args.auth_spacing_ms <= 30000):
        parser.error("test timing outside supported limits")
    try:
        return run(args)
    except Refused as error:
        print(f"capacity: {error.label}", file=sys.stderr)
    except (OSError, KeyError, TypeError, ValueError, subprocess.TimeoutExpired):
        print("capacity: fixture, driver or timeout failure", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())

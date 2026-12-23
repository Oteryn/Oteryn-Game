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
from threading import Barrier, BrokenBarrierError, Event, Lock, Thread
import time
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qs, urlencode, urljoin, urlsplit
from urllib.request import (HTTPCookieProcessor, HTTPRedirectHandler, HTTPSHandler,
                            ProxyHandler, Request, build_opener)
import uuid

STAGES = (1, 10, 20, 50, 100, 200, 250, 500, 750, 1000, 1250, 1500)
MAX_BODY = 262144
GAME_ALPN = "oteryn-game/1"
START_MODES = ("ramp", "burst-full", "burst-game")
# The goal: this share of all requested players in game within this time of the burst start.
TARGET_SHARE_PERCENT = 95
TARGET_MS = 3000.0
# Above this the generator, not the server, may have shaped the result.
MAX_GENERATOR_MS = 100.0
# Time since boot may move this much against the monotonic clock of either process.
MAX_CLOCK_STEP_MS = 5.0
MAX_GRANT_AGE_S = 20.0
# An access token has to outlive the start of the burst by this much.
TOKEN_MARGIN_S = 30.0
DRIVER_READY_S = 30.0
# Time a burst gets to finish. Misses are counted against TARGET_MS, not against this.
BURST_WINDOW_S = 90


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


class HostClock:
    """Time since boot, as the driver reads it. A virtual machine's wall clock can jump inside a run."""

    def __init__(self):
        self.offset = time.clock_gettime(time.CLOCK_BOOTTIME) - time.monotonic()

    def boot_ms(self, monotonic):
        return (self.offset + monotonic) * 1000

    def step_ms(self):
        return abs(time.clock_gettime(time.CLOCK_BOOTTIME) - time.monotonic() - self.offset) * 1000


class LagProbe:
    """Lateness of a 5 ms wake-up of this process while a burst runs."""

    def __init__(self):
        self.stop = Event()
        self.late = []
        self.thread = Thread(target=self.watch, daemon=True)

    def watch(self):
        while not self.stop.is_set():
            due = time.monotonic() + 0.005
            time.sleep(0.005)
            now = time.monotonic()
            self.late.append((now, (now - due) * 1000))

    def worst_ms(self, begin, end):
        """The largest lateness that overlaps the logins; the movement phase after them is not judged."""
        return max((late for now, late in self.late if begin <= now and now - late / 1000 <= end),
                   default=0.0)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.thread.join()


class Session:
    def __init__(self, ca_file, pacer, source=None):
        self.pacer = pacer
        self.source = source
        tls = ssl.create_default_context(cafile=str(ca_file))
        self.opener = build_opener(ProxyHandler({}), NoRedirect(), HTTPCookieProcessor(CookieJar()),
                                   HTTPSHandler(context=tls))

    def call(self, step, base, path, *, data=None, json_data=None, bearer=None, expected=(200,)):
        if self.pacer is not None and step in {"sign_in", "authorize", "approve", "exchange"}:
            self.pacer.wait()
        headers = {"Accept": "*/*"}
        if self.source is not None:
            headers["X-Forwarded-For"] = self.source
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
    session, access, _ = signed_in(account, fixture, ca, client_id, pacer)
    return issue_grant(session, access, account, fixture)


def player_source(index):
    """One address per simulated player, from the range reserved for benchmarks (RFC 2544)."""
    return f"198.18.{index // 250}.{index % 250 + 1}"


def signed_in(account, fixture, ca, client_id, pacer, source=None):
    """Sign in and read the roster. Returns the session, the access token and its lifetime."""
    portal, _, world, _, _ = fixture
    session = Session(ca, pacer, source)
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
    token = body_json(token_response, "token_json")
    access, lifetime = token.get("access_token"), token.get("expires_in")
    if not isinstance(access, str) or not re.fullmatch(r"[!-~]{1,8192}", access):
        raise Refused("token_value")
    if type(lifetime) is not int or not 1 <= lifetime <= 86400:
        raise Refused("token_lifetime")
    expires = time.monotonic() + lifetime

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
    return session, access, (lifetime, expires)


def issue_grant(session, access, account, fixture):
    portal, gateway, world, channel, game_port = fixture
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


def safe_receipt(data, requested):
    scalars = {"target", "measured_seconds", "min_concurrent_admitted", "unexpected_disconnects",
               "admitted", "planned_seconds", "command_attempts", "rejected_steps", "join_failures",
               "scheduler_lag_max_ms", "admission_failures", "failed_players",
               "burst_scheduler_lag_max_ms", "clock_step_ms"}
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
        for player in players:
            if not isinstance(player, dict):
                raise Refused("driver_player_shape")
            reason = player.get("failure")
            if reason is None:
                continue
            allowed = {"grant_deadline", "malformed_grant_file", "grant_file_unreadable",
                       "admission_failed", "admission_deadline", "stage_not_started",
                       "unexpected_disconnect", "step_transport_or_protocol_error",
                       "step_reply_timeout", "liveness_error", "task_aborted",
                       "game_connect_timeout", "game_connect_io", "game_tls", "game_tls_server_name",
                       "game_alpn", "game_wire_refusal", "game_premium_required", "game_snapshot_timeout",
                       "game_admit_timeout", "game_snapshot_io", "game_admit_io", "game_unexpected_entry_frame",
                       "game_snapshot_invalid", "game_admit_protocol", "game_bootstrap_join_unavailable",
                       "burst_not_started", "pre_measurement_disconnect",
                       "pre_measurement_liveness_error"}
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
        result["player_failure_counts"] = dict(failures)
        result["native_wire_refusal_counts"] = dict(wire_codes)
        result["native_accepted_before_failure"] = accepted_before_failure
        result["native_entry_frame_counts"] = dict(observed_frames)
        result["native_expected_entry_frame_counts"] = dict(expected_frames)
        result["native_entry_frame_phase_counts"] = dict(frame_phases)
    if result["target"] != requested:
        raise Refused("driver_receipt_target")
    return result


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


def percentiles(values):
    """Nearest-rank percentiles; an empty phase stays empty instead of becoming zero."""
    ordered = sorted(values)
    if not ordered:
        return {"count": 0}
    def rank(percent):
        return round(ordered[max(1, math.ceil(percent * len(ordered) / 100)) - 1], 3)
    return {"count": len(ordered), "p50": rank(50), "p95": rank(95), "p99": rank(99),
            "max": round(ordered[-1], 3)}


def instants(data, requested):
    """The per-player instants of a driver report by player index, checked before any use."""
    players = data.get("players")
    if not isinstance(players, list) or len(players) > requested:
        raise Refused("driver_players_shape")
    result = {}
    for player in players:
        index = player.get("index") if isinstance(player, dict) else None
        if type(index) is not int or not 0 <= index < requested or index in result:
            raise Refused("driver_player_index")
        row = {"failure": player.get("failure")}
        for key in ("grant_ready_boot_ms", "connect_boot_ms", "in_game_boot_ms"):
            value = player.get(key)
            if value is not None and (type(value) not in (int, float) or not math.isfinite(value)
                                      or value <= 0):
                raise Refused("driver_player_instant")
            row[key] = value
        result[index] = row
    return result


def burst_receipt(mode, data, requested, start_ms, starts_ms, lags_ms, steps_ms):
    """Judge one burst. A player without an arrival is a miss, never missing data."""
    players = instants(data, requested)
    connects = [row["connect_boot_ms"] for row in players.values()
                if row["connect_boot_ms"] is not None]
    if mode == "burst-game":
        # The driver releases this cohort, so the burst starts with its first connect.
        starts_ms = connects
        start_ms = min(connects, default=start_ms)
    totals, ready, game = [], [], []
    for row in players.values():
        if row["grant_ready_boot_ms"] is not None and mode == "burst-full":
            ready.append(row["grant_ready_boot_ms"] - start_ms)
        if row["in_game_boot_ms"] is None or row["connect_boot_ms"] is None:
            continue
        game.append(row["in_game_boot_ms"] - row["connect_boot_ms"])
        totals.append(row["in_game_boot_ms"] - start_ms)
    disconnects = sum(row["failure"] in ("unexpected_disconnect", "pre_measurement_disconnect")
                      for row in players.values())
    spread = max(starts_ms) - min(starts_ms) if len(starts_ms) == requested else None
    lag = max(lags_ms)
    within = sum(total <= TARGET_MS for total in totals)
    refused = requested - len(totals)
    # Integers only: 189 of 200 is a miss, 190 is not.
    met = within * 100 >= requested * TARGET_SHARE_PERCENT and refused == 0 and disconnects == 0
    # A negative time or a stepped clock means that the two processes cannot be compared.
    comparable = max(steps_ms) <= MAX_CLOCK_STEP_MS and min(totals + ready + game, default=0) >= -1
    valid = (comparable and lag <= MAX_GENERATOR_MS
             and (spread is None or spread <= MAX_GENERATOR_MS))
    # A cohort that did not start as a whole is invalid too, unless a failure explains it.
    if spread is None and not refused:
        valid = False
    return {
        "start_mode": mode, "requested": requested, "in_game": len(totals),
        "in_game_within_target": within, "not_admitted": refused, "disconnects": disconnects,
        "target_ms": TARGET_MS, "target_share_percent": TARGET_SHARE_PERCENT,
        "start_spread_ms": None if spread is None else round(spread, 3),
        "generator_lag_max_ms": round(lag, 3),
        "burst_to_grant_ready_ms": percentiles(ready),
        "connect_to_in_game_ms": percentiles(game),
        "burst_to_in_game_ms": percentiles(totals),
        "per_player_burst_to_in_game_ms": [
            None if (row := players.get(i)) is None or row["in_game_boot_ms"] is None
            else round(row["in_game_boot_ms"] - start_ms, 3) for i in range(requested)],
        "verdict": "invalid_generator" if not valid else "target_met" if met else "target_missed",
    }


def check_token_lifetimes(prepared, now):
    """No player may enter a burst with a token that is about to run out."""
    if any(expires - now < TOKEN_MARGIN_S for _, _, (_, expires) in prepared):
        raise Refused("access_token_expired_before_burst")


def check_grant_ages(issued, now):
    if any(now - at > MAX_GRANT_AGE_S for at in issued):
        raise Refused("grant_too_old_for_burst")


def release_together(count, work, abort):
    """Run work(index) on one thread per player, all let go by one barrier.

    Returns the instant of the release, the start of each player and the results. Nobody starts
    before the last player waits at the barrier.
    """
    released = []
    barrier = Barrier(count, action=lambda: released.append(time.monotonic()))
    starts = [None] * count

    def player(index):
        try:
            barrier.wait(timeout=30)
        except BrokenBarrierError:
            abort.set()
            return "barrier_broken"
        starts[index] = time.monotonic()
        try:
            return work(index)
        except Refused as failure:
            return failure.label
        except (KeyError, TypeError, ValueError, UnicodeError, OSError):
            return "fixture_or_response_invalid"

    with ThreadPoolExecutor(max_workers=count) as pool:
        results = list(pool.map(player, range(count)))
    if not released or any(start is None for start in starts):
        raise Refused("barrier_broken")
    return released[0], starts, results


def prepare_players(accounts, fixture, ca, client, args, deadline):
    """Sign in everybody before a burst. The first failure stops the run."""
    abort = Event()
    pacer = None if args.source_per_player else IdentityPacer(args.auth_spacing_ms, deadline, abort)

    def prepare(index):
        if abort.is_set() or time.monotonic() >= deadline:
            return "preparation_cancelled_or_deadline"
        try:
            return signed_in(accounts[index], fixture, ca, client, pacer,
                             player_source(index) if args.source_per_player else None)
        except Refused as failure:
            abort.set()
            return failure.label
        except (KeyError, TypeError, ValueError, UnicodeError, OSError):
            abort.set()
            return "fixture_or_response_invalid"

    with ThreadPoolExecutor(max_workers=args.auth_workers) as pool:
        prepared = list(pool.map(prepare, range(len(accounts))))
    failures = Counter(row for row in prepared if isinstance(row, str))
    if failures:
        print(json.dumps({"stage": args.stage, "preparation": dict(failures)}), file=sys.stderr)
        raise Refused("preparation_failed")
    return prepared


def stop_driver(driver):
    if driver.poll() is None:
        driver.terminate()
        try:
            driver.wait(timeout=5)
        except subprocess.TimeoutExpired:
            driver.kill()
            driver.wait()


def run_burst(args):
    if args.stage > args.platform_admission_budget:
        # Platform would refuse the rest within the minute, whatever Game does.
        raise Refused("platform_admission_budget_below_players")
    fixture, accounts, client = fixture_inputs(args.work, args.stage)
    ca = args.work / "config/ca.pem"
    prepared = prepare_players(accounts, fixture, ca, client, args,
                               time.monotonic() + args.admission_timeout)
    lifetime = min(seconds for _, _, (seconds, _) in prepared)
    abort = Event()
    with tempfile.TemporaryDirectory(prefix="capacity-issuer-", dir=args.work) as temp:
        private = Path(temp)
        grants = [private / f"grant-{i}.txt" for i in range(len(accounts))]
        config, ready, start = private / "driver.json", private / "ready", private / "start"
        settings = {
            "address": f"127.0.0.1:{fixture[4]}", "server_name": "localhost", "ca_file": str(ca),
            "players": [{"character_id": account["characterId"], "grant_file": str(file)}
                        for account, file in zip(accounts, grants, strict=True)],
            "admission_timeout_seconds": BURST_WINDOW_S + int(DRIVER_READY_S),
            "measured_seconds": args.measured_seconds, "step_delay_ms": args.step_delay_ms,
            "start_mode": args.start_mode, "ready_file": str(ready),
        }
        if args.start_mode == "burst-game":
            settings["start_file"] = str(start)
        private_write(config, json.dumps(settings))
        with (private / "driver.out").open("w+") as output, (private / "driver.err").open("w") as errors:
            driver = subprocess.Popen([str(args.driver.resolve()), "--config", str(config)],
                                      stdout=output, stderr=errors)
            try:
                until = time.monotonic() + DRIVER_READY_S
                while not ready.exists():
                    if driver.poll() is not None or time.monotonic() >= until:
                        raise Refused("driver_not_ready")
                    time.sleep(0.01)
                check_token_lifetimes(prepared, time.monotonic())
                clock = HostClock()
                issued = [None] * len(accounts)

                def enter(index):
                    session, access, _ = prepared[index]
                    token = issue_grant(session, access, accounts[index], fixture)
                    issued[index] = time.monotonic()
                    private_write(grants[index], token)
                    return "issued"

                with LagProbe() as probe:
                    released, starts, results = release_together(len(accounts), enter, abort)
                    issuance = Counter(results)
                    whole = issuance.get("issued", 0) == len(accounts)
                    if args.start_mode == "burst-game":
                        if not whole:
                            print(json.dumps({"stage": args.stage, "issuance": dict(issuance)}),
                                  file=sys.stderr)
                            raise Refused("grant_missing_before_burst")
                        check_grant_ages(issued, time.monotonic())
                        private_write(start, "")
                    for index, result in enumerate(results):
                        if result != "issued":
                            # The driver ends this player at once instead of at its deadline.
                            private_write(grants[index], "")
                    code = driver.wait(timeout=BURST_WINDOW_S + DRIVER_READY_S
                                       + args.measured_seconds + 20)
                output.seek(0)
                data = body_json(output.read(), "driver_receipt_invalid")
                receipt = safe_receipt(data, args.stage)
                arrivals = [row["in_game_boot_ms"] / 1000 - clock.offset
                            for row in instants(data, args.stage).values()
                            if row["in_game_boot_ms"] is not None]
                receipt["burst"] = burst_receipt(
                    args.start_mode, data, args.stage, clock.boot_ms(released),
                    [clock.boot_ms(value) for value in starts],
                    [probe.worst_ms(released, max(arrivals, default=math.inf)),
                     receipt.get("burst_scheduler_lag_max_ms", math.inf)],
                    [clock.step_ms(), receipt.get("clock_step_ms", math.inf)])
                receipt["burst"]["issuance"] = dict(issuance)
                receipt["burst"]["access_token_expires_in_s"] = lifetime
                receipt["burst"]["platform_admission_budget_per_minute"] = args.platform_admission_budget
                print(json.dumps(receipt))
                if code == 0:
                    verify_completed_stage(receipt, args.stage, args.measured_seconds)
                return 0 if code == 0 and receipt["burst"]["verdict"] == "target_met" else 1
            finally:
                stop_driver(driver)


def run(args):
    if args.start_mode != "ramp":
        return run_burst(args)
    fixture, accounts, client = fixture_inputs(args.work, args.stage)
    ca = args.work / "config/ca.pem"
    begin = time.monotonic()
    abort = Event()
    pacer = IdentityPacer(args.auth_spacing_ms, begin + args.admission_timeout, abort)
    with tempfile.TemporaryDirectory(prefix="capacity-issuer-", dir=args.work) as temp:
        private = Path(temp)
        grants = [private / f"grant-{i}.txt" for i in range(len(accounts))]
        config = private / "driver.json"
        private_write(config, json.dumps({
            "address": f"127.0.0.1:{fixture[4]}", "server_name": "localhost", "ca_file": str(ca),
            "players": [{"character_id": account["characterId"], "grant_file": str(file)}
                        for account, file in zip(accounts, grants, strict=True)],
            "admission_timeout_seconds": args.admission_timeout,
            "measured_seconds": args.measured_seconds, "step_delay_ms": args.step_delay_ms,
        }))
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
                    abort.set()
                    return failure.label
                except (KeyError, TypeError, ValueError, UnicodeError, OSError):
                    abort.set()
                    return "fixture_or_response_invalid"

            try:
                with ThreadPoolExecutor(max_workers=args.auth_workers) as pool:
                    results = Counter(pool.map(issue, range(len(accounts))))
                if results.get("issued", 0) != len(accounts):
                    print(json.dumps({"stage": args.stage, "issuance": dict(results)}), file=sys.stderr)
                    return 1
                code = driver.wait(timeout=max(5.0, args.admission_timeout + args.measured_seconds + 20
                                               - (time.monotonic() - begin)))
                output.seek(0)
                data = body_json(output.read(), "driver_receipt_invalid")
                receipt = safe_receipt(data, args.stage)
                if code == 0:
                    verify_completed_stage(receipt, args.stage, args.measured_seconds)
                print(json.dumps(receipt))
                return code if code >= 0 else 1
            finally:
                stop_driver(driver)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--stage", type=int, choices=STAGES, required=True)
    parser.add_argument("--auth-workers", type=int, choices=range(1, 17), default=4)
    parser.add_argument("--admission-timeout", type=int)
    parser.add_argument("--auth-spacing-ms", type=int, default=3300)
    parser.add_argument("--measured-seconds", type=int, default=120)
    parser.add_argument("--step-delay-ms", type=int, default=250)
    parser.add_argument("--start-mode", choices=START_MODES, default="ramp")
    parser.add_argument("--source-per-player", action="store_true",
                        help="one X-Forwarded-For address per player and no sign-in pacing; bursts "
                             "on a disposable stack that trusts this proxy only")
    parser.add_argument("--platform-admission-budget", type=int, default=120,
                        help="Platform admissions per minute for all players, as the stack runs it")
    args = parser.parse_args()
    if args.start_mode == "ramp" and args.source_per_player:
        parser.error("--source-per-player is for the burst modes")
    if not 1 <= args.platform_admission_budget <= 600:
        parser.error("Platform admission budget outside its supported range")
    if args.admission_timeout is None:
        args.admission_timeout = args.stage * 14 + 150
    pacing_floor = (4 * args.stage - 1) * args.auth_spacing_ms / 1000
    if not args.source_per_player and args.admission_timeout < pacing_floor + 15:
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

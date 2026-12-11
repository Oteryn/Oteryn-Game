"""Disrupt only the disposable Game PostgreSQL started by the full-stack harness."""

from ipaddress import IPv4Address
import json
import os
import re
import shlex
import signal
import socket
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from itertools import pairwise
from pathlib import Path
from threading import Event
from time import monotonic, sleep

# serve.rs CONTROL_DEADLINE includes reading the request and writing the reply.
# The extra second covers the local container exec boundary only.
CONTROL_SECONDS = 30
CONTROL_WATCHDOG = CONTROL_SECONDS + 1
# db.rs ROOT_RECOVERY_WINDOW (5s) plus serve.rs MAINTENANCE_POLL (1s). Allow six
# maintenance windows for contention, a verified read, sign-in and a fresh write.
ROOT_SECONDS = 5
MAINTENANCE_SECONDS = 1
RECOVERY_SECONDS = 6 * (ROOT_SECONDS + MAINTENANCE_SECONDS)
STORM_ROUNDS = 5
# Two serial requests on the single control listener, each with its own deadline.
HALF_OPEN_SECONDS = 2 * CONTROL_WATCHDOG + 2
DROP_CLEANUP_SECONDS = 4
ANCHOR = "01934f10-7c04-7001-805b-3b1122334401"  # game_node_start bootstrap
OUTAGE = (
    "01934f10-7c04-702a-805b-3b1122334401",
    "01934f10-7c04-702a-805b-3b1122334402",
)
WRITE = "01934f10-7c04-702a-805b-3b1122334403"
ROLES = "datname = current_database() AND backend_type = 'client backend' AND usename IN ('fse_runtime', 'fse_control')"
ACTIVITY_SQL = f"""
SELECT usename, coalesce(state, ''), coalesce(wait_event_type, ''), coalesce(wait_event, '')
FROM pg_stat_activity WHERE {ROLES}
ORDER BY usename, pid
"""
KILL_SQL = f"""
WITH victims AS MATERIALIZED (
  SELECT pg_terminate_backend(pid, 500) AS terminated
  FROM pg_stat_activity WHERE {ROLES}
)
SELECT count(*), count(*) FILTER (WHERE terminated) FROM victims
"""
DEADLINE_MARKER = "event=character_bootstrap result=unavailable reason=deadline"
PRESSURE = re.compile(
    r"event=(?:holder_wait|holder_checkout_failed|character_bootstrap_failure)\b|"
    r"event=character_bootstrap result=unavailable\b|DURABILITY_HOLDER_STUCK\b"
)


class Failure(Exception):
    """A fixed, credential-free diagnostic."""


def require(condition, reason):
    if not condition:
        raise Failure(reason)


def remaining(deadline):
    seconds = deadline - monotonic()
    require(seconds > 0, "deadline exceeded")
    return seconds


def run(command, limit, reason, *, sql=None):
    try:
        result = subprocess.run(
            command,
            input=sql,
            capture_output=True,
            text=True,
            timeout=limit,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        raise Failure(f"{reason} did not complete within its bound") from None
    require(result.returncode == 0, f"{reason} failed")
    return result.stdout.strip()


def container_id(value):
    require(re.fullmatch(r"[0-9a-f]{64}", value), "expected an exact Compose container ID")
    return value


def compose_service(container, service):
    project = os.environ.get("COMPOSE_PROJECT_NAME", "")
    require(re.fullmatch(r"[a-z0-9][a-z0-9_-]*", project), "invalid Compose project")
    identity = run(
        ["docker", "inspect", "-f",
         '{{index .Config.Labels "com.docker.compose.project"}}/{{index .Config.Labels "com.docker.compose.service"}}',
         container_id(container)],
        3,
        "Compose container identification",
    )
    require(identity == f"{project}/{service}", f"container is not this Compose project's {service}")
    return container


def drop_tag(container):
    return f"{container_id(container)}-pg-chaos-s3"


def firewall_command(toolbox):
    return ["docker", "exec", container_id(toolbox), "iptables", "-w", "2", "-t", "raw"]


def remove_drop_rules(container, toolbox):
    """Remove and verify this run's rules in the private Game network namespace."""
    tag = drop_tag(container)
    command = firewall_command(toolbox)
    deadline = monotonic() + DROP_CLEANUP_SECONDS

    def firewall(*args):
        return subprocess.run(
            [*command, *args],
            capture_output=True,
            text=True,
            timeout=min(1, remaining(deadline)),
            check=False,
        )

    while monotonic() < deadline:
        try:
            listing = firewall("-S", "OUTPUT")
            require(listing.returncode == 0, "could not list raw OUTPUT rules")
            rules = []
            for line in listing.stdout.splitlines():
                if line.startswith("-A OUTPUT ") and tag in line:
                    tokens = shlex.split(line)
                    if ("--comment", tag) in pairwise(tokens):
                        rules.append(tokens[1:])
            if not rules:
                return
            checked_absent = True
            for rule in rules:
                try:
                    firewall("-D", *rule)
                    if firewall("-C", *rule).returncode != 1:
                        checked_absent = False
                except (Failure, OSError, subprocess.TimeoutExpired):
                    checked_absent = False
            # Re-list even after -C exits 1. An iptables command error can also
            # return 1, and a failed read is never evidence of absence.
            if checked_absent:
                continue
        except (Failure, OSError, subprocess.TimeoutExpired):
            pass
        sleep(max(0, min(0.1, deadline - monotonic())))
    raise Failure("could not verify removal of S3 packet DROP rules")


def socket_reply(path, operation):
    """Mirror game-ops control_request without its independent operator PG pool."""
    require(re.fullmatch(r"[0-9a-f-]{36}", operation), "invalid probe operation")
    deadline = monotonic() + CONTROL_WATCHDOG
    data = bytearray()
    with socket.socket(socket.AF_UNIX) as stream:
        stream.settimeout(remaining(deadline))
        stream.connect(path)
        stream.settimeout(remaining(deadline))
        stream.sendall((operation + "\n").encode("ascii"))
        stream.shutdown(socket.SHUT_WR)
        while len(data) <= 64:
            stream.settimeout(remaining(deadline))
            chunk = stream.recv(65 - len(data))
            if not chunk:
                break
            data.extend(chunk)
    answers = {b"committed\n": "committed", b"unavailable\n": "unavailable", b"": "eof"}
    require(bytes(data) in answers, "unexpected node control reply")
    return answers[bytes(data)]


def poll(deadline, condition):
    while True:
        remaining(deadline)
        value = condition()
        remaining(deadline)
        if value:
            return value
        sleep(min(0.2, remaining(deadline)))


class Stack:
    def __init__(self, container, log, work, portal, toolbox, pg_ip, origin_port):
        self.container = compose_service(container, "game-pg")
        self.portal = compose_service(portal, "portal")
        self.toolbox = compose_service(toolbox, "chaos-tools")
        self.log, self.work = Path(log), Path(work)
        self.drop_tag = drop_tag(container)
        require(origin_port.isdecimal() and 1024 <= int(origin_port) <= 65535, "invalid Portal port")
        # Game and the toolbox share edge's network namespace. Match Game's
        # shipping UID and the Game database endpoint on this Compose network.
        self.drop_rule = [
            "OUTPUT",
            "-d",
            f"{IPv4Address(pg_ip)}/32",
            "-p",
            "tcp",
            "--dport",
            "5432",
            "-m",
            "owner",
            "--uid-owner",
            "1001",
            "-m",
            "comment",
            "--comment",
            self.drop_tag,
            "-j",
            "DROP",
        ]
        identity = json.loads((self.work / "identity.json").read_text())
        self.account, self.writer = identity["accounts"][:2]
        self.intent_names = {}
        report = json.loads((self.work / "portal-report.json").read_text())
        self.world = report["seed"]["route"]["worldId"]
        self.origin = json.loads((self.work / "portal-extra.json").read_text())[
            "OTERYN_PUBLIC_ORIGIN"
        ]
        require(self.origin == f"https://localhost:{origin_port}", "unexpected browser origin")

    def sql(self, query, limit=3):
        return run(
            [
                "docker",
                "exec",
                "-i",
                self.container,
                "psql",
                "-XqAt",
                "-v",
                "ON_ERROR_STOP=1",
                "-U",
                "game_admin",
                "-d",
                "oteryn_node_boot",
            ],
            limit,
            "Game PG observation",
            sql=query,
        )

    def ready(self, deadline):
        def accepting():
            result = subprocess.run(
                [
                    "docker",
                    "exec",
                    self.container,
                    "pg_isready",
                    "-q",
                    "-h",
                    "127.0.0.1",
                    "-U",
                    "game_admin",
                    "-d",
                    "oteryn_node_boot",
                ],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=min(2, remaining(deadline)),
                check=False,
            )
            return result.returncode == 0

        poll(deadline, accepting)

    def receipt(self, operation, account, deadline):
        require(
            all(
                re.fullmatch(r"[0-9a-f-]{36}", value)
                for value in (operation, account, self.world)
            ),
            "invalid fixture identifier",
        )
        result = self.sql(
            f"""
            SELECT count(*), count(*) FILTER (
                WHERE c.account_id = '{account}' AND c.world_id = '{self.world}'
            )
            FROM game_character_operation_receipts r
            LEFT JOIN game_character_roots c USING (character_id, account_id, world_id)
            WHERE r.operation_id = '{operation}'
            """,
            min(3, remaining(deadline)),
        )
        total, bound = map(int, result.split("|"))
        require(total == bound, "Game receipt has the wrong character scope")
        return total

    def assert_character_state(self, account, expected, deadline):
        """Read the whole account independently of whether each root has a receipt."""
        require(re.fullmatch(r"[0-9a-f-]{36}", account), "invalid fixture account")
        state = json.loads(
            self.sql(
                f"""
                SELECT json_build_object(
                    'roots', ARRAY(
                        SELECT json_build_array(character_id, world_id, name, lifecycle)
                        FROM game_character_roots WHERE account_id = '{account}'
                    ),
                    'receipts', ARRAY(
                        SELECT json_build_array(operation_id, character_id, event_id, transaction_id)
                        FROM game_character_operation_receipts WHERE account_id = '{account}'
                    )
                )
                """,
                min(3, remaining(deadline)),
            )
        )
        receipts = {op: tuple(outcome) for op, *outcome in state["receipts"]}
        require(
            len(state["receipts"]) == len(expected)
            and receipts.keys() == expected.keys(),
            "unexpected Game character operation receipts",
        )
        roots = sorted(
            [receipts[op][0], self.world, name, 1] for op, name in expected.items()
        )
        require(
            sorted(state["roots"]) == roots, "unexpected persisted Game character roots"
        )
        return receipts

    def seed(self, operation, name):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
        from compose_fixture import bootstrap_intent

        account = self.writer["accountId"]
        args = bootstrap_intent(account, self.world, operation, name)
        result = json.loads(run(
            ["docker", "exec", self.portal, "/app/oteryn-portal", "seed", "bootstrap-intent", json.dumps(args)],
            21,
            "Platform bootstrap intent",
        ))
        require(
            result.get("operationId") == operation
            and result.get("accountId") == account
            and result.get("targetWorldId") == self.world,
            "Platform bootstrap intent binding mismatch",
        )
        self.intent_names[operation] = name

    def log_since(self, offset):
        with self.log.open("rb") as stream:
            stream.seek(offset)
            return stream.read().decode(errors="replace")

    def probe(self, operation, deadline, label=None):
        offset = self.log.stat().st_size
        started = monotonic()
        reply = run(
            [
                "docker",
                "exec",
                self.toolbox,
                "python3",
                "-I",
                "/chaos/scenarios.py",
                "socket",
                "/qualification/state/run/control.sock",
                operation,
            ],
            min(CONTROL_WATCHDOG, remaining(deadline)),
            "node control request",
        )
        require(reply in ("committed", "unavailable", "eof"), "invalid probe response")
        if reply == "eof":
            # The server deliberately closes without a reply at CONTROL_DEADLINE.
            # Delivery through docker logs may trail the control-socket response.
            markers = self.log_since(offset).count(DEADLINE_MARKER)
            while markers == 0 and (left := deadline - monotonic()) > 0:
                sleep(min(0.05, left))
                markers = self.log_since(offset).count(DEADLINE_MARKER)
            require(
                markers == 1,
                "node closed the socket without the command deadline marker",
            )
        if label:
            print(
                f"{label} response={reply} elapsed_ms={int((monotonic() - started) * 1000)}",
                flush=True,
            )
        return reply

    @contextmanager
    def signed_in(self, browser, deadline):
        # Reuse the existing real login form path with a fresh cookie jar each time.
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "portal"))
        from test_portal import sign_in

        context = browser.new_context(
            base_url=self.origin, ignore_https_errors=True, locale="en-US"
        )
        context.route(
            "**/*",
            lambda route: (
                route.continue_()
                if route.request.url.startswith(self.origin + "/")
                else route.abort()
            ),
        )
        try:
            page = context.new_page()
            page.set_default_timeout(int(min(remaining(deadline), 5) * 1000))
            sign_in(page, self.account["email"], self.account["password"])

            def character_visible():
                response = page.goto(
                    "/account",
                    wait_until="domcontentloaded",
                    timeout=int(min(5, remaining(deadline)) * 1000),
                )
                roster = page.locator(
                    'main[data-account-overview] section[aria-labelledby="characters"]'
                )
                return (
                    response
                    and response.ok
                    and roster.get_by_role(
                        "heading",
                        name=(self.work / "character-name").read_text().strip(),
                        exact=True,
                    ).is_visible()
                )

            poll(deadline, character_visible)
            yield
        finally:
            context.close()

    def recover(self, browser, outage=()):
        deadline = monotonic() + RECOVERY_SECONDS
        # Poll readiness with the existing receipt. Each write must receive a
        # committed reply within this same recovery window.
        poll(deadline, lambda: self.probe(ANCHOR, deadline) == "committed")
        require(
            self.receipt(ANCHOR, self.account["accountId"], deadline) == 1,
            "original character and receipt missing after recovery",
        )
        writer = self.writer["accountId"]
        for operation in (*outage, WRITE):
            require(
                self.receipt(operation, writer, deadline) == 0,
                "a command committed before recovery",
            )
        self.assert_character_state(writer, {}, deadline)
        with self.signed_in(browser, deadline):
            # Apply in source order. Committing WRITE first would move the
            # bootstrap intent floor past the interrupted operations.
            expected = {}
            for operation in outage:
                require(
                    self.probe(operation, deadline, "outage_replay") == "committed",
                    "interrupted write refused on replay",
                )
                expected[operation] = self.intent_names[operation]
            replayed = (
                self.assert_character_state(writer, expected, deadline)
                if outage
                else {}
            )

            require(
                self.probe(WRITE, deadline, "recovery_write") == "committed",
                "fresh durable write refused after recovery",
            )
            require(
                self.receipt(WRITE, writer, deadline) == 1,
                "fresh write has no committed Game character receipt",
            )
            expected[WRITE] = self.intent_names[WRITE]
            committed = self.assert_character_state(writer, expected, deadline)
            require(
                all(
                    committed[operation] == outcome
                    for operation, outcome in replayed.items()
                ),
                "fresh write changed a replayed character outcome",
            )
            for operation in outage:
                require(
                    self.probe(operation, deadline, "outage_replay_check")
                    == "committed",
                    "committed replay was not idempotent",
                )
            if outage:
                require(
                    self.assert_character_state(writer, expected, deadline)
                    == committed,
                    "repeating an interrupted operation changed its committed outcome",
                )
        remaining(deadline)

    def outage_probe(self, operation, deadline):
        require(
            self.probe(operation, deadline, "outage") in ("unavailable", "eof"),
            "Game accepted a durable write during the outage",
        )

    def restart(self, browser):
        self.seed(OUTAGE[0], "Chaos Restart Probe")
        self.seed(WRITE, "Chaos Restart Recovery")
        with self.signed_in(browser, monotonic() + 20):
            try:
                run(
                    ["docker", "stop", "--time", "1", self.container],
                    10,
                    "Game PG stop",
                )
                running = run(
                    ["docker", "inspect", "-f", "{{.State.Running}}", self.container],
                    3,
                    "Game PG stopped state",
                )
                require(running == "false", "Game PG was running during outage")
                self.outage_probe(OUTAGE[0], monotonic() + CONTROL_WATCHDOG)
            finally:
                run(["docker", "start", self.container], 10, "Game PG start")
        self.ready(monotonic() + 20)
        self.recover(browser, OUTAGE[:1])

    def storm(self, browser):
        self.seed(WRITE, "Chaos Storm Recovery")
        offset = self.log.stat().st_size
        stop = Event()
        active = Event()

        def traffic():
            attempts = 0
            while not stop.is_set():
                answer = self.probe(ANCHOR, monotonic() + CONTROL_WATCHDOG)
                attempts += 1
                if answer == "committed":
                    active.set()
                stop.wait(0.2)
            return attempts

        victims = []
        with ThreadPoolExecutor(max_workers=1) as worker:
            task = worker.submit(traffic)
            try:
                require(active.wait(8), "no Game traffic before backend storm")
                for index in range(STORM_ROUNDS):
                    total, killed = map(int, self.sql(KILL_SQL).split("|"))
                    require(
                        total == killed, "Game backend survived pg_terminate_backend"
                    )
                    victims.append(killed)
                    print(f"storm round={index + 1} killed={killed}", flush=True)
                    if index + 1 < STORM_ROUNDS:
                        sleep(1)  # Deliberate fault cadence.
            finally:
                stop.set()
            attempts = task.result(timeout=CONTROL_WATCHDOG)
        require(
            sum(count > 0 for count in victims) >= 2 and attempts >= 2,
            "storm did not kill Game backends in multiple rounds under traffic",
        )
        self.recover(browser)
        pressure = self.log_since(offset)
        require(
            len(PRESSURE.findall(pressure)) <= 4 * (attempts + STORM_ROUNDS) + 12,
            "holder wait or unavailable reports exceeded storm budget",
        )
        require(
            "DURABILITY_HOLDER_STUCK" not in pressure, "node reported a stuck holder"
        )

        # Keep issuing real reads for a complete maintenance window after recovery.
        offset = self.log.stat().st_size
        deadline = monotonic() + ROOT_SECONDS
        while monotonic() < deadline:
            require(
                self.probe(ANCHOR, monotonic() + CONTROL_WATCHDOG) == "committed",
                "durable reads stopped after storm recovery",
            )
            sleep(0.25)
        require(
            not PRESSURE.search(self.log_since(offset)),
            "holder wait or unavailable reports continued after recovery",
        )

    def half_open(self, browser):
        for operation, name in zip(
            OUTAGE, ("Chaos Half Open One", "Chaos Half Open Two"), strict=True
        ):
            self.seed(operation, name)
        self.seed(WRITE, "Chaos Half Open Recovery")
        require(
            self.probe(ANCHOR, monotonic() + CONTROL_WATCHDOG) == "committed",
            "Game control was not ready before packet drop",
        )
        require(
            "fse_runtime|" in self.sql(ACTIVITY_SQL),
            "no live Game PG backend to blackhole",
        )
        firewall = firewall_command(self.toolbox)
        try:
            run(
                [*firewall, "-I", *self.drop_rule],
                4,
                "install Game PG packet drop",
            )
            deadline = monotonic() + HALF_OPEN_SECONDS
            for operation in OUTAGE:
                self.outage_probe(operation, deadline)
            counters = run(
                [*firewall, "-L", "OUTPUT", "-n", "-v", "-x"],
                4,
                "read DROP counters",
            )
            require(
                any(
                    f"/* {self.drop_tag} */" in line and int(line.split()[0]) > 0
                    for line in counters.splitlines()
                    if line.split() and line.split()[0].isdecimal()
                ),
                "packet drop did not intercept Game PG traffic",
            )
            sleep(
                max(0, deadline - monotonic())
            )  # Hold the fault for its declared duration.
        finally:
            remove_drop_rules(self.container, self.toolbox)
        self.recover(browser, OUTAGE)

    def diagnostics(self, scenario):
        # The parent copies this snapshot and node.log through its existing redactor.
        path = self.work / f"pg-chaos-{scenario}-pg-stat-activity.log"
        header = "game_role|state|wait_event_type|wait_event\n"
        try:
            deadline = monotonic() + 5
            self.ready(deadline)
            result = self.sql(ACTIVITY_SQL, min(3, remaining(deadline)))
        except (Failure, OSError, subprocess.TimeoutExpired):
            result = "pg_stat_activity unavailable within the diagnostic deadline"
        path.write_text(header + result + "\n")


def main(scenario, *args):
    from playwright.sync_api import sync_playwright

    stack = Stack(*args)
    completed = False
    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(
                executable_path=os.environ.get("FULL_STACK_CHROMIUM_EXECUTABLE")
            )
            try:
                {"S1": stack.restart, "S2": stack.storm, "S3": stack.half_open}[
                    scenario
                ](browser)
            finally:
                browser.close()
        completed = True
    finally:
        if not completed:
            stack.diagnostics(scenario)


def interrupted(_signum, _frame):
    raise Failure("scenario interrupted")


if __name__ == "__main__":
    try:
        if sys.argv[1] == "socket":
            print(socket_reply(*sys.argv[2:]))
        elif sys.argv[1] == "cleanup-drop":
            container, toolbox = sys.argv[2:]
            remove_drop_rules(container, compose_service(toolbox, "chaos-tools"))
        else:
            signal.signal(signal.SIGTERM, interrupted)
            signal.signal(signal.SIGINT, interrupted)
            main(*sys.argv[1:])
    except Failure as error:
        print(f"PG_CHAOS {error}", file=sys.stderr)
        sys.exit(1)
    except Exception as error:  # noqa: BLE001 - Exception messages can contain credentials.
        print(f"PG_CHAOS fixture error ({type(error).__name__})", file=sys.stderr)
        sys.exit(1)

import json
import shlex
import socket
import subprocess
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from time import monotonic

import pytest
import scenarios


GAME_PG = "a" * 64
TOOLBOX = "b" * 64


@pytest.mark.parametrize("identity", ["ofs-test/platform-pg", "ofs-other/game-pg"])
def test_compose_fault_target_rejects_platform_pg_and_other_projects(monkeypatch, identity):
    monkeypatch.setenv("COMPOSE_PROJECT_NAME", "ofs-test")
    monkeypatch.setattr(scenarios, "run", lambda *_args: identity)
    with pytest.raises(scenarios.Failure, match="is not this Compose project's game-pg"):
        scenarios.compose_service(GAME_PG, "game-pg")


def test_socket_probe_sends_operation_and_reads_node_refusal(tmp_path):
    path = str(tmp_path / "control.sock")
    with (
        socket.socket(socket.AF_UNIX) as listener,
        ThreadPoolExecutor(max_workers=1) as worker,
    ):
        listener.bind(path)
        listener.listen()
        listener.settimeout(2)
        reply = worker.submit(scenarios.socket_reply, path, scenarios.ANCHOR)
        connection, _ = listener.accept()
        with connection:
            connection.settimeout(2)
            with connection.makefile("rb") as request:
                assert request.read() == (scenarios.ANCHOR + "\n").encode()
            connection.sendall(b"unavailable\n")
        assert reply.result(timeout=2) == "unavailable"


def test_probe_requires_node_deadline_marker_for_eof(monkeypatch, tmp_path):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.log = tmp_path / "node.log"
    stack.toolbox = TOOLBOX
    stack.log.write_text(scenarios.DEADLINE_MARKER + "\n")

    monkeypatch.setattr(scenarios, "run", lambda *_args: "eof")
    with pytest.raises(scenarios.Failure, match="without the command deadline marker"):
        stack.probe(scenarios.ANCHOR, monotonic() + 0.05)

    def deadline_reply(*_args):
        with stack.log.open("a") as log:
            log.write(scenarios.DEADLINE_MARKER + "\n")
        return "eof"

    monkeypatch.setattr(scenarios, "run", deadline_reply)
    assert stack.probe(scenarios.ANCHOR, monotonic() + 5) == "eof"


def test_half_open_removes_drop_rule_after_failed_outage_assertion(monkeypatch):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.container = GAME_PG
    stack.toolbox = TOOLBOX
    stack.drop_rule = ["OUTPUT", "-j", "DROP"]
    calls = []

    monkeypatch.setattr(stack, "seed", lambda *_args: None)
    monkeypatch.setattr(stack, "probe", lambda *_args: "committed")
    monkeypatch.setattr(
        stack, "sql", lambda *_args: "fse_runtime|idle|Client|ClientRead"
    )
    monkeypatch.setattr(scenarios, "run", lambda command, *_args: calls.append(command))
    monkeypatch.setattr(
        scenarios, "remove_drop_rules", lambda container, toolbox: calls.append((container, toolbox))
    )

    with pytest.raises(
        scenarios.Failure, match="accepted a durable write during the outage"
    ):
        stack.half_open(browser=None)
    assert calls == [
        [*scenarios.firewall_command(TOOLBOX), "-I", *stack.drop_rule],
        (stack.container, TOOLBOX),
    ]


def test_receipt_cannot_disappear_by_matching_the_wrong_owner(monkeypatch):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.world = "01934f10-7c02-7001-805b-3b1122334401"
    account = "01934f10-7c00-7000-8000-000000000001"
    monkeypatch.setattr(stack, "sql", lambda *_args: "0|0")
    assert stack.receipt(scenarios.WRITE, account, monotonic() + 5) == 0

    monkeypatch.setattr(stack, "sql", lambda *_args: "1|1")
    assert stack.receipt(scenarios.WRITE, account, monotonic() + 5) == 1

    monkeypatch.setattr(stack, "sql", lambda *_args: "1|0")
    with pytest.raises(scenarios.Failure, match="wrong character scope"):
        stack.receipt(scenarios.WRITE, account, monotonic() + 5)


def test_recovery_rejects_an_unreceipted_character_root(monkeypatch):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.account = {"accountId": "01934f10-7c00-7000-8000-000000000001"}
    stack.writer = {"accountId": "01934f10-7c00-7000-8000-000000000002"}
    stack.world = "01934f10-7c02-7001-805b-3b1122334401"
    seen = {scenarios.ANCHOR}

    def probe(operation, *_args):
        seen.add(operation)
        return "committed"

    monkeypatch.setattr(stack, "probe", probe)
    monkeypatch.setattr(
        stack, "receipt", lambda operation, *_args: int(operation in seen)
    )
    monkeypatch.setattr(
        stack,
        "sql",
        lambda *_args: (
            '{"roots":[["extra-id","other-world","Unexpected"]],"receipts":[]}'
        ),
    )
    monkeypatch.setattr(stack, "signed_in", lambda *_args: nullcontext())
    with pytest.raises(
        scenarios.Failure, match="unexpected persisted Game character roots"
    ):
        stack.recover(None, scenarios.OUTAGE)


def test_drop_cleanup_retries_and_removes_all_rules_for_only_this_run(monkeypatch):
    container = GAME_PG
    tag = scenarios.drop_tag(container)
    owned = ["OUTPUT", "-m", "comment", "--comment", tag, "-j", "DROP"]
    unrelated = [*owned[:4], tag + "-other", *owned[5:]]
    rules = [owned, unrelated, owned]
    commands = []

    def firewall(command, **_kwargs):
        action, *rule = command[len(scenarios.firewall_command(TOOLBOX)) :]
        commands.append(action)
        if action == "-S":
            listing = "\n".join(shlex.join(["-A", *entry]) for entry in rules)
            return subprocess.CompletedProcess(command, 0, listing)
        if action == "-D":
            if commands.count("-D") == 1:
                raise subprocess.TimeoutExpired(command, 1)
            rules.remove(rule)
            return subprocess.CompletedProcess(command, 0)
        assert action == "-C"
        return subprocess.CompletedProcess(command, int(rule not in rules))

    monkeypatch.setattr(scenarios.subprocess, "run", firewall)
    monkeypatch.setattr(scenarios, "sleep", lambda _seconds: None)
    scenarios.remove_drop_rules(container, TOOLBOX)
    assert rules == [unrelated]
    assert commands.count("-D") == 3
    assert commands.count("-C") == 2


@pytest.mark.parametrize("listing_available", [True, False])
def test_drop_cleanup_fails_within_bound_if_removal_cannot_be_verified(
    monkeypatch, listing_available
):
    container = GAME_PG
    tag = scenarios.drop_tag(container)
    now = 0
    commands = []

    def sleep(seconds):
        nonlocal now
        now += seconds

    def firewall(command, **kwargs):
        action = command[len(scenarios.firewall_command(TOOLBOX))]
        commands.append(action)
        assert 0 < kwargs["timeout"] <= 1
        if action == "-S" and listing_available:
            return subprocess.CompletedProcess(
                command, 0, f'-A OUTPUT -m comment --comment "{tag}" -j DROP'
            )
        return subprocess.CompletedProcess(command, 0 if action == "-C" else 1, "")

    monkeypatch.setattr(scenarios, "monotonic", lambda: now)
    monkeypatch.setattr(scenarios, "sleep", sleep)
    monkeypatch.setattr(scenarios.subprocess, "run", firewall)
    with pytest.raises(scenarios.Failure, match="could not verify removal"):
        scenarios.remove_drop_rules(container, TOOLBOX)
    assert now == scenarios.DROP_CLEANUP_SECONDS
    assert commands.count("-S") > 1
    assert ("-C" in commands) == listing_available


@pytest.mark.parametrize("change_receipt", [False, True])
def test_recovery_replays_interrupted_ids_and_checks_exact_committed_outcomes(
    monkeypatch, change_receipt
):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.account = {"accountId": "01934f10-7c00-7000-8000-000000000001"}
    stack.writer = {"accountId": "01934f10-7c00-7000-8000-000000000002"}
    stack.world = "01934f10-7c02-7001-805b-3b1122334401"
    stack.intent_names = {
        operation: f"Fixture {index}"
        for index, operation in enumerate((*scenarios.OUTAGE, scenarios.WRITE))
    }
    calls = []
    outcomes = {}

    def probe(operation, *_args):
        calls.append(operation)
        if operation != scenarios.ANCHOR:
            if operation in outcomes and change_receipt:
                outcomes[operation][1] = "new-event"
            outcomes.setdefault(
                operation, [f"character-{operation}", "event", "transaction"]
            )
        return "committed"

    def sql(query, _limit):
        assert "FROM game_character_roots WHERE account_id" in query
        return json.dumps(
            {
                "roots": [
                    [values[0], stack.world, stack.intent_names[operation], 1]
                    for operation, values in outcomes.items()
                ],
                "receipts": [
                    [operation, *values] for operation, values in outcomes.items()
                ],
            }
        )

    monkeypatch.setattr(stack, "probe", probe)
    monkeypatch.setattr(
        stack,
        "receipt",
        lambda op, *_args: int(op == scenarios.ANCHOR or op in outcomes),
    )
    monkeypatch.setattr(stack, "sql", sql)
    monkeypatch.setattr(stack, "signed_in", lambda *_args: nullcontext())
    if change_receipt:
        with pytest.raises(scenarios.Failure, match="changed its committed outcome"):
            stack.recover(None, scenarios.OUTAGE)
    else:
        stack.recover(None, scenarios.OUTAGE)
    assert calls == [
        scenarios.ANCHOR,
        *scenarios.OUTAGE,
        scenarios.WRITE,
        *scenarios.OUTAGE,
    ]

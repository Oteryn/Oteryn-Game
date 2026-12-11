import socket
from concurrent.futures import ThreadPoolExecutor
from time import monotonic

import pytest
import scenarios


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
    stack.socket = str(tmp_path / "control.sock")
    stack.log.write_text(scenarios.DEADLINE_MARKER + "\n")

    monkeypatch.setattr(scenarios, "run", lambda *_args: "eof")
    with pytest.raises(scenarios.Failure, match="without the command deadline marker"):
        stack.probe(scenarios.ANCHOR, monotonic() + 5)

    def deadline_reply(*_args):
        with stack.log.open("a") as log:
            log.write(scenarios.DEADLINE_MARKER + "\n")
        return "eof"

    monkeypatch.setattr(scenarios, "run", deadline_reply)
    assert stack.probe(scenarios.ANCHOR, monotonic() + 5) == "eof"


def test_half_open_removes_drop_rule_after_failed_outage_assertion(monkeypatch):
    stack = scenarios.Stack.__new__(scenarios.Stack)
    stack.firewall = ["iptables", "-t", "raw"]
    stack.drop_rule = ["OUTPUT", "-j", "DROP"]
    calls = []

    monkeypatch.setattr(stack, "seed", lambda *_args: None)
    monkeypatch.setattr(stack, "probe", lambda *_args: "committed")
    monkeypatch.setattr(
        stack, "sql", lambda *_args: "fse_runtime|idle|Client|ClientRead"
    )
    monkeypatch.setattr(scenarios, "run", lambda command, *_args: calls.append(command))

    with pytest.raises(
        scenarios.Failure, match="accepted a durable write during the outage"
    ):
        stack.half_open(browser=None)
    assert calls == [
        [*stack.firewall, "-I", *stack.drop_rule],
        [*stack.firewall, "-D", *stack.drop_rule],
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

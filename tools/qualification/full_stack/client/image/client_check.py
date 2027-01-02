#!/usr/bin/env python3
"""Runs one scenario of the game client, without its window, against a live server and prints PASS or FAIL.

Usage: client-check login|enter|walk|stay [--minutes N]
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HOME = Path("/opt/oteryn")
ACCOUNT = Path(os.environ.get("CLIENT_CHECK_ACCOUNT", "/run/secrets/account.json"))
OUTPUT = Path(os.environ.get("CLIENT_CHECK_OUTPUT", "/out"))
ENTRY = [
    ("login", 120),
    ("select_character", 30),
    ("await_admitted", 60),
    ("await_snapshot", 90),
]
LOGOUT = ("logout", 60)
MOVE = ("move_one_tile", 30)
STAY_STEP_SECONDS = 20
STARTUP_SECONDS = 120
OPTIONAL = {
    "character_id": "OTERYN_CHARACTER_ID",
    "world": "OTERYN_WORLD",
    "channel": "OTERYN_CHANNEL",
}


def scenario_steps(name, minutes):
    """The client's steps. Logout needs the world view, so `login` waits for it too."""
    world = {
        "login": [],
        "enter": [],
        "walk": [MOVE] * 4,
        "stay": [("wait", STAY_STEP_SECONDS), MOVE] * (minutes * 60 // STAY_STEP_SECONDS),
    }[name]
    return [*ENTRY, *world, LOGOUT]


def read_account(path):
    account = json.loads(path.read_text(encoding="utf-8"))
    allowed = {"email", "password", *OPTIONAL}
    if (
        not isinstance(account, dict)
        or not set(account) <= allowed
        or not all(isinstance(value, str) for value in account.values())
        or not account.get("email")
        or not account.get("password")
    ):
        raise ValueError
    return account


def client_environment(account, work, output):
    """Everything a copy writes is under its own work and output directories."""
    # The image, not the caller, decides these, so a stray variable cannot redirect a run.
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith(("OTERYN_", "FSE2E_", "FULL_STACK_"))
    }
    env.update(
        OTERYN_PLATFORM_URL=os.environ["OTERYN_PLATFORM_URL"],
        OTERYN_GATEWAY_URL=os.environ["OTERYN_GATEWAY_URL"],
        OTERYN_OAUTH_CLIENT_ID=os.environ["OTERYN_OAUTH_CLIENT_ID"],
        OTERYN_DEV_ROOT=os.environ["OTERYN_DEV_ROOT"],
        OTERYN_ASSET_DIR=str(HOME / "assets"),
        OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED="false",
        OTERYN_CLIENT_SCENARIO=str(work / "scenario.json"),
        OTERYN_CLIENT_EVENT_LOG=str(output / "events.jsonl"),
        FSE2E_ACCOUNT_EMAIL=account["email"],
        FSE2E_ACCOUNT_PASSWORD=account["password"],
        BROWSER=str(HOME / "browser_shim.py"),
        HOME=str(work),
        XDG_CONFIG_HOME=str(work / "config"),
        XDG_CACHE_HOME=str(work / "cache"),
        XDG_DATA_HOME=str(work / "data"),
        XDG_RUNTIME_DIR=str(work / "runtime"),
    )
    env.update({OPTIONAL[key]: account[key] for key in OPTIONAL if account.get(key)})
    return env


class Progress:
    """Turns the client's event log into timed steps."""

    def __init__(self, steps, start):
        self.steps = steps
        self.last = start
        self.done = []
        self.failure = None

    def feed(self, event, now):
        name = event.get("event")
        if name == "step_ok" and self.failure is None:
            # Every step reports once and in its order; anything else proves no run.
            if (event.get("index"), event.get("step")) != (len(self.done) + 1, self.pending()):
                self.failure = (self.pending(), "unexpected_step_event")
                return
            self.done.append((event["step"], now - self.last))
            self.last = now
        elif name in ("step_failed", "scenario_failed"):
            reason = event["reason"]
            if event.get("class"):
                reason += f"/{event['class']}"
            self.failure = (event.get("step", self.pending()), reason)

    def pending(self):
        return self.steps[len(self.done)][0] if len(self.done) < len(self.steps) else "exit"

    def summary(self, scenario, exit_code):
        times = " ".join(f"{step}={seconds:.1f}s" for step, seconds in self.compact())
        complete = len(self.done) == len(self.steps)
        if self.failure is None and complete and exit_code == 0:
            return True, f"PASS {scenario} {times}"
        step, reason = self.failure or (self.pending(), f"client_exit_{exit_code}")
        return False, f"FAIL {scenario} step={step} reason={reason} {times}".rstrip()

    def compact(self):
        """One entry per entry or logout step; repeated moves and waits are added up."""
        totals = {}
        counts = {}
        for step, seconds in self.done:
            totals[step] = totals.get(step, 0) + seconds
            counts[step] = counts.get(step, 0) + 1
        return [
            (step if counts[step] == 1 else f"{step}x{counts[step]}", seconds)
            for step, seconds in totals.items()
        ]


def run(scenario, minutes, account, output):
    steps = scenario_steps(scenario, minutes)
    budget = STARTUP_SECONDS + sum(seconds for _, seconds in steps)
    work = Path(tempfile.mkdtemp(prefix="client-check-"))
    for directory in ("config", "cache", "data", "runtime"):
        (work / directory).mkdir(mode=0o700)
    (work / "scenario.json").write_text(
        json.dumps({"steps": [{"kind": k, "timeout_seconds": s} for k, s in steps]})
    )
    env = client_environment(account, work, output)
    events = output / "events.jsonl"
    client = None
    with open(output / "client.log", "wb") as log:
        try:
            start = time.monotonic()
            progress = Progress(steps, start)
            client = subprocess.Popen(
                [str(HOME / "oteryn-client"), "--no-gui", "--ui-assets", str(HOME / "ui-assets")],
                env=env, stdout=log, stderr=log, cwd=work,
            )
            offset = 0
            while True:
                exited = client.poll() is not None
                now = time.monotonic()
                if events.exists():
                    with open(events, "rb") as stream:
                        stream.seek(offset)
                        for line in stream:
                            if not line.endswith(b"\n"):
                                break
                            offset += len(line)
                            progress.feed(json.loads(line), now)
                if exited:
                    break
                if now - start > budget:
                    progress.failure = (progress.pending(), "client_hung")
                    break
                time.sleep(0.05)
            stop(client)
            return progress.summary(scenario, client.returncode)
        finally:
            stop(client)
            shutil.rmtree(work, ignore_errors=True)


def stop(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser(prog="client-check")
    parser.add_argument("scenario", choices=["login", "enter", "walk", "stay"])
    parser.add_argument("--minutes", type=int, default=5)
    options = parser.parse_args()
    if not 1 <= options.minutes <= 720:
        parser.error("--minutes must be between 1 and 720")
    os.umask(0o077)
    try:
        account = read_account(ACCOUNT)
    except (OSError, ValueError):
        # Never echo the parser's message: it can quote the file.
        print(f"FAIL {options.scenario} step=setup reason=account_file_invalid")
        return 2
    try:
        OUTPUT.mkdir(parents=True, exist_ok=True)
        output = Path(tempfile.mkdtemp(
            prefix=time.strftime(f"{options.scenario}-%Y%m%dT%H%M%S-", time.gmtime()), dir=OUTPUT))
        passed, line = run(options.scenario, options.minutes, account, output)
        (output / "result.txt").write_text(line + "\n")
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"FAIL {options.scenario} step=setup reason={type(error).__name__}")
        return 2
    print(f"{line} output={output.name}", flush=True)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())

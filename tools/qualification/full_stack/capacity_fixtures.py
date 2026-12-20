#!/usr/bin/env python3
"""Provision disposable Oteryn capacity accounts via the pinned qualification authorities."""
from __future__ import annotations

import argparse
import concurrent.futures
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import stat
import subprocess
import sys
import tempfile
import time
import uuid

SCHEMA = "oteryn.capacity.identity.v1"
PLAN_SCHEMA = "oteryn.capacity.plan.v1"
HERE = Path(__file__).resolve().parent
PROJECT = re.compile(r"[a-z0-9][a-z0-9_-]*")
NONCE = re.compile(r"[0-9a-f]{32}")
ACCOUNT_FIELDS = ("accountId", "email", "password")
PLAN_FIELDS = {*ACCOUNT_FIELDS, "characterName", "operationId"}


class FixtureError(Exception):
    pass


def private_read(path: Path) -> str:
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW), "r", encoding="utf-8") as file:
        meta = os.fstat(file.fileno())
        if not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.getuid() or meta.st_mode & 0o077:
            raise FixtureError("unsafe fixture file ownership or mode")
        return file.read()


def private_write(path: Path, value: dict) -> None:
    fd, pending = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as file:
            json.dump(value, file, separators=(",", ":"))
            file.write("\n")
            file.flush()
            os.fsync(file.fileno())
        os.replace(pending, path)
        fd = os.open(path.parent, os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
    finally:
        if os.path.exists(pending):
            os.unlink(pending)


def uuid7() -> str:
    # Python 3.12 does not provide uuid.uuid7; RFC layout: 48-bit time,
    # four version bits, 12 random bits, two variant bits and 62 random bits.
    ms = time.time_ns() // 1_000_000
    return str(uuid.UUID(int=(
        (ms << 80) | (7 << 76) | (secrets.randbits(12) << 64)
        | (2 << 62) | secrets.randbits(62)
    )))


def canonical_uuid(value: str, version: int | None = None) -> str:
    parsed = uuid.UUID(value)
    if value != str(parsed) or (version is not None and parsed.version != version):
        raise FixtureError("invalid fixture UUID")
    return value


def suffix(index: int) -> str:
    return "".join(chr(97 + (index // 26**power) % 26) for power in (2, 1, 0))


def new_rows(count: int, nonce: str) -> list[dict]:
    name_prefix = "".join(chr(97 + int(ch, 16)) for ch in nonce[:5])
    return [
        {
            "accountId": uuid7(),
            "email": f"cap-{nonce}-{i:04d}@example.invalid",
            "password": secrets.token_urlsafe(48),
            "characterName": f"Cap {name_prefix.title()}{suffix(i)}",
            "operationId": uuid7(),
        }
        for i in range(count)
    ]


def private_scope(work: Path, world: str, command: list[str]) -> tuple[dict, str]:
    project = os.environ.get("COMPOSE_PROJECT_NAME", "")
    nonce = os.environ.get("FULL_STACK_RUN_NONCE", "")
    work_meta = work.lstat()
    if (
        not PROJECT.fullmatch(project)
        or not NONCE.fullmatch(nonce)
        or os.environ.get("FULL_STACK_E2E") != "1"
        or not work.is_absolute()
        or work != work.resolve()
        or Path(os.environ.get("FULL_STACK_WORK", "")) != work
        or work.name != project
        or not stat.S_ISDIR(work_meta.st_mode)
        or work_meta.st_uid != os.getuid()
        or work_meta.st_mode & 0o077
        or private_read(work / "run-nonce").strip() != nonce
    ):
        raise FixtureError("requires the owning disposable full-stack Compose run")
    expected = ["docker", "compose", "--project-name", project, "-f", str(HERE / "compose/compose.yml")]
    if command != expected:
        raise FixtureError("capacity fixtures require the canonical full-stack Compose command")
    database = "portal_e2e_" + hashlib.sha256(project.encode()).hexdigest()[:12]
    if os.environ.get("FULL_STACK_PORTAL_DB") != database:
        raise FixtureError("unexpected disposable Platform database")
    return {"project": project, "runNonce": nonce, "worldId": canonical_uuid(world, 7)}, database


def run(cmd: list[str], stage: str, data: str = "", timeout: int = 120) -> str:
    try:
        result = subprocess.run(
            cmd, input=data, encoding="utf-8", stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, timeout=timeout, check=False,
        )
    except (OSError, UnicodeError, subprocess.TimeoutExpired) as exc:
        # Never emit command arguments, captured stdout or stderr.
        raise FixtureError(f"{stage} did not complete") from exc
    if result.returncode:
        raise FixtureError(f"{stage} failed (exit {result.returncode})")
    return result.stdout.strip()


def verify_scope(command: list[str], meta: dict, database: str) -> None:
    expected = f'{meta["project"]}|{meta["runNonce"]}'
    identity_format = (
        '{{index .Config.Labels "com.docker.compose.project"}}|'
        '{{index .Config.Labels "com.oteryn.fullstack.run"}}'
    )
    for service in ("portal", "platform-pg", "game", "game-pg"):
        container = run(command + ["ps", "--status", "running", "-q", service], "fixture service check")
        if not re.fullmatch(r"[a-f0-9]{12,64}", container):
            raise FixtureError("fixture requires one running container per service")
        label = run(["docker", "inspect", "--format", identity_format, container], "fixture owner check")
        if label != expected:
            raise FixtureError("fixture container ownership mismatch")
    lock = f'{meta["project"]}-fullstack-lock'
    if run(["docker", "inspect", "--format", identity_format, lock], "fixture lock check") != expected:
        raise FixtureError("fixture lock ownership mismatch")
    # Account and intent CLI guards also reject non-testing configurations.
    run(
        command + ["exec", "-T", "portal", "/bin/sh", "-ec",
                   'test "$OTERYN_ENV" = testing; '
                   'case "$OTERYN_DATABASE_URL" in '
                   'postgresql://game_platform_admin:*@platform-pg/"$1") ;; '
                   '*) exit 1 ;; esac',
                   "capacity-fixture-scope", database],
        "Platform disposable database check",
    )


def load_plan(work: Path, meta: dict, count: int) -> dict:
    file = work / "capacity-plan.json"
    try:
        plan = json.loads(private_read(file))
    except FileNotFoundError:
        plan = {"schema": PLAN_SCHEMA, **meta, "accounts": new_rows(count, meta["runNonce"])}
        private_write(file, plan)
    if (
        not isinstance(plan, dict) or plan.get("schema") != PLAN_SCHEMA
        or any(plan.get(k) != v for k, v in meta.items())
        or not isinstance(plan.get("accounts"), list) or len(plan["accounts"]) != count
    ):
        raise FixtureError("saved capacity plan differs; use the original count or a new fixture run")
    for row in plan["accounts"]:
        if (
            not isinstance(row, dict) or set(row) != PLAN_FIELDS
            or not all(isinstance(v, str) for v in row.values())
            or not re.fullmatch(r"Cap [A-Z][a-z]{7}", row["characterName"])
            or not re.fullmatch(rf'cap-{meta["runNonce"]}-[0-9]{{4}}@example\.invalid', row["email"])
            or not re.fullmatch(r"[A-Za-z0-9_-]{64}", row["password"])
        ):
            raise FixtureError("invalid saved fixture row")
        canonical_uuid(row["accountId"], 7)
        canonical_uuid(row["operationId"], 7)
    for field in ("accountId", "operationId", "email", "characterName"):
        if len({row[field] for row in plan["accounts"]}) != count:
            raise FixtureError("non-unique saved fixture row")
    return plan


def seed(compose: list[str], entity: str, payload: dict) -> dict:
    output = run(
        compose + ["exec", "-T", "portal", "/app/oteryn-portal", "seed", entity, "-"],
        f"Platform {entity} seed", json.dumps(payload),
    )
    try:
        result = json.loads(output)
    except ValueError as exc:
        raise FixtureError(f"Platform {entity} returned invalid JSON") from exc
    if not isinstance(result, dict):
        raise FixtureError(f"Platform {entity} returned unexpected data")
    return result


def provision(compose: list[str], world: str, row: dict, bootstrap_intent) -> None:
    payload = {field: row[field] for field in ACCOUNT_FIELDS}
    account = seed(compose, "account", {**payload, "verified": True, "locale": "en"})
    if any(account.get(key) != row[key] for key in ("accountId", "email")) or account.get("status") != "active":
        raise FixtureError("Platform account seed response mismatch")
    request = bootstrap_intent(row["accountId"], world, row["operationId"], row["characterName"])
    intent = seed(compose, "bootstrap-intent", request)
    if any(intent.get(key) != request[key] for key in ("operationId", "accountId", "targetWorldId")):
        raise FixtureError("Platform bootstrap-intent binding mismatch")
    run(
        compose + ["run", "--rm", "--no-deps", "-T", "game-ops", "character", "bootstrap",
                   "--socket", "/qualification/state/run/control.sock",
                   "--operation-id", row["operationId"]],
        "Game character bootstrap",
    )


def inventory(compose: list[str], rows: list[dict]) -> dict[str, str]:
    ids = [row["accountId"] for row in rows]
    characters = {}
    query = (
        "BEGIN READ ONLY;\n"
        "SELECT account_id::text, character_id::text FROM game_character_roots "
        "WHERE account_id = ANY(string_to_array(:'ids', ',')::uuid[]);\n"
        "COMMIT;\n"
    )
    for offset in range(0, len(ids), 200):
        batch = set(ids[offset:offset + 200])
        output = run(
            compose + ["exec", "-T", "game-pg", "psql", "-X", "-v", "ON_ERROR_STOP=1",
                       "-qAt", "-F", "|", "-U", "game_admin", "-d", "oteryn_node_boot",
                       "-v", "ids=" + ",".join(sorted(batch))],
            "Game read-only character inventory", query,
        )
        for line in output.splitlines():
            cols = line.split("|")
            if len(cols) != 2 or cols[0] not in batch or cols[0] in characters:
                raise FixtureError("non-unique or unrequested Game character inventory row")
            characters[cols[0]] = canonical_uuid(cols[1])
    if set(characters) != set(ids) or len(set(characters.values())) != len(ids):
        raise FixtureError("Game inventory does not contain one unique character per fixture account")
    return characters


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--world-id", required=True)
    parser.add_argument("--count", type=int, required=True)
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("compose", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if not 1 <= args.count <= 1500 or not 1 <= args.workers <= 8:
        parser.error("count must be 1..1500 and workers 1..8")
    command = args.compose[1:] if args.compose[:1] == ["--"] else args.compose
    try:
        from compose_fixture import bootstrap_intent
        meta, database = private_scope(args.work, args.world_id, command)
        with os.fdopen(os.open(
            args.work / "capacity.lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600,
        ), "w") as lock:
            fcntl.flock(lock.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
            verify_scope(command, meta, database)
            plan = load_plan(args.work, meta, args.count)
            rows = plan["accounts"]
            # Limit in-flight work to a single bounded batch. If a batch fails,
            # the same plan can be retried through the idempotent authority.
            started = time.monotonic()
            with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
                for offset in range(0, len(rows), args.workers):
                    jobs = [
                        pool.submit(provision, command, meta["worldId"], row, bootstrap_intent)
                        for row in rows[offset:offset + args.workers]
                    ]
                    for job in jobs:
                        job.result()
            roster = inventory(command, rows)
            private_write(args.work / "capacity-identity.json", {
                "schema": SCHEMA, **meta,
                "accounts": [{**row, "characterId": roster[row["accountId"]]} for row in rows],
            })
            print(f"capacity_fixtures_ready accounts={len(rows)} workers={args.workers} elapsed_s={time.monotonic() - started:.2f}")
    except FixtureError as exc:
        print(f"capacity_fixtures_failed: {exc}", file=sys.stderr)
        raise SystemExit(1) from None
    except (OSError, ValueError, TypeError, ImportError):
        print("capacity_fixtures_failed: invalid or unavailable disposable fixture", file=sys.stderr)
        raise SystemExit(1) from None


if __name__ == "__main__":
    main()


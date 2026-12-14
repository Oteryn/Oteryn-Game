#!/usr/bin/env python3
"""Publish ADM-G7 metadata from the Oracle Game backup spool.

Run as the host backup owner, with an agent-readable catalog directory.
The optional restore test runs in a disposable PostgreSQL container.
"""

import argparse
from datetime import UTC, datetime
import fcntl
from hashlib import file_digest
from heapq import nlargest
import json
import os
from pathlib import Path
import re
import stat
import subprocess
from tempfile import NamedTemporaryFile
from uuid import uuid4

STAMP = re.compile(r"[0-9]{8}T[0-9]{6}Z")
MAX_ROWS = 100
MAX_BYTES = 65_536
DOCKER = ("/usr/bin/docker", "--host=unix:///var/run/docker.sock")
# Same PostgreSQL release and image pin as Oracle offsite Game backup verification.
IMAGE = (
    "postgres:18.6@sha256:"
    "e3d24f6906d0760bf4da0dae872415391ededefad23fd471c47dc53b0ddf3c42"
)
RESTORE_FAILED = 42
RESTORE = r"""
export LC_ALL=C PGHOST=/scratch
mkdir -m 700 /scratch/data
initdb --pgdata=/scratch/data --auth=trust --no-sync >/dev/null
pg_ctl --pgdata=/scratch/data --log=/scratch/postgres.log --wait --timeout=60 \
    --options="-k /scratch -c listen_addresses=''" start >/dev/null
createdb restore_test
pg_restore --dbname=restore_test --exit-on-error --no-owner --no-privileges || exit 42
migrations=$(psql -X -v ON_ERROR_STOP=1 -At -d restore_test \
    -c 'SELECT EXISTS (SELECT 1 FROM public._sqlx_migrations WHERE success)') || exit 42
[ "$migrations" = t ] || exit 42
"""


def utc_now():
    return datetime.now(UTC).isoformat(timespec="seconds").replace("+00:00", "Z")


def open_regular(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    handle = os.fdopen(fd, "rb")
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        handle.close()
        raise ValueError("backup inventory input must be a regular file")
    return handle


def restore_status(dump):
    name = f"oteryn-game-restore-test-{uuid4()}"
    command = (
        *DOCKER, "run", "--rm", "--interactive", "--name", name, "--pull=never",
        "--network=none", "--read-only", "--user=postgres", "--log-driver=none",
        "--cap-drop=ALL", "--security-opt=no-new-privileges", "--pids-limit=128",
        "--cpus=2", "--memory=6g", "--memory-swap=6g",
        "--tmpfs=/scratch:rw,nodev,nosuid,noexec,size=4g,mode=1777",
        "--tmpfs=/var/lib/postgresql:ro,nodev,nosuid,noexec,size=1m",
        "--entrypoint=/usr/bin/timeout", IMAGE, "--kill-after=10s", "30m",
        "/bin/sh", "-eu", "-c", RESTORE,
    )
    dump.seek(0)
    try:
        result = subprocess.run(
            command, stdin=dump, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            env={}, timeout=1860, check=False,
        )
    except subprocess.TimeoutExpired:
        subprocess.run(
            (*DOCKER, "rm", "--force", "--volumes", name), stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env={}, timeout=15,
            check=False,
        )
        raise
    if result.returncode not in (0, RESTORE_FAILED):
        raise RuntimeError(f"isolated PostgreSQL restore test exited {result.returncode}")
    return {"status": "passed" if result.returncode == 0 else "failed",
            "completed_at": utc_now()}


def newest_dumps(daily, limit):
    with os.scandir(daily) as entries:
        return nlargest(
            limit,
            (
                entry.name
                for entry in entries
                if STAMP.fullmatch(entry.name)
                and entry.is_dir(follow_symlinks=False)
                and os.path.lexists(daily / entry.name / "game.dump")
            ),
        )


def load_prior_tests(catalog):
    try:
        handle = open_regular(catalog)
    except FileNotFoundError:
        return {}
    with handle:
        prior = handle.read(MAX_BYTES + 1)
    if len(prior) > MAX_BYTES:
        raise ValueError("prior backup inventory exceeds its byte limit")
    return {
        (entry["backup_id"], entry["sha256"]): entry["restore_test"]
        for entry in json.loads(prior)["backups"]
    }


def inventory_row(daily, stamp, prior_tests, test_restore):
    created_at = datetime.strptime(stamp, "%Y%m%dT%H%M%SZ").strftime("%Y-%m-%dT%H:%M:%SZ")
    with open_regular(daily / stamp / "game.dump") as dump:
        original = os.fstat(dump.fileno())
        if dump.read(5) != b"PGDMP":
            raise ValueError(f"invalid pg_dump custom-format header for {stamp}")
        dump.seek(0)
        checksum = file_digest(dump, "sha256").hexdigest()
        test = restore_status(dump) if test_restore else prior_tests.get((stamp, checksum))
        current = os.fstat(dump.fileno())
        if (current.st_size, current.st_mtime_ns, current.st_ctime_ns) != (
            original.st_size, original.st_mtime_ns, original.st_ctime_ns
        ):
            raise ValueError(f"archive changed while reading {stamp}")
    return {
        "backup_id": stamp, "created_at": created_at, "size_bytes": str(original.st_size),
        "sha256": checksum, "restore_test": test,
    }


def publish(catalog, data):
    body = json.dumps(data, separators=(",", ":")).encode() + b"\n"
    if len(body) > MAX_BYTES:
        raise ValueError("backup inventory exceeds its byte limit")
    with NamedTemporaryFile(dir=catalog.parent, delete=False) as handle:
        temporary = Path(handle.name)
        try:
            handle.write(body)
            handle.flush()
            os.fchmod(handle.fileno(), 0o640)
            os.fsync(handle.fileno())
            os.replace(temporary, catalog)
        finally:
            temporary.unlink(missing_ok=True)
    parent = os.open(catalog.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(parent)
    finally:
        os.close(parent)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--spool", required=True, type=Path)
    parser.add_argument("--catalog", required=True, type=Path)
    parser.add_argument("--limit", type=int, default=MAX_ROWS)
    parser.add_argument("--restore-test", action="store_true",
                        help="test the newest completed archive in disposable PostgreSQL")
    args = parser.parse_args()
    if not (args.spool.is_absolute() and args.catalog.is_absolute()):
        parser.error("spool and catalog must be absolute paths")
    if not 1 <= args.limit <= MAX_ROWS:
        parser.error(f"limit must be in 1..{MAX_ROWS}")
    os.umask(0o077)
    daily = args.spool / "daily"
    lock_path = args.catalog.with_name(args.catalog.name + ".lock")
    with lock_path.open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        stamps = newest_dumps(daily, args.limit)
        if args.restore_test and not stamps:
            parser.error("no completed Game logical archive to restore-test")
        prior_tests = load_prior_tests(args.catalog)
        backups = [
            inventory_row(daily, stamp, prior_tests, args.restore_test and i == 0)
            for i, stamp in enumerate(stamps)
        ]
        publish(args.catalog, {"published_at": utc_now(), "backups": backups})
        if args.restore_test and backups[0]["restore_test"]["status"] == "failed":
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

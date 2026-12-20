#!/usr/bin/env python3
"""Read only closed aggregate LCFA evidence from an owned local capacity fixture."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess

OWNER = ('{{index .Config.Labels "com.docker.compose.project"}}|'
         '{{index .Config.Labels "com.oteryn.fullstack.run"}}')
SERVICE = OWNER + '|{{index .Config.Labels "com.docker.compose.service"}}|{{.State.Running}}'
PLATFORM = """SELECT json_build_object(
 'feed_present', EXISTS (SELECT 1 FROM account_character_feed WHERE id=1),
 'epoch_matches', (SELECT COALESCE(watermark_epoch=highest_epoch,false)
                   FROM account_character_feed WHERE id=1),
 'cut_age_s', (SELECT floor(extract(epoch FROM statement_timestamp())-complete_through)::bigint
               FROM account_character_feed WHERE id=1),
 'feed_update_age_s', (SELECT floor(extract(epoch FROM statement_timestamp()-updated_at))::bigint
                       FROM account_character_feed WHERE id=1),
 'snapshots', (SELECT count(*) FROM account_character_snapshots),
 'invalid_snapshots', (SELECT count(*) FROM account_character_snapshots WHERE invalid)
);
"""
GAME = """SELECT json_build_object(
 'outbox', count(*),
 'oldest_age_s', floor(extract(epoch FROM statement_timestamp()) - min(created_at)/1000.0)::bigint
) FROM game_character_account_projection_outbox;
"""

class Refused(Exception):
    pass


def docker(args, sql=None):
    raw = subprocess.run(["docker", "--host", "unix:///var/run/docker.sock", *args],
                         input=sql, text=True, capture_output=True, timeout=5, check=False)
    if raw.returncode:
        raise Refused("local Docker command failed")
    return raw.stdout.strip()


def scope(work, env):
    project, nonce = env.get("COMPOSE_PROJECT_NAME", ""), env.get("FULL_STACK_RUN_NONCE", "")
    if not (re.fullmatch(r"ofs-capacity-[a-z0-9][a-z0-9_-]*", project)
            and re.fullmatch(r"[a-f0-9]{32}", nonce) and env.get("FULL_STACK_E2E") == "1"
            and work.is_absolute() and work == work.resolve() and work.name == project
            and Path(env.get("FULL_STACK_WORK", "")) == work):
        raise Refused("not an owned disposable capacity run")
    d = work.lstat()
    with os.fdopen(os.open(work / "run-nonce", os.O_RDONLY | os.O_NOFOLLOW)) as handle:
        f = os.fstat(handle.fileno())
        if (d.st_uid != os.getuid() or f.st_uid != os.getuid() or (d.st_mode | f.st_mode) & 0o077
                or not stat.S_ISDIR(d.st_mode) or not stat.S_ISREG(f.st_mode)
                or handle.read(34).strip() != nonce):
            raise Refused("capacity work ownership mismatch")
    return project, nonce


def query(run, cid, role, database, sql):
    cmd = ["exec", "-i", cid, "psql", "-XqAt", "-h", "/var/run/postgresql",
           "-v", "ON_ERROR_STOP=1", "-U", role, "-d", database]
    return json.loads(run(cmd, "BEGIN READ ONLY;\nSET LOCAL statement_timeout = '2s';\n" +
                          sql + "COMMIT;\n"))


def probe(project, nonce, run=docker):
    owner = f"{project}|{nonce}"
    if run(["inspect", "--type", "container", "--format", OWNER,
            f"{project}-fullstack-lock"]) != owner:
        raise Refused("capacity lock ownership mismatch")
    ids = {}
    for service in ("platform-pg", "game-pg"):
        out = run(["ps", "--no-trunc", "-q",
                   "--filter", f"label=com.docker.compose.project={project}",
                   "--filter", f"label=com.oteryn.fullstack.run={nonce}",
                   "--filter", f"label=com.docker.compose.service={service}"])
        if (not re.fullmatch(r"[a-f0-9]{64}", out) or
                run(["inspect", "--type", "container", "--format", SERVICE, out]) !=
                f"{owner}|{service}|true"):
            raise Refused("capacity database owner mismatch")
        ids[service] = out
    if len(set(ids.values())) != 2:
        raise Refused("duplicate capacity database")
    database = "portal_e2e_" + hashlib.sha256(project.encode()).hexdigest()[:12]
    p = query(run, ids["platform-pg"], "game_platform_admin", database, PLATFORM)
    g = query(run, ids["game-pg"], "game_admin", "oteryn_node_boot", GAME)
    if (not isinstance(p, dict) or set(p) != {"feed_present", "epoch_matches", "cut_age_s",
                "feed_update_age_s", "snapshots", "invalid_snapshots"} or not isinstance(g, dict)
            or set(g) != {"outbox", "oldest_age_s"} or type(p["feed_present"]) is not bool
            or p["epoch_matches"] not in (True, False, None)
            or any(type(n) is not int or n < 0 for n in
                   (p["snapshots"], p["invalid_snapshots"], g["outbox"]))
            or any(n is not None and type(n) is not int for n in
                   (p["cut_age_s"], p["feed_update_age_s"], g["oldest_age_s"]))):
        raise Refused("invalid aggregate")
    return {"schema": "oteryn.capacity.lcfa.v1", "platform": p, "game": g}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True)
    arg = parser.parse_args()
    try:
        data = probe(*scope(arg.work, os.environ))
    except (OSError, ValueError, Refused, subprocess.TimeoutExpired):
        parser.exit(2, "capacity LCFA aggregate unavailable\n")
    print(json.dumps(data, sort_keys=True))


if __name__ == "__main__":
    main()

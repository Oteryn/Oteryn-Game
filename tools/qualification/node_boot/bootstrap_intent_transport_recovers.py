#!/usr/bin/env python3
"""Exercise node bootstrap against the real Platform after one cancelled intent read."""
import json
import subprocess
import sys
from pathlib import Path

FAULT = """
BEGIN;
SET LOCAL statement_timeout = '10s';
LOCK TABLE character_bootstrap_intents IN ACCESS EXCLUSIVE MODE;
SELECT 'locked';
DO $$
DECLARE
    reader integer;
BEGIN
    LOOP
        PERFORM pg_stat_clear_snapshot();
        SELECT pid INTO reader FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock'
          AND query LIKE 'SELECT i.%FROM character_bootstrap_intents i %';
        IF reader IS NOT NULL THEN
            IF NOT pg_cancel_backend(reader) THEN
                RAISE EXCEPTION 'could not cancel the Platform intent read';
            END IF;
            RETURN;
        END IF;
        PERFORM pg_sleep(0.01);
    END LOOP;
END $$;
COMMIT;
SELECT 'cancelled';
"""


def run(container, report, bootstrap_command):
    database = json.loads(Path(report).read_text())["database"]
    psql = ["docker", "exec", "-i", container, "psql", "-XqAt",
            "-v", "ON_ERROR_STOP=1", "-U", "game_platform_admin", "-d", database]
    with subprocess.Popen(psql, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as locker:
        try:
            locker.stdin.write(FAULT)
            locker.stdin.close()
            if locker.stdout.readline().strip() != "locked":
                return False
            result = subprocess.run(bootstrap_command, check=False, timeout=30)
            cancelled = locker.stdout.read().strip() == "cancelled" and locker.wait() == 0
            print(f"bootstrap_intent_transport_recovers cancelled={int(cancelled)} "
                  f"bootstrap_exit={result.returncode}", flush=True)
            return cancelled and result.returncode == 0
        finally:
            if locker.poll() is None:
                locker.terminate()


if __name__ == "__main__":
    sys.exit(0 if run(sys.argv[1], sys.argv[2], sys.argv[3:]) else 1)

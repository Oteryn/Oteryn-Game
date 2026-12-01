#!/usr/bin/env python3
"""Read stable item custody and currency, and describe exact changes between snapshots."""
import json
import os
from pathlib import Path
import subprocess
import sys


WALLET = """
SELECT jsonb_build_object('coins_available', COALESCE(sum(available_delta), 0),
                          'coins_reserved', COALESCE(sum(reserved_delta), 0))
FROM wallet_entries WHERE account_id = :'account'::uuid;
"""


def query(container, user, database, sql, **bindings):
    args = ["docker", "exec", "-i", "-e",
            "PGOPTIONS=-c default_transaction_read_only=on -c statement_timeout=4000",
            container, "psql", "-X", "-qAt", "-v", "ON_ERROR_STOP=1", "-U", user, "-d", database]
    for name, value in bindings.items():
        args.extend(("-v", f"{name}={value}"))
    result = subprocess.run(args, input=sql, capture_output=True, text=True, timeout=6, check=True)
    return json.loads(result.stdout)


def item_instances(rows):
    if len(rows) > 20_000:
        raise ValueError("item_snapshot_bound_exceeded")
    items = {}
    for row in rows:
        key = row["item_instance_id"]
        if key in items or row["cycle"] or row["lifecycle"] != 1:
            raise ValueError("invalid_item_custody")
        items[key] = {name: row[name] for name in (
            "definition_family", "definition_production_key", "definition_revision_ref", "quantity", "location",
        )}
    return items


def snapshot(game_container, platform_container, platform_database, account, character, world):
    game = query(game_container, "oteryn_node_boot_admin", "oteryn_node_boot",
                 Path(__file__).with_suffix(".sql").read_text(),
                 account=account, character=character, world=world)
    wallet = query(platform_container, "game_platform_admin", platform_database, WALLET, account=account)
    game["items"] = item_instances(game["items"])
    game["balances"].update(wallet)
    return game


def differences(before, after):
    """Return keyed before/after entries, suitable for exact expected-delta assertions."""
    changes = []
    for section in sorted(before.keys() | after.keys()):
        old, new = before.get(section, {}), after.get(section, {})
        for key in sorted(old.keys() | new.keys()):
            if key not in old or key not in new or old[key] != new[key]:
                changes.append({"section": section, "key": key,
                                "before": old.get(key), "after": new.get(key)})
    return changes


def checkpoint(work, phase):
    report = json.loads((work / "portal-report.json").read_text())
    current = snapshot(
        os.environ["GAME_PLATFORM_SNAPSHOT_GAME_CONTAINER"],
        os.environ["GAME_PLATFORM_SNAPSHOT_PLATFORM_CONTAINER"],
        report["database"], os.environ["GAME_PLATFORM_SNAPSHOT_ACCOUNT"],
        os.environ["GAME_PLATFORM_CHARACTER_ID"], report["seed"]["route"]["worldId"],
    )
    baseline = work / "native-inventory-baseline.json"
    if phase == "first_admission":
        baseline.write_text(json.dumps(current))
        return []
    if phase == "relogin":
        return differences(json.loads(baseline.read_text()), current)
    raise ValueError("unknown_checkpoint")


def main():
    prefix = "GAME_PLATFORM_EVIDENCE flow=native_entry step=inventory_currency"
    phase = sys.argv[2]
    try:
        changes = checkpoint(Path(sys.argv[1]), phase)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        print(f"{prefix} result=FAIL cause=snapshot_failed root={phase}/inventory-currency-snapshot")
        # Do not include command arguments or database output in diagnostics.
        print(f"Inventory snapshot failed at {phase} ({type(error).__name__})", file=sys.stderr)
        return 1
    if changes:
        print(f"{prefix} result=FAIL cause=assertion root={phase}/inventory-currency-drift")
        for change in changes:
            print(f"{prefix}_diff result=FAIL cause=assertion root={phase}/inventory-currency-drift detail={json.dumps(change, sort_keys=True)}")
        return 1
    print(f"{prefix} result=PASS cause=none root=none checkpoint={phase}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

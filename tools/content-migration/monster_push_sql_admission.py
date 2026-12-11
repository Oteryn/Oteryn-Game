"""Generate the migration-owned projection of pinned monster-push stack policy."""

import argparse
import re
from collections import defaultdict

from forge_sql_admission import ROOT, active_profiles

MIGRATION = ROOT / "apps/game-server/migrations/3612_monster_item_push.sql"
BEGIN = "-- BEGIN GENERATED MONSTER PUSH STACK PROFILES\n"
END = "-- END GENERATED MONSTER PUSH STACK PROFILES\n"


def generated():
    profiles = defaultdict(list)
    for row in active_profiles():
        if row["admission"]["stack_class"] != "StackCapable":
            continue
        identity = row["production_definition"]
        family, key, revision = (identity[field] for field in
                                 ("family", "production_key", "revision_ref"))
        stack = row["semantics"]["stack"]["value"]
        maximum = stack["stack_max"]["value"]
        native_key = re.fullmatch(r"oteryn:item\.tibia\.i([1-9][0-9]*)", key)
        if (family != "Item" or native_key is None
                or not re.fullmatch(r"definition-r[1-9][0-9]*", revision)
                or stack["stackable"] != {"state": "KNOWN", "value": True}
                or stack["stack_max"]["state"] != "KNOWN"
                or type(maximum) is not int or not 2 <= maximum <= 65535):
            raise ValueError(f"invalid monster push stack profile {key}")
        profiles[revision, maximum].append(int(native_key[1]))
    if not profiles:
        raise ValueError("no monster push stack profiles")

    inserts = []
    for (revision, maximum), ids in sorted(profiles.items()):
        ids.sort()
        lines = ["    " + ", ".join(map(str, ids[i:i + 16]))
                 for i in range(0, len(ids), 16)]
        rows = ",\n".join(lines)
        inserts.append(
            "INSERT INTO game_monster_item_push_stack_profiles\n"
            f"SELECT 'Item', 'oteryn:item.tibia.i' || id, '{revision}', {maximum}\n"
            f"FROM unnest(ARRAY[\n{rows}\n]) AS native(id);\n"
        )
    return (BEGIN + "-- Producer: tools/content-migration/monster_push_sql_admission.py --write\n"
            + "".join(inserts) + END)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    current = MIGRATION.read_text()
    start, end = current.index(BEGIN), current.index(END) + len(END)
    projected = current[:start] + generated() + current[end:]
    if args.write:
        MIGRATION.write_text(projected)
    elif current != projected:
        raise SystemExit("monster push stack profiles differ from the pinned source")


if __name__ == "__main__":
    main()

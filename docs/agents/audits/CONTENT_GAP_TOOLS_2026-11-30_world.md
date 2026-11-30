# Content gap audit — NPCs, world, raids, houses and systems

Early evidence checkpoint for `c942431e12ecf46eda1b2dbd79df1d809b09b321`. Scope follows the repository's Global source universe and the pinned Crystal and Canary donors. Classification and gameplay tracing are in progress.

| Domain item | In-scope total | Implemented | REAL | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| House catalogue records | 995 | 995 | 0 | — | — | — |
| Crystal traversal correction cohort | 4 | 4 | 0 | — | — | — |

These are check-specific denominators. House entries passed the catalogue check. Gameplay and donor parity are separate audit questions.

## Tools run

| Command | Output summary |
|---|---|
| `python3 -B tools/content-schema/npc-authoring/validate_npc.py tools/content-schema/npc-authoring/samples/bundles/{canary,crystal}` | `16/16 bundles valid` |
| `python3 -B tools/content-schema/npc-authoring/convert_placements.py --check` | Exit success, silent. |
| `python3 -B tools/content-migration/raid_catalogue.py --check` | `raid catalogue check: ok` |
| `python3 -B tools/content-schema/house-authoring/build_catalogue.py --check` | `ok (995 houses, 2 files)` |
| `python3 -B tools/content-schema/world-authoring/crystal_traversal.py --check` | Exit success, silent. |
| `python3 -B tools/content-schema/world-authoring/validate_world_metadata.py` | `PASS world metadata families` |

Traversal cohort count from the checker module:

```sh
python3 -B tools/content-schema/world-authoring/crystal_traversal.py --check && python3 -B -c 'import sys; sys.path.insert(0,"tools/content-schema/world-authoring"); import crystal_traversal as t; print(f"Crystal traversal check: {len(t.donor_transitions())} corrections current")'
```

`Crystal traversal check: 4 corrections current`

# Creatures and bosses content-gap audit

Partial baseline. Audited Game tree `c942431e12ecf46eda1b2dbd79df1d809b09b321`. Scope is Tibia 15.30 Global with Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446`, and the retained source universe. Dashes denote pending classification.

| Domain item | In-scope total | Implemented | REAL gaps | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Creatures | — | — | — | — | — | — |
| Bosses | — | — | — | — | — | — |
| Static spawn points | — | — | — | — | — | — |
| Loot | — | — | — | — | — | — |
| Bestiary entries | — | — | — | — | — | — |
| Bosstiary entries | — | — | — | — | — | — |

## Evidence

The spawn conversion check reconciles the retained baseline and the requested Crystal pin. The index records active declarations, held groups, encounter-held points and unsupported delta points. Held boss points require an encounter and reward check before classification. The client tables measure source observations and the lever census measures candidate layouts.

## Tools run

| Command | Summary |
|---|---|
| `git rev-parse HEAD` | `c942431e12ecf46eda1b2dbd79df1d809b09b321` |
| `python3 tools/content-census/stage_staticdata_creatures_bosses_quests.py --check` | `staticdata creatures/bosses/quests staging check: ok (12 files)` |
| `python3 tools/world-bundle-compiler/convert_spawns.py --check --verify-delta-xml /tmp/raud-creatures/crystal/data-global/world/world-monster.xml && printf 'spawn conversion and pinned Crystal delta check: PASS\n'` | `spawn conversion and pinned Crystal delta check: PASS` |
| `python3 tools/content-schema/encounters/import_boss_levers.py --source-root /tmp/raud-creatures/crystal --native-profiles content/creatures/definitions/spell-native-profiles.json --output /tmp/raud-creatures/boss-levers.json` | `{"records": 59, "complete_literal_layouts": 45, "output_sha256": "5fa3dfd07ed11647db7465ad2da33d170cf580b3b3c6a5f21a0494ea3d5d2f46"}` |
| `python3 tools/content-migration/refresh_season_creature_inventory.py --check` | `PASS source-qualified seasonal Creature, schedule, Bestiary and raid pins` |

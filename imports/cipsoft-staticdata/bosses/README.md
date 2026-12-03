# CipSoft client staticdata: Bosses (Global client 2026-12-01)

Source observations of the 453 bosses in the owner-provided December Global client file
`staticdata-174bb6cf...dat` (`content/assets/files/`, pinned by SHA-256 in `manifest.json`).
Nothing here is an Oteryn identity or gameplay definition; no content directory is populated.

Each record has `source_id` (unique client id), `source_index`, `staticdata_sha256` (SHA-256 of its
raw protobuf record), `name`, `look` (raw look sub-message kept verbatim as hex, not decoded) and raw integer `f4`. The script rejects unknown fields, wrong wire types, duplicate ids and
count mismatches.

**Inferred:** top-level field 5 is the boss table. `f4` is a 0/1 flag (439 zeros, 14 ones); its meaning is unknown.

Regenerate or verify with `python tools/content-census/stage_staticdata_creatures_bosses_quests.py [--check]` (one script for `creatures/`,
`bestiary-classes/`, `bosses/`, `quest-lines/`; it reuses the wire reader of
`tools/content-census/stage_staticdata_houses_achievements.py`).

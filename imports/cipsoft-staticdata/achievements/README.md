# CipSoft client staticdata: Achievements (Global client 2026-12-01)

The 380 achievement records come from the owner-provided December Global
client file `staticdata-174bb6cf...dat` under `content/assets/files/`,
pinned by SHA-256 in `manifest.json`.

Each record has `source_id` (unique client id), `source_index`, `name`,
`description`, `grade` and `staticdata_sha256` (SHA-256 of its raw protobuf
record). The source record carries exactly these four fields; the script
rejects any other shape. Names are inferred from content: field 4 takes only
the values 1, 2 and 3 (286/85/9), matching the achievement grade tiers.

Regenerate or verify with
`python tools/content-census/stage_staticdata_houses_achievements.py [--check]`
(shared with `../houses/`; see its README for the rejection rules).

Read the shards listed in `manifest.json` for the December snapshot. The
stager also regenerates `achievements-00000-00367.json` from the 15.30
snapshot for the historical achievement catalogue and TibiaWiki join.

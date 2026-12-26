## Compare committed content

Run from the repository root. The second revision defaults to `HEAD`. The tool
reads committed blobs with `git show` and leaves your checkout untouched.

```sh
python3 tools/content-migration/content_diff.py origin/main --limit 10
python3 tools/content-migration/content_diff.py HEAD~1 HEAD --kind creatures --kind loot --json
```

Repeat `--kind` to select from `items`, `creatures`, `loot`, `spells`, `npc-shops`,
`npc-dialogue`, `quests`, `callbacks`, `spawns` and `map-regions`. By default all
keys are shown. A positive `--limit` caps each sorted group of added (`+`),
removed (`-`) and changed (`~`) keys per kind. JSON groups changes by key and
field path. Arrays compare by index. A missing field omits that side of the
`old`/`new` pair, preserving explicit `null` values. Map regions include area
records and placement paths with index metadata and binary Git blob IDs.

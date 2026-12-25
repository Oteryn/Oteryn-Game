# Kill objectives

The native kill objectives of the Quest catalogue, one row per transition, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem. A new file adds rows: files are read in name order, and rows in the order written.

```json
{
  "schema": 1,
  "rows": [
    {
      "kind": "objective",
      "transition": "oteryn:quest-transition/<name>",
      "quest": "oteryn:quest.<name>",
      "phase_track": "oteryn:quest-progress/<name>/phase",
      "phase_before": 1,
      "phase_after": 1,
      "creature": "oteryn:creature.<name>",
      "counter": { "track": "oteryn:quest-progress/<name>/kills", "maximum": 2 },
      "minimum": [32580, 31635, 4],
      "maximum": [32600, 31655, 4]
    }
  ]
}
```

`kind` is `objective` (an authored kill objective) or `party_hunt` (a Spike tier, credited to the eligible party). `minimum` and `maximum` are inclusive `[x, y, floor]` bounds. `counter` is optional and `note` records the source.

The Elvenbane phase track and its phase effect stay in `quest/kill_objectives.rs`. A row of another Quest declares its own `phase_track`, with 1 for both `phase_before` and `phase_after`: the stage only gates the kill.

A row decides a transition that saved Characters hold by definition hash, so do not change or remove a row of a published Quest. An unknown kind or field, a key with a wrong prefix, a counter `maximum` of 0, reversed bounds, a phase other than the one described above and a transition written twice are refused with the file name.

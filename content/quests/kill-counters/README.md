# Kill counters

The fixed native kill counters, one row per counted creature, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem. A new file adds rows: files are read in name order, and rows in the order written. The counters are visited in that order.

```json
{
  "schema": 1,
  "rows": [
    {
      "kind": "counter",
      "transition": "oteryn:quest-transition/native-kills/<name>",
      "creature": "oteryn:creature.<name>",
      "quest": "oteryn:quest.<name>",
      "track": "oteryn:quest-progress/<name>/kills",
      "gate": "oteryn:quest-progress/<name>/phase",
      "maximum": 10
    }
  ]
}
```

The counter fields are those of the authored world-death objectives (`native-death-objectives.json`), without `world_change`. A counter is credited while `gate` is at its stage and `track` is below `maximum`.

`kind` selects the rule:

- `counter`: an ordinary lethal counter.
- `fugue`: the death also settles the Kesar mission; `track` and `gate` must be that mission.
- `great_dragon_hunt`: a hunt inside the source areas of the Great Dragon Hunt, credited before the explorer is searched. It needs `credits_party`.
- `phase_settlement`: a terminal death that only the shared encounter admission captures. It sets `track` to `maximum` from the stages in `settles_from` (`[first, last]`, both included), which only this kind has.

Optional fields: `authored_stage` (`counter` rows only), `death_area` (`minimum` and `maximum` as `[x, y, floor]`), `credits_party` (awarded to the eligible roster at the moment of death), `organisms_task` (the Dangerous Depths organisms track only) and `note` (the source of the counter).

A row decides the definition of its transition, which saved Characters hold by hash, so do not change or remove a row of a published Quest. An unknown kind or field, a key with a wrong prefix, a `maximum` of 0, a bad area or `settles_from`, a flag that its kind does not read, and a transition written twice are refused with the file name.

Some counters are not here: the regional hunting tasks (`quest/grizzly_adams/regional_tasks.rs`), the world change journal counters, the authored world-death objectives and the kill stages of authored bindings have their own sources.

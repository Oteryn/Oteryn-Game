# Definition predecessors

Saved Characters may still hold an earlier definition of a changed Quest. A row chooses how the loader rebuilds that definition, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem. A Quest has one row, in one file.

```json
{
  "schema": 1,
  "rows": [
    { "quest": "oteryn:quest.threatened_dreams_quest", "binding": "extends_definition" }
  ]
}
```

A row has at least one of these fields:

- `binding`: what the authored binding of the Quest keeps of the definition before it. Without it, the earlier definition is dropped.
  - `"extends_npc_programs"`: NPC programs already wrote the tracks. Every earlier definition stays, with the defaults that the new tracks admit.
  - `"keeps_npc_defaults"`: the NPC programs stay, with their defaults of absent tracks.
  - `"extends_definition"`: the definition before the binding, with its initial track values as defaults.
  - `"extends_definition_without_defaults"`: the same, but absent tracks stay absent.
  - `{ "extends_stage": "s1" }`: the binding was published with this stage and its track only.
- `before_quest_binding`: the staging definition before the Quest's binding, without the added `track`, `world_callback` and `rewards` (with their value markers). Each may be left out, not all of them.
- `rules_without_completion`: `true` when the published NPC rules had no completing rule.
- `before_death_objective`: the Quest was published without this death `objective`. `tracks` and `transitions` list what came with it. `had_claim_set` says whether the published Quest had its claim set.

A row never enters a definition hash. It decides which saved hashes are accepted, so do not change a row of a published Quest. An unknown Quest, stage, track, transition or objective, a `binding` of a Quest without one and a repeated Quest are refused with the file name. A definition that these forms cannot rebuild needs Rust.

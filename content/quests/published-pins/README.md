# Published pins

Saved Characters hold the definition hash of the Quest they were written under. These rows name the published hashes that a changed definition still accepts, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem. A new file adds rows: files are read in name order, and rows in the order written.

```json
{
  "schema": 1,
  "rows": [
    { "kind": "source_route", "quest": "oteryn:quest.spike_task", "saved": "<64 lowercase hex digits>" }
  ]
}
```

Each row has a `kind`, a `quest`, the hashes or keys of its kind and an optional `note` on how they were measured (with `quest_definition_hashes`):

- `citation_refresh`: `refreshed` hashes differ from `published` only by citations and are saved as `published`.
- `gameplay`, `authored_gameplay`: while `current` is active, the `previous` definitions stay accepted. `authored_gameplay` rows are applied when the authored bindings are attached.
- `native_gameplay`: a `gameplay` row of the native route, which is also loaded without authored bindings.
- `daily`, `token_exchange`: the same, for the daily and the token exchange Quests. `token_exchange` pins were measured on main and the reviewed exchange catalogue.
- `content_train_successor`: the pin `unit` of one train unit resolves to the integrated `train` definition, and stays a valid predecessor of its Quest.
- `npc_snapshot`: while `active` is active, `saved` and `replacement` keep the absent-track defaults of the NPC snapshot.
- `hunt_wrath`: a `gameplay` row of the hunt and Wrath Quests.
- `quest_slice`: a binding only added `added_tracks` (may be empty) and `added_transitions` to the Quest. While all those transitions are loaded, the definition without the additions stays accepted.
- `daily_npc`: while `active` is active and the NPC snapshot of the Quest is `current_npc`, `previous` stays accepted with the snapshot's absent-track defaults, without `added_tracks`.
- `source_route`: `saved` stays accepted while the Quest has another definition. The first rows were measured on main 3e09916423, before the donor routes attached new tracks and transitions.

A row never enters a definition hash. It decides which saved hashes are accepted, so do not change or remove a row of a published Quest. An unknown kind or field, a Quest key outside `oteryn:quest.`, a track or transition key with a wrong prefix or written twice in a row, a `quest_slice` without transitions, a hash that is not 64 lowercase hex digits, an empty hash list and a repeated row are refused with the file name.

Pins that one rule in Rust needs on its own stay in `quest/published_quest_pins.rs`.

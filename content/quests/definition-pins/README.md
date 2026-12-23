# Definition pins

Saved Characters may still hold an earlier definition of a changed Quest. These rows give the fixed hashes of such definitions, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem. Files are read in name order, and rows in the order written.

```json
{
  "schema": 1,
  "rows": [
    { "kind": "npc_rules", "quest": "oteryn:quest.grave_danger_quest", "hash": "<64 lowercase hex digits>" }
  ]
}
```

Each row has a `kind`:

- `npc_rules`: a `hash` of the `quest` from before its NPC rules changed their completion metadata. It is accepted while the Quest is loaded.
- `reward_extension`, `full_outfit_reward`, `source_reward`: a `hash` from before later reward content, the full-outfit reward branches or the source reward changes. It is accepted once per Quest, with no absent-track default.
- `published_reward`: a published `hash`, accepted while the Quest has another definition. `defaults` gives the values of the tracks that the published definition did not have.
- `outfit_source_action_track`: a `track` (no `quest` or `hash`) that the Outfit source actions added after the earlier reward definitions.

A row never enters a definition hash. It decides which saved hashes are accepted, so do not change or remove a row of a published Quest. An unknown kind or field, an invalid Quest key, a hash that is not 64 lowercase hex digits and a repeated row are refused with the file name.

Pins that one rule in Rust needs on its own stay in Rust with that rule.

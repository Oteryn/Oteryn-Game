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

A row never enters a definition hash. It decides which saved hashes are accepted, so do not change or remove a row of a published Quest. An unknown kind or field, an invalid Quest key, a hash that is not 64 lowercase hex digits and a repeated row are refused with the file name.

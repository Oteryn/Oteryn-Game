# World contributions

Callbacks that take one Item from a Character and credit one unit to a shared World counter, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem.

```json
{
  "schema": 1,
  "rows": [
    {
      "quest": "oteryn:quest.steamship_world_change",
      "callback": "oteryn:quest-reward/authored/steamship/donation",
      "item": "oteryn:item.tibia.i12600",
      "counter": { "steamship_coal": { "npc": "oteryn:npc.junkar_thais" } }
    }
  ]
}
```

- `"awash_coal"`: a World use of the Item on one map object, with its `position` and `appearance`.
- `"steamship_coal"`: a repeatable NPC delivery, with its `npc`.

The callback itself stays in `../authored-bindings/`. A row must match a bound callback exactly: one Item, no reward, no personal progress. An unknown callback, a wrong Quest, NPC or placement and a repeated row are refused with the file name. The two counters are the ones that the durable World owner credits; a third one needs Rust.

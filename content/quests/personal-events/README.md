# Personal policy of shared world events

What a Character can do personally in a shared world event, one row per Quest, in `r4_<name>.json` files. Use lowercase ASCII letters, digits, and underscores in the filename stem.

```json
{
  "schema": 1,
  "rows": [
    {
      "quest": "oteryn:quest.authored.kingsday_mini_world_change",
      "personal": { "unavailable": { "source": "crystal:<commit>:data-global/lib/core/storages.lua", "line": 1888 } }
    }
  ]
}
```

- `"personal"`: `{"unavailable": {...}}` when the donor has no personal mission, `{"shared_world_only": {...}}` when only the World event exists (both with the donor file and line that show it), or `"counter"` when a counter helper tracks the Quest.
- `"counter_helper"`: the helper Quest whose guarded completion completes this Quest. Required with `"counter"`. Hive Born is unavailable and still has a helper.
- `"offered_callbacks"`: NPC callbacks of the Quest that stay offered although the donor has no personal mission.

A row grants no progress. A Quest without a row has no policy and follows the ordinary rules. An unknown Quest, helper or callback and a repeated Quest or helper are refused with the file name.

Donor notes: Orockle's mission dialogue is commented out (`npc/orockle.lua:56-70`). The Chyllfroest Tinder Box (`actions_reward.lua:11-16`) is a separate Item cooldown. Down the Drain has no NPC offer; its reset-bound journal and spawn deaths are admitted by the canonical writer.

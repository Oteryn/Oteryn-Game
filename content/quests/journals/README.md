# Quest journals

Place the journals of one Quest in one `r4_<name>.json` file. Use lowercase ASCII letters, digits, and underscores in the filename stem. Each row names tracks of its own Quest or of its `"parent_quest"`; a key that already has a journal is refused. A row with `"replaces_source": true` takes over the source document's journal of that key, which has no start and no mission or is excluded; one with `"replaces_bound_source": true` takes over a source journal that has either, with all its missions. A row that finds no such journal is refused. The start and each mission's range stay inside the declared bounds of the track.

A row with `"parent_quest"` shows a part of that Quest and needs no definition of its own: the journal is completed when every mission is done, and also listed when any mission is.

A row with `"projected": true` shows an account grant instead of Character progress. Its tracks are the ones that durability projects (`crystal_warlord::TRACKS`), each 0 or 1, and no Quest declares them. The journal is completed when every mission's track is at its last value.

A mission is done at `"end_value"`, or from `"done_from"` when its range goes on after that value.

A mission gives its text in exactly one form:

- `"stages"`: one row per value of the range, `{"value": 1, "text": "..."}` or `{"value": 1, "pieces": [...]}`. Every value of the range needs a row. `{"value": 1, "blank": true}` states that the mission shows no text at that value; a mission needs at least one text. The last value may lie one past the track's maximum when it is blank, so that the mission never reads as completed.
- `"text"`: one plain text for the whole range.
- `"pieces"`: one text for the whole range that shows counters.
- `"moves_from"`: the texts of the mission with the same name and range in the source journal of the named Quest, which then no longer shows that mission. The tracks stay the row's own.

Pieces are joined in order without separators. A piece is `{"text": "..."}`, `{"track": "..."}` (the track's value) or `{"percentage": {"track": "...", "total": 18}}` (the value as a whole percentage of the total, which is at most the track's maximum). Their tracks belong to the row's Quest or its parent:

```json
{
  "name": "Ghost Rats dismissed",
  "track": "oteryn:quest-progress/authored/a_pirate_s_death_to_me/rats",
  "start_value": 0,
  "end_value": 3,
  "pieces": [
    { "track": "oteryn:quest-progress/authored/a_pirate_s_death_to_me/rats" },
    { "text": "/3." }
  ]
}
```

A Quest made of World callbacks, NPC callbacks, greetings and a journal registers from entry files and no Rust source: `../npc-callbacks/`, `../world-callbacks/` (with `"provenance": "authored"` for an Oteryn-authored Quest), this directory and, for a new NPC greeting, `../../dialogues/quests/`.

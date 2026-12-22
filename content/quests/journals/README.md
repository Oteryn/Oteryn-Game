# Quest journals

Place the journals of one Quest in one `r4_<name>.json` file. Use lowercase ASCII letters, digits, and underscores in the filename stem. Each row names tracks of its own Quest; a key that already has a journal is refused. Every value of a mission's range needs a text, and the start and the range stay inside the declared bounds of the track.

A Quest made of World callbacks, NPC callbacks, greetings and a journal registers from entry files and no Rust source: `../npc-callbacks/`, `../world-callbacks/` (with `"provenance": "authored"` for an Oteryn-authored Quest), this directory and, for a new NPC greeting, `../../dialogues/quests/`.

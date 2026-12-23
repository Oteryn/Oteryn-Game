# Ordinary NPC talk

The NPC crate embeds every `r4_<name>.json` of this directory (`crates/gameplay/npc/build.rs`).
`r4_ordinary.json` holds the current rows. A new `r4_<name>.json` file adds NPCs; each NPC has one
row across all files. The loader is `crates/gameplay/npc/src/npc_talk/ordinary.rs`, and an invalid
document (unknown role or field, duplicate NPC, a key without `oteryn:npc.`) refuses the boot with
the file name.

A row has `npc`, a `roles` list and optional text fields:

| Field | Meaning |
| --- | --- |
| `greetings` | Words that open a conversation instead of `hi`, `hello`, `hail`. |
| `opening` | `greet`, `farewell`, `topic`, `keywords` that beat every other rule. `{name}` in `greet` is the NPC name. |
| `native_opening` | The same, only for a native quest caller. |
| `late_opening` | The same, used when the NPC has no reward contact copy. |
| `endgame_greeting` | Greeting of a source-qualified finale speaker. |
| `reward_greet`, `reward_keywords` | Greeting and literal topics beside a reward contact. |
| `held_offers` | Items whose sell offer is held. |
| `trade_keyword` | A word that opens trade beside `trade` and `offers`. |
| `dark_trails` | `greet`, or `greet_reply` and `farewell_reply` ids in `content/dialogues/quests/dark-trails.json`. |
| `lore_topics`, `lore_greeting` | Topics and greeting of a `lore_contact`. |
| `greet_override` | Replaces the composed greeting. |
| `source` | Provenance that the `revision` lists name. |

The roles are the `Role` enum of the loader.

`catalogue_revision` includes the keys of the `literal_shop_focus` rows in file and row order, and
the texts that the `revision` lists name, in their order. Reordering either changes the revision.

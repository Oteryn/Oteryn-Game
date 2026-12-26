# Quests that need no Rust

What an ordinary Quest can state in data files, what still needs Rust, and how its
journey test works. The task record is `OTV2-20261221-quest-content-modules`.

## Rule (owner, 2026-12-22)

Rust holds mechanics with typed parameters; Quest keys, NPCs, positions and stages are JSON
only. A Quest PR has no `.rs` file. A mechanic PR adds the kind, its schema, its journey step
and one pilot document, when a Quest needs it. Old Quests move in batches, each proven by
an identical registry capture.

A test in the `quests` crate (`quest_key_literals_tests.rs`) counts the Quest, progress and
transition key literals of each production source against
`crates/gameplay/quests/tests/fixtures/quest_key_literals.txt`. A new file or a higher count
fails: put the key in an entry file. A lower count fails too: lower the number, so that the
list only shrinks. Comments and inline tests count; `*_tests.rs` and `tests/` do not.

## Entry files

In step 1 an ordinary Quest is made of World callbacks, NPC callbacks with their
tracks, NPC offers, plain greetings, journals, authored bindings, claim sets, native
counterparts, native deaths and native reward callbacks, each in an entry file. These
still need Rust:

- a new original definition shard: `ORIGINAL_SHARDS` in
  `quest/authored_bindings/embedded.rs`. More records in the existing shard need only
  its `record_count` raised;
- a new `DeathObjective` document: list in `quest/death_objectives.rs:279`;
- standalone lowered state: one embedded `missions/quest-state.json`
  (`quest/loader.rs:30`);
- supplemental NPC rules: list and program filter in `quest/npc_rules.rs:560`. A
  schema 2 rule file named `quest-authored-*` is found by the build;
- a conditional greeting: selector in `npc/src/quest_greetings.rs:109`;
- a native counterpart on a World row with only `oteryn-authored:` sources:
  `quest/world_callbacks/counterparts.rs:92` parses the row again in the donor mode,
  which refuses those sources;
- a changed definition of a published Quest: its predecessor pin.

1. The World entry loader accepts an optional top-level `"provenance": "authored"`
   and then applies the existing authored rules. The hand-listed source documents
   refuse the field, so authored rows cannot enter the pinned source registry. A written
   `null` is refused in both.
2. New directory `content/quests/journals/`: `r4_<name>.json` holds typed journal
   rows (key, title, kind, start, missions). A mission has one text per stage value, or
   one text for its whole range; either can be made of pieces that show a track's value or
   percentage. A row must name admitted tracks of its own Quest and stay inside their
   bounds, and every value of a mission's range needs a text or `"blank": true`. A key that
   already has a journal is refused. Only a row with `"replaces_source": true` takes over a
   source journal, one that has no start and no mission; `"replaces_bound_source": true`
   takes over one that has either. Each must find its journal. A journal that shows a part of
   another Quest names it in `"parent_quest"` and may use its tracks; `"done_from"` marks a
   mission done before the end of its range. `"projected": true` shows account grants, on
   tracks that `durability` projects; a new projection needs Rust. `"moves_from"` takes a
   mission with its texts out of the source journal of another Quest. Errors name the file,
   those of the shared title and text bounds included.
3. `npc` reads the same `npc-callbacks` entries, and greeting entries from
   `content/dialogues/quests/`, through the shared generator, as `quests` does. An entry
   greeting also opens an NPC known only through the native contacts that the boot passes,
   such as an authored binding. A hand-listed greeting still needs a reward contact, and an
   NPC's own single greeting line still wins over the quest greeting. A `greeting_words`
   alias without a letter or digit is refused. Such an NPC talks as a quest contact, so
   Wyda, who has literal lore topics, would lose them with an entry greeting.
   An invalid contact or greeting document fails the boot: `bind_source_voices`, which the
   boot calls on every new talk book, returns `VoiceError::QuestDocument` with the file
   name. The boot error itself says only `NPC source voices`. That each entry greeting has
   a contact is checked in `quests` (`npc_keys.rs`), because `npc` has no direct
   dependency on it and cannot see the native contacts.
4. Registry totals become the exact existing total plus the entry rows, which the tests
   read from the content directories, not from the packed data. Only `map_use` and
   `step_in` stages of a binding entry are World rows. The lowered tracks are compared as an
   exact key set: `tests/fixtures/embedded_tracks.txt` (`quests`) and the tracks that the
   entries name. A sum cannot work, because an entry may only read a track, or may create
   one by an NPC storage write without a declaration. A new hand-listed track is one
   sorted line there. No assertion is loosened.
5. `content/quests/personal-events/` holds the personal policy of a shared world event: absent
   donor mission, World event only or counter, the counter helper, and the NPC callbacks that
   stay offered. An invalid row fails the boot; a Quest without a row has no policy.
6. `content/quests/world-contributions/` holds the callbacks that take one Item and credit one
   of the two known World counters. A new counter needs Rust in `durability`.
7. `content/quests/definition-predecessors/` chooses how the loader rebuilds an earlier
   definition that saved Characters still hold, one row per changed Quest. The rows never
   enter a definition hash. A definition that the forms cannot rebuild needs Rust.
8. `content/quests/published-pins/` holds the published definition hashes that a changed
   definition still accepts (citation refreshes, predecessors, quest slices,
   pre-NPC defaults and train successors).
9. `content/quests/kill-counters/` holds the fixed native kill counters and, per row, their
   rule. A new rule kind needs Rust.
10. `content/quests/kill-objectives/` holds the native kill objectives and the Spike party hunts.
11. Each with its own README: `content/quests/definition-pins/`, `mechanic-tables/`, `hunting-tasks/`, `shared-progress/`,
    `shared-world-tracks/`, `personal-world-programs/`, `npc-programmes/`, `npc-source-custody/`
    and `classic-talk/`, and `content/npcs/voice-lines/`.

Hand lists of existing Quests keep their order: it is a precedence.

## Which shapes are covered

Which Quests ship with only a test in Rust:

| Quest shape | Only a Rust test? |
|---|---|
| World step or use, NPC accept and report, tracks, offer, plain greeting, journal with per-stage or fixed texts | yes, both pilots |
| Original Quest as a binding: NPC talk and carried use | yes, by design; definition in the existing original shard |
| Imported Quest as a binding with existing stage kinds and donor or canonical sources | yes, if its shape passes the validators |
| NPC rule programme, schema 2, `quest-authored-*` | yes, by design |
| Repeated word or position in several stages of one Quest | yes in one binding record; no as entry rows |
| Counter mission | yes, with a text piece that shows the counter |
| World stage with only `oteryn-authored:` sources inside a binding | no; make it a World entry |
| World entry that shares a track with a binding | not traced |
| Selected tool with a new effect or key | no, closed list in `dispatch` |
| Personal guardian or area kill (`DeathObjective`) | no, the list is in Rust |
| New World effect, conditional greeting, supplemental rule file, new precedence | no |
| Changed definition of a published Quest | no, its predecessor pin is a save decision |

"By design" was read in the code, not tried with a real Quest.

## Journey documents

`tools/content-schema/quest-authoring/journeys/<name>.json` states the start, the NPC
cells, the steps and the end of one Quest. Its header sets `coverage`: `journey` for the
whole Quest, or `slice` for a part. An optional `level` above 1 brings the Character to that
level before the start, through the durable experience writer. It must be a level that the
Quest or one of its callbacks requires, and a Quest above level 1 needs it.

- Ten step kinds: `step`, `walk`, `use`, `take`, `key`, `claim`, `talk`, `kill`, `seed`,
  `travel`.
- `{"take": [x, y, floor], "gives": [item]}` picks one item up from the map. A callback of the
  Quest must ask for that item, and from that place when it names one.
- `"after": [{"say": ..., "reply": ...}]` on a `talk` says one or two opening words first, on
  the same connection, so that the topic of the NPC is still open for the last words. An
  opening word that writes state is refused: it needs its own step.
- `"carries": [{"item": ..., "quantity": ...}]` in the header gives the Character items before
  the start. A callback of the Quest must ask for each, and none may be part of its rewards.
  `"takes": [items]` on a step states what leaves the backpack. An item that goes without it
  fails the step.
- `{"kill": creature, "count": n}` defeats the creature so many times beside the player, through
  the native death and its reward drain. A counter of the Quest must name the creature and need
  at least that many, and each kill must add a receipt. State the counter in `tracks`.
- The last step is a claim, a talk that expects `ok`, or a step, walk or use whose callback
  completes the Quest. The runner does it once more before and after a login, and the
  durable state must stay the same.
- `"again": line` in `end` is the answer of an NPC that thanks for the last talk once more
  instead of refusing it. The durable state must still stay the same.
- Loader and rules: `support/quest_journey_document_fixtures.rs`. `quest_journey_documents.rs`
  checks every document without a database and has a bad document for each static rule.
- Runner: `support/quest_journey_runner_fixtures.rs`. It checks receipts, items, tracks,
  completion, position, journal and refusals itself. A document cannot switch a check off.
- 32 fixed slices run the documents, selected by a hash of the file name, so a new document
  edits no `.rs` file. `OTERYN_QUEST_JOURNEY=<name>` with `quest_journey_document_selected`
  plays one, and the documents are read at run time, so an edit needs no rebuild.
- A `journey` document counts as coverage. It only adds: a generic data journey of the same
  Quest still runs, so the count there stays. The reward
  claim scenarios take fluid and charges from a document when they have no row of their own.
- A journey runs the entry of its Quest. A `reward_only` Quest has none when its source has
  only a way and claims, and any Quest has none when a reward completes it, if nothing else
  declares a track of it. Then the walk and its claims are the whole journey.
- One step that writes all progress of the Quest and completes it needs no entry before it.
- A Quest is premium when its definition or one of its callbacks is, and then the Character is.
- Pilots: `geomancer` (journey), `windward_survey` (slice), `orc_shaman_quest` (a journey
  without an entry), `darashia_dragon_quest` (level 40), `hydra_egg_quest` (ends on a use, with
  a map item), `rapier_quest` and `small_sapphire_quest` (the reward completes the Quest) and
  `small_health_potion` (a topic, with an item handed in) and `newhaven_quest` (kills). The Rust test
  `windward_survey_room` stays. Next: Ghoul Room, Quarry Survey and Labyrinth Supplies, then
  a PR with two documents and no `.rs` file.

Limits of the runner:

- A last step, walk or use that also moves the player elsewhere is refused.
- Each `talk` opens its own connection, so a topic lives only within one step. An NPC with several published cells is refused.
- An outfit, addon or achievement reward is not checked, so it does not count as earned.
- A killed creature stands beside the player and dies from one hit. It does not fight, and the
  spawns of the map are not placed.
- The repeat uses a new command; the original command is not replayed.
- After login only claims beside the player are tried again.
- After login the backpack is read from PostgreSQL, not from the client's inventory view.

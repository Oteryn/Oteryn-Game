# OTV2-20261221-quest-content-modules

```yaml
task_id: OTV2-20261221-quest-content-modules
title: Make an ordinary Quest a data-only change
mode: IMPLEMENT
status: implementing
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-qjd
issue: 1622
pr: null
base_sha: 3dc7c9cd74db8d465a3c58a2b7c02dec08e6e8fe
head_sha: null
final_head_sha: null
final_head_frozen_at: null
owner: content lane (S5)
created_at: 2026-12-21T21:20:00Z
updated_at: 2026-12-22T02:21:00Z
execution_policy: continuous_progress
owned_paths:
  - crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/
  - crates/gameplay/quests/
  - crates/gameplay/npc/
  - content/quests/
  - content/dialogues/quests/
  - docs/agents/tasks/active/OTV2-20261221-quest-content-modules.md
  - docs/reference/quest-journey-coverage.md
  - tools/content-schema/cosmetics-authoring/s06_population.py
  - tools/content-schema/quest-authoring/
  - tools/content-schema/world-authoring/banner_survey_room.py
  - tools/content-schema/world-authoring/test_banner_survey_room.py
public_contracts: []
depends_on: []
blocks: []
cross_repository_coordination_id: null
external_repositories: []
```

## Outcome

The owner asked on 2026-12-21 for content that is really modular and approved
starting with this design and step 1; the approved order is below. ADR-0019
(*Change-impact objective*) already asks that a data-only change be a new Content
revision. No ADR changes here.

## Evidence (step 1 base f807b679a4a6)

- #3788 added one small Quest: three JSON files and eight Rust files. Three are
  production edits: `quest/log/loader.rs`, `quest/reward_callbacks.rs` and
  `quest/world_callbacks.rs`. Five are tests or fixtures: `quest/loader.rs`,
  `resolved_world.rs`, `embedded_tests.rs` and two `dispatch` files.
- PC measurements of the `dispatch` lib test build. Another session shared the CPU
  during part of the run, so absolute times may be inflated.

  | build | `CARGO_INCREMENTAL=0` | `CARGO_INCREMENTAL=1` |
  |---|---|---|
  | full, cold | 694 s | rustc OOM at about 47 GB |
  | full, one test edit | 571 s | - |
  | full, one Quest JSON edit | 672 s | - |
  | shard 1/6, one Quest JSON edit | 346 s | 75 s (fill 319 s) |
  | `cargo check`, one Quest JSON edit | - | 32 s |

- Per-entry registration exists: `generate_r4_entries`
  (`crates/gameplay/quests/build_authored_bindings.rs`) embeds every
  `r4_<name>.json` of a listed directory in sorted order. Nine files used it on the
  base. `quests` packs World, NPC and native reward callbacks, bindings, claim sets,
  counterparts and native deaths; `dispatch` packs only `npc-offers`.

## What forced a Rust edit for a new Quest on the base

1. World callbacks: entries parse in the donor mode, which also admits canonical
   and some qualified native sources. A purely Oteryn-authored row needs
   `parse_with_provenance(.., true)`, reachable only from the hand list.
2. Journal: a survey-style Quest needs a Rust function in `quest/log/loader.rs`. Only
   some families, such as the World-change journals, already come from data.
3. NPC talk: `crates/gameplay/npc/src/npc_talk.rs` keeps its own hand lists
   `REWARD_CALLBACKS` and `REWARD_GREETINGS` and does not read entries.
4. Unit tests assert whole-registry totals, so each Quest edits them.

## Step 1: an ordinary Quest touches no Rust source file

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
   rows (key, title, kind, start, missions, per-stage text). A row must name an
   admitted track of its own Quest and stay inside its bounds, and every value of a
   mission's range needs a text. A key that already has a journal is refused. Errors
   name the file, those of the shared title and text bounds included.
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
5. Pilot: move Windward Survey and Quarry Survey to entries and delete their Rust
   registrations and journal functions.

Hand lists of existing Quests stay in place. Their order is a precedence, so they
are not re-sorted here.

## Step 2: one ownership check and file names in errors

Base `3dc7c9cd74`. No row, field or order changes, so every definition hash must stay.

1. `composed_capture_tests.rs` writes each active definition hash, before and after the
   published mapping, and the ordered composed row keys, to compare two commits.
2. Loader errors name the binding, NPC, reward, World, counterpart, claim set or native
   death file. A repeated Quest or transition names both binding files.
3. `refuse_shared_events` (`quest/authored_bindings/shared_events.rs`) compares every
   binding row with the whole composed registry: shared events outside a reviewed pair
   list, a shared mount or outfit, and one tool on one target definition.

Enabled at boot. `shared_event_pairs.txt` holds the 110 pairs of the shipped documents,
written by the capture test, which also compares it. A Quest PR never adds a line.

Which Quests ship with only a test in Rust:

| Quest shape | Only a Rust test? |
|---|---|
| World step or use, NPC accept and report, tracks, offer, plain greeting, per-stage journal | yes, both pilots |
| Original Quest as a binding: NPC talk and carried use | yes, by design; definition in the existing original shard |
| Imported Quest as a binding with existing stage kinds and donor or canonical sources | yes, if its shape passes the validators |
| NPC rule programme, schema 2, `quest-authored-*` | yes, by design |
| Repeated word or position in several stages of one Quest | yes in one binding record; no as entry rows |
| Counter mission | yes for a small range, one text per value |
| World stage with only `oteryn-authored:` sources inside a binding | no; make it a World entry |
| World entry that shares a track with a binding | not traced |
| Selected tool with a new effect or key | no, closed list in `dispatch` |
| Personal guardian or area kill (`DeathObjective`) | no, the list is in Rust |
| New World effect, conditional greeting, supplemental rule file, new precedence | no |
| Changed definition of a published Quest | no, its predecessor pin is a save decision |

"By design" was read in the code, not tried with a real Quest.

## Invariants and checks

- Durable: characters store `definition_hash` per Quest and
  `published_quest_pins.rs` holds the published predecessors. Every definition hash
  must be identical before and after. A changed hash stops the task.
- The composed callbacks, reward callbacks, tracks, journals and NPC greetings must
  be equal before and after the pilot move, order included where order is observed.
- Moved reward rows go to the tail: entries follow the hand lists. World rows are
  sorted by key, so they do not move. No other registered row shares an event with
  the four moved NPC rows, so selection is the same.
- Any digest over the NPC source lists must not change while entries are empty. The
  pilot changes the NPC `catalogue_revision` once, on purpose: its two NPC documents
  were in no `npc` list before. No conversation line changes.
- Red then green: a test that builds the registries from entry documents only
  (authored World row, NPC reward, journal, greeting). It fails on the base.
- Negative: duplicate key, unknown field, unknown track and authored provenance in
  a hand-listed document are refused.
- No SQL, wire, protocol or `dispatch` production change. The PostgreSQL journeys of
  both pilot Quests must pass unchanged.

## Consumers

`quests` registries are read by `dispatch`, `durability` and `game-server` through
the existing accessors, whose signatures do not change. `npc_talk` is read by
`dispatch`. S5 owns both edited crates.

## Known gaps

- **Overlap with bound callbacks.** Entry rows are checked for a shared event against
  the embedded rows only (`reward_callbacks.rs:1789`, `world_callbacks.rs:1574`).
  Rows of `authored-bindings` are added later and only the keys are compared
  (`reward_callbacks.rs:1486`, `authored_bindings.rs:699`). An entry for Neris Vale
  with topic 0 and `survey` loads beside Drift Watch; when both are eligible neither
  is selected (`accepts_npc_match`, `unique_eligible`). The gap existed before.
  Step 2 has the check; it closes the gap when the boot calls it.
- **BLOCKER for the first deploy that changes the served Content revision.** It is
  independent of step 5. Such a deploy strands existing Characters. The operator sets
  `readiness.content_revision` in `node.toml`; it is not derived from content. The boot
  loads the Quests under it (`channel_boot.rs:293`) with no earlier journal revision
  (`log/loader.rs:595`). A Quest stores the revision it started under
  (`quest_state/writer.rs:1946`, `:3142`), so after a change an unfinished Quest leaves
  the log (`log.rs:488`). Progress stops too: the writer refuses a Character whose own
  revision differs (`writer.rs:1727`), and the database keeps that revision immutable
  (`0022_character_name.sql:77`). Step 1 changes neither the value nor a deploy
  file. But `preprod-topology.toml:45` and `:71` name it `game.<GAME_COMMIT_12HEX>`, to
  be filled in at deploy time, so a deploy of any new commit that refreshes the token,
  this one included, hits the blocker.

## Order of work (approved by the owner on 2026-12-21)

This replaces the earlier step order.

1. This step.
2. Close the gaps: one compose-and-validate path over the whole Quest document set,
   including overlap with `authored-bindings`, plus the still-Rust kinds that recur.
3. Quest tests as data. The pilot is the remaining Quests of the journey-test batch.
4. Write Quests.
5. Load Quests from a verified pack at boot. Last, and only when Quests must ship
   without a server build. Only this removes the compile time.

Done for 1 to 3: the PR of an ordinary Quest contains no `.rs` file, tests included,
and its journey passes on PostgreSQL. Creatures, Items and a `dispatch` split are not
authorised.

## Step 3: a Quest journey is a JSON document

`tools/content-schema/quest-authoring/journeys/<name>.json` states the start, the NPC
cells, the steps and the end of one Quest. Its header sets `coverage`: `journey` for the
whole Quest, or `slice` for a part.

- Eight step kinds: `step`, `walk`, `use`, `key`, `claim`, `talk`, `seed`, `travel`.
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
- Pilots: `geomancer` (journey) and `windward_survey` (slice). The Rust test
  `windward_survey_room` stays. Next: Ghoul Room, Quarry Survey and Labyrinth Supplies, then
  a PR with two documents and no `.rs` file.

Backlog of the runner (Codex round 1, P2):

- The last step can only be a claim or a talk; a Quest that finishes on a step or use cannot be a document.
- Each `talk` opens its own connection, so a multi-turn topic is lost, and an NPC with several published cells is refused.
- The repeat uses a new command; the original command is not replayed.
- After login only claims beside the player are tried again.
- After login the backpack is read from PostgreSQL, not from the client's inventory view.

Backlog of the reviews of the joined branch (P2):

- Toothless Tim's `yes` at topic 3482 has two callbacks that differ only in the creation sex,
  so the talk is refused as ambiguous. Smaralda's two `join` rows can both qualify. Both are
  older content defects that the pair list made visible.
- The server boot reports only `quest state catalogue` for a refused overlap.
- The pair list test compares bytes, so it fails on a CRLF checkout.

## Rule for later Quests (owner, 2026-12-22)

Rust holds mechanics with typed parameters; Quest keys, NPCs, positions and stages are JSON
only. A Quest PR has no `.rs` file. A mechanic PR adds the kind, its schema, its journey step
and one pilot document, when a Quest needs it. A later test refuses new Quest keys in
production Rust. Old Quests move in batches, each proven by an identical registry capture.

## Validation

- Step 3 on `6fca718783`: format, check and Clippy (`-D warnings`, every PostgreSQL shard
  mounted) pass. Both pilot documents play through on PostgreSQL, the second login included.
  Four wrong copies (item, end track, missing `at`, track after a refused talk) each fail with
  the file and the step. The other journey and chest cases run on the same head; their result
  is on the PR. `tools/ci/pg_test_durations.json` cannot mark an estimate, so the new tests
  are absent until they are measured.
- Step 2: the composed capture (hashes and row keys) and the whole registry dump are identical
  between the capture base `6f6b51d51f` and `607b50c0f3`. All 1,198 `quests` tests pass on
  `318d40514d`.
- Step 1 items 1 to 5 are written. Nothing was compiled in the authoring container, and
  the commit after the last fixture capture not at all before CI.
- Captured with `OTERYN_QUEST_CAPTURE` and committed: `quest_entry_pilot.txt` (`quests`)
  and `npc_entry_pilot.txt` (`npc`) on the base, and `embedded_tracks.txt` (`quests`,
  2,781 lines: the last total, 2,789, less the eight tracks that the entries name).
- An entry-only Quest (World step-in, NPC accept and report with a new track, offer,
  greeting, journal) was traced through every whole-registry assertion in `quests`, `npc`
  and `dispatch`. Each takes its rows from the entry files or compares only named rows.
  `quest-journey-coverage.md` must be generated again for a new Quest.
- `banner_survey_room.py`, its test and `quest-journey-coverage.md` follow the renamed
  files. The coverage test was already red on the base.
- `test_reward_greeting_ownership.py` and `s06_population.py` read the Rust lists and now
  also read the entry files, and refuse a name that the packer refuses. The output of
  `s06_population.py` is the same either way, but its committed manifest is stale on the
  base, so `test_s06_population` is red there too. No workflow runs it, and it is not
  refreshed here.

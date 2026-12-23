# OTV2-20261221-quest-content-modules

```yaml
task_id: OTV2-20261221-quest-content-modules
title: Make an ordinary Quest a data-only change
mode: IMPLEMENT
status: implementing
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-fixt
issue: 1622
pr: null
base_sha: 0eab3aba75
head_sha: null
final_head_sha: null
final_head_frozen_at: null
owner: content lane (S5)
created_at: 2026-12-21T21:20:00Z
updated_at: 2026-12-22T21:30:00Z
execution_policy: continuous_progress
owned_paths:
  - apps/game-server/src/lifted_tests/auto/halloween_hare_postgres.rs
  - apps/game-server/tests/support/advanced_character_fixture.sql
  - apps/game-server/tests/support/owned_house_fixture.sql
  - crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/
  - crates/gameplay/quests/
  - crates/gameplay/npc/
  - content/quests/
  - content/npcs/talk/
  - content/dialogues/quests/
  - docs/agents/tasks/active/OTV2-20261221-quest-content-modules.md
  - docs/reference/quest-journey-coverage.md
  - tools/content-migration/source_relocations.py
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

The durable description (entry files, covered shapes, journey documents, the rule for later
Quests) is `tools/content-schema/quest-authoring/data-only-quests.md`.

## Step 1: Quests register from data files

Merged in #4130; its evidence and measurements are in that PR. World and NPC callbacks,
greetings and journals load from `r4_<name>.json` entries. Pilots: Windward Survey and
Quarry Survey.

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

## Step 3: a Quest journey is a JSON document

Merged with step 2 in #4133: loader, runner and 32 fixed slices. Pilots: `geomancer`
(journey) and `windward_survey` (slice).

Backlog of the reviews of the joined branch (P2):

- Toothless Tim's `yes` at topic 3482 has two callbacks that differ only in the creation sex,
  so the talk is refused as ambiguous. Smaralda's two `join` rows can both qualify. Both are
  older content defects that the pair list made visible.
- The server boot reports only `quest state catalogue` for a refused overlap.
- The pair list test compares bytes, so it fails on a CRLF checkout.

## Step 4: Quest identity leaves production Rust

Rule approved by the owner on 2026-12-22: Quest keys, NPCs, positions and stages live only in
JSON. A Quest PR has no `.rs` file; a PR for a new mechanic adds the kind, its schema, its
runner step and one pilot document. Older Quests are moved too, so there is one standard.

This part moves 50 journal files, the predecessor choices of changed Quests, the
personal event policies and the World coal contributions to entry files, and adds the journey documents that the runner can
play. `quest_key_literals_tests.rs` refuses a new Quest key literal in production Rust; its list
names the 141 files that still hold some.

The 11 tests that failed on PostgreSQL after #4133, and their result on the runners at
`ddb90ebe3d`:

| Test | Result | Cause of the failure |
|---|---|---|
| `quest_catalogue_chests_a_m_…_slice_4_of_8`, `…_slice_6_of_8` | pass | the WSL clock stepped back during the run |
| `…_every_supported_…_slice_1`, `_15`, `_20_of_24` | pass | chest fixtures without the state a player has |
| `quest_journey_documents_slice_01` | pass | not established |
| `quest_catalogue_chests_qchk8_strong_potions_…` | pass | chest fixture |
| `quest_catalogue_chests_qchk4_beregar_…` | pass | fixture character without Premium |
| `quest_journey_allowlist_entries_still_occur` | pass | obsolete rows |
| `quest_data_journeys` | fail | all 24 journeys complete; the test expected 23. Corrected after the run |
| `compiled_native_quest_journeys_postgres` | fail | red on staging before this change too. The join is corrected. It now stops at Pilgrimage of Ashes `s2`: that stage advances when the blessing is bought, and the driver only talks. Open: the driver must buy it |

### Test fixtures after the heavy run of 2026-12-22

Run 51066551458 failed 134 cases of this lane (houses, Quest tracks, type rows and mixed
Quest cases). The fixtures now follow the current rules: saved Quest progress has a receipt,
an owned house takes over the registered vacant row, and a blessing is bought. Open:

- `p01_reset_replays_after_lost_commit_ack` and `srx3_soulpit_native_use_scope`: product
  defects in charm progression and in the activity return, for the server lane.
- `a4_invisible` (no-logout tile): the pinned World document has no such tile.
- `panpipe_journey`, `w15dq_monk_pilgrimage`, `srx3_symbol`, `srx3_spite_actual`: cause not
  established.

### Tables moved from Rust to JSON in the same PR

Published pins, kill counters and kill objectives (`content/quests/`) and ordinary NPC talk
(`content/npcs/talk/`), each with a README. The dump of the whole talk book, 11.6 MB with
`catalogue_revision`, is byte-identical between `fbd9129753` and `483b2cfcea`. Two ratchet
tests refuse new Quest and NPC keys in production Rust.

## Invariants and checks

- Durable: characters store `definition_hash` per Quest and
  `content/quests/published-pins/` holds the published predecessors. Every definition hash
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

## Known gaps

- **Overlap with bound callbacks.** Entry rows are checked for a shared event against
  the embedded rows only (`reward_callbacks.rs:1789`, `world_callbacks.rs:1574`).
  Rows of `authored-bindings` are added later and only the keys are compared
  (`reward_callbacks.rs:1486`, `authored_bindings.rs:699`). An entry for Neris Vale
  with topic 0 and `survey` loads beside Drift Watch; when both are eligible neither
  is selected (`accepts_npc_match`, `unique_eligible`). The gap existed before.
  Step 2 closes the gap: the boot calls its check.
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

## Validation

- Remaining tables to JSON, fail-closed loaders, boot checks and the shields' off-hand
  group: read and script-compared only, not compiled before CI.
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
- An entry-only Quest was traced through every whole-registry assertion in `quests`, `npc`
  and `dispatch`: each takes its rows from the entry files or compares only named rows.
  `quest-journey-coverage.md` must be generated again for a new Quest.
- `banner_survey_room.py`, its test and `quest-journey-coverage.md` follow the renamed
  files.
- `test_reward_greeting_ownership.py` and `s06_population.py` read the Rust lists and now
  also read the entry files, and refuse a name that the packer refuses. The output of
  `s06_population.py` is the same either way, but its committed manifest is stale on the
  base, so `test_s06_population` is red there too. No workflow runs it, and it is not
  refreshed here.

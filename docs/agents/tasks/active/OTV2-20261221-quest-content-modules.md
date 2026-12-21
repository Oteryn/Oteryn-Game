# OTV2-20261221-quest-content-modules

```yaml
task_id: OTV2-20261221-quest-content-modules
title: Make an ordinary Quest a data-only change
mode: IMPLEMENT
status: implementing
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-qmod
issue: 1622
pr: null
base_sha: f807b679a4a6cdae64dd37fcef5c09265601fc8d
head_sha: null
final_head_sha: null
final_head_frozen_at: null
owner: content lane (S5)
created_at: 2026-12-21T21:20:00Z
updated_at: 2026-12-21T21:45:47Z
execution_policy: continuous_progress
owned_paths:
  - crates/gameplay/quests/
  - crates/gameplay/npc/
  - content/quests/
  - content/dialogues/quests/
  - docs/agents/tasks/active/OTV2-20261221-quest-content-modules.md
public_contracts: []
depends_on: []
blocks: []
cross_repository_coordination_id: null
external_repositories: []
```

## Outcome

The owner asked on 2026-12-21 for content that is really modular and approved
starting with this design and step 1. Later steps are direction only; each needs
its own go-ahead. ADR-0019 (*Change-impact objective*) already asks that a data-only
change be a new Content revision. No ADR changes here.

## Evidence (base SHA above)

- #3788 added one small Quest: three JSON files plus edits to five production Rust
  files: `quest/loader.rs`, `quest/log/loader.rs`, `quest/reward_callbacks.rs`,
  `quest/world_callbacks.rs` and `quest/admission_binding/resolved_world.rs`. In
  `quest/loader.rs` and `resolved_world.rs` the edit is in their test modules.
- PC measurement of the `dispatch` lib test build: cold 694 s, one test edit 571 s,
  one Quest JSON edit 672 s. Another session shared the CPU, so the absolute times
  are inflated. With `CARGO_INCREMENTAL=1` rustc was OOM-killed at about 47 GB.
- Per-entry registration exists: `generate_r4_entries`
  (`crates/gameplay/quests/build_authored_bindings.rs`) embeds every
  `r4_<name>.json` of a listed directory in sorted order. Nine files use it.

## What still forces a Rust edit for a new Quest

1. World callbacks: entries parse with donor provenance only. An Oteryn-authored
   Quest needs `parse_with_provenance(.., true)`, reachable only from the hand list.
2. Journal: an authored Quest needs a Rust function in `quest/log/loader.rs`.
3. NPC talk: `crates/gameplay/npc/src/npc_talk.rs` keeps its own hand lists
   `REWARD_CALLBACKS` and `REWARD_GREETINGS` and does not read entries.
4. Unit tests assert whole-registry totals, so each Quest edits them.

## Step 1: an ordinary Quest touches no Rust source file

1. The World entry loader accepts an optional top-level `"provenance": "authored"`
   and then applies the existing authored rules. The hand-listed source documents
   refuse the field, so authored rows cannot enter the pinned source registry.
2. New directory `content/quests/journals/`: `r4_<name>.json` holds typed journal
   rows (key, title, kind, start, missions, per-stage text). A row must name an
   admitted track; a key that already has a journal is refused with the file name.
3. `npc` reads the same `npc-callbacks` entries, and greeting entries from
   `content/dialogues/quests/`, through the shared generator, as `dispatch` does.
4. Registry totals become the exact existing total plus the count of entry rows
   parsed independently from the entry files. No assertion is loosened.
5. Pilot: move Windward Survey and Quarry Survey to entries and delete their Rust
   registrations and journal functions.

Hand lists of existing Quests stay in place. Their order is a precedence, so they
are not re-sorted here.

## Invariants and checks

- Durable: characters store `definition_hash` per Quest and
  `published_quest_pins.rs` holds the published predecessors. Every definition hash
  must be identical before and after. A changed hash stops the task.
- The composed callbacks, reward callbacks, tracks, journals and NPC greetings must
  be equal before and after the pilot move, order included where order is observed.
- Any digest over the NPC source lists must not change while entries are empty.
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

## Later steps (not authorised here)

2. Load Quest data at boot from a digest-verified pack, fail closed, with the
   published hashes as data. This is what removes the compile time; step 1 does not.
3. Ordinary journeys as scenario data under ADR-0007; rollback and fault tests stay
   in Rust.
4. The same route for Creatures and Items.
5. Replace one-off Quest code with generic mechanics when it is touched. Splitting
   `dispatch` needs an ADR-0022 change and is out of scope.

## Validation

- Step 1 items 1 to 5 are written. Nothing was compiled in the authoring container;
  `rustfmt --check` of the changed files is clean.
- Pending on the PC: capture the pilot fixtures on the base, then the `quests` and
  `npc` tests, clippy and the PostgreSQL journeys of both pilots. The two
  `quest_entry_pilot` tests are red until `tests/fixtures/quest_entry_pilot.txt`
  (`quests`) and `tests/fixtures/npc_entry_pilot.txt` (`npc`) are captured on the base
  with `OTERYN_QUEST_CAPTURE`.
- The `npc` catalogue revision covers entry texts. It is unchanged without entries, so
  it changes once with the pilot's two NPC entries, as with any NPC content change.
- Needed before landing, outside the owned paths:
  `tools/content-schema/world-authoring/banner_survey_room.py` names
  `world-callbacks/windward-survey.json`, and its test matches `windward-survey`. Both
  need the new file name; with that change its 16 tests pass, without it they fail.
- Also outside the owned paths: `docs/reference/quest-journey-coverage.md` must be
  regenerated with `quest_journey_coverage.py`. Its test runs in the Quest authoring
  workflow and is already red on the base (shifted test lines).

# OTV2-20261205-megalomania-flood-remains

```yaml
task_id: OTV2-20261205-megalomania-flood-remains
type: mechanic
title: Clear encounter remains on Megalomania Flood
mode: IMPLEMENT
status: implementing
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: codex/soul-war-flood-staging-20261205
issue: 1622
pr: null
base_sha: 687d13cbe00103205c0ef84a1dde2e50dcac6cee
head_sha: null
final_head_sha: null
final_head_frozen_at: null
owner: Oteryn staging coordinator
created_at: 2026-12-05T19:30:00Z
updated_at: 2026-12-05T19:36:17Z
execution_policy: continuous_progress
owned_paths:
  - apps/game-server/migrations/3608_megalomania_flood_remains.sql
  - crates/gameplay/dispatch/src/gameplay_transport/monster_ai_cycle.rs
  - crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle.rs
  - crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx3_megalomania_step.rs
  - crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx3_megalomania_step/flood.rs
  - crates/gameplay/dispatch/src/gameplay_transport/soul_war_callbacks.rs
  - crates/gameplay/dispatch/src/gameplay_transport/soul_war_callbacks/megalomania.rs
  - crates/gameplay/dispatch/src/gameplay_transport/soul_war_callbacks/white.rs
  - crates/gameplay/durability/src/durability/creature_source_items.rs
  - crates/gameplay/durability/src/durability/creature_source_items/megalomania_flood.rs
  - docs/agents/tasks/active/OTV2-20261205-megalomania-flood-remains.md
public_contracts: []
depends_on: []
blocks: []
cross_repository_coordination_id: null
external_repositories: []
```

## Acceptance and authority

The staging audit identified physical Necromantic Remains that survive white floor creation. The original Oteryn change removes one same-generation encounter corpse per grounded arena cell when the native Flood creates white ground. The active Instance and pinned room qualify the write. A receipt keyed to the original boss Think makes retry precede any new item selection. Item custody stays with the existing Encounter ground ledger and its deferred guards.

| Behaviour | Oteryn implementation | Hosted qualification |
|---|---|---|
| First Flood commits physical cleanup before it publishes white ground | Original `i33984` corpse MINT, bounded arena and native Think occurrence | `srx3_megalomania_flood_remains_postgres` |
| Retried acknowledgement preserves the next original and unrelated corpse | Original receipt reconciliation before tile selection and a one-shot same-Think scheduler wake | Same case with an interruption at the committed Item boundary |
| Lethal Green defeat during the Flood acknowledgement gap settles victory | The exact dead boss releases only its unpublished Flood handoff and the Think batch finishes through its normal owner | `srx3_megalomania_flood_does_not_strand_victory_postgres` |

The scope preserves existing Malice callbacks, ordinary drops and Player STEP behavior.

## Authority and recovery

| Invariant | Current evidence | Rejected change |
|---|---|---|
| Boss, encounter, room and content identity | Current actor and pinned room, native content and Map scope | A different boss, room, map or content |
| Ground custody and Instance liveness | SQL owner fence, stable same-Instance Ground and original corpse MINT | A different Instance or generation, ordinary drop, or unrelated item |
| Once per original native Think | Same scoped immutable physical receipt before current tile reads | A repeated write after losing the original acknowledgement |

The mounted regression exercises the direct write and retained replay after commit. Hosted execution and independent review remain pending. The existing fences and new SQL guard cover foreign Instance and generation bindings. This packet does not contain a second live Instance fixture.

## Validation

- Rustfmt 1.100.0 on modified Flood code, `git diff --check`, migration SQL and PL/pgSQL syntax parsing, governance validation, 135 governance helper tests and the dispatch test shard partition passed.
- Hosted PostgreSQL and exact-head review pending. Run `cargo test --locked -p oteryn-gameplay-dispatch --all-features --lib srx3_megalomania_flood_ -- --nocapture` with routed PostgreSQL and require both executed markers.
- The next action is hosted native Flood qualification on the coordinator-owned candidate.

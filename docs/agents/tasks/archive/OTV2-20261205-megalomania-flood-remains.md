# OTV2-20261205-megalomania-flood-remains

```yaml
task_id: OTV2-20261205-megalomania-flood-remains
type: mechanic
title: Clear encounter remains on Megalomania Flood
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: codex/soul-war-flood-staging-20261205
issue: 1622
pr: 3792
base_sha: 687d13cbe00103205c0ef84a1dde2e50dcac6cee
head_sha: null
final_head_sha: null
final_head_frozen_at: null
owner: Oteryn staging coordinator
created_at: 2026-12-05T19:30:00Z
updated_at: 2026-12-05T21:29:07Z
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
  - docs/agents/tasks/archive/OTV2-20261205-megalomania-flood-remains.md
public_contracts: []
depends_on: []
blocks: []
cross_repository_coordination_id: null
external_repositories: []
```

## Acceptance and authority

The staging audit identified physical Necromantic Remains that survive white floor creation. The original Oteryn change removes one same-generation encounter corpse per grounded arena cell when the native Flood creates white ground. The active Instance and pinned room qualify the write. A receipt keyed to the original boss Think makes retry precede any new item selection. Item custody stays with the existing Encounter ground ledger and its deferred guards.

## Reference parity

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

The mounted regression exercises the direct write and retained replay after commit. The existing fences and new SQL guard cover foreign Instance and generation bindings. This packet does not contain a second live Instance fixture.

## Validation

- `python tools/agents/validate_governance.py` — pass.
- `python -m unittest discover -s tools/agents/tests` — pass, 135 tests.
- `git diff --check` — pass.
- `cargo fmt --all -- --check` with Rust 1.100.0 on source head `a01f8930be5514475290362e5a4f9fc511ce8cd8` — pass.
- `python tools/repository/check_dispatch_pg_shards.py 398 --units-separate --test <exact test>` — pass on the hosted runner for the selected dispatch archive.
- `cargo +1.100.0 rustc --locked -p oteryn-gameplay-dispatch --test oteryn-gameplay-dispatch --message-format=json-render-diagnostics -- -C debuginfo=0 -C codegen-units=256` — pass on the hosted runner for source head `a01f8930be5514475290362e5a4f9fc511ce8cd8`.
- Hosted dispatch executable `gameplay_transport::monk_save::postgres_tests::srx3_megalomania_step::flood::srx3_megalomania_flood_remains_postgres --exact --test-threads=1 --nocapture` — pass, 1 passed, 0 failed, 0 ignored in 16.33 s. Emitted `SRX3_MEGALOMANIA_FLOOD_POSTGRES_CASE_EXECUTED`.
- Hosted dispatch executable `gameplay_transport::monk_save::postgres_tests::srx3_megalomania_step::flood::srx3_megalomania_flood_does_not_strand_victory_postgres --exact --test-threads=1 --nocapture` — pass, 1 passed, 0 failed, 0 ignored in 14.01 s. Emitted `SRX3_MEGALOMANIA_FLOOD_VICTORY_POSTGRES_CASE_EXECUTED`.

Both native cases ran against routed PostgreSQL on source head `a01f8930be5514475290362e5a4f9fc511ce8cd8`. [Hosted runtime job](https://github.com/Oteryn/Oteryn-Game/actions/runs/47569648842/job/145829291091)

The focused W11 Node Boot comparison on earlier head `1fd77750378bca54a44556d2673ff519bde59ca5` failed before encounter entry in `W11.full/fixture-release` with transport error `E1051` and no client frame. The server reported `join_prepare_failed` in the session phase and `root_not_ready`. [Node Boot job](https://github.com/Oteryn/Oteryn-Game/actions/runs/47569025191/job/145832450956)

## Review and closeout

- Independent source review found a P1 in which an unacknowledged Flood could hold the original Think batch after a lethal Green hit. The repair lets the exact dead owner release its unpublished Flood handoff. The hosted victory case covers copied death completion and one durable Soul War reward entitlement. No unresolved P0 or P1 remains from the source review.
- The coordinator will record the final frozen head and its exact-head checks in the staging PR.
- Merge commit/result: squash merge of #3792 into `staging` (pending).
- Ownership release follows the staging gate. [Staging PR #3792](https://github.com/Oteryn/Oteryn-Game/pull/3792)

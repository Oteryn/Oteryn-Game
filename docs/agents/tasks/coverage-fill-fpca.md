# Coverage fill fix package

## Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`.

### f-c04

- Kept `crates/session/src/session_exchange.rs`. Decode the existing negotiated spell-refusal payload so a refusal completes the indexed spell exchange. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` failed with `ActorSpell(Malformed)` with the decoder change removed.
- Open in [Bugs found by coverage tests](#bugs-found-by-coverage-tests). The server still omits protection-zone detail from indexed cast refusals.
- Verification. The indexed cast replay and all 360 session library tests passed. `cargo check --all-targets` passed for `oteryn-session`, `oteryn-client-runtime`, and `oteryn-gameplay-dispatch`.
- All 5 local PostgreSQL cases passed. The premium cast returns `Rejected` on the wire when the projection is missing. A current projection with `value: false`, supplied through the native access-owner test port, returns `NotAvailable`. Both paths preserve resources. The fixture qualifies the world-item room to reach the existing soul gate and seeds the already-admitted premium state before the strike snapshot.
- The first C04 push followed a zero-test run after the fixture changed partitions. The PostgreSQL count above comes from the rerun with all five completion markers.

### f-c05

- Kept `crates/gameplay/spell/src/spell/find_person_execution.rs`. Normalize both floor conventions before locating another player. The PostgreSQL case `exiva_reports_distance_and_floor_boundaries_and_withholds_protected_locations` reproduced “below you” before the fix and passed with “above you” after it.
- All-targets check passed for client, spell, and dispatch. All 6 PostgreSQL cases, 2 client replays, and 3 existing Find Person tests passed.

### f-c06

- Kept `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. Allow Intense Healing rune 3152 to resolve an explicit caster target so the normal healing and access checks apply. `healing_rune_restores_health_once_and_fences_the_old_controller` returned `TargetIllegal` before the fix and `Committed` afterward, with the exact heal and charge assertions passing.
- All-targets check passed for client and dispatch. All 7 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.

### f-c13

- Kept `crates/gameplay/entities/src/carrier/runtime_actor_companion.rs` and `crates/gameplay/spell/src/spell/companion_lifecycle.rs`. Named summons use the first matching active registration when the name is ambiguous. The generic lookup retains its ambiguity check.
- Kept `crates/gameplay/spell/src/spell/spell_presentations.rs`. Resolve the authored teleport alias to the existing teleport effect so a named summon can qualify its presentation.
- `native_summon_charges_once_and_refuses_cap_illegal_species_and_no_room` failed independently with `TargetIllegal` without the lookup fix and with `Rejected` without the cue fix. It passed with both fixes.
- All-targets check passed for client runtime, dispatch, entities, and spell. All 9 PostgreSQL cases, 1 client replay, 21 existing spell tests, and 45 existing companion runtime tests passed.
- Open in [Bugs found by coverage tests](#bugs-found-by-coverage-tests). Visibility frames lack companion ownership or cast correlation for otherwise indistinguishable familiar appearances.

### f-c16b

- Kept `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. Refuse Paralyze on an immune creature before committing the rune charge. `paralyze_refuses_an_immune_creature_without_spending_a_charge` returned `Committed` before the fix and passed with `TargetIllegal` and no charge or receipt afterward.
- All-targets check passed for client and dispatch. All 6 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.

### f-c16c

- Kept `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs` and `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs`. Publish the existing magic-blue cue at the appropriate position after a committed Animate Dead or Convince Creature cast. `animate_corpse_tile_creates_owned_skeleton_and_retires_body` and `convince_exact_entity_at_species_mana_and_last_summon_slot` timed out waiting for the cue before the fix and passed its exact effect and position assertions afterward.
- Reverted the low-mana refusal fix in `crates/gameplay/spell/src/spell/companion_lifecycle.rs` and `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs` and removed `convince_one_mana_short_preserves_creature_and_charge`. The fix added a variant to the public `CompanionExecutionError` enum. The open refusal discrepancy is in [Bugs found by coverage tests](#bugs-found-by-coverage-tests).
- All-targets check passed for client, dispatch, and spell. All 11 retained PostgreSQL cases, 2 client replays, 9 existing dispatch tests, and 15 existing companion lifecycle tests passed. The existing dispatch tests ran in a narrow local partition after the primary partition exceeded the Cloud memory limit. The temporary test-module configuration was removed before the PostgreSQL run and commit.

### Package verification

- Ran `cargo fmt --all` and verified `cargo fmt --all --check`.
- Clippy passed with `-D warnings` for client, client runtime, session, dispatch, entities, and spell.
- Rechecked the C04 crates with `cargo check --all-targets` and `CARGO_BUILD_JOBS=2` on the final integrated tree. Dispatch checks and PostgreSQL builds used local partitions to stay within the Cloud memory limit.

- The four room fixtures use the existing room installer. Both dispatch bundle gate tests passed in a narrow local partition. The temporary test selection was removed before commit.
- Both shard modes matched their complete test inventories with zero duplicates. Test source sizes below exclude shared support. The staging comparison uses `f0f2db01c9277b6d82d637c70cd818c876461706`.

| Mode | Ref | Shard 1 | Shard 2 | Shard 3 | Shard 4 |
| --- | --- | ---: | ---: | ---: | ---: |
| 3 shards | Package | 5.003 MB | 5.088 MB | 5.088 MB | |
| 3 shards | `origin/staging` | 4.928 MB | 5.013 MB | 5.013 MB | |
| 4 shards, separate units | Package | 0.289 MB | 4.991 MB | 4.991 MB | 4.991 MB |
| 4 shards, separate units | `origin/staging` | 0.291 MB | 4.916 MB | 4.916 MB | 4.916 MB |

## Bugs found by coverage tests

### C04 spell casting

- With presentation capability 23 and the wire result `08 0a 10 06` (Rejected, ProtectionZone), the client should complete the cast exchange and show refusal feedback. It returned `SessionError::ActorSpell(Malformed)` because the legacy decoder rejected field 2. Fixed in `262535a9daa68a08b14f6df8203eaebb12da5140` at `crates/session/src/session_exchange.rs:443`.

- **NOT FIXED**. An indexed spell refused by a protection zone should return `Rejected` with `ProtectionZone` when capability 23 was selected. The dispatch result encodes only `Rejected` because it always uses the legacy result encoder at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:260`. A repair would change the refusal bytes emitted by the server, which is outside the authorized fixes.

### C05 production defects

- `crates/gameplay/spell/src/spell/find_person_execution.rs:210` at the base misread native floor -6 relative to caster floor -7. Expected “Fixture Watcher is above you.” Actual “Fixture Watcher is below you.” Fix commit `1de4b3f8214a24ab2ff13caae3bd159a7ed45249`. The real PostgreSQL parity case passed after the fix.

### C06 Runes and conjuring

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:112` — Intense Healing rune 3152 with an explicit self entity should heal an eligible caster and return `RequirementNotMet` when level or magic level is too low. Spell preparation returned `TargetIllegal` for the caster in both cases. Fixed in `4507ee977b04ad64b6b2c2f2a7df7e6232a3b273`.

### C13

- `crates/gameplay/spell/src/spell/companion_lifecycle.rs:489` expected a named Rat cast to select the first active registration, create one owned Rat, and charge 200 mana. The two active Rat registrations made the generic name lookup ambiguous, and the live route returned `TargetIllegal`. Fix commit `48e944eed9d9c9f60d6c73aea973352cc75a76d5`. The final PostgreSQL case confirmed one owned Rat, one acquisition receipt, and one 200-mana debit.
- `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs:440` expected the named summon teleport effect to qualify before settlement. The cast returned `Rejected` because the effect resolved to `UnqualifiedSource`, even after the Rat name resolved. Fix commit `497a5af454f1d03a1f904dbc564b92b4bf671f95`. The same case reached `Cast` with the cue restored.
- NOT FIXED `crates/protocol-oteryn/src/world_spatial_entities.rs:168` expected authoritative frames to identify which visible familiar belongs to the casting player. They carry entity identity, generation, and appearance, with no master identity or cast correlation. Two indistinguishable simultaneous appearances cannot be attributed from those frames. A fix requires a wire change.

### C16b Paralyze rune

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:922` — Expected `TargetIllegal` with no charge or receipt for a creature immune to paralysis. The admitted entity-target USE returned `Committed`. Fix `550ff6278e5c341642a4997208007e9ff0b91b01`.
  Before the fix the PostgreSQL case failed with `left: Committed` and `right: TargetIllegal`. After the fix it printed `POSTGRES_CASE_COMPLETED paralyze_refuses_an_immune_creature_without_spending_a_charge`.

### C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The capture loop forwards only sounds. Fix commit `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Temporarily suppressing only the C16c visual with presentation negotiated reproduced `Error: "deadline has elapsed"`. The published effect passed the exact effect and position assertions and produced the captured wire payload.

- **Open.** Convince Creature with 199 of the Rat’s required 200 mana returns `TargetIllegal`. The member's `RequirementNotMet` fix and its one-mana-short test were reverted because the fix adds a variant to the public `CompanionExecutionError` enum.

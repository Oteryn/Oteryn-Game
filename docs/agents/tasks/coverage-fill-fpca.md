# Coverage fill fix package

## Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`.

### f-c04

- Kept `crates/session/src/session_exchange.rs`. Decode the existing negotiated spell-refusal payload so a refusal completes the indexed spell exchange. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` failed with `ActorSpell(Malformed)` with the decoder change removed.
- Review round 1 completed the negotiated protection-zone refusal through dispatch, session decoding, and action-bar feedback.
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

- Review round 1 removed the package’s Paralyze immunity rejection from `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. A valid cast on an immune creature consumes one charge and leaves its condition store unchanged.
- All-targets check passed for client and dispatch. All 6 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.

### f-c16c

- Kept `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs` and `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs`. Publish the existing magic-blue cue at the appropriate position after a committed Animate Dead or Convince Creature cast. `animate_corpse_tile_creates_owned_skeleton_and_retires_body` and `convince_exact_entity_at_species_mana_and_last_summon_slot` timed out waiting for the cue before the fix and passed its exact effect and position assertions afterward.
- The original package reverted its low-mana change because it extended the public `CompanionExecutionError` enum. Review round 1 restored the one-mana-short case and added a typed acquisition path alongside the existing error APIs.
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

- Fixed in review round 1. Indexed spells refused by a protection zone return `Rejected` with the existing `ProtectionZone` detail when capability 23 is selected. The client displays “This action is not permitted in a protection zone.”

### C05 production defects

- `crates/gameplay/spell/src/spell/find_person_execution.rs:210` at the base misread native floor -6 relative to caster floor -7. Expected “Fixture Watcher is above you.” Actual “Fixture Watcher is below you.” Fix commit `1de4b3f8214a24ab2ff13caae3bd159a7ed45249`. The real PostgreSQL parity case passed after the fix.

### C06 Runes and conjuring

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:112` — Intense Healing rune 3152 with an explicit self entity should heal an eligible caster and return `RequirementNotMet` when level or magic level is too low. Spell preparation returned `TargetIllegal` for the caster in both cases. Fixed in `4507ee977b04ad64b6b2c2f2a7df7e6232a3b273`.

### C13

- `crates/gameplay/spell/src/spell/companion_lifecycle.rs:489` expected a named Rat cast to select the first active registration, create one owned Rat, and charge 200 mana. The two active Rat registrations made the generic name lookup ambiguous, and the live route returned `TargetIllegal`. Fix commit `48e944eed9d9c9f60d6c73aea973352cc75a76d5`. The final PostgreSQL case confirmed one owned Rat, one acquisition receipt, and one 200-mana debit.
- `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs:440` expected the named summon teleport effect to qualify before settlement. The cast returned `Rejected` because the effect resolved to `UnqualifiedSource`, even after the Rat name resolved. Fix commit `497a5af454f1d03a1f904dbc564b92b4bf671f95`. The same case reached `Cast` with the cue restored.
- NOT FIXED `crates/protocol-oteryn/src/world_spatial_entities.rs:168` expected authoritative frames to identify which visible familiar belongs to the casting player. They carry entity identity, generation, and appearance, with no master identity or cast correlation. Two indistinguishable simultaneous appearances cannot be attributed from those frames. A fix requires a wire change.

### C16b Paralyze rune

- Review round 1 superseded commit `550ff6278e5c341642a4997208007e9ff0b91b01`. Crystal accepts a valid entity-target cast and settles its charge. Creature immunity suppresses the condition.

### C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The capture loop forwards only sounds. Fix commit `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Temporarily suppressing only the C16c visual with presentation negotiated reproduced `Error: "deadline has elapsed"`. The published effect passed the exact effect and position assertions and produced the captured wire payload.

- Fixed in review round 1. Convince Creature with 199 of the Rat’s required 200 mana returns `RequirementNotMet` and preserves the rune and creature.

## PR #3936 review round 1

The reviewed head was `46e520265e38e2542ffc17578caab91495ed37c4`. All eight P1 findings reproduced or traced to the reported behavior.

### Production findings

1. **C16b Paralyze immunity.** The package's check in `ordinary_combat.rs` returned before rune settlement. Crystal's entity-target `Combat:execute` succeeds when the target exists and the rune wrapper still settles the charge. The dispatch condition owner already handles immunity without applying the condition. `paralyze_spends_one_charge_without_applying_an_immune_condition` observed `(Accepted, TargetIllegal)` before the fix and verifies `(Accepted, Committed)`, one charge and one receipt, with an empty condition store afterward. [Crystal target execution](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/lua/functions/creatures/combat/combat_functions.cpp#L193) · [Crystal rune settlement](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/creatures/combat/spells.cpp#L1526)
2. **C13 named summon effects.** Preparation qualified both cues. The live connection drained the prepared queue through the sound publisher, which only forwarded sounds. The successful direct acquisition now journals magic blue at the caster and teleport at the spawn after installation. `native_summon_charges_once_and_refuses_cap_illegal_species_and_no_room` stalled waiting for the effects before the fix and verifies both exact effect IDs and positions over the negotiated connection. [Crystal named summon](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/scripts/spells/support/summon_creature.lua#L42)
3. **C04 negotiated refusal.** The native beam can encounter missing Elemental Stance data before spell admission. The ordinary wave can encounter unavailable effect-geometry tiles. Both qualify the caster’s protected origin first and preserve the typed refusal from spell admission. Dispatch writes the existing field 2 when capability 23 is selected, and the session, combat report and action bar preserve the detail. `malformed_and_overlapping_cast_gates_refuse_without_effects` observed `(Rejected, None)` before the fix and verifies `(Rejected, Some(ProtectionZone))`. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` observed “Spells unavailable” before the fix and verifies “This action is not permitted in a protection zone.” [Crystal spell gate](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/creatures/combat/spells.cpp#L440)
4. **C13/C16c creature mana.** The planner distinguished the mana check before dispatch collapsed its errors into `TargetIllegal`. The typed acquisition path retains that reason. `native_summon_reports_insufficient_creature_mana` observed `TargetIllegal` before the fix and verifies `NotEnoughMana`. `convince_one_mana_short_preserves_creature_and_charge` observed `TargetIllegal` before the fix and verifies `RequirementNotMet` over USE. Both preserve mana and ownership. The rune remains unspent and neither path writes an acquisition receipt. [Crystal summon](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/scripts/spells/support/summon_creature.lua#L28) · [Crystal Convince Creature](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/scripts/runes/convince_creature.lua#L26)

### Test findings

1. **C16c cap isolation.** The original case supplied 199 mana and two summons, and the two refusal paths both returned `TargetIllegal`. `convince_refuses_a_funded_cast_at_the_summon_cap` supplies all 200 mana. `convince_reports_cap_before_insufficient_mana` still supplies 199 mana and two summons and distinguishes the cap’s `TargetIllegal` from the mana-only case’s `RequirementNotMet`.
2. **C16b PostgreSQL clock.** The PvP predicate compares the committed admission time to PostgreSQL time. The player refusal/replay, lost-result and player-dispel cases set the login-window clock from the unchanged receipt and exercise the required side of its ten-second boundary directly.
3. **C04 scheduled training rate.** The mana training owner reads the scheduled skill rate at `crates/gameplay/spell/src/spell/mana_training.rs:51`. The coverage harness applies a neutral schedule for the indexed-payment and lost-reply cases so the exact 20-point assertions also hold during scheduled double-skill events.
4. **PostgreSQL fixture cleanup.** All six families run through `with_fixture` in `kill_reward_postgres_fixture/scenario_thread.rs`. It releases the scenario future, cleans the database and retained directory, then returns the original diagnostic or resumes its assertion panic. The pre-fix production proof run left zero scenario databases and zero retained scenario directories after its intentional failures.

### P2 backlog

- Assert published named Exiva text in the client mailbox replay. The current visual replay derives its text from the canned reply in `apps/client/tests/f_c05_exiva.rs:244`.

### Round 1 shard sizes

The repository checker found 4,349 named tests with zero duplicates in each repaired partition. The largest increase over the reviewed head was 2,040 bytes.

| Mode | Ref | Shard 1 | Shard 2 | Shard 3 | Shard 4 |
| --- | --- | ---: | ---: | ---: | ---: |
| 3 shards | Reviewed head | 5.003 MB | 5.088 MB | 5.088 MB | |
| 3 shards | Repaired package | 5.005 MB | 5.090 MB | 5.090 MB | |
| 3 shards | `origin/staging` | 4.928 MB | 5.013 MB | 5.013 MB | |
| 4 shards, separate units | Reviewed head | 0.289 MB | 4.991 MB | 4.991 MB | 4.991 MB |
| 4 shards, separate units | Repaired package | 0.289 MB | 4.993 MB | 4.993 MB | 4.993 MB |
| 4 shards, separate units | `origin/staging` | 0.291 MB | 4.916 MB | 4.916 MB | 4.916 MB |

### Round 1 verification

- All 47 cases exercised the local PostgreSQL database and printed their completion markers. C04 had 5, C05 had 6, C06 had 7, C13 had 10, C16b had 6, and C16c had 13. The run left zero fixture databases and retained directories.
- Both requested dispatch tests passed, `a_bundle_world_seam_has_no_qualified_room` and `every_gate_call_is_inventoried`. A temporary local test selection mounted the six families and these gates within the available memory. The normal mount configuration was restored after the run.
- The indexed-cast client replay passed its exact protection-zone feedback and reconnect countdown assertions.
- Formatting and Clippy with `-D warnings` passed for the touched packages, including the game server, client, and synthetic harness.
- The 360 session tests, 16 companion planner tests, and the synthetic harness cast-notice test passed.

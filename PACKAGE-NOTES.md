# Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`.

## f-c04

- Kept `crates/session/src/session_exchange.rs`. Decode the existing negotiated spell-refusal payload so a refusal completes the indexed spell exchange. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` failed with `ActorSpell(Malformed)` with the decoder change removed.
- Open in [BUGS.md](BUGS.md). The server still omits protection-zone detail from indexed cast refusals.
- Verification. The indexed cast replay and all 360 session library tests passed. `cargo check --all-targets` passed for `oteryn-session`, `oteryn-client-runtime`, and `oteryn-gameplay-dispatch`.
- All 5 local PostgreSQL cases passed. The premium cast returns `Rejected` on the wire when the projection is missing. A current projection with `value: false`, supplied through the native access-owner test port, returns `NotAvailable`. Both paths preserve resources. The fixture qualifies the world-item room to reach the existing soul gate and seeds the already-admitted premium state before the strike snapshot.
- The first C04 push followed a zero-test run after the fixture changed partitions. The PostgreSQL count above comes from the rerun with all five completion markers.

## f-c05

- Kept `crates/gameplay/spell/src/spell/find_person_execution.rs`. Normalize both floor conventions before locating another player. The PostgreSQL case `exiva_reports_distance_and_floor_boundaries_and_withholds_protected_locations` reproduced “below you” before the fix and passed with “above you” after it.
- All-targets check passed for client, spell, and dispatch. All 6 PostgreSQL cases, 2 client replays, and 3 existing Find Person tests passed.

## f-c06

- Kept `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. Allow Intense Healing rune 3152 to resolve an explicit caster target so the normal healing and access checks apply. `healing_rune_restores_health_once_and_fences_the_old_controller` returned `TargetIllegal` before the fix and `Committed` afterward, with the exact heal and charge assertions passing.
- All-targets check passed for client and dispatch. All 7 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.

## f-c13

- Kept `crates/gameplay/entities/src/carrier/runtime_actor_companion.rs` and `crates/gameplay/spell/src/spell/companion_lifecycle.rs`. Named summons use the first matching active registration when the name is ambiguous. The generic lookup retains its ambiguity check.
- Kept `crates/gameplay/spell/src/spell/spell_presentations.rs`. Resolve the authored teleport alias to the existing teleport effect so a named summon can qualify its presentation.
- `native_summon_charges_once_and_refuses_cap_illegal_species_and_no_room` failed independently with `TargetIllegal` without the lookup fix and with `Rejected` without the cue fix. It passed with both fixes.
- All-targets check passed for client runtime, dispatch, entities, and spell. All 9 PostgreSQL cases, 1 client replay, 21 existing spell tests, and 45 existing companion runtime tests passed.
- Open in [BUGS.md](BUGS.md). Visibility frames lack companion ownership or cast correlation for otherwise indistinguishable familiar appearances.

## f-c16b

- Kept `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. Refuse Paralyze on an immune creature before committing the rune charge. `paralyze_refuses_an_immune_creature_without_spending_a_charge` returned `Committed` before the fix and passed with `TargetIllegal` and no charge or receipt afterward.
- All-targets check passed for client and dispatch. All 6 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.

## f-c16c

- Kept `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs` and `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs`. Publish the existing magic-blue cue at the appropriate position after a committed Animate Dead or Convince Creature cast. `animate_corpse_tile_creates_owned_skeleton_and_retires_body` and `convince_exact_entity_at_species_mana_and_last_summon_slot` timed out waiting for the cue before the fix and passed its exact effect and position assertions afterward.
- Reverted the low-mana refusal fix in `crates/gameplay/spell/src/spell/companion_lifecycle.rs` and `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs` and removed `convince_one_mana_short_preserves_creature_and_charge`. The fix added a variant to the public `CompanionExecutionError` enum. The open refusal discrepancy is in [BUGS.md](BUGS.md).
- All-targets check passed for client, dispatch, and spell. All 11 retained PostgreSQL cases, 2 client replays, 9 existing dispatch tests, and 15 existing companion lifecycle tests passed. The existing dispatch tests ran in a narrow local partition after the primary partition exceeded the Cloud memory limit. The temporary test-module configuration was removed before the PostgreSQL run and commit.

## Package verification

- Ran `cargo fmt --all` and verified `cargo fmt --all --check`.
- Clippy passed with `-D warnings` for client, client runtime, session, dispatch, entities, and spell.
- Rechecked the C04 crates with `cargo check --all-targets` and `CARGO_BUILD_JOBS=2` on the final integrated tree. Dispatch checks and PostgreSQL builds used local partitions to stay within the Cloud memory limit.

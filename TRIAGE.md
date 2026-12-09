# Game-server coverage failure triage

Base `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4` from `staging`. The live branch had advanced to `213933082b63` at checkout, so the requested SHA was used as the branch point.

**10/40 triaged · 0 ENV · 10 REAL**

Each listed test ran alone with plain Cargo and its exact name. Integration targets use `cargo test --locked -p oteryn-game-server --test <target> <exact name> -- --exact`. Game-server unit cases use `--lib`. The premium PEM case uses `-p oteryn-gameplay-social --lib`, which owns the test on this base.

Cloud ran the retained Rust 1.100.0 toolchain and authenticated PostgreSQL 18.6 route with two build jobs and `RUST_MIN_STACK=67108864`. The manifest pins Rust 1.100.1, which is absent from this runtime. The observed application and source-scan failures have direct causes in the checked-out tree.

## REAL · Cross-crate seal inventory

The inventory flags the new `impl map_initializer_seal::Sealed for AdoptMap<'_>` in dispatch’s monster-push PostgreSQL fixture. `git log -S` identifies `7433e757488de` (#3804). [`crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_push.rs:978`](crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_push.rs#L978) [`apps/game-server/tests/sealed_impl_allowlist.rs:141`](apps/game-server/tests/sealed_impl_allowlist.rs#L141)

- `sealed_impl_allowlist` · `cross_crate_sealed_impl_sites_match_allowlist` · FAIL


## REAL · Spell lane source scans

The scanner requires the literal `tx.rollback().await`. The native combat refusal arm still rolls back before release through `tx.into_inner().rollback().await`, introduced in `a819d8d39ee2` (#3703, `git log -S`). [`crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs:3073`](crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs#L3073) [`apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:507`](apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs#L507)

- `integration_rest` · `spell_lane_key33_pin::guarded_cast_writers_reserve_in_s_and_release_a_definite_rejection` · FAIL

`9316773dfb23` (#3671, `git log -S` on `read_detached_standing_player_tile`) removed the permit from `read_standing_player_tile_with_recovery` and added a detached caller, while the scan still requires a permit on the minter. [`crates/gameplay/durability/src/durability/spell_item_transaction.rs:945`](crates/gameplay/durability/src/durability/spell_item_transaction.rs#L945) [`crates/gameplay/durability/src/durability/spell_item_transaction.rs:971`](crates/gameplay/durability/src/durability/spell_item_transaction.rs#L971) [`apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:385`](apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs#L385)

- `integration_rest` · `spell_lane_key33_pin::lane_proof_authorities_are_minted_only_behind_a_permit` · FAIL

`write_loop_ground` inserts into `game_item_ground_locations` with a raw SQL transaction, scope and generation. The new helper introduced in `7433e757488de` (#3804, `git log -S`) has no lane-proof parameter or pinned delegation entry. [`crates/gameplay/durability/src/durability/item_loop_move.rs:2178`](crates/gameplay/durability/src/durability/item_loop_move.rs#L2178) [`crates/gameplay/durability/src/durability/item_loop_move.rs:2187`](crates/gameplay/durability/src/durability/item_loop_move.rs#L2187) [`apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:351`](apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs#L351)

- `integration_rest` · `spell_lane_key33_pin::rust_key33_writers_are_pinned_and_hold_a_lane_proof` · FAIL


## REAL · Appearance read error contract

The read compares requested revision 2 with stored revision 1 and now returns `ProjectionChanged { current_revision: Some(1) }`. The test still expects the write-side `CharacterRevisionMismatch` variant. [`crates/gameplay/durability/src/durability/character_appearance/current_appearance.rs:204`](crates/gameplay/durability/src/durability/character_appearance/current_appearance.rs#L204) [`apps/game-server/tests/support/character_appearance_native_postgres_cases.rs:437`](apps/game-server/tests/support/character_appearance_native_postgres_cases.rs#L437)

- `character_authority_postgres` · `character_appearance_native_postgres_cases::appearance_native_stale_fences_and_current_context_write_nothing` · FAIL


## REAL · Cyclopedia donation carryover

The winner starts at 25,000,000 and retains 15,000,000 after the 10,000,000 goal is deducted. The integration assertion still expects a zero pool. [`crates/gameplay/durability/src/durability/character_cyclopedia/respawn.rs:89`](crates/gameplay/durability/src/durability/character_cyclopedia/respawn.rs#L89) [`crates/gameplay/durability/src/durability/character_cyclopedia/respawn.rs:257`](crates/gameplay/durability/src/durability/character_cyclopedia/respawn.rs#L257) [`apps/game-server/tests/support/authority_cases/cyclopedia_rapid_respawn.rs:215`](apps/game-server/tests/support/authority_cases/cyclopedia_rapid_respawn.rs#L215)

- `character_authority_postgres` · `cyclopedia_rapid_respawn::cyclopedia_rapid_respawn_world_save_is_atomic_and_replayable` · FAIL


## REAL · Runtime world-policy fixture mismatch

The first field cast’s allow callback requires `world-policy-1`, while the Harness readiness guard publishes `policy-1`. The live capability check refuses the initial write, so the replay phase never obtains a receipt. [`crates/gameplay/durability/src/durability/field_capability_port_postgres_tests.rs:120`](crates/gameplay/durability/src/durability/field_capability_port_postgres_tests.rs#L120) [`apps/game-server/tests/support/bestiary_postgres_harness.rs:598`](apps/game-server/tests/support/bestiary_postgres_harness.rs#L598) [`crates/gameplay/durability/src/durability/fresh_admission/commit.rs:21`](crates/gameplay/durability/src/durability/fresh_admission/commit.rs#L21)

- `character_authority_postgres` · `ground_cell_limit_tests::postgres::field_capabilities::admit_cap_2_postgres_exact_receipt_replays_before_refusing_new_field_writes` · FAIL

QM03 seeds its field policy under `world-policy-1` while the current Runtime guard references `policy-1`. The lookup returns no row and the non-Premium blessing gate refuses Spiritual Shielding with `NotEligible`. [`apps/game-server/tests/support/qworld_live_admission_cases.rs:61`](apps/game-server/tests/support/qworld_live_admission_cases.rs#L61) [`apps/game-server/tests/support/bestiary_postgres_harness.rs:598`](apps/game-server/tests/support/bestiary_postgres_harness.rs#L598) [`crates/gameplay/durability/src/durability/spell_field_policy.rs:124`](crates/gameplay/durability/src/durability/spell_field_policy.rs#L124) [`crates/gameplay/durability/src/durability/npc_purchase.rs:199`](crates/gameplay/durability/src/durability/npc_purchase.rs#L199)

- `character_authority_postgres` · `qm03_world_admission::qm03_world_admission_live_blessings_promotion_premium_fences_and_replay` · FAIL


## REAL · Koshei equipment fixture and STEP deadline

The shared catacomb STEP runs before the fixture initializes `game_character_equipment_state`. The missing row is rejected by the snapshot reader, remapped to `Unavailable`, then retried as holder contention until STEP logs `step_rejected_operation_deadline` and returns `Rejected` instead of `Moved`. [`apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:401`](apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs#L401) [`apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:615`](apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs#L615) [`crates/gameplay/durability/src/durability/character_equipment.rs:562`](crates/gameplay/durability/src/durability/character_equipment.rs#L562) [`crates/gameplay/durability/src/durability/character_equipment.rs:1490`](crates/gameplay/durability/src/durability/character_equipment.rs#L1490) [`crates/gameplay/dispatch/src/gameplay_transport/movement_equipment.rs:158`](crates/gameplay/dispatch/src/gameplay_transport/movement_equipment.rs#L158) [`crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:425`](crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs#L425)

- `character_authority_postgres` · `koshei_amulet_caller::koshei_current_ground_handles_real_use_with_refusals_door_and_replay` · FAIL
- `character_authority_postgres` · `koshei_amulet_caller::koshei_ground_use_reconnects_after_commit_without_reply` · FAIL

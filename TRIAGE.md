# Game-server coverage failure triage

Base `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4` from `staging`. The live branch had advanced to `213933082b63` at checkout, so the requested SHA was used as the branch point.

**40/40 triaged · 6 ENV · 34 REAL**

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

The shared Fresh-admission fixture adopts the durable Runtime guard row but keeps `world-policy-1` in its current facts and signed grant. The guard holds `policy-1`, so `FreshAdmissionCommitAuthorizationV1::new` rejects the world-policy revision fence with `StaleAuthority` before party logic runs. [`apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs:222`](apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs#L222) [`apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs:515`](apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs#L515) [`apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs:342`](apps/game-server/src/lifted_tests/party_shared_xp_postgres_tests.rs#L342) [`apps/game-server/tests/support/bestiary_postgres_harness.rs:598`](apps/game-server/tests/support/bestiary_postgres_harness.rs#L598) [`crates/gameplay/foundation/src/foundation/fresh_admission_durability.rs:684`](crates/gameplay/foundation/src/foundation/fresh_admission_durability.rs#L684)

- `--lib` · `party_shared_xp_postgres_tests::party_missing_settings_defaults_allow_invite_accept_and_current_channel_entry` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_hidden_before_create_and_accept_never_produces_a_channel_record` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_scope_census_reads_committed_solo_membership_toggle_and_presence` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_scope_census_refuses_missing_current_actor_claim_without_partial_data` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_scope_census_rejects_foreign_physical_transaction_and_revoked_node` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_visibility_and_invite_consent_are_current_atomic_idempotent_operations` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_visible_block_cancels_only_the_blocked_leaders_invitation_and_unblock_is_owned` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::party_block_limit_refuses_the_101st_and_allows_an_existing_block_at_100` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_leader_enable_disable_is_durable_same_transaction_data` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_noop_preserves_revision_but_records_each_occurrence` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_member_and_solo_never_gain_leader_permission` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_occurrence_replays_history_without_reverting_later_flag` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_rollback_removes_flag_revision_receipt_and_audit_together` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_consumes_current_leadership_after_real_transfer` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_proof_from_another_physical_transaction_refuses` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_stale_expected_session_lease_and_scope_each_refuse` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_revoked_actual_node_source_refuses_with_expected_facts_unchanged` · FAIL
- `--lib` · `party_shared_xp_postgres_tests::shared_xp_revoked_actual_scope_refuses_with_current_node_unchanged` · FAIL

## REAL · Koshei equipment fixture and STEP deadline

The shared catacomb STEP has no `game_character_equipment_state` row. The fixture only seeds that row later, in the lost-ack branch. The missing row is rejected by the snapshot reader, remapped to `Unavailable`, then retried as holder contention until STEP logs `step_rejected_operation_deadline` and returns `Rejected` instead of `Moved`. [`apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:401`](apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs#L401) [`apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:615`](apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs#L615) [`crates/gameplay/durability/src/durability/character_equipment.rs:562`](crates/gameplay/durability/src/durability/character_equipment.rs#L562) [`crates/gameplay/durability/src/durability/character_equipment.rs:1490`](crates/gameplay/durability/src/durability/character_equipment.rs#L1490) [`crates/gameplay/dispatch/src/gameplay_transport/movement_equipment.rs:158`](crates/gameplay/dispatch/src/gameplay_transport/movement_equipment.rs#L158) [`crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:425`](crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs#L425)

- `character_authority_postgres` · `koshei_amulet_caller::koshei_current_ground_handles_real_use_with_refusals_door_and_replay` · FAIL
- `character_authority_postgres` · `koshei_amulet_caller::koshei_ground_use_reconnects_after_commit_without_reply` · FAIL

## REAL · Read-only COMMIT deadline classification

`020eac0da3f3` changed `commit_semantic_read` to preserve the generic `CommitOutcomeUnknown` timeout result. An injected stalled acknowledgement on the read-only assignment takes that path, while the test expects retryable `RootNotReady`. [`crates/gameplay/durability/src/durability/runtime_scope_assignment.rs:768`](crates/gameplay/durability/src/durability/runtime_scope_assignment.rs#L768) [`crates/gameplay/durability/src/durability/db.rs:2978`](crates/gameplay/durability/src/durability/db.rs#L2978) [`crates/gameplay/durability/src/durability/db.rs:3073`](crates/gameplay/durability/src/durability/db.rs#L3073) [`apps/game-server/tests/support/authority_cases/semantic_commit_deadline.rs:92`](apps/game-server/tests/support/authority_cases/semantic_commit_deadline.rs#L92)

- `character_authority_postgres` · `semantic_commit_deadline::read_only_assignment_commit_deadline_is_busy_and_retryable` · FAIL

## REAL · Inbox custody function inventory

The live `pg_proc` inventory contains three extra Inbox custody readers, namely `game_admin_item_compensation_complete`, `game_admin_world_placement_blocked`, and `game_house_rent_repair_reattached_warnings`. The exact allowlist assertion omits all three. [`apps/game-server/tests/support/character_inbox_postgres_cases.rs:755`](apps/game-server/tests/support/character_inbox_postgres_cases.rs#L755) [`apps/game-server/migrations/3645_admin_item_corrections.sql:323`](apps/game-server/migrations/3645_admin_item_corrections.sql#L323) [`apps/game-server/migrations/3692_admin_placement_role_grants.sql:321`](apps/game-server/migrations/3692_admin_placement_role_grants.sql#L321) [`apps/game-server/migrations/3611_house_rent_warning_text.sql:264`](apps/game-server/migrations/3611_house_rent_warning_text.sql#L264)

- `character_inbox_postgres` · `character_inbox_postgres_cases::inbox_rows_are_immutable_and_no_other_writer_touches_them` · FAIL

## REAL · Recipe catalogue count

The embedded catalogue has 131 rows after `9b20374f3` added `oteryn:item-conversion.tainted-souls-sacred-antler-talisman`. The round-trip test still asserts 130. [`content/craft/recipes.json:1`](content/craft/recipes.json#L1) [`apps/game-server/tests/content_world_project_v2_craft.rs:70`](apps/game-server/tests/content_world_project_v2_craft.rs#L70)

- `content_world_project_v2_craft` · `item_conversion_committed_family_round_trips_through_content_dispatch` · FAIL

## REAL · Holder recovery timing

`9316773dfb23` removed the immediate `request_ready()` when an ambiguous COMMIT retires a holder. Recovery is requested from the SQLx attachment when asynchronous retraction reaches pool size zero. The tests expect demand or a successful manual maintenance window immediately after the ambiguous return. [`crates/gameplay/durability/src/durability/db.rs:2681`](crates/gameplay/durability/src/durability/db.rs#L2681) [`crates/gameplay/durability/src/durability/db.rs:84`](crates/gameplay/durability/src/durability/db.rs#L84) [`crates/gameplay/durability/src/durability/db.rs:2151`](crates/gameplay/durability/src/durability/db.rs#L2151) [`apps/game-server/tests/support/item_mint_postgres_cases.rs:1232`](apps/game-server/tests/support/item_mint_postgres_cases.rs#L1232) [`apps/game-server/tests/durability_postgres.rs:1844`](apps/game-server/tests/durability_postgres.rs#L1844)

- `item_mint_postgres` · `item_mint_postgres_cases::known_abort_ambiguous_commit_and_lost_ack_reconcile_to_one_result` · FAIL
- `durability_postgres` · `wp3_commit_outcome_unknown_retires_holder_and_preserves_success_path` · FAIL

## REAL · Activity Instance assignment fence

Migration 3692 (`b316ab1af`) builds a Runtime guard wire key from the assignment key. Activity assignments use scope tag 3, while Runtime guard Instance keys use tag 2. The replacement fence’s wire-prefix comparison returns false, which the assignment writer converts from `InvalidStoredState` to `Ambiguous`. [`apps/game-server/migrations/3692_admin_placement_role_grants.sql:984`](apps/game-server/migrations/3692_admin_placement_role_grants.sql#L984) [`apps/game-server/migrations/3692_admin_placement_role_grants.sql:1005`](apps/game-server/migrations/3692_admin_placement_role_grants.sql#L1005) [`crates/gameplay/durability/src/durability/runtime_scope_assignment.rs:1946`](crates/gameplay/durability/src/durability/runtime_scope_assignment.rs#L1946) [`crates/gameplay/durability/src/durability/admission_authority_guards.rs:188`](crates/gameplay/durability/src/durability/admission_authority_guards.rs#L188) [`crates/gameplay/durability/src/durability/runtime_scope_assignment.rs:1704`](crates/gameplay/durability/src/durability/runtime_scope_assignment.rs#L1704) [`crates/gameplay/durability/src/durability/runtime_scope_assignment.rs:1356`](crates/gameplay/durability/src/durability/runtime_scope_assignment.rs#L1356)

- `--lib` · `lifted_tests_auto::raid_schedule_postgres_cases::raids_global_postgres_active_instance_players_use_current_scope_generation` · FAIL

## ENV · Cloud filesystem ownership

These fixtures validate file ancestry. This sandbox runs as EUID 1000 and reports UID 65534 for both `/` and `/tmp`. The checked-file walk rejects `/` before reaching the fixture. Journal rotation and the enabled Platform identity report `Parent`. The required stream CA read fails before the leaf reuse check. The world-clock seed gets `SeedFile(Parent)` before content or leaf mode is checked. The Premium identity loader maps the same checked-read failure to `Invalid`. [`crates/gameplay/node-files/src/secure_file.rs:303`](crates/gameplay/node-files/src/secure_file.rs#L303) [`crates/gameplay/node-files/src/secure_file.rs:346`](crates/gameplay/node-files/src/secure_file.rs#L346) [`crates/gameplay/node-files/src/secure_file.rs:88`](crates/gameplay/node-files/src/secure_file.rs#L88) [`crates/gameplay/social/src/platform_streams.rs:554`](crates/gameplay/social/src/platform_streams.rs#L554) [`crates/gameplay/social/src/premium/client.rs:47`](crates/gameplay/social/src/premium/client.rs#L47)

- `--lib` · `node::serve::journal_worker::tests::journal_keeps_the_loaded_listener_chain_after_active_rotation` · FAIL
- `--lib` · `node::serve::tests::identity_checks_skip_disabled_optional_transports` · FAIL
- `--lib` · `node::serve::tests::prepared_security_streams_refuse_native_evidence_and_bootstrap_leaf_reuse` · FAIL
- `social-lib` · `premium::tests::platform_pem_paths_require_checked_files` · FAIL
- `--lib` · `world_clock_world_config_tests::checked_secret_is_retained_and_only_the_bound_world_can_read_it` · FAIL
- `--lib` · `world_clock_world_config_tests::secret_shape_permissions_and_symlink_never_admit_a_fallback_seed` · FAIL

# Game server test coverage

Work in progress. File details and the demangled function list are pending.

- Base SHA `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4`
- PostgreSQL **on**
- Test command wall time **60m 32s**
- LCOV export wall time **24s**
- Line coverage **25.84%** (32,528/125,861 lines)
- Function coverage **23.92%** (3,647/15,247 functions)
- Test results **3,153 passed, 40 failed, 11 ignored**
- Test command exit code `101`. LCOV was exported separately from the saved profiles.

## Package coverage

| Package | Line coverage | Function coverage | Covered/total functions |
| --- | ---: | ---: | ---: |
| `oteryn-game-server` | 25.84% | 23.92% | 3,647/15,247 |

## Failed tests

- `character_appearance_native_postgres_cases::appearance_native_stale_fences_and_current_context_write_nothing` — `thread 'character_appearance_native_postgres_cases::appearance_native_stale_fences_and_current_context_write_nothing' (29571) panicked at apps/game-server/tests/support/character_appearance_native_postgres_cases.rs:437:9: revision read: Err(ProjectionChanged { current_revision: Some(1) })`
- `character_inbox_postgres_cases::inbox_rows_are_immutable_and_no_other_writer_touches_them` — ``thread 'character_inbox_postgres_cases::inbox_rows_are_immutable_and_no_other_writer_touches_them' (29887) panicked at apps/game-server/tests/support/character_inbox_postgres_cases.rs:755:9: assertion `left == right` failed``
- `cross_crate_sealed_impl_sites_match_allowlist` — `thread 'cross_crate_sealed_impl_sites_match_allowlist' (40463) panicked at apps/game-server/tests/sealed_impl_allowlist.rs:141:5: new cross-crate Sealed impl crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_push.rs | map_initializer_seal::Sealed | AdoptMap<'_>: seals must stay inside the owning crate; add to the allowlist only with CP review`
- `cyclopedia_rapid_respawn::cyclopedia_rapid_respawn_world_save_is_atomic_and_replayable` — ``thread '<unnamed>' (31076) panicked at /workspace/Oteryn-Game/apps/game-server/tests/support/authority_cases/cyclopedia_rapid_respawn.rs:215:5: assertion `left == right` failed``
- `ground_cell_limit_tests::postgres::field_capabilities::admit_cap_2_postgres_exact_receipt_replays_before_refusing_new_field_writes` — `No panic line was emitted. Error: "FieldCapabilityRefused"`
- `item_conversion_committed_family_round_trips_through_content_dispatch` — ``thread 'item_conversion_committed_family_round_trips_through_content_dispatch' (37565) panicked at apps/game-server/tests/content_world_project_v2_craft.rs:70:5: assertion `left == right` failed``
- `item_mint_postgres_cases::known_abort_ambiguous_commit_and_lost_ack_reconcile_to_one_result` — `thread 'item_mint_postgres_cases::known_abort_ambiguous_commit_and_lost_ack_reconcile_to_one_result' (33573) panicked at apps/game-server/tests/support/item_mint_postgres_cases.rs:1232:9: assertion failed: harness.root.maintain_ready_once().await?`
- `koshei_amulet_caller::koshei_current_ground_handles_real_use_with_refusals_door_and_replay` — ``thread '<unnamed>' (34050) panicked at /workspace/Oteryn-Game/apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:1285:5: assertion `left == right` failed``
- `koshei_amulet_caller::koshei_ground_use_reconnects_after_commit_without_reply` — ``thread '<unnamed>' (34053) panicked at /workspace/Oteryn-Game/apps/game-server/tests/support/authority_cases/koshei_amulet_caller.rs:1285:5: assertion `left == right` failed``
- `lifted_tests_auto::raid_schedule_postgres_cases::raids_global_postgres_active_instance_players_use_current_scope_generation` — `No panic line was emitted. Error: "Ambiguous"`
- `node::serve::journal_worker::tests::journal_keeps_the_loaded_listener_chain_after_active_rotation` — `No panic line was emitted. Error: "listener directory: Parent"`
- `node::serve::tests::identity_checks_skip_disabled_optional_transports` — `thread 'node::serve::tests::identity_checks_skip_disabled_optional_transports' (27140) panicked at apps/game-server/src/node/serve.rs:5250:24: disabled credentials are not read: Startup(File { key: "platform.client_certificate_file", error: Parent })`
- `node::serve::tests::prepared_security_streams_refuse_native_evidence_and_bootstrap_leaf_reuse` — `thread 'node::serve::tests::prepared_security_streams_refuse_native_evidence_and_bootstrap_leaf_reuse' (27146) panicked at apps/game-server/src/node/serve.rs:5121:9: assertion failed: matches!(security_stream_startup(|key| env.get(key).cloned(),`
- `party_shared_xp_postgres_tests::party_block_limit_refuses_the_101st_and_allows_an_existing_block_at_100` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_hidden_before_create_and_accept_never_produces_a_channel_record` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_missing_settings_defaults_allow_invite_accept_and_current_channel_entry` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_scope_census_reads_committed_solo_membership_toggle_and_presence` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_scope_census_refuses_missing_current_actor_claim_without_partial_data` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_scope_census_rejects_foreign_physical_transaction_and_revoked_node` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_visibility_and_invite_consent_are_current_atomic_idempotent_operations` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::party_visible_block_cancels_only_the_blocked_leaders_invitation_and_unblock_is_owned` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_consumes_current_leadership_after_real_transfer` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_leader_enable_disable_is_durable_same_transaction_data` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_member_and_solo_never_gain_leader_permission` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_noop_preserves_revision_but_records_each_occurrence` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_occurrence_replays_history_without_reverting_later_flag` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_proof_from_another_physical_transaction_refuses` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_revoked_actual_node_source_refuses_with_expected_facts_unchanged` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_revoked_actual_scope_refuses_with_current_node_unchanged` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_rollback_removes_flag_revision_receipt_and_audit_together` — `No panic line was emitted. Error: "StaleAuthority"`
- `party_shared_xp_postgres_tests::shared_xp_stale_expected_session_lease_and_scope_each_refuse` — `No panic line was emitted. Error: "StaleAuthority"`
- `premium::tests::platform_pem_paths_require_checked_files` — `No panic line was emitted. Error: Invalid("OTERYN_PREMIUM_CLIENT_IDENTITY_PEM")`
- `qm03_world_admission::qm03_world_admission_live_blessings_promotion_premium_fences_and_replay` — `thread '<unnamed>' (36154) panicked at apps/game-server/tests/support/qworld_live_admission_cases.rs:308:5: oteryn:service.blessing.the_spiritual_shielding: Refused(NotEligible)`
- `semantic_commit_deadline::read_only_assignment_commit_deadline_is_busy_and_retryable` — `thread '<unnamed>' (37099) panicked at /workspace/Oteryn-Game/apps/game-server/tests/support/authority_cases/semantic_commit_deadline.rs:92:5: Err(Unavailable(CommitOutcomeUnknown))`
- `spell_lane_key33_pin::guarded_cast_writers_reserve_in_s_and_release_a_definite_rejection` — `thread 'spell_lane_key33_pin::guarded_cast_writers_reserve_in_s_and_release_a_definite_rejection' (39807) panicked at apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:509:14: rollback proves no COMMIT`
- `spell_lane_key33_pin::lane_proof_authorities_are_minted_only_behind_a_permit` — `thread 'spell_lane_key33_pin::lane_proof_authorities_are_minted_only_behind_a_permit' (39808) panicked at apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:385:5: StandingTileRead must be minted behind a lane permit`
- `spell_lane_key33_pin::rust_key33_writers_are_pinned_and_hold_a_lane_proof` — `thread 'spell_lane_key33_pin::rust_key33_writers_are_pinned_and_hold_a_lane_proof' (39813) panicked at apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs:351:13: crates/gameplay/durability/src/durability/item_loop_move.rs::write_loop_ground writes a key-33 table without a lane-derived proof`
- `world_clock_world_config_tests::checked_secret_is_retained_and_only_the_bound_world_can_read_it` — `No panic line was emitted. Error: "SeedFile(Parent)"`
- `world_clock_world_config_tests::secret_shape_permissions_and_symlink_never_admit_a_fallback_seed` — `thread 'world_clock_world_config_tests::secret_shape_permissions_and_symlink_never_admit_a_fallback_seed' (28288) panicked at apps/game-server/src/lifted_tests/world_clock_world_config_tests.rs:81:5: assertion failed: matches!(load(&file.seed()), Err(WorldConfigError::SeedFile(FileError::Mode)))`
- `wp3_commit_outcome_unknown_retires_holder_and_preserves_success_path` — `thread 'wp3_commit_outcome_unknown_retires_holder_and_preserves_success_path' (39373) panicked at apps/game-server/tests/durability_postgres.rs:1844:17: assertion failed: root.has_ready_demand()`

# Wave 3 coverage fill (w3a)

Source lane notes are historical. The regression cases need CI runs on each fix commit and its first parent. Run dispatch cases once with a configured PostgreSQL route and once with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset.

## ADD-0031

- `crates/gameplay/dispatch/src/gameplay_transport/resume.rs:1422` — Expected the first new-generation STEP after a lost forcefield reply to carry no tutorial notice. It carried the prior connection’s `Hint(2)`. Source fix `87d4495072a2688be44ff0d8191a97bd33d948d7`, integrated at `155972e9d`. Regression: `lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint`.

- `apps/client/src/play/mailbox/operations.rs:101` — Expected the client tutorial history to be empty after disconnect. The composed hole replay left its status hint visible in the ended session. Source fix `6235da46da9dcdd04c18d1be9ddcfeeea9675b6a`, integrated at `703e0de62`. Regression: `recorded_newhaven_hole_hint_follows_step_and_clears_on_disconnect`.

## ADD-0066

- **Open in source lane** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/command.rs:1325`. For a locked door outside reach with every approach blocked, Crystal 201189f8 returns “There is no way.” (`src/game/game.cpp:4219-4243` and `src/utils/tools.cpp:1449-1450`). The live dispatch test receives `08 05 78 02`, which presents “Too far away.” An exact message would require the wire to distinguish an unreachable route from an out-of-range target.

## ADD-0240

- **Open in source lane** — `apps/client/src/features/0007-chat/console.rs:423` adds Party Chat to the channel dialog for a fresh nonmember. Crystal 201189f8 `src/creatures/interactions/chat.cpp:626-635` only lists the channel for a character in a party. The wire-admitted parity case `party_channel_is_unavailable_to_a_character_without_a_party` expected the entry to be absent and observed `["Party Chat", "Loot: closed", "Server Log: closed", "NPC: closed"]`. The change requires editing the shared channel dialog owned by mechanic 0007.

## ADD-0286

- **Open in source lane** — `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:425`. A first east STEP from a positioned native session with its current durable lease was expected to return `Accepted/Moved`. On the pinned base, the field-step and ordinary bundle routes returned `Rejected` with `step_rejected_operation_deadline` after about five seconds. The attempted walk-into-range and lost STEP-ack replay assertions therefore could not reach name publication. The deadline is in the movement owner's path, outside ADD-0286. The earlier test drafts and reproductions are in branch history, most recently at `4cf0209ef`.

## C17d

- `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast/prepare.rs:791`. Challenge should leave an adjacent native summon without a focus override. The PostgreSQL case observed the summon forced to the caster until owner time 16,000 ms. The Challenge route now checks the native summon master link when classifying targets. Source fix commit `30cf4a11e8aa36ac48720a942a9180b7fd43708e`. Scoped to Challenge in `b1939c3aa602bffa5e433883694b24be1a444a2a`.

CI regression `native_challenge_retargets_eligible_monsters_and_charges_once_across_reconnect` should fail on `840aff868` with an unexpected summon focus override and pass on `f2c7e111e`.

## Exact CI test inventory

For the PostgreSQL cases, use the same exact test filter for both runs. Keep the route configured in the first run and unset `OTERYN_TEST_POSTGRES_ADMIN_URL` in the second, where every test must return `Ok(())`.

For four-shard CI, obtain the case's shard from
`python3 tools/repository/check_dispatch_pg_shards.py 4 --test "$mount_test"`.
Set `mount_test` to the exact name below. For the three route-independent
`regeneration_vectors` cases, drop that nested module segment from
`mount_test` because the inventory checker indexes them under the containing
file. Keep the full name in `test` for Cargo. Export the shard as
`OTERYN_DISPATCH_PG_SHARD`, then run
`cargo test --locked -p oteryn-gameplay-dispatch --lib "$test" -- --exact --nocapture`.
For the bundle gates, use the `gameplay_transport::bundle_gates_tests::` filter
on the primary shard. For a client test, use its package and integration target
below with `cargo test --locked -p <package> --test <target> <test> -- --exact`.

### `oteryn-client --test f_add0031_wire`

- `recorded_newhaven_hole_hint_follows_step_and_clears_on_disconnect` — `apps/client/tests/f_add0031_wire.rs:17`

### `oteryn-client --test f_add0066_native`

- `step_use_and_move_wire_refusals_reach_native_feedback_and_success_replaces_them` — `apps/client/tests/f_add0066_native.rs:193`

### `oteryn-client --test f_add0240_recipient`

- `party_tab_replays_recipient_wire_replaces_history_and_preserves_unsent_draft` — `apps/client/tests/f_add0240_recipient.rs:65`

### `oteryn-client --test f_add0286_entity_names`

- `native_name_glyphs_follow_initial_refresh_and_despawn_frames` — `apps/client/tests/f_add0286_entity_names.rs:54`

### `oteryn-client --test f_c09_food_projection`

- `f_c09_food_use_frames_update_inventory_countdown_and_both_vital_bars` — `apps/client/tests/f_c09_food_projection.rs:26`

### `oteryn-client-runtime --test f_c17d_wire`

- `challenge_hotkey_reports_cast_and_refusal_while_monster_movement_stays_authoritative` — `crates/client-runtime/tests/f_c17d_wire.rs:22`

### `oteryn-gameplay-dispatch --lib (bundle gates)`

- `gameplay_transport::bundle_gates_tests::every_room_accessor_is_inventoried` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:784`
- `gameplay_transport::bundle_gates_tests::every_gate_call_is_inventoried` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:870`
- `gameplay_transport::bundle_gates_tests::every_gate_names_its_opener_or_owner` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:896`
- `gameplay_transport::bundle_gates_tests::every_gate_is_recorded_in_the_plan_row` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:948`
- `gameplay_transport::bundle_gates_tests::a_bundle_world_seam_has_no_qualified_room` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1313`
- `gameplay_transport::bundle_gates_tests::an_activity_instance_preserves_the_origin_room_gate` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1382`
- `gameplay_transport::bundle_gates_tests::private_activity_room_constructions_withhold_qualification` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1408`
- `gameplay_transport::bundle_gates_tests::inherited_qualification_recognizer_rejects_widened_room_selection` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1462`
- `gameplay_transport::bundle_gates_tests::owned_room_parser_rejects_qualification_and_accessor_gate_bypasses` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1486`
- `gameplay_transport::bundle_gates_tests::cake_bundle_fixture_keeps_its_qualified_room_closed` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1530`
- `gameplay_transport::bundle_gates_tests::poor_soul_bundle_fixture_keeps_only_its_original_combat_room` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1539`
- `gameplay_transport::bundle_gates_tests::qualification_guard_rejects_unconditional_or_inverted_bundle_room` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1562`
- `gameplay_transport::bundle_gates_tests::a_source_instance_effective_room_constructs_only_none_some_combat` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1581`
- `gameplay_transport::bundle_gates_tests::source_room_compatibility_accessors_delegate_to_canonical_owner` — `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1624`

### `oteryn-gameplay-dispatch --lib (PostgreSQL)`

- `gameplay_transport::monk_save::postgres_tests::f_add0031_forcefield::newhaven_forcefield_and_hunting_steps_publish_ordered_hints_and_one_starter_kit` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_forcefield.rs:37`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_forcefield::lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_forcefield.rs:45`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_hole::newhaven_hole_step_is_blocked_before_the_status_hint_without_progress` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_hole.rs:20`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_refusals::pending_tutorial_vocation_rejects_step_without_hint_or_progress` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_refusals.rs:22`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_refusals::pending_newhaven_travel_rejects_step_without_hint_or_progress` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_refusals.rs:30`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_refusals::missing_current_tutorial_fence_rejects_step_without_hint_or_progress` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_refusals.rs:38`
- `gameplay_transport::monk_save::postgres_tests::f_add0031_refusals::failed_tutorial_position_reconciliation_rejects_step_without_hint_or_progress` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0031_refusals.rs:46`
- `gameplay_transport::monk_save::postgres_tests::f_add0066_wire::blocked_step_locked_use_and_stale_move_get_exact_trailers_only_when_selected` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0066_wire.rs:28`
- `gameplay_transport::monk_save::postgres_tests::f_add0066_wire::lost_blocked_step_reply_replays_the_detail_on_the_new_generation_without_moving` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0066_wire.rs:33`
- `gameplay_transport::monk_save::postgres_tests::f_add0066_wire::paced_step_refusal_keeps_its_wire_payload_with_or_without_detail` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0066_wire.rs:38`
- `gameplay_transport::monk_save::postgres_tests::f_add0066_wire::overweight_pickup_reports_capacity_without_moving_the_item` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0066_wire.rs:43`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_delivers_one_visible_wire_line_to_a_member_on_another_channel` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:36`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_rejects_malformed_intent` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:44`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_rejects_unnegotiated_intent` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:49`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_reports_unavailable_with_no_publish_when_relay_is_missing` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:54`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_flood_starts_mute_and_remaining_wait_takes_precedence_over_membership` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:62`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_reports_unavailable_when_postgres_membership_cannot_be_read` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:71`
- `gameplay_transport::monk_save::postgres_tests::f_add0240_wire::party_chat_recovers_lost_ack_once_and_refuses_the_superseded_sender` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0240_wire.rs:79`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::observers_without_286_receive_entities_without_names` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:22`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::out_of_range_npc_is_excluded_even_when_its_name_is_unavailable` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:30`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::visible_npc_without_name_authority_rejects_named_observation` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:38`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::reconnect_snapshot_drops_retired_npc_and_names_its_replacement` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:46`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::runtime_player_without_current_durable_session_rejects_named_observation` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:54`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::maximum_length_npc_name_is_preserved_and_overlong_name_is_rejected` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:62`
- `gameplay_transport::monk_save::postgres_tests::f_add0286_projection::rat_and_cave_rat_keep_distinct_catalogue_names_in_live_projection` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_add0286_projection.rs:70`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::f_c09_food_use_refuses_full_missing_unsupported_and_stale_sources` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:27`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::f_c09_food_use_replay_preserves_one_serving_and_readmission_restores_vitals` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:35`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::f_c09_old_generation_cannot_consume_food` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:43`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::regeneration_vectors::f_c09_vocation_tiers_credit_exact_fed_and_hungry_pulses` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:574`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::regeneration_vectors::f_c09_rest_doubles_rounded_food_credits_and_preserves_expiry` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:646`
- `gameplay_transport::monk_save::postgres_tests::f_c09_food_use::regeneration_vectors::f_c09_food_extends_to_one_second_below_cap_and_refuses_the_cap` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c09_food_use.rs:693`
- `gameplay_transport::monk_save::postgres_tests::f_c17d_challenge::native_challenge_retargets_eligible_monsters_and_charges_once_across_reconnect` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c17d_challenge.rs:41`
- `gameplay_transport::monk_save::postgres_tests::f_c17d_challenge::druid_challenge_is_unavailable_without_spending_or_retargeting` — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_c17d_challenge.rs:49`

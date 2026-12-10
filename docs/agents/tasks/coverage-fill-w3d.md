# Wave 3 coverage fill (w3d)

## S03 guild bank and war

- `crates/gameplay/dispatch/src/gameplay_transport/guild_bank.rs:188` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected a committed withdrawal with a lost acknowledgement to reconcile its ordinal and replay the durable reply. PostgreSQL committed command 68, ordinal 4, but the original reservation remained non-resumable. Fix `2d6ecbdf58a0acd98b6de436efeaa62300ea3882` and `ed94ed224c6ff5a3bb76edfee20ff16b0cff9dc5`.
- `apps/client/src/features/0055-guild-bank/protocol.rs:88` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected a transport refusal while refreshing the same guild to preserve the confirmed ledger page. The panel showed an empty summary instead of personal balance 20,000, guild balance 19,000, and the previously displayed ledger entries. Fix `9892028629239eddca5d4ecfc8dac73550b31bf1`.

### Existing verification failure

- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_bank.rs:757`. The existing case expects a stale connection to close before its bank intent receives a reply. The exchange returns a command result. The same assertion fails with the bank implementation from the pinned base and with the receipt fix applied.

### Verification

- Verified locally (non-dispatch) `recorded_settlement_and_ledger_pages_match_guild_panels_and_refusals_keep_the_view` failed at `apps/client/tests/f_s03_client_replay.rs:257` because the confirmed summary was empty. It passed with `ec8f17b51`.
- Unverified, needs CI. The dispatch build stopped before the lost withdrawal acknowledgement case ran. Run the case with the isolated receipt fix reverted, then on the candidate head. The expected proof is one durable debit and the replayed original response.

## S07 beds

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/house_hireling/mod.rs:707` and `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/house_hireling/map.rs:14`. Revoking House access after the bed skill modal opens should return an empty `Rejected` result and preserve the active session and reservation. PostgreSQL reproduced `early eof` before the bed answer reply. Keeping the connection alive requires handling access loss in the shared House map refresh, outside S07. The unchanged reproducer is `served_bed_modal_rechecks_acl_at_answer_time` from `247359145`.

## S09 logout and inactivity

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/inbound.rs:272` — Expected idle logout to return `Busy` while the durability holder was checked out, keep the session active, and retry with the original warning and deadline. The probe timed out after two seconds and the peer received `unexpected end of file`. Fix commit `b791a160b8ef1335f45a0b7d42ec357673e285df` defers idle release when the durability holder is busy.

Kept the staging holder-exhaustion fix from `1a1e671f4`. The staged logout path gives the PvP holder checkout a 1 s retry budget and returns `Busy` before the outer deadline. The new idle-path assertions still need CI.

## Verification on the package

- Verified locally (non-dispatch). The S07 client UI modal replay and session wake replay passed with the admin URL present and unset. Clippy with warnings denied passed for `oteryn-client-ui` and `oteryn-session`.
- Unverified, needs CI. The Dispatch build was stopped before any package PostgreSQL test ran. Compile the added test files, run each PostgreSQL case against PostgreSQL 18.6, then rerun each with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset and require `Ok(())`. Run the bundle gates and Dispatch Clippy on the candidate. Client replay and durability lint checks that did not run under the Cloud limits also need CI.
- Unverified, needs CI. For the S03 withdrawal receipt, run `lost_guild_bank_withdrawal_ack_replays_one_durable_debit` at `ec8f17b51` for red and on the candidate for green. The older lane report for `guild_bank_postgres_real_dispatch` is separate from that proof.
- Unverified, needs CI. Run the S09 inactivity case against the staging busy-holder fix retained by the merge. The case must report `Busy`, hold the original warning and deadline, and accept the retry.

### Dispatch shard sizes

Verified locally (non-dispatch) using the source inventory checker. The 5.5 MB limit applies to test source bytes. Shared support is printed separately.

```text
1/4: 4,097,533 test bytes (4.098 MB), 8,917,711 shared bytes, 1,239 named tests
2/4: 4,185,730 test bytes (4.186 MB), 8,917,711 shared bytes, 1,186 named tests
3/4: 4,185,724 test bytes (4.186 MB), 8,917,711 shared bytes, 1,118 named tests
4/4: 4,185,732 test bytes (4.186 MB), 8,917,711 shared bytes, 1,096 named tests
Union matches all 4,639 named tests, zero duplicates

1/5: 293,584 test bytes (0.294 MB), 8,917,711 shared bytes, 99 named tests
2/5: 4,112,411 test bytes (4.112 MB), 8,917,711 shared bytes, 1,062 named tests
3/5: 4,112,448 test bytes (4.112 MB), 8,917,711 shared bytes, 1,107 named tests
4/5: 4,112,414 test bytes (4.112 MB), 8,917,711 shared bytes, 1,266 named tests
5/5: 4,112,224 test bytes (4.112 MB), 8,917,711 shared bytes, 1,105 named tests
Union matches all 4,639 named tests, zero duplicates
```

### Exact cases

For PostgreSQL cases, prefix the names with `gameplay_transport::monk_save::postgres_tests::`, then the module path under `postgres_tests`, then the function name. Use `f_s03_workflows` before the S03 submodules. For bundle gates, use `gameplay_transport::bundle_gates_tests::` before the function. Integration targets use the bare function names.


#### `f_s03_client_replay.rs` (non-PostgreSQL)

- `recorded_settlement_and_ledger_pages_match_guild_panels_and_refusals_keep_the_view` at `apps/client/tests/f_s03_client_replay.rs:95`

#### `f_s09_logout_recording.rs` (non-PostgreSQL)

- `recorded_fight_refusal_keeps_play_until_logout_is_accepted` at `apps/client/tests/f_s09_logout_recording.rs:51`

#### `f_w23_citizenship.rs` (non-PostgreSQL)

- `f_w23_private_citizenship_confirmation_and_temple_return_reach_play_view` at `apps/client/tests/f_w23_citizenship.rs:199`

#### `f_s07_bed_modal.rs` (non-PostgreSQL)

- `bed_skill_dialog_shows_training_choices_and_closes_once_on_sleep_ack` at `crates/client-ui/tests/f_s07_bed_modal.rs:16`

#### `f_s03_availability.rs` (PostgreSQL)

- `unavailable_guild_bank_read_is_rejected_and_write_stays_unresolved` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_availability.rs:20`

#### `f_s03_bank_authority.rs` (PostgreSQL)

- `member_cannot_withdraw_or_disband_and_stale_leadership_preserves_roster` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_bank_authority.rs:16`
- `lost_guild_bank_withdrawal_ack_replays_one_durable_debit` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_bank_authority.rs:24`

#### `f_s03_war_settlement.rs` (PostgreSQL)

- `timeout_tie_refunds_each_stake_once_after_lost_settlement_ack_and_rejects_stale_accept` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_war_settlement.rs:14`
- `only_warring_damage_scores_the_limit_frag_and_transfers_the_losing_stake_once` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_war_settlement.rs:23`

#### `f_s03_wire_refusals.rs` (PostgreSQL)

- `malformed_and_unnegotiated_guild_bank_and_war_commands_are_rejected` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s03_workflows/f_s03_wire_refusals.rs:15`

#### `f_s07_bed_persistence.rs` (PostgreSQL)

- `bed_wake_consumes_only_whole_food_periods_even_at_the_vitals_caps` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_bed_persistence.rs:6`
- `bed_sleep_lost_commit_ack_replays_without_reserving_again` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_bed_persistence.rs:154`
- `wake_hands_the_reserved_pair_to_a_waiting_sleep_without_overlap` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_bed_persistence.rs:220`

#### `f_s07_modal_refusals.rs` (PostgreSQL)

- `served_bed_modal_refuses_an_occupied_reciprocal_pair` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_modal_refusals.rs:41`
- `served_bed_modal_rechecks_premium_at_answer_time` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_modal_refusals.rs:49`
- `lost_bed_sleep_reply_is_recovered_by_a_fresh_controller` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s07_modal_refusals.rs:57`

#### `f_s09_logout.rs` (PostgreSQL)

- `safe_pz_wire_logout_accepts_and_writes_final_position_once` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s09_logout.rs:44`
- `wire_logout_refuses_outside_pz_during_fight_then_accepts_inside` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s09_logout.rs:52`
- `lost_wire_logout_reply_leaves_one_save_after_release_retry` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s09_logout.rs:60`
- `idle_deadline_counts_gameplay_and_defers_while_facts_or_release_are_unavailable` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s09_logout.rs:430`
- `reconnect_after_idle_warning_retains_deadline_and_warns_only_once` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s09_logout.rs:438`

#### `f_s15b_resume.rs` (PostgreSQL)

- `f_s15b_resumed_client_clears_target_and_can_retry_attack_at_four_seconds` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s15b_resume.rs:36`
- `f_s15b_lost_resume_ack_replay_preserves_one_window_and_fences_old_generation` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s15b_resume.rs:44`
- `f_s15b_resumed_player_is_hidden_from_monster_melee_until_expiry` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_s15b_resume.rs:52`

#### `f_w23_refusals.rs` (PostgreSQL)

- `f_w23_missing_temple_keeps_citizenship` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:76`
- `f_w23_absent_barbarian_progress_denies_citizenship` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:81`
- `f_w23_wire_citizenship_replays_once_and_sets_the_death_temple` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:86`
- `f_w23_all_citizen_tiles_use_their_pinned_temples` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:91`
- `f_w23_premium_expiry_during_death_leaves_one_eligible_login_destination` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:96`
- `f_w23_unavailable_quest_read_returns_to_the_step_origin` at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/f_w23_refusals.rs:101`

#### `f_s07_bed_wake.rs` (non-PostgreSQL)

- `successor_login_installs_wake_vitals_once_across_sleep_receipt_reads` at `crates/session/tests/f_s07_bed_wake.rs:34`

#### `bundle_gates_tests.rs` (non-PostgreSQL)

- `every_room_accessor_is_inventoried` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:784`
- `every_gate_call_is_inventoried` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:870`
- `every_gate_names_its_opener_or_owner` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:896`
- `every_gate_is_recorded_in_the_plan_row` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:948`
- `a_bundle_world_seam_has_no_qualified_room` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1313`
- `an_activity_instance_preserves_the_origin_room_gate` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1382`
- `private_activity_room_constructions_withhold_qualification` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1408`
- `inherited_qualification_recognizer_rejects_widened_room_selection` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1462`
- `owned_room_parser_rejects_qualification_and_accessor_gate_bypasses` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1486`
- `cake_bundle_fixture_keeps_its_qualified_room_closed` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1530`
- `poor_soul_bundle_fixture_keeps_only_its_original_combat_room` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1539`
- `qualification_guard_rejects_unconditional_or_inverted_bundle_room` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1562`
- `a_source_instance_effective_room_constructs_only_none_some_combat` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1581`
- `source_room_compatibility_accessors_delegate_to_canonical_owner` at `crates/gameplay/dispatch/src/gameplay_transport/bundle_gates_tests.rs:1624`

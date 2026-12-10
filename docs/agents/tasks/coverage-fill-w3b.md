# Wave 3b coverage fill

## C20B death item settlement

- `crates/gameplay/durability/src/durability/player_death_items.rs:359` — Expected the writer to refuse an equipped item absent from the death receipt’s selection, preserve custody, and keep respawn pending. The writer accepted the helmet drop because the selection only filtered the optional custody join. Fix commit `7179ef3f9d5735cad48b1d3e07dffa36475b2290`.

## C20D respawn placement

- `crates/gameplay/durability/src/durability/character_death.rs:362` — Expected the placement owner to refuse an occurrence without a death receipt and an older occurrence while a newer respawn is pending. Both calls returned `true` before the fix. Both PostgreSQL regressions passed with `4020607e99dae07bb76f6f48beab7cb98d55f850`.

## I03 item LOOK replay

The PostgreSQL case replays LOOK before and after custody changes. The original response should replay while custody is current, and the retained inscription must be withheld once custody is stale.

## I06 corpse expiry and map handles

The lane observed StaleState from USE on the domain-17 corpse instance handle. The domain-1 corpse route used only entity keys, and retirement sent a map removal without clearing an open map corpse panel. CI must reproduce the original refusal and verify the subsequent open, retirement, and native replay assertions.

## M09 gathering, fishing and skinning

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:701` selected sewer nails by location alone. At draw 10,000 with both bait types carried, the ordinary rod returned `NothingToUse` instead of `Committed` with one worm spent and one fish minted. Fixed and verified against PostgreSQL in `06a3110410c67ff43061c007b4d8377a346a193c`.

- `crates/gameplay/durability/src/durability/item_craft.rs:1143` omitted achievement progress after durable corpse skinning. Both the competing-command and interrupted-settlement tests committed one leather and observed Skin Deep at 499 instead of 500. Both passed against PostgreSQL with the fix in `eaf0d01c4b3553020c4044e723c14e5fa69918dd`, reaching 500 exactly once.

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:512` returned an unresolved command when an unsupported tool or target reached the Ground sculpture check. The skinning wire test expected `NothingToUse` and observed `command_receipt_unresolved` followed by early EOF. The PostgreSQL capture and replay passed with fix `8ea8e3d78d10a5e91405b2eac6b5c88adfc27897`, returning `NothingToUse` for the wrong stake and spent corpse.

## Validation on the integrated head

Verified locally (non-dispatch): the I03 client-runtime replay passed with the PostgreSQL URL set and unset, and client-runtime test Clippy passed with warnings denied. Both shard inventories passed. No shard exceeded the 5.5 MB test-source budget.

Unverified, needs CI: compile dispatch and the client application test targets. Run the 47 new dispatch cases against PostgreSQL and repeat them with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Run the bundle gate tests and dispatch and durability test Clippy. The observations in the lane notes above come from the source lanes. Reproduce each fix with its test on the fix commit’s first parent and then on the fix commit.

| Inventory | Test source per shard in bytes |
| --- | --- |
| Four family shards | 4,112,731 / 4,201,101 / 4,201,263 / 4,201,098 |
| Unit shard and four family shards | 293,584 / 4,127,783 / 4,127,593 / 4,127,779 / 4,127,816 |

### Exact CI test names

Each PostgreSQL name below begins with `gameplay_transport::monk_save::postgres_tests::`. Append the listed `module::test` to obtain the full libtest name. The four-shard checker accepts the full name with `--test`.

**f_c20b_death_items**

- `f_c20b_death_items::rejected_death_items_leave_custody_unchanged_and_respawn_pending`
- `f_c20b_death_items::successor_replays_unacknowledged_amulet_burn_exactly_once`
- `f_c20b_death_items::stale_owner_cannot_finish_interrupted_drops_after_generation_advances`
- `f_c20b_death_items::death_item_selection_uses_independent_slot_draws_and_five_blessing_boundary`
- `f_c20b_death_items::connected_lethal_combat_publishes_retained_equipment_and_exact_skull_drops`

**f_c20d_citizenship**

- `f_c20d_citizenship::default_and_changed_home_towns_respawn_at_their_own_temples`

**f_c20d_respawn**

- `f_c20d_respawn::unreproducible_temple_keeps_death_pending_until_placement_can_succeed`
- `f_c20d_respawn::wrong_occurrence_cannot_place_consume_or_refill`
- `f_c20d_respawn::missing_death_receipt_cannot_place_or_refill`
- `f_c20d_respawn::obsolete_actor_lease_cannot_place_consume_or_refill`
- `f_c20d_respawn::superseded_connection_cannot_consume_or_publish_a_respawn`
- `f_c20d_respawn::lost_refill_after_durable_placement_retries_without_another_death`

**f_c20d_socket**

- `f_c20d_socket::socket_loss_before_refill_preserves_the_temple_and_one_death_receipt`

**f_i03_look**

- `f_i03_look::look_reopens_persisted_inscription_and_formats_each_vocations_spellbook`

**f_i06_deadline_revalidation**

- `f_i06_deadline_revalidation::corpse_decay_revalidates_a_postponed_deadline`
- `f_i06_deadline_revalidation::corpse_expiry_removes_open_container_and_map_item_from_connected_client`
- `f_i06_deadline_revalidation::corpse_decay_defers_when_schedule_reader_is_busy`
- `f_i06_deadline_revalidation::corpse_decay_defers_when_the_retirement_write_is_unavailable`
- `f_i06_deadline_revalidation::corpse_decay_uses_each_species_stage_keys_and_lifetimes`
- `f_i06_deadline_revalidation::expiry_racing_loot_leaves_one_destination_across_owner_handoff`
- `f_i06_deadline_revalidation::corpse_decay_batch_does_not_cross_scope_handoff`

**f_i12_refining**

- `f_i12_refining::i12_missing_backpack_refuses_without_spending_items`
- `f_i12_refining::i12_forged_target_refuses_without_spending_items`
- `f_i12_refining::i12_control_lost_actor_cannot_refine`
- `f_i12_refining::i12_unavailable_storage_refuses_without_spending_items`
- `f_i12_refining::i12_dead_actor_cannot_refine`
- `f_i12_refining::i12_only_the_new_generation_refines_after_the_writer_is_blocked`
- `f_i12_refining::i12_donor_roll_boundaries_refine_one_stone_and_keep_the_pick`

**f_m09_fishing**

- `f_m09_fishing::fishing_without_worm_refuses_a_winning_cast_without_spending_nails`
- `f_m09_fishing::fishing_on_an_inactive_river_cell_keeps_bait_and_mints_nothing`
- `f_m09_fishing::mechanical_sewer_fishing_consumes_nail_and_keeps_worm`
- `f_m09_fishing::ordinary_rod_in_sewer_water_still_requires_and_spends_a_worm`
- `f_m09_fishing::fishing_with_stale_water_revision_leaves_bait_and_yield_untouched`
- `f_m09_fishing::fishing_at_skill_ten_catches_at_ten_percent_and_spends_worm_before_nail`
- `f_m09_fishing::fishing_reads_owned_skill_and_rounds_the_curve_at_the_upper_cap`
- `f_m09_fishing::fishing_replays_committed_catch_after_lost_ack_without_second_debit`
- `f_m09_fishing::ice_fishing_reaches_each_donor_yield_tier_and_refuses_a_spent_hole`
- `f_m09_fishing::fishing_wire_updates_client_inventory_and_map_without_a_phantom_second_catch`

**f_m09_harvest**

- `f_m09_harvest::marble_harvest_at_each_exact_tier_boundary_spends_one_block`
- `f_m09_harvest::marble_gathering_frames_replay_one_figurine_and_remove_the_block`
- `f_m09_harvest::marble_harvest_refuses_when_backpack_and_landing_are_full`

**f_m09_skinning**

- `f_m09_skinning::skinning_requires_the_corpse_specific_knife_or_stake`
- `f_m09_skinning::skinning_allows_one_settlement_for_competing_commands_on_the_same_corpse`
- `f_m09_skinning::skinning_with_no_backpack_room_leaves_the_corpse_and_tools_intact`
- `f_m09_skinning::skinning_refuses_a_corpse_outside_the_current_ground_owner`
- `f_m09_skinning::skinning_replays_after_disconnect_between_commit_and_projection`
- `f_m09_skinning::skinning_frames_replay_one_leather_and_the_spent_corpse`

**Bundle gates**

- `gameplay_transport::bundle_gates_tests::every_room_accessor_is_inventoried`
- `gameplay_transport::bundle_gates_tests::every_gate_call_is_inventoried`
- `gameplay_transport::bundle_gates_tests::every_gate_names_its_opener_or_owner`
- `gameplay_transport::bundle_gates_tests::every_gate_is_recorded_in_the_plan_row`
- `gameplay_transport::bundle_gates_tests::a_bundle_world_seam_has_no_qualified_room`
- `gameplay_transport::bundle_gates_tests::an_activity_instance_preserves_the_origin_room_gate`
- `gameplay_transport::bundle_gates_tests::private_activity_room_constructions_withhold_qualification`
- `gameplay_transport::bundle_gates_tests::inherited_qualification_recognizer_rejects_widened_room_selection`
- `gameplay_transport::bundle_gates_tests::owned_room_parser_rejects_qualification_and_accessor_gate_bypasses`
- `gameplay_transport::bundle_gates_tests::cake_bundle_fixture_keeps_its_qualified_room_closed`
- `gameplay_transport::bundle_gates_tests::poor_soul_bundle_fixture_keeps_only_its_original_combat_room`
- `gameplay_transport::bundle_gates_tests::qualification_guard_rejects_unconditional_or_inverted_bundle_room`
- `gameplay_transport::bundle_gates_tests::a_source_instance_effective_room_constructs_only_none_some_combat`
- `gameplay_transport::bundle_gates_tests::source_room_compatibility_accessors_delegate_to_canonical_owner`

**Native integration targets**

- `oteryn-client --test f_c20d_temple_replay` runs `captured_temple_refill_resets_native_input_before_the_next_step`.
- `oteryn-client --test f_i12_refining` runs `i12_targeted_result_clears_native_pending_and_shows_refined_item`.
- `oteryn-client-runtime --test f_i03_native_look` runs `native_look_replays_multiline_inscription_and_spellbook_and_dismisses_removed_item`.

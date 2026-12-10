# Wave 3 coverage fill

## M10

- The original M10 lane reported that a PG-backed STEP closed blade 2145 to 2146, but advancing the owner by 10,000,000 µs left it closed. The failure was recorded in `28a4f7212ed8dd57b25f03daf88429b59c880279`. The w3c regression covers two transitions at each deadline for 2145/2146, 2147/2148 and 44529/44530. The fix arms and re-arms a revision-fenced base item timer on each transform. The w3c red and green runs require CI.

## P03 Prey

- The P03 lane reported `ResumeUnavailable` after losing the paid reroll COMMIT response, even though PostgreSQL had recorded the fee. The fix binds the pending command to its original character and wire request, then reads the matching receipt under the same admission relation lock as the writer. Reconciliation uses the stored result without charging again. CI must run `paid_prey_reroll_with_lost_commit_ack_replays_once_and_preserves_other_slots_time` before and after the fix.

## P08 coverage findings

- **Nonretryable shaping refusal leaves an obsolete draft.** Submit reshape choice 2
  and apply the recorded one-byte modification refusal payloads for StaleRevision
  (`05`) and NoOffer (`0f`) to independent panels. Expected the choice values
  `[2, 0]`: retain the draft for retry after revision refresh and clear it when
  the offer is gone. Actual `[2, 2]`: both responses invalidate the revision
  and schedule a refresh, but the nonretryable response retains the choice.
  `crates/client-ui/src/features/0195-weapon-proficiency/protocol.rs:308-324`.
  Fixed by `5b903f27b7a90b9f7e45e9728b5fbc6c7e2241e2`.

The w3c replay asserted `[2, 0]` and failed with `[2, 2]` on the coverage merge before the standalone fix.

## P15 bugs

- apps/client/src/features/0054-training/view.rs:26 — Expected Stop to be unavailable after reconnect reports a settled run with zero charges. The form still offered Stop. Fix commit: `9697a0b692831f694c403cffb9cb382f470ba1aa`.

## Validation

The Cloud run is limited to formatting, static shard inspection, and small non-dispatch crates.
CI should run every PostgreSQL case below with its provisioned admin URL and again
with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Both passes should succeed.
Run `bundle_gates_tests` on the dispatch unit shard and run the Rust policy and
metadata job with the pinned toolchain.

| Regression | Before fix | With fix | Evidence |
| --- | --- | --- | --- |
| M10 recurring traps | `ad2399057` | `314779659` | The lane observed a closed blade at the deadline. Both w3c runs need CI. |
| P03 lost reroll response | `314779659` | `b5af2432c` | The lane observed `ResumeUnavailable`. Both w3c runs need CI. |
| P08 shaping draft | `a3c8b0f2b` | `41236fa99` | Verified locally. Expected `[2, 0]`, observed `[2, 2]` before the fix, then passed. |
| P15 exercise controls | `71b9de5c7` | `349345430` | The lane reported a Stop button after settlement. Both w3c runs need CI. |

### Exact PostgreSQL test names for CI

The names below use the common prefix `gameplay_transport::monk_save::postgres_tests::`.
Resolve each full name to its family shard with
`python3 tools/repository/check_dispatch_pg_shards.py 5 --units-separate --test FULL_NAME`.

- `f_m10_cases::f_m10_drowning::m10_drowning_repeated_deadline_costs_one_hit_and_dry_exit_cancels_the_next`
- `f_m10_cases::f_m10_drowning::m10_drowning_refused_water_callback_leaves_dry_actor_unharmed`
- `f_m10_cases::f_m10_drowning::m10_drowning_reconnect_does_not_replay_a_hit_and_dry_successor_stops_drowning`
- `f_m10_cases::f_m10_drowning::m10_drowning_helmet_of_the_deep_keeps_a_submerged_actor_unharmed`
- `f_m10_cases::f_m10_drowning::m10_drowning_depth_galea_keeps_a_submerged_actor_unharmed`
- `f_m10_cases::f_m10_fields::m10_fields_blocked_magic_wall_keeps_position_hp_and_rune_quantity`
- `f_m10_cases::f_m10_fields::m10_fields_safe_fire_allows_entry_without_a_condition_or_extra_charge`
- `f_m10_cases::f_m10_fields::m10_fields_entry_precedes_delayed_damage_and_repeated_tick_spends_no_charge`
- `f_m10_cases::f_m10_traps::m10_traps_apply_crystal_damage_ranges_and_item_transitions`
- `f_m10_cases::f_m10_traps::m10_traps_optional_pvp_jaw_allows_crossing_without_damage_or_transform`
- `f_m10_cases::f_m10_traps::m10_traps_occupied_destination_preserves_actor_health_and_open_trap`
- `f_m10_cases::f_m10_traps::m10_traps_recover_interrupted_step_publication_without_a_second_hit`
- `f_m10_cases::f_m10_traps::m10_traps_discard_a_previous_generation_pending_callback`
- `f_m10_cases::f_m10_traps::m10_traps_timed_blades_and_spikes_cycle_at_crystal_deadlines`
- `f_p03_combat::selected_damage_prey_changes_only_its_race_damage_at_both_grade_endpoints`
- `f_p03_combat::selected_defense_prey_mitigates_only_its_race_damage_at_both_grade_endpoints`
- `f_p03_combat::selected_experience_prey_changes_only_its_race_award_before_stamina`
- `f_p03_combat::selected_loot_prey_adds_a_roll_only_for_its_race_and_below_the_grade_chance`
- `f_p03_refusals::malformed_prey_command_leaves_slots_and_fees_unchanged`
- `f_p03_refusals::prey_selection_beyond_the_current_list_leaves_slots_and_fees_unchanged`
- `f_p03_refusals::prey_refuses_selection_when_the_kill_drain_is_unavailable`
- `f_p03_refusals::prey_refuses_selection_when_the_spell_lane_cannot_be_acquired`
- `f_p03_refusals::prey_refuses_reroll_when_pending_hunting_time_cannot_flush`
- `f_p03_refusals::prey_reports_unavailable_when_the_postgres_receipt_store_is_unavailable`
- `f_p03_reroll_resume::paid_prey_reroll_with_lost_commit_ack_replays_once_and_preserves_other_slots_time`
- `f_p08_refusals::f_p08_refusals_leave_proficiency_and_catalysts_unchanged`
- `f_p08_refusals::f_p08_paid_wire_operations_update_the_durable_and_live_track`
- `f_p08_refusals::f_p08_unread_orb_reply_recovers_after_fresh_login_and_burns_once`
- `f_p08_refusals::f_p08_rank_steps_debit_the_reference_dust_curve`
- `f_p08_refusals::f_p08_bestiary_perk_applies_before_alpha_strike_rounding`
- `f_p15_start_refusals::malformed_exercise_start_preserves_charges_and_start_cooldown`
- `f_p15_start_refusals::uncharged_item_refusal_preserves_charges_and_start_cooldown`
- `f_p15_start_refusals::concurrent_trainers_leave_one_dummy_lease_and_preserve_the_losers_cooldown`
- `f_p15_start_refusals::lost_final_charge_reply_resumes_with_one_burn_one_award_and_free_dummy`
- `f_p15_start_refusals::public_and_private_dummies_bank_weapon_families_at_event_cutover`
- `f_s01_membership::malformed_unnegotiated_and_invalid_party_commands_have_no_membership_effects`
- `f_s01_membership::competing_party_accepts_commit_only_one_membership`
- `f_s01_membership::accepting_a_live_invitation_to_a_full_party_records_only_the_refusal`
- `f_s01_membership::losing_accept_and_pass_replies_replays_success_without_rewriting_the_roster`
- `f_s01_membership::a_captured_kill_across_a_transport_handoff_awards_each_party_member_once`
- `f_s01_membership::shared_xp_uses_inclusive_crystal_level_distance_and_activity_limits`
- `f_s01_membership::shared_xp_applies_the_vocation_bonus_before_rounding_each_member_share`

### Exact non-PostgreSQL test names

- `oteryn-client`, target `f_m10_hazard_presentation`, case `native_play_presents_wet_trap_and_vitals_then_restores_the_dry_look`
- `oteryn-client`, target `f_p15_expiry`, case `reconnect_burn_status_reports_stop_and_disables_exercise_controls`
- `oteryn-client`, target `f_s01_party_recovery`, case `recorded_invite_accept_and_leadership_pass_recover_party_controls_and_shared_shields`
- `oteryn-client-ui`, target `f_p03_client`, case `refused_paid_prey_pick_applies_server_expiry_and_refreshes_the_displayed_quote`
- `oteryn-client-ui`, target `f_p08_catalyst_reply`, case `orb_rank_reply_refreshes_and_displays_the_servers_rank`
- `oteryn-client-ui`, target `f_p08_shaping_draft`, case `stale_revision_preserves_the_shaping_draft_and_no_offer_clears_it`
- `oteryn-session`, target `f_m10_hazards`, case `session_restores_dry_outfit_and_applies_hazard_updates_once`
- `oteryn-gameplay-world`, library case `map::facts::quest_callbacks::lifecycle_tests::recurring_movement_decay_rearms_and_respects_the_object_revision`

### Static PostgreSQL shard sizes

| Configuration | Shard sizes in decimal MB |
| --- | --- |
| Four family shards | 4.112, 4.200, 4.201, 4.201 |
| Five shards with units separate | 0.294, 4.127, 4.127, 4.127, 4.127 |

Each configuration mounts 4,655 named cases with zero duplicates. All test-source
shards fit the 5.5 MB budget, so the full coverage is on w3c.

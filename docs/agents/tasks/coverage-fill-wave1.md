# Wave 1 dropped coverage

All paths in this section are under `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

| File | Test | Expected and observed |
| --- | --- | --- |
| `f_c11_battle_instinct.rs` (deleted) | `battle_instinct_skill_display_increases_club_sword_axe_and_shielding_only` | Expected Fist to remain at 10. General Skill Display returned 11. The producer applies the melee bonus to the slice that includes Fist. |
| `f_c11_battle_instinct.rs` (deleted) | `framed_battle_instinct_survives_resume_and_expires_at_premium_loss` | Expected the predecessor admission to fail the Battle Instinct query after generation 2 resumed. The owner still returned a projection for it. |
| `f_c15_native_hunting.rs` | `native_hunt_shows_tier_crossing_in_reply_checkpoint_and_readmission` | Expected the pre-checkpoint GeneralStats reply to show 5 XP and 840 stamina minutes. The reply showed 5 XP and 842 minutes while the live actor held 840. The character query reads the durable snapshot. |
| `f_i09_native_rotate.rs` | `native_house_rotate_after_guest_access_is_revoked_leaves_placement_unchanged` | Expected a typed Rotate Rejected disposition after confirming the guest grant was revoked. The command was rejected and the body failed the Rotate decoder with Malformed. |

## Dispatch PostgreSQL follow-up

The files below move to `claude/happy-davinci-ijz3wy-wave1b`. This selection
prioritizes mechanic families with the fewest corresponding Wave 1 files in
other packages, then keeps whole dispatch families together. The wire recording
helper follows its sole caller.

- `f_add0012_drag.rs`
- `f_add0146_sort_route.rs`
- `f_add0287_join.rs`
- `f_c11_stance.rs`
- `f_c14_experience.rs`
- `f_c14_native_reward.rs`
- `f_c14_skill_parity.rs`
- `f_c15_native_hunting.rs`
- `f_c15_party_and_pvp.rs`
- `f_c15_stamina_writes.rs`
- `f_c18b_cursor.rs`
- `f_c19a_first_entry.rs`
- `f_c20a_refusals_recovery_parity.rs`
- `f_c20c_connected_pvp.rs`
- `f_c20c_disposition.rs`
- `f_e01_bank_dialogue.rs`
- `f_e06_expiry.rs`
- `f_e07_locker_projection.rs`
- `f_e07_stash_refusals.rs`
- `f_e10_history.rs`
- `f_e10_refusals.rs`
- `f_e11_gift.rs`
- `f_e12_house.rs`
- `f_e12_store.rs`
- `f_i01_container_moves.rs`
- `f_i07_quick_loot.rs`
- `f_i09_native_rotate.rs`
- `f_i09_parity.rs`
- `f_i19_shrines.rs`
- `f_m01_cases/f_m01_parity.rs`
- `f_m01_cases/f_m01_refusals.rs`
- `f_m01_cases/f_m01_resume.rs`
- `f_m01_movement.rs`
- `f_m05_door_route.rs`
- `f_m06_key_refusals.rs`
- `f_m08_terrain.rs`
- `f_p16_blessing_dialogue.rs`
- `f_p17_exiva_settings.rs`
- `f_p18_forge_dispatch.rs`
- `f_p19_dispatch.rs`
- `f_p19_dispatch/f_p19_fiendish_connection.rs`
- `f_p19_dispatch/f_p19_population.rs`
- `f_p19_dispatch/f_p19_stale_generation.rs`
- `f_p21_shrine.rs`
- `f_s06_apply_refusals.rs`
- `f_s06_crystal_taming.rs`
- `f_s06_earned_apply.rs`
- `f_s08_pvp.rs`
- `f_s08_pvp/f_s08_frag_parity.rs`
- `f_s08_pvp/f_s08_mode_refusals.rs`
- `f_s08_pvp/f_s08_reconnect.rs`
- `f_s08_pvp/f_s08_target_matrix.rs`
- `f_s11_parity.rs`
- `f_s11_reconnect.rs`
- `f_s11_refusals.rs`
- `f_s12/f_s12_analyser.rs`
- `f_s12/f_s12_report_limits.rs`
- `f_s12/f_s12_report_reconnect.rs`
- `f_s12/f_s12_report_refusals.rs`
- `f_s12/f_s12_staff.rs`
- `f_s12_cases.rs`
- `f_s14b_members.rs`
- `f_s15a_acquisition.rs`
- `f_s16a_dawnport.rs`
- `f_s16b_vocation.rs`
- `f_s18_audience.rs`
- `f_s18_reconnect.rs`
- `f_s18_refusals.rs`
- `f_w01a_target_lifecycle.rs`
- `f_w01a_target_lifecycle/f_w01a_profile_admission.rs`
- `f_w01a_target_lifecycle/f_w01a_queued_cast.rs`
- `f_w01a_target_lifecycle/f_w01a_stale_room.rs`
- `f_w02_ingress.rs`
- `f_w02_ingress/f_w02_durable_refusals.rs`
- `f_w02_ingress/f_w02_outburst_parity.rs`
- `f_w03_rewards.rs`
- `f_w05a_live_countdown.rs`
- `f_w05a_reset_replay.rs`
- `f_w15a_refusals.rs`
- `f_w19b_planting.rs`
- `f_w20b_dispatch.rs`
- `f_w21_client_activity.rs`
- `f_w21_routes.rs`
- `support/f_m06_wire_recording.rs`

# Client E2E coverage for the W mechanics

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The client cases use the native client runtime and UI reducers over the composed dispatch connection with a disposable PostgreSQL fixture. Cargo formatting and the source shard inventory can run in Cloud. Dispatch compilation, the database runs with and without the admin route, the bundle gate and integration evidence are pending CI.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| w01a | Covered, unverified, needs CI | [w01a.rs:16](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w01a.rs#L16) Checks native Rat movement toward and away from the client, with unchanged client health and durable vitals when the Rat cannot bite. |
| w01b | Covered, unverified, needs CI | [w01b.rs:22](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w01b.rs#L22) Attacks via the runtime, checks the disappearance and stale target refusal, then observes the replacement after the warning with one durable XP receipt. |
| w01c | Covered, unverified, needs CI | [w01c.rs:17](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w01c.rs#L17) Checks the Hunter missile and visible damage against saved health and verifies repeat suppression at the same semantic instant. |
| w02 | Covered, unverified, needs CI | [w02.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w02.rs#L11) Checks the character's visible cooldown against its durable row and refuses a lever without an admitted room. |
| w03 | Covered, unverified, needs CI | [w03.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w03.rs#L10) Browses and collects durable personal rewards, then checks the visible capacity refusal and the remaining reward row. |
| w04 | Covered, unverified, needs CI | [w04.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w04.rs#L11) Checks the area and subarea warning markers from a real scheduler firing, then confirms a mismatched catalogue refuses the query without altering the firing. |
| w05a | Covered, unverified, needs CI | [w05a.rs:44](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w05a.rs#L44) Applies the client warning from the durable planned reset and confirms that retirement suppresses another warning. The countdown pass uses controlled observation times. |
| w05b | Covered, unverified, needs CI | [w05b.rs:4](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w05b.rs#L4) Checks the world-event panel against the durable daily draw observation and refuses a stale reset epoch. |
| w05c | Covered, unverified, needs CI | [w05c.rs:16](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w05c.rs#L16) Observes the rotated NPCs, refuses interaction with the retired actor, and checks the active session and absence of trade receipts. |
| w05d | Covered, unverified, needs CI | [w05d.rs:4](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w05d.rs#L4) Checks the Halloween announcement from a real reset and its durable observation, plus a stale-epoch refusal. |
| w06 | Covered, unverified, needs CI | [w06.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w06.rs#L13) Checks the visible portal, a blocked step and successful entry without a premature reward, on the existing durable Echo reward fixture. |
| w07 | Covered, unverified, needs CI | [w07.rs:15](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w07.rs#L15) Checks the visible Instance handoff and Soul Core debit, then checks source state and custody in a fixture with insufficient wave capacity. |
| w08 | Covered, unverified, needs CI | [w08.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w08.rs#L10) Displays a persisted mastery and its XP bonus, then preserves the visible list when the durable reader fails. |
| w09 | Covered, unverified, needs CI | [w09.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w09.rs#L10) Checks the full-pack refusal, awarded concoction and status text against the source quantity and durable reward proof. |
| w10 | Covered, unverified, needs CI | [w10.rs:8](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w10.rs#L8) Checks the visible Hazard levels from the durable row and the refusal to select a locked level. |
| w11 | Covered, unverified, needs CI | [w11.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w11.rs#L9) Checks the private taint display and a refused Soul War admission against durable taints and activity rows. |
| w12 | Covered, unverified, needs CI | [w12.rs:8](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w12.rs#L8) Checks visible discovery progress after STEP and an unaffordable donation against the persisted POI mask and pool. |
| w13 | Covered, unverified, needs CI | [w13.rs:7](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w13.rs#L7) Checks the visible boost selection and refusal against the persisted reset-epoch selection. |
| w15a | Covered, unverified, needs CI | [w15a.rs:20](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w15a.rs#L20) Lists the started quest from a durable transition and confirms an unlisted quest leaves the journal and receipt untouched. |
| w15b | Covered, unverified, needs CI | [w15b.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w15b.rs#L9) Opens the quest reward chest over the native session, checks the visible reward stack and durable claim, and refuses a second opening. |
| w15d | Covered, unverified, needs CI | [w15d.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w15d.rs#L14) Checks the Windward NPC dialogue and durable quest receipt after refusing a report before floor inspection. |
| w16 | Covered, unverified, needs CI | [w16.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w16.rs#L14) Checks Mira's refusal before briefing and Arden's dialogue after the durable registration. |
| w17 | Covered, unverified, needs CI | [w17.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w17.rs#L9) Checks the initial refusal and visible first-pit state against the durable match and entry fee. |
| w18 | Covered, unverified, needs CI | [w18.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w18.rs#L14) Checks the committed projection's visible creature and orientation and preserves the durable revision after the stale edit. |
| w19a | Covered, unverified, needs CI | [w19a.rs:8](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w19a.rs#L8) Checks the awarded inventory, consumed source refusal, and craft receipt. |
| w19b | Covered, unverified, needs CI | [w19b.rs:8](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w19b.rs#L8) Checks inventory and the planting receipt after both a definitive rollback and a successful retry. |
| w19c | Covered, unverified, needs CI | [w19c.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w19c.rs#L11) Checks both client effects, the retired rocket, and refusal of another use. |
| w19d | Covered, unverified, needs CI | [w19d.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w19d.rs#L13) Uses the shipped mount token, checks visible use feedback and backpack removal against one durable mount grant, and refuses another use. |
| w19e | Covered, unverified, needs CI | [w19e.rs:4](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w19e.rs#L4) Checks all eight anniversary outputs in the client inventory and the durable craft, then refuses use of the consumed source. |
| w20a | Covered, unverified, needs CI | [w20a.rs:7](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w20a.rs#L7) Checks visible clock and ambient RGB, stream close when the clock is unavailable, and the admitted generation row. |
| w20b | Covered, unverified, needs CI | [w20b.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w20b.rs#L14) Checks the caster's rendered light, mana and durable last-position vitals after a successful Light cast and a cooldown refusal. |
| w21 | Covered, unverified, needs CI | [w21.rs:8](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w21.rs#L8) Checks the visible difficulty draft, profile refusal, and durable draft row. |
| w22a | Covered, unverified, needs CI | [w22a.rs:5](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w22a.rs#L5) Opens the generated 20-entry Rat corpse on the client and checks matching durable custody together with the stale handle refusal. |
| w22b | Covered, unverified, needs CI | [w22b.rs:5](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w22b.rs#L5) Checks visible and durable Rat loot with active and expired Wealth Duplex, including stale corpse handle refusal. |
| w23 | Covered, unverified, needs CI | [w23.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w23.rs#L13) Checks temple arrival, durable town, and the Barbarian Test refusal. |
| w24 | Covered, unverified, needs CI | [w24.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/w24.rs#L9) Checks the client cue and explicit stop at the boundary of an authored city mask under the durable session. The fixture supplies movement across the mask. |
| hireling | Bug-fixed fixture, unverified, needs CI | [hireling.rs:5](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/hireling.rs#L5) Uses a committed House handoff, reads Query with the hireling in and out of its lamp, checks both durable query receipts, and refuses a remote summon. The old position/dismiss predicate named by the ignore is absent at the pinned base. |

## Exact PostgreSQL cases for CI

Every case below is unverified, needs CI. Run each against PostgreSQL and again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Run the `bundle_gates_tests` module and dispatch test Clippy on the same head. Hireling's fixture repair is `1a073ad9c45d01806ca8677702c9a4ab2b5b535f`. A dispatch red-to-green result has yet to be established.

The first field sets `OTERYN_DISPATCH_PG_SHARD`. The second is the exact Rust test name after `cargo test -p oteryn-gameplay-dispatch --lib` and before `-- --exact`.

```text
4/4 gameplay_transport::monk_save::postgres_tests::monster_attacks::client_e2e_ai::client_e2e_w01a_rat_chases_then_flees_and_cannot_bite_at_range
2/4 gameplay_transport::monk_save::postgres_tests::f_w01b_respawn_job::client_e2e::client_e2e_w01b_respawn_after_warning_and_stale_target_refusal
4/4 gameplay_transport::monk_save::postgres_tests::monster_attacks::client_e2e_attack::client_e2e_w01c_hunter_arrow_damage_and_duplicate_turn_suppression
2/4 gameplay_transport::monk_save::postgres_tests::boss_encounter::client_e2e::client_e2e_w02_cooldown_list_and_unavailable_lever_refusal
1/4 gameplay_transport::monk_save::postgres_tests::boss_rewards::client_e2e::client_e2e_w03_reward_collection_and_full_backpack_refusal
4/4 gameplay_transport::monk_save::postgres_tests::cyclopedia_raid_warnings::client_e2e::client_e2e_w04_scheduled_raid_warnings_and_catalogue_mismatch
2/4 gameplay_transport::monk_save::postgres_tests::server_save_countdown::client_e2e::client_e2e_w05a_save_warning_and_retirement_suppression
1/4 gameplay_transport::monk_save::postgres_tests::world_event::client_e2e_daily::client_e2e_w05b_grimvale_draw_and_stale_reset_refusal
4/4 gameplay_transport::monk_save::postgres_tests::f_w05c_stale_conversation::client_e2e::client_e2e_w05c_day_npc_replaces_night_and_refuses_old_dialogue
1/4 gameplay_transport::monk_save::postgres_tests::world_event::client_e2e_seasonal::client_e2e_w05d_halloween_and_stale_reset_refusal
3/4 gameplay_transport::monk_save::postgres_tests::echo_warden::client_e2e::client_e2e_w06_echo_portal_entry_and_blocked_step_refusal
3/4 gameplay_transport::monk_save::postgres_tests::soulpit_shared_entry::client_e2e::client_e2e_w07_soul_core_entry_and_wave_capacity_refusal
2/4 gameplay_transport::monk_save::postgres_tests::animus_mastery::client_e2e::client_e2e_w08_completed_species_xp_and_read_refusal
2/4 gameplay_transport::monk_save::postgres_tests::drome_cube::client_e2e::client_e2e_w09_drome_cube_reward_and_full_backpack_refusal
2/4 gameplay_transport::monk_save::postgres_tests::f_w10_primal_flow::client_e2e::client_e2e_w10_hazard_selection_and_locked_level_refusal
2/4 gameplay_transport::monk_save::postgres_tests::srx3_taints::client_e2e::client_e2e_w11_private_taints_and_unavailable_room_refusal
4/4 gameplay_transport::monk_save::postgres_tests::cyclopedia_poi_sampling::client_e2e::client_e2e_w12_discovery_progress_and_unaffordable_donation
1/4 gameplay_transport::monk_save::postgres_tests::f_w13_query::client_e2e::client_e2e_w13_daily_boost_and_unavailable_pools
3/4 gameplay_transport::monk_save::postgres_tests::f_w15b_settlement::client_e2e_log::client_e2e_w15a_started_quest_list_and_unknown_quest_refusal
3/4 gameplay_transport::monk_save::postgres_tests::f_w15b_settlement::client_e2e_chest::client_e2e_w15b_quest_chest_reward_and_second_claim_refusal
1/4 gameplay_transport::monk_save::postgres_tests::windward_survey_room::client_e2e::client_e2e_w15d_windward_survey_and_premature_report_refusal
3/4 gameplay_transport::monk_save::postgres_tests::f_w16_expedition::client_e2e::client_e2e_w16_radiant_expedition_registration_and_early_return_refusal
1/4 gameplay_transport::monk_save::postgres_tests::arena_match::client_e2e::client_e2e_w17_arena_entry_fee_and_premature_advance_refusal
1/4 gameplay_transport::monk_save::postgres_tests::house_podium_dispatch::client_e2e::client_e2e_w18_podium_projection_and_stale_edit_refusal
3/4 gameplay_transport::monk_save::postgres_tests::f_w19a_reward_bag::client_e2e::client_e2e_w19a_music_box_reward_and_consumed_source_refusal
2/4 gameplay_transport::monk_save::postgres_tests::item_seed_planting::client_e2e::client_e2e_w19b_seed_planting_and_commit_refusal
2/4 gameplay_transport::monk_save::postgres_tests::f_w19c_novelty_use::client_e2e::client_e2e_w19c_rocket_effect_and_spent_rocket_refusal
2/4 gameplay_transport::monk_save::postgres_tests::nx5_cosmetics::client_e2e::client_e2e_w19d_mount_token_unlock_and_spent_token_refusal
3/4 gameplay_transport::monk_save::postgres_tests::f_w19a_reward_bag::anniversary_client_e2e::client_e2e_w19e_anniversary_gift_and_consumed_source_refusal
2/4 gameplay_transport::monk_save::postgres_tests::f_w20a_daylight::client_e2e::client_e2e_w20a_daylight_transition_and_unavailable_clock
2/4 gameplay_transport::monk_save::postgres_tests::f_uispellbar_cast::client_e2e::client_e2e_w20b_light_cast_and_cooldown_refusal
4/4 gameplay_transport::monk_save::postgres_tests::boss_difficulty::client_e2e::client_e2e_w21_difficulty_draft_and_profile_refusal
4/4 gameplay_transport::monk_save::postgres_tests::w22a_loot::client_e2e_base::client_e2e_w22a_base_loot_in_corpse_and_invalid_handle_refusal
4/4 gameplay_transport::monk_save::postgres_tests::w22a_loot::client_e2e_modifiers::client_e2e_w22b_wealth_duplex_corpse_bonus_and_expired_modifier
2/4 gameplay_transport::monk_save::postgres_tests::character_home_town::client_e2e::client_e2e_w23_citizenship_and_svargrond_quest_refusal
1/4 gameplay_transport::monk_save::postgres_tests::ambient_b24::client_e2e::client_e2e_w24_ambient_city_loop_and_outside_stop
4/4 gameplay_transport::monk_save::postgres_tests::client_e2e::hireling::client_e2e_hireling
```

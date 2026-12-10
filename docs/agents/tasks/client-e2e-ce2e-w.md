# Client E2E coverage for the W mechanics

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The client cases use the native client runtime and UI reducers over the composed dispatch connection with a disposable PostgreSQL fixture. Cargo formatting and the source shard inventory can run in Cloud. Dispatch compilation, the database runs with and without the admin route, the bundle gate and integration evidence are pending CI.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| w13 | Covered, unverified, needs CI | `client_e2e_w13_daily_boost_and_unavailable_pools` checks the visible boost selection and refusal against the persisted reset-epoch selection. |
| w19a | Covered, unverified, needs CI | `client_e2e_w19a_music_box_reward_and_consumed_source_refusal` checks the awarded inventory, consumed source refusal, and craft receipt. |
| w21 | Covered, unverified, needs CI | `client_e2e_w21_difficulty_draft_and_profile_refusal` checks the visible difficulty draft, profile refusal, and durable draft row. |
| w19c | Covered, unverified, needs CI | `client_e2e_w19c_rocket_effect_and_spent_rocket_refusal` checks both client effects, the retired rocket, and refusal of another use. |
| w19e | Covered, unverified, needs CI | `client_e2e_w19e_anniversary_gift_and_consumed_source_refusal` checks all eight anniversary outputs in the client inventory and the durable craft, then refuses use of the consumed source. |
| w20a | Covered, unverified, needs CI | `client_e2e_w20a_daylight_transition_and_unavailable_clock` checks visible clock and ambient RGB, stream close when the clock is unavailable, and the admitted generation row. |
| Hireling | Covered, unverified, needs CI | `client_e2e_hireling` uses a committed House handoff, reads Query with the hireling in and out of its lamp, checks both durable query receipts, and refuses a remote summon. The old position/dismiss predicate named by the ignore is absent at the pinned base. |
| w03 | Covered, unverified, needs CI | `client_e2e_w03_reward_collection_and_full_backpack_refusal` browses and collects durable personal rewards, then checks the visible capacity refusal and the remaining reward row. |
| w08 | Covered, unverified, needs CI | `client_e2e_w08_completed_species_xp_and_read_refusal` displays a persisted mastery and its XP bonus, then preserves the visible list when the durable reader fails. |
| w23 | Covered, unverified, needs CI | `client_e2e_w23_citizenship_and_svargrond_quest_refusal` checks temple arrival, durable town, and the Barbarian Test refusal. |
| w05b | Covered, unverified, needs CI | `client_e2e_w05b_grimvale_draw_and_stale_reset_refusal` checks the world-event panel against the durable daily draw observation and refuses a stale reset epoch. |
| w05d | Covered, unverified, needs CI | `client_e2e_w05d_halloween_and_stale_reset_refusal` checks the Halloween announcement from a real reset and its durable observation, plus a stale-epoch refusal. |
| w16 | Covered, unverified, needs CI | `client_e2e_w16_radiant_expedition_registration_and_early_return_refusal` checks Mira's refusal before briefing and Arden's dialogue after the durable registration. |
| w05c | Covered, unverified, needs CI | `client_e2e_w05c_day_npc_replaces_night_and_refuses_old_dialogue` observes the rotated NPCs, refuses interaction with the retired actor, and checks the active session and absence of trade receipts. |
| w09 | Covered, unverified, needs CI | `client_e2e_w09_drome_cube_reward_and_full_backpack_refusal` checks the full-pack refusal, awarded concoction and status text against the source quantity and durable reward proof. |
| w17 | Covered, unverified, needs CI | `client_e2e_w17_arena_entry_fee_and_premature_advance_refusal` checks the initial refusal and visible first-pit state against the durable match and entry fee. |
| w02 | Covered, unverified, needs CI | `client_e2e_w02_cooldown_list_and_unavailable_lever_refusal` checks the character's visible cooldown against its durable row and refuses a lever without an admitted room. |
| w05a | Covered, unverified, needs CI | `client_e2e_w05a_save_warning_and_retirement_suppression` applies the client warning from the durable planned reset and confirms that retirement suppresses another warning. The countdown pass uses controlled observation times. |
| w18 | Covered, unverified, needs CI | `client_e2e_w18_podium_projection_and_stale_edit_refusal` checks the committed projection's visible creature and orientation and preserves the durable revision after the stale edit. |
| w04 | Covered, unverified, needs CI | `client_e2e_w04_scheduled_raid_warnings_and_catalogue_mismatch` checks the area and subarea warning markers from a real scheduler firing, then confirms a mismatched catalogue refuses the query without altering the firing. |
| w10 | Covered, unverified, needs CI | `client_e2e_w10_hazard_selection_and_locked_level_refusal` checks the visible Hazard levels from the durable row and the refusal to select a locked level. |
| w11 | Covered, unverified, needs CI | `client_e2e_w11_private_taints_and_unavailable_room_refusal` checks the private taint display and a refused Soul War admission against durable taints and activity rows. |
| w12 | Covered, unverified, needs CI | `client_e2e_w12_discovery_progress_and_unaffordable_donation` checks visible discovery progress after STEP and an unaffordable donation against the persisted POI mask and pool. |
| w19b | Covered, unverified, needs CI | `client_e2e_w19b_seed_planting_and_commit_refusal` checks inventory and the planting receipt after both a definitive rollback and a successful retry. |
| w24 | Covered, unverified, needs CI | `client_e2e_w24_ambient_city_loop_and_outside_stop` checks the client cue and explicit stop at the boundary of an authored city mask under the durable session. The fixture supplies movement across the mask. |
| w15a | Covered, unverified, needs CI | `client_e2e_w15a_started_quest_list_and_unknown_quest_refusal` lists the started quest from a durable transition and confirms an unlisted quest leaves the journal and receipt untouched. |
| w15b | Covered, unverified, needs CI | `client_e2e_w15b_quest_chest_reward_and_second_claim_refusal` opens the quest reward chest over the native session, checks the visible reward stack and durable claim, and refuses a second opening. |
| w19d | Covered, unverified, needs CI | `client_e2e_w19d_mount_token_unlock_and_spent_token_refusal` uses the shipped mount token, checks visible use feedback and backpack removal against one durable mount grant, and refuses another use. |
| w07 | Covered, unverified, needs CI | `client_e2e_w07_soul_core_entry_and_wave_capacity_refusal` checks the visible Instance handoff and Soul Core debit, then checks source state and custody in a fixture with insufficient wave capacity. |
| w15d | Covered, unverified, needs CI | `client_e2e_w15d_windward_survey_and_premature_report_refusal` checks the Windward NPC dialogue and durable quest receipt after refusing a report before floor inspection. |
| w20b | Covered, unverified, needs CI | `client_e2e_w20b_light_cast_and_cooldown_refusal` checks the caster's rendered light, mana and durable last-position vitals after a successful Light cast and a cooldown refusal. |
| w06 | Covered, unverified, needs CI | `client_e2e_w06_echo_portal_entry_and_blocked_step_refusal` checks the visible portal, a blocked step and successful entry without a premature reward, on the existing durable Echo reward fixture. |
| w22a | Covered, unverified, needs CI | `client_e2e_w22a_base_loot_in_corpse_and_invalid_handle_refusal` opens the generated 20-entry Rat corpse on the client and checks matching durable custody together with the stale handle refusal. |
| w22b | Covered, unverified, needs CI | `client_e2e_w22b_wealth_duplex_corpse_bonus_and_expired_modifier` checks visible and durable Rat loot with active and expired Wealth Duplex, including stale corpse handle refusal. |

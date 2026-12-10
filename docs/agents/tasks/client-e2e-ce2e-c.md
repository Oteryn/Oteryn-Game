# Client E2E ce2e-c

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The fixture establishes the
PostgreSQL controller and acknowledges bootstrap. The native client session
consumes dispatch's actual join snapshot and later gameplay frames. Each
new test is mounted under its existing PostgreSQL fixture's shard.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| c01 | Covered, unverified, needs CI | `f_c03_native::c01::client_e2e_c01_melee_uses_fight_modes_and_awards_one_kill`. Client sees the mode change, stale-target refusal, target selection and melee kill. The XP receipt count is one. |
| c02 | Covered, unverified, needs CI | `ranged_attack::c02::client_e2e_c02_bow_damages_a_visible_target_and_spends_ammunition`. Client sees the stale-target refusal, then the legal bow target and its removal. One durable arrow is spent per paid swing. |
| c03 | Covered, unverified, needs CI | `f_c03_native::c03::client_e2e_c03_perfect_shot_leech_updates_health_and_mana`. Client sees the stale-target refusal and subsequent perfect-shot leech. The last-position checkpoint matches the health and mana shown. |
| c04 | Covered, unverified, needs CI | `f_c04_native_cast::c04::client_e2e_c04_heals_and_shows_cooldown_without_paying_twice`. Exura updates client health and mana. A repeated cast shows cooldown feedback and leaves one paid receipt. |
| c05 | Covered, unverified, needs CI | `f_c05_find_person::c05::client_e2e_c05_exiva_shows_private_location_and_refuses_while_cooling_down`. Exiva produces the player's private location event and charges mana once. The cooldown refusal reveals no location. |
| c06 | Covered, unverified, needs CI | `f_c06_conjure::c06::client_e2e_c06_conjures_one_rune_and_refuses_a_second_cast`. Client inventory and vitals show one conjure. The cooldown refusal preserves the minted rune and the single durable receipt. |
| c07 | Covered, unverified, needs CI | `field_runes::c07::client_e2e_c07_fire_field_appears_and_protection_zone_refuses`. The map displays the field, the client steps onto it, and one durable field and receipt exist. The protected cast preserves the rune and leaves no field. |
| c08 | Covered, unverified, needs CI | `f_i14_potions::c08::client_e2e_c08_food_condition_is_presented_and_invalid_refresh_is_refused`. The condition panel shows the timed food condition from a paid food use and displays the error for a malformed refresh. The durable use and stack debit occur once. |
| c09 | Covered, unverified, needs CI | `f_i14_potions::c09::client_e2e_c09_food_regenerates_vitals_and_full_refusal_preserves_the_stack`. Food decrements the client inventory and regenerates health and mana. A full actor preserves the stack and writes no food-use record. |
| c10 | Covered, unverified, needs CI | `f_c10_rest_status::c10::client_e2e_c10_rest_regenerates_soul_and_rejects_a_bad_refresh`. The client sees the earned soul point, an active resting bonus and the malformed-refresh refusal. The last-position row stores the soul total. |
| c11 | Covered, unverified, needs CI | `f_c04_native_cast::c11::client_e2e_c11_focus_serenity_fills_and_persists_the_harmony_display`. Focus Serenity fills the client's Harmony display and shows the Serene effect. A cooldown refusal leaves vitals unchanged. The Monk save persists five Harmony and the forced duration. |
| c12 | Covered, unverified, needs CI | `f_c12_equipped_cast::c12::client_e2e_c12_equipped_augment_shortens_the_visible_spell_cooldown`. The action bar shows the worn reduction and a second cast is refused. The build records one spell's mana training. |
| c13 | Covered, unverified, needs CI | `f_c13_summon::c13::client_e2e_c13_familiar_cast_and_level_refusal_are_visible`. The cast adds a visible creature and debits mana, with an open familiar checkpoint. The level refusal preserves vitals, visibility and the durable checkpoint. |
| c14 | Covered, unverified, needs CI | `automatic_spell::c14::client_e2e_c14_level_up_changes_the_player_spell_catalog`. The client sees a level-gated spell and refusal, then sees the spell learned after a durable level award. The known-spell row persists through replay. |
| c16a | Covered, unverified, needs CI | `f_c16a_barrier::c16a::client_e2e_c16a_wall_is_visible_and_blocks_movement`. The occupied target refuses without debiting the stack. The legal cast renders a wall, blocks the step, and leaves a durable wall and one spent charge. |
| c16b | Covered, unverified, needs CI | `f_c16b_native::c16b::client_e2e_c16b_paralyze_spends_a_charge_only_after_login_protection`. The login-protected cast shows refusal and leaves the stack alone. The legal cast spends one charge and applies paralysis with one durable use and contact row. |
| c16c | Covered, unverified, needs CI | `f_c16c_companion_runes::c16c::client_e2e_c16c_convince_charges_mana_and_refuses_an_underfunded_cast`. The funded cast spends one charge and the species mana, and records acquisition of the rat. The underfunded cast preserves vitals, charges and the empty receipt set. |
| c16d | Covered, unverified, needs CI | `f_c16d_native_runes::c16d::client_e2e_c16d_disintegrate_spends_a_rune_only_on_the_reachable_stack`. The native position-use builder drives the obstruction refusal and the legal use. The inventory and durable stack retirement agree. |
| c17b | Covered, unverified, needs CI | `a4_invisible::c17b::client_e2e_c17b_invisibility_appears_in_conditions_and_cannot_be_recast`. The timed Invisible status is shown after the cast and a second cast cools down. The durable receipt records only the first payment. |
| c17c | Covered, unverified, needs CI | `f_c17c_cast_gates::c17c::client_e2e_c17c_creature_illusion_changes_the_visible_outfit_after_refusal`. An empty name shows the private refusal and preserves the outfit. A valid donor changes the rendered look and writes one payment. |
| c18a | Covered, unverified, needs CI | `f_c18a_held_target::c18a::client_e2e_c18a_scorch_aims_from_the_held_target_and_refuses_without_it`. Aimed Scorch first requires a target, then takes the held target's direction. The client sees the hit creature disappear and exactly eight mana is debited in the receipt. |
| c18b | Covered, unverified, needs CI | `crosshair_spells::c18b::client_e2e_c18b_divine_barrage_uses_the_clicked_tile_after_target_selection`. A clicked tile cannot substitute for a required held target. The accepted click damages the target and creates a single durable mana debit. |
| c19a | Covered, unverified, needs CI | `f_c19b_first_login::c19a::client_e2e_c19a_first_join_shows_one_backpack_and_failed_grant_blocks_entry`. The first inventory contains one durable starter backpack. A failed starter write produces the live join refusal and leaves no starter row. |
| c19b | Covered, unverified, needs CI | `f_c19b_first_login::c19b::client_e2e_c19b_first_join_projects_the_paladin_kit_and_refuses_a_failed_grant`. The client kit matches exact durable equipment slots and ordered bag items. A failed kit grant blocks the join and leaves no partial items. |
| c20a | Covered, unverified, needs CI | `death_publication::c20a::client_e2e_c20a_death_report_shows_the_committed_experience_loss`. The client report rejects malformed input and shows the exact loss from the committed XP receipt. |
| c20c | Covered, unverified, needs CI | `death_publication::c20c::client_e2e_c20c_death_notice_names_the_consumed_blessing`. A malformed report request refuses. The death notice names the blessing consumed in the receipt and removed from holdings. |
| c20d | Covered, unverified, needs CI | `death_publication::c20d::client_e2e_c20d_temple_respawn_requires_a_committed_death`. The transport without a progression binding shows lethal vitals and no committed occurrence. A committed death moves the live client to the temple and consumes the pending respawn. |

Run the exact test names in the dispatch PG harness with its PostgreSQL route
configured, then again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Run
`bundle_gates_tests` and the dispatch Clippy test check in CI. Cloud is
restricted to non-dispatch compilation and source checks.

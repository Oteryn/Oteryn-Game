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
| c12 | Covered, unverified, needs CI | `f_c12_equipped_cast::c12::client_e2e_c12_equipped_augment_shortens_the_visible_spell_cooldown`. The action bar shows the worn reduction and a second cast is refused. The build records one spell's mana training. |
| c13 | Covered, unverified, needs CI | `f_c13_summon::c13::client_e2e_c13_familiar_cast_and_level_refusal_are_visible`. The cast adds a visible creature and debits mana, with an open familiar checkpoint. The level refusal preserves vitals, visibility and the durable checkpoint. |
| c16a | Covered, unverified, needs CI | `f_c16a_barrier::c16a::client_e2e_c16a_wall_is_visible_and_blocks_movement`. The occupied target refuses without debiting the stack. The legal cast renders a wall, blocks the step, and leaves a durable wall and one spent charge. |
| c16b | Covered, unverified, needs CI | `f_c16b_native::c16b::client_e2e_c16b_paralyze_spends_a_charge_only_after_login_protection`. The login-protected cast shows refusal and leaves the stack alone. The legal cast spends one charge and applies paralysis with one durable use and contact row. |
| c16c | Covered, unverified, needs CI | `f_c16c_companion_runes::c16c::client_e2e_c16c_convince_charges_mana_and_refuses_an_underfunded_cast`. The funded cast spends one charge and the species mana, and records acquisition of the rat. The underfunded cast preserves vitals, charges and the empty receipt set. |
| c17c | Covered, unverified, needs CI | `f_c17c_cast_gates::c17c::client_e2e_c17c_creature_illusion_changes_the_visible_outfit_after_refusal`. An empty name shows the private refusal and preserves the outfit. A valid donor changes the rendered look and writes one payment. |

Run the exact test names in the dispatch PG harness with its PostgreSQL route
configured, then again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Run
`bundle_gates_tests` and the dispatch Clippy test check in CI. Cloud is
restricted to non-dispatch compilation and source checks.

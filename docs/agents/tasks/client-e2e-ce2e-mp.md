# Client E2E coverage for movement and progression

Base: `6b1ab3d8ea7fcce052221075f289ea1d6731a564`

The test names below are under `gameplay_transport::monk_save::postgres_tests::client_e2e`.
Run each once with the PostgreSQL admin URL and once with it unset. The owner
deferred dispatch compilation, bundle gate tests and both dispatch runs to CI.
The coverage entries describe the assertions in source. Execution is unverified,
needs CI.

| Mechanic | Status | Case and evidence |
| --- | --- | --- |
| M01 | Covered | `m01::client_e2e_m01_paced_walk` observes a paced step, rejects a blocked destination, and saves the observed position on logout. |
| M02 | Covered | `m02::client_e2e_m02_far_door_use_walks_then_retries` observes an unreachable door refusal and a reachable door opened after automatic approach, and saves the final position. |
| M03 | Covered | `m03::client_e2e_m03_teleport_floor_change` observes a blocked step and a floor-changing teleport, then verifies the durable landing position. |
| M05 | Covered | `m05::client_e2e_m05_door_opens_passage` observes the closed door blocking a step, the open map appearance and revision after USE, and the durable position reached through it. |
| M06 | Covered | `m06::client_e2e_m06_key_unlock` shows the wrong-key refusal and the door opening for the correct key, then persists the position reached through the door. |
| M07 | Covered | `m07::client_e2e_m07_rope_spot_ascent` refuses bare use of a rope spot, then shows the ascent with a carried rope and persists the landing. |
| M08 | Covered | `m08::client_e2e_m08_shovel_opens_terrain` refuses an unrelated tool and confirms the opened hole on the client map and in the durable terrain transform. |
| M09 | Covered | `m09::client_e2e_m09_ice_fishing` shows one catch, one bait consumed and the spent hole, then refuses a second catch with matching durable inventory and craft receipt. |
| M10 | Covered | `m10::client_e2e_m10_spike_trap` observes a blocked step, then the spike trap activation and damage, and verifies the saved health and position. |
| M11a | Covered | `m11a::client_e2e_m11a_levitate` renders an invalid-direction refusal and an upward teleport, then checks the durable position and mana. |
| M11b | Covered | `m11b::client_e2e_m11b_magic_rope` rejects a parameter to Magic Rope and shows the teleport from a rope spot, with durable position and mana. |
| P01 | Covered | `p01::client_e2e_p01_bestiary_completion_and_locked_charm` shows the completed race and charm-point balance, refuses assignment of a locked charm and checks the durable race count. |
| P02 | Covered | `p02::client_e2e_p02_boss_points_and_slot_gate` shows the boss-point balance and locked slot refusal, with unchanged boss progress and no slot row. |
| P03 | Covered | `p03::client_e2e_p03_prey_select` selects an offered creature, retains it when a locked slot refuses reroll, and checks its durable hunting timer. |
| P04 | Covered | `p04::client_e2e_p04_weekly_board_start` starts a weekly board and refuses to replace it, preserving the player view and the entire durable board. |
| P05 | Covered | `p05::client_e2e_p05_talisman_upgrade` shows a rank-one upgrade and insufficient points on the next attempt, with the exact durable rank and balance. |
| P06 | Covered | `p06::client_e2e_p06_wheel_save_and_budget_refusal` confirms one allocated point and refuses an over-budget save, retaining the exact displayed allocation and one durable slot and receipt. |
| P07 | Covered | `p07::client_e2e_p07_atelier_lock_and_stale_refusal` locks a gem and refuses an edit from an older revision, leaving the gem locked in the refreshed client view and the durable Atelier state. |
| P09 | Covered | `p09::client_e2e_p09_remote_daily_reward` refuses a tokenless claim and confirms the claimed wall, token debit, and one claim and reward line. |
| P10 | Covered | `p10::client_e2e_p10_resting_area_bonuses` projects the persisted streak and resting bonuses, then clears the snapshot on server refusal. |
| P11 | Covered | `p11::client_e2e_p11_private_achievement_page` shows the granted achievement with its timestamp and refuses a foreign query. |
| P12a | Covered | `p12a::client_e2e_p12a_title_selection` selects an earned title and refuses an unearned one, preserving the selected title and revision. |
| P12b | Covered | `p12b::client_e2e_p12b_badge_visibility` hides an earned badge, verifies the rendered public visibility and the durable visibility and receipt, and refuses a foreign query. |
| P12c | Covered | `p12c::client_e2e_p12c_private_kill_history` shows the recorded PvP kill and refuses a foreign history query without consent. |
| P13 | Covered | `p13::client_e2e_p13_loyalty_skill_projection` displays base and boosted magic levels, preserves the confirmed view on refusal and checks the durable projection and build. |
| P14 | Covered | `p14::client_e2e_p14_offline_training_statue` refuses an unresolved handle, confirms the statue logout and verifies the durable training marker and selected skill. |
| P15 | Covered | `p15::client_e2e_p15_exercise_last_charge` refuses an unresolved weapon, shows training running and settling, and verifies the one-charge checkpoint. |
| P16 | Covered | `p16::client_e2e_p16_blessing_holdings` shows a durable blessing and clears the holdings result on a refused refresh. |
| P17 | Covered | `p17::client_e2e_p17_exiva_privacy` confirms the saved allow-all mode and refuses to add an unresolved player. |
| P18 | Covered | `p18::client_e2e_p18_dust_to_slivers` displays the committed conversion and insufficient-dust refusal, with one applied operation and exact resource balances. |
| P19 | Covered | `p19::client_e2e_p19_find_fiend` shows the selected fiend’s relative position and private effect, refuses a parameter and verifies the persisted mana debit. |
| P21 | Covered | `p21::client_e2e_p21_imbuement_scroll_and_occupied_slot` shows Basic Strike after applying a scroll, refuses an occupied slot and verifies the durable imbuement and scroll debit. |
| P22a | Covered | `p22a::client_e2e_p22a_bestiary_membership` shows the added rat, refuses an unknown race and retains the exact membership in the panel and PostgreSQL. |
| P22b | Covered | `p22b::client_e2e_p22b_bosstiary_kill_gate` refuses an uncredited boss and shows Ferumbras at one kill after credit, with the matching durable membership. |
| P22c | Covered | `p22c::client_e2e_p22c_tracker_survives_reconnect` restores the tracker from the successor join snapshot and retains it after a refused edit. |

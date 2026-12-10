# Client E2E coverage for E and I mechanics

Base commit `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The mechanic definitions are in [the Crystal re-audit](../../architecture/reviews/OTERYN_GAME_CRYSTAL_REAUDIT_2026-10-28.md#b-mechanic-by-mechanic).

The owner directed Codex Cloud to leave dispatch compilation and PostgreSQL validation to CI. Coverage in this record means a case was authored. Dispatch compilation, PostgreSQL results and the route-less run remain unverified until CI executes them.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| E01 | Covered, needs CI | `client_e2e_e01_bank_dialogue_deposits_and_refuses_zero_amount` checks banker prompts, carried balance and posted bank ledger. |
| E02 | Covered, needs CI | `client_e2e_e02_banker_exchanges_carried_coins_and_refuses_shortfall` checks the client conversation and the fenced backpack exchange against a later shortfall. |
| E03 | Covered, needs CI | `client_e2e_e03_coin_conversion_updates_backpack_and_refuses_short_stack` checks short-stack feedback, visible conversion and durable receipt and coin custody. |
| E05 | Covered, needs CI | `client_e2e_e05_market_cancel_returns_escrow_and_refuses_second_cancel` checks own offers, cancellation history and returned sell escrow, followed by a duplicate-cancel refusal. |
| E06 | Covered, needs CI | `client_e2e_e06_market_history_expires_offer_and_refuses_cancel` checks command-driven expiry in history, returned sell escrow, and refusal to cancel the expired offer. |
| E07 | Covered, needs CI | `client_e2e_e07_stow_and_chosen_withdraw_refuses_excess` checks stash quantities and player feedback for stow, an excessive withdrawal and a chosen-count withdrawal. |
| E08 | Covered, needs CI | `client_e2e_e08_retrieve_all_updates_custody_and_refuses_empty_retrieval` checks search, detail, successful retrieval, an empty retrieval and final custody. |
| E09 | Covered, needs CI | `client_e2e_e09_mailbox_drop_delivers_letter_and_refuses_unknown_recipient` uses the visible mailbox to post a letter, verifies recipient Inbox custody and refuses an unknown addressee. |
| E10 | Covered, needs CI | `client_e2e_e10_store_purchase_updates_history_and_refuses_stale_quote` checks a stale quote, accepted sword purchase, rendered history and durable purchase and delivery rows. |
| E11 | Covered, needs CI | `client_e2e_e11_gift_shows_receipt_and_refuses_insufficient_coins` checks the visible gift quote, insufficient-balance feedback, receipt and durable transfer journal using the existing Platform fixture. Character Bazaar setup is owned by Platform. |
| I01 | Covered, needs CI | `client_e2e_i01_counted_drop_updates_inventory_and_refuses_excess` checks the split stack and preserves the live backpack and durable custody when a request exceeds the remainder. |
| I04 | Covered, needs CI | `client_e2e_i04_write_once_displays_text_and_blocks_overwrite` checks the sealed item and read-only text window after the server refuses an overwrite. |
| I05 | Covered, needs CI | `client_e2e_i05_timed_use_spends_charge_and_refuses_stale_revision` checks inspected charges and revision, a real charge use and an old-revision refusal against the durable timed row. |
| I07 | Covered, needs CI | `client_e2e_i07_quick_loot_filter_is_visible_and_refuses_full_list` checks one persisted quick-loot filter and preserves the visible list when the server refuses a list overflow. |
| I08 | Covered, needs CI | `client_e2e_i08_primal_bag_draw_is_visible_and_overweight_use_refuses` checks the Primal Bag draw, displayed items, craft record and an overweight refusal. |
| I09 | Covered, needs CI | `client_e2e_i09_rotation_updates_item_and_refuses_keyed_chair` checks the authored chair rotation in the live inventory and PostgreSQL and refuses a keyed chair. |
| I10 | Covered, needs CI | `client_e2e_i10_pour_swaps_visible_fluid_subtypes_and_refuses_self` checks fluid subtypes and the two durable transitions, then refuses a pour onto the same container. |
| I11 | Covered, needs CI | `client_e2e_i11_chocolate_dough_mixes_and_refuses_reversed_inputs` checks one carried food recipe on the client and in the craft record, with reversed ingredients refused. |
| I12 | Covered, needs CI | `client_e2e_i12_pick_refines_one_stone_and_refuses_wrong_tool` checks the visible refinement reward, retained pick, durable source quantity and refusal with the wrong tool. |
| I13 | Covered, needs CI | `client_e2e_i13_covet_bag_draw_is_visible_and_overweight_use_refuses` checks the Bag You Covet draw, displayed items, craft record and an overweight refusal. |
| I14 | Covered, needs CI | `client_e2e_i14_health_potion_heals_and_refuses_during_exhaustion` checks the healing delta, consumed potion, returned flask and same-clock refusal. |
| I15 | Covered, needs CI | `client_e2e_i15_worn_energy_ring_spends_two_mana_per_damage_and_refuses_wrong_slot` checks wrong-slot refusal, the active ring row, and the HUD mana and health after a server-owned hit. |
| I17a | Covered, needs CI | `client_e2e_i17a_hotkey_equips_by_definition_and_refuses_missing_copy` checks the helmet in the visible head slot and durable equipment, then refuses a missing sword. |
| I17b | Covered, needs CI | `client_e2e_i17b_toggle_returns_worn_item_and_refuses_full_backpack` checks a full-backpack toggle refusal followed by the sword returning to carried custody. |
| I17c | Covered, needs CI | `client_e2e_i17c_hotkey_routes_ammo_to_quiver_and_refuses_missing_stack` checks that the worn quiver gains the arrows on the client and in durable custody, then refuses a second source-less request. |
| I17d | Covered, needs CI | `client_e2e_i17d_ring_equips_and_refuses_while_jewelry_cools_down` checks the ring and remaining spare on the client and in PostgreSQL across a same-clock refusal. |
| I18a | Covered, needs CI | `client_e2e_i18a_browse_walks_to_tile_and_refuses_other_floor` opens the distant tile, checks the live view, refuses another floor and checks unchanged custody. |
| I18b | Covered, needs CI | `client_e2e_i18b_ground_round_trip_and_locked_window_refusal` checks the locked destination refusal and both directions of the real item move against the live view, ground row, backpack row and move receipts. |
| I18c | Covered, needs CI | `client_e2e_i18c_ground_bag_up_keeps_window_and_root_up_refuses` checks both field windows, refuses Up at the root, and checks the ground bag row and unchanged receipt count. |
| I19 | Covered, needs CI | `client_e2e_i19_enchanted_gem_changes_weapon_and_refuses_invalid_target` checks weapon enchanting, its durable charged form, and rejection of an invalid target. |

CI should run the named cases with a PostgreSQL admin route and again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset, plus `bundle_gates_tests`. Re-run the five `browse_field_postgres_*` cases because the three client cases share their PostgreSQL setup.

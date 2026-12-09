# Core test coverage

- Base SHA: `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4`
- PostgreSQL: **on** (authenticated preflight and test admin URL exported)
- Toolchain: retained Cloud Rust `1.100.0` with `cargo-llvm-cov 0.9.4`
- Wall time from test start through LCOV export: **00:07:15**
- Line coverage: **86.63%** (66,217/76,437 lines)
- Function coverage: **84.88%** (5,797/6,830 functions)
- Failed tests: **1**

The test command used `--no-fail-fast`. After its nonzero exit, LCOV was exported from the collected profiles with `cargo llvm-cov --no-run`.

Coverage percentages and uncovered function counts use the LCOV summaries (`LH/LF` and `FNH/FNF`). LLVM reports detailed line and function records separately. Counting those records gives 87.31% lines (65,212/74,690) and 66.02% functions (9,242/13,999). Detailed function records can include multiple instantiations of a source function.

The scope contains 423 Rust files with LCOV records. The path filter excludes `tests/`, `tests.rs`, `*_tests.rs`, and paths containing `test_support`, `lifted_tests`, `postgres_tests`, `authority_cases`.

## Packages

| Package | Line coverage | Function coverage | Covered / total functions |
| --- | ---: | ---: | ---: |
| `oteryn-protocol-oteryn` | 90.85% | 92.07% | 3,133/3,403 |
| `oteryn-session` | 87.94% | 81.93% | 1,084/1,323 |
| `oteryn-session-tcp` | 30.45% | 25.71% | 9/35 |
| `oteryn-identity` | 89.14% | 95.45% | 42/44 |
| `oteryn-platform-client` | 75.74% | 75.08% | 250/333 |
| `oteryn-platform-contracts` | 100.00% | 100.00% | 8/8 |
| `oteryn-foundation` | 57.53% | 55.56% | 25/45 |
| `oteryn-world-bundle` | 39.16% | 43.01% | 83/193 |
| `oteryn-admin-agent` | 78.68% | 77.31% | 610/789 |
| `oteryn-admin-contracts` | 90.23% | 89.01% | 243/273 |
| `oteryn-diagnostics` | 40.21% | 38.89% | 21/54 |
| `oteryn-error-codes` | 89.22% | 84.92% | 152/179 |
| `oteryn-task-supervisor` | 92.19% | 97.00% | 97/100 |
| `oteryn-ntp-clock` | 100.00% | 100.00% | 6/6 |
| `oteryn-simulation-determinism` | 78.74% | 75.56% | 34/45 |

## Source files

| File | Line coverage | Uncovered functions | Zero-hit FNDA records |
| --- | ---: | ---: | ---: |
| `crates/world-bundle/src/bundle.rs` | 6.34% | 49 | 107 |
| `crates/diagnostics/src/lib.rs` | 40.21% | 33 | 85 |
| `crates/session/src/session_tests_capability_native.rs` | 89.53% | 26 | 26 |
| `crates/session/src/session_exchange.rs` | 59.49% | 22 | 32 |
| `crates/session-tcp/src/connection.rs` | 0.00% | 21 | 21 |
| `crates/session/src/session_tests_items.rs` | 94.03% | 20 | 20 |
| `crates/world-bundle/src/spawn.rs` | 30.71% | 19 | 49 |
| `crates/protocol-oteryn/src/market_details.rs` | 76.05% | 19 | 45 |
| `crates/admin/agent/src/store.rs` | 77.78% | 19 | 22 |
| `crates/session/src/session_tests_entities.rs` | 93.75% | 19 | 19 |
| `crates/platform-client/src/native_login/coin_purchase.rs` | 41.18% | 18 | 43 |
| `crates/world-bundle/src/sector.rs` | 18.18% | 18 | 37 |
| `crates/admin/agent/src/host_lifecycle/supervisor.rs` | 19.83% | 18 | 25 |
| `crates/admin/agent/src/store/adm_g18_migrations.rs` | 9.36% | 16 | 16 |
| `crates/admin/agent/src/host_lifecycle/socket.rs` | 64.66% | 15 | 27 |
| `crates/platform-client/src/native_login/owner_characters/device_transport.rs` | 40.12% | 15 | 26 |
| `crates/admin/agent/src/main.rs` | 29.08% | 14 | 14 |
| `crates/platform-client/src/native_login/bazaar.rs` | 50.00% | 13 | 32 |
| `crates/session/src/session_access.rs` | 81.50% | 12 | 32 |
| `crates/simulation-determinism/src/lib.rs` | 78.74% | 11 | 49 |
| `crates/foundation/src/time.rs` | 46.90% | 11 | 27 |
| `crates/admin/agent/src/host_lifecycle.rs` | 74.74% | 10 | 62 |
| `crates/session/src/snapshot_state.rs` | 86.54% | 10 | 33 |
| `crates/session/src/presentation.rs` | 87.75% | 10 | 18 |
| `crates/foundation/src/lib.rs` | 68.87% | 9 | 35 |
| `crates/protocol-oteryn/src/staff.rs` | 80.17% | 9 | 21 |
| `crates/world-bundle/src/manifest.rs` | 0.00% | 9 | 18 |
| `crates/session/src/session_tests_vitals.rs` | 92.79% | 9 | 9 |
| `crates/admin/agent/src/channel.rs` | 88.28% | 8 | 252 |
| `crates/admin/contracts/src/adm_g10.rs` | 80.00% | 8 | 78 |
| `crates/protocol-oteryn/src/house_podium.rs` | 67.07% | 8 | 32 |
| `crates/world-bundle/src/layers.rs` | 60.62% | 8 | 20 |
| `crates/protocol-oteryn/src/inspection/catalogue.rs` | 81.43% | 7 | 32 |
| `crates/error-codes/src/metrics.rs` | 91.32% | 7 | 24 |
| `crates/platform-client/src/updates/transport.rs` | 65.14% | 7 | 17 |
| `crates/platform-client/src/gameplay_entry.rs` | 0.00% | 7 | 11 |
| `crates/admin/agent/src/host_lifecycle/machine.rs` | 68.00% | 7 | 9 |
| `crates/session/src/cast_viewer/mod.rs` | 76.25% | 7 | 8 |
| `crates/admin/agent/src/host_lifecycle/systemd.rs` | 63.27% | 7 | 7 |
| `crates/protocol-oteryn/src/quick_loot.rs` | 70.20% | 6 | 53 |
| `crates/protocol-oteryn/src/weapon_proficiency.rs` | 83.10% | 6 | 32 |
| `crates/protocol-oteryn/src/bestiary_catalogue.rs` | 81.25% | 6 | 24 |
| `crates/error-codes/src/span.rs` | 81.31% | 6 | 22 |
| `crates/error-codes/src/line.rs` | 95.12% | 6 | 20 |
| `crates/protocol-oteryn/src/highscores_catalogue.rs` | 57.26% | 6 | 20 |
| `crates/protocol-oteryn/src/daily_reward.rs` | 44.44% | 6 | 19 |
| `crates/protocol-oteryn/src/analyser_party.rs` | 76.90% | 6 | 15 |
| `crates/platform-client/src/native_login/premium.rs` | 29.27% | 6 | 13 |
| `crates/protocol-oteryn/src/boss_encounter/catalogue.rs` | 83.64% | 6 | 13 |
| `crates/protocol-oteryn/src/cyclopedia_character/gallery/owned.rs` | 0.00% | 6 | 12 |
| `crates/protocol-oteryn/src/coin_market.rs` | 61.64% | 6 | 10 |
| `crates/session/src/logout_gate.rs` | 52.63% | 6 | 6 |
| `crates/session/src/session_tests_browse_field.rs` | 91.49% | 6 | 6 |
| `crates/world-bundle/src/npc.rs` | 81.50% | 5 | 37 |
| `crates/session/src/replacement_snapshot.rs` | 79.52% | 5 | 34 |
| `crates/protocol-oteryn/src/spell_presentation_candidate.rs` | 67.61% | 5 | 28 |
| `crates/session/src/error.rs` | 21.71% | 5 | 17 |
| `crates/protocol-oteryn/src/analyser_catalogue.rs` | 76.40% | 5 | 14 |
| `crates/protocol-oteryn/src/appearance/selection.rs` | 75.82% | 5 | 12 |
| `crates/protocol-oteryn/src/target_move.rs` | 90.91% | 5 | 12 |
| `crates/protocol-oteryn/src/zones_nologout.rs` | 53.54% | 5 | 11 |
| `crates/admin/agent/src/host_lifecycle/readiness.rs` | 61.54% | 5 | 10 |
| `crates/protocol-oteryn/src/bestiary_catalogue/quick_loot.rs` | 0.00% | 5 | 10 |
| `crates/protocol-oteryn/src/container_batch.rs` | 0.00% | 5 | 10 |
| `crates/protocol-oteryn/src/cyclopedia_character/items/filtered.rs` | 6.67% | 5 | 10 |
| `crates/protocol-oteryn/src/house_sale/reply.rs` | 0.00% | 5 | 10 |
| `crates/session/src/activity_handoff.rs` | 91.15% | 5 | 9 |
| `crates/session/src/activity_scope.rs` | 70.65% | 5 | 8 |
| `crates/protocol-oteryn/src/atelier/v2.rs` | 91.61% | 5 | 6 |
| `crates/session/src/gated_command.rs` | 73.41% | 5 | 6 |
| `crates/admin/agent/src/host_lifecycle/stage_receipts.rs` | 61.32% | 5 | 5 |
| `crates/admin/agent/src/read/bazaar_custody.rs` | 18.00% | 5 | 5 |
| `crates/admin/agent/src/startup.rs` | 44.44% | 5 | 5 |
| `crates/session-tcp/src/lib.rs` | 66.67% | 5 | 5 |
| `crates/session/src/e2e_c16d.rs` | 87.18% | 5 | 5 |
| `crates/session/src/session_tests_capability_movement.rs` | 93.77% | 5 | 5 |
| `crates/session/src/session_tests_combat_logout.rs` | 94.12% | 5 | 5 |
| `crates/admin/agent/src/channel/adm_g18_migrations.rs` | 0.00% | 4 | 28 |
| `crates/platform-client/src/lib.rs` | 87.39% | 4 | 27 |
| `crates/protocol-oteryn/src/server_info.rs` | 90.00% | 4 | 23 |
| `crates/protocol-oteryn/src/store/coin_history.rs` | 92.46% | 4 | 18 |
| `crates/admin/contracts/src/placement.rs` | 81.92% | 4 | 14 |
| `crates/protocol-oteryn/src/stash.rs` | 84.65% | 4 | 14 |
| `crates/error-codes/src/lib.rs` | 45.45% | 4 | 12 |
| `crates/session/src/cast_chat/mod.rs` | 83.33% | 4 | 11 |
| `crates/admin/agent/src/config.rs` | 69.41% | 4 | 10 |
| `crates/admin/agent/src/host_lifecycle/process_effect.rs` | 76.25% | 4 | 9 |
| `crates/admin/agent/src/read/players.rs` | 94.39% | 4 | 4 |
| `crates/protocol-oteryn/src/store/inbox_claim.rs` | 70.75% | 4 | 4 |
| `crates/session/src/session_tests_chat.rs` | 95.31% | 4 | 4 |
| `crates/session/src/session_tests_player_trade.rs` | 91.09% | 4 | 4 |
| `crates/protocol-oteryn/src/quest_log.rs` | 90.89% | 3 | 42 |
| `crates/platform-client/src/native_login.rs` | 93.56% | 3 | 40 |
| `crates/protocol-oteryn/src/cyclopedia_character.rs` | 90.09% | 3 | 35 |
| `crates/task-supervisor/src/lib.rs` | 92.19% | 3 | 30 |
| `crates/protocol-oteryn/src/guild_bank.rs` | 89.82% | 3 | 28 |
| `crates/protocol-oteryn/src/store/browse.rs` | 74.65% | 3 | 24 |
| `crates/protocol-oteryn/src/character_info.rs` | 97.83% | 3 | 23 |
| `crates/protocol-oteryn/src/forge_preview/reply.rs` | 92.15% | 3 | 23 |
| `crates/platform-client/src/device_sessions.rs` | 83.65% | 3 | 22 |
| `crates/platform-client/src/updates.rs` | 90.84% | 3 | 22 |
| `crates/protocol-oteryn/src/house.rs` | 69.66% | 3 | 17 |
| `crates/protocol-oteryn/src/animus_mastery.rs` | 88.89% | 3 | 16 |
| `crates/protocol-oteryn/src/arena/drome_hazards.rs` | 81.86% | 3 | 16 |
| `crates/protocol-oteryn/src/world_object.rs` | 95.91% | 3 | 16 |
| `crates/protocol-oteryn/src/world_spatial.rs` | 97.25% | 3 | 14 |
| `crates/protocol-oteryn/src/cyclopedia.rs` | 89.38% | 3 | 12 |
| `crates/protocol-oteryn/src/creature_push.rs` | 91.30% | 3 | 10 |
| `crates/admin/contracts/src/json.rs` | 85.71% | 3 | 8 |
| `crates/admin/contracts/src/broadcast_publish.rs` | 59.38% | 3 | 7 |
| `crates/protocol-oteryn/src/task_board_soulpit.rs` | 86.76% | 3 | 7 |
| `crates/session/src/vip_presence.rs` | 83.56% | 3 | 7 |
| `crates/protocol-oteryn/src/appearance/catalogue.rs` | 86.11% | 3 | 6 |
| `crates/protocol-oteryn/src/world_spatial_entities/soulpit_icons.rs` | 0.00% | 3 | 6 |
| `crates/admin/agent/src/host_lifecycle/staged.rs` | 86.38% | 3 | 3 |
| `crates/admin/agent/src/placement_settlement.rs` | 0.00% | 3 | 3 |
| `crates/admin/agent/src/read/character_deletion_status.rs` | 60.27% | 3 | 3 |
| `crates/admin/agent/src/read/item_correction.rs` | 56.16% | 3 | 3 |
| `crates/admin/agent/src/read/topology.rs` | 88.20% | 3 | 3 |
| `crates/admin/agent/src/store/adm_g18_migrations/credential.rs` | 50.75% | 3 | 3 |
| `crates/admin/agent/src/store/reconcile.rs` | 82.48% | 3 | 3 |
| `crates/protocol-oteryn/src/../build_capabilities.rs` | 91.09% | 3 | 3 |
| `crates/session/src/session_tests_admission_cast.rs` | 93.79% | 3 | 3 |
| `crates/admin/contracts/src/catalog.rs` | 87.50% | 2 | 112 |
| `crates/platform-client/src/native_login/account_services.rs` | 68.49% | 2 | 31 |
| `crates/protocol-oteryn/src/server_modal.rs` | 96.67% | 2 | 23 |
| `crates/admin/contracts/src/world_lifecycle.rs` | 92.91% | 2 | 20 |
| `crates/protocol-oteryn/src/house_wrap/catalogue.rs` | 90.34% | 2 | 14 |
| `crates/protocol-oteryn/src/action_bar_cooldowns.rs` | 81.58% | 2 | 13 |
| `crates/protocol-oteryn/src/hireling/management.rs` | 93.73% | 2 | 12 |
| `crates/protocol-oteryn/src/staff_tools.rs` | 95.65% | 2 | 11 |
| `crates/protocol-oteryn/src/store/hireling_purchase.rs` | 75.29% | 2 | 10 |
| `crates/protocol-oteryn/src/daily_boost_login.rs` | 64.56% | 2 | 8 |
| `crates/protocol-oteryn/src/guild_war.rs` | 77.60% | 2 | 8 |
| `crates/error-codes/src/filter.rs` | 85.19% | 2 | 7 |
| `crates/platform-client/src/updates/policy.rs` | 87.50% | 2 | 7 |
| `crates/protocol-oteryn/src/house_transfer.rs` | 78.18% | 2 | 6 |
| `crates/protocol-oteryn/src/loop_training.rs` | 70.73% | 2 | 6 |
| `crates/protocol-oteryn/src/vip.rs` | 79.72% | 2 | 6 |
| `crates/protocol-oteryn/src/weapon_proficiency_receipt.rs` | 70.15% | 2 | 6 |
| `crates/protocol-oteryn/src/cyclopedia_character/blessings_dialog.rs` | 55.97% | 2 | 5 |
| `crates/session/src/events.rs` | 27.91% | 2 | 5 |
| `crates/admin/contracts/src/character_disconnect.rs` | 89.00% | 2 | 3 |
| `crates/session/src/player_trade_transport.rs` | 72.37% | 2 | 3 |
| `crates/admin/agent/src/bin/oteryn-host-supervisor.rs` | 0.00% | 2 | 2 |
| `crates/admin/agent/src/read/ops.rs` | 89.62% | 2 | 2 |
| `crates/identity/src/lib.rs` | 89.14% | 2 | 2 |
| `crates/session/src/depot.rs` | 85.25% | 2 | 2 |
| `crates/session/src/features/0037-depot/protocol.rs` | 89.89% | 2 | 2 |
| `crates/session/src/session_commands.rs` | 91.99% | 2 | 2 |
| `crates/session/src/session_tests_market_details.rs` | 86.87% | 2 | 2 |
| `crates/session/src/session_tests_push.rs` | 94.97% | 2 | 2 |
| `crates/session/src/session_tests_recovery.rs` | 92.35% | 2 | 2 |
| `crates/session/src/session_tests_refusal_details.rs` | 95.18% | 2 | 2 |
| `crates/admin/agent/src/channel/incident.rs` | 92.20% | 1 | 99 |
| `crates/admin/contracts/src/phase2.rs` | 93.33% | 1 | 52 |
| `crates/protocol-oteryn/src/inspection.rs` | 88.91% | 1 | 28 |
| `crates/protocol-oteryn/src/item_view.rs` | 98.80% | 1 | 27 |
| `crates/protocol-oteryn/src/imbuement_details.rs` | 90.24% | 1 | 24 |
| `crates/world-bundle/src/subarea.rs` | 98.63% | 1 | 24 |
| `crates/protocol-oteryn/src/lib.rs` | 93.09% | 1 | 23 |
| `crates/admin/contracts/src/host_lifecycle.rs` | 94.96% | 1 | 20 |
| `crates/protocol-oteryn/src/boss_difficulty.rs` | 86.64% | 1 | 17 |
| `crates/protocol-oteryn/src/boss_encounter.rs` | 92.95% | 1 | 17 |
| `crates/session/src/appearance_state.rs` | 94.67% | 1 | 16 |
| `crates/protocol-oteryn/src/guild/codec/query_result.rs` | 90.96% | 1 | 15 |
| `crates/session/src/entities.rs` | 96.39% | 1 | 15 |
| `crates/protocol-oteryn/src/cyclopedia/atlas.rs` | 90.48% | 1 | 14 |
| `crates/session/src/join.rs` | 86.71% | 1 | 13 |
| `crates/protocol-oteryn/src/cyclopedia_character/badge_visibility.rs` | 96.30% | 1 | 12 |
| `crates/protocol-oteryn/src/item_inscription.rs` | 90.00% | 1 | 12 |
| `crates/session/src/guild_chat.rs` | 86.96% | 1 | 12 |
| `crates/admin/contracts/src/character_rescue.rs` | 94.55% | 1 | 10 |
| `crates/protocol-oteryn/src/container_tree.rs` | 98.03% | 1 | 10 |
| `crates/admin/contracts/src/gpo_9.rs` | 80.00% | 1 | 9 |
| `crates/protocol-oteryn/src/player_trade.rs` | 91.01% | 1 | 9 |
| `crates/session/src/chat_extended.rs` | 94.59% | 1 | 9 |
| `crates/protocol-oteryn/src/actor_spell.rs` | 99.54% | 1 | 8 |
| `crates/protocol-oteryn/src/appearance/familiar.rs` | 96.77% | 1 | 8 |
| `crates/protocol-oteryn/src/atelier.rs` | 94.17% | 1 | 8 |
| `crates/protocol-oteryn/src/cyclopedia_character/offence/page.rs` | 88.82% | 1 | 8 |
| `crates/protocol-oteryn/src/admission_queue.rs` | 86.08% | 1 | 7 |
| `crates/protocol-oteryn/src/boss_encounter_staged.rs` | 70.59% | 1 | 7 |
| `crates/protocol-oteryn/src/cyclopedia/raid_warnings.rs` | 94.44% | 1 | 7 |
| `crates/protocol-oteryn/src/depot_search.rs` | 87.19% | 1 | 7 |
| `crates/protocol-oteryn/src/cyclopedia_character/kill_credits.rs` | 90.24% | 1 | 6 |
| `crates/protocol-oteryn/src/stash/row.rs` | 83.05% | 1 | 6 |
| `crates/protocol-oteryn/src/wheel_presentation/codec.rs` | 96.99% | 1 | 6 |
| `crates/session/src/appearance_state/item_dictionary.rs` | 90.00% | 1 | 6 |
| `crates/session/src/features/0287-actor-spell-catalog/protocol.rs` | 99.07% | 1 | 6 |
| `crates/protocol-oteryn/src/account_achievements.rs` | 98.28% | 1 | 5 |
| `crates/protocol-oteryn/src/cyclopedia_character/gallery.rs` | 86.36% | 1 | 5 |
| `crates/protocol-oteryn/src/cyclopedia_character/items.rs` | 87.50% | 1 | 5 |
| `crates/session/src/domain_dispatch.rs` | 86.67% | 1 | 5 |
| `crates/session/src/map_transport.rs` | 86.27% | 1 | 5 |
| `crates/protocol-oteryn/src/appearance/mappings.rs` | 92.16% | 1 | 4 |
| `crates/protocol-oteryn/src/cyclopedia_atlas.rs` | 91.82% | 1 | 4 |
| `crates/session/src/quest_log_transport.rs` | 95.74% | 1 | 4 |
| `crates/session/src/server_messages.rs` | 94.57% | 1 | 4 |
| `crates/admin/contracts/src/bazaar_custody.rs` | 66.67% | 1 | 3 |
| `crates/admin/contracts/src/staff_rename.rs` | 89.23% | 1 | 3 |
| `crates/session/src/tutorial_notices.rs` | 89.13% | 1 | 3 |
| `crates/admin/agent/src/read.rs` | 90.33% | 1 | 2 |
| `crates/error-codes/src/emit.rs` | 88.24% | 1 | 2 |
| `crates/protocol-oteryn/src/hazard.rs` | 0.00% | 1 | 2 |
| `crates/protocol-oteryn/src/trade_details.rs` | 0.00% | 1 | 2 |
| `crates/world-bundle/src/lib.rs` | 0.00% | 1 | 2 |
| `crates/admin/agent/src/read/database.rs` | 97.33% | 1 | 1 |
| `crates/admin/agent/src/store/sanctions.rs` | 93.48% | 1 | 1 |
| `crates/error-codes/src/flight.rs` | 94.52% | 1 | 1 |
| `crates/session/src/features/0011-world-interaction/protocol.rs` | 93.18% | 1 | 1 |
| `crates/session/src/features/0057-cyclopedia-map/protocol.rs` | 0.00% | 1 | 1 |
| `crates/session/src/session_tests_admission.rs` | 96.08% | 1 | 1 |
| `crates/session/src/session_tests_capabilities.rs` | 94.95% | 1 | 1 |
| `crates/protocol-oteryn/src/charm_wire.rs` | 98.85% | 0 | 59 |
| `crates/protocol-oteryn/src/task_board_full.rs` | 94.40% | 0 | 41 |
| `crates/platform-client/src/native_login/gateway_refusal.rs` | 98.65% | 0 | 37 |
| `crates/protocol-oteryn/src/guild/codec.rs` | 95.91% | 0 | 37 |
| `crates/platform-contracts/src/lib.rs` | 100.00% | 0 | 23 |
| `crates/protocol-oteryn/src/boss_rewards.rs` | 98.34% | 0 | 22 |
| `crates/protocol-oteryn/src/npc_service.rs` | 98.58% | 0 | 22 |
| `crates/protocol-oteryn/src/imbuement.rs` | 97.73% | 0 | 19 |
| `crates/protocol-oteryn/src/party.rs` | 93.13% | 0 | 18 |
| `crates/protocol-oteryn/src/actor_spell_v2.rs` | 96.72% | 0 | 17 |
| `crates/protocol-oteryn/src/cast.rs` | 79.89% | 0 | 17 |
| `crates/protocol-oteryn/src/mechanics_status.rs` | 97.61% | 0 | 17 |
| `crates/protocol-oteryn/src/wheel_presentation.rs` | 90.83% | 0 | 17 |
| `crates/admin/contracts/src/effect.rs` | 93.12% | 0 | 16 |
| `crates/protocol-oteryn/src/cyclopedia_character/combat.rs` | 99.07% | 0 | 16 |
| `crates/protocol-oteryn/src/timed_item.rs` | 95.18% | 0 | 16 |
| `crates/admin/contracts/src/node_admin.rs` | 97.73% | 0 | 15 |
| `crates/admin/contracts/src/wire_versions.rs` | 96.83% | 0 | 15 |
| `crates/protocol-oteryn/src/appearance/wire.rs` | 92.86% | 0 | 15 |
| `crates/protocol-oteryn/src/npc_shop.rs` | 96.55% | 0 | 15 |
| `crates/protocol-oteryn/src/presentation.rs` | 96.63% | 0 | 15 |
| `crates/protocol-oteryn/src/store/mod.rs` | 91.30% | 0 | 15 |
| `crates/platform-client/src/channel_probe.rs` | 99.04% | 0 | 14 |
| `crates/protocol-oteryn/src/task_board.rs` | 95.51% | 0 | 14 |
| `crates/session/src/framing.rs` | 91.94% | 0 | 14 |
| `crates/protocol-oteryn/src/battle_metadata.rs` | 92.68% | 0 | 13 |
| `crates/protocol-oteryn/src/player_report.rs` | 96.55% | 0 | 13 |
| `crates/admin/contracts/src/lib.rs` | 100.00% | 0 | 12 |
| `crates/platform-client/src/native_login/gateway_request.rs` | 95.18% | 0 | 12 |
| `crates/protocol-oteryn/src/channel_switch.rs` | 93.51% | 0 | 12 |
| `crates/protocol-oteryn/src/highscores.rs` | 98.69% | 0 | 12 |
| `crates/protocol-oteryn/src/world_spatial_entities.rs` | 98.36% | 0 | 12 |
| `crates/protocol-oteryn/src/analyser.rs` | 96.88% | 0 | 11 |
| `crates/protocol-oteryn/src/cyclopedia_character/offence.rs` | 82.40% | 0 | 11 |
| `crates/protocol-oteryn/src/bestiary.rs` | 100.00% | 0 | 10 |
| `crates/protocol-oteryn/src/cyclopedia/region_atlas.rs` | 93.00% | 0 | 10 |
| `crates/protocol-oteryn/src/daily_reward_details.rs` | 73.43% | 0 | 10 |
| `crates/protocol-oteryn/src/sanction_record.rs` | 98.41% | 0 | 10 |
| `crates/protocol-oteryn/src/world_map.rs` | 97.82% | 0 | 10 |
| `crates/protocol-oteryn/src/arena/match_wire.rs` | 99.55% | 0 | 9 |
| `crates/protocol-oteryn/src/house_rotation.rs` | 91.80% | 0 | 9 |
| `crates/protocol-oteryn/src/server_modal/codec.rs` | 88.49% | 0 | 9 |
| `crates/protocol-oteryn/src/store/purchase.rs` | 92.48% | 0 | 9 |
| `crates/protocol-oteryn/src/team_finder_members.rs` | 100.00% | 0 | 9 |
| `crates/protocol-oteryn/src/weapon_proficiency_state.rs` | 95.77% | 0 | 9 |
| `crates/protocol-oteryn/src/house_sale.rs` | 96.26% | 0 | 8 |
| `crates/protocol-oteryn/src/house_sale/codec.rs` | 94.44% | 0 | 8 |
| `crates/protocol-oteryn/src/loyalty_skills.rs` | 100.00% | 0 | 8 |
| `crates/protocol-oteryn/src/premium_overview.rs` | 87.25% | 0 | 8 |
| `crates/protocol-oteryn/src/actor_spell_item_v2.rs` | 97.89% | 0 | 7 |
| `crates/protocol-oteryn/src/condition_status.rs` | 99.01% | 0 | 7 |
| `crates/protocol-oteryn/src/daily_reward/picker.rs` | 95.38% | 0 | 7 |
| `crates/protocol-oteryn/src/gem_presentation.rs` | 93.42% | 0 | 7 |
| `crates/protocol-oteryn/src/item_forge.rs` | 100.00% | 0 | 7 |
| `crates/protocol-oteryn/src/party_list.rs` | 90.22% | 0 | 7 |
| `crates/protocol-oteryn/src/prey.rs` | 94.63% | 0 | 7 |
| `crates/protocol-oteryn/src/refusal_detail.rs` | 79.92% | 0 | 7 |
| `crates/platform-client/src/native_login/challenge.rs` | 98.12% | 0 | 6 |
| `crates/protocol-oteryn/src/actor_condition_snapshot_candidate.rs` | 96.35% | 0 | 6 |
| `crates/protocol-oteryn/src/cyclopedia_character/achievements.rs` | 94.59% | 0 | 6 |
| `crates/protocol-oteryn/src/cyclopedia_tracker.rs` | 96.37% | 0 | 6 |
| `crates/protocol-oteryn/src/depot.rs` | 92.09% | 0 | 6 |
| `crates/protocol-oteryn/src/exiva.rs` | 99.36% | 0 | 6 |
| `crates/protocol-oteryn/src/house_wrap.rs` | 91.36% | 0 | 6 |
| `crates/protocol-oteryn/src/item_look.rs` | 99.29% | 0 | 6 |
| `crates/protocol-oteryn/src/personal_map_marks.rs` | 96.83% | 0 | 6 |
| `crates/protocol-oteryn/src/recovery.rs` | 91.70% | 0 | 6 |
| `crates/protocol-oteryn/src/team_finder.rs` | 97.40% | 0 | 6 |
| `crates/protocol-oteryn/src/world_interaction.rs` | 96.88% | 0 | 6 |
| `crates/session/src/replay_capture.rs` | 95.68% | 0 | 6 |
| `crates/session/src/snapshot_transfer.rs` | 77.14% | 0 | 6 |
| `crates/admin/contracts/src/restore_lifecycle.rs` | 100.00% | 0 | 5 |
| `crates/protocol-oteryn/src/chat/console.rs` | 88.46% | 0 | 5 |
| `crates/protocol-oteryn/src/chat/private_channel.rs` | 97.16% | 0 | 5 |
| `crates/protocol-oteryn/src/daily_reward/returner.rs` | 94.29% | 0 | 5 |
| `crates/protocol-oteryn/src/death_protection.rs` | 95.16% | 0 | 5 |
| `crates/protocol-oteryn/src/server_modal/input.rs` | 96.26% | 0 | 5 |
| `crates/protocol-oteryn/src/spectate/codec.rs` | 94.85% | 0 | 5 |
| `crates/session/src/capability_support.rs` | 95.35% | 0 | 5 |
| `crates/session/src/outcomes.rs` | 100.00% | 0 | 5 |
| `crates/admin/contracts/src/node_identity.rs` | 100.00% | 0 | 4 |
| `crates/error-codes/src/hook.rs` | 100.00% | 0 | 4 |
| `crates/protocol-oteryn/src/arena/drome.rs` | 97.87% | 0 | 4 |
| `crates/protocol-oteryn/src/atelier/resources.rs` | 100.00% | 0 | 4 |
| `crates/protocol-oteryn/src/chat.rs` | 97.68% | 0 | 4 |
| `crates/protocol-oteryn/src/cyclopedia_character/protection.rs` | 94.06% | 0 | 4 |
| `crates/protocol-oteryn/src/hireling.rs` | 100.00% | 0 | 4 |
| `crates/protocol-oteryn/src/house/acl_read.rs` | 84.85% | 0 | 4 |
| `crates/protocol-oteryn/src/house_podium/preview.rs` | 94.74% | 0 | 4 |
| `crates/protocol-oteryn/src/player_typing.rs` | 97.98% | 0 | 4 |
| `crates/protocol-oteryn/src/potion_durations.rs` | 100.00% | 0 | 4 |
| `crates/protocol-oteryn/src/rest_status.rs` | 96.63% | 0 | 4 |
| `crates/protocol-oteryn/src/store/catalogue.rs` | 85.90% | 0 | 4 |
| `crates/protocol-oteryn/src/store/cosmetic_tokens.rs` | 100.00% | 0 | 4 |
| `crates/protocol-oteryn/src/team_finder_members/result.rs` | 95.12% | 0 | 4 |
| `crates/session/src/analyser_transport.rs` | 100.00% | 0 | 4 |
| `crates/session/src/container_tree.rs` | 88.99% | 0 | 4 |
| `crates/session/src/features/0019-world-light/protocol.rs` | 87.50% | 0 | 4 |
| `crates/session/src/features/0026-world-weather/protocol.rs` | 100.00% | 0 | 4 |
| `crates/platform-client/src/native_login/owner_characters.rs` | 95.56% | 0 | 3 |
| `crates/protocol-oteryn/src/arena.rs` | 96.55% | 0 | 3 |
| `crates/protocol-oteryn/src/battle_instinct_status.rs` | 100.00% | 0 | 3 |
| `crates/protocol-oteryn/src/bosstiary_slots.rs` | 95.33% | 0 | 3 |
| `crates/protocol-oteryn/src/browse_field.rs` | 98.90% | 0 | 3 |
| `crates/protocol-oteryn/src/bulletin.rs` | 97.67% | 0 | 3 |
| `crates/protocol-oteryn/src/cast/media.rs` | 84.07% | 0 | 3 |
| `crates/protocol-oteryn/src/charm.rs` | 100.00% | 0 | 3 |
| `crates/protocol-oteryn/src/chat/party_room.rs` | 94.55% | 0 | 3 |
| `crates/protocol-oteryn/src/coin_transfer.rs` | 87.10% | 0 | 3 |
| `crates/protocol-oteryn/src/daily_boost.rs` | 94.74% | 0 | 3 |
| `crates/protocol-oteryn/src/party_effects.rs` | 98.33% | 0 | 3 |
| `crates/protocol-oteryn/src/premium_refusal.rs` | 94.00% | 0 | 3 |
| `crates/protocol-oteryn/src/raid_schedule.rs` | 83.78% | 0 | 3 |
| `crates/protocol-oteryn/src/skill_display.rs` | 98.59% | 0 | 3 |
| `crates/protocol-oteryn/src/skill_progress.rs` | 100.00% | 0 | 3 |
| `crates/protocol-oteryn/src/spectate/envelope.rs` | 93.02% | 0 | 3 |
| `crates/protocol-oteryn/src/stash/browse.rs` | 90.77% | 0 | 3 |
| `crates/protocol-oteryn/src/store/history.rs` | 78.79% | 0 | 3 |
| `crates/protocol-oteryn/src/tutorial_vocation.rs` | 100.00% | 0 | 3 |
| `crates/protocol-oteryn/src/vip_presence.rs` | 86.92% | 0 | 3 |
| `crates/session/src/achievement_notices.rs` | 100.00% | 0 | 3 |
| `crates/session/src/appearance_state/mapping_reducer.rs` | 86.84% | 0 | 3 |
| `crates/session/src/features/0083-channel-list/protocol.rs` | 94.44% | 0 | 3 |
| `crates/admin/contracts/src/backup.rs` | 100.00% | 0 | 2 |
| `crates/protocol-oteryn/src/actor_motion.rs` | 99.03% | 0 | 2 |
| `crates/protocol-oteryn/src/actor_spell_catalog.rs` | 98.81% | 0 | 2 |
| `crates/protocol-oteryn/src/charm_progression.rs` | 99.21% | 0 | 2 |
| `crates/protocol-oteryn/src/container_sort.rs` | 100.00% | 0 | 2 |
| `crates/protocol-oteryn/src/hotkey_equip.rs` | 98.26% | 0 | 2 |
| `crates/protocol-oteryn/src/inventory_capacity.rs` | 98.63% | 0 | 2 |
| `crates/protocol-oteryn/src/item_rotate.rs` | 94.59% | 0 | 2 |
| `crates/protocol-oteryn/src/mail.rs` | 94.87% | 0 | 2 |
| `crates/protocol-oteryn/src/market.rs` | 86.67% | 0 | 2 |
| `crates/protocol-oteryn/src/native_map_cues.rs` | 98.28% | 0 | 2 |
| `crates/protocol-oteryn/src/spectate/audit.rs` | 96.30% | 0 | 2 |
| `crates/protocol-oteryn/src/spellbook_details.rs` | 95.45% | 0 | 2 |
| `crates/protocol-oteryn/src/support_intake.rs` | 100.00% | 0 | 2 |
| `crates/session/src/private_channels.rs` | 100.00% | 0 | 2 |
| `crates/session/src/pvp_expert.rs` | 89.80% | 0 | 2 |
| `crates/session/src/server_save_countdown.rs` | 94.00% | 0 | 2 |
| `crates/admin/contracts/src/adm_g14.rs` | 92.31% | 0 | 1 |
| `crates/admin/contracts/src/envelope.rs` | 95.24% | 0 | 1 |
| `crates/admin/contracts/src/schema.rs` | 100.00% | 0 | 1 |
| `crates/protocol-oteryn/src/chat/private_channel_extended.rs` | 96.30% | 0 | 1 |
| `crates/protocol-oteryn/src/command_replay.rs` | 98.65% | 0 | 1 |
| `crates/protocol-oteryn/src/forge_world_open.rs` | 100.00% | 0 | 1 |
| `crates/protocol-oteryn/src/guild_emblem.rs` | 92.95% | 0 | 1 |
| `crates/protocol-oteryn/src/house_move_out.rs` | 90.74% | 0 | 1 |
| `crates/protocol-oteryn/src/logout.rs` | 100.00% | 0 | 1 |
| `crates/protocol-oteryn/src/party_skull/status.rs` | 86.25% | 0 | 1 |
| `crates/protocol-oteryn/src/spectate.rs` | 100.00% | 0 | 1 |
| `crates/protocol-oteryn/src/wheel.rs` | 94.84% | 0 | 1 |
| `crates/protocol-oteryn/src/world_event.rs` | 99.03% | 0 | 1 |
| `crates/session/src/features/0097-character-info/protocol.rs` | 87.90% | 0 | 1 |
| `crates/session/src/property_services/house_transfer.rs` | 88.30% | 0 | 1 |
| `crates/session/src/recovery.rs` | 96.77% | 0 | 1 |
| `crates/admin/agent/src/host_lifecycle/journal.rs` | 95.45% | 0 | 0 |
| `crates/admin/agent/src/host_lifecycle/policy.rs` | 100.00% | 0 | 0 |
| `crates/admin/agent/src/host_lifecycle/receipts.rs` | 96.08% | 0 | 0 |
| `crates/admin/agent/src/node_admin.rs` | 86.36% | 0 | 0 |
| `crates/admin/agent/src/policy.rs` | 98.28% | 0 | 0 |
| `crates/admin/agent/src/read/adm_g14.rs` | 98.82% | 0 | 0 |
| `crates/admin/agent/src/read/adm_g14_house.rs` | 91.89% | 0 | 0 |
| `crates/admin/agent/src/read/analytics.rs` | 95.79% | 0 | 0 |
| `crates/admin/agent/src/read/backup.rs` | 90.00% | 0 | 0 |
| `crates/admin/agent/src/read/sql_read.rs` | 96.00% | 0 | 0 |
| `crates/admin/agent/src/verifier.rs` | 98.18% | 0 | 0 |
| `crates/admin/contracts/src/adm_g14_house.rs` | 100.00% | 0 | 0 |
| `crates/admin/contracts/src/sql_read.rs` | 100.00% | 0 | 0 |
| `crates/error-codes/src/build_source.rs` | 100.00% | 0 | 0 |
| `crates/ntp-clock/src/lib.rs` | 100.00% | 0 | 0 |
| `crates/platform-client/src/native_login/ticket.rs` | 97.01% | 0 | 0 |
| `crates/protocol-oteryn/src/achievement_notices.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/activity_scope.rs` | 97.80% | 0 | 0 |
| `crates/protocol-oteryn/src/attack.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/bed.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/channel_list.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/chat/guild_room.rs` | 96.10% | 0 | 0 |
| `crates/protocol-oteryn/src/chat/guild_snapshot.rs` | 84.75% | 0 | 0 |
| `crates/protocol-oteryn/src/chat/line_extended.rs` | 99.06% | 0 | 0 |
| `crates/protocol-oteryn/src/chat/public_channels.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/command_receipt.rs` | 96.00% | 0 | 0 |
| `crates/protocol-oteryn/src/connection_trace.rs` | 97.96% | 0 | 0 |
| `crates/protocol-oteryn/src/contract_registries.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/cyclopedia_character/profile.rs` | 94.74% | 0 | 0 |
| `crates/protocol-oteryn/src/damage_element.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/decoder_fuzz_support.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/entity_names.rs` | 98.41% | 0 | 0 |
| `crates/protocol-oteryn/src/forge_preview.rs` | 85.57% | 0 | 0 |
| `crates/protocol-oteryn/src/party_skull.rs` | 86.08% | 0 | 0 |
| `crates/protocol-oteryn/src/pvp_expert.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/server_save_countdown.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/tutorial_notices.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/world_clock.rs` | 100.00% | 0 | 0 |
| `crates/protocol-oteryn/src/world_spatial_entities/native_icons.rs` | 94.83% | 0 | 0 |
| `crates/protocol-oteryn/src/world_weather.rs` | 100.00% | 0 | 0 |
| `crates/session/src/account_achievements.rs` | 100.00% | 0 | 0 |
| `crates/session/src/features/0004-item-view-move/protocol.rs` | 99.22% | 0 | 0 |
| `crates/session/src/features/0064-target-move/protocol.rs` | 100.00% | 0 | 0 |
| `crates/session/src/hotkey_equip_transport.rs` | 84.78% | 0 | 0 |
| `crates/session/src/property_services.rs` | 95.24% | 0 | 0 |
| `crates/session/src/property_services/house_handoff.rs` | 70.00% | 0 | 0 |
| `crates/session/src/refusal_details.rs` | 100.00% | 0 | 0 |
| `crates/session/src/session_tests_capabilities/gated_routes.rs` | 97.41% | 0 | 0 |
| `crates/session/src/session_tests_chat_messages.rs` | 96.85% | 0 | 0 |
| `crates/session/src/session_tests_coin_history.rs` | 89.55% | 0 | 0 |
| `crates/session/src/session_transport.rs` | 84.62% | 0 | 0 |
| `crates/session/src/session_types.rs` | 100.00% | 0 | 0 |
| `crates/session/src/snapshot_install.rs` | 98.33% | 0 | 0 |

## Uncovered functions

1,500 of 4,654 entries shown after excluding derive and macro-generated items. Files with the most remaining zero-hit function records appear first. Each entry has an LCOV function count of zero.

### `crates/admin/agent/src/channel.rs`

```text
crates/admin/agent/src/channel.rs:100 <oteryn_admin_agent::channel::HttpsTransport>::new
crates/admin/agent/src/channel.rs:153 <oteryn_admin_agent::channel::HttpsTransport as oteryn_admin_agent::channel::Transport>::post::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::check_environment_trust::{closure#0}
crates/admin/agent/src/channel.rs:233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::check_environment_trust::{closure#0}
crates/admin/agent/src/channel.rs:233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_environment_trust::{closure#0}
crates/admin/agent/src/channel.rs:233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_environment_trust::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:257 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}
crates/admin/agent/src/channel.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}
crates/admin/agent/src/channel.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}
crates/admin/agent/src/channel.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#1}
crates/admin/agent/src/channel.rs:285 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:285 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:285 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:285 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:303 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#2}
crates/admin/agent/src/channel.rs:303 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#2}
crates/admin/agent/src/channel.rs:303 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#2}
crates/admin/agent/src/channel.rs:303 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#2}
crates/admin/agent/src/channel.rs:310 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:310 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:310 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:310 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:312 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#3}
crates/admin/agent/src/channel.rs:312 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#3}
crates/admin/agent/src/channel.rs:312 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::operations::{closure#3}
crates/admin/agent/src/channel.rs:312 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::operations::{closure#3}
crates/admin/agent/src/channel.rs:345 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::hello::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:345 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::hello::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:345 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::hello::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:345 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::hello::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:362 <oteryn_admin_agent::channel::Agent<_, _, _>>::heartbeat
crates/admin/agent/src/channel.rs:362 <oteryn_admin_agent::channel::Agent<_, _, _>>::heartbeat::{closure#0}
crates/admin/agent/src/channel.rs:500 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::register_offline_character::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:590 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:590 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:595 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#5}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:618 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#6}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:671 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_inner::{closure#0}::{closure#8}
crates/admin/agent/src/channel.rs:748 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node
crates/admin/agent/src/channel.rs:748 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node
crates/admin/agent/src/channel.rs:748 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node
crates/admin/agent/src/channel.rs:748 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node
crates/admin/agent/src/channel.rs:752 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}
crates/admin/agent/src/channel.rs:752 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}
crates/admin/agent/src/channel.rs:752 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}
crates/admin/agent/src/channel.rs:752 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}
crates/admin/agent/src/channel.rs:769 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:769 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:769 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:769 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:774 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:774 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:774 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_node::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:774 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_node::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:807 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::kick_preview_response
crates/admin/agent/src/channel.rs:807 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::kick_preview_response
crates/admin/agent/src/channel.rs:807 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::kick_preview_response
crates/admin/agent/src/channel.rs:807 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::kick_preview_response
crates/admin/agent/src/channel.rs:807 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::kick_preview_response
crates/admin/agent/src/channel.rs:820 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response
crates/admin/agent/src/channel.rs:820 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response
crates/admin/agent/src/channel.rs:820 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response
crates/admin/agent/src/channel.rs:820 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:827 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#0}
crates/admin/agent/src/channel.rs:828 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#1}
crates/admin/agent/src/channel.rs:828 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#1}
crates/admin/agent/src/channel.rs:828 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#1}
crates/admin/agent/src/channel.rs:828 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#1}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:839 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:843 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#0}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:847 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#1}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:848 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::node_response::{closure#2}::{closure#1}::{closure#0}
crates/admin/agent/src/channel.rs:882 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_delivery::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:882 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_delivery::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:882 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_delivery::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:956 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::process_delivery::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:995 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:998 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1002 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::executor_versions::{closure#0}::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1051 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::require_operation_version::{closure#0}
crates/admin/agent/src/channel.rs:1060 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::deliver
crates/admin/agent/src/channel.rs:1060 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::deliver::{closure#0}
crates/admin/agent/src/channel.rs:1068 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::batch_entries
crates/admin/agent/src/channel.rs:1078 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::deliver_request
crates/admin/agent/src/channel.rs:1082 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::deliver_request::{closure#0}
crates/admin/agent/src/channel.rs:1095 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::deliver_request::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1095 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::deliver_request::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1116 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::is_strict_adm4_delivery
crates/admin/agent/src/channel.rs:1155 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::wire
crates/admin/agent/src/channel.rs:1155 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::wire::{closure#0}
crates/admin/agent/src/channel.rs:1184 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::wire::{closure#0}::{closure#4}
crates/admin/agent/src/channel.rs:1210 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#0}
crates/admin/agent/src/channel.rs:1233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#1}
crates/admin/agent/src/channel.rs:1233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::result_can_be_published::{closure#1}
crates/admin/agent/src/channel.rs:1233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#1}
crates/admin/agent/src/channel.rs:1233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#1}
crates/admin/agent/src/channel.rs:1233 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#1}
crates/admin/agent/src/channel.rs:1236 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#2}
crates/admin/agent/src/channel.rs:1236 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::result_can_be_published::{closure#2}
crates/admin/agent/src/channel.rs:1236 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#2}
crates/admin/agent/src/channel.rs:1236 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::result_can_be_published::{closure#2}
crates/admin/agent/src/channel.rs:1236 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::result_can_be_published::{closure#2}
crates/admin/agent/src/channel.rs:1239 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::save_delivery
crates/admin/agent/src/channel.rs:1239 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::save_delivery::{closure#0}
crates/admin/agent/src/channel.rs:1253 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish
crates/admin/agent/src/channel.rs:1258 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish::{closure#0}
crates/admin/agent/src/channel.rs:1353 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1353 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1353 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt::{closure#0}
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::publish_attempt
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::publish_attempt::{closure#0}
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt::{closure#0}
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt::{closure#0}
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt
crates/admin/agent/src/channel.rs:1380 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt::{closure#0}
crates/admin/agent/src/channel.rs:1398 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1398 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::publish_attempt::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1398 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1398 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::publish_attempt::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1398 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::publish_attempt::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1494 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#2}
crates/admin/agent/src/channel.rs:1502 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile::{closure#0}::{closure#3}
crates/admin/agent/src/channel.rs:1502 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::reconcile::{closure#0}::{closure#3}
crates/admin/agent/src/channel.rs:1502 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#3}
crates/admin/agent/src/channel.rs:1502 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile::{closure#0}::{closure#3}
crates/admin/agent/src/channel.rs:1531 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile_local_effect
crates/admin/agent/src/channel.rs:1531 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile_local_effect
crates/admin/agent/src/channel.rs:1531 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile_local_effect
crates/admin/agent/src/channel.rs:1535 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile_local_effect::{closure#0}
crates/admin/agent/src/channel.rs:1535 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::reconcile_local_effect::{closure#0}
crates/admin/agent/src/channel.rs:1535 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::reconcile_local_effect::{closure#0}
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::proof_response
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::proof_response
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::proof_response
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::proof_response
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::proof_response
crates/admin/agent/src/channel.rs:1549 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::proof_response
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover
crates/admin/agent/src/channel.rs:1584 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1593 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}::{closure#0}
crates/admin/agent/src/channel.rs:1604 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:1604 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:1604 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:1604 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover::{closure#0}::{closure#1}
crates/admin/agent/src/channel.rs:1607 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover_receipt
crates/admin/agent/src/channel.rs:1607 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover_receipt
crates/admin/agent/src/channel.rs:1607 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover_receipt
crates/admin/agent/src/channel.rs:1607 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover_receipt
crates/admin/agent/src/channel.rs:1611 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover_receipt::{closure#0}
crates/admin/agent/src/channel.rs:1611 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover_receipt::{closure#0}
crates/admin/agent/src/channel.rs:1611 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::recover_receipt::{closure#0}
crates/admin/agent/src/channel.rs:1611 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::recover_receipt::{closure#0}
```

### `crates/admin/contracts/src/catalog.rs`

```text
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<alloc::boxed::Box<oteryn_admin_contracts::adm_g10::StatsSetResult>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<alloc::boxed::Box<oteryn_admin_contracts::adm_g10::StatsSetResult>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::GmGrantParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::GmGrantParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::GmGrantResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::GmGrantResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::StatsSetParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::adm_g10::StatsSetParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::broadcast_publish::BroadcastPublishResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::AgentPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::AgentPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::AnalyticsCatalog>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::AnalyticsCatalog>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Character>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Character>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::CharacterDeletionStatus>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::CharacterDeletionStatusParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::DatabaseStatus>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::DatabaseStatus>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Inventory>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Inventory>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::LedgerPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::LedgerPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::LedgerQuery>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::MigrationPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::MigrationPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Node>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Node>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::NodePage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::NodePage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::Overview>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::PlayerPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::PlayerSearch>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::PolicyView>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::PolicyView>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::ReadParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::SanctionPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::SanctionPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::World>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::World>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::WorldPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::WorldPage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::bazaar_custody::BazaarCustodyParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::bazaar_custody::BazaarCustodyStatus>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::incident::IncidentTimelinePage>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::incident::IncidentTimelineParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::AlertAckParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::AlertAckResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::AlertsParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::AlertsResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::BanParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::BroadcastResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::DrainResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::KickParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::KickResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::KickV2Params>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::LogsParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::LogsResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MessageParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MessageResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MetricsParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MetricsResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MotdParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MotdResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::MuteParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::NotationParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::NotationResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::RestartParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::RestartResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::RevokeParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SanctionDecisionResult<oteryn_admin_contracts::catalog::phase2::BanAccountProfile, oteryn_admin_contracts::catalog::phase2::ActiveState>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SanctionDecisionResult<oteryn_admin_contracts::catalog::phase2::BanCharacterProfile, oteryn_admin_contracts::catalog::phase2::ActiveState>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SanctionDecisionResult<oteryn_admin_contracts::catalog::phase2::BanProfile, oteryn_admin_contracts::catalog::phase2::RevokedState>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SanctionDecisionResult<oteryn_admin_contracts::catalog::phase2::MuteProfile, oteryn_admin_contracts::catalog::phase2::ActiveState>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SanctionDecisionResult<oteryn_admin_contracts::catalog::phase2::MuteProfile, oteryn_admin_contracts::catalog::phase2::RevokedState>>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::SaveReceipt>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::TeleportParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::TeleportResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::UnmuteParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::WorldStateParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::WorldStateResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::backup::BackupListParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::phase2::backup::BackupListResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::restore_lifecycle::ApplyMigrationsResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::restore_lifecycle::CharacterRestoreResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::catalog::restore_lifecycle::DatabaseRestoreResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::character_disconnect::CharacterDisconnectResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::character_rescue::CharacterRescueResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::gpo_9::CompensationResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::gpo_9::CompensationResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::gpo_9::ConfiscationResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::gpo_9::ConfiscationResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::gpo_9::ItemCorrectionCandidate>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::node_identity::NodeEnrollResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::node_identity::NodeRemoveResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::placement::PlacementResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::sql_read::DbQueryReadResult>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::staff_rename::StaffRenameParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::staff_rename::StaffRenameParams>
crates/admin/contracts/src/catalog.rs:269 oteryn_admin_contracts::catalog::decode::<oteryn_admin_contracts::staff_rename::StaffRenameResult>
crates/admin/contracts/src/catalog.rs:280 <oteryn_admin_contracts::catalog::Operation>::minimum_for_params
crates/admin/contracts/src/catalog.rs:330 <oteryn_admin_contracts::catalog::Operation>::validate_target::{closure#1}
crates/admin/contracts/src/catalog.rs:467 <oteryn_admin_contracts::catalog::Operation>::validate_versioned_result
crates/admin/contracts/src/catalog.rs:479 <oteryn_admin_contracts::catalog::Operation>::validate_versioned_result::{closure#0}
crates/admin/contracts/src/catalog.rs:479 <oteryn_admin_contracts::catalog::Operation>::validate_versioned_result::{closure#0}
crates/admin/contracts/src/catalog.rs:480 <oteryn_admin_contracts::catalog::Operation>::validate_versioned_result::{closure#1}
crates/admin/contracts/src/catalog.rs:480 <oteryn_admin_contracts::catalog::Operation>::validate_versioned_result::{closure#1}
crates/admin/contracts/src/catalog.rs:504 <oteryn_admin_contracts::catalog::Operation>::validate_params::{closure#5}
crates/admin/contracts/src/catalog.rs:510 <oteryn_admin_contracts::catalog::Operation>::validate_params::{closure#6}
crates/admin/contracts/src/catalog.rs:516 <oteryn_admin_contracts::catalog::Operation>::validate_params::{closure#7}
crates/admin/contracts/src/catalog.rs:523 <oteryn_admin_contracts::catalog::Operation>::validate_params::{closure#8}
crates/admin/contracts/src/catalog.rs:527 <oteryn_admin_contracts::catalog::Operation>::validate_params::{closure#8}::{closure#0}
```

### `crates/world-bundle/src/bundle.rs`

```text
crates/world-bundle/src/bundle.rs:30 <oteryn_world_bundle::bundle::FloorEncoding>::for_manifest
crates/world-bundle/src/bundle.rs:30 <oteryn_world_bundle::bundle::FloorEncoding>::for_manifest
crates/world-bundle/src/bundle.rs:38 <oteryn_world_bundle::bundle::FloorEncoding>::encode
crates/world-bundle/src/bundle.rs:107 <oteryn_world_bundle::bundle::BuildClass as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>>
crates/world-bundle/src/bundle.rs:107 <oteryn_world_bundle::bundle::BuildClass as serde_core::de::Deserialize>::deserialize::<_>
crates/world-bundle/src/bundle.rs:125 <oteryn_world_bundle::bundle::Family as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>>
crates/world-bundle/src/bundle.rs:125 <oteryn_world_bundle::bundle::Family as serde_core::de::Deserialize>::deserialize::<_>
crates/world-bundle/src/bundle.rs:125 <oteryn_world_bundle::bundle::Family as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/world-bundle/src/bundle.rs:183 <oteryn_world_bundle::bundle::Terrain>::is_valid
crates/world-bundle/src/bundle.rs:183 <oteryn_world_bundle::bundle::Terrain>::is_valid
crates/world-bundle/src/bundle.rs:196 oteryn_world_bundle::bundle::required::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, bool>
crates/world-bundle/src/bundle.rs:196 oteryn_world_bundle::bundle::required::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, oteryn_world_bundle::bundle::Terrain>
crates/world-bundle/src/bundle.rs:196 oteryn_world_bundle::bundle::required::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, u16>
crates/world-bundle/src/bundle.rs:196 oteryn_world_bundle::bundle::required::<_, _>
crates/world-bundle/src/bundle.rs:238 <oteryn_world_bundle::bundle::Identity as core::default::Default>::default
crates/world-bundle/src/bundle.rs:253 oteryn_world_bundle::bundle::runtime_supported
crates/world-bundle/src/bundle.rs:253 oteryn_world_bundle::bundle::runtime_supported
crates/world-bundle/src/bundle.rs:255 oteryn_world_bundle::bundle::runtime_supported::{closure#0}
crates/world-bundle/src/bundle.rs:255 oteryn_world_bundle::bundle::runtime_supported::{closure#0}
crates/world-bundle/src/bundle.rs:256 oteryn_world_bundle::bundle::runtime_supported::{closure#1}
crates/world-bundle/src/bundle.rs:256 oteryn_world_bundle::bundle::runtime_supported::{closure#1}
crates/world-bundle/src/bundle.rs:310 <oteryn_world_bundle::bundle::NpcCounts as core::default::Default>::default
crates/world-bundle/src/bundle.rs:322 <oteryn_world_bundle::bundle::Manifest>::is_production
crates/world-bundle/src/bundle.rs:322 <oteryn_world_bundle::bundle::Manifest>::is_production
crates/world-bundle/src/bundle.rs:349 oteryn_world_bundle::bundle::placement_key
crates/world-bundle/src/bundle.rs:349 oteryn_world_bundle::bundle::placement_key
crates/world-bundle/src/bundle.rs:362 oteryn_world_bundle::bundle::names_entry
crates/world-bundle/src/bundle.rs:362 oteryn_world_bundle::bundle::names_entry
crates/world-bundle/src/bundle.rs:375 oteryn_world_bundle::bundle::names_entry::{closure#0}
crates/world-bundle/src/bundle.rs:375 oteryn_world_bundle::bundle::names_entry::{closure#0}
crates/world-bundle/src/bundle.rs:376 oteryn_world_bundle::bundle::names_entry::{closure#1}
crates/world-bundle/src/bundle.rs:376 oteryn_world_bundle::bundle::names_entry::{closure#1}
crates/world-bundle/src/bundle.rs:380 oteryn_world_bundle::bundle::names_entry::{closure#1}::{closure#0}
crates/world-bundle/src/bundle.rs:380 oteryn_world_bundle::bundle::names_entry::{closure#1}::{closure#0}
crates/world-bundle/src/bundle.rs:386 oteryn_world_bundle::bundle::limit
crates/world-bundle/src/bundle.rs:386 oteryn_world_bundle::bundle::limit
crates/world-bundle/src/bundle.rs:394 oteryn_world_bundle::bundle::check
crates/world-bundle/src/bundle.rs:394 oteryn_world_bundle::bundle::check
crates/world-bundle/src/bundle.rs:403 oteryn_world_bundle::bundle::digest_of
crates/world-bundle/src/bundle.rs:403 oteryn_world_bundle::bundle::digest_of
crates/world-bundle/src/bundle.rs:417 oteryn_world_bundle::bundle::validate_manifest
crates/world-bundle/src/bundle.rs:417 oteryn_world_bundle::bundle::validate_manifest
crates/world-bundle/src/bundle.rs:432 oteryn_world_bundle::bundle::validate_manifest::{closure#0}
crates/world-bundle/src/bundle.rs:432 oteryn_world_bundle::bundle::validate_manifest::{closure#0}
crates/world-bundle/src/bundle.rs:441 oteryn_world_bundle::bundle::validate_manifest::{closure#1}
crates/world-bundle/src/bundle.rs:441 oteryn_world_bundle::bundle::validate_manifest::{closure#1}
crates/world-bundle/src/bundle.rs:448 oteryn_world_bundle::bundle::validate_manifest::{closure#2}
crates/world-bundle/src/bundle.rs:448 oteryn_world_bundle::bundle::validate_manifest::{closure#2}
crates/world-bundle/src/bundle.rs:452 oteryn_world_bundle::bundle::validate_manifest::{closure#3}
crates/world-bundle/src/bundle.rs:452 oteryn_world_bundle::bundle::validate_manifest::{closure#3}
crates/world-bundle/src/bundle.rs:457 oteryn_world_bundle::bundle::validate_manifest::{closure#4}
crates/world-bundle/src/bundle.rs:457 oteryn_world_bundle::bundle::validate_manifest::{closure#4}
crates/world-bundle/src/bundle.rs:462 oteryn_world_bundle::bundle::validate_manifest::{closure#5}
crates/world-bundle/src/bundle.rs:462 oteryn_world_bundle::bundle::validate_manifest::{closure#5}
crates/world-bundle/src/bundle.rs:481 oteryn_world_bundle::bundle::validate_npcs
crates/world-bundle/src/bundle.rs:481 oteryn_world_bundle::bundle::validate_npcs
crates/world-bundle/src/bundle.rs:489 oteryn_world_bundle::bundle::validate_npcs::{closure#0}
crates/world-bundle/src/bundle.rs:489 oteryn_world_bundle::bundle::validate_npcs::{closure#0}
crates/world-bundle/src/bundle.rs:493 oteryn_world_bundle::bundle::validate_npcs::{closure#1}
crates/world-bundle/src/bundle.rs:493 oteryn_world_bundle::bundle::validate_npcs::{closure#1}
crates/world-bundle/src/bundle.rs:511 oteryn_world_bundle::bundle::validate_spawns
crates/world-bundle/src/bundle.rs:511 oteryn_world_bundle::bundle::validate_spawns
crates/world-bundle/src/bundle.rs:516 oteryn_world_bundle::bundle::validate_spawns::{closure#0}
crates/world-bundle/src/bundle.rs:516 oteryn_world_bundle::bundle::validate_spawns::{closure#0}
crates/world-bundle/src/bundle.rs:517 oteryn_world_bundle::bundle::validate_spawns::{closure#1}
crates/world-bundle/src/bundle.rs:517 oteryn_world_bundle::bundle::validate_spawns::{closure#1}
crates/world-bundle/src/bundle.rs:523 oteryn_world_bundle::bundle::validate_spawns::{closure#2}
crates/world-bundle/src/bundle.rs:523 oteryn_world_bundle::bundle::validate_spawns::{closure#2}
crates/world-bundle/src/bundle.rs:535 oteryn_world_bundle::bundle::validate_sector
crates/world-bundle/src/bundle.rs:535 oteryn_world_bundle::bundle::validate_sector
crates/world-bundle/src/bundle.rs:546 oteryn_world_bundle::bundle::validate_sector::{closure#0}
crates/world-bundle/src/bundle.rs:546 oteryn_world_bundle::bundle::validate_sector::{closure#0}
crates/world-bundle/src/bundle.rs:569 oteryn_world_bundle::bundle::canonical_frame
crates/world-bundle/src/bundle.rs:569 oteryn_world_bundle::bundle::canonical_frame
crates/world-bundle/src/bundle.rs:578 oteryn_world_bundle::bundle::order
crates/world-bundle/src/bundle.rs:578 oteryn_world_bundle::bundle::order
crates/world-bundle/src/bundle.rs:583 oteryn_world_bundle::bundle::zstd_error
crates/world-bundle/src/bundle.rs:583 oteryn_world_bundle::bundle::zstd_error
crates/world-bundle/src/bundle.rs:587 oteryn_world_bundle::bundle::le16
crates/world-bundle/src/bundle.rs:587 oteryn_world_bundle::bundle::le16
crates/world-bundle/src/bundle.rs:591 oteryn_world_bundle::bundle::le32
crates/world-bundle/src/bundle.rs:591 oteryn_world_bundle::bundle::le32
crates/world-bundle/src/bundle.rs:612 oteryn_world_bundle::bundle::read
crates/world-bundle/src/bundle.rs:612 oteryn_world_bundle::bundle::read
crates/world-bundle/src/bundle.rs:617 oteryn_world_bundle::bundle::read_with
crates/world-bundle/src/bundle.rs:617 oteryn_world_bundle::bundle::read_with
crates/world-bundle/src/bundle.rs:619 oteryn_world_bundle::bundle::read_with::{closure#0}
crates/world-bundle/src/bundle.rs:619 oteryn_world_bundle::bundle::read_with::{closure#0}
crates/world-bundle/src/bundle.rs:647 oteryn_world_bundle::bundle::visit::<_>
crates/world-bundle/src/bundle.rs:647 oteryn_world_bundle::bundle::visit::<oteryn_gameplay_content::content::project::native_spell_world::callback_context::qualify_bundle_source_bases::{closure#0}>
crates/world-bundle/src/bundle.rs:655 oteryn_world_bundle::bundle::visit_with::<_>
crates/world-bundle/src/bundle.rs:655 oteryn_world_bundle::bundle::visit_with::<oteryn_gameplay_content::content::project::native_spell_world::callback_context::qualify_bundle_source_bases::{closure#0}>
crates/world-bundle/src/bundle.rs:655 oteryn_world_bundle::bundle::visit_with::<oteryn_world_bundle::bundle::read_with::{closure#0}>
crates/world-bundle/src/bundle.rs:665 oteryn_world_bundle::bundle::visit_budgeted::<_>
crates/world-bundle/src/bundle.rs:665 oteryn_world_bundle::bundle::visit_budgeted::<oteryn_gameplay_content::content::project::native_spell_world::callback_context::qualify_bundle_source_bases::{closure#0}>
crates/world-bundle/src/bundle.rs:665 oteryn_world_bundle::bundle::visit_budgeted::<oteryn_world_bundle::bundle::read_with::{closure#0}>
crates/world-bundle/src/bundle.rs:851 oteryn_world_bundle::bundle::visit_budgeted::<_>::{closure#0}
crates/world-bundle/src/bundle.rs:851 oteryn_world_bundle::bundle::visit_budgeted::<oteryn_gameplay_content::content::project::native_spell_world::callback_context::qualify_bundle_source_bases::{closure#0}>::{closure#0}
crates/world-bundle/src/bundle.rs:851 oteryn_world_bundle::bundle::visit_budgeted::<oteryn_world_bundle::bundle::read_with::{closure#0}>::{closure#0}
crates/world-bundle/src/bundle.rs:865 oteryn_world_bundle::bundle::mark_dropped
crates/world-bundle/src/bundle.rs:865 oteryn_world_bundle::bundle::mark_dropped
crates/world-bundle/src/bundle.rs:873 oteryn_world_bundle::bundle::mark_dropped::{closure#0}
crates/world-bundle/src/bundle.rs:873 oteryn_world_bundle::bundle::mark_dropped::{closure#0}
crates/world-bundle/src/bundle.rs:874 oteryn_world_bundle::bundle::mark_dropped::{closure#1}
crates/world-bundle/src/bundle.rs:874 oteryn_world_bundle::bundle::mark_dropped::{closure#1}
crates/world-bundle/src/bundle.rs:885 oteryn_world_bundle::bundle::decode_manifest
crates/world-bundle/src/bundle.rs:885 oteryn_world_bundle::bundle::decode_manifest
```

### `crates/admin/agent/src/channel/incident.rs`

```text
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute::{closure#0}
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_execute
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_execute::{closure#0}
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute::{closure#0}
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_execute::{closure#0}
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_execute
crates/admin/agent/src/channel/incident.rs:223 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_execute::{closure#0}
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:235 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_page
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:242 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:248 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_page::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:271 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::check_incident_authority
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:279 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::check_incident_authority::{closure#0}
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:286 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::prepare_incident
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:292 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::prepare_incident::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:314 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::prepare_incident::{closure#0}::{closure#0}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:365 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::prepare_incident::{closure#0}::{closure#3}
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:422 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_publish_page
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:426 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_publish_page::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_ack
crates/admin/agent/src/channel/incident.rs:466 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::postgres::adm_g18_migrations::Results, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::channel::SystemClock>>::incident_ack::{closure#0}
crates/admin/agent/src/channel/incident.rs:475 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile
crates/admin/agent/src/channel/incident.rs:475 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile
crates/admin/agent/src/channel/incident.rs:475 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_reconcile
crates/admin/agent/src/channel/incident.rs:475 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile
crates/admin/agent/src/channel/incident.rs:475 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile
crates/admin/agent/src/channel/incident.rs:478 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile::{closure#0}
crates/admin/agent/src/channel/incident.rs:478 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile::{closure#0}
crates/admin/agent/src/channel/incident.rs:478 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::channel::FakeTransport, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::SharedClock>>::incident_reconcile::{closure#0}
crates/admin/agent/src/channel/incident.rs:478 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::store::PostgresStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile::{closure#0}
crates/admin/agent/src/channel/incident.rs:478 <oteryn_admin_agent::channel::Agent<oteryn_admin_agent::tests::console_slice::Platform, oteryn_admin_agent::tests::channel::MemoryStore, oteryn_admin_agent::tests::channel::FixedClock>>::incident_reconcile::{closure#0}
```

### `crates/diagnostics/src/lib.rs`

```text
crates/diagnostics/src/lib.rs:25 <oteryn_diagnostics::Severity as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:25 <oteryn_diagnostics::Severity as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:47 <oteryn_diagnostics::DiagnosticCategory as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:47 <oteryn_diagnostics::DiagnosticCategory as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:64 <oteryn_diagnostics::DiagnosticCode>::new
crates/diagnostics/src/lib.rs:69 <oteryn_diagnostics::DiagnosticCode>::get
crates/diagnostics/src/lib.rs:69 <oteryn_diagnostics::DiagnosticCode>::get
crates/diagnostics/src/lib.rs:75 <oteryn_diagnostics::DiagnosticCode as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:75 <oteryn_diagnostics::DiagnosticCode as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:88 <oteryn_diagnostics::StaticTextError as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:88 <oteryn_diagnostics::StaticTextError as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:110 <oteryn_diagnostics::SafeText>::trusted_static
crates/diagnostics/src/lib.rs:119 <oteryn_diagnostics::SafeText>::trusted_static::{closure#0}
crates/diagnostics/src/lib.rs:126 <oteryn_diagnostics::SafeText>::as_str
crates/diagnostics/src/lib.rs:126 <oteryn_diagnostics::SafeText>::as_str
crates/diagnostics/src/lib.rs:132 <oteryn_diagnostics::SafeText as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:132 <oteryn_diagnostics::SafeText as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:141 <oteryn_diagnostics::FieldKey>::trusted_static
crates/diagnostics/src/lib.rs:151 <oteryn_diagnostics::FieldKey>::trusted_static::{closure#0}
crates/diagnostics/src/lib.rs:153 <oteryn_diagnostics::FieldKey>::trusted_static::{closure#1}
crates/diagnostics/src/lib.rs:161 <oteryn_diagnostics::FieldKey>::as_str
crates/diagnostics/src/lib.rs:161 <oteryn_diagnostics::FieldKey>::as_str
crates/diagnostics/src/lib.rs:167 <oteryn_diagnostics::FieldKey as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:167 <oteryn_diagnostics::FieldKey as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:187 <oteryn_diagnostics::SensitiveKind as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:210 <oteryn_diagnostics::SensitiveValue>::redacted
crates/diagnostics/src/lib.rs:215 <oteryn_diagnostics::SensitiveValue>::kind
crates/diagnostics/src/lib.rs:215 <oteryn_diagnostics::SensitiveValue>::kind
crates/diagnostics/src/lib.rs:221 <oteryn_diagnostics::SensitiveValue as core::fmt::Debug>::fmt
crates/diagnostics/src/lib.rs:227 <oteryn_diagnostics::SensitiveValue as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:248 <oteryn_diagnostics::DiagnosticValue>::redacted
crates/diagnostics/src/lib.rs:254 <oteryn_diagnostics::DiagnosticValue as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:275 <oteryn_diagnostics::CorrelationId>::new
crates/diagnostics/src/lib.rs:275 <oteryn_diagnostics::CorrelationId>::new
crates/diagnostics/src/lib.rs:280 <oteryn_diagnostics::CorrelationId>::get
crates/diagnostics/src/lib.rs:280 <oteryn_diagnostics::CorrelationId>::get
crates/diagnostics/src/lib.rs:286 <oteryn_diagnostics::CorrelationId as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:286 <oteryn_diagnostics::CorrelationId as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:302 <oteryn_diagnostics::TechnicalContext>::new
crates/diagnostics/src/lib.rs:313 <oteryn_diagnostics::TechnicalContext>::with_session
crates/diagnostics/src/lib.rs:319 <oteryn_diagnostics::TechnicalContext>::with_task
crates/diagnostics/src/lib.rs:325 <oteryn_diagnostics::TechnicalContext>::with_correlation
crates/diagnostics/src/lib.rs:325 <oteryn_diagnostics::TechnicalContext>::with_correlation
crates/diagnostics/src/lib.rs:331 <oteryn_diagnostics::TechnicalContext>::occurred_at
crates/diagnostics/src/lib.rs:331 <oteryn_diagnostics::TechnicalContext>::occurred_at
crates/diagnostics/src/lib.rs:336 <oteryn_diagnostics::TechnicalContext>::process_generation
crates/diagnostics/src/lib.rs:336 <oteryn_diagnostics::TechnicalContext>::process_generation
crates/diagnostics/src/lib.rs:341 <oteryn_diagnostics::TechnicalContext>::session_generation
crates/diagnostics/src/lib.rs:341 <oteryn_diagnostics::TechnicalContext>::session_generation
crates/diagnostics/src/lib.rs:346 <oteryn_diagnostics::TechnicalContext>::task_generation
crates/diagnostics/src/lib.rs:346 <oteryn_diagnostics::TechnicalContext>::task_generation
crates/diagnostics/src/lib.rs:351 <oteryn_diagnostics::TechnicalContext>::correlation_id
crates/diagnostics/src/lib.rs:351 <oteryn_diagnostics::TechnicalContext>::correlation_id
crates/diagnostics/src/lib.rs:357 <oteryn_diagnostics::TechnicalContext as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:357 <oteryn_diagnostics::TechnicalContext as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:384 <oteryn_diagnostics::DiagnosticField>::new
crates/diagnostics/src/lib.rs:389 <oteryn_diagnostics::DiagnosticField>::key
crates/diagnostics/src/lib.rs:389 <oteryn_diagnostics::DiagnosticField>::key
crates/diagnostics/src/lib.rs:394 <oteryn_diagnostics::DiagnosticField>::value
crates/diagnostics/src/lib.rs:394 <oteryn_diagnostics::DiagnosticField>::value
crates/diagnostics/src/lib.rs:400 <oteryn_diagnostics::DiagnosticField as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:400 <oteryn_diagnostics::DiagnosticField as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:412 <oteryn_diagnostics::DiagnosticBuildError as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:412 <oteryn_diagnostics::DiagnosticBuildError as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:438 <oteryn_diagnostics::DiagnosticEvent>::new
crates/diagnostics/src/lib.rs:455 <oteryn_diagnostics::DiagnosticEvent>::try_add_field
crates/diagnostics/src/lib.rs:461 <oteryn_diagnostics::DiagnosticEvent>::try_add_field::{closure#0}
crates/diagnostics/src/lib.rs:469 <oteryn_diagnostics::DiagnosticEvent>::severity
crates/diagnostics/src/lib.rs:469 <oteryn_diagnostics::DiagnosticEvent>::severity
crates/diagnostics/src/lib.rs:474 <oteryn_diagnostics::DiagnosticEvent>::category
crates/diagnostics/src/lib.rs:474 <oteryn_diagnostics::DiagnosticEvent>::category
crates/diagnostics/src/lib.rs:479 <oteryn_diagnostics::DiagnosticEvent>::code
crates/diagnostics/src/lib.rs:479 <oteryn_diagnostics::DiagnosticEvent>::code
crates/diagnostics/src/lib.rs:484 <oteryn_diagnostics::DiagnosticEvent>::message
crates/diagnostics/src/lib.rs:484 <oteryn_diagnostics::DiagnosticEvent>::message
crates/diagnostics/src/lib.rs:489 <oteryn_diagnostics::DiagnosticEvent>::context
crates/diagnostics/src/lib.rs:489 <oteryn_diagnostics::DiagnosticEvent>::context
crates/diagnostics/src/lib.rs:494 <oteryn_diagnostics::DiagnosticEvent>::fields
crates/diagnostics/src/lib.rs:494 <oteryn_diagnostics::DiagnosticEvent>::fields
crates/diagnostics/src/lib.rs:499 <oteryn_diagnostics::DiagnosticEvent>::field_count
crates/diagnostics/src/lib.rs:499 <oteryn_diagnostics::DiagnosticEvent>::field_count
crates/diagnostics/src/lib.rs:505 <oteryn_diagnostics::DiagnosticEvent as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:505 <oteryn_diagnostics::DiagnosticEvent as core::fmt::Display>::fmt
crates/diagnostics/src/lib.rs:518 oteryn_diagnostics::write_duration
crates/diagnostics/src/lib.rs:518 oteryn_diagnostics::write_duration
```

### `crates/admin/contracts/src/adm_g10.rs`

```text
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_admin_contracts::adm_g10::StatSkill>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_admin_contracts::adm_g10::StatSkills>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, u16>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkill>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkill>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkill>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkills>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkills>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkills>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkill>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, oteryn_admin_contracts::adm_g10::StatSkills>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, u16>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde::private::de::content::ContentRefDeserializer<serde_json::error::Error>, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, alloc::vec::Vec<alloc::string::String>>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, i32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, oteryn_admin_contracts::adm_g10::StatMagic>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, oteryn_admin_contracts::adm_g10::StatProgression>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, u32>
crates/admin/contracts/src/adm_g10.rs:8 oteryn_admin_contracts::adm_g10::present::<serde_json::value::Value, u32>
crates/admin/contracts/src/adm_g10.rs:214 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#0}
crates/admin/contracts/src/adm_g10.rs:214 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#0}
crates/admin/contracts/src/adm_g10.rs:219 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#1}
crates/admin/contracts/src/adm_g10.rs:219 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#1}
crates/admin/contracts/src/adm_g10.rs:220 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#2}
crates/admin/contracts/src/adm_g10.rs:220 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#2}
crates/admin/contracts/src/adm_g10.rs:221 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#3}
crates/admin/contracts/src/adm_g10.rs:221 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#3}
crates/admin/contracts/src/adm_g10.rs:223 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}
crates/admin/contracts/src/adm_g10.rs:225 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}::{closure#0}
crates/admin/contracts/src/adm_g10.rs:226 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}::{closure#1}
crates/admin/contracts/src/adm_g10.rs:226 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}::{closure#1}
crates/admin/contracts/src/adm_g10.rs:234 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}::{closure#1}::{closure#0}
crates/admin/contracts/src/adm_g10.rs:234 <oteryn_admin_contracts::adm_g10::StatChanges>::valid::{closure#5}::{closure#1}::{closure#0}
crates/admin/contracts/src/adm_g10.rs:355 <oteryn_admin_contracts::adm_g10::GmGrantResult as core::convert::From<oteryn_admin_contracts::adm_g10::NodeGmGrantResult>>::from
crates/admin/contracts/src/adm_g10.rs:369 <alloc::boxed::Box<oteryn_admin_contracts::adm_g10::StatsSetResult> as core::convert::From<alloc::boxed::Box<oteryn_admin_contracts::adm_g10::NodeStatsSetResult>>>::from
crates/admin/contracts/src/adm_g10.rs:369 <alloc::boxed::Box<oteryn_admin_contracts::adm_g10::StatsSetResult> as core::convert::From<alloc::boxed::Box<oteryn_admin_contracts::adm_g10::NodeStatsSetResult>>>::from
crates/admin/contracts/src/adm_g10.rs:374 oteryn_admin_contracts::adm_g10::result_metadata
crates/admin/contracts/src/adm_g10.rs:428 <oteryn_admin_contracts::adm_g10::ValueChangeImpact as oteryn_admin_contracts::effect::EffectPreviewImpact>::operation
crates/admin/contracts/src/adm_g10.rs:428 <oteryn_admin_contracts::adm_g10::ValueChangeImpact as oteryn_admin_contracts::effect::EffectPreviewImpact>::operation
```

### `crates/admin/agent/src/host_lifecycle.rs`

```text
crates/admin/agent/src/host_lifecycle.rs:50 <oteryn_admin_agent::host_lifecycle::Refusal as core::convert::From<alloc::boxed::Box<dyn core::error::Error + core::marker::Send + core::marker::Sync>>>::from
crates/admin/agent/src/host_lifecycle.rs:112 <oteryn_admin_agent::host_lifecycle::HostExecutor>::open
crates/admin/agent/src/host_lifecycle.rs:133 <oteryn_admin_agent::host_lifecycle::HostExecutor>::from_journal
crates/admin/agent/src/host_lifecycle.rs:169 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute
crates/admin/agent/src/host_lifecycle.rs:173 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:177 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute_emitting::<oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:177 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute_emitting::<oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:182 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute_emitting::<oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:182 <oteryn_admin_agent::host_lifecycle::HostExecutor>::execute_emitting::<oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:199 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:199 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:205 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:205 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:210 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>
crates/admin/agent/src/host_lifecycle.rs:210 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>
crates/admin/agent/src/host_lifecycle.rs:217 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:217 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::FakeMachine>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#1}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_disconnect_does_not_cancel_durably_accepted_start::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_streams_durable_receipts_and_replays_them::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:221 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::FakeMachine>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#1}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_disconnect_does_not_cancel_durably_accepted_start::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_streams_durable_receipts_and_replays_them::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:223 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#1}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::FakeMachine>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#1}>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#1}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_disconnect_does_not_cancel_durably_accepted_start::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_streams_durable_receipts_and_replays_them::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:242 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#2}
crates/admin/agent/src/host_lifecycle.rs:265 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#3}
crates/admin/agent/src/host_lifecycle.rs:265 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#3}
crates/admin/agent/src/host_lifecycle.rs:265 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_disconnect_does_not_cancel_durably_accepted_start::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#3}
crates/admin/agent/src/host_lifecycle.rs:265 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#3}
crates/admin/agent/src/host_lifecycle.rs:275 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#4}
crates/admin/agent/src/host_lifecycle.rs:275 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#4}
crates/admin/agent/src/host_lifecycle.rs:275 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::supervisor_disconnect_does_not_cancel_durably_accepted_start::{closure#0}::{closure#0}::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#4}
crates/admin/agent/src/host_lifecycle.rs:275 <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute_emitting_at::<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>, <oteryn_admin_agent::host_lifecycle::ExecutorState>::execute<oteryn_admin_agent::host_lifecycle::tests::postgres_start::{closure#0}::TestMachine<oteryn_admin_agent::tests::postgres::host_start_enqueue::prepare_start::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>::{closure#0}::{closure#0}, oteryn_admin_agent::host_lifecycle::unix_now>::{closure#0}::{closure#4}
crates/admin/agent/src/host_lifecycle.rs:333 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:333 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:333 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#0}>
crates/admin/agent/src/host_lifecycle.rs:333 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#1}>
crates/admin/agent/src/host_lifecycle.rs:339 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::load_config<oteryn_admin_agent::host_lifecycle::supervisor::SupervisorConfig>>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:339 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine, oteryn_admin_agent::host_lifecycle::socket::serve_request<oteryn_admin_agent::host_lifecycle::supervisor::serve_connection<oteryn_admin_agent::host_lifecycle::supervisor::tests::host_trust_load_follows_complete_frame_under_journal_lock::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#4}>::{closure#0}::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:339 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::host_start_expires_during_journal_recovery::{closure#0}::{closure#0}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:339 <oteryn_admin_agent::host_lifecycle::ExecutorState>::run::<oteryn_admin_agent::host_lifecycle::tests::FakeMachine, oteryn_admin_agent::host_lifecycle::tests::journal_replays_exact_receipts_during_database_outage::{closure#0}::{closure#1}>::{closure#0}
crates/admin/agent/src/host_lifecycle.rs:494 oteryn_admin_agent::host_lifecycle::wait_for_readiness::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine>
crates/admin/agent/src/host_lifecycle.rs:494 oteryn_admin_agent::host_lifecycle::wait_for_readiness::<oteryn_admin_agent::host_lifecycle::machine::LocalMachine>::{closure#0}
```

### `crates/protocol-oteryn/src/charm_wire.rs`

```text
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<&str>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<()>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<([u8; 16], alloc::string::String)>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<(u16, u16, i8)>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<[u32; 5]>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<[u8; 8]>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<alloc::vec::Vec<[u8; 16]>>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<alloc::vec::Vec<alloc::string::String>>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<core::option::Option<alloc::string::String>>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<i8>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::GameSessionId>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::arena::drome_hazards::DromeHazardKind>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::atelier::v2::ReshapeOffer>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::browse_field::BrowseFieldIntent>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::highscores::HighscoreRow>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::house::HouseAction>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::house::acl_read::HouseAclRead>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::house::acl_read::HouseAclSelector>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::inspection::Request>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::inspection::catalogue::Page>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::item_look::ItemLookResult>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::npc_service::NpcIntentDisposition>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::npc_shop::NpcShopAction>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::party::PartyDisposition>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quest_log::QuestLogQuery>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootAction>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootCategory>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootCategory>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootFilterMode>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::spectate::EndReason>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::staff::StaffResult>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::stash::browse::StashFilter>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::store::hireling_purchase::StoreHirelingCustomization>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::task_board::full::Bounty>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::task_board::full::BountyOffer>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::task_board::full::Markers>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::task_board::full::Weekly>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::task_board::full::WeeklyResults>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::team_finder::LeaderListing>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::team_finder_members::MemberStatus>
crates/protocol-oteryn/src/charm_wire.rs:81 oteryn_protocol_oteryn::charm_wire::set_once::<oteryn_protocol_oteryn::vip_presence::Status>
crates/protocol-oteryn/src/charm_wire.rs:91 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<0>
crates/protocol-oteryn/src/charm_wire.rs:91 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<12>
crates/protocol-oteryn/src/charm_wire.rs:91 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<5>
crates/protocol-oteryn/src/charm_wire.rs:91 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<6>
crates/protocol-oteryn/src/charm_wire.rs:91 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<9>
crates/protocol-oteryn/src/charm_wire.rs:101 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<0>::{closure#0}
crates/protocol-oteryn/src/charm_wire.rs:101 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<12>::{closure#0}
crates/protocol-oteryn/src/charm_wire.rs:101 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<5>::{closure#0}
crates/protocol-oteryn/src/charm_wire.rs:101 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<6>::{closure#0}
crates/protocol-oteryn/src/charm_wire.rs:101 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<9>::{closure#0}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<0>::{closure#1}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<0>::{closure#1}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<12>::{closure#1}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<5>::{closure#1}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<6>::{closure#1}
crates/protocol-oteryn/src/charm_wire.rs:109 oteryn_protocol_oteryn::charm_wire::read_uint32_fields::<9>::{closure#1}
```

### `crates/protocol-oteryn/src/quick_loot.rs`

```text
crates/protocol-oteryn/src/quick_loot.rs:99 <oteryn_protocol_oteryn::quick_loot::QuickLootCategory>::from_wire
crates/protocol-oteryn/src/quick_loot.rs:99 <oteryn_protocol_oteryn::quick_loot::QuickLootCategory>::from_wire
crates/protocol-oteryn/src/quick_loot.rs:142 <oteryn_protocol_oteryn::quick_loot::QuickLootAction>::command_type
crates/protocol-oteryn/src/quick_loot.rs:181 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations
crates/protocol-oteryn/src/quick_loot.rs:181 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations
crates/protocol-oteryn/src/quick_loot.rs:190 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:190 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:191 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:191 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_destinations::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:207 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_destinations
crates/protocol-oteryn/src/quick_loot.rs:207 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_destinations
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<()>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<alloc::vec::Vec<u8>>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<alloc::vec::Vec<u8>>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<oteryn_protocol_oteryn::quick_loot::QuickLootDestinations>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<oteryn_protocol_oteryn::quick_loot::QuickLootRequest>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<oteryn_protocol_oteryn::quick_loot::QuickLootRequest>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<oteryn_protocol_oteryn::quick_loot::QuickLootResult>
crates/protocol-oteryn/src/quick_loot.rs:273 oteryn_protocol_oteryn::quick_loot::malformed::<oteryn_protocol_oteryn::quick_loot::QuickLootResult>
crates/protocol-oteryn/src/quick_loot.rs:276 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootAction>
crates/protocol-oteryn/src/quick_loot.rs:276 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootFilterMode>
crates/protocol-oteryn/src/quick_loot.rs:276 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>
crates/protocol-oteryn/src/quick_loot.rs:276 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>
crates/protocol-oteryn/src/quick_loot.rs:282 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootAction>::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:282 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootFilterMode>::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:282 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:282 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:283 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootAction>::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:283 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootFilterMode>::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:283 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:283 oteryn_protocol_oteryn::quick_loot::enum_value::<oteryn_protocol_oteryn::quick_loot::QuickLootRecipient>::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:286 oteryn_protocol_oteryn::quick_loot::read_fields::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result::{closure#0}::{closure#0}>
crates/protocol-oteryn/src/quick_loot.rs:286 oteryn_protocol_oteryn::quick_loot::read_fields::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result::{closure#0}>
crates/protocol-oteryn/src/quick_loot.rs:286 oteryn_protocol_oteryn::quick_loot::read_fields::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_view_request<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_request::{closure#0}>::{closure#1}>
crates/protocol-oteryn/src/quick_loot.rs:299 oteryn_protocol_oteryn::quick_loot::uuid
crates/protocol-oteryn/src/quick_loot.rs:303 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_request
crates/protocol-oteryn/src/quick_loot.rs:310 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_view_request
crates/protocol-oteryn/src/quick_loot.rs:325 oteryn_protocol_oteryn::quick_loot::encode_request
crates/protocol-oteryn/src/quick_loot.rs:329 oteryn_protocol_oteryn::quick_loot::encode_request::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:340 oteryn_protocol_oteryn::quick_loot::encode_request::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:355 oteryn_protocol_oteryn::quick_loot::uses_source_handle
crates/protocol-oteryn/src/quick_loot.rs:359 oteryn_protocol_oteryn::quick_loot::validate_request
crates/protocol-oteryn/src/quick_loot.rs:369 oteryn_protocol_oteryn::quick_loot::validate_request::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:369 oteryn_protocol_oteryn::quick_loot::validate_request::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:434 oteryn_protocol_oteryn::quick_loot::validate_request::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:442 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_request
crates/protocol-oteryn/src/quick_loot.rs:447 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_view_request::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_request::{closure#0}>
crates/protocol-oteryn/src/quick_loot.rs:458 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_view_request::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_request::{closure#0}>::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:468 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_view_request::<oteryn_protocol_oteryn::quick_loot::decode_quick_loot_request::{closure#0}>::{closure#1}
crates/protocol-oteryn/src/quick_loot.rs:555 oteryn_protocol_oteryn::quick_loot::encode_quick_loot_result
crates/protocol-oteryn/src/quick_loot.rs:571 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result
crates/protocol-oteryn/src/quick_loot.rs:576 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result::{closure#0}
crates/protocol-oteryn/src/quick_loot.rs:585 oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result::{closure#0}::{closure#0}
```

### `crates/simulation-determinism/src/lib.rs`

```text
crates/simulation-determinism/src/lib.rs:27 <oteryn_simulation_determinism::SimulationDeterminismProfileRevision>::new
crates/simulation-determinism/src/lib.rs:27 <oteryn_simulation_determinism::SimulationDeterminismProfileRevision>::new
crates/simulation-determinism/src/lib.rs:35 <oteryn_simulation_determinism::SimulationDeterminismProfileRevision>::get
crates/simulation-determinism/src/lib.rs:46 <oteryn_simulation_determinism::ProfileRevisionError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:46 <oteryn_simulation_determinism::ProfileRevisionError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:67 <oteryn_simulation_determinism::SimulationDeterminismProfile>::revision
crates/simulation-determinism/src/lib.rs:72 <oteryn_simulation_determinism::SimulationDeterminismProfile>::profile_id
crates/simulation-determinism/src/lib.rs:77 <oteryn_simulation_determinism::SimulationDeterminismProfile>::decision_derivation_id
crates/simulation-determinism/src/lib.rs:82 <oteryn_simulation_determinism::SimulationDeterminismProfile>::state_hash_id
crates/simulation-determinism/src/lib.rs:95 oteryn_simulation_determinism::active_profile
crates/simulation-determinism/src/lib.rs:104 <oteryn_simulation_determinism::ExactI64>::new
crates/simulation-determinism/src/lib.rs:109 <oteryn_simulation_determinism::ExactI64>::get
crates/simulation-determinism/src/lib.rs:109 <oteryn_simulation_determinism::ExactI64>::get
crates/simulation-determinism/src/lib.rs:113 <oteryn_simulation_determinism::ExactI64>::checked_add
crates/simulation-determinism/src/lib.rs:120 <oteryn_simulation_determinism::ExactI64>::checked_sub
crates/simulation-determinism/src/lib.rs:127 <oteryn_simulation_determinism::ExactI64>::checked_mul
crates/simulation-determinism/src/lib.rs:127 <oteryn_simulation_determinism::ExactI64>::checked_mul
crates/simulation-determinism/src/lib.rs:142 <oteryn_simulation_determinism::FixedScale>::new
crates/simulation-determinism/src/lib.rs:150 <oteryn_simulation_determinism::FixedScale>::raw
crates/simulation-determinism/src/lib.rs:155 <oteryn_simulation_determinism::FixedScale>::decimals
crates/simulation-determinism/src/lib.rs:155 <oteryn_simulation_determinism::FixedScale>::decimals
crates/simulation-determinism/src/lib.rs:159 <oteryn_simulation_determinism::FixedScale>::checked_add
crates/simulation-determinism/src/lib.rs:159 <oteryn_simulation_determinism::FixedScale>::checked_add
crates/simulation-determinism/src/lib.rs:173 <oteryn_simulation_determinism::FixedScale>::checked_mul_ratio
crates/simulation-determinism/src/lib.rs:210 <oteryn_simulation_determinism::NumericError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:210 <oteryn_simulation_determinism::NumericError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:227 oteryn_simulation_determinism::rounded_division
crates/simulation-determinism/src/lib.rs:293 <oteryn_simulation_determinism::GameplayDecisionRoot>::from_bytes
crates/simulation-determinism/src/lib.rs:297 <oteryn_simulation_determinism::GameplayDecisionRoot>::as_bytes
crates/simulation-determinism/src/lib.rs:307 <oteryn_simulation_determinism::DecisionOccurrenceId>::from_bytes
crates/simulation-determinism/src/lib.rs:311 <oteryn_simulation_determinism::DecisionOccurrenceId>::as_bytes
crates/simulation-determinism/src/lib.rs:323 <oteryn_simulation_determinism::DecisionError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:323 <oteryn_simulation_determinism::DecisionError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:337 oteryn_simulation_determinism::deterministic_decision_u64
crates/simulation-determinism/src/lib.rs:370 <oteryn_simulation_determinism::SemanticTimeMicros>::from_micros
crates/simulation-determinism/src/lib.rs:375 <oteryn_simulation_determinism::SemanticTimeMicros>::get
crates/simulation-determinism/src/lib.rs:379 <oteryn_simulation_determinism::SemanticTimeMicros>::checked_add
crates/simulation-determinism/src/lib.rs:386 <oteryn_simulation_determinism::SemanticTimeMicros>::elapsed_since
crates/simulation-determinism/src/lib.rs:400 <oteryn_simulation_determinism::SemanticTimeError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:400 <oteryn_simulation_determinism::SemanticTimeError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:418 <oteryn_simulation_determinism::CanonicalStateEntry>::new
crates/simulation-determinism/src/lib.rs:428 <oteryn_simulation_determinism::CanonicalStateHash>::into_bytes
crates/simulation-determinism/src/lib.rs:433 <oteryn_simulation_determinism::CanonicalStateHash>::as_bytes
crates/simulation-determinism/src/lib.rs:433 <oteryn_simulation_determinism::CanonicalStateHash>::as_bytes
crates/simulation-determinism/src/lib.rs:448 <oteryn_simulation_determinism::CanonicalStateError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:448 <oteryn_simulation_determinism::CanonicalStateError as core::fmt::Display>::fmt
crates/simulation-determinism/src/lib.rs:463 oteryn_simulation_determinism::canonical_state_hash
crates/simulation-determinism/src/lib.rs:482 oteryn_simulation_determinism::canonical_state_hash::{closure#0}
crates/simulation-determinism/src/lib.rs:483 oteryn_simulation_determinism::canonical_state_hash::{closure#1}
```

### `crates/world-bundle/src/spawn.rs`

```text
crates/world-bundle/src/spawn.rs:47 <oteryn_world_bundle::spawn::Period>::byte
crates/world-bundle/src/spawn.rs:47 <oteryn_world_bundle::spawn::Period>::byte
crates/world-bundle/src/spawn.rs:51 <oteryn_world_bundle::spawn::Period>::from_byte
crates/world-bundle/src/spawn.rs:69 <oteryn_world_bundle::spawn::Direction>::byte
crates/world-bundle/src/spawn.rs:69 <oteryn_world_bundle::spawn::Direction>::byte
crates/world-bundle/src/spawn.rs:73 <oteryn_world_bundle::spawn::Direction>::from_byte
crates/world-bundle/src/spawn.rs:73 <oteryn_world_bundle::spawn::Direction>::from_byte
crates/world-bundle/src/spawn.rs:109 <oteryn_world_bundle::spawn::BossPolicy>::validate
crates/world-bundle/src/spawn.rs:109 <oteryn_world_bundle::spawn::BossPolicy>::validate
crates/world-bundle/src/spawn.rs:156 <oteryn_world_bundle::spawn::Table>::point_count
crates/world-bundle/src/spawn.rs:156 <oteryn_world_bundle::spawn::Table>::point_count
crates/world-bundle/src/spawn.rs:157 <oteryn_world_bundle::spawn::Table>::point_count::{closure#0}
crates/world-bundle/src/spawn.rs:157 <oteryn_world_bundle::spawn::Table>::point_count::{closure#0}
crates/world-bundle/src/spawn.rs:161 oteryn_world_bundle::spawn::check
crates/world-bundle/src/spawn.rs:169 oteryn_world_bundle::spawn::limit
crates/world-bundle/src/spawn.rs:177 oteryn_world_bundle::spawn::key_ok
crates/world-bundle/src/spawn.rs:177 oteryn_world_bundle::spawn::key_ok
crates/world-bundle/src/spawn.rs:178 oteryn_world_bundle::spawn::key_ok::{closure#0}
crates/world-bundle/src/spawn.rs:178 oteryn_world_bundle::spawn::key_ok::{closure#0}
crates/world-bundle/src/spawn.rs:182 oteryn_world_bundle::spawn::validate
crates/world-bundle/src/spawn.rs:182 oteryn_world_bundle::spawn::validate
crates/world-bundle/src/spawn.rs:192 oteryn_world_bundle::spawn::validate::{closure#0}
crates/world-bundle/src/spawn.rs:192 oteryn_world_bundle::spawn::validate::{closure#0}
crates/world-bundle/src/spawn.rs:193 oteryn_world_bundle::spawn::validate::{closure#1}
crates/world-bundle/src/spawn.rs:193 oteryn_world_bundle::spawn::validate::{closure#1}
crates/world-bundle/src/spawn.rs:197 oteryn_world_bundle::spawn::validate::{closure#2}
crates/world-bundle/src/spawn.rs:197 oteryn_world_bundle::spawn::validate::{closure#2}
crates/world-bundle/src/spawn.rs:198 oteryn_world_bundle::spawn::validate::{closure#3}
crates/world-bundle/src/spawn.rs:198 oteryn_world_bundle::spawn::validate::{closure#3}
crates/world-bundle/src/spawn.rs:247 oteryn_world_bundle::spawn::validate::{closure#4}
crates/world-bundle/src/spawn.rs:247 oteryn_world_bundle::spawn::validate::{closure#4}
crates/world-bundle/src/spawn.rs:251 oteryn_world_bundle::spawn::validate::{closure#5}
crates/world-bundle/src/spawn.rs:251 oteryn_world_bundle::spawn::validate::{closure#5}
crates/world-bundle/src/spawn.rs:261 oteryn_world_bundle::spawn::zigzag
crates/world-bundle/src/spawn.rs:261 oteryn_world_bundle::spawn::zigzag
crates/world-bundle/src/spawn.rs:265 oteryn_world_bundle::spawn::unzigzag
crates/world-bundle/src/spawn.rs:270 oteryn_world_bundle::spawn::encode
crates/world-bundle/src/spawn.rs:270 oteryn_world_bundle::spawn::encode
crates/world-bundle/src/spawn.rs:274 oteryn_world_bundle::spawn::encode_with_floors
crates/world-bundle/src/spawn.rs:274 oteryn_world_bundle::spawn::encode_with_floors
crates/world-bundle/src/spawn.rs:321 oteryn_world_bundle::spawn::decode
crates/world-bundle/src/spawn.rs:325 oteryn_world_bundle::spawn::decode_with_floors
crates/world-bundle/src/spawn.rs:331 oteryn_world_bundle::spawn::decode_with_floors::{closure#0}
crates/world-bundle/src/spawn.rs:332 oteryn_world_bundle::spawn::decode_with_floors::{closure#1}
crates/world-bundle/src/spawn.rs:359 oteryn_world_bundle::spawn::decode_with_floors::{closure#2}
crates/world-bundle/src/spawn.rs:362 oteryn_world_bundle::spawn::decode_with_floors::{closure#2}::{closure#0}
crates/world-bundle/src/spawn.rs:363 oteryn_world_bundle::spawn::decode_with_floors::{closure#2}::{closure#1}
crates/world-bundle/src/spawn.rs:388 oteryn_world_bundle::spawn::decode_with_floors::{closure#3}
crates/world-bundle/src/spawn.rs:388 oteryn_world_bundle::spawn::decode_with_floors::{closure#3}
```

### `crates/protocol-oteryn/src/market_details.rs`

```text
crates/protocol-oteryn/src/market_details.rs:28 oteryn_protocol_oteryn::market_details::read_tier::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/protocol-oteryn/src/market_details.rs:28 oteryn_protocol_oteryn::market_details::read_tier::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/protocol-oteryn/src/market_details.rs:39 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#0}
crates/protocol-oteryn/src/market_details.rs:39 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#0}
crates/protocol-oteryn/src/market_details.rs:40 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#1}
crates/protocol-oteryn/src/market_details.rs:40 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#1}
crates/protocol-oteryn/src/market_details.rs:41 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#2}
crates/protocol-oteryn/src/market_details.rs:41 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#2}
crates/protocol-oteryn/src/market_details.rs:45 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#3}
crates/protocol-oteryn/src/market_details.rs:45 <oteryn_protocol_oteryn::market_details::Filter>::valid::{closure#3}
crates/protocol-oteryn/src/market_details.rs:86 <oteryn_protocol_oteryn::market_details::Filter>::matches
crates/protocol-oteryn/src/market_details.rs:93 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#0}
crates/protocol-oteryn/src/market_details.rs:94 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#1}
crates/protocol-oteryn/src/market_details.rs:97 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#1}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:101 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#2}
crates/protocol-oteryn/src/market_details.rs:101 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#2}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:104 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#3}
crates/protocol-oteryn/src/market_details.rs:104 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#3}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:105 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#4}
crates/protocol-oteryn/src/market_details.rs:107 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#5}
crates/protocol-oteryn/src/market_details.rs:107 <oteryn_protocol_oteryn::market_details::Filter>::matches::{closure#5}
crates/protocol-oteryn/src/market_details.rs:121 <oteryn_protocol_oteryn::market_details::PriceSummary>::valid
crates/protocol-oteryn/src/market_details.rs:199 oteryn_protocol_oteryn::market_details::valid_statistics
crates/protocol-oteryn/src/market_details.rs:231 oteryn_protocol_oteryn::market_details::valid_reply::{closure#0}
crates/protocol-oteryn/src/market_details.rs:231 oteryn_protocol_oteryn::market_details::valid_reply::{closure#0}
crates/protocol-oteryn/src/market_details.rs:240 oteryn_protocol_oteryn::market_details::valid_reply::{closure#0}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:240 oteryn_protocol_oteryn::market_details::valid_reply::{closure#0}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:254 oteryn_protocol_oteryn::market_details::valid_reply::{closure#1}
crates/protocol-oteryn/src/market_details.rs:255 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}
crates/protocol-oteryn/src/market_details.rs:255 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}
crates/protocol-oteryn/src/market_details.rs:260 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:260 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:261 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#1}
crates/protocol-oteryn/src/market_details.rs:261 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#1}
crates/protocol-oteryn/src/market_details.rs:266 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#1}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:266 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#1}::{closure#0}
crates/protocol-oteryn/src/market_details.rs:268 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#2}
crates/protocol-oteryn/src/market_details.rs:268 oteryn_protocol_oteryn::market_details::valid_reply::{closure#2}::{closure#2}
crates/protocol-oteryn/src/market_details.rs:294 oteryn_protocol_oteryn::market_details::category_label
crates/protocol-oteryn/src/market_details.rs:294 oteryn_protocol_oteryn::market_details::category_label
crates/protocol-oteryn/src/market_details.rs:415 oteryn_protocol_oteryn::market_details::tests::t124_all_catalogue_filters_compose_and_prices_reject_impossible_data::{closure#0}
crates/protocol-oteryn/src/market_details.rs:417 oteryn_protocol_oteryn::market_details::tests::t124_all_catalogue_filters_compose_and_prices_reject_impossible_data::{closure#1}
crates/protocol-oteryn/src/market_details.rs:440 oteryn_protocol_oteryn::market_details::tests::t124_queries_are_bounded_and_keep_unknown_requirements::{closure#1}
crates/protocol-oteryn/src/market_details.rs:441 oteryn_protocol_oteryn::market_details::tests::t124_queries_are_bounded_and_keep_unknown_requirements::{closure#2}
crates/protocol-oteryn/src/market_details.rs:444 oteryn_protocol_oteryn::market_details::tests::t124_queries_are_bounded_and_keep_unknown_requirements::{closure#0}
```

### `crates/platform-client/src/native_login/coin_purchase.rs`

```text
crates/platform-client/src/native_login/coin_purchase.rs:15 <oteryn_platform_client::native_login::coin_purchase::Price>::valid
crates/platform-client/src/native_login/coin_purchase.rs:18 <oteryn_platform_client::native_login::coin_purchase::Price>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:33 <oteryn_platform_client::native_login::coin_purchase::CoinPackage>::valid
crates/platform-client/src/native_login/coin_purchase.rs:33 <oteryn_platform_client::native_login::coin_purchase::CoinPackage>::valid
crates/platform-client/src/native_login/coin_purchase.rs:53 <oteryn_platform_client::native_login::coin_purchase::CoinBalance as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/coin_purchase.rs:53 <oteryn_platform_client::native_login::coin_purchase::CoinBalance as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/coin_purchase.rs:66 <oteryn_platform_client::native_login::coin_purchase::CheckoutLink>::as_str
crates/platform-client/src/native_login/coin_purchase.rs:71 <oteryn_platform_client::native_login::coin_purchase::CheckoutLink as core::fmt::Debug>::fmt
crates/platform-client/src/native_login/coin_purchase.rs:71 <oteryn_platform_client::native_login::coin_purchase::CheckoutLink as core::fmt::Debug>::fmt
crates/platform-client/src/native_login/coin_purchase.rs:87 <oteryn_platform_client::native_login::coin_purchase::PurchaseState>::completed
crates/platform-client/src/native_login/coin_purchase.rs:87 <oteryn_platform_client::native_login::coin_purchase::PurchaseState>::completed
crates/platform-client/src/native_login/coin_purchase.rs:93 <oteryn_platform_client::native_login::coin_purchase::PurchaseState>::can_follow
crates/platform-client/src/native_login/coin_purchase.rs:93 <oteryn_platform_client::native_login::coin_purchase::PurchaseState>::can_follow
crates/platform-client/src/native_login/coin_purchase.rs:127 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/coin_purchase.rs:135 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:135 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:143 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#1}
crates/platform-client/src/native_login/coin_purchase.rs:151 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#2}
crates/platform-client/src/native_login/coin_purchase.rs:151 <oteryn_platform_client::native_login::coin_purchase::CoinOrder as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#2}
crates/platform-client/src/native_login/coin_purchase.rs:167 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/coin_purchase.rs:167 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/coin_purchase.rs:170 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:170 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:175 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#1}
crates/platform-client/src/native_login/coin_purchase.rs:175 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#1}
crates/platform-client/src/native_login/coin_purchase.rs:176 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#2}
crates/platform-client/src/native_login/coin_purchase.rs:176 <oteryn_platform_client::native_login::coin_purchase::CoinCatalogue as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#2}
crates/platform-client/src/native_login/coin_purchase.rs:190 <oteryn_platform_client::native_login::coin_purchase::CoinOrderRequest>::valid
crates/platform-client/src/native_login/coin_purchase.rs:190 <oteryn_platform_client::native_login::coin_purchase::CoinOrderRequest>::valid
crates/platform-client/src/native_login/coin_purchase.rs:195 <oteryn_platform_client::native_login::coin_purchase::CoinOrderRequest>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:195 <oteryn_platform_client::native_login::coin_purchase::CoinOrderRequest>::valid::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:200 <oteryn_platform_client::native_login::NativeLoginClient>::valid_coin_checkout
crates/platform-client/src/native_login/coin_purchase.rs:212 <oteryn_platform_client::native_login::NativeLoginClient>::validate_coin_order
crates/platform-client/src/native_login/coin_purchase.rs:217 <oteryn_platform_client::native_login::NativeLoginClient>::validate_coin_order::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:223 <oteryn_platform_client::native_login::NativeLoginClient>::coin_catalogue
crates/platform-client/src/native_login/coin_purchase.rs:229 <oteryn_platform_client::native_login::NativeLoginClient>::coin_catalogue::{closure#0}::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:250 <oteryn_platform_client::native_login::NativeLoginClient>::coin_balance
crates/platform-client/src/native_login/coin_purchase.rs:250 <oteryn_platform_client::native_login::NativeLoginClient>::coin_balance
crates/platform-client/src/native_login/coin_purchase.rs:254 <oteryn_platform_client::native_login::NativeLoginClient>::coin_balance::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:262 <oteryn_platform_client::native_login::NativeLoginClient>::create_coin_order
crates/platform-client/src/native_login/coin_purchase.rs:262 <oteryn_platform_client::native_login::NativeLoginClient>::create_coin_order
crates/platform-client/src/native_login/coin_purchase.rs:267 <oteryn_platform_client::native_login::NativeLoginClient>::create_coin_order::{closure#0}
crates/platform-client/src/native_login/coin_purchase.rs:297 <oteryn_platform_client::native_login::NativeLoginClient>::coin_order_status
```

### `crates/protocol-oteryn/src/quest_log.rs`

```text
crates/protocol-oteryn/src/quest_log.rs:50 oteryn_protocol_oteryn::quest_log::validate_mission_pairs::<core::iter::adapters::copied::Copied<core::slice::iter::Iter<oteryn_protocol_oteryn::quest_log::TrackedMission>>>
crates/protocol-oteryn/src/quest_log.rs:50 oteryn_protocol_oteryn::quest_log::validate_mission_pairs::<core::iter::adapters::map::Map<core::slice::iter::Iter<oteryn_protocol_oteryn::quest_log::QuestLine>, oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#1}>>
crates/protocol-oteryn/src/quest_log.rs:50 oteryn_protocol_oteryn::quest_log::validate_mission_pairs::<core::iter::adapters::map::Map<core::slice::iter::Iter<oteryn_protocol_oteryn::quest_log::QuestLine>, oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#1}>>
crates/protocol-oteryn/src/quest_log.rs:63 oteryn_protocol_oteryn::quest_log::encode_quest_mission_track
crates/protocol-oteryn/src/quest_log.rs:75 oteryn_protocol_oteryn::quest_log::decode_quest_mission_track
crates/protocol-oteryn/src/quest_log.rs:209 oteryn_protocol_oteryn::quest_log::validate_map_marks::{closure#0}
crates/protocol-oteryn/src/quest_log.rs:221 oteryn_protocol_oteryn::quest_log::encode_map_mark
crates/protocol-oteryn/src/quest_log.rs:230 oteryn_protocol_oteryn::quest_log::decode_map_mark
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<()>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<alloc::vec::Vec<oteryn_protocol_oteryn::quest_log::QuestListEntry>>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<alloc::vec::Vec<oteryn_protocol_oteryn::quest_log::TrackedMission>>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<alloc::vec::Vec<oteryn_protocol_oteryn::quest_log::TrackedMission>>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<bool>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestLine>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestLog>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestLogQuery>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestMapMark>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestMapMark>
crates/protocol-oteryn/src/quest_log.rs:275 oteryn_protocol_oteryn::quest_log::malformed::<oteryn_protocol_oteryn::quest_log::QuestMission>
crates/protocol-oteryn/src/quest_log.rs:279 oteryn_protocol_oteryn::quest_log::validate_text
crates/protocol-oteryn/src/quest_log.rs:286 oteryn_protocol_oteryn::quest_log::validate_line
crates/protocol-oteryn/src/quest_log.rs:315 oteryn_protocol_oteryn::quest_log::validate_tracked_indexes::<core::iter::adapters::copied::Copied<core::slice::iter::Iter<u32>>>
crates/protocol-oteryn/src/quest_log.rs:336 oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#0}
crates/protocol-oteryn/src/quest_log.rs:336 oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#0}
crates/protocol-oteryn/src/quest_log.rs:340 oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#1}
crates/protocol-oteryn/src/quest_log.rs:340 oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#1}
crates/protocol-oteryn/src/quest_log.rs:344 oteryn_protocol_oteryn::quest_log::validate_quest_log::{closure#2}
crates/protocol-oteryn/src/quest_log.rs:349 oteryn_protocol_oteryn::quest_log::push_string_field
crates/protocol-oteryn/src/quest_log.rs:356 oteryn_protocol_oteryn::quest_log::encode_line
crates/protocol-oteryn/src/quest_log.rs:374 oteryn_protocol_oteryn::quest_log::read_bool
crates/protocol-oteryn/src/quest_log.rs:382 oteryn_protocol_oteryn::quest_log::read_string
crates/protocol-oteryn/src/quest_log.rs:390 oteryn_protocol_oteryn::quest_log::decode_mission
crates/protocol-oteryn/src/quest_log.rs:416 oteryn_protocol_oteryn::quest_log::decode_line
crates/protocol-oteryn/src/quest_log.rs:485 oteryn_protocol_oteryn::quest_log::encode_quest_log_missions
crates/protocol-oteryn/src/quest_log.rs:485 oteryn_protocol_oteryn::quest_log::encode_quest_log_missions
crates/protocol-oteryn/src/quest_log.rs:542 oteryn_protocol_oteryn::quest_log::decode_quest_log::{closure#0}
crates/protocol-oteryn/src/quest_log.rs:573 oteryn_protocol_oteryn::quest_log::encode_quest_log_query
crates/protocol-oteryn/src/quest_log.rs:596 oteryn_protocol_oteryn::quest_log::decode_track
crates/protocol-oteryn/src/quest_log.rs:615 oteryn_protocol_oteryn::quest_log::decode_quest_log_query
crates/protocol-oteryn/src/quest_log.rs:655 oteryn_protocol_oteryn::quest_log::worst_case_line_bytes::<_>
crates/protocol-oteryn/src/quest_log.rs:665 oteryn_protocol_oteryn::quest_log::string_field_bytes
crates/protocol-oteryn/src/quest_log.rs:673 oteryn_protocol_oteryn::quest_log::varint_len
```

### `crates/protocol-oteryn/src/task_board_full.rs`

```text
crates/protocol-oteryn/src/task_board_full.rs:31 <oteryn_protocol_oteryn::task_board::full::Request>::query
crates/protocol-oteryn/src/task_board_full.rs:39 <oteryn_protocol_oteryn::task_board::full::Request>::valid
crates/protocol-oteryn/src/task_board_full.rs:60 oteryn_protocol_oteryn::task_board::full::encode_request
crates/protocol-oteryn/src/task_board_full.rs:74 oteryn_protocol_oteryn::task_board::full::decode_request
crates/protocol-oteryn/src/task_board_full.rs:210 oteryn_protocol_oteryn::task_board::full::u8_value
crates/protocol-oteryn/src/task_board_full.rs:213 oteryn_protocol_oteryn::task_board::full::u16_value
crates/protocol-oteryn/src/task_board_full.rs:216 oteryn_protocol_oteryn::task_board::full::u32_value
crates/protocol-oteryn/src/task_board_full.rs:219 oteryn_protocol_oteryn::task_board::full::bool_value
crates/protocol-oteryn/src/task_board_full.rs:226 oteryn_protocol_oteryn::task_board::full::string_value
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::BountyOffer>
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::DeliveryTask>
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::KillTask>
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::ListSlot>
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::ShopOffer>
crates/protocol-oteryn/src/task_board_full.rs:235 oteryn_protocol_oteryn::task_board::full::bounded_push::<oteryn_protocol_oteryn::task_board::full::TalismanPath>
crates/protocol-oteryn/src/task_board_full.rs:242 oteryn_protocol_oteryn::task_board::full::race_or_empty
crates/protocol-oteryn/src/task_board_full.rs:246 oteryn_protocol_oteryn::task_board::full::encode_kill
crates/protocol-oteryn/src/task_board_full.rs:256 oteryn_protocol_oteryn::task_board::full::decode_kill
crates/protocol-oteryn/src/task_board_full.rs:273 oteryn_protocol_oteryn::task_board::full::encode_delivery
crates/protocol-oteryn/src/task_board_full.rs:284 oteryn_protocol_oteryn::task_board::full::decode_delivery
crates/protocol-oteryn/src/task_board_full.rs:303 oteryn_protocol_oteryn::task_board::full::encode_weekly
crates/protocol-oteryn/src/task_board_full.rs:334 oteryn_protocol_oteryn::task_board::full::decode_weekly
crates/protocol-oteryn/src/task_board_full.rs:376 oteryn_protocol_oteryn::task_board::full::encode_bounty_offer
crates/protocol-oteryn/src/task_board_full.rs:402 oteryn_protocol_oteryn::task_board::full::decode_bounty_offer
crates/protocol-oteryn/src/task_board_full.rs:429 oteryn_protocol_oteryn::task_board::full::encode_list
crates/protocol-oteryn/src/task_board_full.rs:442 oteryn_protocol_oteryn::task_board::full::decode_list
crates/protocol-oteryn/src/task_board_full.rs:459 oteryn_protocol_oteryn::task_board::full::encode_bounty
crates/protocol-oteryn/src/task_board_full.rs:469 oteryn_protocol_oteryn::task_board::full::encode_bounty::{closure#0}
crates/protocol-oteryn/src/task_board_full.rs:505 oteryn_protocol_oteryn::task_board::full::decode_bounty
crates/protocol-oteryn/src/task_board_full.rs:559 oteryn_protocol_oteryn::task_board::full::encode_talisman
crates/protocol-oteryn/src/task_board_full.rs:569 oteryn_protocol_oteryn::task_board::full::decode_talisman
crates/protocol-oteryn/src/task_board_full.rs:586 oteryn_protocol_oteryn::task_board::full::encode_shop
crates/protocol-oteryn/src/task_board_full.rs:604 oteryn_protocol_oteryn::task_board::full::decode_shop
crates/protocol-oteryn/src/task_board_full.rs:631 oteryn_protocol_oteryn::task_board::full::encode_reply
crates/protocol-oteryn/src/task_board_full.rs:635 oteryn_protocol_oteryn::task_board::full::encode_base_reply
crates/protocol-oteryn/src/task_board_full.rs:695 oteryn_protocol_oteryn::task_board::full::encode_reply_with_markers
crates/protocol-oteryn/src/task_board_full.rs:700 oteryn_protocol_oteryn::task_board::full::encode_reply_with_extensions
crates/protocol-oteryn/src/task_board_full.rs:714 oteryn_protocol_oteryn::task_board::full::encode_reply_with_extensions::{closure#0}
crates/protocol-oteryn/src/task_board_full.rs:752 oteryn_protocol_oteryn::task_board::full::decode_reply
crates/protocol-oteryn/src/task_board_full.rs:756 oteryn_protocol_oteryn::task_board::full::decode_reply_with_markers
crates/protocol-oteryn/src/task_board_full.rs:761 oteryn_protocol_oteryn::task_board::full::decode_reply_with_extensions
```

### `crates/platform-client/src/native_login.rs`

```text
crates/platform-client/src/native_login.rs:120 <oteryn_platform_client::native_login::SecretText>::expose
crates/platform-client/src/native_login.rs:126 <oteryn_platform_client::native_login::SecretText as core::fmt::Debug>::fmt
crates/platform-client/src/native_login.rs:132 <oteryn_platform_client::native_login::SecretText as core::fmt::Display>::fmt
crates/platform-client/src/native_login.rs:145 <oteryn_platform_client::native_login::DeviceRefusal>::decode
crates/platform-client/src/native_login.rs:206 <oteryn_platform_client::native_login::NativeLoginError>::public_class
crates/platform-client/src/native_login.rs:219 <oteryn_platform_client::native_login::NativeLoginError as core::fmt::Display>::fmt
crates/platform-client/src/native_login.rs:242 <oteryn_platform_client::native_login::NativeLoginError as core::convert::From<oteryn_platform_client::PlatformClientError>>::from
crates/platform-client/src/native_login.rs:261 <oteryn_platform_client::native_login::AttemptRef>::generate
crates/platform-client/src/native_login.rs:278 <oteryn_platform_client::native_login::AttemptRef>::as_str
crates/platform-client/src/native_login.rs:285 oteryn_platform_client::native_login::parse_uuid_v7
crates/platform-client/src/native_login.rs:317 oteryn_platform_client::native_login::format_uuid
crates/platform-client/src/native_login.rs:335 <oteryn_platform_client::native_login::AccessToken>::expose
crates/platform-client/src/native_login.rs:351 <oteryn_platform_client::native_login::NativeTicket>::usable_until
crates/platform-client/src/native_login.rs:378 <oteryn_platform_client::native_login::NativeLoginGrant>::grant_bytes
crates/platform-client/src/native_login.rs:385 <oteryn_platform_client::native_login::NativeLoginGrant>::usable_until
crates/platform-client/src/native_login.rs:385 <oteryn_platform_client::native_login::NativeLoginGrant>::usable_until
crates/platform-client/src/native_login.rs:417 <oteryn_platform_client::native_login::NativeLoginClient>::new
crates/platform-client/src/native_login.rs:424 <oteryn_platform_client::native_login::NativeLoginClient>::new::{closure#0}
crates/platform-client/src/native_login.rs:447 <oteryn_platform_client::native_login::NativeLoginClient>::with_pacing
crates/platform-client/src/native_login.rs:454 <oteryn_platform_client::native_login::NativeLoginClient>::with_release
crates/platform-client/src/native_login.rs:460 <oteryn_platform_client::native_login::NativeLoginClient>::offer_digest
crates/platform-client/src/native_login.rs:465 <oteryn_platform_client::native_login::NativeLoginClient>::login_request
crates/platform-client/src/native_login.rs:480 <oteryn_platform_client::native_login::NativeLoginClient>::recovery_request
crates/platform-client/src/native_login.rs:498 <oteryn_platform_client::native_login::NativeLoginClient>::authorization_url
crates/platform-client/src/native_login.rs:520 <oteryn_platform_client::native_login::NativeLoginClient>::exchange_code
crates/platform-client/src/native_login.rs:538 <oteryn_platform_client::native_login::NativeLoginClient>::issue_native_ticket
crates/platform-client/src/native_login.rs:550 <oteryn_platform_client::native_login::NativeLoginClient>::gateway_login
crates/platform-client/src/native_login.rs:662 <oteryn_platform_client::native_login::NativeLoginClient>::login_once
crates/platform-client/src/native_login.rs:675 <oteryn_platform_client::native_login::NativeLoginClient>::login_once::{closure#0}::{closure#0}
crates/platform-client/src/native_login.rs:683 <oteryn_platform_client::native_login::NativeLoginClient>::login_once::{closure#0}::{closure#2}
crates/platform-client/src/native_login.rs:732 oteryn_platform_client::native_login::read_bounded
crates/platform-client/src/native_login.rs:793 oteryn_platform_client::native_login::parse_login_success
crates/platform-client/src/native_login.rs:834 oteryn_platform_client::native_login::is_visible_ascii
crates/platform-client/src/native_login.rs:835 oteryn_platform_client::native_login::is_visible_ascii::{closure#0}
crates/platform-client/src/native_login.rs:839 oteryn_platform_client::native_login::is_host
crates/platform-client/src/native_login.rs:845 oteryn_platform_client::native_login::is_host::{closure#0}
crates/platform-client/src/native_login.rs:852 oteryn_platform_client::native_login::is_host::{closure#0}::{closure#0}
crates/platform-client/src/native_login.rs:857 oteryn_platform_client::native_login::is_jws_compact
crates/platform-client/src/native_login.rs:860 oteryn_platform_client::native_login::is_jws_compact::{closure#0}
crates/platform-client/src/native_login.rs:864 oteryn_platform_client::native_login::is_jws_compact::{closure#0}::{closure#0}
```

### `crates/platform-client/src/native_login/gateway_refusal.rs`

```text
crates/platform-client/src/native_login/gateway_refusal.rs:23 <oteryn_platform_client::native_login::gateway_refusal::PublicClass>::parse
crates/platform-client/src/native_login/gateway_refusal.rs:166 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::row
crates/platform-client/src/native_login/gateway_refusal.rs:167 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::row::{closure#0}
crates/platform-client/src/native_login/gateway_refusal.rs:174 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::row::{closure#1}
crates/platform-client/src/native_login/gateway_refusal.rs:179 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::wire_code
crates/platform-client/src/native_login/gateway_refusal.rs:184 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::http_status
crates/platform-client/src/native_login/gateway_refusal.rs:189 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::progression
crates/platform-client/src/native_login/gateway_refusal.rs:194 <oteryn_platform_client::native_login::gateway_refusal::GatewayErrorCode>::public_class
crates/platform-client/src/native_login/gateway_refusal.rs:230 oteryn_platform_client::native_login::gateway_refusal::required_nullable::<alloc::string::String, &mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:230 oteryn_platform_client::native_login::gateway_refusal::required_nullable::<u64, &mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:236 oteryn_platform_client::native_login::gateway_refusal::present_update::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:249 <oteryn_platform_client::native_login::gateway_refusal::GatewayRefusal>::code
crates/platform-client/src/native_login/gateway_refusal.rs:258 oteryn_platform_client::native_login::gateway_refusal::parse_login_error
crates/platform-client/src/native_login/gateway_refusal.rs:264 oteryn_platform_client::native_login::gateway_refusal::parse_login_error::{closure#0}
crates/platform-client/src/native_login/gateway_refusal.rs:269 oteryn_platform_client::native_login::gateway_refusal::parse_gateway_refusal
crates/platform-client/src/native_login/gateway_refusal.rs:282 oteryn_platform_client::native_login::gateway_refusal::parse_gateway_refusal::{closure#1}
crates/platform-client/src/native_login/gateway_refusal.rs:289 oteryn_platform_client::native_login::gateway_refusal::parse_gateway_refusal::{closure#2}
crates/platform-client/src/native_login/gateway_refusal.rs:290 oteryn_platform_client::native_login::gateway_refusal::parse_gateway_refusal::{closure#3}
crates/platform-client/src/native_login/gateway_refusal.rs:302 oteryn_platform_client::native_login::gateway_refusal::valid_update
crates/platform-client/src/native_login/gateway_refusal.rs:312 oteryn_platform_client::native_login::gateway_refusal::valid_update::{closure#0}
crates/platform-client/src/native_login/gateway_refusal.rs:315 oteryn_platform_client::native_login::gateway_refusal::valid_update::{closure#1}
crates/platform-client/src/native_login/gateway_refusal.rs:318 oteryn_platform_client::native_login::gateway_refusal::valid_update::{closure#2}
crates/platform-client/src/native_login/gateway_refusal.rs:319 oteryn_platform_client::native_login::gateway_refusal::valid_update::{closure#3}
crates/platform-client/src/native_login/gateway_refusal.rs:331 oteryn_platform_client::native_login::gateway_refusal::deserialize_object::<oteryn_platform_client::native_login::gateway_refusal::LoginErrorBody, &mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:331 oteryn_platform_client::native_login::gateway_refusal::deserialize_object::<oteryn_platform_client::native_login::gateway_refusal::LoginErrorDetail, &mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:331 oteryn_platform_client::native_login::gateway_refusal::deserialize_object::<oteryn_platform_client::native_login::gateway_refusal::UpdatePointer, &mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:339 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::LoginErrorBody> as serde_core::de::Visitor>::expecting
crates/platform-client/src/native_login/gateway_refusal.rs:339 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::LoginErrorDetail> as serde_core::de::Visitor>::expecting
crates/platform-client/src/native_login/gateway_refusal.rs:339 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::UpdatePointer> as serde_core::de::Visitor>::expecting
crates/platform-client/src/native_login/gateway_refusal.rs:343 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::LoginErrorBody> as serde_core::de::Visitor>::visit_map::<serde_json::de::MapAccess<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:343 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::LoginErrorDetail> as serde_core::de::Visitor>::visit_map::<serde_json::de::MapAccess<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:343 <oteryn_platform_client::native_login::gateway_refusal::deserialize_object::ObjectVisitor<oteryn_platform_client::native_login::gateway_refusal::UpdatePointer> as serde_core::de::Visitor>::visit_map::<serde_json::de::MapAccess<serde_json::read::SliceRead>>
crates/platform-client/src/native_login/gateway_refusal.rs:351 oteryn_platform_client::native_login::gateway_refusal::maintenance_delay
crates/platform-client/src/native_login/gateway_refusal.rs:352 oteryn_platform_client::native_login::gateway_refusal::maintenance_delay::{closure#0}
crates/platform-client/src/native_login/gateway_refusal.rs:353 oteryn_platform_client::native_login::gateway_refusal::maintenance_delay::{closure#0}::{closure#0}
crates/platform-client/src/native_login/gateway_refusal.rs:359 oteryn_platform_client::native_login::gateway_refusal::maintenance_delay::{closure#0}::{closure#1}
crates/platform-client/src/native_login/gateway_refusal.rs:366 oteryn_platform_client::native_login::gateway_refusal::maintenance_deadline
```

### `crates/protocol-oteryn/src/guild/codec.rs`

```text
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<&[u8]>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<(alloc::vec::Vec<u8>, alloc::vec::Vec<&[u8]>)>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<(alloc::vec::Vec<u8>, alloc::vec::Vec<&[u8]>)>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<(u64, &[u8])>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<[core::option::Option<oteryn_protocol_oteryn::guild::codec::Field>; 8]>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<[core::option::Option<oteryn_protocol_oteryn::guild::codec::Field>; 8]>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<[u8; 16]>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<alloc::string::String>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<alloc::string::String>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildIntent>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildIntent>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildIntentResult>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildIntentResult>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildMember>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildQuery>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildQuery>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildQueryResult>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildQueryResult>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildRosterCursor>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildSummary>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<oteryn_protocol_oteryn::guild::GuildSummary>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<u64>
crates/protocol-oteryn/src/guild/codec.rs:8 oteryn_protocol_oteryn::guild::codec::bad::<u8>
crates/protocol-oteryn/src/guild/codec.rs:48 oteryn_protocol_oteryn::guild::codec::optional_bytes
crates/protocol-oteryn/src/guild/codec.rs:62 oteryn_protocol_oteryn::guild::codec::rank
crates/protocol-oteryn/src/guild/codec.rs:69 oteryn_protocol_oteryn::guild::codec::text
crates/protocol-oteryn/src/guild/codec.rs:83 oteryn_protocol_oteryn::guild::codec::one
crates/protocol-oteryn/src/guild/codec.rs:95 oteryn_protocol_oteryn::guild::codec::checked::<oteryn_protocol_oteryn::guild::GuildIntent, oteryn_protocol_oteryn::guild::codec::decode_guild_intent>
crates/protocol-oteryn/src/guild/codec.rs:95 oteryn_protocol_oteryn::guild::codec::checked::<oteryn_protocol_oteryn::guild::GuildQuery, oteryn_protocol_oteryn::guild::codec::decode_guild_query>
crates/protocol-oteryn/src/guild/codec.rs:95 oteryn_protocol_oteryn::guild::codec::checked::<oteryn_protocol_oteryn::guild::GuildQueryResult, oteryn_protocol_oteryn::guild::codec::query_result::decode_guild_query_result>
crates/protocol-oteryn/src/guild/codec.rs:104 oteryn_protocol_oteryn::guild::codec::encode_guild_intent
crates/protocol-oteryn/src/guild/codec.rs:152 oteryn_protocol_oteryn::guild::codec::decode_guild_intent
crates/protocol-oteryn/src/guild/codec.rs:192 oteryn_protocol_oteryn::guild::codec::cursor
crates/protocol-oteryn/src/guild/codec.rs:199 oteryn_protocol_oteryn::guild::codec::read_cursor
crates/protocol-oteryn/src/guild/codec.rs:211 oteryn_protocol_oteryn::guild::codec::encode_guild_query
crates/protocol-oteryn/src/guild/codec.rs:228 oteryn_protocol_oteryn::guild::codec::decode_guild_query
crates/protocol-oteryn/src/guild/codec.rs:246 oteryn_protocol_oteryn::guild::codec::decode_guild_query::{closure#0}
```

### `crates/world-bundle/src/npc.rs`

```text
crates/world-bundle/src/npc.rs:51 <oteryn_world_bundle::npc::Placement>::order
crates/world-bundle/src/npc.rs:71 <oteryn_world_bundle::npc::Table>::placement_count
crates/world-bundle/src/npc.rs:72 <oteryn_world_bundle::npc::Table>::placement_count::{closure#0}
crates/world-bundle/src/npc.rs:76 oteryn_world_bundle::npc::check
crates/world-bundle/src/npc.rs:84 oteryn_world_bundle::npc::limit
crates/world-bundle/src/npc.rs:94 oteryn_world_bundle::npc::key_ok
crates/world-bundle/src/npc.rs:98 oteryn_world_bundle::npc::key_ok::{closure#0}
crates/world-bundle/src/npc.rs:102 oteryn_world_bundle::npc::validate
crates/world-bundle/src/npc.rs:108 oteryn_world_bundle::npc::validate::{closure#0}
crates/world-bundle/src/npc.rs:109 oteryn_world_bundle::npc::validate::{closure#1}
crates/world-bundle/src/npc.rs:128 oteryn_world_bundle::npc::validate::{closure#2}
crates/world-bundle/src/npc.rs:146 oteryn_world_bundle::npc::encode
crates/world-bundle/src/npc.rs:150 oteryn_world_bundle::npc::encode_with_floors
crates/world-bundle/src/npc.rs:166 oteryn_world_bundle::npc::direction
crates/world-bundle/src/npc.rs:178 oteryn_world_bundle::npc::decode
crates/world-bundle/src/npc.rs:182 oteryn_world_bundle::npc::decode_with_floors
crates/world-bundle/src/npc.rs:188 oteryn_world_bundle::npc::decode_with_floors::{closure#0}
crates/world-bundle/src/npc.rs:241 oteryn_world_bundle::npc::is_sha256_hex
crates/world-bundle/src/npc.rs:245 oteryn_world_bundle::npc::is_sha256_hex::{closure#0}
crates/world-bundle/src/npc.rs:252 oteryn_world_bundle::npc::catalogue_digest::<&str, &[u8]>
crates/world-bundle/src/npc.rs:252 oteryn_world_bundle::npc::catalogue_digest::<alloc::string::String, alloc::vec::Vec<u8>>
crates/world-bundle/src/npc.rs:255 oteryn_world_bundle::npc::catalogue_digest::<&str, &[u8]>::{closure#0}
crates/world-bundle/src/npc.rs:255 oteryn_world_bundle::npc::catalogue_digest::<&str, &[u8]>::{closure#0}
crates/world-bundle/src/npc.rs:255 oteryn_world_bundle::npc::catalogue_digest::<alloc::string::String, alloc::vec::Vec<u8>>::{closure#0}
crates/world-bundle/src/npc.rs:257 oteryn_world_bundle::npc::catalogue_digest::<&str, &[u8]>::{closure#1}
crates/world-bundle/src/npc.rs:257 oteryn_world_bundle::npc::catalogue_digest::<&str, &[u8]>::{closure#1}
crates/world-bundle/src/npc.rs:257 oteryn_world_bundle::npc::catalogue_digest::<alloc::string::String, alloc::vec::Vec<u8>>::{closure#1}
crates/world-bundle/src/npc.rs:271 oteryn_world_bundle::npc::catalogue_sha256
crates/world-bundle/src/npc.rs:271 oteryn_world_bundle::npc::catalogue_sha256
crates/world-bundle/src/npc.rs:279 oteryn_world_bundle::npc::collect
crates/world-bundle/src/npc.rs:279 oteryn_world_bundle::npc::collect
crates/world-bundle/src/npc.rs:293 oteryn_world_bundle::npc::collect::{closure#0}
crates/world-bundle/src/npc.rs:293 oteryn_world_bundle::npc::collect::{closure#0}
crates/world-bundle/src/npc.rs:296 oteryn_world_bundle::npc::collect::{closure#1}
crates/world-bundle/src/npc.rs:296 oteryn_world_bundle::npc::collect::{closure#1}
crates/world-bundle/src/npc.rs:299 oteryn_world_bundle::npc::collect::{closure#1}::{closure#0}
crates/world-bundle/src/npc.rs:299 oteryn_world_bundle::npc::collect::{closure#1}::{closure#0}
```

### `crates/world-bundle/src/sector.rs`

```text
crates/world-bundle/src/sector.rs:45 <oteryn_world_bundle::sector::Attrs>::with_legacy_default_item_count
crates/world-bundle/src/sector.rs:45 <oteryn_world_bundle::sector::Attrs>::with_legacy_default_item_count
crates/world-bundle/src/sector.rs:88 <oteryn_world_bundle::sector::Budget>::take
crates/world-bundle/src/sector.rs:88 <oteryn_world_bundle::sector::Budget>::take
crates/world-bundle/src/sector.rs:117 oteryn_world_bundle::sector::mask_of
crates/world-bundle/src/sector.rs:117 oteryn_world_bundle::sector::mask_of
crates/world-bundle/src/sector.rs:131 oteryn_world_bundle::sector::mask_of::{closure#0}
crates/world-bundle/src/sector.rs:131 oteryn_world_bundle::sector::mask_of::{closure#0}
crates/world-bundle/src/sector.rs:135 oteryn_world_bundle::sector::encode
crates/world-bundle/src/sector.rs:135 oteryn_world_bundle::sector::encode
crates/world-bundle/src/sector.rs:139 oteryn_world_bundle::sector::encode_with_floors
crates/world-bundle/src/sector.rs:139 oteryn_world_bundle::sector::encode_with_floors
crates/world-bundle/src/sector.rs:170 oteryn_world_bundle::sector::encode_with_floors::{closure#0}
crates/world-bundle/src/sector.rs:170 oteryn_world_bundle::sector::encode_with_floors::{closure#0}
crates/world-bundle/src/sector.rs:186 oteryn_world_bundle::sector::encode_with_floors::{closure#1}
crates/world-bundle/src/sector.rs:186 oteryn_world_bundle::sector::encode_with_floors::{closure#1}
crates/world-bundle/src/sector.rs:190 oteryn_world_bundle::sector::encode_with_floors::{closure#2}
crates/world-bundle/src/sector.rs:190 oteryn_world_bundle::sector::encode_with_floors::{closure#2}
crates/world-bundle/src/sector.rs:191 oteryn_world_bundle::sector::encode_with_floors::{closure#3}
crates/world-bundle/src/sector.rs:191 oteryn_world_bundle::sector::encode_with_floors::{closure#3}
crates/world-bundle/src/sector.rs:192 oteryn_world_bundle::sector::encode_with_floors::{closure#4}
crates/world-bundle/src/sector.rs:192 oteryn_world_bundle::sector::encode_with_floors::{closure#4}
crates/world-bundle/src/sector.rs:193 oteryn_world_bundle::sector::encode_with_floors::{closure#5}
crates/world-bundle/src/sector.rs:193 oteryn_world_bundle::sector::encode_with_floors::{closure#5}
crates/world-bundle/src/sector.rs:194 oteryn_world_bundle::sector::encode_with_floors::{closure#6}
crates/world-bundle/src/sector.rs:194 oteryn_world_bundle::sector::encode_with_floors::{closure#6}
crates/world-bundle/src/sector.rs:198 oteryn_world_bundle::sector::encode_with_floors::{closure#7}
crates/world-bundle/src/sector.rs:198 oteryn_world_bundle::sector::encode_with_floors::{closure#7}
crates/world-bundle/src/sector.rs:200 oteryn_world_bundle::sector::encode_with_floors::{closure#8}
crates/world-bundle/src/sector.rs:200 oteryn_world_bundle::sector::encode_with_floors::{closure#8}
crates/world-bundle/src/sector.rs:261 <oteryn_world_bundle::sector::Reader>::text::{closure#1}
crates/world-bundle/src/sector.rs:261 <oteryn_world_bundle::sector::Reader>::text::{closure#1}
crates/world-bundle/src/sector.rs:265 oteryn_world_bundle::sector::truncated
crates/world-bundle/src/sector.rs:271 oteryn_world_bundle::sector::decode
crates/world-bundle/src/sector.rs:271 oteryn_world_bundle::sector::decode
crates/world-bundle/src/sector.rs:280 oteryn_world_bundle::sector::decode_with_floors
crates/world-bundle/src/sector.rs:280 oteryn_world_bundle::sector::decode_with_floors
```

### `crates/foundation/src/lib.rs`

```text
crates/foundation/src/lib.rs:20 <oteryn_foundation::ProcessGeneration>::new
crates/foundation/src/lib.rs:25 <oteryn_foundation::ProcessGeneration>::get
crates/foundation/src/lib.rs:25 <oteryn_foundation::ProcessGeneration>::get
crates/foundation/src/lib.rs:31 <oteryn_foundation::ProcessGeneration as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:31 <oteryn_foundation::ProcessGeneration as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:43 <oteryn_foundation::ClientTaskGeneration>::new
crates/foundation/src/lib.rs:48 <oteryn_foundation::ClientTaskGeneration>::get
crates/foundation/src/lib.rs:48 <oteryn_foundation::ClientTaskGeneration>::get
crates/foundation/src/lib.rs:54 <oteryn_foundation::ClientTaskGeneration as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:54 <oteryn_foundation::ClientTaskGeneration as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:66 <oteryn_foundation::ClientSessionEpoch>::new
crates/foundation/src/lib.rs:71 <oteryn_foundation::ClientSessionEpoch>::get
crates/foundation/src/lib.rs:71 <oteryn_foundation::ClientSessionEpoch>::get
crates/foundation/src/lib.rs:77 <oteryn_foundation::ClientSessionEpoch as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:77 <oteryn_foundation::ClientSessionEpoch as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:90 <oteryn_foundation::BoundError as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:90 <oteryn_foundation::BoundError as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:105 <oteryn_foundation::BoundedText>::new::<&str>
crates/foundation/src/lib.rs:120 <oteryn_foundation::BoundedText>::as_str
crates/foundation/src/lib.rs:126 <oteryn_foundation::BoundedText as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:126 <oteryn_foundation::BoundedText as core::fmt::Display>::fmt
crates/foundation/src/lib.rs:137 <oteryn_foundation::CancellationToken as core::default::Default>::default
crates/foundation/src/lib.rs:137 <oteryn_foundation::CancellationToken as core::default::Default>::default
crates/foundation/src/lib.rs:154 <oteryn_foundation::CancellationToken>::is_cancelled
crates/foundation/src/lib.rs:158 <oteryn_foundation::CancellationToken>::cancelled
crates/foundation/src/lib.rs:158 <oteryn_foundation::CancellationToken>::cancelled::{closure#0}
crates/foundation/src/lib.rs:158 <oteryn_foundation::CancellationToken>::cancelled::{closure#0}
crates/foundation/src/lib.rs:177 oteryn_foundation::cancellable::<<oteryn_platform_client::PlatformClient>::fetch_json<oteryn_platform_contracts::DirectorySnapshot>::{closure#0}::{closure#1}>
crates/foundation/src/lib.rs:177 oteryn_foundation::cancellable::<_>
crates/foundation/src/lib.rs:180 oteryn_foundation::cancellable::<<oteryn_platform_client::PlatformClient>::fetch_json<oteryn_platform_contracts::DirectorySnapshot>::{closure#0}::{closure#1}>::{closure#0}
crates/foundation/src/lib.rs:180 oteryn_foundation::cancellable::<_>::{closure#0}
crates/foundation/src/lib.rs:182 oteryn_foundation::cancellable::<<oteryn_platform_client::PlatformClient>::fetch_json<oteryn_platform_contracts::DirectorySnapshot>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/foundation/src/lib.rs:182 oteryn_foundation::cancellable::<_>::{closure#0}::{closure#0}
crates/foundation/src/lib.rs:183 oteryn_foundation::cancellable::<<oteryn_platform_client::PlatformClient>::fetch_json<oteryn_platform_contracts::DirectorySnapshot>::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/foundation/src/lib.rs:183 oteryn_foundation::cancellable::<_>::{closure#0}::{closure#1}
```

### `crates/session/src/replacement_snapshot.rs`

```text
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<alloc::vec::Vec<oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry>>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::actor_spell::ActorVitals>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::attack::ActorCombatState>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::attack::ActorCombatState>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::container_tree::ContainerViews>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::container_tree::ContainerViews>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::item_view::CharacterInventory>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::item_view::OpenContainer>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::item_view::OpenContainer>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_session::GatedSnapshot>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_session::events::ActorCooldownUpdate>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_session::events::ActorCooldownUpdate>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_session::outcomes::ChatLog>
crates/session/src/replacement_snapshot.rs:85 oteryn_session::replacement_snapshot::applied::<oteryn_session::outcomes::ChatLog>
crates/session/src/replacement_snapshot.rs:99 oteryn_session::replacement_snapshot::replacement_events
crates/session/src/replacement_snapshot.rs:118 oteryn_session::replacement_snapshot::replacement_events::{closure#0}
crates/session/src/replacement_snapshot.rs:119 oteryn_session::replacement_snapshot::replacement_events::{closure#1}
crates/session/src/replacement_snapshot.rs:134 oteryn_session::replacement_snapshot::replacement_events::{closure#2}
crates/session/src/replacement_snapshot.rs:134 oteryn_session::replacement_snapshot::replacement_events::{closure#2}
crates/session/src/replacement_snapshot.rs:142 oteryn_session::replacement_snapshot::replacement_events::{closure#3}
crates/session/src/replacement_snapshot.rs:143 oteryn_session::replacement_snapshot::replacement_events::{closure#4}
crates/session/src/replacement_snapshot.rs:151 oteryn_session::replacement_snapshot::replacement_events::{closure#5}
crates/session/src/replacement_snapshot.rs:159 oteryn_session::replacement_snapshot::replacement_events::{closure#6}
crates/session/src/replacement_snapshot.rs:167 oteryn_session::replacement_snapshot::replacement_events::{closure#7}
crates/session/src/replacement_snapshot.rs:167 oteryn_session::replacement_snapshot::replacement_events::{closure#7}
crates/session/src/replacement_snapshot.rs:170 oteryn_session::replacement_snapshot::replacement_events::{closure#8}
crates/session/src/replacement_snapshot.rs:170 oteryn_session::replacement_snapshot::replacement_events::{closure#8}
crates/session/src/replacement_snapshot.rs:178 oteryn_session::replacement_snapshot::replacement_events::{closure#9}
crates/session/src/replacement_snapshot.rs:186 oteryn_session::replacement_snapshot::replacement_events::{closure#10}
crates/session/src/replacement_snapshot.rs:194 oteryn_session::replacement_snapshot::replacement_events::{closure#11}
crates/session/src/replacement_snapshot.rs:194 oteryn_session::replacement_snapshot::replacement_events::{closure#11}
crates/session/src/replacement_snapshot.rs:202 oteryn_session::replacement_snapshot::replacement_events::{closure#12}
crates/session/src/replacement_snapshot.rs:202 oteryn_session::replacement_snapshot::replacement_events::{closure#12}
```

### `crates/session/src/snapshot_state.rs`

```text
crates/session/src/snapshot_state.rs:33 <oteryn_session::snapshot_state::SnapshotState>::decode
crates/session/src/snapshot_state.rs:217 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}
crates/session/src/snapshot_state.rs:217 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}
crates/session/src/snapshot_state.rs:221 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}::{closure#0}
crates/session/src/snapshot_state.rs:221 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}::{closure#0}
crates/session/src/snapshot_state.rs:222 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}::{closure#1}
crates/session/src/snapshot_state.rs:222 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#0}::{closure#1}
crates/session/src/snapshot_state.rs:234 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}
crates/session/src/snapshot_state.rs:234 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}
crates/session/src/snapshot_state.rs:238 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}::{closure#0}
crates/session/src/snapshot_state.rs:238 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}::{closure#0}
crates/session/src/snapshot_state.rs:239 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}::{closure#1}
crates/session/src/snapshot_state.rs:239 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#1}::{closure#1}
crates/session/src/snapshot_state.rs:281 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#3}
crates/session/src/snapshot_state.rs:281 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#3}
crates/session/src/snapshot_state.rs:282 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#4}
crates/session/src/snapshot_state.rs:282 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#4}
crates/session/src/snapshot_state.rs:288 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#5}
crates/session/src/snapshot_state.rs:292 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#6}
crates/session/src/snapshot_state.rs:307 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#7}
crates/session/src/snapshot_state.rs:312 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#8}
crates/session/src/snapshot_state.rs:317 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#9}
crates/session/src/snapshot_state.rs:317 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#9}
crates/session/src/snapshot_state.rs:320 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#9}::{closure#0}
crates/session/src/snapshot_state.rs:320 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#9}::{closure#0}
crates/session/src/snapshot_state.rs:354 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#11}
crates/session/src/snapshot_state.rs:369 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#12}
crates/session/src/snapshot_state.rs:386 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#13}
crates/session/src/snapshot_state.rs:390 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#14}
crates/session/src/snapshot_state.rs:402 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#15}
crates/session/src/snapshot_state.rs:407 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#16}
crates/session/src/snapshot_state.rs:410 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#17}
crates/session/src/snapshot_state.rs:420 <oteryn_session::snapshot_state::SnapshotState>::decode::{closure#18}
```

### `crates/platform-client/src/native_login/bazaar.rs`

```text
crates/platform-client/src/native_login/bazaar.rs:14 <oteryn_platform_client::native_login::bazaar::AuctionView>::query
crates/platform-client/src/native_login/bazaar.rs:75 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/bazaar.rs:83 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:83 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:84 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#1}
crates/platform-client/src/native_login/bazaar.rs:84 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#1}
crates/platform-client/src/native_login/bazaar.rs:85 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#2}
crates/platform-client/src/native_login/bazaar.rs:86 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#3}
crates/platform-client/src/native_login/bazaar.rs:86 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#3}
crates/platform-client/src/native_login/bazaar.rs:87 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#4}
crates/platform-client/src/native_login/bazaar.rs:88 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#5}
crates/platform-client/src/native_login/bazaar.rs:88 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#5}
crates/platform-client/src/native_login/bazaar.rs:103 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#6}
crates/platform-client/src/native_login/bazaar.rs:103 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#6}
crates/platform-client/src/native_login/bazaar.rs:107 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#7}
crates/platform-client/src/native_login/bazaar.rs:107 <oteryn_platform_client::native_login::bazaar::BazaarPage as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#7}
crates/platform-client/src/native_login/bazaar.rs:130 <oteryn_platform_client::native_login::bazaar::BazaarCommand>::valid
crates/platform-client/src/native_login/bazaar.rs:178 <oteryn_platform_client::native_login::bazaar::OperationReceipt as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/bazaar.rs:185 <oteryn_platform_client::native_login::bazaar::OperationReceipt as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:205 <oteryn_platform_client::native_login::bazaar::TransferQuote as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/bazaar.rs:205 <oteryn_platform_client::native_login::bazaar::TransferQuote as oteryn_platform_client::native_login::account_services::WireReply>::valid
crates/platform-client/src/native_login/bazaar.rs:213 <oteryn_platform_client::native_login::bazaar::TransferQuote as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:213 <oteryn_platform_client::native_login::bazaar::TransferQuote as oteryn_platform_client::native_login::account_services::WireReply>::valid::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:218 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_page
crates/platform-client/src/native_login/bazaar.rs:225 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_page::{closure#0}::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:246 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_command
crates/platform-client/src/native_login/bazaar.rs:276 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_status
crates/platform-client/src/native_login/bazaar.rs:276 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_status
crates/platform-client/src/native_login/bazaar.rs:281 <oteryn_platform_client::native_login::NativeLoginClient>::bazaar_status::{closure#0}
crates/platform-client/src/native_login/bazaar.rs:299 <oteryn_platform_client::native_login::NativeLoginClient>::transfer_quote
crates/platform-client/src/native_login/bazaar.rs:299 <oteryn_platform_client::native_login::NativeLoginClient>::transfer_quote
crates/platform-client/src/native_login/bazaar.rs:305 <oteryn_platform_client::native_login::NativeLoginClient>::transfer_quote::{closure#0}
```

### `crates/protocol-oteryn/src/house_podium.rs`

```text
crates/protocol-oteryn/src/house_podium.rs:30 <oteryn_protocol_oteryn::house_podium::RenownAppearance>::valid_for
crates/protocol-oteryn/src/house_podium.rs:30 <oteryn_protocol_oteryn::house_podium::RenownAppearance>::valid_for
```

## Failed tests

- `tests::postgres::adm_g18_migrations::postgres_adm_g18_migrations_through_signed_agent_caller` — No panic line was recorded. The test returned `Error: "AdmTargetUnavailable"`.

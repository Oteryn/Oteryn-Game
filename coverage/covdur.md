# Gameplay durability test coverage

- Base SHA on `staging` — `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4`
- PostgreSQL — **on** (18.6), with the retained test cluster and exported admin URL.
- Tools — Rust 1.100.0 and cargo-llvm-cov 0.9.4. The Cloud environment supplied Rust 1.100.0 and the checkout pins 1.100.1.
- Coverage run wall time — 0h 12m 39s with 4 build jobs and 4 test threads
- Total line coverage — **35.24%** (83,830/237,874)
- Total function coverage — **35.19%** (7,552/21,463)

Coverage uses the LCOV records for Rust source files in the nine scoped packages. The source filter excludes `tests/`, `tests.rs`, `*_tests.rs`, `test_support`, `lifted_tests`, `postgres_tests`, and `authority_cases`. This file-level filter retains inline tests in included files. Coverage percentages use LCOV file summaries (LH/LF and FNH/FNF). Uncovered counts and the function list use zero-count FNDA symbols, which can include separate instantiations of the same function.

## Coverage by package

| Package | Line coverage | Function coverage | Covered / total functions |
| --- | ---: | ---: | ---: |
| `oteryn-gameplay-durability` | 30.58% | 30.06% | 5,782 / 19,233 |
| `oteryn-gameplay-characters` | 97.33% | 98.51% | 66 / 67 |
| `oteryn-gameplay-housing` | 96.29% | 95.12% | 78 / 82 |
| `oteryn-gameplay-economy` | 91.15% | 90.35% | 103 / 114 |
| `oteryn-gameplay-items` | 84.38% | 83.93% | 606 / 722 |
| `oteryn-gameplay-character-recovery-fence` | 93.01% | 97.67% | 42 / 43 |
| `oteryn-gameplay-admission-evidence` | 66.04% | 86.21% | 25 / 29 |
| `oteryn-gameplay-native-admission-source` | 71.08% | 72.78% | 813 / 1,117 |
| `oteryn-gameplay-node-files` | 43.31% | 66.07% | 37 / 56 |

## Coverage by source file

| File | Line coverage | Uncovered function symbols |
| --- | ---: | ---: |
| `crates/gameplay/durability/src/durability/db.rs` | 78.85% | 714 |
| `crates/gameplay/durability/src/durability/spell_item_transaction.rs` | 39.51% | 537 |
| `crates/gameplay/durability/src/durability/creature_source_items.rs` | 6.05% | 499 |
| `crates/gameplay/durability/src/durability/character_equipment.rs` | 7.18% | 358 |
| `crates/gameplay/durability/src/durability/quest_state/writer.rs` | 48.56% | 357 |
| `crates/gameplay/durability/src/durability/item_loop_move.rs` | 52.17% | 350 |
| `crates/gameplay/durability/src/durability/bank.rs` | 14.92% | 316 |
| `crates/gameplay/durability/src/durability/highscore_snapshot.rs` | 21.46% | 292 |
| `crates/gameplay/durability/src/durability/world_party.rs` | 0.00% | 256 |
| `crates/gameplay/durability/src/durability/character_authority.rs` | 46.24% | 210 |
| `crates/gameplay/durability/src/durability/item_transfer.rs` | 61.94% | 201 |
| `crates/gameplay/durability/src/durability/character_familiar.rs` | 27.41% | 197 |
| `crates/gameplay/durability/src/durability/character_forge_dust.rs` | 0.00% | 180 |
| `crates/gameplay/durability/src/durability/character_proficiency_modification.rs` | 0.00% | 180 |
| `crates/gameplay/durability/src/durability/runtime_scope_assignment.rs` | 84.82% | 180 |
| `crates/gameplay/native-admission-source/src/public_projections.rs` | 83.22% | 180 |
| `crates/gameplay/durability/src/durability/npc_trade.rs` | 25.82% | 179 |
| `crates/gameplay/durability/src/durability/character_wheel.rs` | 19.09% | 171 |
| `crates/gameplay/durability/src/durability/house_scope_handoff.rs` | 10.19% | 164 |
| `crates/gameplay/durability/src/durability/item_mint.rs` | 82.99% | 161 |
| `crates/gameplay/durability/src/durability/public_projections.rs` | 11.87% | 159 |
| `crates/gameplay/durability/src/durability/admission_journal.rs` | 73.98% | 157 |
| `crates/gameplay/durability/src/durability/creature_source_items/primal_pod.rs` | 0.00% | 154 |
| `crates/gameplay/durability/src/durability/reward_claim_mint.rs` | 44.79% | 145 |
| `crates/gameplay/native-admission-source/src/character_commands.rs` | 72.04% | 145 |
| `crates/gameplay/durability/src/durability/admission_authority_guards.rs` | 84.21% | 144 |
| `crates/gameplay/durability/src/durability/account_achievement.rs` | 2.75% | 142 |
| `crates/gameplay/durability/src/durability/db/foreground.rs` | 91.17% | 141 |
| `crates/gameplay/durability/src/durability/coin_exchange.rs` | 0.00% | 137 |
| `crates/gameplay/durability/src/durability/item_craft.rs` | 0.92% | 132 |
| `crates/gameplay/durability/src/durability/consume_transform.rs` | 0.00% | 130 |
| `crates/gameplay/durability/src/durability/world_event/bank_robbery.rs` | 0.00% | 130 |
| `crates/gameplay/native-admission-source/src/character_services_v2.rs` | 92.33% | 129 |
| `crates/gameplay/durability/src/durability/quest_world_callback.rs` | 23.42% | 128 |
| `crates/gameplay/durability/src/durability/spell_owner_commit.rs` | 60.10% | 125 |
| `crates/gameplay/durability/src/durability/character_progression.rs` | 66.49% | 118 |
| `crates/gameplay/durability/src/durability/item_quick_loot.rs` | 2.38% | 118 |
| `crates/gameplay/native-admission-source/src/http1_mtls.rs` | 71.29% | 117 |
| `crates/gameplay/durability/src/durability/character_title.rs` | 20.82% | 116 |
| `crates/gameplay/durability/src/durability/coin_market.rs` | 18.73% | 116 |
| `crates/gameplay/durability/src/durability/consume_transform_house.rs` | 0.00% | 116 |
| `crates/gameplay/durability/src/durability/platform_streams/enforcement_wire.rs` | 0.00% | 116 |
| `crates/gameplay/durability/src/durability/store/cosmetic_tokens.rs` | 0.00% | 116 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/delivery.rs` | 0.00% | 116 |
| `crates/gameplay/durability/src/durability/character_stash.rs` | 1.34% | 113 |
| `crates/gameplay/durability/src/durability/map_item_mint.rs` | 73.50% | 113 |
| `crates/gameplay/durability/src/durability/item_timed_state.rs` | 7.98% | 109 |
| `crates/gameplay/durability/src/durability/market/settlement.rs` | 18.03% | 108 |
| `crates/gameplay/durability/src/durability/world_event.rs` | 0.00% | 108 |
| `crates/gameplay/durability/src/durability/charm_state.rs` | 33.20% | 106 |
| `crates/gameplay/durability/src/durability/store/purchase.rs` | 34.90% | 105 |
| `crates/gameplay/durability/src/durability/item_fee_burn.rs` | 28.88% | 103 |
| `crates/gameplay/durability/src/durability/quest_state/storage.rs` | 58.38% | 103 |
| `crates/gameplay/durability/src/durability/character_command/account_deletion/publish.rs` | 0.00% | 102 |
| `crates/gameplay/durability/src/durability/character_proficiency.rs` | 54.62% | 101 |
| `crates/gameplay/durability/src/durability/native_admission_source.rs` | 53.43% | 101 |
| `crates/gameplay/durability/src/durability/character_death.rs` | 94.32% | 100 |
| `crates/gameplay/durability/src/durability/tibiadrome.rs` | 12.47% | 100 |
| `crates/gameplay/durability/src/durability/premium_fence.rs` | 17.07% | 99 |
| `crates/gameplay/durability/src/durability/activity_handoff/boss_room.rs` | 12.48% | 98 |
| `crates/gameplay/durability/src/durability/house_interior.rs` | 16.69% | 98 |
| `crates/gameplay/durability/src/durability/item_loop_move/house.rs` | 0.00% | 98 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer.rs` | 36.96% | 96 |
| `crates/gameplay/durability/src/durability/house_podium.rs` | 0.00% | 96 |
| `crates/gameplay/durability/src/durability/platform_streams/enforcement.rs` | 0.00% | 96 |
| `crates/gameplay/durability/src/durability/platform_streams/profile_b_store.rs` | 0.00% | 96 |
| `crates/gameplay/durability/src/durability/store/outbox.rs` | 19.77% | 96 |
| `crates/gameplay/durability/src/durability/quest_state.rs` | 45.38% | 95 |
| `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs` | 37.48% | 94 |
| `crates/gameplay/durability/src/durability/character_services.rs` | 0.69% | 94 |
| `crates/gameplay/durability/src/durability/native_world_read.rs` | 0.00% | 94 |
| `crates/gameplay/durability/src/durability/quest_state/collect_outcome.rs` | 4.28% | 94 |
| `crates/gameplay/durability/src/durability/bazaar/characters.rs` | 23.15% | 93 |
| `crates/gameplay/durability/src/durability/core_modules.rs` | 87.70% | 91 |
| `crates/gameplay/durability/src/durability/item_craft/soulpit.rs` | 23.64% | 90 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest.rs` | 0.58% | 89 |
| `crates/gameplay/durability/src/durability/item_use/carried_inventory.rs` | 27.27% | 88 |
| `crates/gameplay/durability/src/durability/item_imbuement.rs` | 1.40% | 87 |
| `crates/gameplay/durability/src/durability/character_appearance.rs` | 2.37% | 86 |
| `crates/gameplay/durability/src/durability/quest_state/grizzly.rs` | 8.10% | 86 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_blood.rs` | 1.93% | 85 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/native.rs` | 30.48% | 85 |
| `crates/gameplay/durability/src/durability/cake_event.rs` | 0.00% | 84 |
| `crates/gameplay/durability/src/durability/depot_search_retrieve.rs` | 0.00% | 84 |
| `crates/gameplay/durability/src/durability/item_use.rs` | 9.79% | 84 |
| `crates/gameplay/durability/src/durability/task_board/state.rs` | 0.00% | 84 |
| `crates/gameplay/durability/src/durability/character_inbox/reward_claim/mint.rs` | 63.11% | 82 |
| `crates/gameplay/durability/src/durability/journal/delivery.rs` | 0.00% | 82 |
| `crates/gameplay/durability/src/durability/team_finder.rs` | 16.90% | 82 |
| `crates/gameplay/durability/src/durability/bestiary_progress.rs` | 30.32% | 81 |
| `crates/gameplay/durability/src/durability/consume_transform_ground.rs` | 8.71% | 81 |
| `crates/gameplay/durability/src/durability/creature_source_items/rotten_footprint.rs` | 11.65% | 81 |
| `crates/gameplay/durability/src/durability/pvp_state.rs` | 10.57% | 81 |
| `crates/gameplay/durability/src/durability/prey/command.rs` | 0.00% | 80 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program.rs` | 56.43% | 80 |
| `crates/gameplay/durability/src/durability/raid_runner.rs` | 0.00% | 80 |
| `crates/gameplay/native-admission-source/src/bazaar/mod.rs` | 97.17% | 80 |
| `crates/gameplay/native-admission-source/src/scope_assignment.rs` | 0.00% | 80 |
| `crates/gameplay/durability/src/durability/cast_privacy.rs` | 0.00% | 78 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/world_writers.rs` | 0.00% | 78 |
| `crates/gameplay/durability/src/durability/house_spell_acl.rs` | 0.00% | 78 |
| `crates/gameplay/durability/src/durability/container_sort.rs` | 11.65% | 77 |
| `crates/gameplay/native-admission-source/src/store.rs` | 77.61% | 77 |
| `crates/gameplay/durability/src/durability/character_command/retained_receipts.rs` | 0.00% | 76 |
| `crates/gameplay/durability/src/durability/item_use/fluid.rs` | 0.00% | 76 |
| `crates/gameplay/durability/src/durability/player_trade.rs` | 9.06% | 75 |
| `crates/gameplay/durability/src/durability/creature_source_items/rotten_portal.rs` | 0.00% | 74 |
| `crates/gameplay/durability/src/durability/creature_source_items/scoped_global.rs` | 16.54% | 74 |
| `crates/gameplay/durability/src/durability/loop_training.rs` | 10.60% | 74 |
| `crates/gameplay/durability/src/durability/staff.rs` | 0.00% | 74 |
| `crates/gameplay/durability/src/durability/item_use/soul_war_source.rs` | 57.22% | 73 |
| `crates/gameplay/durability/src/durability/bazaar/gold.rs` | 2.64% | 72 |
| `crates/gameplay/durability/src/durability/character_command/account_deletion/state.rs` | 0.00% | 72 |
| `crates/gameplay/durability/src/durability/consume_transform_house/decorations.rs` | 0.00% | 72 |
| `crates/gameplay/durability/src/durability/fresh_admission_composition.rs` | 82.10% | 72 |
| `crates/gameplay/durability/src/durability/item_text.rs` | 67.92% | 71 |
| `crates/gameplay/durability/src/durability/item_forge_live/storage.rs` | 0.00% | 70 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_blood/current.rs` | 0.00% | 70 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_flame.rs` | 2.08% | 70 |
| `crates/gameplay/durability/src/durability/guild/journal.rs` | 0.00% | 68 |
| `crates/gameplay/durability/src/durability/character_stance.rs` | 33.52% | 67 |
| `crates/gameplay/durability/src/durability/house_disposition.rs` | 0.00% | 66 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war_source/step/standing_read.rs` | 0.00% | 66 |
| `crates/gameplay/durability/src/adm_g18_migrations.rs` | 38.87% | 65 |
| `crates/gameplay/durability/src/durability/chat_public.rs` | 8.98% | 65 |
| `crates/gameplay/durability/src/durability/fresh_admission/reconnect_reconciliation.rs` | 0.00% | 64 |
| `crates/gameplay/durability/src/durability/item_forge_live/actions.rs` | 3.33% | 64 |
| `crates/gameplay/durability/src/durability/item_use/gourmet.rs` | 35.14% | 64 |
| `crates/gameplay/durability/src/durability/pvp_live.rs` | 31.23% | 64 |
| `crates/gameplay/durability/src/durability/character_atelier.rs` | 18.16% | 63 |
| `crates/gameplay/durability/src/durability/character_death/forecast.rs` | 25.35% | 63 |
| `crates/gameplay/durability/src/durability/admission_journal/party_target_binding.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/bosstiary/slots.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/creature_source_items/spite_global.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/house_furniture_destroy.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/item_decay_retire.rs` | 76.51% | 62 |
| `crates/gameplay/durability/src/durability/item_forge_live.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/platform_streams/profile_b_wire.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/quest_state/grizzly_boss.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters.rs` | 0.00% | 62 |
| `crates/gameplay/durability/src/durability/arena_match.rs` | 61.28% | 61 |
| `crates/gameplay/durability/src/durability/npc_trade/hireling.rs` | 11.55% | 61 |
| `crates/gameplay/durability/src/durability/npc_trade_audit.rs` | 95.51% | 61 |
| `crates/gameplay/durability/src/durability/platform_streams.rs` | 19.63% | 61 |
| `crates/gameplay/durability/src/durability/activity_handoff.rs` | 39.86% | 60 |
| `crates/gameplay/durability/src/durability/activity_handoff/transfer_recovery.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/boss_encounter/reward_chest/settlement.rs` | 31.66% | 60 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/progression_writers.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/creature_source_items/source_step/creature.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/imbuement.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/item_craft/skinning.rs` | 15.62% | 60 |
| `crates/gameplay/durability/src/durability/item_mint/source_death.rs` | 18.00% | 60 |
| `crates/gameplay/durability/src/durability/market.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/party_kill_xp.rs` | 19.45% | 60 |
| `crates/gameplay/durability/src/durability/quest_state/kill_objectives.rs` | 0.00% | 60 |
| `crates/gameplay/durability/src/durability/soulpit.rs` | 4.57% | 60 |
| `crates/gameplay/native-admission-source/src/runtime_status.rs` | 18.77% | 60 |
| `crates/gameplay/durability/src/durability/item_decay_retire/retirement_workflow.rs` | 72.59% | 59 |
| `crates/gameplay/items/src/novelty_items.rs` | 80.71% | 59 |
| `crates/gameplay/durability/src/admin_effects.rs` | 0.00% | 58 |
| `crates/gameplay/durability/src/durability/admin_value/stats/correction.rs` | 0.00% | 58 |
| `crates/gameplay/durability/src/durability/fresh_admission/house_lifecycle.rs` | 0.00% | 58 |
| `crates/gameplay/durability/src/durability/spell_item_temporal.rs` | 54.88% | 57 |
| `crates/gameplay/durability/src/durability/fresh_admission/lifecycle.rs` | 15.53% | 56 |
| `crates/gameplay/durability/src/durability/house_transfer/recovery.rs` | 0.00% | 56 |
| `crates/gameplay/durability/src/durability/item_craft/enchanting.rs` | 0.00% | 56 |
| `crates/gameplay/durability/src/durability/item_forge_live/inventory.rs` | 0.00% | 56 |
| `crates/gameplay/durability/src/durability/journal/scheduling.rs` | 0.00% | 56 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war_source/step.rs` | 69.06% | 56 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward/store.rs` | 0.00% | 56 |
| `crates/gameplay/durability/src/durability/db/holder_queue.rs` | 94.35% | 55 |
| `crates/gameplay/durability/src/durability/npc_marriage.rs` | 55.08% | 55 |
| `crates/gameplay/native-admission-source/src/journal/progress.rs` | 89.55% | 55 |
| `crates/gameplay/durability/src/durability/activity_handoff/returning.rs` | 0.00% | 54 |
| `crates/gameplay/durability/src/durability/bazaar/items.rs` | 5.52% | 54 |
| `crates/gameplay/durability/src/durability/fresh_admission/reconnect_proof_store.rs` | 0.00% | 54 |
| `crates/gameplay/durability/src/durability/item_timed_runtime.rs` | 0.00% | 54 |
| `crates/gameplay/durability/src/durability/spell_familiar_group.rs` | 6.64% | 54 |
| `crates/gameplay/durability/src/durability/world_event/changes.rs` | 0.00% | 54 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/season.rs` | 0.00% | 54 |
| `crates/gameplay/durability/src/durability/character_command.rs` | 27.79% | 53 |
| `crates/gameplay/durability/src/durability/character_inbox/reward_claim.rs` | 68.04% | 53 |
| `crates/gameplay/durability/src/durability/spell_privacy.rs` | 52.01% | 53 |
| `crates/gameplay/native-admission-source/src/account_characters.rs` | 82.37% | 53 |
| `crates/gameplay/durability/src/durability/creature_source_items/cloak_blood_step.rs` | 0.00% | 52 |
| `crates/gameplay/durability/src/durability/house_sale.rs` | 0.00% | 52 |
| `crates/gameplay/durability/src/durability/private_channel/reads.rs` | 0.00% | 52 |
| `crates/gameplay/durability/src/durability/staff/executor.rs` | 0.00% | 52 |
| `crates/gameplay/durability/src/durability/staff/trust.rs` | 8.91% | 52 |
| `crates/gameplay/durability/src/durability/terrain_tool.rs` | 0.00% | 52 |
| `crates/gameplay/items/src/item_cosmetics.rs` | 80.76% | 52 |
| `crates/gameplay/durability/src/durability/character_death/public_cause.rs` | 63.51% | 51 |
| `crates/gameplay/durability/src/durability/guild_war.rs` | 5.92% | 51 |
| `crates/gameplay/durability/src/durability/player_death_items.rs` | 12.47% | 51 |
| `crates/gameplay/durability/src/durability/recovery_evidence_composition.rs` | 5.70% | 51 |
| `crates/gameplay/durability/src/durability/creature_source_items/w01_death.rs` | 0.00% | 50 |
| `crates/gameplay/durability/src/durability/fresh_admission/commit.rs` | 64.19% | 50 |
| `crates/gameplay/durability/src/durability/house_ownership/premium.rs` | 0.00% | 50 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/direct_companion.rs` | 0.00% | 50 |
| `crates/gameplay/durability/src/durability/world_party/ingress.rs` | 0.00% | 50 |
| `crates/gameplay/durability/src/durability/exercise_training.rs` | 12.07% | 49 |
| `crates/gameplay/durability/src/durability/store/prey_purchase.rs` | 12.14% | 49 |
| `crates/gameplay/durability/src/durability/store/storage.rs` | 69.48% | 49 |
| `crates/gameplay/durability/src/durability/world_event_outcomes.rs` | 0.00% | 49 |
| `crates/gameplay/durability/src/durability/activity_handoff/boss_room/source_prefix.rs` | 0.00% | 48 |
| `crates/gameplay/durability/src/durability/arena_match/projection.rs` | 48.34% | 48 |
| `crates/gameplay/durability/src/durability/character_cyclopedia/storage.rs` | 0.00% | 48 |
| `crates/gameplay/durability/src/durability/creature_source_items/source_step.rs` | 0.00% | 48 |
| `crates/gameplay/durability/src/durability/private_channel.rs` | 0.00% | 48 |
| `crates/gameplay/durability/src/durability/staff/tools/live.rs` | 0.00% | 48 |
| `crates/gameplay/durability/src/durability/starter_grant.rs` | 0.00% | 48 |
| `crates/gameplay/native-admission-source/src/public_projections/v2.rs` | 90.84% | 48 |
| `crates/gameplay/durability/src/durability/boss_encounter.rs` | 92.46% | 47 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/outcomes.rs` | 22.22% | 47 |
| `crates/gameplay/durability/src/durability/vip.rs` | 5.83% | 47 |
| `crates/gameplay/durability/src/durability/character_build/persistence.rs` | 50.14% | 46 |
| `crates/gameplay/durability/src/durability/cyclopedia_character.rs` | 1.20% | 46 |
| `crates/gameplay/durability/src/durability/mail.rs` | 3.77% | 46 |
| `crates/gameplay/durability/src/durability/market/book.rs` | 0.00% | 46 |
| `crates/gameplay/durability/src/durability/spell_parameter_result.rs` | 0.00% | 46 |
| `crates/gameplay/durability/src/durability/tutorial_viola.rs` | 0.00% | 46 |
| `crates/gameplay/durability/src/adm_g18_cutover.rs` | 28.44% | 45 |
| `crates/gameplay/durability/src/durability/character_last_position/house.rs` | 42.69% | 45 |
| `crates/gameplay/durability/src/durability/activity_handoff/departed_runtime.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/character_appearance/current_appearance.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/character_atelier/actions.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/character_equipment/activity_read.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/character_hazard/primal.rs` | 34.56% | 44 |
| `crates/gameplay/durability/src/durability/item_mint_audit.rs` | 98.82% | 44 |
| `crates/gameplay/durability/src/durability/item_use/concoction.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/npc_travel/paid.rs` | 0.00% | 44 |
| `crates/gameplay/durability/src/durability/quest_state/native_kills.rs` | 13.44% | 44 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_area/source.rs` | 0.00% | 44 |
| `crates/gameplay/native-admission-source/src/journal/publisher.rs` | 54.69% | 44 |
| `crates/gameplay/durability/src/durability/bazaar/publication.rs` | 31.88% | 43 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/contents.rs` | 34.96% | 43 |
| `crates/gameplay/durability/src/durability/character_services_projection.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/guild/resign.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/guild_bank.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/item_rotate.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/monk_state.rs` | 13.99% | 42 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_flame/phase.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/source_creature_names.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/store/character_services.rs` | 0.00% | 42 |
| `crates/gameplay/durability/src/durability/account_characters_projection.rs` | 8.70% | 41 |
| `crates/gameplay/durability/src/durability/activity_handoff/entry.rs` | 76.14% | 41 |
| `crates/gameplay/native-admission-source/src/bazaar/transport.rs` | 79.02% | 41 |
| `crates/gameplay/native-admission-source/src/character_services_consumer.rs` | 96.08% | 41 |
| `crates/gameplay/durability/src/durability/character_proficiency/read.rs` | 70.53% | 40 |
| `crates/gameplay/durability/src/durability/house_management.rs` | 0.00% | 40 |
| `crates/gameplay/durability/src/durability/item_loop_move/elemental_summons.rs` | 0.00% | 40 |
| `crates/gameplay/durability/src/durability/item_use/mount_taming.rs` | 0.00% | 40 |
| `crates/gameplay/durability/src/durability/spell_character_lookup.rs` | 56.72% | 40 |
| `crates/gameplay/items/src/loot_plan.rs` | 97.21% | 40 |
| `crates/gameplay/durability/src/durability/depot_search.rs` | 28.12% | 39 |
| `crates/gameplay/durability/src/durability/item_fee_burn/atelier.rs` | 39.94% | 39 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit.rs` | 99.62% | 39 |
| `crates/gameplay/durability/src/durability/player_trade/snapshot.rs` | 7.42% | 39 |
| `crates/gameplay/durability/src/durability/activity_handoff/retirement.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/admin_value.rs` | 10.64% | 38 |
| `crates/gameplay/durability/src/durability/bazaar/mod.rs` | 18.73% | 38 |
| `crates/gameplay/durability/src/durability/boss_encounter/cooldown_list.rs` | 47.27% | 38 |
| `crates/gameplay/durability/src/durability/boss_encounter/court_warlock.rs` | 5.15% | 38 |
| `crates/gameplay/durability/src/durability/character_death/commit.rs` | 83.92% | 38 |
| `crates/gameplay/durability/src/durability/character_equipment/house_read.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/character_services/placement.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/fresh_admission/reconciliation.rs` | 39.82% | 38 |
| `crates/gameplay/durability/src/durability/guild/deadlines.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/house_base_decorations.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/house_hireling/read.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/house_hireling/return_lamp.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/platform_streams/enforcement/admin.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/premium_activation_latch.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/public_projections/world_totals.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/task_board/entitlements.rs` | 0.00% | 38 |
| `crates/gameplay/durability/src/durability/weapon_proficiency_state.rs` | 0.00% | 38 |
| `crates/gameplay/items/src/item_craft.rs` | 59.51% | 38 |
| `crates/gameplay/durability/src/durability/character_build.rs` | 92.92% | 37 |
| `crates/gameplay/durability/src/durability/house_wrap.rs` | 0.00% | 37 |
| `crates/gameplay/durability/src/durability/native_map_items.rs` | 55.64% | 37 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/fathers_burden.rs` | 1.58% | 37 |
| `crates/gameplay/durability/src/durability/animus_mastery.rs` | 11.11% | 36 |
| `crates/gameplay/durability/src/durability/boss_difficulty.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/guild/query.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/house_hireling/receipts.rs` | 8.21% | 36 |
| `crates/gameplay/durability/src/durability/item_craft/harvest.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/item_loop_move/elemental_arrival.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/item_loop_move/monster_item_push.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/item_use/concoction/kooldown_aid.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/prey/storage.rs` | 0.00% | 36 |
| `crates/gameplay/durability/src/durability/vip/account.rs` | 0.00% | 36 |
| `crates/gameplay/native-admission-source/src/world_event_outcomes.rs` | 80.42% | 36 |
| `crates/gameplay/durability/src/durability/npc_trade/shop_options.rs` | 2.72% | 35 |
| `crates/gameplay/durability/src/durability/platform_streams/security_revocation.rs` | 8.97% | 35 |
| `crates/gameplay/durability/src/durability/raid_runner/effects.rs` | 13.10% | 35 |
| `crates/gameplay/durability/src/character_bootstrap_intent.rs` | 82.08% | 34 |
| `crates/gameplay/durability/src/durability/activity_handoff/departed_death.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/activity_handoff/soulpit.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/cast_consent.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/content_activation.rs` | 24.84% | 34 |
| `crates/gameplay/durability/src/durability/cyclopedia_character/combat.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/guild_bank/storage.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/item_craft/sculpture.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/quest_state/terrain_use.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/raid_runner/claustrophobic.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/task_board/mint.rs` | 0.00% | 34 |
| `crates/gameplay/durability/src/durability/character_build/transaction.rs` | 52.21% | 33 |
| `crates/gameplay/durability/src/durability/character_death/settlement.rs` | 67.94% | 33 |
| `crates/gameplay/durability/src/durability/character_quick_loot.rs` | 9.47% | 33 |
| `crates/gameplay/durability/src/durability/item_use/drome_cube.rs` | 1.42% | 33 |
| `crates/gameplay/durability/src/durability/quest_world_callback/paid_projection.rs` | 10.47% | 33 |
| `crates/gameplay/native-admission-source/src/journal/publish.rs` | 83.91% | 33 |
| `crates/gameplay/durability/src/adm_g18_migrations/maintenance.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/character_forge_dust_audit.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/consume_transform_cosmetics.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/fresh_admission/reconnect_commit.rs` | 12.84% | 32 |
| `crates/gameplay/durability/src/durability/house_disposition/audit.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/item_timed_runtime/execute.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/market/projection.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/market/reads.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/native_world_items.rs` | 51.64% | 32 |
| `crates/gameplay/durability/src/durability/npc_purchase.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/private_channel/mutations.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_area/current.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/quest_world_callback/definition_target.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/raid_runner/cake.rs` | 24.64% | 32 |
| `crates/gameplay/durability/src/durability/raid_schedule/scheduler.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/tutorial_corruptor.rs` | 0.00% | 32 |
| `crates/gameplay/durability/src/durability/world_event/occurrence.rs` | 0.00% | 32 |
| `crates/gameplay/native-admission-source/src/lib.rs` | 0.00% | 32 |
| `crates/gameplay/admission-evidence/src/lib.rs` | 66.04% | 31 |
| `crates/gameplay/durability/src/durability/bazaar/transfer.rs` | 12.34% | 31 |
| `crates/gameplay/durability/src/durability/character_appearance/stored.rs` | 45.21% | 31 |
| `crates/gameplay/durability/src/durability/character_inbox.rs` | 20.18% | 31 |
| `crates/gameplay/durability/src/durability/character_last_position.rs` | 86.89% | 31 |
| `crates/gameplay/durability/src/durability/npc_travel.rs` | 47.22% | 31 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/santa.rs` | 7.58% | 31 |
| `crates/gameplay/durability/src/durability/spell_items_abi.rs` | 71.22% | 31 |
| `crates/gameplay/durability/src/durability/world_reset/ground_step.rs` | 47.84% | 31 |
| `crates/gameplay/native-admission-source/src/coins.rs` | 17.33% | 31 |
| `crates/gameplay/durability/src/durability/activity_handoff/catalogue.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/bed_sleep/mod.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/character_title/cosmetics.rs` | 71.00% | 30 |
| `crates/gameplay/durability/src/durability/charm_state/echo_warden.rs` | 18.34% | 30 |
| `crates/gameplay/durability/src/durability/creature_source_items/cloak_blood.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/highscores_catalogue.rs` | 18.18% | 30 |
| `crates/gameplay/durability/src/durability/house_hireling/appearance.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/house_interior/step.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/item_use/mining.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/item_use/promotion_scroll.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/quest_world_callback/vampire_coffin.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/soulpit/seal_entry.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/staff/retained.rs` | 0.00% | 30 |
| `crates/gameplay/durability/src/durability/store/hireling_reservation.rs` | 36.24% | 30 |
| `crates/gameplay/items/src/reward_bag.rs` | 66.79% | 30 |
| `crates/gameplay/items/src/reward_bag/event_containers.rs` | 87.34% | 30 |
| `crates/gameplay/durability/src/durability/fresh_admission.rs` | 39.10% | 29 |
| `crates/gameplay/durability/src/durability/house_hireling/food.rs` | 13.36% | 29 |
| `crates/gameplay/durability/src/durability/item_craft/crusher.rs` | 11.04% | 29 |
| `crates/gameplay/durability/src/durability/item_loop_move/floor_assembly.rs` | 0.00% | 29 |
| `crates/gameplay/native-admission-source/src/character_services_projection.rs` | 76.68% | 29 |
| `crates/gameplay/durability/src/adm_g18_cutover/receipts.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/character_atelier/outputs.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/character_cyclopedia.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/character_cyclopedia/respawn.rs` | 41.76% | 28 |
| `crates/gameplay/durability/src/durability/consume_transform/cake.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/ground_cell_limit.rs` | 91.20% | 28 |
| `crates/gameplay/durability/src/durability/guild/chat_membership.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/guild/operation.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/guild_bank/query.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/highscore_snapshot/reply.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/house_hireling/fence.rs` | 6.18% | 28 |
| `crates/gameplay/durability/src/durability/house_hireling/lamp.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/house_ownership.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/house_transfer.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/hunting_stamina.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/item_loop_move/altar_arrival.rs` | 27.50% | 28 |
| `crates/gameplay/durability/src/durability/item_loop_move/seed_drop.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/current.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/movement_read.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/staff/tools/world.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/starter_grant/newhaven.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/task_board/talisman.rs` | 53.88% | 28 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/recovery.rs` | 0.00% | 28 |
| `crates/gameplay/durability/src/durability/channel_switch.rs` | 32.14% | 27 |
| `crates/gameplay/durability/src/durability/daily_reward_delivery.rs` | 49.30% | 27 |
| `crates/gameplay/durability/src/durability/item_forge_live/audit.rs` | 59.65% | 27 |
| `crates/gameplay/durability/src/durability/npc_trade/sinatuki_exchange.rs` | 52.20% | 27 |
| `crates/gameplay/durability/src/durability/prey/draw.rs` | 94.12% | 27 |
| `crates/gameplay/durability/src/durability/quest_state/authored_admission.rs` | 53.25% | 27 |
| `crates/gameplay/durability/src/durability/admission_journal/party_target_binding/source_observation.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/character_promotion.rs` | 9.09% | 26 |
| `crates/gameplay/durability/src/durability/character_services/paid_world_transfer_receipt.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/consume_transform/dispenser.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/endgame_terminal.rs` | 74.32% | 26 |
| `crates/gameplay/durability/src/durability/item_craft/audit.rs` | 68.34% | 26 |
| `crates/gameplay/durability/src/durability/item_loop_move/dreamer_ring.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/item_use/condition_potions.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/npc_trade/sell_hireling.rs` | 81.63% | 26 |
| `crates/gameplay/durability/src/durability/public_projections/character_views.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/public_projections/daily_kills.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/public_projections/v2.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/storage.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/store/charm_expansion.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/team_finder/listing.rs` | 0.00% | 26 |
| `crates/gameplay/durability/src/durability/world_house_instance.rs` | 0.00% | 26 |
| `crates/gameplay/native-admission-source/src/restore_notice.rs` | 58.02% | 26 |
| `crates/gameplay/durability/src/durability/character_death/items.rs` | 11.81% | 25 |
| `crates/gameplay/durability/src/durability/character_title/completion.rs` | 40.28% | 25 |
| `crates/gameplay/durability/src/durability/newhaven_travel.rs` | 40.80% | 25 |
| `crates/gameplay/durability/src/durability/player_report.rs` | 40.88% | 25 |
| `crates/gameplay/durability/src/durability/soulpit/progress.rs` | 43.61% | 25 |
| `crates/gameplay/durability/src/durability/task_board/writer.rs` | 10.89% | 25 |
| `crates/gameplay/native-admission-source/src/descriptor.rs` | 43.78% | 25 |
| `crates/gameplay/durability/src/durability/bazaar/audit.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/cast_audit.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/character_home_town.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/grizzly.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/character_stash/stow.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/character_wheel/presentation.rs` | 18.79% | 24 |
| `crates/gameplay/durability/src/durability/command_replay.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/dawnport_departure.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/fresh_admission/activity_loss.rs` | 30.83% | 24 |
| `crates/gameplay/durability/src/durability/fresh_admission/control_loss.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/guild/found.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/guild/request.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/house_management/query.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/item_craft/marriage.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/item_loop_move/source_scene.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/item_use/temple_scroll.rs` | 7.43% | 24 |
| `crates/gameplay/durability/src/durability/quest_state/grizzly_boss/vacancy.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/items.rs` | 12.87% | 24 |
| `crates/gameplay/durability/src/durability/quest_state/server_timer.rs` | 9.41% | 24 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_creature.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/stag_beaks.rs` | 41.60% | 24 |
| `crates/gameplay/durability/src/durability/team_finder/query.rs` | 0.00% | 24 |
| `crates/gameplay/items/src/item_timed_repair.rs` | 0.00% | 24 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit/atelier_cause.rs` | 94.95% | 23 |
| `crates/gameplay/durability/src/durability/npc_trade/obsidian_knife.rs` | 71.13% | 23 |
| `crates/gameplay/durability/src/durability/npc_trade/pick_exchange.rs` | 56.64% | 23 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_blood_access.rs` | 6.06% | 23 |
| `crates/gameplay/durability/src/durability/schema.rs` | 79.52% | 23 |
| `crates/gameplay/native-admission-source/src/store_wire.rs` | 95.87% | 23 |
| `crates/gameplay/durability/src/durability/adm_g18_character.rs` | 16.83% | 22 |
| `crates/gameplay/durability/src/durability/boss_pity.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/character_appearance/quest_grants.rs` | 23.50% | 22 |
| `crates/gameplay/durability/src/durability/creature_source_items/megalomania_flood.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/endgame_terminal/storage.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/fresh_admission/release_requests.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/fresh_admission/retired_holder_release.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/fresh_admission/terminal_release.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/guild/rank.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/house_disposition/guildhall.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/house_disposition/jobs.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/item_transfer/container_slot_tree.rs` | 76.89% | 22 |
| `crates/gameplay/durability/src/durability/item_use_audit.rs` | 98.00% | 22 |
| `crates/gameplay/durability/src/durability/native_world_read/prepared.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/platform_streams/enforcement_transport.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/quest_state/native_doors.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/quest_state/native_hits.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/reward.rs` | 21.85% | 22 |
| `crates/gameplay/durability/src/durability/quest_world_callback/reward_inputs.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/raid_schedule/storage.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward/delivery.rs` | 13.31% | 22 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/corpse_projection.rs` | 0.00% | 22 |
| `crates/gameplay/durability/src/durability/store/blessing_delivery.rs` | 0.00% | 22 |
| `crates/gameplay/native-admission-source/src/public_projections/world_totals.rs` | 66.96% | 22 |
| `crates/gameplay/native-admission-source/src/world_event_outcomes/publisher.rs` | 28.97% | 22 |
| `crates/gameplay/durability/src/durability/boss_encounter/cooldown_storage.rs` | 89.51% | 21 |
| `crates/gameplay/durability/src/durability/item_loop_move/altar_arrival/fields.rs` | 55.00% | 21 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/fluid.rs` | 43.88% | 21 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest/claim.rs` | 84.00% | 21 |
| `crates/gameplay/durability/src/durability/activity_handoff/rotten_blood.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/admin_value/stats/correction/write.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/character_known_spells.rs` | 57.60% | 20 |
| `crates/gameplay/durability/src/durability/character_stash/row_actions.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/coin_market/gift.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/daily_boost.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/depot_move.rs` | 74.03% | 20 |
| `crates/gameplay/durability/src/durability/fresh_admission/recovery_budget.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/guild/disband_transaction.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/guild/edit_ranks.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/guild_chat.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/house_interior_audit.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/house_sale/audit.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/item_craft/event_containers.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/item_forge_live/preview.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/player_trade/storage.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/pvp_death_consequences.rs` | 36.69% | 20 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/postman_olrik.rs` | 36.08% | 20 |
| `crates/gameplay/durability/src/durability/raid_schedule.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/soul_war.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/spell_field_policy.rs` | 15.66% | 20 |
| `crates/gameplay/durability/src/durability/store/hireling_capacity.rs` | 12.07% | 20 |
| `crates/gameplay/durability/src/durability/store/hireling_model.rs` | 72.87% | 20 |
| `crates/gameplay/durability/src/durability/task_board/custody.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/world_reset/active_epoch.rs` | 0.00% | 20 |
| `crates/gameplay/durability/src/durability/bank_audit.rs` | 98.05% | 19 |
| `crates/gameplay/durability/src/durability/character_appearance/command_replay.rs` | 10.91% | 19 |
| `crates/gameplay/durability/src/durability/item_text/write_once.rs` | 82.41% | 19 |
| `crates/gameplay/durability/src/durability/npc_trade/yeo.rs` | 6.96% | 19 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward.rs` | 4.00% | 19 |
| `crates/gameplay/durability/src/durability/world_reset/retiring_fixture.rs` | 3.23% | 19 |
| `crates/gameplay/economy/src/market.rs` | 86.06% | 19 |
| `crates/gameplay/items/src/event_planting.rs` | 67.58% | 19 |
| `crates/gameplay/node-files/src/secure_file.rs` | 34.96% | 19 |
| `crates/gameplay/durability/src/durability/arena_match/pit_reset.rs` | 34.50% | 18 |
| `crates/gameplay/durability/src/durability/blessing_purchase.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/character_equipment/cast_read.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/character_services/staff_rename.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/character_stash/container.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/cyclopedia_tracker.rs` | 15.74% | 18 |
| `crates/gameplay/durability/src/durability/daily_reward.rs` | 74.55% | 18 |
| `crates/gameplay/durability/src/durability/field_removal.rs` | 14.02% | 18 |
| `crates/gameplay/durability/src/durability/fresh_admission/offline_terminal.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/guild/membership_mutation.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/house_management/acl.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/house_ownership/bid.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/house_ownership/guildhall.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/house_ownership/value.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/item_decay_retire/activity_retirement.rs` | 16.67% | 18 |
| `crates/gameplay/durability/src/durability/item_loop_move/altar_arrival/lifecycle.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/item_loop_move/managed_container_move.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/item_use/carried_source.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/player_death_items/recovery.rs` | 13.24% | 18 |
| `crates/gameplay/durability/src/durability/player_trade/audit.rs` | 86.13% | 18 |
| `crates/gameplay/durability/src/durability/public_projections/house_catalogue.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/quest_mount_rewards.rs` | 5.47% | 18 |
| `crates/gameplay/durability/src/durability/quest_state/owned_cosmetics.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_essence.rs` | 9.87% | 18 |
| `crates/gameplay/durability/src/durability/quest_world_callback/carried_step.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/raid_schedule/activity.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/falcon.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/grizzly.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters/benevola.rs` | 24.26% | 18 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters/shared_progress.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/world_reset.rs` | 0.00% | 18 |
| `crates/gameplay/durability/src/durability/world_reset/ground_retirement.rs` | 0.00% | 18 |
| `crates/gameplay/native-admission-source/src/coins/response.rs` | 71.43% | 18 |
| `crates/gameplay/native-admission-source/src/event_instances.rs` | 72.63% | 18 |
| `crates/gameplay/durability/src/durability/character_title/enhancements.rs` | 84.13% | 17 |
| `crates/gameplay/durability/src/durability/coin_market/prepare.rs` | 6.57% | 17 |
| `crates/gameplay/durability/src/durability/fresh_admission/reconnect_codec.rs` | 4.85% | 17 |
| `crates/gameplay/durability/src/durability/highscore_snapshot/job.rs` | 32.58% | 17 |
| `crates/gameplay/durability/src/durability/item_use/drome_cube/plan.rs` | 97.65% | 17 |
| `crates/gameplay/durability/src/durability/market/operations.rs` | 0.00% | 17 |
| `crates/gameplay/durability/src/durability/offline_training_state.rs` | 65.75% | 17 |
| `crates/gameplay/durability/src/durability/pvp_live_ledger.rs` | 76.60% | 17 |
| `crates/gameplay/items/src/fishing.rs` | 95.04% | 17 |
| `crates/gameplay/durability/src/durability/activity_handoff/native_step.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/boss_encounter/world_spawns.rs` | 87.96% | 16 |
| `crates/gameplay/durability/src/durability/bosstiary.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/cast_audit/bans.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/character_cyclopedia/speed.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/character_death/promotion.rs` | 71.19% | 16 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/appearance_revision.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/character_wheel/gift.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/coin_market/finish.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/fresh_admission/session_use_source.rs` | 17.53% | 16 |
| `crates/gameplay/durability/src/durability/guild/disband_cleanup.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/guild/disband_mutation.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/house_hireling/recall.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/item_decay_retire/world_reset_cause/death_contents.rs` | 10.00% | 16 |
| `crates/gameplay/durability/src/durability/item_decay_retire/world_reset_cause/ground_admission.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit/purchase_cause.rs` | 87.50% | 16 |
| `crates/gameplay/durability/src/durability/npc_travel/return_port.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/offline_character.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/prey/expansion.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/quest_monk_rewards.rs` | 17.92% | 16 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/inventory.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war_source.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/quest_world_callback/ground_stack.rs` | 78.74% | 16 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/additional.rs` | 28.83% | 16 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/backpack_outputs.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/viola_book.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/staff/tools.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/store/purchase_history.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/task_board/catalogue.rs` | 0.00% | 16 |
| `crates/gameplay/durability/src/durability/character_services/world_transfer.rs` | 8.82% | 15 |
| `crates/gameplay/durability/src/durability/fresh_admission/replacement_claims.rs` | 20.18% | 15 |
| `crates/gameplay/durability/src/durability/fresh_admission/session_use_ledger.rs` | 92.64% | 15 |
| `crates/gameplay/durability/src/durability/house_hireling/model.rs` | 63.33% | 15 |
| `crates/gameplay/durability/src/durability/item_decay_retire/world_reset_cause.rs` | 34.82% | 15 |
| `crates/gameplay/durability/src/durability/item_decay_retire_audit.rs` | 97.35% | 15 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit/imbuement_cause.rs` | 98.06% | 15 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/hot_cuisine_m42.rs` | 55.41% | 15 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/charges.rs` | 43.04% | 15 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_participants.rs` | 25.00% | 15 |
| `crates/gameplay/durability/src/durability/world_event/changes/callbacks.rs` | 71.96% | 15 |
| `crates/gameplay/native-admission-source/src/public_projections/v2/character_views.rs` | 100.00% | 15 |
| `crates/gameplay/durability/src/durability/activity_handoff/soul_war.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/admission_journal/party_target_binding/visible_observation.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/bazaar/preload.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_appearance/npc_outfits.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_atelier/custody.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_chat_recipient.rs` | 57.43% | 14 |
| `crates/gameplay/durability/src/durability/character_cyclopedia/raid_warnings.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_death/protection.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_hazard.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/character_title/exploration.rs` | 52.24% | 14 |
| `crates/gameplay/durability/src/durability/character_tutorial.rs` | 83.33% | 14 |
| `crates/gameplay/durability/src/durability/consume_transform_house/timed_decorations.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/cyclopedia_character/profile.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/daily_reward_delivery/returner.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/fresh_admission/control_loss_codec.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/guild/battle_filter.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/guild/disband.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/guild/invitee.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/guild/receipt.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/guild/resign_mutation.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/house_ownership/settlement.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/house_wrap/purchased_kit.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/inspection.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/item_fee_burn/purchase_cause.rs` | 10.78% | 14 |
| `crates/gameplay/durability/src/durability/item_loop_move/mail_inbox.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/item_timed_repair.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/mechanics_status.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/player_death_items/audit.rs` | 94.06% | 14 |
| `crates/gameplay/durability/src/durability/prey/house_read.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/quest_state/native_events.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_area.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/terminal.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/quest_world_callback/shared_count.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/arena.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/claimed.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_actor_conditions.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/spell_item_temporal/event_items.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/staff/extended.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/task_board/expansion.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/task_board/fee.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/task_board/progression.rs` | 42.03% | 14 |
| `crates/gameplay/durability/src/durability/world_party/notices.rs` | 0.00% | 14 |
| `crates/gameplay/durability/src/durability/activity_handoff/quest_encounter.rs` | 18.37% | 13 |
| `crates/gameplay/durability/src/durability/character_inbox/reward_claim/authority.rs` | 40.21% | 13 |
| `crates/gameplay/durability/src/durability/item_transfer_audit.rs` | 98.86% | 13 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/teleport.rs` | 96.74% | 13 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/whisper_moss.rs` | 83.93% | 13 |
| `crates/gameplay/items/src/imbuement.rs` | 73.02% | 13 |
| `crates/gameplay/items/src/item_ref_admission.rs` | 83.85% | 13 |
| `crates/gameplay/native-admission-source/src/recovery_locator.rs` | 68.90% | 13 |
| `crates/gameplay/characters/src/speed.rs` | 93.20% | 12 |
| `crates/gameplay/durability/src/durability/activity_handoff/transfer_recovery/mismatch.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/admin_value/staff_grant.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/bazaar/receipts.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_appearance/earned_unlocks.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_chat_name.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_command/account_deletion/mod.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_command/account_deletion/wire.rs` | 72.67% | 12 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/atelier.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/native_kills.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/character_stash/audit.rs` | 68.72% | 12 |
| `crates/gameplay/durability/src/durability/character_stash/browse.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/consume_transform_audit.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/consume_transform_planting.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/daily_reward_jokers.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/guild/edit_ranks_mutation.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/house_wrap/catalogue.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/item_craft/elemental_energy.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/item_use/hireling_lamp.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/journal/capture.rs` | 23.32% | 12 |
| `crates/gameplay/durability/src/durability/npc_purchase/receipt.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/prey/decode.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/quest_state/map_marks.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/native.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/quest_world_callback/shared_switch.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/cake.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_creature/corpse.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/tibiadrome.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/sanction_record.rs` | 50.00% | 12 |
| `crates/gameplay/durability/src/durability/soulpit/terminal_read.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/store/codec.rs` | 81.69% | 12 |
| `crates/gameplay/durability/src/durability/world_event/board.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/world_event/changes/bindings.rs` | 0.00% | 12 |
| `crates/gameplay/durability/src/durability/world_reset/activation.rs` | 0.00% | 12 |
| `crates/gameplay/items/src/equipment_effects.rs` | 98.23% | 12 |
| `crates/gameplay/items/src/forge.rs` | 97.63% | 12 |
| `crates/gameplay/durability/src/durability/account_badge.rs` | 21.88% | 11 |
| `crates/gameplay/durability/src/durability/character_condition_snapshot.rs` | 94.79% | 11 |
| `crates/gameplay/durability/src/durability/cyclopedia_character/items.rs` | 93.98% | 11 |
| `crates/gameplay/durability/src/durability/daily_reward/history.rs` | 74.07% | 11 |
| `crates/gameplay/durability/src/durability/endgame_terminal/owner.rs` | 32.73% | 11 |
| `crates/gameplay/durability/src/durability/house_ownership_audit.rs` | 96.30% | 11 |
| `crates/gameplay/durability/src/durability/item_timed_state_audit.rs` | 98.85% | 11 |
| `crates/gameplay/durability/src/durability/item_use/proficiency_catalyst.rs` | 15.12% | 11 |
| `crates/gameplay/items/src/floor_assembly.rs` | 0.00% | 11 |
| `crates/gameplay/durability/src/durability/admission_journal/spell_reconnect.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/arena_match/native_death.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/character_appearance/grant_lock.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/character_atelier/resources.rs` | 34.55% | 10 |
| `crates/gameplay/durability/src/durability/character_authority/bootstrap_character.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/character_cyclopedia/world.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/character_equipment/instance_read.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/arena_match.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/chat_text.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/cyclopedia_character/achievements.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/cyclopedia_character/offence.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/event_instances.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/fresh_admission/recovery_locator.rs` | 22.03% | 10 |
| `crates/gameplay/durability/src/durability/guild/rank_mutation.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/guild_emblem.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/house_management/acl_read.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/item_loop_move/elemental_recovery.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/item_loop_move/subtree.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/item_timed_runtime/repair.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/loop_training/house_logout.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/npc_trade/quest_shop.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/npc_trade/yeo_audit.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/npc_trade_audit/hireling.rs` | 96.63% | 10 |
| `crates/gameplay/durability/src/durability/prey/loot_value.rs` | 24.69% | 10 |
| `crates/gameplay/durability/src/durability/promotion_purchase.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/quest_state/collection.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/quest_state/persist.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/quest_state/rotten_blood/room_taints.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/quest_state/soul_war/entry_clock.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/quest_state/source_deaths.rs` | 57.14% | 10 |
| `crates/gameplay/durability/src/durability/quest_world_callback/ground_read.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/raid_runner/end.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/monk.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/npc_program.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/reward_claim_mint_audit.rs` | 98.92% | 10 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/corpse_target/actor.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/sqlstate_codes.rs` | 83.59% | 10 |
| `crates/gameplay/durability/src/durability/staff/tools/inspect.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/store/popularity.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/store/prey_expansion.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/task_board/soulseal_catalogue.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/audit.rs` | 0.00% | 10 |
| `crates/gameplay/durability/src/durability/world_reset/census.rs` | 0.00% | 10 |
| `crates/gameplay/economy/src/npc_trade.rs` | 88.13% | 10 |
| `crates/gameplay/items/src/item_craft/enchanting.rs` | 83.84% | 10 |
| `crates/gameplay/items/src/rust_lottery.rs` | 48.62% | 10 |
| `crates/gameplay/durability/src/durability/admin_action_audit.rs` | 95.50% | 9 |
| `crates/gameplay/durability/src/durability/admission_journal/prepare.rs` | 83.37% | 9 |
| `crates/gameplay/durability/src/durability/bed_regen.rs` | 45.00% | 9 |
| `crates/gameplay/durability/src/durability/daily_reward_effects.rs` | 8.33% | 9 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit/atelier_cause/materials.rs` | 93.24% | 9 |
| `crates/gameplay/durability/src/durability/npc_trade/present_exchange.rs` | 52.83% | 9 |
| `crates/gameplay/durability/src/durability/npc_travel/ticket.rs` | 82.26% | 9 |
| `crates/gameplay/durability/src/durability/quest_state/hero_of_bounac.rs` | 29.31% | 9 |
| `crates/gameplay/durability/src/durability/quest_state/wrath_sleeping_dragon.rs` | 27.42% | 9 |
| `crates/gameplay/durability/src/durability/quest_unnatural_selection.rs` | 65.87% | 9 |
| `crates/gameplay/economy/src/bank.rs` | 100.00% | 9 |
| `crates/gameplay/items/src/item_craft/quest_recipes.rs` | 48.68% | 9 |
| `crates/gameplay/durability/src/durability/account_badge/visibility.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/activity_handoff/outburst.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/activity_handoff/primal.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/adm_g18_database.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/admin_value/stats.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/character_atelier/materials.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/character_depot.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/character_hazard/house_read.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/forge.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/fresh_admission/training_lineage.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/guild/text_mutation.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/house_hireling/audit.rs` | 46.34% | 8 |
| `crates/gameplay/durability/src/durability/house_hireling/store_grants.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/house_rent.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/house_transfer/admission.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/hunting_xp.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/inventory_capacity.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_craft/soulpit/entry.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_craft/soulpit/stack.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_forge_live/dust_limit.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_loop_move/elemental_arrival/contents.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_loop_move/floor_transform.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/item_use/tibiadrome.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/journal.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/premium_overview.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/public_projections/online_sessions.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/quest_state/world_change_journal_rewards.rs` | 77.09% | 8 |
| `crates/gameplay/durability/src/durability/quest_world_callback/selected_tool.rs` | 46.34% | 8 |
| `crates/gameplay/durability/src/durability/raid_runner/pending.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/raid_schedule/claustrophobic.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward/browse.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_creature/reservation.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_peer.rs` | 77.53% | 8 |
| `crates/gameplay/durability/src/durability/soulpit/entry.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/soulpit/scope_read.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/staff/expiry.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/store/hireling_delivery.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/support_intake.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/task_board/soulseal_debit.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/vip_presence.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters/shared_objects.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/defaults.rs` | 0.00% | 8 |
| `crates/gameplay/durability/src/durability/world_reset/content_preflight.rs` | 0.00% | 8 |
| `crates/gameplay/housing/src/house_interior.rs` | 81.94% | 8 |
| `crates/gameplay/items/src/elemental_soil.rs` | 0.00% | 8 |
| `crates/gameplay/items/src/event_items.rs` | 76.85% | 8 |
| `crates/gameplay/items/src/item_capacity.rs` | 61.21% | 8 |
| `crates/gameplay/items/src/mail.rs` | 100.00% | 8 |
| `crates/gameplay/items/src/starter_grant.rs` | 90.34% | 8 |
| `crates/gameplay/native-admission-source/src/http1_mtls/coins.rs` | 0.00% | 8 |
| `crates/gameplay/node-files/src/operator_files.rs` | 96.77% | 8 |
| `crates/gameplay/durability/src/durability/arena_match/native_departure.rs` | 70.50% | 7 |
| `crates/gameplay/durability/src/durability/arena_match/native_step.rs` | 52.48% | 7 |
| `crates/gameplay/durability/src/durability/arena_match/pit_lease.rs` | 93.67% | 7 |
| `crates/gameplay/durability/src/durability/bosstiary/slots/details.rs` | 100.00% | 7 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/npc_program.rs` | 8.11% | 7 |
| `crates/gameplay/durability/src/durability/fresh_admission/envelope.rs` | 94.00% | 7 |
| `crates/gameplay/durability/src/durability/map_item_mint_audit.rs` | 99.03% | 7 |
| `crates/gameplay/durability/src/durability/quest_state/capacity.rs` | 100.00% | 7 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/marlin_trophy.rs` | 4.11% | 7 |
| `crates/gameplay/items/src/item_transfer.rs` | 99.49% | 7 |
| `crates/gameplay/items/src/loot_plan/boss.rs` | 97.12% | 7 |
| `crates/gameplay/durability/src/durability/arena_match/native_origin.rs` | 78.26% | 6 |
| `crates/gameplay/durability/src/durability/bank_credit_headroom.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_appearance/current_appearance/house_fence.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/native_doors.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/native_hits.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/npc_marriage.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/npc_purchase.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/proficiency_catalyst.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/rotten_area.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/rotten_flame.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/world_access.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/character_title/charm.rs` | 85.00% | 6 |
| `crates/gameplay/durability/src/durability/daily_reward_picked_items.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/db/ready_admission.rs` | 76.36% | 6 |
| `crates/gameplay/durability/src/durability/field_capability_port.rs` | 88.00% | 6 |
| `crates/gameplay/durability/src/durability/fresh_admission/operation_codec.rs` | 99.30% | 6 |
| `crates/gameplay/durability/src/durability/guild_audit/membership.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/guild_audit/rank.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/guild_bank/payout.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/item_decay_retire/arena_reset.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/item_loop_move/floor_transform/expiry.rs` | 47.86% | 6 |
| `crates/gameplay/durability/src/durability/map_item_mint/flat_crate.rs` | 86.11% | 6 |
| `crates/gameplay/durability/src/durability/map_item_mint/planting.rs` | 23.73% | 6 |
| `crates/gameplay/durability/src/durability/native_map_items/elemental_energy.rs` | 60.53% | 6 |
| `crates/gameplay/durability/src/durability/npc_trade/grizzly.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/npc_trade_audit/obsidian_knife.rs` | 97.78% | 6 |
| `crates/gameplay/durability/src/durability/party_pz_fact.rs` | 42.31% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/carlos_trade.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/native_hit_capture.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/achievements.rs` | 95.59% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/rewards.rs` | 82.61% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/owned_items.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/planegazer_finale.rs` | 41.67% | 6 |
| `crates/gameplay/durability/src/durability/quest_state/travora.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/raid_runner/feroxa_map_clock.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/raid_schedule/calendar.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/fathers_burden.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/marlin_trophy.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest/twenty_miles_recovery.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_corpse.rs` | 0.00% | 6 |
| `crates/gameplay/durability/src/durability/reward_claim_mint_audit/inbox.rs` | 99.00% | 6 |
| `crates/gameplay/durability/src/durability/schema_tests/terminal_replacement_postgres_red_tests_support.rs` | 84.95% | 6 |
| `crates/gameplay/durability/src/durability/staff/tools/live_fence.rs` | 0.00% | 6 |
| `crates/gameplay/housing/src/house_scope_handoff.rs` | 95.00% | 6 |
| `crates/gameplay/items/src/concoctions.rs` | 100.00% | 6 |
| `crates/gameplay/items/src/look.rs` | 81.98% | 6 |
| `crates/gameplay/native-admission-source/src/account_closure.rs` | 96.39% | 6 |
| `crates/gameplay/native-admission-source/src/transfer_placement.rs` | 96.23% | 6 |
| `crates/gameplay/durability/src/durability/adm_g18_character/custody.rs` | 43.02% | 5 |
| `crates/gameplay/durability/src/durability/arena_match/native_timeout.rs` | 99.02% | 5 |
| `crates/gameplay/durability/src/durability/daily_reward_claim.rs` | 90.70% | 5 |
| `crates/gameplay/durability/src/durability/fresh_admission/portfolio.rs` | 78.57% | 5 |
| `crates/gameplay/durability/src/durability/npc_travel/clear_gate.rs` | 62.50% | 5 |
| `crates/gameplay/durability/src/durability/pvp_death_request.rs` | 51.85% | 5 |
| `crates/gameplay/housing/src/house_spell_acl.rs` | 98.21% | 5 |
| `crates/gameplay/native-admission-source/src/coins/config.rs` | 42.05% | 5 |
| `crates/gameplay/native-admission-source/src/public_projections/v2/daily_kills.rs` | 97.56% | 5 |
| `crates/gameplay/native-admission-source/src/public_projections/v2/online_sessions.rs` | 100.00% | 5 |
| `crates/gameplay/native-admission-source/src/public_projections/v2/validation.rs` | 87.37% | 5 |
| `crates/gameplay/character-recovery-fence/src/lib.rs` | 93.01% | 4 |
| `crates/gameplay/durability/src/adm_g18_cutover/reconciliation.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/activity_handoff/boss_room/cooldown.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/activity_handoff/boss_room/quest_entry.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/bank/hireling.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/boss_encounter/elemental_arrival.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/boss_encounter/reward_chest.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_appearance/character_sex.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_appearance/marriage.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_authority/creation_integrity.rs` | 98.80% | 4 |
| `crates/gameplay/durability/src/durability/character_death/adventurer.rs` | 29.73% | 4 |
| `crates/gameplay/durability/src/durability/character_experience_transaction.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/cyclopedia.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/npc_travel.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/character_wheel/capacity.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/coin_market/jobs.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/guild/membership.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/guild/text.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/guild_audit/edit_ranks.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/guild_bank_audit.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/house_ownership/eligibility.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/item_decay_retire/retirement_event.rs` | 80.00% | 4 |
| `crates/gameplay/durability/src/durability/item_loop_move/first_move_decay.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/item_use/proficiency_orb.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/item_use/rotten_essence.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/journal/ownership.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/npc_purchase/phoenix.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/npc_trade/quest_access.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/npc_trade_audit/pick_exchange.rs` | 100.00% | 4 |
| `crates/gameplay/durability/src/durability/prey/types.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/progression_initialization.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/pvp_expiry.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/pvp_skull_storage.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/counter_alias.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/encounter_deaths.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/grizzly_boss/storage.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/lost_palace_raider.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/native_prerequisites.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/npc_program/equipped.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/task_board_use.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_state/world_access.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/carried_batch.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/carrot.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/character_requirements.rs` | 98.33% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/completion.rs` | 26.92% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/repair_inputs.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/reward_inventory.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/shared_input.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback/tool_reads.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/quest_world_callback_npc_input.rs` | 31.25% | 4 |
| `crates/gameplay/durability/src/durability/raid_runner/feroxa.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/raid_runner/feroxa_ground.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/raid_runner/live_guard.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/raid_schedule/feroxa.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/raid_schedule/lua.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest/captain_stock.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest_creature/capture.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/corpse_target.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/spell_item_transaction/soul_war_caster.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/task_board/achievements.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/task_board/availability.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/tutorial_islet_placement.rs` | 95.56% | 4 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters/fire_earth.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/world_event/changes/counters/fire_feathered.rs` | 0.00% | 4 |
| `crates/gameplay/durability/src/durability/world_event_outcomes/visibility.rs` | 0.00% | 4 |
| `crates/gameplay/housing/src/house_podium.rs` | 96.77% | 4 |
| `crates/gameplay/items/src/hotkey_search.rs` | 100.00% | 4 |
| `crates/gameplay/items/src/novelty_items/feroxa_trap.rs` | 51.85% | 4 |
| `crates/gameplay/items/src/remaining_consumables.rs` | 100.00% | 4 |
| `crates/gameplay/items/src/secret_agent.rs` | 0.00% | 4 |
| `crates/gameplay/native-admission-source/src/coins/request.rs` | 53.68% | 4 |
| `crates/gameplay/native-admission-source/src/journal.rs` | 98.26% | 4 |
| `crates/gameplay/durability/src/durability/arena_match/donor.rs` | 6.98% | 3 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/death_promotion.rs` | 100.00% | 3 |
| `crates/gameplay/durability/src/durability/character_revision_sequencer/npc_teleport.rs` | 100.00% | 3 |
| `crates/gameplay/durability/src/durability/house_hireling/ingress.rs` | 90.74% | 3 |
| `crates/gameplay/durability/src/durability/item_decay_retire_audit/world_reset.rs` | 100.00% | 3 |
| `crates/gameplay/durability/src/durability/mail_text_policy.rs` | 98.71% | 3 |
| `crates/gameplay/economy/src/store/purchase.rs` | 61.22% | 3 |
| `crates/gameplay/economy/src/store/quote.rs` | 100.00% | 3 |
| `crates/gameplay/housing/src/house_management.rs` | 100.00% | 3 |
| `crates/gameplay/housing/src/house_transfer.rs` | 100.00% | 3 |
| `crates/gameplay/items/src/native_world_items.rs` | 28.00% | 3 |
| `crates/gameplay/items/src/starting_loadout.rs` | 89.61% | 3 |
| `crates/gameplay/native-admission-source/src/world_event_outcomes/fence.rs` | 100.00% | 3 |
| `crates/gameplay/characters/src/hunting_experience.rs` | 100.00% | 2 |
| `crates/gameplay/characters/src/vitals.rs` | 95.12% | 2 |
| `crates/gameplay/durability/src/durability/arena_match/terminal.rs` | 97.18% | 2 |
| `crates/gameplay/durability/src/durability/bazaar/recovery.rs` | 90.00% | 2 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/native_corpse/activity_entry.rs` | 97.36% | 2 |
| `crates/gameplay/durability/src/durability/db/holder_queue/metrics.rs` | 100.00% | 2 |
| `crates/gameplay/durability/src/durability/db/metrics.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/db/quest_clock.rs` | 87.67% | 2 |
| `crates/gameplay/durability/src/durability/equipment_policy_abi.rs` | 100.00% | 2 |
| `crates/gameplay/durability/src/durability/guild_audit/deadlines.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/guild_audit/decline.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/guild_audit/disband.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/guild_audit/resign.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/guild_audit/text.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/house_hireling.rs` | 0.00% | 2 |
| `crates/gameplay/durability/src/durability/item_fee_burn_audit/repair_cause.rs` | 92.45% | 2 |
| `crates/gameplay/durability/src/durability/npc_purchase/recovery.rs` | 97.78% | 2 |
| `crates/gameplay/durability/src/durability/quest_world_callback/completed_quests.rs` | 100.00% | 2 |
| `crates/gameplay/durability/src/durability/reward_claim_mint/quest/questpc7_counter_claim.rs` | 100.00% | 2 |
| `crates/gameplay/durability/src/durability/reward_claim_mint_audit/boss.rs` | 100.00% | 2 |
| `crates/gameplay/durability/src/durability/tutorial_death.rs` | 34.88% | 2 |
| `crates/gameplay/economy/src/coin_exchange.rs` | 93.93% | 2 |
| `crates/gameplay/economy/src/store/catalogue.rs` | 95.83% | 2 |
| `crates/gameplay/housing/src/house_auction/value.rs` | 100.00% | 2 |
| `crates/gameplay/items/src/drome_cube.rs` | 100.00% | 2 |
| `crates/gameplay/items/src/forge/prices.rs` | 0.00% | 2 |
| `crates/gameplay/items/src/map_pickup.rs` | 99.12% | 2 |
| `crates/gameplay/items/src/pickup.rs` | 0.00% | 2 |
| `crates/gameplay/characters/src/character_authority_audit.rs` | 100.00% | 1 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/native_corpse/primal_deadline.rs` | 98.12% | 1 |
| `crates/gameplay/durability/src/durability/character_atelier/starter_gems.rs` | 100.00% | 1 |
| `crates/gameplay/durability/src/durability/db_tests/runtime_scope_identity_red_tests_support.rs` | 93.71% | 1 |
| `crates/gameplay/durability/src/durability/item_decay_retire_audit/activity_retirement.rs` | 100.00% | 1 |
| `crates/gameplay/durability/src/durability/item_decay_retire_audit/arena_reset.rs` | 89.66% | 1 |
| `crates/gameplay/durability/src/lib.rs` | 83.72% | 1 |
| `crates/gameplay/economy/src/guild_bank.rs` | 100.00% | 1 |
| `crates/gameplay/housing/src/house_auction.rs` | 100.00% | 1 |
| `crates/gameplay/housing/src/house_bed_regen.rs` | 100.00% | 1 |
| `crates/gameplay/housing/src/house_move_out.rs` | 100.00% | 1 |
| `crates/gameplay/housing/src/house_scope/handoff.rs` | 100.00% | 1 |
| `crates/gameplay/items/src/novelty_items/party_animal.rs` | 100.00% | 1 |
| `crates/gameplay/items/src/stacking.rs` | 100.00% | 1 |
| `crates/gameplay/characters/src/soul.rs` | 100.00% | 0 |
| `crates/gameplay/characters/src/stamina.rs` | 99.55% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/channel_consumers.rs` | 97.78% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/character_fence.rs` | 98.02% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/item_consumers.rs` | 98.90% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/native_corpse.rs` | 98.94% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/activity_assignment_tests/native_corpse/upgrade.rs` | 98.94% | 0 |
| `crates/gameplay/durability/src/durability/boss_encounter/preparation.rs` | 95.74% | 0 |
| `crates/gameplay/durability/src/durability/core_modules_tests/terminal_replacement_foundation_red_tests_authority.rs` | 95.33% | 0 |
| `crates/gameplay/durability/src/durability/core_modules_tests/terminal_replacement_foundation_red_tests_revalidation.rs` | 100.00% | 0 |
| `crates/gameplay/durability/src/durability/core_modules_tests/terminal_replacement_foundation_red_tests_terminal_outcomes.rs` | 100.00% | 0 |
| `crates/gameplay/durability/src/durability/db_tests/runtime_scope_identity_red_tests_current_authority.rs` | 97.59% | 0 |
| `crates/gameplay/durability/src/durability/db_tests/runtime_scope_identity_red_tests_reconciliation.rs` | 94.29% | 0 |
| `crates/gameplay/durability/src/durability/item_decay_retire_audit/world_reset_fixture.rs` | 100.00% | 0 |
| `crates/gameplay/durability/src/durability/item_weight_lookup.rs` | 100.00% | 0 |
| `crates/gameplay/durability/src/durability/mod.rs` | 97.73% | 0 |
| `crates/gameplay/durability/src/durability/schema_tests/terminal_replacement_postgres_red_tests_concurrency_and_reconciliation.rs` | 98.77% | 0 |
| `crates/gameplay/durability/src/durability/schema_tests/terminal_replacement_postgres_red_tests_mutation_safety.rs` | 98.33% | 0 |
| `crates/gameplay/durability/src/durability/schema_tests/terminal_replacement_postgres_red_tests_scope_and_replay.rs` | 97.42% | 0 |
| `crates/gameplay/economy/src/player_trade.rs` | 100.00% | 0 |
| `crates/gameplay/economy/src/player_trade/lifecycle.rs` | 97.06% | 0 |
| `crates/gameplay/economy/src/store/delivery.rs` | 85.71% | 0 |
| `crates/gameplay/economy/src/store/outcome.rs` | 100.00% | 0 |
| `crates/gameplay/housing/src/guildhall.rs` | 95.77% | 0 |
| `crates/gameplay/housing/src/house_auction/eligibility.rs` | 100.00% | 0 |
| `crates/gameplay/housing/src/house_scope/mod.rs` | 100.00% | 0 |
| `crates/gameplay/housing/src/last_position.rs` | 100.00% | 0 |
| `crates/gameplay/items/src/corpse_open.rs` | 100.00% | 0 |
| `crates/gameplay/items/src/mining/mod.rs` | 100.00% | 0 |
| `crates/gameplay/items/src/quick_loot.rs` | 93.58% | 0 |
| `crates/gameplay/items/src/reach.rs` | 100.00% | 0 |

## Failed tests

**16 failed.**

Cargo completed the test run with `--no-fail-fast`. After the failed tests, `cargo llvm-cov report` exported the retained profiles to LCOV.

Entries show the first panic line or the returned error for tests that failed without panicking.

- `durability::boss_encounter::activity_assignment_tests::boss_activity_assignment_postgres` — `Error: "Ambiguous"`
- `durability::character_services::lock_order_tests::busy_portfolio_does_not_hold_admission_relations` — `Error: Elapsed(())`
- `durability::character_services::lock_order_tests::concurrent_portfolio_insert_does_not_hold_admission_relations` — `Error: Elapsed(())`
- `durability::character_services::lock_order_tests::fresh_admission_waits_for_relations_before_holding_portfolio` — `Error: Database(Database(None))`
- `durability::character_services::lock_order_tests::service_waits_for_admission_before_holding_portfolio` — `Error: Database(Database(None))`
- `durability::ground_cell_limit::tests::postgres::field_capabilities::admit_cap_2_postgres_exact_receipt_replays_before_refusing_new_field_writes` — `Error: "FieldCapabilityRefused"`
- `secure_file::tests::concurrent_retained_reader_never_observes_partial_publication` — `thread 'secure_file::tests::concurrent_retained_reader_never_observes_partial_publication' (18121) panicked at crates/gameplay/node-files/src/secure_file.rs:698:59:`
- `secure_file::tests::exclusive_creation_hands_off_and_never_overwrites` — `thread 'secure_file::tests::exclusive_creation_hands_off_and_never_overwrites' (18122) panicked at crates/gameplay/node-files/src/secure_file.rs:734:59:`
- `secure_file::tests::listener_pair_keeps_its_directory_across_active_rotation` — `thread 'secure_file::tests::listener_pair_keeps_its_directory_across_active_rotation' (18123) panicked at crates/gameplay/node-files/src/secure_file.rs:518:61:`
- `secure_file::tests::listener_pair_pins_a_relative_sibling_version_across_rotation` — `thread 'secure_file::tests::listener_pair_pins_a_relative_sibling_version_across_rotation' (18124) panicked at crates/gameplay/node-files/src/secure_file.rs:575:61:`
- `secure_file::tests::listener_pair_validates_its_active_target` — `thread 'secure_file::tests::listener_pair_validates_its_active_target' (18125) panicked at crates/gameplay/node-files/src/secure_file.rs:597:9:`
- `secure_file::tests::read_directory_opens_bulletin_under_search_only_parent` — `thread 'secure_file::tests::read_directory_opens_bulletin_under_search_only_parent' (18126) panicked at crates/gameplay/node-files/src/secure_file.rs:543:58:`
- `secure_file::tests::reads_and_opens_state_through_a_search_only_ancestor` — `thread 'secure_file::tests::reads_and_opens_state_through_a_search_only_ancestor' (18127) panicked at crates/gameplay/node-files/src/secure_file.rs:496:9:`
- `secure_file::tests::secret_files_require_owner_mode_regular_and_no_symlink` — `thread 'secure_file::tests::secret_files_require_owner_mode_regular_and_no_symlink' (18128) panicked at crates/gameplay/node-files/src/secure_file.rs:619:9:`
- `secure_file::tests::state_directory_rejects_writable_or_symlinked_components` — `thread 'secure_file::tests::state_directory_rejects_writable_or_symlinked_components' (18129) panicked at crates/gameplay/node-files/src/secure_file.rs:787:9:`
- `secure_file::tests::trusted_files_allow_read_but_not_write_by_others` — `thread 'secure_file::tests::trusted_files_allow_read_but_not_write_by_others' (18130) panicked at crates/gameplay/node-files/src/secure_file.rs:685:9:`

## Uncovered functions

**33,772 uncovered function symbols** after excluding 169 derive- and macro-generated symbols.

Showing 1,500 entries in the source-file table’s order.

### `crates/gameplay/durability/src/durability/db.rs`

```text
crates/gameplay/durability/src/durability/db.rs:75 <oteryn_gameplay_durability::durability::db::HolderCheckout as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:77 <oteryn_gameplay_durability::durability::db::HolderCheckout as core::ops::drop::Drop>::drop::{closure#0}
crates/gameplay/durability/src/durability/db.rs:118 oteryn_gameplay_durability::durability::db::holder_wait_forbidden
crates/gameplay/durability/src/durability/db.rs:122 oteryn_gameplay_durability::durability::db::observe_checkout_refusal::<_>
crates/gameplay/durability/src/durability/db.rs:122 oteryn_gameplay_durability::durability::db::observe_checkout_refusal::<_>
crates/gameplay/durability/src/durability/db.rs:124 oteryn_gameplay_durability::durability::db::observe_checkout_refusal::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:124 oteryn_gameplay_durability::durability::db::observe_checkout_refusal::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:137 oteryn_gameplay_durability::durability::db::note_checkout_refusal
crates/gameplay/durability/src/durability/db.rs:138 oteryn_gameplay_durability::durability::db::note_checkout_refusal::{closure#0}
crates/gameplay/durability/src/durability/db.rs:147 oteryn_gameplay_durability::durability::db::with_holder_contention::<_>
crates/gameplay/durability/src/durability/db.rs:147 oteryn_gameplay_durability::durability::db::with_holder_contention::<_>
crates/gameplay/durability/src/durability/db.rs:147 oteryn_gameplay_durability::durability::db::with_holder_contention::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:147 oteryn_gameplay_durability::durability::db::with_holder_contention::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:153 oteryn_gameplay_durability::durability::db::note_holder_contention
crates/gameplay/durability/src/durability/db.rs:154 oteryn_gameplay_durability::durability::db::note_holder_contention::{closure#0}
crates/gameplay/durability/src/durability/db.rs:162 oteryn_gameplay_durability::durability::db::with_holder_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:162 oteryn_gameplay_durability::durability::db::with_holder_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:164 oteryn_gameplay_durability::durability::db::with_holder_deadline::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:164 oteryn_gameplay_durability::durability::db::with_holder_deadline::<oteryn_gameplay_durability::durability::db::wp3_root_contract_tests::expired_join_deadline_does_not_refuse_a_pass_start::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:164 oteryn_gameplay_durability::durability::db::with_holder_deadline::<oteryn_gameplay_durability::durability::db::wp3_root_contract_tests::postgres_lock_timeout_uses_pass_bound_after_expired_join_and_never_disables::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:169 oteryn_gameplay_durability::durability::db::outside_holder_deadline::<<oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once_inner::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:169 oteryn_gameplay_durability::durability::db::outside_holder_deadline::<<oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once_inner::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:174 oteryn_gameplay_durability::durability::db::fresh_pass_issuance_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:174 oteryn_gameplay_durability::durability::db::fresh_pass_issuance_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:174 oteryn_gameplay_durability::durability::db::fresh_pass_issuance_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:174 oteryn_gameplay_durability::durability::db::fresh_pass_issuance_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:179 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:179 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:179 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:179 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:180 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:180 oteryn_gameplay_durability::durability::db::with_pass_issuance_deadline::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:185 oteryn_gameplay_durability::durability::db::with_issued_receipt_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:185 oteryn_gameplay_durability::durability::db::with_issued_receipt_deadline::<_>
crates/gameplay/durability/src/durability/db.rs:188 oteryn_gameplay_durability::durability::db::with_issued_receipt_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:188 oteryn_gameplay_durability::durability::db::with_issued_receipt_deadline::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:194 oteryn_gameplay_durability::durability::db::pass_issuance_deadline
crates/gameplay/durability/src/durability/db.rs:195 oteryn_gameplay_durability::durability::db::pass_issuance_deadline::{closure#0}
crates/gameplay/durability/src/durability/db.rs:198 oteryn_gameplay_durability::durability::db::holder_deadline
crates/gameplay/durability/src/durability/db.rs:199 oteryn_gameplay_durability::durability::db::holder_deadline::{closure#0}
crates/gameplay/durability/src/durability/db.rs:204 oteryn_gameplay_durability::durability::db::join_leaf_deadline_from
crates/gameplay/durability/src/durability/db.rs:208 oteryn_gameplay_durability::durability::db::join_leaf_deadline_from::{closure#0}
crates/gameplay/durability/src/durability/db.rs:215 oteryn_gameplay_durability::durability::db::with_holder_trace::<_>
crates/gameplay/durability/src/durability/db.rs:215 oteryn_gameplay_durability::durability::db::with_holder_trace::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:219 oteryn_gameplay_durability::durability::db::holder_trace
crates/gameplay/durability/src/durability/db.rs:220 oteryn_gameplay_durability::durability::db::holder_trace::{closure#0}
crates/gameplay/durability/src/durability/db.rs:224 oteryn_gameplay_durability::durability::db::format_trace
crates/gameplay/durability/src/durability/db.rs:235 oteryn_gameplay_durability::durability::db::site_text
crates/gameplay/durability/src/durability/db.rs:236 oteryn_gameplay_durability::durability::db::site_text::{closure#0}
crates/gameplay/durability/src/durability/db.rs:240 oteryn_gameplay_durability::durability::db::tally
crates/gameplay/durability/src/durability/db.rs:241 oteryn_gameplay_durability::durability::db::tally::{closure#0}
crates/gameplay/durability/src/durability/db.rs:246 oteryn_gameplay_durability::durability::db::tally::{closure#1}
crates/gameplay/durability/src/durability/db.rs:253 oteryn_gameplay_durability::durability::db::dominant
crates/gameplay/durability/src/durability/db.rs:256 oteryn_gameplay_durability::durability::db::dominant::{closure#0}
crates/gameplay/durability/src/durability/db.rs:257 oteryn_gameplay_durability::durability::db::dominant::{closure#1}
crates/gameplay/durability/src/durability/db.rs:277 oteryn_gameplay_durability::durability::db::note_wait_refused
crates/gameplay/durability/src/durability/db.rs:285 oteryn_gameplay_durability::durability::db::note_wait_refused::{closure#0}
crates/gameplay/durability/src/durability/db.rs:286 oteryn_gameplay_durability::durability::db::note_wait_refused::{closure#1}
crates/gameplay/durability/src/durability/db.rs:309 oteryn_gameplay_durability::durability::db::finish_wait
crates/gameplay/durability/src/durability/db.rs:312 oteryn_gameplay_durability::durability::db::finish_wait::{closure#0}
crates/gameplay/durability/src/durability/db.rs:319 oteryn_gameplay_durability::durability::db::holder_wait_line
crates/gameplay/durability/src/durability/db.rs:336 oteryn_gameplay_durability::durability::db::pass_slow_line
crates/gameplay/durability/src/durability/db.rs:354 oteryn_gameplay_durability::durability::db::holder_stuck_line
crates/gameplay/durability/src/durability/db.rs:371 oteryn_gameplay_durability::durability::db::record_refused_checkout
crates/gameplay/durability/src/durability/db.rs:375 oteryn_gameplay_durability::durability::db::record_refused_checkout::{closure#0}
crates/gameplay/durability/src/durability/db.rs:375 oteryn_gameplay_durability::durability::db::record_refused_checkout::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:383 oteryn_gameplay_durability::durability::db::record_checkout
crates/gameplay/durability/src/durability/db.rs:387 oteryn_gameplay_durability::durability::db::record_checkout::{closure#0}
crates/gameplay/durability/src/durability/db.rs:404 oteryn_gameplay_durability::durability::db::start_holder_diagnostics
crates/gameplay/durability/src/durability/db.rs:406 oteryn_gameplay_durability::durability::db::start_holder_diagnostics::{closure#0}
crates/gameplay/durability/src/durability/db.rs:408 oteryn_gameplay_durability::durability::db::start_holder_diagnostics::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:418 oteryn_gameplay_durability::durability::db::try_send_holder_wait
crates/gameplay/durability/src/durability/db.rs:428 oteryn_gameplay_durability::durability::db::emit_holder_wait
crates/gameplay/durability/src/durability/db.rs:460 oteryn_gameplay_durability::durability::db::record_holder_usage
crates/gameplay/durability/src/durability/db.rs:469 oteryn_gameplay_durability::durability::db::record_holder_use
crates/gameplay/durability/src/durability/db.rs:479 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#0}
crates/gameplay/durability/src/durability/db.rs:485 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#1}
crates/gameplay/durability/src/durability/db.rs:490 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#2}
crates/gameplay/durability/src/durability/db.rs:512 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#3}
crates/gameplay/durability/src/durability/db.rs:513 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#4}
crates/gameplay/durability/src/durability/db.rs:514 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#5}
crates/gameplay/durability/src/durability/db.rs:529 oteryn_gameplay_durability::durability::db::record_holder_use::{closure#6}
crates/gameplay/durability/src/durability/db.rs:557 oteryn_gameplay_durability::durability::db::reported_callers
crates/gameplay/durability/src/durability/db.rs:558 oteryn_gameplay_durability::durability::db::reported_callers::{closure#0}
crates/gameplay/durability/src/durability/db.rs:561 oteryn_gameplay_durability::durability::db::reported_callers::{closure#1}
crates/gameplay/durability/src/durability/db.rs:564 oteryn_gameplay_durability::durability::db::reported_callers::{closure#2}
crates/gameplay/durability/src/durability/db.rs:597 oteryn_gameplay_durability::durability::db::millis
crates/gameplay/durability/src/durability/db.rs:613 <oteryn_gameplay_durability::durability::db::PassOwner>::new
crates/gameplay/durability/src/durability/db.rs:623 <oteryn_gameplay_durability::durability::db::PassOwner>::emit
crates/gameplay/durability/src/durability/db.rs:634 <oteryn_gameplay_durability::durability::db::PassOwner as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:674 <oteryn_gameplay_durability::durability::db::RootResidentLedger>::new
crates/gameplay/durability/src/durability/db.rs:681 <oteryn_gameplay_durability::durability::db::RootResidentLedger>::try_reserve
crates/gameplay/durability/src/durability/db.rs:702 <oteryn_gameplay_durability::durability::db::RootResidentLedger>::release
crates/gameplay/durability/src/durability/db.rs:705 <oteryn_gameplay_durability::durability::db::RootResidentLedger>::release::{closure#0}
crates/gameplay/durability/src/durability/db.rs:728 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission>::try_acquire
crates/gameplay/durability/src/durability/db.rs:728 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission>::try_acquire
crates/gameplay/durability/src/durability/db.rs:735 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission>::commit
crates/gameplay/durability/src/durability/db.rs:735 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission>::commit
crates/gameplay/durability/src/durability/db.rs:741 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:741 <oteryn_gameplay_durability::durability::db::ProductionRootAdmission as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:756 <oteryn_gameplay_durability::durability::db::RootLedgerHandle>::ledger
crates/gameplay/durability/src/durability/db.rs:770 <oteryn_gameplay_durability::durability::db::RootBudgetAdapter as sqlx_core::net::socket::buffered::ResourceBudget>::try_reserve
crates/gameplay/durability/src/durability/db.rs:777 <oteryn_gameplay_durability::durability::db::RootBudgetAdapter as sqlx_core::net::socket::buffered::ResourceBudget>::release
crates/gameplay/durability/src/durability/db.rs:788 <oteryn_gameplay_durability::durability::db::RootIReservation>::try_new
crates/gameplay/durability/src/durability/db.rs:793 <oteryn_gameplay_durability::durability::db::RootIReservation>::resource_budget
crates/gameplay/durability/src/durability/db.rs:806 <oteryn_gameplay_durability::durability::db::RootIReservation as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:815 oteryn_gameplay_durability::durability::db::checked_charge_add
crates/gameplay/durability/src/durability/db.rs:821 oteryn_gameplay_durability::durability::db::checked_runtime_stack_reservation
crates/gameplay/durability/src/durability/db.rs:830 oteryn_gameplay_durability::durability::db::conservative_heap_resident_charge
crates/gameplay/durability/src/durability/db.rs:849 oteryn_gameplay_durability::durability::db::conservative_heap_resident_charge::{closure#0}
crates/gameplay/durability/src/durability/db.rs:850 oteryn_gameplay_durability::durability::db::conservative_heap_resident_charge::{closure#1}
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<core::sync::atomic::Atomic<bool>>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<oteryn_gameplay_durability::durability::db::RootBudgetAdapter>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<oteryn_gameplay_durability::durability::db::RootICharge>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<std::sync::once_lock::OnceLock<core::option::Option<alloc::sync::Arc<oteryn_gameplay_durability::durability::staff::trust::StaffTrust>>>>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<std::sync::once_lock::OnceLock<core::option::Option<sqlx_core::pool::Pool<sqlx_postgres::database::Postgres>>>>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<std::sync::poison::mutex::Mutex<oteryn_gameplay_durability::durability::db::holder_queue::HolderQueue>>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<tokio::runtime::runtime::Runtime>
crates/gameplay/durability/src/durability/db.rs:855 oteryn_gameplay_durability::durability::db::arc_allocation_request::<tokio::sync::mutex::Mutex<()>>
crates/gameplay/durability/src/durability/db.rs:864 oteryn_gameplay_durability::durability::db::root_i_reservation_bytes
crates/gameplay/durability/src/durability/db.rs:955 <oteryn_gameplay_durability::durability::db::FixedText<39>>::new
crates/gameplay/durability/src/durability/db.rs:962 <oteryn_gameplay_durability::durability::db::FixedText<39>>::as_str
crates/gameplay/durability/src/durability/db.rs:968 <oteryn_gameplay_durability::durability::db::FixedText<39> as core::fmt::Write>::write_str
crates/gameplay/durability/src/durability/db.rs:979 oteryn_gameplay_durability::durability::db::retain_transport_ip_text
crates/gameplay/durability/src/durability/db.rs:985 oteryn_gameplay_durability::durability::db::checked_retained_config_input_len
crates/gameplay/durability/src/durability/db.rs:986 oteryn_gameplay_durability::durability::db::checked_retained_config_input_len::{closure#0}
crates/gameplay/durability/src/durability/db.rs:993 oteryn_gameplay_durability::durability::db::validate_retained_config_input_lengths
crates/gameplay/durability/src/durability/db.rs:1008 oteryn_gameplay_durability::durability::db::validate_dns_server_name
crates/gameplay/durability/src/durability/db.rs:1020 oteryn_gameplay_durability::durability::db::validate_dns_server_name::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1028 oteryn_gameplay_durability::durability::db::checked_root_der_total
crates/gameplay/durability/src/durability/db.rs:1038 oteryn_gameplay_durability::durability::db::validate_root_ca_pem
crates/gameplay/durability/src/durability/db.rs:1043 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1052 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#1}
crates/gameplay/durability/src/durability/db.rs:1072 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#3}
crates/gameplay/durability/src/durability/db.rs:1102 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#4}
crates/gameplay/durability/src/durability/db.rs:1105 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#5}
crates/gameplay/durability/src/durability/db.rs:1110 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#6}
crates/gameplay/durability/src/durability/db.rs:1126 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#7}
crates/gameplay/durability/src/durability/db.rs:1135 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#8}
crates/gameplay/durability/src/durability/db.rs:1136 oteryn_gameplay_durability::durability::db::validate_root_ca_pem::{closure#9}
crates/gameplay/durability/src/durability/db.rs:1157 oteryn_gameplay_durability::durability::db::retain_exact_string
crates/gameplay/durability/src/durability/db.rs:1166 oteryn_gameplay_durability::durability::db::retain_exact_bytes
crates/gameplay/durability/src/durability/db.rs:1194 <oteryn_gameplay_durability::durability::db::DurabilityRootConfig>::new
crates/gameplay/durability/src/durability/db.rs:1238 <oteryn_gameplay_durability::durability::db::DurabilityRootConfig>::new_with_ledger
crates/gameplay/durability/src/durability/db.rs:1309 <oteryn_gameplay_durability::durability::db::DurabilityRootConfig>::into_connect_options
crates/gameplay/durability/src/durability/db.rs:1377 oteryn_gameplay_durability::durability::db::build_wp3_runtime_owned
crates/gameplay/durability/src/durability/db.rs:1392 oteryn_gameplay_durability::durability::db::production_runtime_handle
crates/gameplay/durability/src/durability/db.rs:1392 oteryn_gameplay_durability::durability::db::production_runtime_handle
crates/gameplay/durability/src/durability/db.rs:1415 oteryn_gameplay_durability::durability::db::build_production_root_pool
crates/gameplay/durability/src/durability/db.rs:1463 <oteryn_gameplay_durability::durability::db::RootRuntime>::handle
crates/gameplay/durability/src/durability/db.rs:1518 <oteryn_gameplay_durability::durability::db::BootPassDeadline as core::ops::drop::Drop>::drop
crates/gameplay/durability/src/durability/db.rs:1530 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_periodic_lock_budget::<_>
crates/gameplay/durability/src/durability/db.rs:1530 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_periodic_lock_budget::<_>
crates/gameplay/durability/src/durability/db.rs:1537 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_holder::<_>
crates/gameplay/durability/src/durability/db.rs:1541 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_holder::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1553 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation::<_>
crates/gameplay/durability/src/durability/db.rs:1553 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation::<_>
crates/gameplay/durability/src/durability/db.rs:1560 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1560 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1572 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation_progress::<_>
crates/gameplay/durability/src/durability/db.rs:1572 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation_progress::<_>
crates/gameplay/durability/src/durability/db.rs:1577 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation_progress::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1577 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_operation_progress::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1588 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_sweep_progress::<_>
crates/gameplay/durability/src/durability/db.rs:1588 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_sweep_progress::<_>
crates/gameplay/durability/src/durability/db.rs:1593 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_sweep_progress::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1593 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_background_sweep_progress::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1602 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::next_house_disposition
crates/gameplay/durability/src/durability/db.rs:1602 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::next_house_disposition
crates/gameplay/durability/src/durability/db.rs:1604 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::next_house_disposition::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1604 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::next_house_disposition::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1610 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::new
crates/gameplay/durability/src/durability/db.rs:1671 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::chat_relay_connect_options
crates/gameplay/durability/src/durability/db.rs:1671 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::chat_relay_connect_options
crates/gameplay/durability/src/durability/db.rs:1676 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::retained_receipt_publisher_connect_options
crates/gameplay/durability/src/durability/db.rs:1680 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::retained_receipt_publisher_pool
crates/gameplay/durability/src/durability/db.rs:1687 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::retained_receipt_publisher_pool::{closure#1}
crates/gameplay/durability/src/durability/db.rs:1749 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_holder_owner::<_>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_owned::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_receipt_authorized::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<<oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1757 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_task::<_>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<<oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_owned::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_receipt_authorized::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1776 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_on_runtime::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<<oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], <oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder::{closure#0}>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], <oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder::{closure#0}>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_owned::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_receipt_authorized::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#1}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, oteryn_gameplay_durability::durability::db::foreground::tests::nbhold_background_scope_inherits_root_tasks_and_cancels_without_a_ticket::{closure#0}::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, oteryn_gameplay_durability::durability::db::holder_wait_tests::a_root_task_inherits_the_trace_of_the_task_that_spawned_it::{closure#0}::{closure#1}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<[u8; 16], tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}>>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_owned::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_receipt_authorized::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1788 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::spawn_untraced::<tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<alloc::sync::Arc<core::sync::atomic::Atomic<bool>>>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<core::option::Option<tokio::time::instant::Instant>, tokio::task::task_local::TaskLocalFuture<alloc::vec::Vec<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Arc<core::sync::atomic::Atomic<bool>>)>, tokio::task::task_local::TaskLocalFuture<core::option::Option<(alloc::sync::Arc<oteryn_gameplay_durability::durability::db::foreground::HolderPriority>, alloc::sync::Weak<std::sync::once_lock::OnceLock<std::time::Instant>>)>, tokio::task::task_local::TaskLocalFuture<oteryn_gameplay_durability::durability::db::holder_queue::OwnerKey, oteryn_gameplay_durability::durability::db::holder_wait_tests::a_root_task_inherits_the_trace_of_the_task_that_spawned_it::{closure#0}::{closure#0}::{closure#0}>>>>>>>>
crates/gameplay/durability/src/durability/db.rs:1803 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::request_ready
crates/gameplay/durability/src/durability/db.rs:1809 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder
crates/gameplay/durability/src/durability/db.rs:1812 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::recover_retired_holder::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1822 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_ready
crates/gameplay/durability/src/durability/db.rs:1822 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_ready::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1855 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_ready
crates/gameplay/durability/src/durability/db.rs:1860 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_acquire_ready
crates/gameplay/durability/src/durability/db.rs:1865 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::legacy_checkout::<oteryn_gameplay_durability::durability::db::IssuedSemanticPass>
crates/gameplay/durability/src/durability/db.rs:1865 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::legacy_checkout::<sqlx_core::pool::connection::PoolConnection<sqlx_postgres::database::Postgres>>
crates/gameplay/durability/src/durability/db.rs:1873 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_ready_at
crates/gameplay/durability/src/durability/db.rs:1879 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_ready_at::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1879 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_ready_at::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1897 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_ready_at::{closure#1}
crates/gameplay/durability/src/durability/db.rs:1923 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_idle_holder
crates/gameplay/durability/src/durability/db.rs:1933 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_idle_holder::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1939 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::record_holder_checkout
crates/gameplay/durability/src/durability/db.rs:1965 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_contended
crates/gameplay/durability/src/durability/db.rs:1965 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_contended
crates/gameplay/durability/src/durability/db.rs:1975 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_contended::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1975 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_contended::{closure#0}
crates/gameplay/durability/src/durability/db.rs:1979 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_owner_description
crates/gameplay/durability/src/durability/db.rs:1979 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_owner_description
crates/gameplay/durability/src/durability/db.rs:2005 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_owner_description::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2005 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_owner_description::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2011 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_waiter
crates/gameplay/durability/src/durability/db.rs:2016 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_waiter_by
crates/gameplay/durability/src/durability/db.rs:2020 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_waiter_by::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2020 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_waiter_by::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2025 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::without_holder_reservation::<_>
crates/gameplay/durability/src/durability/db.rs:2025 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::without_holder_reservation::<_>
crates/gameplay/durability/src/durability/db.rs:2025 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::without_holder_reservation::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2025 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::without_holder_reservation::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2031 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::has_holder_waiter
crates/gameplay/durability/src/durability/db.rs:2031 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::has_holder_waiter
crates/gameplay/durability/src/durability/db.rs:2032 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::has_holder_waiter::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2032 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::has_holder_waiter::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2047 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_holder_turn
crates/gameplay/durability/src/durability/db.rs:2051 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_holder_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2060 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_parked_turn
crates/gameplay/durability/src/durability/db.rs:2060 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_parked_turn
crates/gameplay/durability/src/durability/db.rs:2065 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_parked_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2065 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_parked_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2072 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of
crates/gameplay/durability/src/durability/db.rs:2077 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2082 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2083 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/db.rs:2083 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/db.rs:2092 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_turn_of::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/db.rs:2115 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_turn
crates/gameplay/durability/src/durability/db.rs:2115 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_turn
crates/gameplay/durability/src/durability/db.rs:2119 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2119 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2126 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once
crates/gameplay/durability/src/durability/db.rs:2126 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2131 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2131 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2148 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once_inner
crates/gameplay/durability/src/durability/db.rs:2148 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_ready_once_inner::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2167 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_holder
crates/gameplay/durability/src/durability/db.rs:2167 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_holder::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2172 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_holder::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2172 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::maintain_holder::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2244 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::report_stuck_holder
crates/gameplay/durability/src/durability/db.rs:2244 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::report_stuck_holder
crates/gameplay/durability/src/durability/db.rs:2245 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::report_stuck_holder::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2245 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::report_stuck_holder::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2264 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::is_ready
crates/gameplay/durability/src/durability/db.rs:2270 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::background_holder_ready
crates/gameplay/durability/src/durability/db.rs:2277 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_scheduled_holder_turn
crates/gameplay/durability/src/durability/db.rs:2277 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_scheduled_holder_turn
crates/gameplay/durability/src/durability/db.rs:2277 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_scheduled_holder_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2277 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::await_scheduled_holder_turn::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2300 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::holder_return_notification
crates/gameplay/durability/src/durability/db.rs:2311 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_holder_retry
crates/gameplay/durability/src/durability/db.rs:2315 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::wait_holder_retry::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2334 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::has_ready_demand
crates/gameplay/durability/src/durability/db.rs:2340 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::root_identity
crates/gameplay/durability/src/durability/db.rs:2346 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::root_liveness
crates/gameplay/durability/src/durability/db.rs:2355 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::boot_pass_deadline
crates/gameplay/durability/src/durability/db.rs:2364 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::pass_deadline
crates/gameplay/durability/src/durability/db.rs:2370 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::foreground_demand
crates/gameplay/durability/src/durability/db.rs:2374 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::foreground_demand::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2383 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_issue_background_semantic_pass
crates/gameplay/durability/src/durability/db.rs:2390 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_background_semantic_pass
crates/gameplay/durability/src/durability/db.rs:2415 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_background_ready
crates/gameplay/durability/src/durability/db.rs:2423 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_background_ready::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2432 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_background_ready::{closure#1}
crates/gameplay/durability/src/durability/db.rs:2436 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_background_ready::{closure#2}
crates/gameplay/durability/src/durability/db.rs:2452 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_issue_semantic_pass
crates/gameplay/durability/src/durability/db.rs:2456 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_issue_semantic_pass_at
crates/gameplay/durability/src/durability/db.rs:2461 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_semantic_pass
crates/gameplay/durability/src/durability/db.rs:2465 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_semantic_pass_at
crates/gameplay/durability/src/durability/db.rs:2493 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_issue_semantic_pass_by
crates/gameplay/durability/src/durability/db.rs:2500 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::try_issue_semantic_pass_by_at
crates/gameplay/durability/src/durability/db.rs:2520 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::semantic_deadline
crates/gameplay/durability/src/durability/db.rs:2527 oteryn_gameplay_durability::durability::db::bounded_pass_deadline
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<_>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<i16>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>
crates/gameplay/durability/src/durability/db.rs:2531 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV2>
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<i16>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2536 oteryn_gameplay_durability::durability::db::await_root_task::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV2>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2560 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::result
crates/gameplay/durability/src/durability/db.rs:2560 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::result
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64)>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64)>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<i16>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<i16>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>>::finish
crates/gameplay/durability/src/durability/db.rs:2564 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>>::finish::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2568 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::finish_receipted_write
crates/gameplay/durability/src/durability/db.rs:2568 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::finish_receipted_write
crates/gameplay/durability/src/durability/db.rs:2568 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::finish_receipted_write::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2568 <oteryn_gameplay_durability::durability::db::SemanticPassReturn<_>>::finish_receipted_write::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2582 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::extended_to_join
crates/gameplay/durability/src/durability/db.rs:2582 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::extended_to_join
crates/gameplay/durability/src/durability/db.rs:2591 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::with_market_expiry_budget
crates/gameplay/durability/src/durability/db.rs:2591 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::with_market_expiry_budget
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2597 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2606 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2608 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxOutcome<()>, oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxError>, core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_inbox_authority<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_inbox_mint<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::apply_store_delivery_with_hireling::{closure#0}::{closure#4}>::{closure#0}::{closure#0}>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<i16, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2618 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxOutcome<()>, oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxError>, core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_inbox_authority<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_inbox_mint<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::apply_store_delivery_with_hireling::{closure#0}::{closure#4}>::{closure#0}::{closure#0}>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<i16, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2633 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_with_context::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxOutcome<()>, oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxError>, core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_inbox_authority<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_inbox_mint<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::apply_store_delivery_with_hireling::{closure#0}::{closure#4}>::{closure#0}::{closure#0}>::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<i16, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2638 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::a_busy_holder_retry_wins_against_background_passes::{closure#0}::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(), oteryn_gameplay_durability::durability::db::runtime_scope_identity_red_tests::nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window::{closure#0}::{closure#0}::{closure#0}::{closure#1}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64), <oteryn_gameplay_durability::durability::fresh_admission::FreshAdmissionStore>::current_session_at::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_world_catalogue::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::verify_cutover_authority::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, oteryn_gameplay_durability::durability::character_death::promotion::held_blessings::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#0}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_channel_position_consumers::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#1}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<bool, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (core::option::Option<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}>, core::marker::PhantomData<core::future::ready::Ready<bool>>), <oteryn_gameplay_durability::durability::db::DurabilityRoot>::place_and_consume_under_fence<oteryn_gameplay_durability::durability::boss_encounter::activity_assignment_tests::qualify_live_respawn_retention::{closure#0}::{closure#2}, core::future::ready::Ready<bool>>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::checkout_current_character::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxOutcome<()>, oteryn_gameplay_durability::durability::character_inbox::reward_claim::RewardClaimInboxError>, core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::with_inbox_authority<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_inbox_mint<(), core::option::Option<core::result::Result<oteryn_gameplay_durability::durability::store::codec::DeliveryReceipt, oteryn_gameplay_durability::durability::store::storage::StoreDurabilityError>>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::apply_store_delivery_with_hireling::{closure#0}::{closure#4}>::{closure#0}::{closure#0}>::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::initialize_character_progression<50>::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::reset_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_highscore_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_loyalty_v2_page::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_character_wheel::{closure#0}::{closure#1}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<i16, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<i16, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<i16, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::terminal_state_for_record_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome, <oteryn_gameplay_durability::durability::db::DurabilityRoot>::assign_house_scope::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, oteryn_gameplay_durability::durability::highscores_catalogue::answer_session_inner::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::commit_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2, <oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::reconcile_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2653 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run_before_pool_return::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, (), <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::run<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::JournalBackend>::run_pass<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1, <oteryn_gameplay_durability::durability::admission_journal::AdmissionReconnectJournal>::prepare_internal::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64)>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<(oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>, i64)>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<<oteryn_gameplay_durability::durability::AdmissionReconnectJournalV2>::prepare_replacement_internal::{closure#0}::ReplacementPassResult>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<alloc::vec::Vec<oteryn_protocol_oteryn::highscores_catalogue::BattlEyeEntry>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<(), oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<alloc::vec::Vec<alloc::string::String>, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityRecord, oteryn_gameplay_durability::durability::character_authority::CharacterAuthorityError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_progression::ProgressionInitializationOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::character_wheel::WheelResetOutcome, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotPage, oteryn_gameplay_durability::durability::highscore_snapshot::SnapshotError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<core::result::Result<oteryn_gameplay_progression::wheel::WheelAllocation, oteryn_gameplay_durability::durability::character_progression::CharacterProgressionError>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<i16>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<i16>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_durability::durability::house_scope_handoff::HouseScopeAssignmentOutcome>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::GameSessionAuthoritySnapshot<oteryn_gameplay_foundation::foundation::admission::AuthenticatedTransportRefV1>>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectCommitDispositionV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectDurableReconciliationSnapshotV2>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>
crates/gameplay/durability/src/durability/db.rs:2667 <oteryn_gameplay_durability::durability::db::IssuedSemanticPass>::return_result::<oteryn_gameplay_foundation::foundation::admission::ReconnectPrepareDispositionV1>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2726 oteryn_gameplay_durability::durability::db::begin_semantic_transaction
crates/gameplay/durability/src/durability/db.rs:2729 oteryn_gameplay_durability::durability::db::begin_semantic_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2734 oteryn_gameplay_durability::durability::db::begin_observation_transaction
crates/gameplay/durability/src/durability/db.rs:2737 oteryn_gameplay_durability::durability::db::begin_observation_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2747 oteryn_gameplay_durability::durability::db::begin_locking_observation_transaction
crates/gameplay/durability/src/durability/db.rs:2747 oteryn_gameplay_durability::durability::db::begin_locking_observation_transaction
crates/gameplay/durability/src/durability/db.rs:2750 oteryn_gameplay_durability::durability::db::begin_locking_observation_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2750 oteryn_gameplay_durability::durability::db::begin_locking_observation_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2762 oteryn_gameplay_durability::durability::db::begin_sculpture_observation
crates/gameplay/durability/src/durability/db.rs:2765 oteryn_gameplay_durability::durability::db::begin_sculpture_observation::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2778 oteryn_gameplay_durability::durability::db::bound_periodic_lock_wait
crates/gameplay/durability/src/durability/db.rs:2780 oteryn_gameplay_durability::durability::db::bound_periodic_lock_wait::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2787 oteryn_gameplay_durability::durability::db::begin_transaction
crates/gameplay/durability/src/durability/db.rs:2791 oteryn_gameplay_durability::durability::db::begin_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2802 oteryn_gameplay_durability::durability::db::begin_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2808 oteryn_gameplay_durability::durability::db::begin_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2860 oteryn_gameplay_durability::durability::db::postgres_lock_timeout_millis
crates/gameplay/durability/src/durability/db.rs:2871 oteryn_gameplay_durability::durability::db::read_command_receipt
crates/gameplay/durability/src/durability/db.rs:2871 oteryn_gameplay_durability::durability::db::read_command_receipt
crates/gameplay/durability/src/durability/db.rs:2876 oteryn_gameplay_durability::durability::db::read_command_receipt::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2876 oteryn_gameplay_durability::durability::db::read_command_receipt::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2884 oteryn_gameplay_durability::durability::db::read_command_receipt::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2884 oteryn_gameplay_durability::durability::db::read_command_receipt::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2894 oteryn_gameplay_durability::durability::db::begin_type2_transaction
crates/gameplay/durability/src/durability/db.rs:2897 oteryn_gameplay_durability::durability::db::begin_type2_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2910 oteryn_gameplay_durability::durability::db::commit_semantic_transaction
crates/gameplay/durability/src/durability/db.rs:2913 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2914 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2915 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2915 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2920 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/db.rs:2924 oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2928 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction
crates/gameplay/durability/src/durability/db.rs:2928 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction
crates/gameplay/durability/src/durability/db.rs:2932 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2932 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2933 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2933 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2935 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2935 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2937 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2937 oteryn_gameplay_durability::durability::db::commit_store_retrieval_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2946 oteryn_gameplay_durability::durability::db::observe_store_command_commit::<_>
crates/gameplay/durability/src/durability/db.rs:2946 oteryn_gameplay_durability::durability::db::observe_store_command_commit::<_>
crates/gameplay/durability/src/durability/db.rs:2950 oteryn_gameplay_durability::durability::db::observe_store_command_commit::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2950 oteryn_gameplay_durability::durability::db::observe_store_command_commit::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2955 oteryn_gameplay_durability::durability::db::observe_house_command_commit::<_>
crates/gameplay/durability/src/durability/db.rs:2955 oteryn_gameplay_durability::durability::db::observe_house_command_commit::<_>
crates/gameplay/durability/src/durability/db.rs:2958 oteryn_gameplay_durability::durability::db::observe_house_command_commit::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2958 oteryn_gameplay_durability::durability::db::observe_house_command_commit::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2962 oteryn_gameplay_durability::durability::db::house_command_commit_issued
crates/gameplay/durability/src/durability/db.rs:2963 oteryn_gameplay_durability::durability::db::house_command_commit_issued::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2963 oteryn_gameplay_durability::durability::db::house_command_commit_issued::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2966 oteryn_gameplay_durability::durability::db::house_command_ordinal_issued
crates/gameplay/durability/src/durability/db.rs:2966 oteryn_gameplay_durability::durability::db::house_command_ordinal_issued
crates/gameplay/durability/src/durability/db.rs:2974 oteryn_gameplay_durability::durability::db::commit_semantic_read
crates/gameplay/durability/src/durability/db.rs:2977 oteryn_gameplay_durability::durability::db::commit_semantic_read::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2978 oteryn_gameplay_durability::durability::db::commit_semantic_read::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2991 oteryn_gameplay_durability::durability::db::with_stalled_food_mint_response::<_>
crates/gameplay/durability/src/durability/db.rs:2991 oteryn_gameplay_durability::durability::db::with_stalled_food_mint_response::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:2993 oteryn_gameplay_durability::durability::db::with_stalled_food_mint_response::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3004 oteryn_gameplay_durability::durability::db::commit_food_mint_for_test::<<oteryn_gameplay_durability::durability::item_mint_audit::Type2Transaction>::commit::{closure#0}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/db.rs:3014 oteryn_gameplay_durability::durability::db::with_stalled_commit_response::<<oteryn_gameplay_durability::durability::item_mint_audit::Type2Transaction>::commit::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:3014 oteryn_gameplay_durability::durability::db::with_stalled_commit_response::<<oteryn_gameplay_durability::durability::item_mint_audit::Type2Transaction>::commit::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3016 oteryn_gameplay_durability::durability::db::with_stalled_commit_response::<<oteryn_gameplay_durability::durability::item_mint_audit::Type2Transaction>::commit::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3025 oteryn_gameplay_durability::durability::db::with_store_commit_ack_loss::<_>
crates/gameplay/durability/src/durability/db.rs:3025 oteryn_gameplay_durability::durability::db::with_store_commit_ack_loss::<_>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3027 oteryn_gameplay_durability::durability::db::with_store_commit_ack_loss::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3040 oteryn_gameplay_durability::durability::db::commit_transaction
crates/gameplay/durability/src/durability/db.rs:3040 oteryn_gameplay_durability::durability::db::commit_transaction::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3049 oteryn_gameplay_durability::durability::db::commit_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/db.rs:3055 oteryn_gameplay_durability::durability::db::commit_semantic_transaction_by::<oteryn_gameplay_durability::durability::db::commit_semantic_read::{closure#0}::{closure#0}, oteryn_gameplay_durability::durability::db::commit_transaction::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:3055 oteryn_gameplay_durability::durability::db::commit_semantic_transaction_by::<oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}, oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/db.rs:3062 oteryn_gameplay_durability::durability::db::commit_semantic_transaction_by::<oteryn_gameplay_durability::durability::db::commit_semantic_read::{closure#0}::{closure#0}, oteryn_gameplay_durability::durability::db::commit_transaction::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3062 oteryn_gameplay_durability::durability::db::commit_semantic_transaction_by::<oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}, oteryn_gameplay_durability::durability::db::commit_semantic_transaction::{closure#0}::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3077 oteryn_gameplay_durability::durability::db::connect
crates/gameplay/durability/src/durability/db.rs:3077 oteryn_gameplay_durability::durability::db::connect::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3153 oteryn_gameplay_durability::durability::db::lock_admission_domain
crates/gameplay/durability/src/durability/db.rs:3156 oteryn_gameplay_durability::durability::db::lock_admission_domain::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3207 oteryn_gameplay_durability::durability::db::lock_admission_domain::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3237 oteryn_gameplay_durability::durability::db::lock_admission_relations
crates/gameplay/durability/src/durability/db.rs:3239 oteryn_gameplay_durability::durability::db::lock_admission_relations::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3249 oteryn_gameplay_durability::durability::db::try_lock_admission_relations
crates/gameplay/durability/src/durability/db.rs:3249 oteryn_gameplay_durability::durability::db::try_lock_admission_relations
crates/gameplay/durability/src/durability/db.rs:3251 oteryn_gameplay_durability::durability::db::try_lock_admission_relations::{closure#0}
crates/gameplay/durability/src/durability/db.rs:3251 oteryn_gameplay_durability::durability::db::try_lock_admission_relations::{closure#0}
```

### `crates/gameplay/durability/src/durability/spell_item_transaction.rs`

```text
crates/gameplay/durability/src/durability/spell_item_transaction.rs:35 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemError as core::convert::From<oteryn_gameplay_durability::durability::DurabilityError>>::from
crates/gameplay/durability/src/durability/spell_item_transaction.rs:40 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemError as core::convert::From<sqlx_core::error::Error>>::from
crates/gameplay/durability/src/durability/spell_item_transaction.rs:40 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemError as core::convert::From<sqlx_core::error::Error>>::from
crates/gameplay/durability/src/durability/spell_item_transaction.rs:58 oteryn_gameplay_durability::durability::spell_item_transaction::read_source_item_description_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:58 oteryn_gameplay_durability::durability::spell_item_transaction::read_source_item_description_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:63 oteryn_gameplay_durability::durability::spell_item_transaction::read_source_item_description_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:63 oteryn_gameplay_durability::durability::spell_item_transaction::read_source_item_description_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:74 oteryn_gameplay_durability::durability::spell_item_transaction::begin_spell_owner_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:77 oteryn_gameplay_durability::durability::spell_item_transaction::begin_spell_owner_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:83 oteryn_gameplay_durability::durability::spell_item_transaction::begin_field_owner_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:83 oteryn_gameplay_durability::durability::spell_item_transaction::begin_field_owner_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:86 oteryn_gameplay_durability::durability::spell_item_transaction::begin_field_owner_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:86 oteryn_gameplay_durability::durability::spell_item_transaction::begin_field_owner_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:110 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines
crates/gameplay/durability/src/durability/spell_item_transaction.rs:117 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:120 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:120 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:125 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:126 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:129 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::drain_spell_item_deadlines::{closure#0}::{closure#1}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:175 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:175 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:183 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:183 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::read_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:189 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:189 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:196 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:196 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:199 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:199 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:203 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:203 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:204 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:204 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::observe_standing_player_tile::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:236 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:236 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:245 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:245 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:248 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:248 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:253 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:253 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:254 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:254 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:405 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:405 <oteryn_gameplay_durability::durability::db::DurabilityRoot>::commit_world_item_spell::<_>::{closure#0}::{closure#1}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:461 <oteryn_gameplay_durability::durability::spell_item_transaction::PreparedCompanionAcquisition>::from_spawn::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:461 <oteryn_gameplay_durability::durability::spell_item_transaction::PreparedCompanionAcquisition>::from_spawn::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:474 <oteryn_gameplay_durability::durability::spell_item_transaction::CompanionBinding>::json
crates/gameplay/durability/src/durability/spell_item_transaction.rs:474 <oteryn_gameplay_durability::durability::spell_item_transaction::CompanionBinding>::json
crates/gameplay/durability/src/durability/spell_item_transaction.rs:482 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::matches_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:482 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::matches_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:485 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::verify_staged_row
crates/gameplay/durability/src/durability/spell_item_transaction.rs:485 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::verify_staged_row
crates/gameplay/durability/src/durability/spell_item_transaction.rs:488 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::verify_staged_row::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:488 <oteryn_gameplay_durability::durability::spell_item_transaction::PendingCompanionAcquisition>::verify_staged_row::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:505 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::after_successful_commit
crates/gameplay/durability/src/durability/spell_item_transaction.rs:505 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::after_successful_commit
crates/gameplay/durability/src/durability/spell_item_transaction.rs:510 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::matches_spawn::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:510 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::matches_spawn::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:519 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::matches_spawn::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:519 <oteryn_gameplay_durability::durability::spell_item_transaction::CommittedCompanionAcquisition>::matches_spawn::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:535 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit
crates/gameplay/durability/src/durability/spell_item_transaction.rs:535 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit
crates/gameplay/durability/src/durability/spell_item_transaction.rs:542 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:542 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:557 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:557 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:562 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:562 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:577 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit_with_direct
crates/gameplay/durability/src/durability/spell_item_transaction.rs:577 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit_with_direct
crates/gameplay/durability/src/durability/spell_item_transaction.rs:583 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit_with_direct::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:583 oteryn_gameplay_durability::durability::spell_item_transaction::stage_spell_owner_commit_with_direct::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:603 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_with_direct_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:603 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_with_direct_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:608 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_with_direct_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:608 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_spell_owner_commit_with_direct_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:625 oteryn_gameplay_durability::durability::spell_item_transaction::companion_binding::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:625 oteryn_gameplay_durability::durability::spell_item_transaction::companion_binding::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:653 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:653 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:658 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:658 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:660 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:660 oteryn_gameplay_durability::durability::spell_item_transaction::record_companion_acquisition_in_transaction::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:668 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:668 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:672 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:672 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:682 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:682 oteryn_gameplay_durability::durability::spell_item_transaction::record_prepared_companion_acquisition_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:688 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:688 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:692 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:692 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:707 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:707 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:710 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:710 oteryn_gameplay_durability::durability::spell_item_transaction::reconcile_committed_companion_acquisition_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:770 <oteryn_gameplay_durability::durability::spell_item_transaction::DueSpellItemReadAuthority>::read_authority
crates/gameplay/durability/src/durability/spell_item_transaction.rs:770 <oteryn_gameplay_durability::durability::spell_item_transaction::DueSpellItemReadAuthority>::read_authority
crates/gameplay/durability/src/durability/spell_item_transaction.rs:779 oteryn_gameplay_durability::durability::spell_item_transaction::assert_due_spell_item_read_authority_in_transaction::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:779 oteryn_gameplay_durability::durability::spell_item_transaction::assert_due_spell_item_read_authority_in_transaction::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:789 oteryn_gameplay_durability::durability::spell_item_transaction::assert_due_spell_item_read_authority_in_transaction::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:789 oteryn_gameplay_durability::durability::spell_item_transaction::assert_due_spell_item_read_authority_in_transaction::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:836 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:836 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:840 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:840 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:844 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:844 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:847 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:847 oteryn_gameplay_durability::durability::spell_item_transaction::verify_paid_due_source::<_>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:864 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeAuthority>::world_bytes
crates/gameplay/durability/src/durability/spell_item_transaction.rs:867 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeAuthority>::channel_bytes
crates/gameplay/durability/src/durability/spell_item_transaction.rs:870 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeAuthority>::runtime_scope
crates/gameplay/durability/src/durability/spell_item_transaction.rs:873 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeAuthority>::ground_channel
crates/gameplay/durability/src/durability/spell_item_transaction.rs:878 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeAuthority>::generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:882 oteryn_gameplay_durability::durability::spell_item_transaction::check_scope_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:885 oteryn_gameplay_durability::durability::spell_item_transaction::check_scope_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:909 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::check_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:909 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::check_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:909 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::check_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:909 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::check_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:912 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::observed_at_unix_ms
crates/gameplay/durability/src/durability/spell_item_transaction.rs:912 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::observed_at_unix_ms
crates/gameplay/durability/src/durability/spell_item_transaction.rs:915 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::fence
crates/gameplay/durability/src/durability/spell_item_transaction.rs:915 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::fence
crates/gameplay/durability/src/durability/spell_item_transaction.rs:918 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::content_digest
crates/gameplay/durability/src/durability/spell_item_transaction.rs:918 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::content_digest
crates/gameplay/durability/src/durability/spell_item_transaction.rs:921 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::target
crates/gameplay/durability/src/durability/spell_item_transaction.rs:921 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::target
crates/gameplay/durability/src/durability/spell_item_transaction.rs:924 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::items
crates/gameplay/durability/src/durability/spell_item_transaction.rs:924 <oteryn_gameplay_durability::durability::spell_item_transaction::StandingTileRead>::items
crates/gameplay/durability/src/durability/spell_item_transaction.rs:930 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:930 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:939 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:939 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:945 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:945 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:953 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:953 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:956 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:956 oteryn_gameplay_durability::durability::spell_item_transaction::read_detached_standing_player_tile::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:971 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_with_recovery
crates/gameplay/durability/src/durability/spell_item_transaction.rs:971 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_with_recovery
crates/gameplay/durability/src/durability/spell_item_transaction.rs:980 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_with_recovery::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:980 oteryn_gameplay_durability::durability::spell_item_transaction::read_standing_player_tile_with_recovery::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1032 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1040 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1043 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1043 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1047 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_with_recovery
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1054 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_scope_with_recovery::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1062 oteryn_gameplay_durability::durability::spell_item_transaction::assert_creature_event_scope_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1068 oteryn_gameplay_durability::durability::spell_item_transaction::assert_creature_event_scope_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1073 oteryn_gameplay_durability::durability::spell_item_transaction::locked_scope_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1078 oteryn_gameplay_durability::durability::spell_item_transaction::locked_scope_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1081 oteryn_gameplay_durability::durability::spell_item_transaction::locked_scope_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1081 oteryn_gameplay_durability::durability::spell_item_transaction::locked_scope_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1096 oteryn_gameplay_durability::durability::spell_item_transaction::locked_scope_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1112 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1112 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1133 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1133 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1143 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1143 oteryn_gameplay_durability::durability::spell_item_transaction::run_detached_spell_map_read::<_, _>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1175 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::matches
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1175 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::matches
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1183 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::read_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1183 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::read_tile
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1186 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::read_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1186 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemScopeObservation>::read_tile::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1199 oteryn_gameplay_durability::durability::spell_item_transaction::lock_ground_scope
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1202 oteryn_gameplay_durability::durability::spell_item_transaction::lock_ground_scope::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1233 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1233 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1236 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1236 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1240 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_bounded
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1244 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_bounded::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1260 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_bounded::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1260 oteryn_gameplay_durability::durability::spell_item_transaction::expire_due_spell_items_bounded::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1289 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::scope_authority
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1289 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::scope_authority
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1299 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::channel_bytes
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1304 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::instance_bytes
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1310 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::scope_kind
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1317 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::connection_generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1317 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::connection_generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1320 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::character_lease_generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1320 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::character_lease_generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1323 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::character_id_bytes
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1326 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::command
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1329 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::game_session_id
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1329 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::game_session_id
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1332 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::runtime_scope
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1335 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::scope_generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1338 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::compatible_content_digest
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1338 <oteryn_gameplay_durability::durability::spell_item_transaction::SpellItemAuthority>::compatible_content_digest
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1345 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1345 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1352 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1352 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1355 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1355 oteryn_gameplay_durability::durability::spell_item_transaction::observe_spell_item_replay::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1369 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1378 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1381 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1381 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1396 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_with_recovery
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1405 oteryn_gameplay_durability::durability::spell_item_transaction::assert_spell_item_authority_with_recovery::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1414 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1414 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1422 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1422 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1426 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1426 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1426 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1426 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1436 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1436 oteryn_gameplay_durability::durability::spell_item_transaction::assert_standing_field_source::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1442 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1442 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1450 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1450 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1459 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1459 oteryn_gameplay_durability::durability::spell_item_transaction::assert_delayed_condition_source::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1476 oteryn_gameplay_durability::durability::spell_item_transaction::assert_locked_spell_item_authority
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1484 oteryn_gameplay_durability::durability::spell_item_transaction::assert_locked_spell_item_authority::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1528 oteryn_gameplay_durability::durability::spell_item_transaction::check_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1531 oteryn_gameplay_durability::durability::spell_item_transaction::check_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1543 oteryn_gameplay_durability::durability::spell_item_transaction::uuid
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1544 oteryn_gameplay_durability::durability::spell_item_transaction::uuid::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1551 oteryn_gameplay_durability::durability::spell_item_transaction::uuid::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1551 oteryn_gameplay_durability::durability::spell_item_transaction::uuid::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1555 oteryn_gameplay_durability::durability::spell_item_transaction::integer
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1558 oteryn_gameplay_durability::durability::spell_item_transaction::integer::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1558 oteryn_gameplay_durability::durability::spell_item_transaction::integer::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1560 oteryn_gameplay_durability::durability::spell_item_transaction::decoded_definition
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1567 oteryn_gameplay_durability::durability::spell_item_transaction::decoded_placement
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1720 oteryn_gameplay_durability::durability::spell_item_transaction::locked_tile_rows
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1724 oteryn_gameplay_durability::durability::spell_item_transaction::locked_tile_rows::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1736 oteryn_gameplay_durability::durability::spell_item_transaction::opposite_ground_floor
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1744 oteryn_gameplay_durability::durability::spell_item_transaction::alternate_ground_cell
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1756 oteryn_gameplay_durability::durability::spell_item_transaction::locked_tile_rows_for_scope
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1760 oteryn_gameplay_durability::durability::spell_item_transaction::locked_tile_rows_for_scope::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1779 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1785 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1790 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1799 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1805 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1832 oteryn_gameplay_durability::durability::spell_item_transaction::scoped_tile_rows::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1845 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_corpse_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1850 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_corpse_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1876 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_corpse_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1876 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_corpse_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1886 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_arrival_corpse_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1892 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_arrival_corpse_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1920 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_moved_arrival_corpse_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1927 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_moved_arrival_corpse_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1982 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1982 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1986 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1986 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1997 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_field_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:1997 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_field_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2002 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_field_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2002 oteryn_gameplay_durability::durability::spell_item_transaction::read_spell_field_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2015 oteryn_gameplay_durability::durability::spell_item_transaction::read_qualification_scope_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2019 oteryn_gameplay_durability::durability::spell_item_transaction::read_qualification_scope_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2028 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2028 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2038 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2038 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2043 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2043 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2096 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2096 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2101 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2101 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2105 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2105 oteryn_gameplay_durability::durability::spell_item_transaction::decode_tile_rows::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2121 oteryn_gameplay_durability::durability::spell_item_transaction::current_tile_protection_tags_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2121 oteryn_gameplay_durability::durability::spell_item_transaction::current_tile_protection_tags_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2125 oteryn_gameplay_durability::durability::spell_item_transaction::current_tile_protection_tags_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2125 oteryn_gameplay_durability::durability::spell_item_transaction::current_tile_protection_tags_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2143 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_ground_removal_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2148 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_ground_removal_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2161 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_ground_removal_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2161 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_ground_removal_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2169 oteryn_gameplay_durability::durability::spell_item_transaction::reference
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2172 oteryn_gameplay_durability::durability::spell_item_transaction::ground
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2175 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2176 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2177 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2178 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2196 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2196 oteryn_gameplay_durability::durability::spell_item_transaction::encode_cast_cost::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2198 oteryn_gameplay_durability::durability::spell_item_transaction::uuid_v7
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2201 oteryn_gameplay_durability::durability::spell_item_transaction::item_definition_valid
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2206 oteryn_gameplay_durability::durability::spell_item_transaction::item_definition_valid::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2207 oteryn_gameplay_durability::durability::spell_item_transaction::item_definition_valid::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2213 oteryn_gameplay_durability::durability::spell_item_transaction::with_item_decay_chain
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2218 oteryn_gameplay_durability::durability::spell_item_transaction::with_item_decay_chain::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2234 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2296 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2319 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2319 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2375 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2375 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2444 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2453 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2453 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2477 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2477 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2490 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#7}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2503 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2503 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2503 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#9}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2527 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2527 oteryn_gameplay_durability::durability::spell_item_transaction::encode_intent::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2539 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2544 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2553 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2559 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2585 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2623 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2641 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2641 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2650 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2650 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2662 oteryn_gameplay_durability::durability::spell_item_transaction::apply_spell_items_in_transaction_guarded::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2672 oteryn_gameplay_durability::durability::spell_item_transaction::inventory_destination
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2679 oteryn_gameplay_durability::durability::spell_item_transaction::inventory_destination::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2726 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merge_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2733 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merge_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2762 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merge_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2762 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merge_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2783 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2783 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2790 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2790 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2827 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2827 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_merges_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2850 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2857 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2997 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:2997 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3022 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3025 oteryn_gameplay_durability::durability::spell_item_transaction::apply_operation::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3083 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3085 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3224 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3224 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3236 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3239 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3242 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3254 oteryn_gameplay_durability::durability::spell_item_transaction::verify_spell_item_chain::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3301 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3301 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3307 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3307 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3395 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3395 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3397 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3397 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3399 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3399 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3399 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3399 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3400 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumption_operation::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3436 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumed_equipment_epoch
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3440 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumed_equipment_epoch::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3444 oteryn_gameplay_durability::durability::spell_item_transaction::apply_consumed_equipment_epoch::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3488 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3493 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3543 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3543 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3563 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3563 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_contained_retirements::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3572 oteryn_gameplay_durability::durability::spell_item_transaction::expand_retirement_operations
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3608 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3608 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3615 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3615 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3630 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3630 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3634 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3634 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3648 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3648 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_inventory_consumption_in_transaction::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3671 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_rune_instance_consumption_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3671 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_rune_instance_consumption_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3679 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_rune_instance_consumption_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3679 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_rune_instance_consumption_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3693 oteryn_gameplay_durability::durability::spell_item_transaction::current_rune_instance_revision
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3693 oteryn_gameplay_durability::durability::spell_item_transaction::current_rune_instance_revision
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3700 oteryn_gameplay_durability::durability::spell_item_transaction::current_rune_instance_revision::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3700 oteryn_gameplay_durability::durability::spell_item_transaction::current_rune_instance_revision::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3715 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3715 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3723 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3723 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3765 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3765 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3775 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3775 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3790 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3790 oteryn_gameplay_durability::durability::spell_item_transaction::resolve_rune_instance::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3802 oteryn_gameplay_durability::durability::spell_item_transaction::validate_rune_reservation_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3802 oteryn_gameplay_durability::durability::spell_item_transaction::validate_rune_reservation_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3806 oteryn_gameplay_durability::durability::spell_item_transaction::validate_rune_reservation_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3806 oteryn_gameplay_durability::durability::spell_item_transaction::validate_rune_reservation_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3821 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3821 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3826 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3826 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3848 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3848 oteryn_gameplay_durability::durability::spell_item_transaction::verify_rune_container_chain::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3891 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::definition
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3891 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::definition
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3894 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::item_instance
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3894 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::item_instance
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3897 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::state_revision
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3897 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::state_revision
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3900 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::custody
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3900 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::custody
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3903 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::check_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3903 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::check_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3907 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::check_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3907 <oteryn_gameplay_durability::durability::spell_item_transaction::CarriedSpellTarget>::check_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3922 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3922 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3928 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3928 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3940 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3940 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3966 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3966 oteryn_gameplay_durability::durability::spell_item_transaction::read_carried_spell_target_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3983 oteryn_gameplay_durability::durability::spell_item_transaction::current_top_corpse_definition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3983 oteryn_gameplay_durability::durability::spell_item_transaction::current_top_corpse_definition_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3987 oteryn_gameplay_durability::durability::spell_item_transaction::current_top_corpse_definition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:3987 oteryn_gameplay_durability::durability::spell_item_transaction::current_top_corpse_definition_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4002 oteryn_gameplay_durability::durability::spell_item_transaction::source_map_protection_tags
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4011 oteryn_gameplay_durability::durability::spell_item_transaction::source_map_protection_tags::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4016 oteryn_gameplay_durability::durability::spell_item_transaction::source_map_protection_tags::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4017 oteryn_gameplay_durability::durability::spell_item_transaction::source_map_protection_tags::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4040 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemOwner>::world
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4046 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemOwner>::scope_parts
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4069 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemOwner>::generation
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4077 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemOwner>::player
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4094 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemCause>::transaction_id
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4100 <oteryn_gameplay_durability::durability::spell_item_transaction::PhysicalItemCause>::player
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4110 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4130 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#2}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#2}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4204 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4209 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4213 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#6}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4213 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#6}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4220 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#6}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4220 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#6}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4236 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4236 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4248 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4248 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4258 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4258 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4258 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4301 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4301 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#11}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4301 oteryn_gameplay_durability::durability::spell_item_transaction::apply_physical_item_line::{closure#0}::{closure#11}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4314 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4314 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4318 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4318 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4319 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4319 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4330 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4330 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4357 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4357 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4360 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4360 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_empty_tiles_in_transaction::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4366 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_scope_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4366 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_scope_tile_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4370 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_scope_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4370 oteryn_gameplay_durability::durability::spell_item_transaction::read_creature_scope_tile_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4378 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4378 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4383 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4383 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4388 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4388 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4391 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4391 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4408 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4408 oteryn_gameplay_durability::durability::spell_item_transaction::prepare_creature_scope_removal_in_transaction::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4414 oteryn_gameplay_durability::durability::spell_item_transaction::creature_item_recovery_record
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4414 oteryn_gameplay_durability::durability::spell_item_transaction::creature_item_recovery_record
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4420 oteryn_gameplay_durability::durability::spell_item_transaction::creature_item_recovery_record::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4420 oteryn_gameplay_durability::durability::spell_item_transaction::creature_item_recovery_record::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4422 oteryn_gameplay_durability::durability::spell_item_transaction::commit_creature_item_owner_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4422 oteryn_gameplay_durability::durability::spell_item_transaction::commit_creature_item_owner_transaction
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4425 oteryn_gameplay_durability::durability::spell_item_transaction::commit_creature_item_owner_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4425 oteryn_gameplay_durability::durability::spell_item_transaction::commit_creature_item_owner_transaction::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4430 oteryn_gameplay_durability::durability::spell_item_transaction::tile_origin_text
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4430 oteryn_gameplay_durability::durability::spell_item_transaction::tile_origin_text
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4436 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4436 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4443 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4443 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4446 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4446 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4462 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#1}
crates/gameplay/durability/src/durability/spell_item_transaction.rs:4462 oteryn_gameplay_durability::durability::spell_item_transaction::decode_creature_field_origin::{closure#1}
```

### `crates/gameplay/durability/src/durability/creature_source_items.rs`

```text
crates/gameplay/durability/src/durability/creature_source_items.rs:81 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::permits_source
crates/gameplay/durability/src/durability/creature_source_items.rs:81 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::permits_source
crates/gameplay/durability/src/durability/creature_source_items.rs:102 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::key
crates/gameplay/durability/src/durability/creature_source_items.rs:102 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::key
crates/gameplay/durability/src/durability/creature_source_items.rs:117 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::action_id
crates/gameplay/durability/src/durability/creature_source_items.rs:117 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::action_id
crates/gameplay/durability/src/durability/creature_source_items.rs:127 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::permits_item
crates/gameplay/durability/src/durability/creature_source_items.rs:127 <oteryn_gameplay_durability::durability::creature_source_items::CreatureEventRule>::permits_item
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:195 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:206 oteryn_gameplay_durability::durability::creature_source_items::apply_creature_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:219 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:230 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:351 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#11}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:382 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:390 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#2}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:422 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:425 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#3}::{closure#0}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#4}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#5}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#6}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#7}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:464 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#8}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:494 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#9}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::drain_primal_pod_expiry_selected_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_callback_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::primal_pod::execute_primal_pod_step_in_transaction::{closure#0}::{closure#1}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_footprint::execute_rotten_footprint_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::rotten_portal::execute_rotten_portal_callback_in_transaction::{closure#0}::{closure#2}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::spite_global::execute_spite_global_fire_in_transaction::{closure#0}::{closure#0}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:510 oteryn_gameplay_durability::durability::creature_source_items::apply_scoped_ground_in_transaction::<oteryn_gameplay_durability::durability::creature_source_items::w01_death::execute_w01_death_ground_in_transaction::{closure#0}::{closure#3}>::{closure#0}::{closure#10}
crates/gameplay/durability/src/durability/creature_source_items.rs:576 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::cause_kind
crates/gameplay/durability/src/durability/creature_source_items.rs:576 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::cause_kind
crates/gameplay/durability/src/durability/creature_source_items.rs:585 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::channel_bytes
crates/gameplay/durability/src/durability/creature_source_items.rs:585 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::channel_bytes
crates/gameplay/durability/src/durability/creature_source_items.rs:593 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::instance_bytes
crates/gameplay/durability/src/durability/creature_source_items.rs:593 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::instance_bytes
crates/gameplay/durability/src/durability/creature_source_items.rs:599 <oteryn_gameplay_durability::durability::creature_source_items::CreatureGroundCause>::scope_kind
```

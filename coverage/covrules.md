# Gameplay test coverage

- Base SHA `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4` (staging)
- PostgreSQL **on**
- Rust **1.100.0** from the provisioned Cloud environment (repository pin `1.100.1` was unavailable)
- Coverage command wall time **41m 46s**
- Total line coverage **76.90%** (220,909/287,257)
- Total function coverage **73.28%** (19,333/26,384)
- Test results **4,835 passed, 5 failed, 13 ignored**

The provisioned PostgreSQL service passed preflight and the test admin URL was exported for the run. The scoped PostgreSQL integration case `conditional_npc_postgres_committed_availability_and_independent_occurrences` passed.

The test command exited with status 101. LCOV was exported separately from its collected profiles.

Line percentages use LLVM’s per-file `LH` and `LF` summaries, and function percentages use `FNH` and `FNF`. The scope excludes `tests/`, `tests.rs`, `*_tests.rs`, `test_support`, `lifted_tests`, `postgres_tests`, and `authority_cases`. Per-file uncovered counts use zero-hit `FNDA` records, which include generic instantiations and can include generated code. Distinct symbols can have identical demangled names.

## Coverage by package

| Package | Line % | Function % | Covered / total functions |
| --- | ---: | ---: | ---: |
| `oteryn-gameplay-combat` | 52.73% | 53.33% | 296 / 555 |
| `oteryn-gameplay-combat-rules` | 89.72% | 90.04% | 226 / 251 |
| `oteryn-gameplay-spell` | 56.81% | 49.39% | 1,094 / 2,215 |
| `oteryn-gameplay-spell-rules` | 90.19% | 86.05% | 290 / 337 |
| `oteryn-gameplay-encounters` | 42.92% | 46.78% | 595 / 1,272 |
| `oteryn-gameplay-encounter-rules` | 94.51% | 93.28% | 333 / 357 |
| `oteryn-gameplay-monster-ai` | 68.39% | 63.54% | 549 / 864 |
| `oteryn-gameplay-npc` | 75.21% | 67.63% | 326 / 482 |
| `oteryn-gameplay-quests` | 92.67% | 83.13% | 3,710 / 4,463 |
| `oteryn-gameplay-social` | 59.24% | 55.72% | 492 / 883 |
| `oteryn-gameplay-social-rules` | 92.68% | 94.21% | 114 / 121 |
| `oteryn-gameplay-progression` | 90.75% | 87.91% | 480 / 546 |
| `oteryn-gameplay-world` | 77.13% | 72.20% | 1,893 / 2,622 |
| `oteryn-gameplay-world-change` | 91.78% | 87.04% | 141 / 162 |
| `oteryn-gameplay-weather` | 97.98% | 100.00% | 24 / 24 |
| `oteryn-gameplay-entities` | 79.84% | 76.92% | 1,896 / 2,465 |
| `oteryn-gameplay-content` | 82.08% | 76.49% | 4,294 / 5,614 |
| `oteryn-gameplay-content-promotion` | 69.20% | 67.59% | 438 / 648 |
| `oteryn-gameplay-foundation` | 88.41% | 85.03% | 1,341 / 1,577 |
| `oteryn-gameplay-domain` | 88.41% | 86.43% | 796 / 921 |
| `oteryn-gameplay-source-critical-baseline` | 98.68% | 100.00% | 5 / 5 |

## Coverage by source file

| Source file | Line % | Uncovered functions |
| --- | ---: | ---: |
| `crates/gameplay/content/src/content/reference_playable.rs` | 57.60% | 979 |
| `crates/gameplay/world/src/map/daily.rs` | 43.14% | 808 |
| `crates/gameplay/world/src/map/facts.rs` | 83.92% | 643 |
| `crates/gameplay/content/src/content/reference_artifact.rs` | 84.73% | 415 |
| `crates/gameplay/foundation/src/foundation/admission_recovery_inner.rs` | 85.36% | 382 |
| `crates/gameplay/world/src/map/facts/quest_callbacks.rs` | 68.00% | 374 |
| `crates/gameplay/spell/src/spell/companion_lifecycle.rs` | 16.01% | 371 |
| `crates/gameplay/world/src/map/boot.rs` | 90.70% | 345 |
| `crates/gameplay/world/src/map/floor.rs` | 89.93% | 334 |
| `crates/gameplay/content/src/content/project_fs.rs` | 68.46% | 300 |
| `crates/gameplay/foundation/src/foundation/condition.rs` | 91.65% | 293 |
| `crates/gameplay/foundation/src/foundation/owner_timer.rs` | 97.99% | 292 |
| `crates/gameplay/content/src/content/native_gameplay.rs` | 88.16% | 274 |
| `crates/gameplay/spell/src/spell/delayed_execution.rs` | 25.17% | 256 |
| `crates/gameplay/spell/src/spell/magnitude_owner.rs` | 50.74% | 247 |
| `crates/gameplay/quests/src/quest/task_board_full.rs` | 95.58% | 241 |
| `crates/gameplay/foundation/src/foundation/fnd04_verifier.rs` | 91.57% | 225 |
| `crates/gameplay/spell/src/creature_damage_spell/mod.rs` | 32.69% | 215 |
| `crates/gameplay/entities/src/carrier/soulpit.rs` | 68.50% | 187 |
| `crates/gameplay/world/src/map/spell_tiles.rs` | 79.20% | 175 |
| `crates/gameplay/content-promotion/src/content/cw2_b1_import.rs` | 7.65% | 171 |
| `crates/gameplay/entities/src/carrier/native_encounter.rs` | 62.50% | 169 |
| `crates/gameplay/spell/src/spell/native_combat.rs` | 88.15% | 168 |
| `crates/gameplay/world/src/movement/monster_map.rs` | 27.01% | 168 |
| `crates/gameplay/monster-ai/src/ai_monster_melee.rs` | 86.08% | 164 |
| `crates/gameplay/quests/src/quest/reward_callbacks.rs` | 94.18% | 154 |
| `crates/gameplay/spell/src/spell/actor_conditions.rs` | 76.88% | 143 |
| `crates/gameplay/encounters/src/bosses/native_combat/monster_combat_lane.rs` | 15.29% | 142 |
| `crates/gameplay/content/src/content/project.rs` | 82.81% | 137 |
| `crates/gameplay/entities/src/carrier/encounter_access.rs` | 61.96% | 134 |
| `crates/gameplay/world/src/movement/source_floor_change.rs` | 74.26% | 129 |
| `crates/gameplay/content/src/content/project/v2.rs` | 70.54% | 127 |
| `crates/gameplay/world/src/world_runtime.rs` | 78.81% | 118 |
| `crates/gameplay/monster-ai/src/ai/movement_goal.rs` | 92.66% | 112 |
| `crates/gameplay/spell/src/spell/owned_cast_facts.rs` | 39.46% | 112 |
| `crates/gameplay/quests/src/quest/world_callbacks.rs` | 95.21% | 110 |
| `crates/gameplay/content/src/content/bosses/activity_template.rs` | 57.04% | 108 |
| `crates/gameplay/content-promotion/src/content/item_identity.rs` | 30.72% | 107 |
| `crates/gameplay/world/src/map/view.rs` | 46.98% | 104 |
| `crates/gameplay/world/src/map/overlay.rs` | 66.01% | 103 |
| `crates/gameplay/spell/src/spell/cast/wheel.rs` | 78.41% | 102 |
| `crates/gameplay/social/src/platform_streams.rs` | 55.92% | 101 |
| `crates/gameplay/content/src/content/project/native_entry.rs` | 80.42% | 100 |
| `crates/gameplay/entities/src/carrier.rs` | 90.46% | 99 |
| `crates/gameplay/entities/src/carrier/runtime_actor_spell.rs` | 70.71% | 98 |
| `crates/gameplay/entities/src/carrier/spawn_realization.rs` | 88.38% | 98 |
| `crates/gameplay/content/src/content/project/native_spell_world.rs` | 85.90% | 97 |
| `crates/gameplay/foundation/src/foundation/admission_authority_publication.rs` | 93.52% | 96 |
| `crates/gameplay/spell/src/creature_damage_spell/composed.rs` | 28.21% | 94 |
| `crates/gameplay/domain/src/domain/mod.rs` | 88.99% | 93 |
| `crates/gameplay/combat/src/creature_auto_attack.rs` | 71.08% | 91 |
| `crates/gameplay/content/src/content/spell_data/authoring.rs` | 84.36% | 90 |
| `crates/gameplay/spell/src/spell/native_delayed.rs` | 88.36% | 88 |
| `crates/gameplay/spell/src/spell/world_execution.rs` | 52.88% | 87 |
| `crates/gameplay/content/src/content/project/v2/encounter.rs` | 88.12% | 86 |
| `crates/gameplay/spell/src/spell/cast/state.rs` | 74.21% | 86 |
| `crates/gameplay/entities/src/carrier/runtime_actor_source_reservation.rs` | 80.75% | 85 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/source_callback_spawn.rs` | 13.26% | 82 |
| `crates/gameplay/entities/src/carrier/runtime_actor_companion.rs` | 91.68% | 80 |
| `crates/gameplay/npc/src/npc_talk.rs` | 89.86% | 79 |
| `crates/gameplay/entities/src/carrier/echo_warden.rs` | 90.18% | 77 |
| `crates/gameplay/domain/src/domain/weapon_proficiency.rs` | 95.06% | 75 |
| `crates/gameplay/entities/src/carrier/damage_ledger.rs` | 82.66% | 74 |
| `crates/gameplay/foundation/src/foundation/condition_spell.rs` | 94.14% | 74 |
| `crates/gameplay/monster-ai/src/monster_summon.rs` | 69.42% | 74 |
| `crates/gameplay/content/src/content/production.rs` | 91.78% | 72 |
| `crates/gameplay/world/src/map/mod.rs` | 87.05% | 72 |
| `crates/gameplay/social/src/platform_streams/profile_b/runtime.rs` | 53.95% | 71 |
| `crates/gameplay/combat/src/ability/player_lethal.rs` | 7.78% | 70 |
| `crates/gameplay/combat/src/combat/death_reward.rs` | 35.19% | 70 |
| `crates/gameplay/content/src/content/project/public_view.rs` | 95.32% | 70 |
| `crates/gameplay/world/src/map/door.rs` | 95.64% | 70 |
| `crates/gameplay/content/src/content/artifact.rs` | 87.99% | 69 |
| `crates/gameplay/entities/src/carrier/native_translation_events.rs` | 32.00% | 68 |
| `crates/gameplay/spell/src/spell/mana_training.rs` | 82.84% | 68 |
| `crates/gameplay/combat/src/creature_area_heal.rs` | 65.61% | 67 |
| `crates/gameplay/content/src/content/project/v2/item_conversion.rs` | 28.15% | 67 |
| `crates/gameplay/content/src/content/project/v2/proficiency/import.rs` | 82.75% | 66 |
| `crates/gameplay/content/src/content/spell_data/executable_catalog.rs` | 91.09% | 64 |
| `crates/gameplay/content/src/content/compiler.rs` | 90.93% | 63 |
| `crates/gameplay/entities/src/carrier/house_custody.rs` | 57.80% | 63 |
| `crates/gameplay/entities/src/carrier/player_control.rs` | 66.19% | 62 |
| `crates/gameplay/combat/src/creature_chain_attack.rs` | 6.33% | 61 |
| `crates/gameplay/entities/src/carrier/runtime_actor_conditions.rs` | 66.60% | 60 |
| `crates/gameplay/content-promotion/src/content/item_stats_promotion.rs` | 94.39% | 59 |
| `crates/gameplay/progression/src/wheel.rs` | 97.38% | 59 |
| `crates/gameplay/quests/src/quest/world_change_journals.rs` | 95.13% | 58 |
| `crates/gameplay/social/src/platform_streams/profile_b/transport.rs` | 59.17% | 58 |
| `crates/gameplay/world/src/movement/monster_map/source_ground_step.rs` | 4.78% | 58 |
| `crates/gameplay/quests/src/quest/completion_sets.rs` | 92.17% | 57 |
| `crates/gameplay/quests/src/quest/source_deaths.rs` | 92.53% | 57 |
| `crates/gameplay/spell/src/spell/cast/prepare.rs` | 60.57% | 57 |
| `crates/gameplay/spell/src/spell/spell_presentations.rs` | 72.61% | 57 |
| `crates/gameplay/entities/src/carrier/native_source_death.rs` | 83.40% | 56 |
| `crates/gameplay/monster-ai/src/ai_think.rs` | 90.53% | 56 |
| `crates/gameplay/monster-ai/src/monster_combat_lane/native_invisibility.rs` | 0.00% | 56 |
| `crates/gameplay/quests/src/quest/threatened_dreams.rs` | 71.43% | 56 |
| `crates/gameplay/spell/src/spell/delayed_execution/lifecycle.rs` | 0.00% | 56 |
| `crates/gameplay/content/src/content/../../../content-promotion/src/content/cw2_b1_import.rs` | 38.65% | 54 |
| `crates/gameplay/content/src/content/project/native_spell_world/callback_context.rs` | 71.07% | 54 |
| `crates/gameplay/encounters/src/soul_war_taint_teleport.rs` | 88.82% | 53 |
| `crates/gameplay/encounter-rules/src/raid/source_claustrophobic.rs` | 90.04% | 51 |
| `crates/gameplay/entities/src/carrier/fixtures.rs` | 76.67% | 51 |
| `crates/gameplay/world/src/map/facts/elemental_arrival.rs` | 91.03% | 51 |
| `crates/gameplay/content/src/content/project/v2/proficiency/shaping.rs` | 91.13% | 50 |
| `crates/gameplay/domain/src/domain/death.rs` | 73.29% | 50 |
| `crates/gameplay/domain/src/domain/timed_item_host.rs` | 0.00% | 50 |
| `crates/gameplay/foundation/src/foundation/admission.rs` | 85.32% | 50 |
| `crates/gameplay/content/src/content/creature_reward.rs` | 93.53% | 49 |
| `crates/gameplay/content/src/content/world_reward_claims.rs` | 92.96% | 49 |
| `crates/gameplay/encounters/src/bosses/seven_encounters/source_encounter_seven.rs` | 8.46% | 49 |
| `crates/gameplay/spell-rules/src/native_actor_states.rs` | 94.58% | 49 |
| `crates/gameplay/content/src/content/character_progression_content.rs` | 85.77% | 48 |
| `crates/gameplay/content/src/content/project/v2/creature.rs` | 74.28% | 48 |
| `crates/gameplay/encounters/src/bosses/smelly_cheese/smelly_encounter_dispatch.rs` | 0.00% | 48 |
| `crates/gameplay/encounters/src/bosses/crystal_deaths/crystal_death_composition.rs` | 0.00% | 46 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/area_icons.rs` | 76.77% | 46 |
| `crates/gameplay/monster-ai/src/monster_summon/catalog.rs` | 0.00% | 46 |
| `crates/gameplay/quests/src/quest/batch3_a/hot_cuisine.rs` | 76.25% | 46 |
| `crates/gameplay/spell/src/spell/mod.rs` | 85.79% | 46 |
| `crates/gameplay/spell/src/spell/native.rs` | 31.82% | 46 |
| `crates/gameplay/world/src/movement/monster_map/monster_push.rs` | 0.00% | 46 |
| `crates/gameplay/entities/src/carrier/corpse_views.rs` | 87.35% | 45 |
| `crates/gameplay/entities/src/carrier/positions.rs` | 81.73% | 45 |
| `crates/gameplay/combat/src/ability/commit.rs` | 47.34% | 44 |
| `crates/gameplay/content-promotion/src/content/item_stack_false_promotion.rs` | 86.13% | 44 |
| `crates/gameplay/entities/src/carrier/runtime_actor_familiar_defense.rs` | 0.00% | 44 |
| `crates/gameplay/monster-ai/src/ai_think/summon_plan.rs` | 91.29% | 44 |
| `crates/gameplay/quests/src/quest/log.rs` | 73.93% | 44 |
| `crates/gameplay/spell/src/creature_damage_spell_delayed.rs` | 0.00% | 44 |
| `crates/gameplay/spell/src/spell/house_execution.rs` | 0.00% | 44 |
| `crates/gameplay/world/src/world_object_revert.rs` | 89.61% | 44 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers.rs` | 59.06% | 43 |
| `crates/gameplay/monster-ai/src/ai_think/channel_owner.rs` | 95.40% | 43 |
| `crates/gameplay/spell-rules/src/dispatch_plans/ordinary_combat.rs` | 78.52% | 43 |
| `crates/gameplay/content/src/content/encounter_map_item.rs` | 86.23% | 42 |
| `crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs` | 47.86% | 41 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/summon_wave.rs` | 73.19% | 41 |
| `crates/gameplay/entities/src/carrier/spawn_realization/world_projection.rs` | 75.63% | 41 |
| `crates/gameplay/foundation/src/foundation/fresh_admission_durability.rs` | 93.71% | 41 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_timer.rs` | 69.23% | 41 |
| `crates/gameplay/progression/src/wheel_effects.rs` | 95.96% | 41 |
| `crates/gameplay/quests/src/quest/mod.rs` | 92.09% | 41 |
| `crates/gameplay/quests/src/quest/npc_rules.rs` | 88.74% | 41 |
| `crates/gameplay/content/src/content/native_monster_callbacks.rs` | 92.79% | 40 |
| `crates/gameplay/domain/src/domain/timed_item.rs` | 89.59% | 40 |
| `crates/gameplay/entities/src/carrier/native_health_change.rs` | 82.22% | 40 |
| `crates/gameplay/entities/src/carrier/raid_spawn.rs` | 84.09% | 40 |
| `crates/gameplay/spell/src/spell/stance_execution.rs` | 0.00% | 40 |
| `crates/gameplay/world/src/map/facts/quest_item_batch.rs` | 91.21% | 40 |
| `crates/gameplay/spell/src/spell/cast/equipped_armor.rs` | 76.00% | 39 |
| `crates/gameplay/world/src/map/facts/feroxa_map_phases.rs` | 79.58% | 39 |
| `crates/gameplay/content-promotion/src/content/item_ranged_promotion.rs` | 74.04% | 38 |
| `crates/gameplay/entities/src/carrier/runtime_actor_periodic.rs` | 92.36% | 38 |
| `crates/gameplay/monster-ai/src/ai_think/native_profile.rs` | 83.99% | 38 |
| `crates/gameplay/content-promotion/src/content/item_admission.rs` | 89.83% | 37 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/source_callback_cast.rs` | 66.58% | 37 |
| `crates/gameplay/content/src/content/native_cell_lookup.rs` | 62.18% | 36 |
| `crates/gameplay/entities/src/carrier/runtime_actor_death.rs` | 97.46% | 36 |
| `crates/gameplay/monster-ai/src/ai_think/profile_schedule.rs` | 98.69% | 36 |
| `crates/gameplay/monster-ai/src/monster_combat_lane.rs` | 0.00% | 36 |
| `crates/gameplay/quests/src/quest/npc_rules/evaluate.rs` | 86.94% | 36 |
| `crates/gameplay/social/src/cast/service.rs` | 6.21% | 36 |
| `crates/gameplay/social/src/platform_streams/enforcement/worker.rs` | 55.18% | 36 |
| `crates/gameplay/spell/src/spell/source_player_conditions.rs` | 68.32% | 36 |
| `crates/gameplay/content-promotion/src/content/item_timed_promotion.rs` | 95.51% | 35 |
| `crates/gameplay/spell/src/creature_damage_spell/native_event/rotten_massive.rs` | 0.00% | 35 |
| `crates/gameplay/content/src/content/npc_catalogue/s10_nonquest.rs` | 8.82% | 34 |
| `crates/gameplay/combat-rules/src/resolution.rs` | 82.57% | 33 |
| `crates/gameplay/encounter-rules/src/raid/schedule.rs` | 92.47% | 33 |
| `crates/gameplay/entities/src/carrier/npc_actor/hireling.rs` | 93.59% | 33 |
| `crates/gameplay/entities/src/carrier/soul_war.rs` | 88.39% | 33 |
| `crates/gameplay/encounter-rules/src/raid/catalogue.rs` | 96.05% | 32 |
| `crates/gameplay/entities/src/carrier/actor_memos.rs` | 100.00% | 32 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers/runtime.rs` | 48.11% | 32 |
| `crates/gameplay/social/src/platform_streams/enforcement/transport.rs` | 61.43% | 32 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers/roles.rs` | 88.74% | 31 |
| `crates/gameplay/progression/src/proficiency.rs` | 77.05% | 31 |
| `crates/gameplay/quests/src/quest/grave_danger.rs` | 92.09% | 31 |
| `crates/gameplay/content/src/content/activation.rs` | 92.40% | 30 |
| `crates/gameplay/content/src/content/npc_catalogue/service.rs` | 82.34% | 30 |
| `crates/gameplay/domain/src/domain/forge.rs` | 0.00% | 30 |
| `crates/gameplay/encounters/src/bosses/native_combat/monster_combat_lane/turn/proposals.rs` | 0.00% | 30 |
| `crates/gameplay/encounters/src/bosses/threshold_heals/source_threshold_heal.rs` | 12.80% | 30 |
| `crates/gameplay/entities/src/carrier/runtime_actor_spell/staging.rs` | 78.21% | 30 |
| `crates/gameplay/foundation/src/foundation/mod.rs` | 89.32% | 30 |
| `crates/gameplay/progression/src/atelier/vessels.rs` | 89.53% | 30 |
| `crates/gameplay/world-change/src/counter.rs` | 90.62% | 30 |
| `crates/gameplay/world/src/map/floor/rope.rs` | 0.00% | 30 |
| `crates/gameplay/content/src/content/npc_catalogue.rs` | 67.39% | 29 |
| `crates/gameplay/domain/src/domain/charm.rs` | 98.78% | 29 |
| `crates/gameplay/entities/src/carrier/npc_actor.rs` | 93.56% | 29 |
| `crates/gameplay/entities/src/carrier/soul_war_native_health_events.rs` | 80.73% | 29 |
| `crates/gameplay/quests/src/quest/barbarian_arena.rs` | 86.21% | 29 |
| `crates/gameplay/social/src/premium/refresh.rs` | 7.35% | 29 |
| `crates/gameplay/world-change/src/daily.rs` | 96.18% | 29 |
| `crates/gameplay/combat/src/ability/creature_bite.rs` | 89.66% | 28 |
| `crates/gameplay/content/src/content/native_gameplay/native_cosmetics.rs` | 88.65% | 28 |
| `crates/gameplay/monster-ai/src/monster_lab.rs` | 41.51% | 28 |
| `crates/gameplay/quests/src/quest/dark_trails.rs` | 87.92% | 28 |
| `crates/gameplay/quests/src/quest/loader.rs` | 97.51% | 28 |
| `crates/gameplay/quests/src/quest/rotten_blood.rs` | 93.92% | 28 |
| `crates/gameplay/quests/src/quest/shared_world_progress.rs` | 90.36% | 28 |
| `crates/gameplay/quests/src/quest/world_callbacks/legacy_world_claims.rs` | 95.79% | 28 |
| `crates/gameplay/social-rules/src/spam.rs` | 98.04% | 28 |
| `crates/gameplay/spell/src/spell/wheel_formula.rs` | 68.27% | 28 |
| `crates/gameplay/spell/src/spell/wheel_gift.rs` | 92.20% | 28 |
| `crates/gameplay/world/src/movement.rs` | 98.33% | 28 |
| `crates/gameplay/combat-rules/src/chain.rs` | 89.80% | 27 |
| `crates/gameplay/content/src/content/model.rs` | 82.63% | 27 |
| `crates/gameplay/content/src/content/project/native_house_tiles.rs` | 49.12% | 27 |
| `crates/gameplay/domain/src/domain/appearance/earned_cosmetics.rs` | 82.93% | 27 |
| `crates/gameplay/foundation/src/foundation/admission_facade.rs` | 0.00% | 27 |
| `crates/gameplay/foundation/src/foundation/protocol.rs` | 92.66% | 27 |
| `crates/gameplay/foundation/src/scheduled_events.rs` | 90.11% | 27 |
| `crates/gameplay/quests/src/quest/liquid_black.rs` | 89.45% | 27 |
| `crates/gameplay/social/src/achievement_catalogue.rs` | 84.77% | 27 |
| `crates/gameplay/social/src/premium/client.rs` | 31.25% | 27 |
| `crates/gameplay/social/src/premium/test_producer.rs` | 0.00% | 27 |
| `crates/gameplay/combat/src/error_codes.rs` | 86.21% | 26 |
| `crates/gameplay/content-promotion/src/content/cw2_b4_import.rs` | 0.00% | 26 |
| `crates/gameplay/content-promotion/src/content/item_use_observation_promotion.rs` | 84.07% | 26 |
| `crates/gameplay/content/src/content/native_monster_callbacks/stages.rs` | 88.33% | 26 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/murcion_think.rs` | 95.38% | 26 |
| `crates/gameplay/entities/src/carrier/presentation.rs` | 39.53% | 26 |
| `crates/gameplay/entities/src/carrier/rotten_blood.rs` | 0.00% | 26 |
| `crates/gameplay/quests/src/quest/task_board.rs` | 100.00% | 26 |
| `crates/gameplay/spell/src/creature_damage_spell/native_event.rs` | 0.00% | 26 |
| `crates/gameplay/spell/src/spell/native_house_movement.rs` | 94.58% | 26 |
| `crates/gameplay/world/src/movement/speed.rs` | 46.65% | 26 |
| `crates/gameplay/content/src/content/native_gameplay/cosmetics_loader.rs` | 93.00% | 25 |
| `crates/gameplay/encounter-rules/src/self_heal.rs` | 71.50% | 25 |
| `crates/gameplay/monster-ai/src/ai_think/movement_attack.rs` | 85.29% | 25 |
| `crates/gameplay/progression/src/ranking.rs` | 0.00% | 25 |
| `crates/gameplay/social/src/interaction/chest_use.rs` | 35.90% | 25 |
| `crates/gameplay/spell/src/spell/harmony.rs` | 88.96% | 25 |
| `crates/gameplay/world/src/movement/interest.rs` | 96.64% | 25 |
| `crates/gameplay/world/src/world_clock.rs` | 70.56% | 25 |
| `crates/gameplay/combat/src/combat/pickup.rs` | 60.22% | 24 |
| `crates/gameplay/content-promotion/src/content/item_weapon_metadata_promotion.rs` | 83.51% | 24 |
| `crates/gameplay/content/src/content/../../../content-promotion/src/content/item_identity.rs` | 28.27% | 24 |
| `crates/gameplay/content/src/content/bosses/primal_closure.rs` | 53.68% | 24 |
| `crates/gameplay/content/src/content/native_spell_appearances.rs` | 98.08% | 24 |
| `crates/gameplay/encounter-rules/src/boss/reward_chest.rs` | 98.78% | 24 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/ichgahal_think.rs` | 95.08% | 24 |
| `crates/gameplay/entities/src/carrier/forge_creature.rs` | 98.36% | 24 |
| `crates/gameplay/entities/src/carrier/native_summon.rs` | 92.53% | 24 |
| `crates/gameplay/monster-ai/src/ai_think/targeting.rs` | 93.09% | 24 |
| `crates/gameplay/progression/src/loop_training.rs` | 82.69% | 24 |
| `crates/gameplay/quests/src/quest/grizzly_adams.rs` | 87.32% | 24 |
| `crates/gameplay/social/src/premium/mod.rs` | 51.51% | 24 |
| `crates/gameplay/spell/src/spell/actor_execution.rs` | 22.00% | 24 |
| `crates/gameplay/combat/src/ability/plan.rs` | 81.98% | 23 |
| `crates/gameplay/content/src/content/native_gameplay/native_cosmetics/provisioning.rs` | 75.00% | 23 |
| `crates/gameplay/content/src/content/soulpit_activity.rs` | 86.67% | 23 |
| `crates/gameplay/domain/src/domain/interaction/plan.rs` | 86.61% | 23 |
| `crates/gameplay/encounters/src/bosses/hazard_primal/primal_menace_think.rs` | 86.31% | 23 |
| `crates/gameplay/encounters/src/bosses/native_combat/monster_combat_lane/turn.rs` | 0.00% | 23 |
| `crates/gameplay/entities/src/carrier/activity_transfer.rs` | 94.78% | 23 |
| `crates/gameplay/entities/src/carrier/soulpit/oppressor.rs` | 85.64% | 23 |
| `crates/gameplay/entities/src/carrier/source_tile_occupancy.rs` | 81.82% | 23 |
| `crates/gameplay/progression/src/wheel_gem_data.rs` | 94.25% | 23 |
| `crates/gameplay/quests/src/quest/classic_dialogue.rs` | 87.89% | 23 |
| `crates/gameplay/quests/src/quest/classic_talk.rs` | 80.83% | 23 |
| `crates/gameplay/social-rules/src/staff.rs` | 96.83% | 23 |
| `crates/gameplay/content-promotion/src/content/item_forge3332_promotion.rs` | 85.62% | 22 |
| `crates/gameplay/content/src/content/bosses/activity_template/rotten_blood/vemiath_exit.rs` | 0.00% | 22 |
| `crates/gameplay/content/src/content/world_reward_claims/native_aliases.rs` | 97.84% | 22 |
| `crates/gameplay/domain/src/domain/forge_dust.rs` | 68.24% | 22 |
| `crates/gameplay/encounters/src/bosses/crystal_deaths/crystal_death_composition/speech.rs` | 55.19% | 22 |
| `crates/gameplay/entities/src/carrier/soul_war_hatred.rs` | 72.22% | 22 |
| `crates/gameplay/quests/src/quest/native_kills.rs` | 93.76% | 22 |
| `crates/gameplay/quests/src/quest/npc_rules/item_exchange.rs` | 72.73% | 22 |
| `crates/gameplay/content/src/content/spell_wheel_profile.rs` | 81.10% | 21 |
| `crates/gameplay/domain/src/domain/progression.rs` | 84.67% | 21 |
| `crates/gameplay/entities/src/carrier/owner_views.rs` | 86.61% | 21 |
| `crates/gameplay/quests/src/quest/native_kills/registry.rs` | 93.27% | 21 |
| `crates/gameplay/world/src/movement/cake_extraction.rs` | 9.41% | 21 |
| `crates/gameplay/combat-rules/src/resolution/equipped_offence.rs` | 95.24% | 20 |
| `crates/gameplay/content-promotion/src/content/item_hit_magic_promotion.rs` | 89.49% | 20 |
| `crates/gameplay/content/src/content/native_creature_death_events.rs` | 68.15% | 20 |
| `crates/gameplay/content/src/content/npc_catalogue/walk_terrain.rs` | 88.33% | 20 |
| `crates/gameplay/encounters/src/bosses/phase_controller/court_warlock.rs` | 0.00% | 20 |
| `crates/gameplay/entities/src/carrier/house_custody/lifecycle.rs` | 88.55% | 20 |
| `crates/gameplay/foundation/src/foundation/condition_persistence.rs` | 93.68% | 20 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps.rs` | 96.23% | 20 |
| `crates/gameplay/progression/src/condition_potions.rs` | 70.21% | 20 |
| `crates/gameplay/quests/src/quest/admission_binding/resolved_world.rs` | 93.02% | 20 |
| `crates/gameplay/world/src/bank_robbery.rs` | 0.00% | 20 |
| `crates/gameplay/content/src/content/bosses/activity_template/rotten_blood.rs` | 40.48% | 19 |
| `crates/gameplay/content/src/content/charm_source.rs` | 96.12% | 19 |
| `crates/gameplay/content/src/content/item_abilities.rs` | 88.54% | 19 |
| `crates/gameplay/domain/src/domain/soulpit/encounter.rs` | 94.05% | 19 |
| `crates/gameplay/entities/src/carrier/equipment_reflection.rs` | 96.36% | 19 |
| `crates/gameplay/entities/src/carrier/rotten_blood_presentation.rs` | 73.83% | 19 |
| `crates/gameplay/quests/src/quest/soul_war_dialogue.rs` | 96.27% | 19 |
| `crates/gameplay/content-promotion/src/content/item_document_promotion.rs` | 90.27% | 18 |
| `crates/gameplay/content/src/content/bosses/activity_template/rotten_blood/ichgahal_exit.rs` | 72.48% | 18 |
| `crates/gameplay/content/src/content/native_gameplay/market_catalogue.rs` | 69.93% | 18 |
| `crates/gameplay/content/src/content/native_monster_callbacks/gaz.rs` | 0.00% | 18 |
| `crates/gameplay/encounter-rules/src/raid/placement.rs` | 94.03% | 18 |
| `crates/gameplay/entities/src/carrier/elemental_boss_spawns.rs` | 96.23% | 18 |
| `crates/gameplay/entities/src/carrier/soul_war/megalomania.rs` | 0.00% | 18 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_current_map.rs` | 2.94% | 18 |
| `crates/gameplay/quests/src/quest/world_callbacks/phase.rs` | 89.31% | 18 |
| `crates/gameplay/spell-rules/src/native_items.rs` | 96.56% | 18 |
| `crates/gameplay/world/src/map/facts/creature_visuals.rs` | 0.00% | 18 |
| `crates/gameplay/world/src/terrain_tools.rs` | 99.02% | 18 |
| `crates/gameplay/combat-rules/src/attack/target.rs` | 97.35% | 17 |
| `crates/gameplay/content/src/content/store_cosmetics.rs` | 94.74% | 17 |
| `crates/gameplay/domain/src/domain/charm_data.rs` | 100.00% | 17 |
| `crates/gameplay/encounters/src/bosses/smelly_cheese/timers.rs` | 65.04% | 17 |
| `crates/gameplay/monster-ai/src/ai/snapshot.rs` | 59.65% | 17 |
| `crates/gameplay/progression/src/atelier.rs` | 89.62% | 17 |
| `crates/gameplay/progression/src/prey/difficulty.rs` | 96.48% | 17 |
| `crates/gameplay/quests/src/quest/death_objectives.rs` | 90.83% | 17 |
| `crates/gameplay/quests/src/quest/npc_rules/engnpc_finales.rs` | 87.60% | 17 |
| `crates/gameplay/spell/src/spell/companion_execution.rs` | 74.93% | 17 |
| `crates/gameplay/world/src/map/facts/arena_pillars.rs` | 90.00% | 17 |
| `crates/gameplay/world/src/map/facts/arena_pillars/recreate.rs` | 86.82% | 17 |
| `crates/gameplay/combat/src/hazard.rs` | 38.37% | 16 |
| `crates/gameplay/content-promotion/src/content/item_physical_promotion.rs` | 96.91% | 16 |
| `crates/gameplay/content/src/content/bosses/activity_template/library.rs` | 18.60% | 16 |
| `crates/gameplay/content/src/content/bosses/spite_closure.rs` | 0.00% | 16 |
| `crates/gameplay/content/src/content/spell_data/mod.rs` | 91.46% | 16 |
| `crates/gameplay/entities/src/carrier/continuity.rs` | 80.70% | 16 |
| `crates/gameplay/entities/src/carrier/hazard.rs` | 0.00% | 16 |
| `crates/gameplay/entities/src/carrier/runtime_actor_companion/native_birth.rs` | 96.27% | 16 |
| `crates/gameplay/entities/src/carrier/spawn.rs` | 99.06% | 16 |
| `crates/gameplay/quests/src/quest/admission_binding.rs` | 95.07% | 16 |
| `crates/gameplay/quests/src/quest/authored_bindings/native_claim_item_evidence.rs` | 85.83% | 16 |
| `crates/gameplay/quests/src/quest/barbarian_mead.rs` | 93.70% | 16 |
| `crates/gameplay/quests/src/quest/soul_war.rs` | 86.67% | 16 |
| `crates/gameplay/quests/src/quest/task_board_elite.rs` | 97.78% | 16 |
| `crates/gameplay/quests/src/quest/world_callbacks/effects.rs` | 97.46% | 16 |
| `crates/gameplay/spell-rules/src/dispatch_plans/rune_use.rs` | 70.80% | 16 |
| `crates/gameplay/spell-rules/src/ordinary_combat.rs` | 50.00% | 16 |
| `crates/gameplay/content-promotion/src/content/item_elemental_magic_modifier_promotion.rs` | 69.23% | 15 |
| `crates/gameplay/content-promotion/src/content/item_forge289_promotion.rs` | 89.34% | 15 |
| `crates/gameplay/content-promotion/src/content/item_mantra_bond_modifier_promotion.rs` | 69.23% | 15 |
| `crates/gameplay/content/src/content/npc_catalogue/premium_services.rs` | 36.46% | 15 |
| `crates/gameplay/content/src/content/npc_catalogue/quest_access.rs` | 91.07% | 15 |
| `crates/gameplay/content/src/content/npc_catalogue/travel.rs` | 95.76% | 15 |
| `crates/gameplay/encounters/src/bosses/phase_controller/mod.rs` | 94.42% | 15 |
| `crates/gameplay/foundation/src/foundation/condition_status.rs` | 94.70% | 15 |
| `crates/gameplay/npc/src/npc_actor.rs` | 27.97% | 15 |
| `crates/gameplay/npc/src/npc_travel.rs` | 0.00% | 15 |
| `crates/gameplay/npc/src/vocation_choice.rs` | 0.00% | 15 |
| `crates/gameplay/quests/src/quest/monk_shrines.rs` | 92.69% | 15 |
| `crates/gameplay/quests/src/quest/published_quest_pins.rs` | 96.66% | 15 |
| `crates/gameplay/social-rules/src/guild.rs` | 73.08% | 15 |
| `crates/gameplay/social/src/cast/access.rs` | 28.21% | 15 |
| `crates/gameplay/spell-rules/src/native_companions.rs` | 95.32% | 15 |
| `crates/gameplay/world/src/map/facts/quest_timed_passages.rs` | 87.50% | 15 |
| `crates/gameplay/world/src/map/facts/rafzane_elevator.rs` | 90.13% | 15 |
| `crates/gameplay/combat-rules/src/pvp/lock.rs` | 96.27% | 14 |
| `crates/gameplay/content-promotion/src/content/item_capacity_promotion.rs` | 77.88% | 14 |
| `crates/gameplay/content/src/content/charm_source_json.rs` | 98.41% | 14 |
| `crates/gameplay/content/src/content/native_gameplay/authored_items.rs` | 93.12% | 14 |
| `crates/gameplay/content/src/content/native_soul_war_global_events.rs` | 71.33% | 14 |
| `crates/gameplay/content/src/content/project/native_spell_tiles.rs` | 88.95% | 14 |
| `crates/gameplay/content/src/content/project/v2/item_conversion/digging.rs` | 0.00% | 14 |
| `crates/gameplay/content/src/content/project/v2/state_validation.rs` | 79.08% | 14 |
| `crates/gameplay/encounters/src/bosses/icicle/creature_icicle.rs` | 0.00% | 14 |
| `crates/gameplay/entities/src/carrier/monster_summon_admission.rs` | 48.81% | 14 |
| `crates/gameplay/entities/src/carrier/native_null_health.rs` | 85.19% | 14 |
| `crates/gameplay/foundation/src/foundation/ability_data/occurrence.rs` | 96.83% | 14 |
| `crates/gameplay/monster-ai/src/ai_think/behaviour_profile.rs` | 97.17% | 14 |
| `crates/gameplay/monster-ai/src/monster_owner_cycle.rs` | 0.00% | 14 |
| `crates/gameplay/quests/src/quest/rotten_blood/flames.rs` | 64.00% | 14 |
| `crates/gameplay/quests/src/quest/world_callbacks/creature_removal.rs` | 14.63% | 14 |
| `crates/gameplay/spell/src/spell/periodic_execution.rs` | 0.00% | 14 |
| `crates/gameplay/world/src/map/floor/source_scene.rs` | 81.76% | 14 |
| `crates/gameplay/combat/src/ability/exact_actor_resolution.rs` | 48.33% | 13 |
| `crates/gameplay/combat/src/creature_defense_presentation.rs` | 0.00% | 13 |
| `crates/gameplay/content-promotion/src/content/item_bed_promotion.rs` | 92.24% | 13 |
| `crates/gameplay/content-promotion/src/content/item_name_promotion.rs` | 89.77% | 13 |
| `crates/gameplay/content/src/content/native_gameplay/item_profile_updates.rs` | 85.57% | 13 |
| `crates/gameplay/content/src/content/native_gameplay/starting_loadout_input.rs` | 84.35% | 13 |
| `crates/gameplay/content/src/content/native_items.rs` | 92.98% | 13 |
| `crates/gameplay/content/src/content/native_omrafir/beam_stage.rs` | 92.75% | 13 |
| `crates/gameplay/content/src/content/project/bestiary.rs` | 95.55% | 13 |
| `crates/gameplay/domain/src/domain/character_build.rs` | 100.00% | 13 |
| `crates/gameplay/domain/src/domain/cyclopedia/basic.rs` | 96.43% | 13 |
| `crates/gameplay/domain/src/domain/soulpit/items.rs` | 90.32% | 13 |
| `crates/gameplay/encounter-rules/src/hazard.rs` | 98.95% | 13 |
| `crates/gameplay/encounters/src/bosses/native_combat/../time_guardian/source_time_profile_bundle.rs` | 0.00% | 13 |
| `crates/gameplay/entities/src/carrier/arbaziloth.rs` | 93.00% | 13 |
| `crates/gameplay/entities/src/carrier/house_custody/movement.rs` | 88.19% | 13 |
| `crates/gameplay/entities/src/carrier/native_xml_spawns.rs` | 93.59% | 13 |
| `crates/gameplay/entities/src/carrier/platform_displacement.rs` | 91.58% | 13 |
| `crates/gameplay/foundation/src/foundation/damage_schedule.rs` | 86.67% | 13 |
| `crates/gameplay/npc/src/bank_npc.rs` | 0.00% | 13 |
| `crates/gameplay/quests/src/quest/isle_of_evil/dialogue.rs` | 75.35% | 13 |
| `crates/gameplay/spell-rules/src/cast.rs` | 57.55% | 13 |
| `crates/gameplay/spell/src/spell/cast/drome.rs` | 95.72% | 13 |
| `crates/gameplay/spell/src/spell/ordinary_timer.rs` | 93.81% | 13 |
| `crates/gameplay/content/src/content/native_gameplay/boss_movement_bindings.rs` | 85.91% | 12 |
| `crates/gameplay/content/src/content/native_soul_war_callbacks.rs` | 88.81% | 12 |
| `crates/gameplay/content/src/content/npc_catalogue/quest_shops.rs` | 95.62% | 12 |
| `crates/gameplay/content/src/content/spell_data/formula.rs` | 77.94% | 12 |
| `crates/gameplay/domain/src/domain/interaction/lifecycle.rs` | 67.62% | 12 |
| `crates/gameplay/encounters/src/bosses/bone_overlord/bone_phase_registry.rs` | 0.00% | 12 |
| `crates/gameplay/entities/src/carrier/native_xml_spawns/splinter.rs` | 95.06% | 12 |
| `crates/gameplay/entities/src/carrier/tibiadrome.rs` | 63.16% | 12 |
| `crates/gameplay/foundation/src/foundation/actor_ref.rs` | 92.31% | 12 |
| `crates/gameplay/monster-ai/src/ai/perception.rs` | 82.86% | 12 |
| `crates/gameplay/monster-ai/src/monster_combat_lane/native_ticks.rs` | 0.00% | 12 |
| `crates/gameplay/progression/src/charm_effects.rs` | 99.06% | 12 |
| `crates/gameplay/quests/src/quest/authored_bindings/hits.rs` | 100.00% | 12 |
| `crates/gameplay/quests/src/quest/falcon.rs` | 81.03% | 12 |
| `crates/gameplay/quests/src/quest/npc_rules/marlin_trophy.rs` | 33.80% | 12 |
| `crates/gameplay/quests/src/quest/reward_callbacks/state_ops.rs` | 92.57% | 12 |
| `crates/gameplay/quests/src/quest/world_callbacks/asura_authored.rs` | 90.29% | 12 |
| `crates/gameplay/quests/src/quest/world_callbacks/ground_stack.rs` | 88.99% | 12 |
| `crates/gameplay/spell-rules/src/dispatch_plans/geometry.rs` | 89.41% | 12 |
| `crates/gameplay/spell/src/creature_damage_spell/composed/omrafir.rs` | 0.00% | 12 |
| `crates/gameplay/spell/src/spell/cast/gate.rs` | 78.48% | 12 |
| `crates/gameplay/spell/src/spell/find_person_execution.rs` | 38.54% | 12 |
| `crates/gameplay/spell/src/spell/food_regeneration.rs` | 100.00% | 12 |
| `crates/gameplay/spell/src/spell/native_cast_commit.rs` | 72.17% | 12 |
| `crates/gameplay/world-change/src/bindings.rs` | 91.61% | 12 |
| `crates/gameplay/world-change/src/rules.rs` | 82.46% | 12 |
| `crates/gameplay/world/src/map/facts/empty_amphora.rs` | 0.00% | 12 |
| `crates/gameplay/world/src/map/overlay/pickup.rs` | 83.81% | 12 |
| `crates/gameplay/combat/src/combat/attack/chase.rs` | 97.35% | 11 |
| `crates/gameplay/content-promotion/src/content/item_consumption_promotion.rs` | 80.92% | 11 |
| `crates/gameplay/content-promotion/src/content/item_market_crystal_parity.rs` | 89.01% | 11 |
| `crates/gameplay/content-promotion/src/content/item_numeric_modifier_promotion.rs` | 88.01% | 11 |
| `crates/gameplay/content/src/content/bundle_spell_tiles.rs` | 86.67% | 11 |
| `crates/gameplay/content/src/content/native_omrafir/events.rs` | 98.41% | 11 |
| `crates/gameplay/content/src/content/spell_data/native.rs` | 86.61% | 11 |
| `crates/gameplay/domain/src/domain/appearance.rs` | 89.91% | 11 |
| `crates/gameplay/domain/src/domain/currency.rs` | 99.59% | 11 |
| `crates/gameplay/domain/src/domain/equipment_policy_abi.rs` | 72.73% | 11 |
| `crates/gameplay/domain/src/domain/soulpit.rs` | 98.22% | 11 |
| `crates/gameplay/entities/src/carrier/runtime_actor_party.rs` | 50.00% | 11 |
| `crates/gameplay/entities/src/carrier/runtime_actor_source_step.rs` | 92.14% | 11 |
| `crates/gameplay/monster-ai/src/ai/path_proposal.rs` | 88.14% | 11 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_paths.rs` | 90.15% | 11 |
| `crates/gameplay/quests/src/quest/authored_bindings.rs` | 94.21% | 11 |
| `crates/gameplay/spell/src/spell/cast/wheel_attack.rs` | 0.00% | 11 |
| `crates/gameplay/world-change/src/decision.rs` | 93.88% | 11 |
| `crates/gameplay/world/src/map/floor/quest_callback.rs` | 0.00% | 11 |
| `crates/gameplay/world/src/world_runtime_tests_fixtures.rs` | 94.81% | 11 |
| `crates/gameplay/combat/src/creature_appearance_content.rs` | 0.00% | 10 |
| `crates/gameplay/combat/src/creature_spell_facts.rs` | 15.52% | 10 |
| `crates/gameplay/content-promotion/src/content/item_description_promotion.rs` | 84.62% | 10 |
| `crates/gameplay/content-promotion/src/content/item_market_true_promotion.rs` | 83.65% | 10 |
| `crates/gameplay/content/src/content/bosses/activity_template/first_dragon.rs` | 66.67% | 10 |
| `crates/gameplay/content/src/content/bosses/activity_template/soul_war.rs` | 0.00% | 10 |
| `crates/gameplay/content/src/content/creature_policy/library.rs` | 0.00% | 10 |
| `crates/gameplay/content/src/content/native_gameplay/boss_corpse_terminal.rs` | 75.36% | 10 |
| `crates/gameplay/content/src/content/native_gameplay/cosmetics_loader/grant_mappings.rs` | 98.10% | 10 |
| `crates/gameplay/content/src/content/native_gameplay/m25_corpse_items.rs` | 88.14% | 10 |
| `crates/gameplay/content/src/content/native_gameplay/primal_callbacks.rs` | 94.62% | 10 |
| `crates/gameplay/content/src/content/native_gameplay/qready1_cradle.rs` | 83.95% | 10 |
| `crates/gameplay/encounter-rules/src/boss.rs` | 98.89% | 10 |
| `crates/gameplay/encounter-rules/src/raid/definition.rs` | 97.22% | 10 |
| `crates/gameplay/entities/src/carrier/activity_boss_spawn.rs` | 0.00% | 10 |
| `crates/gameplay/entities/src/carrier/native_creature_event_birth.rs` | 0.00% | 10 |
| `crates/gameplay/entities/src/carrier/native_retained_caster.rs` | 0.00% | 10 |
| `crates/gameplay/entities/src/carrier/runtime_actor_reentry.rs` | 98.88% | 10 |
| `crates/gameplay/monster-ai/src/ai_think/creature_think_hook.rs` | 100.00% | 10 |
| `crates/gameplay/npc/src/npc_command.rs` | 0.00% | 10 |
| `crates/gameplay/quests/src/quest/native_kill_goals.rs` | 95.47% | 10 |
| `crates/gameplay/spell/src/spell/cast.rs` | 100.00% | 10 |
| `crates/gameplay/spell/src/spell/cast/soul_war_torment.rs` | 88.41% | 10 |
| `crates/gameplay/spell/src/spell/field_history.rs` | 92.56% | 10 |
| `crates/gameplay/spell/src/spell/plan.rs` | 94.26% | 10 |
| `crates/gameplay/world/src/map/floor/door_displacement.rs` | 0.00% | 10 |
| `crates/gameplay/world/src/movement/monster_map/prepared.rs` | 0.00% | 10 |
| `crates/gameplay/world/src/movement/pacing.rs` | 92.94% | 10 |
| `crates/gameplay/combat-rules/src/attack/formulas.rs` | 100.00% | 9 |
| `crates/gameplay/combat-rules/src/resolution/player_defence.rs` | 36.89% | 9 |
| `crates/gameplay/content/src/content/blessing_catalogue.rs` | 96.97% | 9 |
| `crates/gameplay/content/src/content/bosses/activity_template/soul_war_spawns.rs` | 83.95% | 9 |
| `crates/gameplay/content/src/content/native_gameplay/galthen_loot.rs` | 89.52% | 9 |
| `crates/gameplay/content/src/content/native_source_world_carrier.rs` | 94.77% | 9 |
| `crates/gameplay/domain/src/domain/bestiary.rs` | 96.08% | 9 |
| `crates/gameplay/domain/src/domain/condition.rs` | 85.71% | 9 |
| `crates/gameplay/encounters/src/bosses/endgame_entry.rs` | 89.21% | 9 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/callback_speech.rs` | 6.29% | 9 |
| `crates/gameplay/entities/src/carrier/runtime_actor_damage_batch.rs` | 73.53% | 9 |
| `crates/gameplay/entities/src/carrier/soul_war_health.rs` | 91.89% | 9 |
| `crates/gameplay/foundation/src/foundation/ability_data/intent.rs` | 88.24% | 9 |
| `crates/gameplay/monster-ai/src/ai_think/summon_plan/summon_path.rs` | 0.00% | 9 |
| `crates/gameplay/monster-ai/src/monster_owner_cycle/respawn_job.rs` | 0.00% | 9 |
| `crates/gameplay/quests/src/quest/authored_bindings/door_use.rs` | 97.40% | 9 |
| `crates/gameplay/quests/src/quest/authored_bindings/terrain_use.rs` | 96.15% | 9 |
| `crates/gameplay/quests/src/quest/kill_objectives.rs` | 87.94% | 9 |
| `crates/gameplay/quests/src/quest/lions_rock.rs` | 98.81% | 9 |
| `crates/gameplay/quests/src/quest/npc_rules/completion_predecessors.rs` | 90.91% | 9 |
| `crates/gameplay/quests/src/quest/source_world_objects.rs` | 96.77% | 9 |
| `crates/gameplay/social/src/cast/chat.rs` | 74.68% | 9 |
| `crates/gameplay/spell-rules/src/dispatch_plans/world_item_cast.rs` | 66.47% | 9 |
| `crates/gameplay/world-change/src/content.rs` | 90.72% | 9 |
| `crates/gameplay/world/src/movement/path_search.rs` | 99.70% | 9 |
| `crates/gameplay/world/src/movement/relocate.rs` | 87.80% | 9 |
| `crates/gameplay/combat-rules/src/pvp/skull.rs` | 100.00% | 8 |
| `crates/gameplay/combat/src/ability/effects.rs` | 84.09% | 8 |
| `crates/gameplay/content-promotion/src/content/item_name15_promotion.rs` | 90.50% | 8 |
| `crates/gameplay/content-promotion/src/content/item_stack_default_successor8_promotion.rs` | 88.95% | 8 |
| `crates/gameplay/content/src/bin/oteryn-world-project-canonicalize.rs` | 95.26% | 8 |
| `crates/gameplay/content/src/content/bosses/activity_template/outburst.rs` | 0.00% | 8 |
| `crates/gameplay/content/src/content/native_gameplay/boss_reward_bindings.rs` | 81.54% | 8 |
| `crates/gameplay/content/src/content/newhaven_travel.rs` | 0.00% | 8 |
| `crates/gameplay/content/src/content/reference_static_cell.rs` | 98.59% | 8 |
| `crates/gameplay/content/src/content/static_cell_engine.rs` | 93.01% | 8 |
| `crates/gameplay/domain/src/domain/hireling/catalogue.rs` | 100.00% | 8 |
| `crates/gameplay/domain/src/domain/hireling/food.rs` | 97.41% | 8 |
| `crates/gameplay/entities/src/carrier/boss_spawns.rs` | 69.74% | 8 |
| `crates/gameplay/entities/src/carrier/forced_player_step.rs` | 94.44% | 8 |
| `crates/gameplay/entities/src/carrier/runtime_actor_periodic/health_events.rs` | 85.45% | 8 |
| `crates/gameplay/entities/src/carrier/runtime_actor_spell_types.rs` | 95.18% | 8 |
| `crates/gameplay/entities/src/carrier/source_scene.rs` | 89.66% | 8 |
| `crates/gameplay/monster-ai/src/monster_summon/owner.rs` | 0.00% | 8 |
| `crates/gameplay/progression/src/daily_reward/xp_boost.rs` | 95.29% | 8 |
| `crates/gameplay/progression/src/prey.rs` | 100.00% | 8 |
| `crates/gameplay/quests/src/quest/arena_completion.rs` | 90.00% | 8 |
| `crates/gameplay/quests/src/quest/batch3_a/bigfoot_burden.rs` | 83.06% | 8 |
| `crates/gameplay/quests/src/quest/fire_feathered_native.rs` | 93.00% | 8 |
| `crates/gameplay/quests/src/quest/hive_access.rs` | 90.48% | 8 |
| `crates/gameplay/quests/src/quest/item_disguises.rs` | 66.04% | 8 |
| `crates/gameplay/quests/src/quest/last_creep_native.rs` | 96.86% | 8 |
| `crates/gameplay/quests/src/quest/world_callbacks/condition.rs` | 10.00% | 8 |
| `crates/gameplay/quests/src/quest/world_callbacks/native.rs` | 73.33% | 8 |
| `crates/gameplay/spell/src/spell/party.rs` | 100.00% | 8 |
| `crates/gameplay/spell/src/spell/spell_presentations/familiar.rs` | 0.00% | 8 |
| `crates/gameplay/world/src/movement/monster_map/special_movement.rs` | 91.30% | 8 |
| `crates/gameplay/combat-rules/src/attack/chase.rs` | 82.81% | 7 |
| `crates/gameplay/combat-rules/src/pvp/legality.rs` | 95.65% | 7 |
| `crates/gameplay/content-promotion/src/content/item_client_market_mint.rs` | 77.92% | 7 |
| `crates/gameplay/content/src/content/creature_policy.rs` | 91.13% | 7 |
| `crates/gameplay/content/src/content/daily_reward.rs` | 90.91% | 7 |
| `crates/gameplay/content/src/content/item_ref.rs` | 98.04% | 7 |
| `crates/gameplay/content/src/content/native_gameplay/mount_taming.rs` | 97.92% | 7 |
| `crates/gameplay/content/src/content/native_monster_callbacks/health.rs` | 93.09% | 7 |
| `crates/gameplay/content/src/content/native_omrafir.rs` | 90.96% | 7 |
| `crates/gameplay/content/src/content/npc_catalogue/travel_return.rs` | 100.00% | 7 |
| `crates/gameplay/content/src/content/project/v2/proficiency.rs` | 65.75% | 7 |
| `crates/gameplay/content/src/content/project/v2/ranged.rs` | 97.72% | 7 |
| `crates/gameplay/domain/src/domain/interaction/identity.rs` | 88.29% | 7 |
| `crates/gameplay/encounter-rules/src/raid/lifecycle.rs` | 97.45% | 7 |
| `crates/gameplay/encounters/src/bosses/bone_overlord/native_owner.rs` | 80.39% | 7 |
| `crates/gameplay/encounters/src/bosses/crystal_deaths/native_fixtures.rs` | 0.00% | 7 |
| `crates/gameplay/encounters/src/self_heal_qualification.rs` | 0.00% | 7 |
| `crates/gameplay/entities/src/carrier/creature_relocation.rs` | 47.14% | 7 |
| `crates/gameplay/entities/src/carrier/native_hits.rs` | 99.39% | 7 |
| `crates/gameplay/entities/src/carrier/soul_war_player_source.rs` | 81.11% | 7 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers/familiar.rs` | 91.67% | 7 |
| `crates/gameplay/entities/src/rashid_schedule.rs` | 99.26% | 7 |
| `crates/gameplay/foundation/src/foundation/condition_historical_source.rs` | 61.54% | 7 |
| `crates/gameplay/monster-ai/src/observability.rs` | 100.00% | 7 |
| `crates/gameplay/progression/src/daily_reward.rs` | 100.00% | 7 |
| `crates/gameplay/quests/src/quest/authored_bindings/embedded.rs` | 95.48% | 7 |
| `crates/gameplay/quests/src/quest/batch3_a/hot_cuisine/calendar.rs` | 99.14% | 7 |
| `crates/gameplay/quests/src/quest/grizzly_adams/campaign.rs` | 85.95% | 7 |
| `crates/gameplay/quests/src/quest/isle_of_evil.rs` | 92.70% | 7 |
| `crates/gameplay/quests/src/quest/native_rules.rs` | 95.24% | 7 |
| `crates/gameplay/quests/src/quest/npc_rules/player_name.rs` | 97.87% | 7 |
| `crates/gameplay/quests/src/quest/reward_callbacks/reward_text.rs` | 91.49% | 7 |
| `crates/gameplay/quests/src/quest/rotten_blood/area_icons.rs` | 89.02% | 7 |
| `crates/gameplay/quests/src/quest/world_callbacks/imported_explore.rs` | 96.63% | 7 |
| `crates/gameplay/quests/src/quest/wrath_sleeping_dragon.rs` | 95.65% | 7 |
| `crates/gameplay/social/src/chat/spam.rs` | 23.53% | 7 |
| `crates/gameplay/spell-rules/src/locate.rs` | 95.24% | 7 |
| `crates/gameplay/spell/src/spell/combat_batch.rs` | 0.00% | 7 |
| `crates/gameplay/spell/src/spell/combat_execution.rs` | 96.81% | 7 |
| `crates/gameplay/world/src/map/floor/quest_callback_scene.rs` | 0.00% | 7 |
| `crates/gameplay/world/src/world_runtime_tests_authority.rs` | 96.31% | 7 |
| `crates/gameplay/combat-rules/src/monk_shrines.rs` | 100.00% | 6 |
| `crates/gameplay/content/src/bin/oteryn-game-platform-catalog.rs` | 0.00% | 6 |
| `crates/gameplay/domain/src/domain/echo_warden.rs` | 97.66% | 6 |
| `crates/gameplay/domain/src/domain/mail.rs` | 100.00% | 6 |
| `crates/gameplay/domain/src/domain/premium.rs` | 97.44% | 6 |
| `crates/gameplay/domain/src/domain/soul_war_fourth_taint.rs` | 88.55% | 6 |
| `crates/gameplay/domain/src/domain/vip.rs` | 100.00% | 6 |
| `crates/gameplay/encounter-rules/src/boss_room.rs` | 100.00% | 6 |
| `crates/gameplay/encounters/src/bosses/goshnars_malice.rs` | 89.06% | 6 |
| `crates/gameplay/encounters/src/bosses/phase_controller/gates.rs` | 60.24% | 6 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/mushroom_think.rs` | 96.25% | 6 |
| `crates/gameplay/encounters/src/bosses/summer_2026.rs` | 0.00% | 6 |
| `crates/gameplay/entities/src/carrier/house_custody/admission.rs` | 95.95% | 6 |
| `crates/gameplay/entities/src/carrier/native_retained_teleport.rs` | 93.10% | 6 |
| `crates/gameplay/entities/src/carrier/runtime_actor_spell/mirror.rs` | 83.15% | 6 |
| `crates/gameplay/entities/src/carrier/soul_war_spite.rs` | 92.75% | 6 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers/death.rs` | 97.62% | 6 |
| `crates/gameplay/foundation/src/foundation/snapshot_facade.rs` | 85.13% | 6 |
| `crates/gameplay/monster-ai/src/monster_combat_lane/native_conditions.rs` | 0.00% | 6 |
| `crates/gameplay/monster-ai/src/monster_summon/physical_admission.rs` | 87.93% | 6 |
| `crates/gameplay/progression/src/achievement_catalogue.rs` | 83.67% | 6 |
| `crates/gameplay/progression/src/atelier/reshape.rs` | 98.38% | 6 |
| `crates/gameplay/progression/src/wheel_effects/gems.rs` | 99.04% | 6 |
| `crates/gameplay/quests/src/quest/carried_step.rs` | 54.65% | 6 |
| `crates/gameplay/quests/src/quest/elemental_spheres.rs` | 89.71% | 6 |
| `crates/gameplay/quests/src/quest/ground_stack/dense_pattern.rs` | 95.00% | 6 |
| `crates/gameplay/quests/src/quest/hero_of_bounac.rs` | 68.63% | 6 |
| `crates/gameplay/quests/src/quest/npc_rules/calendar.rs` | 97.14% | 6 |
| `crates/gameplay/quests/src/quest/npc_rules/equipped_storage.rs` | 90.20% | 6 |
| `crates/gameplay/quests/src/quest/planegazer_finale.rs` | 70.91% | 6 |
| `crates/gameplay/quests/src/quest/rottin_walls.rs` | 95.89% | 6 |
| `crates/gameplay/quests/src/quest/world_callbacks/ground.rs` | 98.41% | 6 |
| `crates/gameplay/social-rules/src/premium_snapshot.rs` | 99.33% | 6 |
| `crates/gameplay/social/src/cast/mod.rs` | 87.93% | 6 |
| `crates/gameplay/spell/src/creature_damage_spell/activity_time.rs` | 0.00% | 6 |
| `crates/gameplay/spell/src/spell/mana_training/first_vocation_vitals.rs` | 97.62% | 6 |
| `crates/gameplay/spell/src/spell/soul_window.rs` | 98.57% | 6 |
| `crates/gameplay/spell/src/spell/source_map_initialization.rs` | 0.00% | 6 |
| `crates/gameplay/world-change/src/owner.rs` | 94.74% | 6 |
| `crates/gameplay/world/src/map/floor/platform.rs` | 0.00% | 6 |
| `crates/gameplay/world/src/movement/source_floor_change/house.rs` | 0.00% | 6 |
| `crates/gameplay/combat-rules/src/attack/constants.rs` | 95.77% | 5 |
| `crates/gameplay/combat/src/creature_condition_content.rs` | 60.39% | 5 |
| `crates/gameplay/content/src/content/bosses/activity_template/galthen.rs` | 77.78% | 5 |
| `crates/gameplay/content/src/content/creature_attack_geometry.rs` | 86.32% | 5 |
| `crates/gameplay/content/src/content/daily_boost.rs` | 97.62% | 5 |
| `crates/gameplay/content/src/content/native_w01_death_events.rs` | 90.86% | 5 |
| `crates/gameplay/content/src/content/npc_catalogue/healing.rs` | 94.74% | 5 |
| `crates/gameplay/content/src/content/spell_familiar_config.rs` | 98.59% | 5 |
| `crates/gameplay/content/src/content/timed_item_definition.rs` | 42.55% | 5 |
| `crates/gameplay/domain/src/domain/forge_creature.rs` | 99.35% | 5 |
| `crates/gameplay/encounter-rules/src/raid/lua_schedule.rs` | 96.71% | 5 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/mod.rs` | 8.47% | 5 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/native_pillar.rs` | 0.00% | 5 |
| `crates/gameplay/encounters/src/bosses/soul_war_second_taint.rs` | 95.83% | 5 |
| `crates/gameplay/entities/src/carrier/native_callback_controls.rs` | 21.95% | 5 |
| `crates/gameplay/entities/src/carrier/native_callback_placement.rs` | 63.64% | 5 |
| `crates/gameplay/entities/src/carrier/tibiadrome_modifiers/draw.rs` | 95.24% | 5 |
| `crates/gameplay/entities/src/carrier/tile_stack.rs` | 84.21% | 5 |
| `crates/gameplay/foundation/src/foundation/admission_tests/tests_fresh_and_encoding.rs` | 95.94% | 5 |
| `crates/gameplay/monster-ai/src/ai/resolution.rs` | 46.34% | 5 |
| `crates/gameplay/progression/src/bin/oteryn-game-platform-achievement-catalogue.rs` | 0.00% | 5 |
| `crates/gameplay/progression/src/proficiency_modification.rs` | 0.00% | 5 |
| `crates/gameplay/progression/src/spell_wheel.rs` | 0.00% | 5 |
| `crates/gameplay/progression/src/wheel_read.rs` | 100.00% | 5 |
| `crates/gameplay/quests/src/quest/ground_stack.rs` | 99.12% | 5 |
| `crates/gameplay/quests/src/quest/ground_stack/rotation.rs` | 100.00% | 5 |
| `crates/gameplay/quests/src/quest/native_kills/great_dragon_hunt.rs` | 51.85% | 5 |
| `crates/gameplay/quests/src/quest/predicate.rs` | 99.60% | 5 |
| `crates/gameplay/quests/src/quest/reward_callbacks/survey.rs` | 96.61% | 5 |
| `crates/gameplay/quests/src/quest/shared_switches/native.rs` | 75.00% | 5 |
| `crates/gameplay/quests/src/quest/world_callbacks/clear_area.rs` | 91.78% | 5 |
| `crates/gameplay/quests/src/quest/world_callbacks/nomads_window.rs` | 83.70% | 5 |
| `crates/gameplay/social-rules/src/shared_experience.rs` | 41.51% | 5 |
| `crates/gameplay/world/src/map/overlay/quest_ground.rs` | 91.10% | 5 |
| `crates/gameplay/world/src/map_view_diff.rs` | 95.13% | 5 |
| `crates/gameplay/world/src/movement/monster_map/source_close_spawn.rs` | 96.86% | 5 |
| `crates/gameplay/world/src/movement/source_placement.rs` | 89.29% | 5 |
| `crates/gameplay/combat-rules/src/attack/ranged.rs` | 100.00% | 4 |
| `crates/gameplay/combat/src/ability/intent.rs` | 33.33% | 4 |
| `crates/gameplay/combat/src/lib.rs` | 0.00% | 4 |
| `crates/gameplay/content/src/content/charm_source_effect.rs` | 89.86% | 4 |
| `crates/gameplay/content/src/content/native_gameplay/galthen_furniture.rs` | 91.49% | 4 |
| `crates/gameplay/content/src/content/native_rotten_blood_callbacks.rs` | 77.27% | 4 |
| `crates/gameplay/content/src/content/native_soul_war.rs` | 89.73% | 4 |
| `crates/gameplay/content/src/content/npc_catalogue/grizzly_shop.rs` | 94.04% | 4 |
| `crates/gameplay/content/src/content/npc_catalogue/subtype_trades.rs` | 74.19% | 4 |
| `crates/gameplay/content/src/content/spell_familiar_defenses.rs` | 96.74% | 4 |
| `crates/gameplay/content/src/content/training_formula.rs` | 91.89% | 4 |
| `crates/gameplay/domain/src/domain/bosstiary.rs` | 98.90% | 4 |
| `crates/gameplay/domain/src/domain/condition/attributes.rs` | 98.86% | 4 |
| `crates/gameplay/domain/src/domain/guild.rs` | 100.00% | 4 |
| `crates/gameplay/domain/src/domain/soul_war_mirror.rs` | 100.00% | 4 |
| `crates/gameplay/domain/src/domain/soulpit/items/catalog.rs` | 100.00% | 4 |
| `crates/gameplay/encounters/src/bosses/goshnars_greed/mod.rs` | 77.41% | 4 |
| `crates/gameplay/encounters/src/bosses/herald_of_fire/crystal_herald_quest.rs` | 57.05% | 4 |
| `crates/gameplay/encounters/src/bosses/herald_of_fire/death_dispatch.rs` | 0.00% | 4 |
| `crates/gameplay/encounters/src/bosses/phase_controller/arbaziloth.rs` | 84.82% | 4 |
| `crates/gameplay/entities/src/carrier/arena_match.rs` | 51.02% | 4 |
| `crates/gameplay/entities/src/carrier/npc_actor/atlas.rs` | 0.00% | 4 |
| `crates/gameplay/entities/src/carrier/runtime_actor_conditions/house_observation.rs` | 0.00% | 4 |
| `crates/gameplay/entities/src/carrier/soul_war_mirror_runtime.rs` | 89.29% | 4 |
| `crates/gameplay/foundation/src/foundation/condition_bed_regen.rs` | 86.67% | 4 |
| `crates/gameplay/monster-ai/src/ai/mod.rs` | 80.00% | 4 |
| `crates/gameplay/monster-ai/src/ai_think/attack_facing.rs` | 96.00% | 4 |
| `crates/gameplay/monster-ai/src/ai_think/behaviour_profile/summon_projection.rs` | 100.00% | 4 |
| `crates/gameplay/monster-ai/src/ai_think/channel_owner/channel_owner_creature_ai_tests/creature_movement_measure.rs` | 0.00% | 4 |
| `crates/gameplay/npc/src/npc_talk/world_change_journals.rs` | 95.65% | 4 |
| `crates/gameplay/npc/src/npc_voice.rs` | 81.69% | 4 |
| `crates/gameplay/npc/src/quest_greetings.rs` | 72.63% | 4 |
| `crates/gameplay/progression/src/bestiary_achievement.rs` | 93.10% | 4 |
| `crates/gameplay/progression/src/loyalty.rs` | 100.00% | 4 |
| `crates/gameplay/quests/src/quest/authored_bindings/collection/r4a4_royal_costume_collection.rs` | 88.71% | 4 |
| `crates/gameplay/quests/src/quest/authored_bindings/task_board_use.rs` | 87.23% | 4 |
| `crates/gameplay/quests/src/quest/children_puzzle.rs` | 96.43% | 4 |
| `crates/gameplay/quests/src/quest/elemental_arrival.rs` | 100.00% | 4 |
| `crates/gameplay/quests/src/quest/grizzly_adams/catalogue.rs` | 95.96% | 4 |
| `crates/gameplay/quests/src/quest/grizzly_adams/regional_tasks.rs` | 95.10% | 4 |
| `crates/gameplay/quests/src/quest/grizzly_adams/rules.rs` | 97.20% | 4 |
| `crates/gameplay/quests/src/quest/log/loader.rs` | 97.12% | 4 |
| `crates/gameplay/quests/src/quest/npc_rules/renown.rs` | 92.94% | 4 |
| `crates/gameplay/quests/src/quest/reward_callbacks/receipt_test_base.rs` | 80.00% | 4 |
| `crates/gameplay/quests/src/quest/shared_switches.rs` | 100.00% | 4 |
| `crates/gameplay/quests/src/quest/timers.rs` | 97.22% | 4 |
| `crates/gameplay/quests/src/quest/world_callbacks/bindings.rs` | 97.00% | 4 |
| `crates/gameplay/quests/src/quest/world_callbacks/counterparts.rs` | 99.46% | 4 |
| `crates/gameplay/quests/src/quest/world_callbacks/craft_epoch.rs` | 94.12% | 4 |
| `crates/gameplay/quests/src/tutorial/steps.rs` | 98.55% | 4 |
| `crates/gameplay/social/src/cast/audit.rs` | 56.25% | 4 |
| `crates/gameplay/social/src/cast/projection.rs` | 88.83% | 4 |
| `crates/gameplay/social/src/chat/egress.rs` | 88.82% | 4 |
| `crates/gameplay/social/src/guild/disband.rs` | 0.00% | 4 |
| `crates/gameplay/social/src/party/mod.rs` | 0.00% | 4 |
| `crates/gameplay/spell-rules/src/parameter_cast.rs` | 70.31% | 4 |
| `crates/gameplay/spell/src/spell/bed_regen.rs` | 100.00% | 4 |
| `crates/gameplay/spell/src/spell/cast/equipped_regeneration.rs` | 100.00% | 4 |
| `crates/gameplay/world/src/map/door/key_use_observation.rs` | 100.00% | 4 |
| `crates/gameplay/world/src/map/facts/journal.rs` | 0.00% | 4 |
| `crates/gameplay/world/src/map/facts/source_containers.rs` | 95.76% | 4 |
| `crates/gameplay/world/src/map/floor/scripted_teleport.rs` | 0.00% | 4 |
| `crates/gameplay/world/src/movement/path_search/path_occupancy.rs` | 100.00% | 4 |
| `crates/gameplay/combat-rules/src/elite_bounty.rs` | 100.00% | 3 |
| `crates/gameplay/content/src/content/native_gameplay/cosmetics_loader/item_acquisitions.rs` | 98.67% | 3 |
| `crates/gameplay/domain/src/domain/cyclopedia.rs` | 100.00% | 3 |
| `crates/gameplay/domain/src/domain/equipment.rs` | 98.75% | 3 |
| `crates/gameplay/domain/src/domain/interaction/dispatch.rs` | 0.00% | 3 |
| `crates/gameplay/domain/src/domain/soulpit/source_bestiary.rs` | 100.00% | 3 |
| `crates/gameplay/encounter-rules/src/boss/pity.rs` | 97.87% | 3 |
| `crates/gameplay/encounter-rules/src/raid/calendar.rs` | 90.91% | 3 |
| `crates/gameplay/encounters/src/bosses/phase_controller/cults.rs` | 70.00% | 3 |
| `crates/gameplay/encounters/src/bosses/smelly_cheese/smelly_damage.rs` | 0.00% | 3 |
| `crates/gameplay/entities/src/carrier/creature_heal.rs` | 90.28% | 3 |
| `crates/gameplay/entities/src/carrier/encounter_defenders.rs` | 98.31% | 3 |
| `crates/gameplay/entities/src/carrier/native_encounter_current.rs` | 95.83% | 3 |
| `crates/gameplay/entities/src/content_adapters.rs` | 70.00% | 3 |
| `crates/gameplay/foundation/src/foundation/admission_tests/tests_reconnect_history.rs` | 95.74% | 3 |
| `crates/gameplay/foundation/src/foundation/admission_tests/tests_support.rs` | 82.69% | 3 |
| `crates/gameplay/foundation/src/foundation/speech.rs` | 100.00% | 3 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_goal_adoption.rs` | 84.52% | 3 |
| `crates/gameplay/npc/src/npc_talk/isle_of_evil.rs` | 93.00% | 3 |
| `crates/gameplay/progression/src/mana_training.rs` | 97.94% | 3 |
| `crates/gameplay/quests/src/quest/authored_bindings/npc_keys.rs` | 95.65% | 3 |
| `crates/gameplay/quests/src/quest/batch3_a/the_way_of_the_monk.rs` | 85.71% | 3 |
| `crates/gameplay/quests/src/quest/deepling_boss_access.rs` | 95.60% | 3 |
| `crates/gameplay/quests/src/quest/ice_islands_seals/callbacks.rs` | 97.22% | 3 |
| `crates/gameplay/quests/src/quest/ice_islands_seals/custody.rs` | 100.00% | 3 |
| `crates/gameplay/quests/src/quest/quests_2_focus.rs` | 100.00% | 3 |
| `crates/gameplay/quests/src/quest/soul_war/source_items.rs` | 96.96% | 3 |
| `crates/gameplay/quests/src/quest/spike_visits.rs` | 90.62% | 3 |
| `crates/gameplay/quests/src/quest/unnatural_selection.rs` | 100.00% | 3 |
| `crates/gameplay/quests/src/quest/world_callbacks/clock.rs` | 100.00% | 3 |
| `crates/gameplay/social-rules/src/party.rs` | 100.00% | 3 |
| `crates/gameplay/social-rules/src/relay.rs` | 51.52% | 3 |
| `crates/gameplay/social/src/guild.rs` | 32.50% | 3 |
| `crates/gameplay/social/src/platform_streams/enforcement/worker/metrics.rs` | 0.00% | 3 |
| `crates/gameplay/spell/src/spell/target.rs` | 100.00% | 3 |
| `crates/gameplay/world-change/src/scheduled.rs` | 100.00% | 3 |
| `crates/gameplay/world/src/movement/path_search/current_path.rs` | 100.00% | 3 |
| `crates/gameplay/world/src/movement/speed/creature_speed_fixture.rs` | 100.00% | 3 |
| `crates/gameplay/world/src/world_runtime_tests_use.rs` | 97.33% | 3 |
| `crates/gameplay/combat/src/ability/mod.rs` | 0.00% | 2 |
| `crates/gameplay/content-promotion/src/content/item_movable_promotion.rs` | 35.71% | 2 |
| `crates/gameplay/content-promotion/src/content/item_stack_default_promotion.rs` | 82.35% | 2 |
| `crates/gameplay/content-promotion/src/content/item_stack_historical_promotion.rs` | 35.71% | 2 |
| `crates/gameplay/content/src/content/activity_static_surface.rs` | 95.17% | 2 |
| `crates/gameplay/content/src/content/bosses/activity_template/soul_war_entry_gate.rs` | 0.00% | 2 |
| `crates/gameplay/content/src/content/field_condition.rs` | 89.74% | 2 |
| `crates/gameplay/content/src/content/native_container_fluids.rs` | 94.29% | 2 |
| `crates/gameplay/content/src/r4_entries.rs` | 0.00% | 2 |
| `crates/gameplay/domain/src/domain/carrier_values.rs` | 0.00% | 2 |
| `crates/gameplay/domain/src/domain/character_name.rs` | 100.00% | 2 |
| `crates/gameplay/domain/src/domain/cyclopedia/speed.rs` | 100.00% | 2 |
| `crates/gameplay/domain/src/domain/hireling/catalogue/wrapped.rs` | 100.00% | 2 |
| `crates/gameplay/domain/src/domain/hireling/dialogue.rs` | 87.86% | 2 |
| `crates/gameplay/domain/src/domain/interaction/mod.rs` | 0.00% | 2 |
| `crates/gameplay/domain/src/domain/loot_data.rs` | 100.00% | 2 |
| `crates/gameplay/domain/src/domain/market.rs` | 0.00% | 2 |
| `crates/gameplay/encounter-rules/src/raid/mod.rs` | 0.00% | 2 |
| `crates/gameplay/encounter-rules/src/raid/runner.rs` | 100.00% | 2 |
| `crates/gameplay/encounters/src/bosses/goshnars_hatred.rs` | 94.19% | 2 |
| `crates/gameplay/encounters/src/bosses/goshnars_megalomania.rs` | 97.12% | 2 |
| `crates/gameplay/encounters/src/bosses/smelly_cheese/native_owner.rs` | 0.00% | 2 |
| `crates/gameplay/entities/src/carrier/echo_child_expiry/mod.rs` | 85.71% | 2 |
| `crates/gameplay/entities/src/carrier/primal.rs` | 0.00% | 2 |
| `crates/gameplay/foundation/src/foundation/admission_authority_publication/house_transfer.rs` | 100.00% | 2 |
| `crates/gameplay/foundation/src/foundation/profile_schedule.rs` | 100.00% | 2 |
| `crates/gameplay/monster-ai/src/ai_think/creature_steps/creature_step_choice.rs` | 94.34% | 2 |
| `crates/gameplay/monster-ai/src/ai_think/source_target.rs` | 88.10% | 2 |
| `crates/gameplay/progression/src/achievement_granters.rs` | 78.21% | 2 |
| `crates/gameplay/progression/src/npc_trade_achievement.rs` | 100.00% | 2 |
| `crates/gameplay/quests/src/quest/admission_binding/shared_world.rs` | 66.67% | 2 |
| `crates/gameplay/quests/src/quest/authored_bindings/collection.rs` | 95.59% | 2 |
| `crates/gameplay/quests/src/quest/authored_bindings/occurrence.rs` | 93.71% | 2 |
| `crates/gameplay/quests/src/quest/batch3_a/the_cursed_crystal.rs` | 93.85% | 2 |
| `crates/gameplay/quests/src/quest/distinct_targets.rs` | 100.00% | 2 |
| `crates/gameplay/quests/src/quest/dreamer_death_ring.rs` | 94.44% | 2 |
| `crates/gameplay/quests/src/quest/elvenbane.rs` | 98.53% | 2 |
| `crates/gameplay/quests/src/quest/ground_stack/alternatives.rs` | 100.00% | 2 |
| `crates/gameplay/quests/src/quest/ice_islands_seals/targets.rs` | 100.00% | 2 |
| `crates/gameplay/quests/src/quest/ice_seal_paint.rs` | 100.00% | 2 |
| `crates/gameplay/quests/src/quest/koshei_amulet.rs` | 97.73% | 2 |
| `crates/gameplay/quests/src/quest/log/source_texts.rs` | 90.00% | 2 |
| `crates/gameplay/quests/src/quest/native_kills/qworld.rs` | 93.33% | 2 |
| `crates/gameplay/quests/src/quest/npc_rules/teleport.rs` | 86.67% | 2 |
| `crates/gameplay/quests/src/quest/npc_rules/validate.rs` | 98.43% | 2 |
| `crates/gameplay/quests/src/quest/reward_callbacks/colours_peer.rs` | 85.19% | 2 |
| `crates/gameplay/quests/src/quest/reward_callbacks/published_markers.rs` | 96.43% | 2 |
| `crates/gameplay/quests/src/quest/reward_callbacks/questpc7_registry_bounds.rs` | 87.50% | 2 |
| `crates/gameplay/quests/src/quest/reward_callbacks/r4a3_callback_entries.rs` | 92.86% | 2 |
| `crates/gameplay/quests/src/quest/targuna_ram.rs` | 98.33% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/arbaziloth.rs` | 95.79% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/completed_quests.rs` | 98.33% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/court_warlock.rs` | 96.77% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/dense_ground.rs` | 95.65% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/nomads_land.rs` | 75.00% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/published_markers.rs` | 93.10% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/questpc7_compat.rs` | 62.50% | 2 |
| `crates/gameplay/quests/src/quest/world_callbacks/spike_mound.rs` | 94.57% | 2 |
| `crates/gameplay/quests/src/r4_entries.rs` | 0.00% | 2 |
| `crates/gameplay/social/src/cast/preferences.rs` | 58.54% | 2 |
| `crates/gameplay/social/src/guild/deadlines.rs` | 0.00% | 2 |
| `crates/gameplay/social/src/spectate/audit.rs` | 95.89% | 2 |
| `crates/gameplay/spell-rules/src/harmony.rs` | 100.00% | 2 |
| `crates/gameplay/spell/src/spell/cast/equipped_invisibility.rs` | 100.00% | 2 |
| `crates/gameplay/spell/src/spell/cast/level_up_vitals.rs` | 99.39% | 2 |
| `crates/gameplay/spell/src/spell/cast/live_skill.rs` | 100.00% | 2 |
| `crates/gameplay/world-change/src/bindings/active_layer.rs` | 100.00% | 2 |
| `crates/gameplay/world/src/map/boot/library_bookstand.rs` | 100.00% | 2 |
| `crates/gameplay/world/src/map/door_registry.rs` | 98.51% | 2 |
| `crates/gameplay/world/src/map/facts/source_bindings.rs` | 87.41% | 2 |
| `crates/gameplay/world/src/map/facts/world_change_phases.rs` | 95.42% | 2 |
| `crates/gameplay/world/src/map/floor/house.rs` | 0.00% | 2 |
| `crates/gameplay/world/src/world_object_revert_tests_authority.rs` | 96.76% | 2 |
| `crates/gameplay/combat-rules/src/attack/block.rs` | 100.00% | 1 |
| `crates/gameplay/combat-rules/src/charm_hook.rs` | 0.00% | 1 |
| `crates/gameplay/combat-rules/src/dispatch_target.rs` | 92.86% | 1 |
| `crates/gameplay/combat-rules/src/pvp/death.rs` | 100.00% | 1 |
| `crates/gameplay/content-promotion/src/content/item_description_wiki_promotion.rs` | 0.00% | 1 |
| `crates/gameplay/content/src/content/channel_content_pin.rs` | 100.00% | 1 |
| `crates/gameplay/content/src/content/feroxa_source_maps.rs` | 98.86% | 1 |
| `crates/gameplay/content/src/content/mod.rs` | 100.00% | 1 |
| `crates/gameplay/content/src/content/native_reward_claims.rs` | 94.04% | 1 |
| `crates/gameplay/content/src/content/newhaven_tutorial_land.rs` | 100.00% | 1 |
| `crates/gameplay/domain/src/domain/hireling.rs` | 100.00% | 1 |
| `crates/gameplay/domain/src/domain/melee_definition.rs` | 100.00% | 1 |
| `crates/gameplay/encounter-rules/src/timers.rs` | 100.00% | 1 |
| `crates/gameplay/encounters/src/bosses/crystal_deaths/crystal_callbacks.rs` | 64.10% | 1 |
| `crates/gameplay/encounters/src/bosses/icicle/native_owner.rs` | 0.00% | 1 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/native_wave_spawn.rs` | 94.55% | 1 |
| `crates/gameplay/encounters/src/bosses/smelly_cheese/native_source.rs` | 89.29% | 1 |
| `crates/gameplay/encounters/src/bosses/the_welter/welter_consume.rs` | 96.81% | 1 |
| `crates/gameplay/entities/src/carrier/positions/m40.rs` | 54.55% | 1 |
| `crates/gameplay/foundation/src/foundation/ability_data/mod.rs` | 0.00% | 1 |
| `crates/gameplay/foundation/src/foundation/planned_world_reset.rs` | 100.00% | 1 |
| `crates/gameplay/monster-ai/src/ai_think/think_tests/native_parity.rs` | 98.62% | 1 |
| `crates/gameplay/progression/src/account_achievement.rs` | 100.00% | 1 |
| `crates/gameplay/progression/src/hit_training.rs` | 98.82% | 1 |
| `crates/gameplay/progression/src/promotion.rs` | 73.33% | 1 |
| `crates/gameplay/progression/src/regeneration.rs` | 99.52% | 1 |
| `crates/gameplay/progression/src/revision.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/authored_bindings/kills.rs` | 95.81% | 1 |
| `crates/gameplay/quests/src/quest/authored_bindings/progress_storage.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/batch3_a/in_service_of_yalahar.rs` | 93.10% | 1 |
| `crates/gameplay/quests/src/quest/cults_of_tibia.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/dreamer_carrot.rs` | 97.30% | 1 |
| `crates/gameplay/quests/src/quest/dreamer_fire_bug.rs` | 97.75% | 1 |
| `crates/gameplay/quests/src/quest/goblin_merchant.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/ice_islands_seals.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/log/travelling_trader.rs` | 25.00% | 1 |
| `crates/gameplay/quests/src/quest/npc_rules/../../../build_npc_programs.rs` | 95.08% | 1 |
| `crates/gameplay/quests/src/quest/npc_rules/hidden_threats.rs` | 97.89% | 1 |
| `crates/gameplay/quests/src/quest/source_deaths/r4a4_source_deaths.rs` | 98.25% | 1 |
| `crates/gameplay/quests/src/quest/task_board_catalogue.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/top_of_the_city.rs` | 88.00% | 1 |
| `crates/gameplay/quests/src/quest/world_callbacks/dense_step_teleport.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/quest/world_callbacks/live_admission.rs` | 100.00% | 1 |
| `crates/gameplay/quests/src/tutorial/corruptor_loot.rs` | 100.00% | 1 |
| `crates/gameplay/social-rules/src/egress.rs` | 100.00% | 1 |
| `crates/gameplay/social-rules/src/shared_experience_split.rs` | 98.86% | 1 |
| `crates/gameplay/social-rules/src/trust_policy.rs` | 100.00% | 1 |
| `crates/gameplay/spell-rules/src/plan.rs` | 100.00% | 1 |
| `crates/gameplay/spell/src/spell/actor_conditions/gourmet_food.rs` | 96.47% | 1 |
| `crates/gameplay/spell/src/spell/actor_conditions/item_actions.rs` | 98.80% | 1 |
| `crates/gameplay/spell/src/spell/cast/vocationless_vitals.rs` | 57.14% | 1 |
| `crates/gameplay/spell/src/spell/parity_rows.rs` | 96.63% | 1 |
| `crates/gameplay/world/src/map/facts/source_container_capacity.rs` | 100.00% | 1 |
| `crates/gameplay/world/src/map/view/source_handles.rs` | 100.00% | 1 |
| `crates/gameplay/world/src/movement/path_search/path_labels.rs` | 100.00% | 1 |
| `crates/gameplay/world/src/movement/speed/m40.rs` | 100.00% | 1 |
| `crates/gameplay/world/src/world_object_revert_tests_create.rs` | 94.86% | 1 |
| `crates/gameplay/world/src/world_runtime_tests_overlay.rs` | 94.05% | 1 |
| `crates/gameplay/combat/src/combat/pvp/lock.rs` | 100.00% | 0 |
| `crates/gameplay/content/src/content/creature_reward_empty_corpse.rs` | 96.30% | 0 |
| `crates/gameplay/content/src/content/digest.rs` | 100.00% | 0 |
| `crates/gameplay/content/src/content/fixture.rs` | 100.00% | 0 |
| `crates/gameplay/content/src/content/native_rotten_death_events.rs` | 93.10% | 0 |
| `crates/gameplay/content/src/content/native_soul_war_callbacks/w01_prepare_death.rs` | 92.50% | 0 |
| `crates/gameplay/content/src/content/native_soul_war_death_events.rs` | 94.62% | 0 |
| `crates/gameplay/content/src/content/native_soul_war_spawns.rs` | 93.48% | 0 |
| `crates/gameplay/content/src/content/npc_catalogue/quest_shops/native_fields.rs` | 100.00% | 0 |
| `crates/gameplay/content/src/content/npc_catalogue/replies.rs` | 83.58% | 0 |
| `crates/gameplay/content/src/content/npc_catalogue/rotem_valos.rs` | 94.29% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_bed_sets.rs` | 96.36% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_beds.rs` | 99.43% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_profiles.rs` | 99.58% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_v4.rs` | 97.66% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_v5.rs` | 97.85% | 0 |
| `crates/gameplay/content/src/content/reference_artifact_tests_v6.rs` | 98.71% | 0 |
| `crates/gameplay/content/src/content/spell_data/target.rs` | 100.00% | 0 |
| `crates/gameplay/content/src/content/world_reward_claims/native_state.rs` | 84.88% | 0 |
| `crates/gameplay/content/src/content/world_reward_claims/r4a5_native_placement_aliases.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/mana_shield.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/power_score.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/soul_war_cruelty.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/soulpit/passages.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/source_normal_draw.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/truncated_normal_draw.rs` | 100.00% | 0 |
| `crates/gameplay/domain/src/domain/uniform_draw.rs` | 100.00% | 0 |
| `crates/gameplay/encounter-rules/src/boss_room/source_prefix.rs` | 100.00% | 0 |
| `crates/gameplay/encounter-rules/src/thresholds.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/boreth/native_death.rs` | 95.00% | 0 |
| `crates/gameplay/encounters/src/bosses/goshnars_spite.rs` | 98.68% | 0 |
| `crates/gameplay/encounters/src/bosses/hazard_primal/primal_pod.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/resilience.rs` | 99.01% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/bakragore_think.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/chagorz_think.rs` | 99.34% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/elder_bloodjaw_think.rs` | 98.46% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/native_bloodjaw.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/native_mushroom.rs` | 96.61% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/pillar_of_dark_energy_think.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/rotten_blood/vemiath_think.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/rum_barrel/native_death.rs` | 96.23% | 0 |
| `crates/gameplay/encounters/src/bosses/soul_war_cruelty.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/soul_war_torment.rs` | 99.29% | 0 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/native_witness.rs` | 100.00% | 0 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/oberon_think.rs` | 92.31% | 0 |
| `crates/gameplay/encounters/src/bosses/source_callbacks/source_callback_intent.rs` | 70.97% | 0 |
| `crates/gameplay/encounters/src/bosses/tentacles/native_death.rs` | 99.15% | 0 |
| `crates/gameplay/encounters/src/bosses/the_welter/native_owner.rs` | 94.55% | 0 |
| `crates/gameplay/encounters/src/soul_war_mirror.rs` | 97.22% | 0 |
| `crates/gameplay/entities/src/carrier/npc_actor/conditional.rs` | 97.87% | 0 |
| `crates/gameplay/foundation/src/foundation/admission_tests/tests_reconnect_fences.rs` | 99.69% | 0 |
| `crates/gameplay/foundation/src/foundation/condition_suppression.rs` | 100.00% | 0 |
| `crates/gameplay/monster-ai/src/ai_think/channel_owner/channel_owner_creature_ai_tests/movement_timer_fixture.rs` | 100.00% | 0 |
| `crates/gameplay/monster-ai/src/ai_think/think_tests/crystal_parity.rs` | 100.00% | 0 |
| `crates/gameplay/monster-ai/src/ai_think/think_tests/movement_fixtures.rs` | 100.00% | 0 |
| `crates/gameplay/monster-ai/src/ai_think/think_tests/source_target_snapshot.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/greeting.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/npc_promotion.rs` | 86.67% | 0 |
| `crates/gameplay/npc/src/npc_talk/caller_scope.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/npc_talk/dark_trails.rs` | 96.00% | 0 |
| `crates/gameplay/npc/src/npc_talk/literal_contacts.rs` | 99.65% | 0 |
| `crates/gameplay/npc/src/npc_talk/quest_merchant.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/npc_talk/questpc7_reward_bounds.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/npc_talk/regional_contacts.rs` | 83.33% | 0 |
| `crates/gameplay/npc/src/npc_talk/source_dialogue.rs` | 100.00% | 0 |
| `crates/gameplay/npc/src/travel_prompt.rs` | 100.00% | 0 |
| `crates/gameplay/progression/src/bestiary.rs` | 100.00% | 0 |
| `crates/gameplay/progression/src/item_use_achievement.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/authored_bindings/actor_admission.rs` | 95.45% | 0 |
| `crates/gameplay/quests/src/quest/authored_bindings/imported_recipe.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/authored_bindings/shared_tracks.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/authored_bindings/state_operations.rs` | 80.00% | 0 |
| `crates/gameplay/quests/src/quest/batch3_a.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/ice_islands_seals/catalogue.rs` | 95.65% | 0 |
| `crates/gameplay/quests/src/quest/log/journal_source.rs` | 85.71% | 0 |
| `crates/gameplay/quests/src/quest/map_marks.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/native_kills/fugue.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/native_kills/phase_settlements.rs` | 97.92% | 0 |
| `crates/gameplay/quests/src/quest/npc_magic.rs` | 94.64% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/admission.rs` | 96.77% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/bounds.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/keyword.rs` | 89.80% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/questpc2_albinius_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/questpc2_gerimor_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/questpc2_gnomus_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/questpc2_henricus_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/npc_rules/questpc2_oldrak_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/r4a5_claim_sets.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/carried.rs` | 63.16% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/carried_bounds.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/corpse.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/inventory.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/sinatuki.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/temporal_binding.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/reward_callbacks/temporal_payment.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/rotten_blood/altar_transition.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/schrodinger_island.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/venore_predecessor.rs` | 93.33% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/character_requirements.rs` | 99.22% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/counter_initials.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/feaster_routes.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/guarded_routes.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/native_trials.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/per_use_reward.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/personal_trial.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/requirements.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/rewards.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/scene.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/selector_gates.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/selector_partitions.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/solid_repairs.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/state_operations.rs` | 94.06% | 0 |
| `crates/gameplay/quests/src/quest/world_callbacks/treasure_source.rs` | 100.00% | 0 |
| `crates/gameplay/quests/src/quest/world_requirement_key.rs` | 100.00% | 0 |
| `crates/gameplay/social-rules/src/public_channels.rs` | 99.50% | 0 |
| `crates/gameplay/social-rules/src/release_policy.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/cast/admission.rs` | 97.32% | 0 |
| `crates/gameplay/social/src/chat/greeting.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/chat/guild_room.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/chat/line.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/chat/relay/mod.rs` | 97.44% | 0 |
| `crates/gameplay/social/src/chat/relay/payload.rs` | 97.53% | 0 |
| `crates/gameplay/social/src/party/view.rs` | 97.96% | 0 |
| `crates/gameplay/social/src/platform_streams/enforcement.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/premium/clock.rs` | 98.78% | 0 |
| `crates/gameplay/social/src/premium/snapshot.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/spectate/grant.rs` | 96.46% | 0 |
| `crates/gameplay/social/src/spectate/projection.rs` | 84.44% | 0 |
| `crates/gameplay/social/src/spectate/rate_window.rs` | 100.00% | 0 |
| `crates/gameplay/social/src/spectate/runtime.rs` | 82.14% | 0 |
| `crates/gameplay/social/src/spectate/session.rs` | 92.38% | 0 |
| `crates/gameplay/source-critical-baseline/src/lib.rs` | 98.68% | 0 |
| `crates/gameplay/spell-rules/src/dispatch_plans/cast_legality.rs` | 95.00% | 0 |
| `crates/gameplay/spell-rules/src/dispatch_plans/ordinary_field_items.rs` | 100.00% | 0 |
| `crates/gameplay/spell-rules/src/familiar_cast.rs` | 95.00% | 0 |
| `crates/gameplay/spell-rules/src/target.rs` | 100.00% | 0 |
| `crates/gameplay/spell/src/spell/executable_catalog.rs` | 100.00% | 0 |
| `crates/gameplay/weather/src/lib.rs` | 97.98% | 0 |
| `crates/gameplay/world/src/house_scope/mod.rs` | 100.00% | 0 |
| `crates/gameplay/world/src/map/spell_tiles/immovable.rs` | 100.00% | 0 |
| `crates/gameplay/world/src/movement/path_budget.rs` | 100.00% | 0 |
| `crates/gameplay/world/src/movement/path_search/path_kernel.rs` | 97.47% | 0 |
| `crates/gameplay/world/src/movement/path_search/path_tiles.rs` | 100.00% | 0 |
| `crates/gameplay/world/src/observability.rs` | 95.74% | 0 |
| `crates/gameplay/world/src/world_object_revert_tests_duke.rs` | 96.91% | 0 |
| `crates/gameplay/world/src/world_object_revert_tests_lifecycle.rs` | 98.67% | 0 |
| `crates/gameplay/world/src/world_object_revert_tests_rearm.rs` | 98.73% | 0 |
| `crates/gameplay/world/src/world_object_revert_tests_scheduling.rs` | 99.07% | 0 |
| `crates/gameplay/world/src/world_runtime_tests_b1.rs` | 98.81% | 0 |

## Uncovered functions

Listed **1,500** of **24,684** zero-hit function records after filtering 25 generated records. Files are ordered by their remaining uncovered function count, with path as the tiebreaker.

### `crates/gameplay/content/src/content/reference_playable.rs`

```text
crates/gameplay/content/src/content/reference_playable.rs:78 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::is_item_family
crates/gameplay/content/src/content/reference_playable.rs:78 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::is_item_family
crates/gameplay/content/src/content/reference_playable.rs:82 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::production_key
crates/gameplay/content/src/content/reference_playable.rs:82 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::production_key
crates/gameplay/content/src/content/reference_playable.rs:86 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::revision_ref
crates/gameplay/content/src/content/reference_playable.rs:86 <oteryn_gameplay_content::content::reference_playable::TypedDefinitionRef as oteryn_gameplay_domain::domain::market::MarketDefinitionIdentity>::revision_ref
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:175 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16>>::is_unknown
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, u16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>, u8>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<&mut serde_json::de::Deserializer<serde_json::read::StrRead>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::string::String>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::string::String>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::string::String>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, bool>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, bool>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, bool>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemStack>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemStack>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemStack>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemStack>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u32>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u8>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u8>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u8>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>, u8>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, ()>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, [oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, i16>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceCells>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemBed>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemType>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter>
crates/gameplay/content/src/content/reference_playable.rs:196 oteryn_gameplay_content::content::reference_playable::deserialize_reference_item_field_value::<serde_json::value::Value, oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<()> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<[oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool>; 24]> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::string::String> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceElementalAttack>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentPattern>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementAllowance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceModifierBinding>> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<alloc::vec::Vec<oteryn_gameplay_content::content::reference_playable::ReferenceResistance>> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<bool> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<i16> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceCells> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceFluidType> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemBed> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemCharges> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemClassification> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemConsumption> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemContainer> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemEquipment> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemFluid> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemImbuement> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPhysical> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemPresentation> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemProtection> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemReadableWriteable> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemSkillModifiers> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemStack> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemStack> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemStack> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTarget> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTemporal> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemTradeRestrictions> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemType> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseRequirements> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemUseTransform> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceItemWeapon> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceMilliseconds> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceRationalPercent> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceSignedPoints> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode> as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u16> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u32> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:218 <oteryn_gameplay_content::content::reference_playable::ReferenceItemField<u8> as serde_core::de::Deserialize>::deserialize::<serde::private::de::missing_field::MissingFieldDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:260 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::ser::Serialize>::serialize::<&mut serde_json::ser::Serializer<&mut alloc::vec::Vec<u8>>>
crates/gameplay/content/src/content/reference_playable.rs:260 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::ser::Serialize>::serialize::<serde_json::value::ser::Serializer>
crates/gameplay/content/src/content/reference_playable.rs:260 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::ser::Serialize>::serialize::<serde_json::value::ser::Serializer>
crates/gameplay/content/src/content/reference_playable.rs:260 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::ser::Serialize>::serialize::<serde_json::value::ser::Serializer>
crates/gameplay/content/src/content/reference_playable.rs:260 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::ser::Serialize>::serialize::<serde_json::value::ser::Serializer>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:269 <oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceBedDirection>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceBedPart>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceItemType>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierElement>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceResistanceKind>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceRestoreResource>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceSkillModifierKind>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceTransformKind>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceTransformKind>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceUseEnforcementMode>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceWeaponElement>::wire
crates/gameplay/content/src/content/reference_playable.rs:286 <oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>::wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceAmmoType>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceBaseVocation>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceBedDirection>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceBedPart>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceFluidType>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceImbuementFamily>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceItemType>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierElement>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceResistanceKind>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceRestoreResource>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceSkillModifierKind>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceTemporalMode>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceUseEnforcementMode>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceWeaponElement>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:288 <oteryn_gameplay_content::content::reference_playable::ReferenceWeaponType>::from_wire
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<&mut serde_json::de::Deserializer<serde_json::read::SliceRead>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde::private::de::content::ContentDeserializer<serde_json::error::Error>>
crates/gameplay/content/src/content/reference_playable.rs:596 <oteryn_gameplay_content::content::reference_playable::ReferenceModifierParameter as serde_core::de::Deserialize>::deserialize::<serde_json::value::Value>
crates/gameplay/content/src/content/reference_playable.rs:858 <oteryn_gameplay_content::content::reference_playable::ReferenceItemSemantics>::client_projection
crates/gameplay/content/src/content/reference_playable.rs:958 <oteryn_gameplay_content::content::reference_playable::ReferenceRewardClaimDefinition>::placement
crates/gameplay/content/src/content/reference_playable.rs:958 <oteryn_gameplay_content::content::reference_playable::ReferenceRewardClaimDefinition>::placement
crates/gameplay/content/src/content/reference_playable.rs:961 <oteryn_gameplay_content::content::reference_playable::ReferenceRewardClaimDefinition>::placement::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:961 <oteryn_gameplay_content::content::reference_playable::ReferenceRewardClaimDefinition>::placement::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1011 <oteryn_gameplay_content::content::reference_playable::LoweredActionId>::new
crates/gameplay/content/src/content/reference_playable.rs:1015 <oteryn_gameplay_content::content::reference_playable::LoweredActionId>::as_str
crates/gameplay/content/src/content/reference_playable.rs:1026 <oteryn_gameplay_content::content::reference_playable::TransitionEventOwner>::new
crates/gameplay/content/src/content/reference_playable.rs:1030 <oteryn_gameplay_content::content::reference_playable::TransitionEventOwner>::as_str
crates/gameplay/content/src/content/reference_playable.rs:1075 <oteryn_gameplay_content::content::reference_playable::LocalObjectIntentFamily>::from_key
crates/gameplay/content/src/content/reference_playable.rs:1088 <oteryn_gameplay_content::content::reference_playable::LocalObjectIntentFamily>::inverse
crates/gameplay/content/src/content/reference_playable.rs:1192 <oteryn_gameplay_content::content::reference_playable::ReferenceStaticCollisionClaim>::validate_reference_field
crates/gameplay/content/src/content/reference_playable.rs:1206 <oteryn_gameplay_content::content::reference_playable::ReferenceStaticCollisionClaim>::validate_reference_field::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1206 <oteryn_gameplay_content::content::reference_playable::ReferenceStaticCollisionClaim>::validate_reference_field::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1249 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::load::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1249 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::load::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1273 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::manifest_revision_atom
crates/gameplay/content/src/content/reference_playable.rs:1280 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::require_case_bound_to_claim
crates/gameplay/content/src/content/reference_playable.rs:1292 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::require_case_bound_to_claim::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1292 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::require_case_bound_to_claim::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1301 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::resolve_case
crates/gameplay/content/src/content/reference_playable.rs:1314 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::resolve_case::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1316 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::resolve_case::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1316 <oteryn_gameplay_content::content::reference_playable::ReferenceEvidenceAuthority>::resolve_case::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1335 <oteryn_gameplay_content::content::reference_playable::EvidenceDisposition>::is_reference_promotable
crates/gameplay/content/src/content/reference_playable.rs:1339 <oteryn_gameplay_content::content::reference_playable::EvidenceDisposition>::from_manifest
crates/gameplay/content/src/content/reference_playable.rs:1374 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::from_accepted_case
crates/gameplay/content/src/content/reference_playable.rs:1374 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::from_accepted_case
crates/gameplay/content/src/content/reference_playable.rs:1384 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::manifest_revision
crates/gameplay/content/src/content/reference_playable.rs:1384 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::manifest_revision
crates/gameplay/content/src/content/reference_playable.rs:1388 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::case_key
crates/gameplay/content/src/content/reference_playable.rs:1388 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::case_key
crates/gameplay/content/src/content/reference_playable.rs:1392 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::disposition
crates/gameplay/content/src/content/reference_playable.rs:1396 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::require_reference_promotion
crates/gameplay/content/src/content/reference_playable.rs:1425 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::require_reference_promotion::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1425 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::require_reference_promotion::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1430 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::require_reference_promotion::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1430 <oteryn_gameplay_content::content::reference_playable::EvidenceBindingRef>::require_reference_promotion::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1453 <oteryn_gameplay_content::content::reference_playable::PlacementKey>::as_production_key
crates/gameplay/content/src/content/reference_playable.rs:1453 <oteryn_gameplay_content::content::reference_playable::PlacementKey>::as_production_key
crates/gameplay/content/src/content/reference_playable.rs:1457 <oteryn_gameplay_content::content::reference_playable::PlacementKey>::as_str
crates/gameplay/content/src/content/reference_playable.rs:1535 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::canonicalize_structure
crates/gameplay/content/src/content/reference_playable.rs:1538 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::canonicalize_structure::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1547 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::require_resolved
crates/gameplay/content/src/content/reference_playable.rs:1547 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::require_resolved
crates/gameplay/content/src/content/reference_playable.rs:1556 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::validate_for_reference
crates/gameplay/content/src/content/reference_playable.rs:1556 <oteryn_gameplay_content::content::reference_playable::FootprintRelation>::validate_for_reference
crates/gameplay/content/src/content/reference_playable.rs:1612 <oteryn_gameplay_content::content::reference_playable::TransitionKey>::as_str
crates/gameplay/content/src/content/reference_playable.rs:1688 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions
crates/gameplay/content/src/content/reference_playable.rs:1688 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions
crates/gameplay/content/src/content/reference_playable.rs:1691 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1691 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1692 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1692 <oteryn_gameplay_content::content::reference_playable::CanonicalReferencePlayableContent>::client_safe_definitions::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:1807 oteryn_gameplay_content::content::reference_playable::require_sorted_unique::<oteryn_gameplay_content::content::reference_playable::ReferenceEquipmentSlot>::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1807 oteryn_gameplay_content::content::reference_playable::require_sorted_unique::<oteryn_gameplay_content::content::reference_playable::ReferenceItemGroupKey>::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:1807 oteryn_gameplay_content::content::reference_playable::require_sorted_unique::<oteryn_gameplay_content::content::reference_playable::ReferenceWeaponElement>::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2102 oteryn_gameplay_content::content::reference_playable::check_bed_occupied_target
crates/gameplay/content/src/content/reference_playable.rs:2139 oteryn_gameplay_content::content::reference_playable::validate_item_bed_set::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2141 oteryn_gameplay_content::content::reference_playable::validate_item_bed_set::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2267 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2267 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2270 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2270 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2271 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2271 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2272 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:2272 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#0}::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:2276 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2276 oteryn_gameplay_content::content::reference_playable::canonicalize_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2292 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition
crates/gameplay/content/src/content/reference_playable.rs:2292 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition
crates/gameplay/content/src/content/reference_playable.rs:2318 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2318 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2323 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2323 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2331 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:2331 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_definition::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:2343 oteryn_gameplay_content::content::reference_playable::validate_loot_definition
crates/gameplay/content/src/content/reference_playable.rs:2343 oteryn_gameplay_content::content::reference_playable::validate_loot_definition
crates/gameplay/content/src/content/reference_playable.rs:2357 oteryn_gameplay_content::content::reference_playable::validate_loot_definition::entries
crates/gameplay/content/src/content/reference_playable.rs:2357 oteryn_gameplay_content::content::reference_playable::validate_loot_definition::entries
crates/gameplay/content/src/content/reference_playable.rs:2400 oteryn_gameplay_content::content::reference_playable::validate_loot_definition::validate_loot_children
crates/gameplay/content/src/content/reference_playable.rs:2400 oteryn_gameplay_content::content::reference_playable::validate_loot_definition::validate_loot_children
crates/gameplay/content/src/content/reference_playable.rs:2459 oteryn_gameplay_content::content::reference_playable::validate_definition_shape::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2461 oteryn_gameplay_content::content::reference_playable::validate_definition_shape::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2461 oteryn_gameplay_content::content::reference_playable::validate_definition_shape::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2542 oteryn_gameplay_content::content::reference_playable::resolve_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2542 oteryn_gameplay_content::content::reference_playable::resolve_definition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2555 oteryn_gameplay_content::content::reference_playable::resolve_expected_definition
crates/gameplay/content/src/content/reference_playable.rs:2555 oteryn_gameplay_content::content::reference_playable::resolve_expected_definition
crates/gameplay/content/src/content/reference_playable.rs:2645 oteryn_gameplay_content::content::reference_playable::validate_definition_references::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2645 oteryn_gameplay_content::content::reference_playable::validate_definition_references::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2663 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_count
crates/gameplay/content/src/content/reference_playable.rs:2663 oteryn_gameplay_content::content::reference_playable::validate_reward_claim_count
crates/gameplay/content/src/content/reference_playable.rs:2692 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_state
crates/gameplay/content/src/content/reference_playable.rs:2692 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_state
crates/gameplay/content/src/content/reference_playable.rs:2703 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_state::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2703 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_state::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2729 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes
crates/gameplay/content/src/content/reference_playable.rs:2751 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2753 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2753 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2767 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:2771 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#3}
crates/gameplay/content/src/content/reference_playable.rs:2771 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#3}
crates/gameplay/content/src/content/reference_playable.rs:2794 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#4}
crates/gameplay/content/src/content/reference_playable.rs:2796 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#5}
crates/gameplay/content/src/content/reference_playable.rs:2796 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#5}
crates/gameplay/content/src/content/reference_playable.rs:2809 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#6}
crates/gameplay/content/src/content/reference_playable.rs:2811 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#7}
crates/gameplay/content/src/content/reference_playable.rs:2811 oteryn_gameplay_content::content::reference_playable::validate_local_object_placement_attributes::{closure#7}
crates/gameplay/content/src/content/reference_playable.rs:2823 oteryn_gameplay_content::content::reference_playable::validate_placement
crates/gameplay/content/src/content/reference_playable.rs:2823 oteryn_gameplay_content::content::reference_playable::validate_placement
crates/gameplay/content/src/content/reference_playable.rs:2868 oteryn_gameplay_content::content::reference_playable::validate_ordering_structure
crates/gameplay/content/src/content/reference_playable.rs:2868 oteryn_gameplay_content::content::reference_playable::validate_ordering_structure
crates/gameplay/content/src/content/reference_playable.rs:2877 oteryn_gameplay_content::content::reference_playable::validate_ordering_structure::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2877 oteryn_gameplay_content::content::reference_playable::validate_ordering_structure::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2887 oteryn_gameplay_content::content::reference_playable::validate_ordering_evidence
crates/gameplay/content/src/content/reference_playable.rs:2887 oteryn_gameplay_content::content::reference_playable::validate_ordering_evidence
crates/gameplay/content/src/content/reference_playable.rs:2920 oteryn_gameplay_content::content::reference_playable::validate_transition::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:2923 oteryn_gameplay_content::content::reference_playable::validate_transition::{closure#1}::{closure#0}
crates/gameplay/content/src/content/reference_playable.rs:2924 oteryn_gameplay_content::content::reference_playable::validate_transition::{closure#1}::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:3035 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#1}::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:3035 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#1}::{closure#1}
crates/gameplay/content/src/content/reference_playable.rs:3039 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:3039 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#2}
crates/gameplay/content/src/content/reference_playable.rs:3042 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#3}
crates/gameplay/content/src/content/reference_playable.rs:3042 oteryn_gameplay_content::content::reference_playable::link_reference_playable::{closure#3}
crates/gameplay/content/src/content/reference_playable.rs:3092 oteryn_gameplay_content::content::reference_playable::corrective_tests::static_collision_without_exact_content_world_case_fails_closed::{closure#0}
```

### `crates/gameplay/world/src/map/daily.rs`

```text
crates/gameplay/world/src/map/daily.rs:22 <oteryn_gameplay_world::map::daily::DailyMap>::pick
crates/gameplay/world/src/map/daily.rs:26 <oteryn_gameplay_world::map::daily::DailyMap>::draw
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::floor_items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>
crates/gameplay/world/src/map/daily.rs:44 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:51 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:53 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:56 <oteryn_gameplay_world::map::daily::Projection>::new::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>
crates/gameplay/world/src/map/daily.rs:61 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:68 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:92 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:93 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#2}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:120 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:126 <oteryn_gameplay_world::map::daily::Projection>::from_manifest::<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#4}
crates/gameplay/world/src/map/daily.rs:157 oteryn_gameplay_world::map::daily::refusal
crates/gameplay/world/src/map/daily.rs:157 oteryn_gameplay_world::map::daily::refusal
crates/gameplay/world/src/map/daily.rs:160 oteryn_gameplay_world::map::daily::key
crates/gameplay/world/src/map/daily.rs:166 oteryn_gameplay_world::map::daily::index
crates/gameplay/world/src/map/daily.rs:170 oteryn_gameplay_world::map::daily::index::{closure#0}
crates/gameplay/world/src/map/daily.rs:171 oteryn_gameplay_world::map::daily::index::{closure#1}
crates/gameplay/world/src/map/daily.rs:172 oteryn_gameplay_world::map::daily::index::{closure#2}
crates/gameplay/world/src/map/daily.rs:172 oteryn_gameplay_world::map::daily::index::{closure#2}
crates/gameplay/world/src/map/daily.rs:175 oteryn_gameplay_world::map::daily::source_layer
crates/gameplay/world/src/map/daily.rs:175 oteryn_gameplay_world::map::daily::source_layer
crates/gameplay/world/src/map/daily.rs:179 oteryn_gameplay_world::map::daily::source_layer::{closure#0}
crates/gameplay/world/src/map/daily.rs:179 oteryn_gameplay_world::map::daily::source_layer::{closure#0}
crates/gameplay/world/src/map/daily.rs:183 oteryn_gameplay_world::map::daily::source_layer::{closure#1}
crates/gameplay/world/src/map/daily.rs:183 oteryn_gameplay_world::map::daily::source_layer::{closure#1}
crates/gameplay/world/src/map/daily.rs:184 oteryn_gameplay_world::map::daily::source_layer::{closure#2}
crates/gameplay/world/src/map/daily.rs:184 oteryn_gameplay_world::map::daily::source_layer::{closure#2}
crates/gameplay/world/src/map/daily.rs:187 oteryn_gameplay_world::map::daily::layers
crates/gameplay/world/src/map/daily.rs:212 oteryn_gameplay_world::map::daily::layers::{closure#0}
crates/gameplay/world/src/map/daily.rs:212 oteryn_gameplay_world::map::daily::layers::{closure#0}
crates/gameplay/world/src/map/daily.rs:236 oteryn_gameplay_world::map::daily::fungus
crates/gameplay/world/src/map/daily.rs:252 oteryn_gameplay_world::map::daily::fungus::{closure#0}
crates/gameplay/world/src/map/daily.rs:265 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:265 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:277 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:288 oteryn_gameplay_world::map::daily::visit::<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#1}
crates/gameplay/world/src/map/daily.rs:293 oteryn_gameplay_world::map::daily::project_bundle
crates/gameplay/world/src/map/daily.rs:300 oteryn_gameplay_world::map::daily::project_bundle::{closure#0}
crates/gameplay/world/src/map/daily.rs:306 oteryn_gameplay_world::map::daily::project_bundle::{closure#1}
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>
crates/gameplay/world/src/map/daily.rs:316 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:324 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:332 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}::{closure#0}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_closed_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unqualified_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_an_unserved_open_item_keeps_the_door_sealed::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_door_plain_gate_preserves_authored_collision::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::opening_door_collision_exception_keeps_other_solids_blocking::{closure#5}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::pkmisc_review_authored_open_key_door_closes_to_its_own_family::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::feroxa_map_phases::tests::qn5_feroxa_phase_publishes_ground_collision_combat_and_pinned_views_atomically::{closure#3}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::tests::floor_change_items_without_a_solidity_fact_are_walkable::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::facts::world_change_phases::tests::worldchg_mage_phase_hides_only_native_entry_and_restores_it::{closure#2}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::generation_item::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::items>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::spell_tiles::tests::vertical_movement::vertical_world::{closure#6}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::movement::monster_map::movement_script_tests::wolf_move::{closure#4}>::{closure#3}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:347 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}, oteryn_gameplay_world::map::load_daily_spawns::{closure#2}>::{closure#0}::{closure#1}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::project_bundle::{closure#0}, oteryn_gameplay_world::map::daily::project_bundle::{closure#1}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::a_door_is_the_content_profiles_decision_not_the_appearance_id::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::an_item_ground_without_a_solidity_fact_is_enterable::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_authored_open_key_doors_load_the_donor_family::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_level_doors_without_actions_are_walkable_for_monsters::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::crystal_open_predicate_doors_require_each_player_to_qualify::{closure#3}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::door_items>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::floor_items>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::items>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot::{closure#1}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
crates/gameplay/world/src/map/daily.rs:352 oteryn_gameplay_world::map::daily::project::<oteryn_gameplay_world::map::daily::visit<oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}, oteryn_gameplay_world::map::boot::scan<oteryn_gameplay_world::map::boot::tests::map_cutover_an_unknown_item_solidity_blocks::{closure#0}>::{closure#3}>::{closure#0}::{closure#1}::{closure#0}
```

## Failed tests

- `crystal_equipment_third_quarter_qualifies_for_move_and_combat`
  - `thread '<unnamed>' (24633) panicked at crates/gameplay/content/tests/crystal_equipment.rs:460:13:`
- `platform_streams::enforcement::transport::tests::enforcement_reader_results_identity_overlap_is_rejected`
  - `thread 'platform_streams::enforcement::transport::tests::enforcement_reader_results_identity_overlap_is_rejected' (29254) panicked at crates/gameplay/social/src/platform_streams/enforcement/transport.rs:275:13:`
- `platform_streams::profile_b::tests::profile_b_config_default_off_strict_flags_and_products`
  - `thread 'platform_streams::profile_b::tests::profile_b_config_default_off_strict_flags_and_products' (29281) panicked at crates/gameplay/social/src/platform_streams/profile_b/tests.rs:520:9:`
- `platform_streams::tests::startup_keeps_required_pullers_when_optional_loyalty_is_unusable`
  - No panic line was emitted. The test returned `Error: Invalid("OTERYN_PREMIUM_CLIENT_IDENTITY_PEM")`.
- `premium::tests::platform_pem_paths_require_checked_files`
  - No panic line was emitted. The test returned `Error: Invalid("OTERYN_PREMIUM_CLIENT_IDENTITY_PEM")`.

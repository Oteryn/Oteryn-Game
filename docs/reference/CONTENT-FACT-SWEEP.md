# Gameplay content fact sweep

This inventory covers direct item, creature, NPC, quest and travel identifiers, map coordinates, prices and cooldowns in gameplay and the server. The search excluded tests, fixtures, protocol code, generated files and spell engine rules. Dynamically assembled identifiers and unlabeled numbers cannot be exhaustively classified by a literal search.

Paths below are relative to `crates/gameplay/`. The server's Newhaven start and Frosty identity now come from JSON. No further direct content selectors were identified in the server sweep.

## Source qualification and saved definitions

| Location | Reason retained |
| --- | --- |
| `content/src/content/bosses/activity_template.rs:879` | The Lord Retro creature and death hook form one specific exception to source-hook admission. |
| `content/src/content/native_gameplay/galthen_furniture.rs:26` | The ordered external IDs verify the two records of a hashed furniture capture. |
| `content/src/content/native_monster_callbacks.rs:182-197` | The closed list bounds the extra event records the native callback witness may contain. |
| `content/src/content/native_monster_callbacks.rs:272,653` | Candy Horror dispatches a specific attack qualifier. Charging Outburst identifies the target checked against the source transformation witness. |
| `content/src/content/native_rotten_blood_callbacks.rs:54,61` | The pillar is the sole exception to the source repository and revision check. |
| `quests/src/quest/published_quest_pins.rs:446,464,515,544,549,665,725,781` | Each predecessor or extension applies to a specific published definition or saved track namespace. |
| `durability/src/durability/quest_world_callback.rs:341` | The old Children of the Revolution definition hash grants only a passage read. |

## Durable evidence and historical prices

The following paths are relative to `crates/gameplay/durability/src/durability/`.

| Location | Reason retained |
| --- | --- |
| `activity_handoff/boss_room.rs:732` | Matches a specific active Megalomania room and creature pair during handoff. |
| `quest_state/soul_war/entry_clock.rs:93-100` | Verifies six exact room and creature pairs and the recorded room lifetime before trusting the entry clock. |
| `consume_transform/mimar.rs:25` | Validates the pickup deadline established by migration 3597 at lines 106, 117 and 216. |
| `creature_source_items/cloak_blood_step.rs:183` | Verifies the minting spell receipt, encounter, caster and field together. |
| `highscore_snapshot.rs:907` | The Phosphorus leaderboard uses both historical database identities to aggregate existing records. |
| `item_decay_retire/retirement_workflow.rs:510-512` | Excludes specific existing corpse and decay stages from retirement accounting. |
| `item_fee_burn_audit/purchase_cause.rs:118-126` | The audit decoder must still accept the exact V1 imbuement fees. |
| `npc_purchase/recovery.rs:38-40` | Checks the Kawill and Pydar blessing receipt chain during recovery. |
| `quest_world_callback/vampire_coffin.rs:234,239` | Checks past corpse mints and both boss chest identities before allowing a pending payment. |
| `raid_runner/cake.rs:189` | The conditional update consumes a placed Cake Golem row for the recorded raid firing and generation. |
| `tutorial_viola.rs:287` | The literal is the byte representation of the durable mission intent. |

## Key formats and limits

| Location | Reason retained |
| --- | --- |
| `content/src/content/npc_catalogue/service.rs:20` | Maximum representable coin payment for the sell operation. |
| `dispatch/src/gameplay_transport/npc_command.rs:595,1134`, `dispatch/src/gameplay_transport/npc_command/service_context.rs:20` | Hireling bank actors use a dynamic key prefix. |
| `entities/src/carrier/npc_actor/hireling.rs:7`, `durability/src/durability/house_hireling/model.rs:56,65` | Encode and parse hireling instance identities. |
| `dispatch/src/gameplay_transport/pvp_live.rs:65` | Summon hit is a combat condition key. |
| `dispatch/src/gameplay_transport/quest_log.rs:269`, `durability/src/durability/quest_state.rs:518`, `quests/src/quest/batch3_a/bigfoot_burden.rs:7` | Prefixes construct or recognize families of persisted progress keys. |
| `quests/src/quest/entry_cooldowns.rs:8`, `quests/src/quest/quest_scripts.rs:33`, `quests/src/quest/world_callbacks/boss_room.rs:13` | Upper bounds reject malformed cooldowns across all definitions. |
| `durability/src/durability/item_use/premium_scroll.rs:154` | Retry backoff for the delivery worker. |
| `housing/src/house_bed_regen.rs:31` | Converts regenerated points into time deducted from food. |
| `social/src/cast/admission.rs:21`, `social/src/cast/chat.rs:39` | Expiration of spectator admission and chat authority. |

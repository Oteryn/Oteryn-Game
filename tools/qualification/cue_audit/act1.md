# Action cue audit

PRESENT 280 · DIFFERENT 42 · MISSING 269 · NO_ACTION 103 · NOT_PLAYER 1 · UNSURE 0

287 calls, 695 rows after expansion. Crystal 201189f871d23597b82caf88fd611454a2ddefb8. Static server review only. Negotiated refusal details and potion utterances count when the server sends the matching code. Matching words in another message channel count as present where noted. Ground and carried differences are noted on the same row. Generic success alone does not count as a cue. Specific client feedback with different wording counts as DIFFERENT.

## Second pass

Of the 24 open rows, 20 lack the donor action, three lack a cue and one has different wording. The three cosmetic premium refusals are present in the client at `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:371`.

The recheck covered both food paths, the separate ground reward route, exercise polling, condition potions and durable gourmet cooldowns. The client cannot infer a named draw, a food phrase or a missile from a successful USE or charge count.

The 20 newly classified NO_ACTION rows cover player-target vessels (5), the ascension scroll (3), store coins (2), voiced decoration toggles (2), the cobra flask (2), and one each for the market terminal, worn sweetheart ring, roasting meat, orphan lamp deletion, timed barrel and molten gold. The TSV cites the nearest dispatcher or binding for each absent action.

## Missing and different cues by cause

- **124** All 124 items have food profiles. Both paths set speech to `None`. Also change `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1181`. ‘foods.lua 151’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:132`
- **65** Carried reward settlement returns a disposition without the draw announcement or event visuals. ‘anniversary_reward_boxes.lua 67’, ‘christmas_bundle.lua 33’, ‘glooth_bag.lua 31’, ‘reward_bags.lua 84’, ‘surprise_music_box.lua 24’ → `crates/gameplay/dispatch-items/src/gameplay_transport/reward_bag_use.rs:319`
- **24** Exercise charge processing omits dummy impact, missiles and stop messages. ‘exercise_training_weapons.lua 69, 75, 81, 87, 94, 102, 120, 123, 128’ → `crates/gameplay/dispatch/src/gameplay_transport/loop_training/exercise.rs:209`
- **16** Potion checks return generic requirements feedback in place of the spoken restriction. ‘potions.lua 79’ → `crates/gameplay/dispatch/src/gameplay_transport/condition_potions.rs:120` and `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:261`
- **10** Gourmet settlement omits dish speech and returns a generic cooldown. ‘hireling_foods.lua 46, 58’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/gourmet/pending.rs:29` and `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/gourmet/pending.rs:42`
- **9** Lamp placement returns a result without the donor visual or specific refusal text. ‘hireling_lamp.lua 9, 10, 13, 14, 17, 18, 21, 22, 38’ → `crates/gameplay/dispatch-npc/src/gameplay_transport/hireling.rs:407` and `crates/gameplay/dispatch-npc/src/gameplay_transport/hireling.rs:495`
- **7** Promotion scrolls use generic success, duplicate and level messages. ‘wheel_scrolls.lua 13, 19, 23’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1355` and `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1360` and `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1501`
- **7** Exercise start and refusal share generic training panel feedback. ‘exercise_training_weapons.lua 162, 168, 173, 183, 194, 201, 212’ → `crates/gameplay/dispatch/src/gameplay_transport/loop_training/exercise.rs:461`
- **6** Rust conversion falls outside the repair tool presentation branch. ‘rust_remover.lua 101, 102, 106’ → `crates/gameplay/dispatch-items/src/gameplay_transport/consume_transform_use.rs:222`
- **6** Door use returns a disposition without door sounds. ‘custom_door.lua 21, 28’, ‘key_door.lua 40, 50’, ‘level_door.lua 18’, ‘quest_door.lua 18’ → `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:228`
- **5** Condition potions return an utterance without the magic effect. ‘potions.lua 118, 128’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1109`
- **3** House decoration refusal returns without indoor-use feedback. ‘anniversary_balloons.lua 92’, ‘carpets.lua 175, 181’ → `crates/gameplay/dispatch-house/src/gameplay_transport/house_item_use.rs:445`
- **3** Key use returns generic mismatch feedback and omits sounds. ‘key_door.lua 59, 65, 69’ → `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:293`
- **2** Thornfire crafting projects wolves without extinguishing smoke or refill text. ‘prepared_bucket.lua 42, 76’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1081`
- **2** Unavailable offline training has no disabled-statue message. ‘multi_skill_trainer.lua 5’, ‘skill_trainer.lua 12’ → `crates/gameplay/dispatch-core/src/gameplay_transport/loop_training/multi_statue.rs:108` and `crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs:235`
- **2** Cosmetic refusals bypass the committed feedback publisher. ‘usable_outfit_items.lua 67, 84’ → `crates/gameplay/dispatch-items/src/gameplay_transport/cosmetic_item_use.rs:384`
- **2** Blackjack has a fixed notice and omits the remaining-gulps message. ‘pot_of_blackjack.lua 22’ → `crates/gameplay/dispatch/src/gameplay_transport/novelty_item_use.rs:122`
- **2** Ticket conversion only emits a visual for demonic blood. ‘lottery_ticket.lua 5, 8’ → `crates/gameplay/dispatch-items/src/gameplay_transport/consume_transform_use.rs:370`
- **2** Ground planting only displays effects for the watering can. ‘ice_flower_seeds.lua 6, 14’ → `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/planting.rs:323`
- **2** Level and storage failures both become Locked. ‘level_door.lua 22’, ‘quest_door.lua 22’ → `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:231`
- **1** Wolf spawning omits smoke at each pad. ‘prepared_bucket.lua 57’ → `crates/gameplay/dispatch-core/src/gameplay_transport/item_craft/thornfire.rs:60`
- **1** Statue premium check returns REFUSED without a reason. ‘skill_trainer.lua 18’ → `crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs:149`
- **1** Multi-skill statue maps premium failure to RequirementNotMet. ‘multi_skill_trainer.lua 10’ → `crates/gameplay/dispatch-core/src/gameplay_transport/loop_training/multi_statue.rs:123`
- **1** The shrine knowledge check returns a generic requirement failure. ‘imbuement_shrine.lua 5’ → `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:365`
- **1** Hive gate traversal sets the destination without teleport effect 11. ‘hive_gates.lua 20’ → `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:3191`
- **1** Restore potions return an utterance without the blue effect. ‘potions.lua 97’ → `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:319`
- **1** Potion use omits the drinking sound. ‘potions.lua 113’ → `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:319`
- **1** Ladder protection lock returns NotPossible without a specific explanation. ‘ladder_up.lua 13’ → `crates/gameplay/dispatch-movement/src/gameplay_transport/bundle_ladder.rs:190`
- **1** Food fullness uses generic client wording. ‘foods.lua 146’ → `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:264`
- **1** Eating publishes speech without the eating sound. ‘foods.lua 153’ → `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:347`
- **1** Cube notice sends only the reward text. ‘drome_cube.lua 35’ → `crates/gameplay/dispatch-core/src/gameplay_transport/item_use/drome_cube.rs:114`
- **1** Same-style bed refusal has no decoration speech. ‘bed_modification_kits.lua 34’ → `crates/gameplay/dispatch-house/src/gameplay_transport/house_item_use.rs:445`

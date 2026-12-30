# Action cues

**PRESENT** 108 · **DIFFERENT** 208 · **MISSING** 216 · **NO_ACTION** 174 · **NOT_PLAYER** 17 · **UNSURE** 0

The 284 grep hits at CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` expand to 723 rows. Both trees count separately. Ranges include the TSV header as line 1. Private feedback in place of speech counts as DIFFERENT. NO_ACTION identifies the missing donor interaction at the cited selector or rule lookup. Generic chest rows cover bound claims only.

## Gaps by cause

The last column counts newly identified gaps among the 165 previously unresolved rows. Paths point to the publisher or decision to change.

| Rows | Cause and TSV lines | Change location | New |
|---:|---|---|---:|
| 191 | Taming sends private outcome text and omits the target effect. Lines 388–458, 460–530, 536–542, 544–581, 586–589 | `crates/gameplay/dispatch-items/src/gameplay_transport/mount_taming.rs:836` | 0 |
| 44 | Drink application restores stats and conditions without speech or blue effects. Lines 316–317, 319–339, 696–716 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:305` | 0 |
| 18 | Claim refusals omit item names and weights. Lines 70–75, 222–224, 232–234, 652–657 | `crates/gameplay/dispatch-items/src/gameplay_transport/bundle_chest.rs:571`<br>`crates/gameplay/dispatch-items/src/gameplay_transport/bundle_chest.rs:573`<br>`crates/gameplay/social/src/interaction/chest_use.rs:664` | 18 |
| 16 | Placed instruments select a fixed note including a green harp override. Lines 255–256, 661, 663, 668–675, 685–686, 690–691 | `crates/gameplay/durability/src/durability/consume_transform_house/decorations.rs:488` | 0 |
| 13 | Fishing feedback covers sewer shocks and sewer casts only. Lines 271–273, 278, 286, 341–343, 345–346, 351–352, 634 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1086` | 0 |
| 12 | Jar failure sends one fixed private message and omits the puff. Lines 2–13 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/mummy.rs:175` | 0 |
| 10 | Jack furniture callbacks replace both lines in tibia-tales.json. Lines 366–375 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4196`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223` | 0 |
| 9 | Sculpting uses gathering results outside the carried recipe feedback table. Lines 33–38, 627–628, 631 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1092` | 0 |
| 8 | Reward bag craft returns only a disposition for the supported draws. Lines 21, 23–28, 215 | `crates/gameplay/dispatch-items/src/gameplay_transport/reward_bag_use.rs:319` | 0 |
| 8 | Claim receipts replace named rewards with generic client feedback. Lines 68–69, 92–93, 231, 235, 650–651 | `crates/gameplay/dispatch-items/src/gameplay_transport/bundle_chest.rs:515` | 8 |
| 5 | Blood Brothers dust rewards share one ashes reply and omit green magic. Lines 39–43 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:239`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:1094` | 5 |
| 5 | Quest tool success messages use private text instead of speech. Lines 46–47, 60, 64–65 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223` | 0 |
| 5 | Spent water exits before fishing effects. Lines 274, 279–281, 344 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:639`<br>`crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:603` | 1 |
| 5 | Corpse fishing omits the splash and rubbish speech. Lines 283–284, 348–349, 633 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:394` | 0 |
| 4 | Rabbit skinning sends private text instead of speech. Lines 29–32 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:308`<br>`crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:402` | 0 |
| 4 | Carried recipes fall outside conversion-feedback.json. Lines 45, 56, 365, 643 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1092` | 4 |
| 4 | Skinning publishes rabbit feedback only and omits ordinary corpse effects. Lines 54–55, 629–630 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:394` | 0 |
| 4 | Temple scroll returns movement or refusal without publishing the travel cues. Lines 192–195 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/temple_scroll.rs:309`<br>`crates/gameplay/dispatch-items/src/gameplay_transport/item_use/temple_scroll.rs:203` | 0 |
| 4 | Feyrist entry callbacks specify destinations without teleport effects. Lines 293–296 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147` | 0 |
| 4 | Empty fluid uses lack the donor empty-vessel refusal. Lines 315, 340, 695, 717 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:368`<br>`crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1857` | 4 |
| 4 | Furniture placement uses house admission without the construction kit instructions. Lines 376–377, 718–719 | `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:125`<br>`crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:210` | 4 |
| 3 | Soulpit travel omits the origin flash. Lines 76–78 | `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit/passages.rs:102`<br>`crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit/passages.rs:213` | 3 |
| 3 | Corpse fishing loses the owner refusal. Lines 282, 347, 632 | `crates/gameplay/durability/src/durability/item_craft/skinning.rs:237` | 3 |
| 3 | Enchanted equipment use resolves the recipe without visual feedback. Lines 357, 362–363 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/enchanting.rs:215` | 1 |
| 3 | Golden display checks progress and transforms without cues. Lines 384–386 | `crates/gameplay/durability/src/durability/consume_transform_house/decorations.rs:523` | 0 |
| 3 | Dawnport departure returns a disposition without the vocation cues. Lines 607–609 | `crates/gameplay/dispatch-quests/src/gameplay_transport/dawnport_departure.rs:335`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/dawnport_departure.rs:338` | 3 |
| 3 | World board lists active changes only and omits Crystal announcements. Lines 722–724 | `crates/gameplay/dispatch-quests/src/gameplay_transport/world_event.rs:200` | 0 |
| 2 | Unsupported knife targets receive generic use feedback. Lines 53, 626 | `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:878` | 2 |
| 2 | Shattered Isles ring callback changes the reply and omits POFF. Lines 58–59 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223` | 2 |
| 2 | Children of the Revolution shelf replaces speech and omits the puff. Lines 225, 230 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134` | 2 |
| 2 | Ancient helmet upgrade emits one fire area at the floor. Lines 291–292 | `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/item_movement.rs:962` | 2 |
| 2 | Lions Rock resolves the ritual without the central thunder and changes the announcement. Lines 299–300 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134`<br>`crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223` | 2 |
| 2 | House furniture conversion commits without a puff. Lines 378, 720 | `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:353` | 0 |
| 1 | Hidden Threats polishing transforms fragments silently. Lines 61 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134` | 1 |
| 1 | Lock pick success uses revised wording in quest-contacts.json. Lines 62 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223` | 0 |
| 1 | Unnatural Selection uses a shorter skull line. Lines 226 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4196` | 1 |
| 1 | Goldfish reward omits the carrot line. Lines 227 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4196` | 1 |
| 1 | Ore wagon destination uses teleport instead of hit area. Lines 236 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4154` | 0 |
| 1 | Decoration kit outside a house returns no plan or refusal text. Lines 288 | `crates/gameplay/items/src/novelty_items/item_uses.rs:747` | 0 |
| 1 | Legacy shrine filter returns generic use feedback. Lines 297 | `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:159` | 1 |
| 1 | Feyrist entry gates have no early-use failure message. Lines 298 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446` | 0 |
| 1 | Goshnar tombstone omits departure blood. Lines 310 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/scripts.rs:681` | 1 |
| 1 | Elemental Spheres omits the active machine warning. Lines 354 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:2360` | 1 |
| 1 | Liquid temple steps omit arrival magic. Lines 387 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147` | 1 |
| 1 | Missing glider component returns RequirementNotMet without listing parts. Lines 532 | `crates/gameplay/durability/src/durability/consume_transform_cosmetics.rs:208` | 0 |
| 1 | Summon rejection loses the taming explanation. Lines 535 | `crates/gameplay/dispatch-items/src/gameplay_transport/mount_taming.rs:644` | 1 |
| 1 | Foxmouse taming omits the curse warning. Lines 543 | `crates/gameplay/dispatch-items/src/gameplay_transport/mount_taming.rs:602` | 1 |
| 1 | Wagon ticket refusal uses private text instead of speech. Lines 594 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446` | 0 |
| 1 | Stone refusal publishes text without the puff. Lines 622 | `crates/gameplay/dispatch-quests/src/gameplay_transport/adventurers_stone.rs:74` | 0 |
| 1 | Botany web burning omits the fire hit. Lines 635 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134` | 1 |

## Checks on the largest findings

- Taming has a second publisher at `mount_taming/music_box_cues.rs:42`. It accepts only 16244. Ordinary outcomes reach private system feedback through `dispatch-core/src/gameplay_transport/chat_intent.rs:330`.
- Both drink routes reach `item_use.rs:305`. The carried path at `dispatch/src/gameplay_transport/item_use/from_memory.rs:312` restricts utterances to potions. Its Drink arm at line 350 applies the same silent restoration.
- Sewer casts publish at `item_craft/conversion.rs:778–788,1090`. Spent water returns earlier. Corpse 9582 uses skinning. Both global 12560 splash calls are unreachable. Mechanical rod 9306 lacks the 21414 quest catch.
- House presentation forwards stored effect IDs. The harp override in `content/houses/placed-actions.json:32–36` and fixed catalogue notes account for the instrument differences.
- The Horestis failure and cooldown branches in `quest_callbacks/mummy.rs:166–175` send distinct private messages. Neither chooses random speech or emits POFF.
- Both quest publication routes preserve the replacement Jack lines from `content/quests/world-callbacks/tibia-tales.json:160–426`. See `quest_callbacks/execute.rs:4193–4223` and `quest_callbacks/scene_items.rs:708–716`.
- Client references to protocol.rs in the TSV use `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:245–286,359–387`. Reward receipts take precedence, then negotiated refusal details, then generic result labels. The UI consumes them at `apps/client/src/features/0011-world-interaction/protocol.rs:52–99`.

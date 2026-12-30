# Action cues

**PRESENT** 102 · **DIFFERENT** 161 · **MISSING** 192 · **NO_ACTION** 89 · **NOT_PLAYER** 14 · **UNSURE** 165

284 grep hits produced 723 rows at CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8`. Both script trees count separately. Line ranges below include the TSV header as line 1. Private feedback in place of speech counts as DIFFERENT. Placed instruments were checked in houses. UNSURE rows are excluded from the findings.

## Missing and different cues by cause

- **191** Taming sends private outcome text and omits the target effect. TSV 388–458, 460–530, 536–542, 544–581, 586–589. Change `crates/gameplay/dispatch-items/src/gameplay_transport/mount_taming.rs:836`.
- **44** Drink application restores stats and conditions without speech or blue effects. TSV 316–317, 319–339, 696–716. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:305`.
- **25** Fishing feedback covers sewer shocks and sewer casts only. TSV 271–273, 278–281, 283–287, 341–346, 348–352, 633–634. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1086`.
- **16** Placed instruments select a fixed note including a green harp override. TSV 255–256, 661, 663, 668–675, 685–686, 690–691. Change `crates/gameplay/durability/src/durability/consume_transform_house/decorations.rs:488`.
- **12** Jar failure sends one fixed private message and omits the puff. TSV 2–13. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/mummy.rs:175`.
- **10** Jack furniture callbacks replace both lines in tibia-tales.json. TSV 366–375. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4196`, `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`.
- **9** Sculpting uses gathering results outside the carried recipe feedback table. TSV 33–38, 627–628, 631. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/conversion.rs:1092`.
- **8** Reward bag craft returns only a disposition for the supported draws. TSV 21, 23–28, 215. Change `crates/gameplay/dispatch-items/src/gameplay_transport/reward_bag_use.rs:319`.
- **5** Quest tool success messages use private text instead of speech. TSV 46–47, 60, 64–65. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`.
- **4** Rabbit skinning sends private text instead of speech. TSV 29–32. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:308`, `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:402`.
- **4** Skinning publishes rabbit feedback only and omits ordinary corpse effects. TSV 54–55, 629–630. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/skinning.rs:394`.
- **4** Temple scroll returns movement or refusal without publishing the travel cues. TSV 192–195. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/temple_scroll.rs:309`, `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/temple_scroll.rs:203`.
- **4** Feyrist entry callbacks specify destinations without teleport effects. TSV 293–296. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147`.
- **3** Golden display checks progress and transforms without cues. TSV 384–386. Change `crates/gameplay/durability/src/durability/consume_transform_house/decorations.rs:523`.
- **3** World board lists active changes only and omits Crystal announcements. TSV 722–724. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/world_event.rs:200`.
- **2** Enchanted equipment use resolves the recipe without visual feedback. TSV 362–363. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/enchanting.rs:215`.
- **2** House furniture conversion commits without a puff. TSV 378, 720. Change `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:353`.
- **1** Lock pick success uses revised wording in quest-contacts.json. TSV 62. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`.
- **1** Ore wagon destination uses teleport instead of hit area. TSV 236. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4154`.
- **1** Decoration kit outside a house returns no plan or refusal text. TSV 288. Change `crates/gameplay/items/src/novelty_items/item_uses.rs:747`.
- **1** Feyrist entry gates have no early-use failure message. TSV 298. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`.
- **1** Missing glider component returns RequirementNotMet without listing parts. TSV 532. Change `crates/gameplay/durability/src/durability/consume_transform_cosmetics.rs:208`.
- **1** Wagon ticket refusal uses private text instead of speech. TSV 594. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3446`.
- **1** Stone refusal publishes text without the puff. TSV 622. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/adventurers_stone.rs:74`.

The carried drink route at `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:350` delegates to the same drink handler. Its utterance selection at line 312 covers potions only.

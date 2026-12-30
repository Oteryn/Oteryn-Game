# Quest cue audit, middle third

UNSURE | MISSING | PRESENT | DIFFERENT | NO_ACTION | NOT_PLAYER
--- | --- | --- | --- | --- | ---
678 | 144 | 149 | 65 | 133 | 24

Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8`, hits 951–1900 of 2,850 by C path order and numeric line. Counts include expanded table entries. Static review only. The carried fast path in `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:112` classifies consumables. Quest world callbacks and soul core conversion use separate handlers. UNSURE includes unresolved bindings and unverified delivery.

## Missing and different cues by cause

- **36 · Travel callbacks omit magic effects**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4147`. movements_entrance_teleport 101, 103, 109, 116, 118, movements_fount 10, 14, movements_lava_teleport 22, 24, 27, 31, movements_hoist 11, 25, movements_teleport_king_zelos 9, movements_exit 10, movements_fast_way 21, 23, 30, movements_shortcut 14, 17, ore_wagons_gnoproma 19, movements_lower_roshamuul 11, 41.
- **26 · Shared trial omits portal effects**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:209`. movements_deep_terror 45, 46, 52, 53, 64, movements_glooth_horror 43, 44, 51, 52, 58, 59, 70, movements_lava 72, 73, 80, 81, 87, 88, 103, movements_professor_maxxen 58, 59, 66, 67, 73, 74, 85.
- **25 · Soul core conversion returns only a disposition**. See `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit.rs:306`, `crates/gameplay/dispatch-activities/src/gameplay_transport/soulpit.rs:303`. exalted_core 37, 38, 44, 45, 61, 62, 71, 72, 78, 79, 85, 87, soul_prism 46, 47, 53, 54, 70, 71, 80, 81, 87, 88, 94, 98, 101.
- **20 · Soul War chest returns only a disposition**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/soul_war_reward.rs:315`. action-reward_soul_war 12, 17, 22.
- **19 · Timira chests use fixed text**. See `content/quests/authored-bindings/within_the_tides_journey.json:4772`. actions_boss_timira_fight 389.
- **12 · Shared machine feedback ignores the activation state**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:197`. actions_machines_deep_terror 16, 21, 27, actions_machines_glooth_horror 16, 21, 27, actions_machines_lava 16, 21, 27, actions_machines_professor_maxxen 16, 21, 27.
- **10 · Arbaziloth rod loses shield outcome**. See `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/arbaziloth_rod.rs:168`. arbaziloth_fight 265, 266, 270, 271, 275, 283, 284.
- **8 · Shared trial combines occupied and unpowered refusals**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:226`. movements_deep_terror 43, 50, movements_glooth_horror 49, 56, movements_lava 78, 85, movements_professor_maxxen 64, 71.
- **7 · Occupied boss portals use text**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:619`. actions_portal_minis_ancient_feud 96, actions_portal_minis_kilmaresh 78.
- **6 · Success speech sent as quest feedback**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`. movements_exit 11, movements_morik 13, 6-mind-travel 101, movements_mission11 28.
- **5 · Mound outcomes use replacement text**. See `content/quests/world-callbacks/spike-objectives.json:382`. actions_spirit_shovel 24, 33.
- **4 · Gathering callbacks use alternate success text**. See `content/quests/world-callbacks/r4_kilmaresh.json:162`, `content/quests/world-callbacks/r4_kilmaresh.json:206`, `content/quests/world-callbacks/roshamuul.json:453`, `content/quests/world-callbacks/roshamuul.json:508`. actions_glasshoneyfun 6, actions_scissors 7, actions_chalk 28, actions_gravel 20.
- **4 · Arbaziloth fire has no presentation**. See `crates/gameplay/dispatch-core/src/gameplay_transport/encounter_phases.rs:1081`. arbaziloth_fight 147, 149, 215, 216.
- **4 · Forgemaster departure discards the phase result**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/encounter_phases.rs:916`. arbaziloth_fight 230, 244, 245, 248.
- **4 · Root harvesting uses fixed reward data**. See `content/quests/world-callbacks/oramond-native-roots.json:5`. actions_to_take_roots 13, 17, 33, 37.
- **3 · Trial timeout relocates silently**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/timed_encounter/shared_trial.rs:71`. movements_deep_terror 26, movements_glooth_horror 25, movements_professor_maxxen 40.
- **3 · Blue pollen uses a fixed reward message**. See `content/quests/world-callbacks/r4_dark_trails_pollen.json:5`. actions_blue_pollen 28, 32.
- **3 · Charge tiles update storage silently**. See `content/quests/world-callbacks/shadows-of-yalahar.json:465`. movements_mission05 12, 17, 18.
- **2 · Maxxen shortcut carries no messages**. See `content/quests/questpc7-world-callbacks.json:7544`. movements_fast_way 24, 29.
- **2 · Liquid Black ladder uses giant ice**. See `content/quests/world-callbacks.json:13511`. movements_ladder 10, 13.
- **2 · Sewer repairs have no speech**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4193`. actions_the_ancient_sewers 24.
- **2 · Egg callbacks omit progress feedback**. See `content/quests/world-callbacks/r4_targuna.json:130`. actions_tortoise_eggs 77, 78.
- **1 · Step refusals use text for speech**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`. movements_lava_teleport 30.
- **1 · Koshei callback uses alternate dialogue**. See `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/definition_target.rs:406`. action_boss 8.

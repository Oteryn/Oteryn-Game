# Movement and event cue audit

412 grep hits, 1372 expanded rows at CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8`.

- PRESENT 894
- DIFFERENT 18
- MISSING 93
- NO_ACTION 100
- NOT_PLAYER 6
- UNSURE 261

## Confirmed gaps by cause

- 18 MISSING Dawnport trial installs the vocation without tutorial, equipment messages or visual effects. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/dawnport_trial.rs:319`. Donor dawnport_vocation_trial.lua:199, dawnport_vocation_trial.lua:202, dawnport_vocation_trial.lua:206, dawnport_vocation_trial.lua:215, dawnport_vocation_trial.lua:351.
- 12 MISSING Native map teleport resolves the exact landing without an arrival effect (world/src/map/floor.rs:568). Change `crates/gameplay/dispatch-movement/src/gameplay_transport/paced_movement.rs:419`. Donor teleport.lua:13.
- 11 MISSING / 1 DIFFERENT Nightmare Isles and Fury Gates commit travel without teleport visuals. Fury denial uses the same text as private quest feedback instead of speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/daily_world_gates.rs:337`. Donor nightmare_isles.lua:46, nightmare_isles.lua:48, nightmare_isles.lua:66, nightmare_isles.lua:68, nightmare_isles.lua:107, nightmare_isles.lua:109, fury_gates.lua:54, fury_gates.lua:55, fury_gates.lua:59, fury_gates.lua:61, fury_gates.lua:63, fury_gates.lua:65.
- 7 MISSING / 1 DIFFERENT Discovery step reports only completion and omits milestone, area, viewpoint and firework cues. Completion says Subarea discovered! All seven points of interest found. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia/step.rs:164`. Donor discovery_system.lua:544, discovery_system.lua:573, discovery_system.lua:593, discovery_system.lua:601, discovery_system.lua:610, discovery_system.lua:611, discovery_system.lua:647, discovery_system.lua:648.
- 7 MISSING Pick transformations publish only sand feedback at both commit exits (775 and 896). Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:775`. Donor register_actions.lua:313, register_actions.lua:632, register_actions.lua:636, register_actions.lua:640, register_actions.lua:644, register_actions.lua:648, register_actions.lua:652.
- 7 DIFFERENT Tool success uses private quest feedback for the same text instead of monster speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`. Donor register_actions.lua:923, register_actions.lua:931, register_actions.lua:983, register_actions.lua:998, register_actions.lua:1123, register_actions.lua:1134, register_actions.lua:1145.
- 6 MISSING Drefia shovel callbacks award tears and scroll pieces without success text or magic. Change `content/quests/world-callbacks/gravedigger-of-drefia.json:992`. Donor register_actions.lua:401, register_actions.lua:402, register_actions.lua:450, register_actions.lua:451, register_actions.lua:455, register_actions.lua:456.
- 4 DIFFERENT Base-only outfit choice omits addon number. Change `crates/gameplay/dispatch-items/src/gameplay_transport/cosmetic_item_use.rs:408`. Donor addon_doll.lua:69.
- 3 MISSING Yalahar sewer callbacks update progress without pipe or drain effects. Change `content/quests/world-callbacks/l6-tools.json:62`. Donor register_actions.lua:893, register_actions.lua:901, register_actions.lua:916.
- 3 MISSING Nomad entrance publishes a puff only on the cave tile instead of all four positions. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134`. Donor nomad_entrance.lua:85.
- 2 MISSING Machete removes wild growth and invalidates the ground cache without a puff. Change `crates/gameplay/dispatch-combat/src/gameplay_transport/field_removal.rs:323`. Donor register_actions.lua:240, register_actions.lua:872.
- 2 MISSING Pick 3456 refines shiny stone 10310 without BLOCKHIT. Change `crates/gameplay/dispatch/src/gameplay_transport/mining/mod.rs:342`. Donor register_actions.lua:284, register_actions.lua:626.
- 2 MISSING Sea of Light mine has failure prose but no success speech or failed-roll puff. Change `content/quests/world-callbacks/sea-of-light.json:47`. Donor register_actions.lua:664, register_actions.lua:667.
- 2 MISSING Scythe entry callback lacks arrival and denial effects. Change `content/quests/world-callbacks/q115-secret-library.json:974`. Donor register_actions.lua:1059, register_actions.lua:1061.
- 2 MISSING Gnomprona 33558,32754,14 lacks departure and arrival effects. Change `content/quests/world-callbacks.json:15307`. Donor gnomprona.lua:31, gnomprona.lua:33.
- 2 MISSING Citizenship commits the return or temple step without teleport effects. Change `crates/gameplay/dispatch/src/gameplay_transport/character_home_town.rs:217`. Donor citizen.lua:42, citizen.lua:48.
- 2 MISSING Alawar vault 38010–38011 lacks arrival effects. Change `content/quests/world-callbacks.json:5`. Donor teleport.lua:13.
- 2 MISSING Rathleton civic routes select destinations without departure effect or speech. Change `content/quests/world-callbacks/rathleton-civic.json:5`. Donor voting_oramond.lua:22, voting_oramond.lua:23.
- 2 MISSING Login settles offline training and retains only success or failure. Change `crates/gameplay/dispatch-core/src/gameplay_transport/loop_training.rs:250`. Donor offline_training.lua:15, offline_training.lua:53.
- 2 MISSING Safe field contact skips the player without publishing a puff. Change `crates/gameplay/dispatch-movement/src/gameplay_transport/actor_spell/field_step_ingress.rs:354`. Donor poison_field.lua:22, energy_field.lua:17.
- 2 DIFFERENT Claw uses alternate text from content/items/noxious-claw.json. Change `crates/gameplay/dispatch-movement/src/gameplay_transport/equipment_move.rs:1152`. Donor claw_of_the_noxious_spawn.lua:7.
- 1 DIFFERENT Level 8 advice for players without a vocation names the Rookgaard Oracle instead of Oressa in Dawnport. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/level_up_live.rs:164`. Donor dawnport.lua:22.
- 1 MISSING Knife 3469 awards beard and spawns guard without speech. Change `content/quests/world-callbacks/what-a-foolish-quest.json:549`. Donor register_actions.lua:1165.
- 1 DIFFERENT Shrine denial sends the same words as private quest feedback instead of monster speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`. Donor shrine_entrance.lua:82.
- 1 MISSING Hazard drop admits the Plunder Patriarch without its line. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/primal_menace.rs:148`. Donor hazard_primal.lua:132.
- 1 DIFFERENT Party mana refusal says Not enough mana for the party spell. Change `crates/gameplay/dispatch-social/src/gameplay_transport/party_spell_feedback.rs:31`. Donor register_spells.lua:548.
- 1 MISSING Underwater entry applies drowning without the random bubble effect. Change `crates/gameplay/dispatch-core/src/gameplay_transport/paced_movement/underwater_drown.rs:156`. Donor drowning.lua:27.
- 1 MISSING Stamina Extension updates hunting stamina without the grant notice. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1995`. Donor concoctions.lua:11.
- 1 MISSING Donation settlement returns the map result without a goal announcement. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia.rs:420`. Donor discovery_system.lua:262.
- 1 MISSING Respawn initialization applies rates without announcing areas. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia/respawn.rs:74`. Donor discovery_system.lua:284.

Static review only. The inventory counts each matching call once before expanding values. PRESENT applies to the trigger identified in the row. The carried-use shortcut at `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:127` handles food, potions and fluids. Tools and scripted items were checked against their separate handlers. UNSURE rows remain open and are excluded from confirmed gaps. Mount lines count separately by look and ambient sounds by zone and event.

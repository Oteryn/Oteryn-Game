# Movement and event cue audit

412 grep hits, 1420 expanded rows at CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8`.

- PRESENT 948
- DIFFERENT 30
- MISSING 130
- NO_ACTION 306
- NOT_PLAYER 6
- UNSURE 0

## Confirmed gaps by cause

- 18 MISSING Dawnport trial installs the vocation without tutorial, equipment messages or visual effects. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/dawnport_trial.rs:319`. Donor dawnport_vocation_trial.lua:199, dawnport_vocation_trial.lua:202, dawnport_vocation_trial.lua:206, dawnport_vocation_trial.lua:215, dawnport_vocation_trial.lua:351.
- 13 MISSING Native map transitions move the player without the arrival visual or the Dark Cathedral exit source visual. Change `crates/gameplay/dispatch-movement/src/gameplay_transport/paced_movement.rs:419`. Donor dark_cathedral_teleports.lua:39, teleport.lua:13.
- 11 MISSING / 1 DIFFERENT Nightmare Isles and Fury Gates commit travel without teleport visuals. Fury denial uses the same text as private quest feedback instead of speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/daily_world_gates.rs:337`. Donor nightmare_isles.lua:46, nightmare_isles.lua:48, nightmare_isles.lua:66, nightmare_isles.lua:68, nightmare_isles.lua:107, nightmare_isles.lua:109, fury_gates.lua:54, fury_gates.lua:55, fury_gates.lua:59, fury_gates.lua:61, fury_gates.lua:63, fury_gates.lua:65.
- 7 MISSING / 1 DIFFERENT Discovery step reports only completion and omits milestone, area, viewpoint and firework cues. Completion says Subarea discovered! All seven points of interest found. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia/step.rs:164`. Donor discovery_system.lua:544, discovery_system.lua:573, discovery_system.lua:593, discovery_system.lua:601, discovery_system.lua:610, discovery_system.lua:611, discovery_system.lua:647, discovery_system.lua:648.
- 4 MISSING / 4 DIFFERENT Party spell failure sends “Party spell could not be cast.” or “Not enough mana for the party spell.” without a puff. Change `crates/gameplay/dispatch-social/src/gameplay_transport/party_spell_feedback.rs:31`. Donor register_spells.lua:524, register_spells.lua:525, register_spells.lua:541, register_spells.lua:542, register_spells.lua:549, register_spells.lua:554, register_spells.lua:555, register_spells.lua:548.
- 7 MISSING Pick transformations publish only sand feedback at both commit exits (775 and 896). Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:775`. Donor register_actions.lua:313, register_actions.lua:632, register_actions.lua:636, register_actions.lua:640, register_actions.lua:644, register_actions.lua:648, register_actions.lua:652.
- 7 DIFFERENT Tool success uses private quest feedback for the same text instead of monster speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4223`. Donor register_actions.lua:923, register_actions.lua:931, register_actions.lua:983, register_actions.lua:998, register_actions.lua:1123, register_actions.lua:1134, register_actions.lua:1145.
- 7 MISSING Drefia shovel callbacks omit failure text, reward text and magic. Change `content/quests/world-callbacks/gravedigger-of-drefia.json:1046`, `content/quests/world-callbacks/gravedigger-of-drefia.json:992`. Donor register_actions.lua:407, register_actions.lua:401, register_actions.lua:402, register_actions.lua:450, register_actions.lua:451, register_actions.lua:455, register_actions.lua:456.
- 5 MISSING Login omits welcome, boost and chest notices. Change `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/mod.rs:770`. Donor login.lua:42, login.lua:57, login.lua:58, login.lua:63.
- 4 DIFFERENT Base-only outfit choice omits addon number. Change `crates/gameplay/dispatch-items/src/gameplay_transport/cosmetic_item_use.rs:408`. Donor addon_doll.lua:69.
- 4 MISSING Foolish Quest tool callbacks omit sulphur rings, flower speech and both emperor lines. Change `content/quests/world-callbacks/what-a-foolish-quest.json:160`, `content/quests/world-callbacks/what-a-foolish-quest.json:385`, `content/quests/world-callbacks/what-a-foolish-quest.json:500`, `content/quests/world-callbacks/what-a-foolish-quest.json:549`. Donor register_actions.lua:1008, register_actions.lua:1152, register_actions.lua:1160, register_actions.lua:1165.
- 2 MISSING / 2 DIFFERENT Conjure failures give generic text and omit puff. Change `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/world_item_cast/grant_reads.rs:132`. Donor register_spells.lua:582, register_spells.lua:583, register_spells.lua:589, register_spells.lua:590.
- 3 MISSING Yalahar sewer callbacks update progress without pipe or drain effects. Change `content/quests/world-callbacks/l6-tools.json:62`. Donor register_actions.lua:893, register_actions.lua:901, register_actions.lua:916.
- 3 MISSING Nomad entrance publishes a puff only on the cave tile instead of all four positions. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4134`. Donor nomad_entrance.lua:85.
- 3 MISSING Rashid schedule lacks startup and rotation effects. Change `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_voice.rs:74`. Donor rashid.lua:24, rashid.lua:49, rashid.lua:52.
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
- 2 MISSING Crystal grinder omits success text. Change `content/quests/world-callbacks/qready1-crafts.json:52`. Donor register_actions.lua:1199, register_actions.lua:1208.
- 2 DIFFERENT Dark Cathedral gate shows effect 11 on the destination or rollback cell. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:4154`. Donor dark_cathedral_teleports.lua:43, dark_cathedral_teleports.lua:47.
- 1 MISSING / 1 DIFFERENT Conjure profiles omit red for 3147 and select blue for Practise Magic Missile (3174). Change `content/abilities/definitions/player-spells.json:1`. Donor register_spells.lua:598.
- 2 DIFFERENT Door collision returns generic refusal. Change `crates/gameplay/world/src/map/floor.rs:866`. Donor closing_door.lua:31, closing_door.lua:43.
- 1 DIFFERENT Level 8 advice for players without a vocation names the Rookgaard Oracle instead of Oressa in Dawnport. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/level_up_live.rs:164`. Donor dawnport.lua:22.
- 1 DIFFERENT Shrine denial sends the same words as private quest feedback instead of monster speech. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks.rs:1266`. Donor shrine_entrance.lua:82.
- 1 MISSING Hazard drop admits the Plunder Patriarch without its line. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/primal_menace.rs:148`. Donor hazard_primal.lua:132.
- 1 MISSING Underwater entry applies drowning without the random bubble effect. Change `crates/gameplay/dispatch-core/src/gameplay_transport/paced_movement/underwater_drown.rs:156`. Donor drowning.lua:27.
- 1 MISSING Stamina Extension updates hunting stamina without the grant notice. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_use.rs:1995`. Donor concoctions.lua:11.
- 1 MISSING Donation settlement returns the map result without a goal announcement. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia.rs:420`. Donor discovery_system.lua:262.
- 1 MISSING Respawn initialization applies rates without announcing areas. Change `crates/gameplay/dispatch-progression/src/gameplay_transport/cyclopedia/respawn.rs:74`. Donor discovery_system.lua:284.
- 1 DIFFERENT Rope ascent loses the protection-zone explanation. Change `crates/gameplay/dispatch-movement/src/gameplay_transport/rope.rs:241`. Donor register_actions.lua:328.
- 1 MISSING Stone refusal lacks puff. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/adventurers_stone.rs:74`. Donor adventurers_stone.lua:25.
- 1 MISSING Bride encounter transfer lacks teleport effect. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/encounter.rs:237`. Donor vampire_bride_death.lua:22.
- 1 MISSING Echo Warden portal omits agony. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/echo_warden.rs:136`. Donor echo_warden_portal.lua:23.
- 1 MISSING Horse rental expiry is silent. Change `crates/gameplay/dispatch-core/src/gameplay_transport/appearance_change.rs:211`. Donor check_mount.lua:26.
- 1 MISSING Ape City cask reset lacks green magic. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:1088`. Donor register_actions.lua:106.
- 1 MISSING Rope ascent omits the 7762 tutorial. Change `crates/gameplay/dispatch-movement/src/gameplay_transport/rope.rs:719`. Donor register_actions.lua:332.
- 1 MISSING Beregar rubble refusal is silent. Change `content/quests/world-callbacks/beregar-railway.json:533`. Donor register_actions.lua:791.
- 1 MISSING Cake bridge lacks fireworks. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/cake_event.rs:351`. Donor a_piece_of_cake_config.lua:354.
- 1 MISSING Cake raid spawn lacks red magic. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/raid_live_world.rs:331`. Donor a_piece_of_cake_config.lua:400.
- 1 MISSING Dark Cathedral repeat lever has no bound reply. Change `content/quests/world-callbacks/shadows-of-yalahar.json:16`. Donor dark_cathedral_teleports.lua:20.
- 1 MISSING Daily fungus change lacks a visual. Change `crates/gameplay/world/src/map/daily.rs:386`. Donor their_masters_voice.lua:13.
- 1 MISSING Initial timed NPC placement skips the arrival effect. Change `apps/game-server/src/node/serve/bundle_npcs/day_night.rs:40`. Donor spawns_npc_by_time.lua:207.
- 1 MISSING Stamina regeneration has no login summary. Change `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:823`. Donor regenerate_stamina.lua:32.
- 1 MISSING Boss exit omits countdown. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/source_boss_exit.rs:64`. Donor boss_lever_death.lua:27.
- 1 DIFFERENT Bound map furniture returns the generic rotation refusal. Change `crates/gameplay/dispatch-items/src/gameplay_transport/item_transform.rs:148`. Donor on_rotate_item.lua:5.
- 1 MISSING Boss reward rolls omit loot list. Change `crates/gameplay/dispatch-quests/src/gameplay_transport/boss_encounter.rs:208`. Donor reward_chest.lua:123.

## Static cross-checks

- Dawnport trial AIDs 25000 and 25005–25008 enter through `crates/gameplay/dispatch-movement/src/gameplay_transport/paced_movement.rs:1933`. Only vocation conversion runs. Departure doors require USE and Newhaven tutorials have separate triggers.
- Native teleport endpoints match the transition records for 38001–38006, 38012–38017 and 35022. The resolver at `crates/gameplay/world/src/map/floor.rs:568` returns a cell. The client at `apps/client/src/features/0023-presentation/view/methods.rs:257` renders published effects. The private spell visual cannot supply a map teleport effect.
- Nightmare Isles and Fury Gates share the commit at `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/daily_world_gates.rs:337`. Special movement and underwater processing add no teleport effect. Line 367 sends private feedback.
- The carried-use shortcut at `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:127` covers food, potions and fluids. Targeted tools use separate routes. Conjure success is expanded by donor spell, including both memory and durable grant publication. NO_ACTION references identify the dispatcher or registry checked for the absent trigger.

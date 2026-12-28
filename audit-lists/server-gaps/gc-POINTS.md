# lane gc points
waterfall_quest eastward jump: TRUE-DONE slice 1
kazordoon_ore_wagons Lost Cavern house tiles: TRUE-DONE slice 2 (rows already in content)
hellgate occupant relocation: TRUE-DONE slice 3 (content must add eject_players{creatures:true}, see SHAPES)
map marks other than Cross: TRUE-NOT-DONE (both wires, quest_log.rs:255 and personal_map_marks.rs:55, carry only a cross; needs a new capability number); content may use Cross meanwhile
sea serpent reusable descent: TRUE-DONE slice 4; missing-fish replies: gb
dream_courts weekday boss: WRONG (Crystal actions_dreamscar_levers.lua:77-82 and globalevents_the_dream_courts.lua:5-14 pick by os.date weekday; code equals donor)
dream_courts curse holders excluded until reset: WRONG (Crystal actions_dreamcatcher_curse.lua:45 LastBossCurse<1, cleared only in resetArea; code equals donor)
revenant Malice entry refused: TRUE-DONE slice 5 (all Instance activities)
dark_trails seance teleport / talk teleports (guards): TRUE-DONE slice 6 (rows needed, SHAPES 2)
revenant fog portal 33627,31422,10: TRUE-CONTENT (map: wall item 32376 stands on the portal tile, also in the Crystal map; remove it from the world placement; soul_war_world.rs then works)
shargon 4 or 5 players: WRONG (Crystal actions_lever_death_priest_shargon.lua needs exactly 5)
shargon growth reaction: TRUE-NOT-DONE (Crystal shargon_growth_check.lua puts the 20 reapers at 176,386,7, a place outside the map: no usable donor)
ravager lever: TRUE-CONTENT (same row shape as boss-fight-death-priest-shargon in r4_boss_fights.json; actions_lever_the_ravager.lua:1-62 and creaturescripts_kill_the_ravager.lua:1-28)
yalahar last-fight teleports 7809/7810: TRUE-CONTENT (quest_script on.step with check creatures not at_least 1 in the room; boss-fight-azerus already makes the death portal)
ultimate_challenges surrender portal: TRUE-DONE slice 7
ultimate_challenges repeat fights: WRONG (Crystal halvar.lua refuses after rank 3, code equals donor)
ultimate_challenges Halvar payment talk: gb (FOR_GB 1)
ultimate_challenges trophy tile: ALREADY as claim (ClaimReward category 4); step tiles 3264-3266 are only another way to the same claim
ultimate_challenges constants (protocol arena.rs, prize_chest.rs, pit_exit.rs west offset, donor.rs, item_look.rs): TRUE-NOT-DONE (moves only, lowest priority)
a_pirates_tail (batch 4 "blue shield"): TRUE-DONE slice 8 for wave + shield (rows needed, SHAPES 4); the counter icon TRUE-NOT-DONE (player quest icons go only through rotten_blood_presentation.rs, which is not mine)
scatterbrained_sorcerer Magic Door: TRUE-CONTENT
revenant Holy Area effect: TRUE-CONTENT
targuna sandcastles: TRUE-CONTENT; red-floor plates and Herald portal: ALREADY (content herald.json, dispatch-combat herald_fire_fields.rs:41-120, PG herald_lever.rs:542); red-south mark: map marks above; Adrian deposit, counted replies: gb; HERALD_BOSS and creature_source_items.rs:190 constants: TRUE-NOT-DONE (moves only)
order_of_the_lion guard pass/out: TRUE-CONTENT with slice 6; ledger: TRUE-CONTENT; Drume skirmish: ALREADY (PG lion_drume.rs, both outcomes); squads and jail: TRUE-NOT-DONE (no Crystal script)
order_of_the_stag cathedral: TRUE-CONTENT with map (hole, spawn, descent, exit wall as quest_script rows; the crypt room 32399..32404,32466..32472,5 must be put into the world first); constants stag_beaks.rs, court_warlock.rs: TRUE-NOT-DONE (moves only)
brotherhood levers 3045/3046: TRUE-CONTENT (row of 3047 exists, dreamer-dread-lord-scroll); nightmare-rank alternative: WRONG (actions_lever_brotherhood.lua asks only the Brotherhood outfit)
blood_brothers four-player crystals: WRONG for Crystal (actions_blood_crystal.lua:1-21 gives item 8453 once to one player)
ice_islands chakoyas: TRUE-CONTENT (three `spawn` steps, each with its band of one `roll`); 5-minute wait: WRONG (not in register_actions.lua:696-752); fines, greetings: gb
dark_trails repairs, pollen: TRUE-CONTENT; the speech with them: `say` action of the same script
shadows_of_yalahar missions 5-13: TRUE-CONTENT (each effect has a script action; random charging, headache, monster on failure by `roll`); Scutty keyword: gb
in_service_of_yalahar sewer marks: TRUE-CONTENT with Cross; Azerus death portal: ALREADY; rat outfit: TRUE-CONTENT (`disguise`; no Crystal source)
parchment_room Premium: TRUE-CONTENT (`requires_premium` of the claim is honoured by bundle_chest.rs; Crystal has none); demons: ALREADY (loop_move/parchment.rs)
lion_trophy prerequisite: ALREADY (shared-access-callbacks.json:3955 entry track, PG m01b_explore/lion_trophy.rs)
schrodinger goblet/confetti: TRUE-NOT-DONE (Crystal has the items 37272-37274 but no script)
adventurers_guild hunt start, palace cracks: TRUE-NOT-DONE (no Crystal script); constants: TRUE-NOT-DONE (moves only)
isle_of_evil lockout: WRONG (Mastermind before the other claims is the donor's order)
treasure_hunt, shellodon_mount, roost_of_the_graveborn, dream_warden lantern/cistern: TRUE-NOT-DONE (no Crystal script; whole-quest design first)
oriental_outfits: PostgreSQL run only, nothing to write
dragon_slayer, factions, rift_warrior, kissing_a_pig, tutorial Menesto, gewen tickets, bag 12413: gb (FOR_GB)
soil_guardian, devil_helmet, elementalist, windward, travora, dream_courts timed.rs and reward_callbacks.rs:1830: TRUE-NOT-DONE (hard-coded values equal to the data; moves only, lowest priority)
their_masters_voice, colours_of_magic, bored, stampede, oriental_trader, nomads, steamship, mutated_pumpkin, frosty, swamp_fever: lane ga

# Batch 1 (gaps/server-gaps-1.md, base 651e36be)
2 craft feedback for the star herb: TRUE-DONE (a75363db); the row itself is TRUE-CONTENT
2 soul redemption with the sacred talisman: TRUE-CONTENT (reward row + `on.reward` script); validator not loosened, the SQL triggers of 4118/5236 check the same
4 hive objects of the map (monolith, pore, antenna): TRUE-DONE (bcd0fa16); rows TRUE-CONTENT. Chitin from corpses, drum/hatchlings: TRUE-CONTENT (reward rows and scripts)
5 mirror encounter with the 30 s reset: TRUE-CONTENT (existing transform/reset plus `on.callback` script)
7 mirrors: ALREADY (rows kilmaresh-mind-mirror-57505/57506). Potion, shards at the shrine, energy fields, grave texts: TRUE-CONTENT
7 six tomb puzzles: TRUE-NOT-DONE (no donor source; the definition itself says CHOSEN_OTERYN_APPROXIMATION, targets unresolved)
7 Golden Bijou for Saideh: WRONG for the donor (yonan.lua:207 takes it; saideh.lua:53 is only a greeting)
8 share of the current life: TRUE-DONE (a15aa31e). Paired book effects: TRUE-CONTENT
8 Summon Familiar prerequisite: TRUE-NOT-DONE (needs `Check::KnowsSpell` in quest_scripts.rs/scripts.rs, patch request)
8 temporary spell lock: TRUE-NOT-DONE (no source says where, when or how long)
22 hive keywords, labels, 8 and 50 in npc_command: TRUE-NOT-DONE (not my file; patch request, 48adb8f8 opens HATCHLING_COUNT, ACCESS_COST and CHITIN_TASK for it)
22 counter.rs:409-414,568-571 and shared_progress.rs:97,134 (task range, weights, 3 and 5 days): TRUE-NOT-DONE (content_constants! and facts! accept exactly the named fields, so a new fact cannot load today's JSON; content and code must land in one commit)

# Content rows that need no new code (lane gc)
All paths are Crystal 201189f8. `script` = a `quest_script` row in content/quests/mechanic-tables.
- Hellgate: add `creatures: true` to eject_players of the closing row (SHAPES 1).
- Seance teleport, Bounac guard pass/out: script `on.reward` + `move` (SHAPES 2; bounac_guard.lua: in 32397,32480,-4; out 32401,32480,-4; effect 11).
- Ratmiral wave and water: SHAPES 4.
- Revenant: script `on.reward` oteryn:quest-reward/l13-revenant-first|second with effect 50 on_player and the say texts (usable_outfit_items.lua:26-27,90). Map: take wall item 32376 off 33627,31422,-10.
- Magic Door (magic_door.lua:3-24, action 17318/17319): use rows, script `inside` checks, `move`.
- Targuna sandcastles (movements_sandcastles.lua): 13 step rows with own track and a shared counter, effect 3, at 10 a `credit` of the achievement row "Castle Crasher".
- Ice Islands chakoyas (register_actions.lua:696-752): tool rows at 32399,31051 / 32394,31062 / 32393,31072 (floor -7): 7185 -> 7186, back after 60 s; three spawn steps with roll 1/2/3 of 3, effect 11.
- Dark Trails: pollen 21088 -> 21090 for 10 min; sewers 21039/21040 -> 21792 for 120 s, counter to 20 (actions_the_ancient_sewers.lua:24-38); Ravager lever as boss_room row (actions_lever_the_ravager.lua:1-62, creaturescripts_kill_the_ravager.lua:1-28), shape of boss-fight-death-priest-shargon.
- Brotherhood levers 3045 (32784,32222,-14 -> 7844, outfits >= 2) and 3046 (32785,32230,-14 -> 7846, outfits >= 3): copies of oteryn:quest-callback/dreamer-dread-lord-scroll.
- In Service of Yalahar: teleports 7809/7810 (movements_last_fight_teleport.lua); sewer marks (palimuth.lua:87-90, Cross).
- Shadows of Yalahar: movements_mission05/11/12, actions_mission09/11/12/13, action_telas_teleport.
- Order of the Lion: Evrard ledger (action_evrard_quest.lua:6-17, uid 47404 and 47405).
- Order of the Stag: bounac_cathedral.lua:65-200. Missing in our world: crypt room 32399..32404, 32466..32471, floor -5, its south wall 32402,32472 and arrival tile 32402,32467,-5. Rows for the hole (417 -> 52654 on tile 32402,32467,-4 for 300 s when 3249 lies on 32402,32465,-4, tool = pick), descent, spawn of Ancient Lion Warlock at 32403,32470,-5 when none is there, chest 32401,32469,-5, exit to 32402,32473,-4.
- Arena shame texts: optional, SHAPES 3.

# Batch 1
- 2: feedback row, SHAPES 5. Redemption: reward row carried_item 22009 on creature_target tainted_soul, take 1, no temporary_creature (the validator refuses it together with creature_target), script `on.reward` with effect, spawn, remove_target. This passes valid_carried_inputs (reward_callbacks.rs:1010-1075). No donor script for the redemption, so mark the texts as authored.
- 4: `objects` rows, SHAPES 6. Chitin on fresh crawler corpses: reward row with fresh_corpse. Drum 14255 and hatchlings: reward row with creature_target + capture_creature, script for the drum.
- 5 (blood_brothers actions_lersatio_mirrors.lua:46-80): keep transform 8721 + reset 30000 on rows blood-brothers-lersatio-mirror-{1,2,3}-0. For the `-1` rows a script `on.callback` with `{"after_ms":30000,"do":[{"transform":{"positions":[MIRROR],"from":8721,"to":8667}}]}`. Mirrors 32965,31457,-2 / 32966,31456,-2 / 32968,31456,-2. Says: "STOP THAT, YOU WORM, OR I'LL SHOW YOU THE BEAUTY OF DEATH." (-0) and "FINE. DIE PRETTY!" (-1).
- 7 (kilmaresh 6-mind-travel.lua). Mirrors: add teleport_effect ENERGYAREA to the two rows.
  Potion 31350: carried reward row like l13-revenant-first (carried_item + take 1, no give, repeatable; `require` is asked before the item is taken, quest_tool_use.rs:851), script `on.reward` with require `wears` 31306 and `inside` 33857..33873,31526..31540,-7; then one die of 2 with two `move` steps to 33913,31653,-9 and 33921,31650,-9, and the message "You feel shaky and dizzy, the world turns dark around you. Then your sight clears again - and you are somewhere else."
  Shards 31354/31355/31356 on the shrine: rows shaped like kilmaresh/statue-40036 with one flag for each shard; the three texts in `on.callback` steps with `track` checks on Memories.
  Energy fields (item.lua:2382-2390, item 2126 at 33906,31628 / 33900,31627 / 33898,31623 / 33905,31620, floor -9): four StepIn rows, one for each field, because `on_step` needs `selector.native` and that holds one place. Each: item_on_target {on_step, item 31354, alternatives 31355 and 31356, count 1}, requires_world_admission, a preserving storage row, return_on_failure false (a player without a shard walks on). UNVERIFIED: that our base map has 2126 on these four tiles, and its ordinal; look it up first. Deviation: we take the shard with the lowest instance id, the donor a random kind.
  Grave uid 57543/57544: "The grave is empty. Nothing than gaping void." when Thirteen.Presente is 1, else "Empty." (actions_tumulo.lua, actions_tumuloerro.lua).
- 8 (actions_teleport_book_world.lua:7-45): eight rows between-the-lines-*: `effects.magic` OPEN_BOOKSPELL at the book and `effects.teleport_effect` OPEN_BOOKMACHINE; success_message "You are drawn into the pages of the book." on edron-to-one. Existing rows with the same pair: r4_travel_oramond.json.

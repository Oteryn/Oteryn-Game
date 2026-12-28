# ga: pure content points (no Rust needed after the slices)
| File | Change | Source / note |
|---|---|---|
| towncryer.json, world-board.json | `changes` rows (SHAPES 1): oriental_trader, fury_gates, nightmare_isle/{three variants} | Crystal towncryer.lua:35-40: AnkrahmunNorth "In Ankrahmun's desert, a storm has revealed the entry to a nightmare that can't be sealed. Horrible creatures there spell instant death to all young adventurers who dare take a breath!"; DarashiaNorth starts "Near Darashia's coast, a storm" and DarashiaWest "Near Drefia's mountains, a storm" (rest the same); FuryGates "Hear ye! Hear ye! A fiery gate has opened, threatening a city! Guard the people frightened, their death would be a pity!" |
| world-board.json | rows spider_nest, tinder_box (Chyllfroest), nomads | texts not in Crystal; take from TibiaWiki/Fandom. A new row also needs the exact board lines in crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bankrob/returns.rs (~625-650) |
| raids catalogue.json (~l.1163, the_mutated_pumpkin) | `active:true`, `inactive_reasons:[]`, `save_interval` schedule 14400000 ms, window 31 Oct to 2 Nov | with it: test halloween_raids_keep_source_cells_and_require_anchored_schedule (catalogue/tests.rs:206) and tools/content-migration/{raid_catalogue,raid_catalogue_source}.py |
| raids catalogue.json, new record | a second Mad Mage source: `save_interval` 14400000 ms (P3), one Mad Mage, seven variants (one is drawn): (33339,31914,9) (33358,31914,9) (33348,31899,9) (33369,31873,9) (33360,31852,9) (33328,31860,9) (33335,31873,9); window 1 Jan to 31 Dec (RaidCalendarWindow::validate accepts it by reading; not run) | Crystal globalevents_their_master_voice_mad_mage.lua; today only the daily raid edron.madmage exists |
| world-callbacks of The Ice Islands | three ice cracks: 7185 to 7186 with the pick, reset 60000 ms, ambush (SHAPES 3) | Crystal register_actions.lua:721-752. (32399,31051,7): (32397,31048),(32399,31048). (32394,31062,7): (32388,31059),(32390,31062),(32389,31062),(32387,31064). (32393,31072,7): (32391,31071),(32390,31069),(32389,31069),(32388,31074),(32386,31073),(32387,31072). Quest steps: lane gb |
| world-callbacks of In Yalahar | the rats of register_actions.lua:889-935 as `ambush` | same shape |
| terrain-use.json | `gobble` texts (SHAPES 4) | their_masters_voice.lua |
| cake-actions.json | `isle_achievement`, `errand`, `news` (SHAPES 5 and 6) | Crystal a_piece_of_cake |
| content/creatures/horse-spawns.json | unused after P4, remove | second herd |
| NPC replies (Guide Luke for the steamship, Yawno and the Guides for Twisted Waters) | texts | NPC content, lane gb/gc |
| quest definitions/bindings: deeplings (loader.rs:315,497), oriental trader stages, overhunting, mutated pumpkin portal and reward room | stage and placement bindings | quest content |
| Giant Spider Wyda | nothing in Crystal or on N spawns her; her death reward ("Someone's Bored") cannot be reached without a spawn row | needs an owner-approved spawn source |

## Batch 1

| File | Change | Source / note |
|---|---|---|
| Demon Oak quest callbacks | Keep `demon-oak/enter` (progress 1..2, at_least 1). Add `demon-oak/enter-first`: same selector, progress -1..0 set 1, done -1..0 preserve, `effects.carried_inputs:[{item oteryn:item.tibia.i9388,count 1}]`, failure "You need finish the demons task!". Level refusal "LEAVE LITTLE FISH, YOU ARE NOT WORTH IT!"; no axe "Go talk with Odralk and get the Hallowed Axe to kill The Demon Oak.". Cuts: progress 1..2 | movements_entrance.lua:22-40; only AFTER the effects.rs patch |
| Demon Oak cuts | `cries` at (32716,32349,-7), nine lines of actions_demon_oak.lua:4-13, blow "-krrrrak-"; final cut "HOW IS THAT POSSIBLE?!? MY MASTER WILL CRUSH YOU!! AHRRGGG!" | l.122-124 |
| Demon Oak entrance | `cries` "I AWAITED YOU! COME HERE AND GET YOUR REWARD!"; `lure` every_ms 15000, seven lines | movements_entrance.lua:37; globalevents_demon_oak_voices.lua:6-14. Room min x is 32706 in Crystal, 32707 in ours |
| content/quests/questpc7-world-callbacks.json | `hidden-threats/cave-spider-1` and `-2`, `effects.encounter`: `"return_after_ms":300000,"return_position":{"x":33056,"y":32004,"floor":-11}` | movement-cave_spider_room.lua:16,57 |
| Dark Cathedral callbacks | Six stateless levers as `ape-city-lever-1` ([2772,2773], reset_after_ms 600000, "It doesn't move.") at (32645,32465),(32647,32483),(32619,32523),(32610,32523),(32583,32482),(32584,32465) floor -9. Gate as `ape-city-catacombs-amphora-gate` at (32615,32484,-9), unique 35021, app 1949, to (32615,32485,-10), six world_requirements 2773, teleport_effect 11, return_on_failure | dark_cathedral_teleports.lua:1-54. The unconditional entry in teleports-00000-00499.json must yield to it |
| content/quests/native-scene-callbacks.json | `outlaw-camp-power-switch` `effects.scene`: `"idle_turn": true` | actions_power_switch.lua:9-14 |
| content/encounters/bosses/death-achievements.json | `"listed":[{"creature":"oteryn:creature.bibby_bloodbath","achievements":["oteryn:achievement/bibby_s_bloodbath"]}]` | achievement 297 |
| variant-recipes.json (point 23) | In ONE commit: `git mv crates/gameplay/world-change/src/variant-recipes.json content/encounters/world-changes/variant-recipes.json` and recipes.rs:7 to `include_str!("../../../../content/encounters/world-changes/variant-recipes.json")` | Keep it byte-identical: its SHA-256 is stored in the day, a changed byte refuses the stored day until the reset |

Note on `native-scene-callbacks.json`: it is GENERATED and checked (`regenerate_content.py`, `native_scene_callbacks.py --check`). Set the flag in `tools/content-schema/quest-authoring/native_scene_callbacks.py` after `transfer["effects"]["scene"]["ground_move"] = {...}` as `transfer["effects"]["scene"]["idle_turn"] = True`, then run the script and commit both files together.

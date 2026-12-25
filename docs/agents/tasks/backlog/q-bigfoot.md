# BL-q-bigfoot · Bigfoot’s Burden

Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, under `data-global/scripts/quests/bigfoot_burden/`. Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` uses `data-otservbr-global`. All 29 scripts match byte for byte. Both are donor hypotheses. A claim or imported transition alone does not establish an interaction.

Under `content/quests/`, B = `world-callbacks/r4_bigfoot_burden.json`, W = `world-callbacks/gnome-dailies.json`, G = `world-callbacks/bigfoot-gnomebase.json`, P = `npc-callbacks/gnome-dailies.json`, K = `kill-counters/r4_native.json`. N = `content/dialogues/quest-rules/quest-batch3-a-bigfoot_burden.json`. For missing rows S points to the inventory in `tools/content-schema/quest-authoring/batch3_status/bigfoot_burden.json`, which does not execute the step.

| Crystal script | Behaviour | Ours | Evidence and remaining work |
|---|---|---|---|
| `actions_beer.lua:1-14` | Drink mushroom beer and clear NeedsBeer | partly | P:18 consumes beer when required and clears the flag. Needs unconditional drinking outside that state and player speech for “Gulp!”. |
| `actions_crystal.lua:1-32` | Repair five crystals with the reusable tool and restore each after 50–140 seconds | have | W:413 covers the 34 damaged crystals, tool, count and timed reset. |
| `actions_extractor.lua:1-25` | Extract seven sparks from ready crystalcrusher bodies | partly | P:53 checks the active mission, advances the corpse and adds one spark through seven. Needs distinct refusal on fresh body 16197. The corpse outcome also speaks the required feedback. |
| `actions_matchmaker.lua:1-24` | Match the requested crystal and consume its partner | have | W:2657 covers seven requested IDs and refusal on a mismatch. |
| `actions_mouthpiece.lua:1-13` | Loot mouthpiece from UID 9307 | missing | Needs a wall-clock inequality against the stored deadline and a configured deadline write. The donor compares for exact inequality with the current second. S:6093. |
| `actions_mushroom.lua:1-25` | Grow a random decaying spore on a mushroom | missing | Needs an action ID lock on the mushroom and random 2–4 minute unlock. S:2574. |
| `actions_music.lua:1-43` | Play seven stored notes, restart on mismatch and finish at stage 22 | partly | N:12130 starts the melody. Needs indexed comparison and wrong-note reset. Seven correct plus at least seven wrong branches per crystal exceed the eight rows allowed per selector in `crates/gameplay/quests/src/quest/world_callbacks.rs:1863`. |
| `actions_package.lua:1-8` | Unpack the lonely crystal | have | P:349 records the exchange. Fresh uses run through crates/gameplay/durability/src/durability/consume_transform.rs:44-60. |
| `actions_pig.lua:1-25` | Feed three truffles to the pig and transform them | partly | B:1745 binds the placed truffle, feeding cap and transform. Needs the Sniffer to produce more live targets and matching by their new form. |
| `actions_repair.lua:1-29` | Recall four damaged crystal golems with the bell | partly | P:125–348 captures four golems and returns one bell per use. Exact bell identity, cap refusal and carried-use effect delivery need adapter support. |
| `actions_rewards.lua:1-96` | Claim golden fruits and three warzone chests | partly | B:1704 consumes status 4 for golden fruits and writes 5. UIDs 3148–3150 still need boss flags, backpack slot and capacity checks, independent lottery draws, flag resets and achievement progress. |
| `actions_shooting.lua:1-34` | Fire five tiles north and count five hits or reset | missing | Needs relative transient dummy lookup, removal and shot effects. S:1292. |
| `actions_spores.lua:1-36` | Collect four matching spores in order or reset the collection | partly | B:1947 covers four correct and twelve wrong spore pairs with kit changes and count reset. Needs a fallback for non-spore targets and the mushroom producer. |
| `actions_stone.lua:1-22` | Sink a stone and sometimes grant a whetstone | missing | S:2654. Needs a guaranteed sink transform on both outcomes and a conditional grant plus status on 3 of 15 rolls. Reward chance excludes transforms and paired random outcomes require a carried tool. |
| `actions_warzone1_crystal.lua:1-59` | Charge the Deathstrike portal | missing | Needs a shared lock, ten waves of six random fungi, timed portal replacement, boss spawn and room reset. S:5395. |
| `creaturescripts_boss_room_kick.lua:1-18` | Cool down room occupants and eject after one minute | missing | Needs boss-death spectator selection, personal cooldowns and delayed room cleanup. S:5637. |
| `creaturescripts_bosses_warzone.lua:1-28` | Credit damaging players for three warzone bosses | missing | Needs ordered status advances, final door flag, independent chest flags and cumulative kills per participant. S:5597. |
| `creaturescripts_parasite.lua:1-70` | Break Gnomevil walls on parasite deaths | missing | Needs non-player master and location filters, staged shared wall changes, displacement, respawn and room timers. S:5435. |
| `creaturescripts_versperoth_kill.lua:1-40` | Open the Abyssador portal on Versperoth death | missing | Needs shared battle state, blood cleanup, timed portal forms, boss spawn and reset. S:5515. |
| `creaturescripts_wiggler_kill.lua:1-12` | Credit up to ten Wiggler kills during Exterminators | have | K:72 supplies the gated kill counter. Party routing is in `crates/gameplay/dispatch/src/gameplay_transport/grizzly_kills.rs:283-318`. |
| `movements_gnomebase_teleport.lua:1-123` | Connect towns, Gnomebase, training and hunting areas | partly | G:5 and G:67 already cover 18–19. B:146–1703 adds all 22 remaining routes, including twelve paid trips. Needs separate messages and effects for each failed predicate. |
| `movements_task_ear.lua:1-57` | Run the ear exam at stage 10 | partly | B:5 starts at 10 and applies the immediate first message and index increment. Needs seven more events at four-second intervals with position and index checks, then a Strange Slime and stage 11. |
| `movements_task_endurance.lua:1-48` | Enter, traverse and finish endurance | partly | B:52 and B:104 admit stage 17, route refusals and finish at 18. Needs the 7816 random pushback, south-facing step and gasp. Finish requires the entry stage to avoid rewriting unrelated progress. |
| `movements_task_shooting.lua:1-81` | Run three stage 13 shooting lanes | partly | B:1809 gates all three lanes at stage 13. Needs shared lane occupancy, recurring four-second random dummies and step-out cleanup. |
| `movements_task_truffles.lua:1-27` | Reveal truffles under a Mushroom Sniffer | missing | Needs species-filtered movement, action ID exclusion and weighted decaying ground transforms. S:2374. |
| `movements_task_x_ray.lua:1-51` | Apply a two-second skeleton disguise and advance at the end line | have | B:2623 applies the stage 8 disguise and blue effect on 19 tiles. B:3328 starts the four finishing tiles that advance to 10. |
| `movements_versperoth_spawn.lua:1-83` | Start Versperoth and alternate minion phases | missing | Needs a shared battle lock and saved health across despawns, random minion placement and timers. S:5475. |
| `movements_warzone_boss.lua:1-55` | Admit eligible players to unlocked warzone boss rooms | missing | Needs live room locks and dynamically created action IDs checked with boss cooldowns. S:5555. |
| `movements_warzone_teleport.lua:1-47` | Enter three warzones with rank, mission and access or payment | partly | W:5–412 checks rank 1440 and status, then selects permanent access or debits one mission crystal on each of three pads. Needs guard-specific refusals and source-tile failure effects. |

## Verification notes

The 77 new rows cover portions of 12 additional scripts. The audit finds 5 scripts covered, 12 partly covered and 12 missing. The older inventory includes held rows and is not a count of live callbacks.

All 119 distinct positions in the Bigfoot callbacks were checked against `content/world/placements/index.json` and its B3 regions. Stack ordinals exclude provisional objects as in `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bigfoot_dailies_fixtures.rs:39-40`. Crystal startup tables supply the endurance selectors (`teleport.lua:55-58`, `tile.lua:450-453`) and chest (`chest.lua:323-326`). No placement was changed.

Paid steps use an Oteryn receipt counter, `crystals-spent`, like the sled rides in `content/quests/world-callbacks/ice-islands-seals.json:14288-14313`. It starts at zero and never grants access. Free trips use read-only gates. The paired warzone rows share a selector, so they live together in W. The entry loader rejects a second owner of the same event (`crates/gameplay/quests/src/quest/world_callbacks.rs:1669-1678`).

The extractor age limit covers ten seconds before the body is ready plus 300 seconds in the ready form (`data/items/items.xml:34913-34918,34928-34932`). Commander Stone initializes the count at zero (`data-global/npc/commander_stone.lua:112-114`). The bell exchange follows `content/quests/npc-callbacks/m13-goblin-capture.json:91-137`. Neither the daily tasks nor the recruitment sequence are fully playable from start to finish.

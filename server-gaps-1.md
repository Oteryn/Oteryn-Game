content -> S2: server gaps from the quest audits, batch 1 (31 of 188 quests audited; the rest will come as later batches in the same format). The owner asked me to split the gaps and send you the server part; I do all the JSON.
Status: these are findings of read-only Codex audits on ed11e038 (wave 2). I have NOT verified each one, so check the code first and tell me which are wrong. Where our value differs from a source, look for a recorded reason before changing it. "Crystal" = 201189f8, data-global. Suggested order: A, B, C. When a new callback field or rule exists, send me its name and shape; I write the JSON rows.

A. The quest cannot be finished without it
1. Demon Oak: world_callbacks/phase.rs:26-40. First entry (writes, consumes the Holy Icon) and returning player cannot share one entrance selector (disjointness rule). Crystal movements_entrance.lua:22-40.
2. The Tainted Soul: quests/src/quest/reward_callbacks.rs:2429-2439 rejects creature targeting together with a temporary spawn; soul redemption needs both. Also item_craft.rs:424: first-craft feedback (Crystal actions_star_herb.lua:12-13).
3. Kissing a Pig: quest_state/authored_admission.rs:101 needs completed Banshees state, but quest-state.json marks it NOT_LOWERED_MULTI_TRACK, so the prerequisite is never met. Fandom needs the last seal.
4. War Against the Hive: shared_world_progress.rs:318-418 has only the shared objective. The player route needs distinct antennae, corpses, hatchlings, pores with reset, and monoliths (Fandom).
5. Blood Brothers: Julius's prepared dialogue (blood_brothers_quest.json:310) waits for the shared keyword adapter (Crystal julius.lua:119-518). world_callbacks/effects.rs:2568 forbids an encounter together with a 30-second reset (actions_lersatio_mirrors.lua:46-80).
6. The Beginning: npc_rules/equipped_storage.rs:23 has no armour slot, so a carried coat counts as worn (santiago.lua:145-155). Breaking a branch from the dead tree and delivering it to the cart, stage 6->7, is missing (zirella.lua:114-162).
7. Kilmaresh: mind travel (worn charged ring plus hallucinogen, random destination; three distinct shards, energy field, exit; Crystal 6-mind-travel.lua). Six tomb puzzles / grave / Golden Bijou for Saideh.
8. Between the Lines: Summon Familiar prerequisite and temporary spell lock (familiar_cast.rs:1391); damage as a percentage of current HP and paired book effects (world_callbacks/harm.rs:23, effects.rs:2102).
9. Skull of Ratha: completion_sets.rs:312 appends "/claimed", but npc-offers/explorer-society.json:998 needs the unsuffixed Bag1 storage (mortimer.lua:609).
10. Feral Trappers: task_board_quest_entries.rs:32-51 sees acceptance only; shop-credit exchanges must advance stages 3/5/7 and complete at 8.

B. Missing mechanic in a quest that otherwise works
11. Demon Oak: timed arena voices and combat cries (world_callbacks/wave.rs:6-22; globalevents_demon_oak_voices.lua:17-31, actions_demon_oak.lua:122-124).
12. Weekly tasks: thresholds task_board_full.rs:376-382 are 5/9/13/17 (Crystal); Fandom and docs/reference/tibia-manual/combat.md:128 say 4/8/12/16.
13. Sea of Light: item_exchange.rs:55,109 allows bank-backed payment only for Olrik; item_exchange.rs:131 has no map-mark effect (spectulus.lua:217).
14. Tibia Tales: five-minute removal of the Cave Spider; The Cursed Crystal: ointment + scream -> pillar transformation (actions_Ointment.lua:3-20).
15. Kissing a Pig: a basin that burns about two minutes; count three beverages, not only drunkenness.
16. Mage/Summoner outfit: Dark Cathedral six levers with timer and teleport (dark_cathedral_teleports.lua:1-54). Barbarian outfit: Ajax's early talk must restart the hour.
17. Demon's Lullaby: quest/carried_demand.rs:46-72 joins waking and asking in one use and pleases the infant automatically; Fandom has separate uses. Success/failure login messages missing (consume_transform/carried_demand.rs:356-374).
18. Warpath / Bibby Bloodbath: achievement 297 on credited death (encounters.rs:29), automatic exit after two minutes, World Board and crier announcement (world_event/board.rs:110). Spirit Grounds: the same announcement (board.rs:110, world_event.rs:868).
19. Outlaw Camp: the power switch cannot be reversed (quest_callbacks/execute.rs:922-924); daily reset and two-ring exception per Fandom.
20. Winterlight Solstice (Fandom only, no donor script): snowball building with the island-only snowman and 5-minute cooldown, 40-second torch cycle, guaranteed ingredients instead of hammer/bunny/carrot, Leaf Golem / Rush Wood branches, Warm Fire escort with cold and freezing. Lowest priority; positions may have no certain source.

C. Facts hard-coded in Rust that belong in JSON
21. Hunting for Tokens: npc_command/quest_dialogue.rs:385-401 topics.
22. Hive: hive_shared.rs:94-121 (keywords, six labels, index 2, count 8), hive_shared/scent.rs:10-26 (keywords, 50 Favour), shared_progress.rs:97,134; world-change/src/counter.rs:402,557 (ranges, weights, durations).
23. World changes: crates/gameplay/world-change/src/variant-recipes.json (Hive Outpost, Warpath) lies outside content/**; it belongs under content/encounters/world-changes/.
24. Spirit Grounds: rotating_passage.rs:8, owner.rs:302, daily.rs:194-195, daily_world_gates.rs:412 (key names and the Premium text).
25. Demon's Lullaby: npc_command/carried_demand.rs:38,59-74; quest/carried_demand.rs:117-118,145-147; quest_state/storage.rs:707,1092; consume_transform/carried_demand.rs:65,150,225,288,339-349,367-371; party_kill_xp.rs:482.

These come after your split (#4189), in your own PR. S1 has closed staging for merges until the full run on #4181 ends.

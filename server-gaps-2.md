# Server gaps, batch 2

Codex Cloud claims from the quest audits, not traced by a person. D, N, W and J are file shorthands of the report; the full report of a quest is `<quest>.rep`.

### the_postman_missions_quest SLICE
- `trade-00000-00323.json:1` holds Assistant discounts as evidence only. Fandom requires parcels 10 gp and letters 5 gp.  
- D:2546,3547 lack Crystal’s rabbit summons and Markwin’s first-greeting guards.  
- W:65 lacks destructive present opening from Crystal `actions_present.lua:3`.  

### spider_nest_mini_world_change SLICE
- `changes/variants.rs:43,103,152,194` hard-codes `spider_nest`, which belongs in `content/encounters/world-changes/layers.json`.
- `changes/variants.rs:230` hard-codes the death cap `3`, already defined in `content/encounters/world-changes/variant-rules.json:3`.
- `changes.rs:326–342` rolls portal and encounter independently. Both should follow one saved decision, consistent with `owner-catalogue.json:1475`.
- `board.rs:122` and `world_event.rs:869` omit Fandom’s two active-day announcements.


### barbarian_arena_quest SLICE
- `arena_match.rs:705` admits before Premium/prerequisite validation. Fandom requires both before entry.  
- `svargrond_arena.json:4` lacks executable Halvar payment, sealed-door and entry-teleport integration. Crystal `halvar.lua:76-107`, `movements_arena_enter.lua:9-39`.  
- `arena_match.rs:759,769` lacks the original chicken and physical trophy-tile behavior. Crystal `movements_arena_pit.lua:14-21`, `movements_arena_trophy.lua:9-32`.  

### chyllfroest_mini_world_change SLICE
- `world-change/src/seasonal.rs:8,13–16` hard-codes `tinder_box` and April 1–May 2 exclusive. These belong in seasonal event JSON.
- `quests/src/quest/world_callbacks/seasonal.rs:41–50` hard-codes entry Premium exemption, failure behavior and donor provenance. These belong in `native-facts/tinder-box-entry.json`.
- `durability/world_event/board.rs:50` and `durability/world_event.rs:838` lack Chyllfroest announcement handling required by Fandom’s spoiler.

### children_of_the_revolution_quest SLICE
- Missing temple and camp markers, `map_marks.rs:9–11` supports only Cross, Crystal `zalamon.lua:279,288–290`.
- Phantom Army acceptance held at stage 18, `admission_binding.rs:173`, Crystal `zalamon.lua:337–344` grants stage 19 and portal access.
- Four-player simultaneous activation and temporary stairs missing, Crystal `movements_click.lua:78–121`, `movements_stair.lua:15–31`.
- Timed waves and ten-minute evacuation to stage 20 missing, Crystal `movements_click.lua:14–43,113–126`.




### deeplings_worldchange SLICE
- `loader.rs:315,497` has no executable Deeplings completion/access binding. The recipe requires one full-route grant and replay protection.

### desert_dungeon_quest SLICE
- `party_transfer.rs:140` requires all five stations without Fandom’s optional Monk, basin discovery or switch-order mechanics.
- `execute.rs:2190` lacks the Paladin-only activation condition specified by Fandom.
- `bundle_chest.rs:453` delivers Crystal’s fixed 100 platinum instead of a Golden Bag containing 25 per vocation. Previously recorded in `QA-REWARD-CHESTS-1.md:51`.

### in_service_of_yalahar_quest SLICE
- `npc_rules/item_exchange.rs:56–66,109–131` excludes ordinary money exchanges, affecting D:7946–8284,9064,9542. Crystal and Fandom require trades, 400-gold cure and 500-gold reward.
- `npc_rules/evaluate.rs:528–548`, `item_exchange.rs:285–326` exclude D:628–670 map marks, blocking the assignment defined by `palimuth.lua:79–91`.
- `W/l6-tools.json:5` covers only UID 3073. Crystal `register_actions.lua:889–935` requires three additional repairs with timed transformations and rat spawns.
- D:822,2852,4994 lack corresponding door, diseased-trio, formula and West-door producers from Crystal’s M3–4 scripts.
- D:4696,4874,3297 lack Morik summon and ghost charging from `actions_morik_summon.lua`, `actions_charm.lua`, `actions_ghost.lua`.
- D:3595,3793 lack helmet-vortex, Quara kill and matrix-use progression from Crystal’s movement, kill and matrix scripts.
- `W/r4_boss_fights.json:259`, `W/r4_azerus_morik.json:5` lack verified level-80 entrance, arena teleports and two-minute death portal required by Fandom and Crystal.

### nightmare_isles_mini_world_change SLICE
- `native_kill_goals.rs:221` leaves completion false. The chosen recipe requires completion after the keepsake reward.

### no_rest_for_the_wicked_quest SLICE
- N:108 lacks world mist, repeat/self-use, ten ranks, 20-second agony, rank-five access and rank-ten achievement. Fandom confirms these, but the global threshold is unknown.
- N:148 lacks timed NW→NE→SE→SW crystal uses. Fandom provides the order, without an exact expiry.
- Definition record 75 lacks five-player troll feeding, imp collector and fishing challenges. Fandom requires 20 trolls, 25 imps and 25 spheres. The inactive ten-imp approximation is deliberate.
- `boss_encounter/court_warlock.rs:373` admits Arbaziloth without prior missions. Fandom requires the preceding journey.
- `nrwicked-arbaziloth.json:92` lacks two respawning demons and boss healing on their deaths, required by Crystal `arbaziloth_fight.lua:314–371`.
- `writer.rs:2872` grants the outfit immediately, following Crystal’s documented substitute. Fandom requires Lai’s final report.

### obsidian_knife_quest SLICE
- `npc_trade/obsidian_knife.rs:30-32,47,65-107`, `npc_trade.rs:1365`, `npc_trade_audit/obsidian_knife.rs:24-37` hard-code the 72,000,000 ms cooldown and 1+1→1 recipe quantities. These belong in `content/services/trade/exchanges.json`.
- `reward_callbacks/offer_topic.rs:66-67` hard-codes `forging friendship` and `deliver skirts`. These belong in `content/npcs/cyclops-services.json`.
- `npc_item_exchanges.rs:415-420` silently rejects missing ingredients and retains the offer. Crystal `uzgod.lua:71-73` supplies a refusal and resets the topic.
- `missions/quest-state.json:1` contains a loaded donor completion transition that Uzgod’s live exchange never dispatches. The trade receipt supplies the live cooldown.



### primal_ordeal_quest SLICE
- Missing mission execution for three charges with 10-minute limit and 20-hour retry, fire traversal, three Lesser Magma Crystals and ten shared resonance charges.
- Volcano access, protected gnome, three crystals, six End of Days, Magma Bubble finale and gated Menace teleport lack a continuous route.
- Fandom requires Gnominer outfit reporting, Gnomadness hazard selection and a one-time hazard-12 Primal Bag. Existing separate reward paths do not complete this sequence.

### spike_task SLICE
- Soul spawn grants completion before killing it; Fandom requires the kill.
- Full repeated daily journey and final purchase remain untested without manipulating persisted progress.

### troll_sabotage_quest SLICE
- Jerom’s quest-specific routing remains hard-coded as listed above.

### world_passages SLICE
- oramond.json:769,798 lacks Crystal `elevator.lua:9–42` platform movement and standing checks. Upward travel returns `NotPossible`.
- `quest_callbacks/execute.rs:3843,4009` uses the entered tile for departure effects and adds an arrival effect where `oramond_movements.lua:55–65` specifies departure only. The six green-ring routes also need the previous tile.
- `quest_callbacks.rs:4801–4814` adds a teleport flash on level refusal, absent from `wz789_entrance.lua:15–19`.

### yalaharian_outfits_quest SLICE
- `world_callbacks.rs:300–320` — the missing repairs also require timed disguises and randomized rat spawning.

### the_pits_of_inferno_quest SLICE
- MISSING** `item_use.rs:2275` pours blood without Goshnar’s transfer. Crystal `fluids.lua:156–171` requires teleportation.



### make_believe_quest SLICE
- `quest_callbacks/make_believe.rs:6,177–179` hard-codes the crate callback and colour effects 14/13/15. Belong in voyage/gong JSON.
- `encounter/cannon_window.rs:6–8` hard-codes 10/100/40s. `content/encounters/bosses/mimar.json:5–7` specifies 10/100/45s. The live battery bypasses that duration.
- `encounter/thalassara_access.rs:6–10,121` hard-codes three callback keys and eight pads. Belong in `thalassara-access.json`.
- `quest_callbacks/maior.rs:93,174–207` hard-codes healing and vocation buckets, credits lethal damage instead of highest contribution, and uses 16 seconds instead of Fandom’s 20. Belong in `maior-guardians.json`.
- `boss_difficulty.rs:22–24` hard-codes boss identities and difficulty caps 25/15/28. Belong in encounter JSON.
- `character_info.rs:574–583` explicitly excludes Lamp Breaker, Pit Fighter, Light Reaver, Djinn Dominator and Eclipse Bringer. Fandom documents their boss conditions.
- J:725–869 implements fixed hazards without the documented moving-guard and inactivity rules. Gong presentation at `make_believe.rs:142–190` is personal instead of room-wide.

### kingsday_mini_world_change SLICE
- `crates/gameplay/durability/src/durability/quest_state/writer.rs:1643–1659` refuses Kingsday’s personal NPC transition. Respectful attendance should award Loyal Subject once, per Fandom and the authored recipe.

### royal_bounacean_advisor_outfits_quest SLICE
- `quest_callbacks.rs:4174–4195` — overlapping Galthen and advisor forest selectors risk ambiguous dispatch. Crystal `actions_yselda_entrances.lua` specifies one crossing.

### bloody_tusks_quest SLICE
- missing ritual, lure, defence and boss mechanics described above.




### fire_fighter_outfits_quest SLICE
- `quests-00100-00199.json:1`, record 44, s4/s6 — guaranteed personal supply objectives lack executable bindings. Actual acquisition uses random Magma Bubble drops at `loot-00500-00999.json:1`, record 190.


### illuminator_outfits_quest SLICE
- Cosmetic USE grants do not advance the Illuminator quest track or complete it.

### horse_station_world_change SLICE
- `world_event.rs:367` reads legacy escape state at boot instead of the active creature cycle. Crystal startup suppresses stabled horses during escape.
- `world_change_journals.rs:274` rejects enabled taming programmes. Implement the authored personal encounter and guaranteed Sugar Oat transition.
- `item_use/mount_taming.rs:342–373` grants cosmetics without completing the personal quest. Bind the successful encounter to its phase-four transition.

### power_bolts_quest SLICE
- `content/quests/missions/completion-binding-plan.json:1` has no enabled stage bindings for this quest.

### poltergeist_outfits_quest SLICE
- `q115-feaster.json:1235` checks three kills but lacks Fandom’s two Death Tolls and labyrinth mechanics.
- `q115-feaster.json:541` lacks Fandom’s Greater Hex, Hunger Worm portal and Weak Spot damage transfer.

### royal_costume_outfits_quest SLICE
- `world_event.rs:102–104,197–208` and `world-event-sources.json:10` select Golden exclusively. Fandom and Crystal `outfit_memorial.lua:30–57` require Royal names too.

### the_cursed_crystal SLICE
- `reward_callbacks.rs:965–1038` requires consuming self-target wax. Fandom and Oteryn recipe notes specify reusable wax.
- `reward_callbacks.rs:995` lacks the rewardless two-item shatter action, stage 3 and five-second pillar transformation required by Crystal `actions_Ointment.lua:3–22`.
- Dialogue rules:68 have empty effects. Fandom requires Crystal Shard, one random pirate item and Wail of the Banshee.

### vampire_hunter_quest SLICE
- `npc_command/quest_dialogue.rs:537` hard-codes `oteryn:quest-reward/vampire-hunter-rank-` for refusal handling. Use the existing JSON `clear_topic_on_refusal` property.
- `content/achievements/achievements-00000-00499.json:1` defines Castlemania without an identified combined completion evaluator. Fandom requires both quests and additional collectibles.

### rift_runner_mount COMPLETE
- `quest_tool_use.rs:635–645` rejects repeat use without Crystal’s repeat-specific message. Fandom does not establish that message as mandatory. Reward protection works by inspection.

# Server gaps, batch 3

Codex Cloud claims from the quest audits, not traced by a person. D, N, W and J are file shorthands of the report; the full report of a quest is `<quest>.rep`.


### rottin_wood_and_the_married_men_quest SLICE
- `classic_talk.rs:528` lacks Fandom’s opening `quest` alias.
- `skinning.rs:272–321` lacks Fandom’s seven-success daily cap.
- NPC `:728` lacks Fandom’s 30-minute ribbon replacement.
- PostgreSQL execution remains blocked by compiler memory exhaustion.

### the_first_dragon_quest SLICE
- Missing split-room flames, repeated flower transformations, Warden respawns and boss relocation. Current encounter uses simplified waves.

### schrodingers_island_visit BROKEN
- content** `world_callbacks.rs:1649` — Fandom's personalized goblet 22868, counter placement, repeatable message and confetti lack an island callback.

### insectoid_outfits_quest SLICE
- `npc_command/hive_shared.rs:49,94–121` hard-codes stage 2, dialogue keywords, mission ordering and eight hatchlings. Move to NPC dialogue and shared-progress JSON.
- `hive_shared/scent.rs:10,22–25` hard-codes purchase keywords and 50 Favour. Use NPC JSON and `shared-world-progress.json:35`.
- `counters/shared_progress.rs:20,37,97,133–140`, `quest_state/writer.rs:2954–2955`, `world-change/src/counter.rs:70,402–411,557–570` hard-code Hive identity, stages, task groups, weights and durations. Move to Hive/world-change JSON.
- `shared_world_progress.rs:472` omits the shared mission's 1,500 XP documented by Fandom. Outside this quest's content ownership.

### ravenous_madness_quest SLICE
- ### GAPs and SERVER/JSON
- `crates/gameplay/dispatch/src/gameplay_transport/grizzly_kills.rs:308,585` lacks an ordinary counter condition excluding the killer standing in the doorway, as Fandom requires.

### brotherhood_outfits_quest SLICE
- `quest_callbacks/paid_projection.rs:7` and `quest_world_callback/paid_projection.rs:190` hard-code the Dread Lord scroll callback key. It belongs in `world-callbacks/m07-dreamer-levers.json`.
- `quests/src/quest/world_callbacks.rs:3265` hard-codes rank 4 in the binding digest. Use `native-facts/quest-state.json:7`.
- `cosmetic_item_use.rs:1349` publishes carried reward replies only for surveys. Brotherhood document replies and green effects need delivery per Crystal `actions_documents.lua`.

### fiend_slayer_outfits_quest SLICE
- `writer.rs:2879`, `quest_grants.rs:222,233,243,401` select Fiend Slayer for first-clear credit in Rust. The association belongs in `content/quests/native-death-bindings/no-rest-for-the-wicked.json`.
- The PostgreSQL proof requires a build environment with sufficient memory. Gameplay beyond the existing Slice remains unconfirmed.


### ornamented_shield_quest SLICE
- `bundle_chest.rs:327` allows corpse USE beneath field 2123 without clearing it. Fandom requires Destroy Field.
- `world_reward_claims.rs:981` restricts nested book text to UID 6195. UID 6062 needs Fandom’s Krendorak journal.

### roshamuul_quest SLICE
- `credited-kills.json:1129` lacks Frazzlemaw and Silencer contribution bindings.
- `roshamuul.json:508` omits pick mining, failed attempts, respawn and ten successful gravel collections per bucket.
- `roshamuul.json:788` lacks shrine desecration, spawn and ten-minute cooldown.
- `roshamuul.json:862` lacks chamber failure, four raid waves, cooldown and associated achievement.
- `q115-dream-warden.json:162` Mend lacks pond rewards, repetition and achievement.
- `q115-dream-warden.json:263` Waters lacks the complete lever, Shiversleep and reward-room sequence.

### the_ancient_tombs_quest SLICE
- `mechanic-tables/r4_ancient_tombs.json:220` uses 20-minute individual leases instead of Fandom’s approximately four-minute shared window.
- `npcs-00000-00499.json:1` lacks the Thalas poison tile and poison-dependent Cobra greeting/teleport from Crystal `cobra.lua:48–69`.
- `mechanic-tables/r4_ancient_tombs.json:307,513,576` expires Dipthrah switches and permits shared-count bypass of the personal sign sequence.
- `world-callbacks.json:431` lacks cycling purple-fire hazards for Mahrdis and Ashmunrah, including Fandom’s 300-damage entry.
- `l6-ancient-instruments.json:5–185` lacks Crystal’s wrong-order reset and 20 damage. The physical door connection remains unverified.
- `l6-tomb-rooms.json:167` lacks Rahemos’s carrot trial, 200-damage failure and temporary door from Crystal `actions_oasis_lever_door.lua:26–45`.
- `r4_ancient_tombs.json:421,537` shares Ashmunrah switches instead of requiring each player’s turn.
- `missions/quest-state.json:1` has no final completion transition. The disabled definition recipe, non-kill stages and reward intent lack an executable journey binding.

### the_gravedigger_of_drefia_quest SLICE
- W305, `world_callbacks/effects.rs:2185` rejects ordinary altar offerings with an item reward. Crystal `actions_brain.lua:3–11` requires both offerings and ground output. PostgreSQL confirmed rejection and the carried-input workaround.
- W60,876 S9636 lack Fandom’s five-minute exclusive rooms. N2186–2224 lacks Tomruk’s retrieval delay.
- N2485 records cape progress without the required disguise. W1348 lacks shrine retry failures. W401 lacks Crystal `actions_sacrifice.lua`’s chicken spawn.

### wrath_of_the_emperor_quest SLICE
- Children prerequisite cannot be earned through the complete Phantom Army route. `reward_callbacks.rs:1675,3219` filters its acceptance.
- M01 lacks complete stealth, prison escape and timed light/wall controls. `shared-reward-callbacks.json:11083` supplies only the disguise route.
- M03 lacks Keeper corpse-to-tail progression after `world-callbacks/r4_wrath_of_the_emperor.json:860`.
- M08 lacks verified level-80 door and palace lifts 3184/3185 before `chosen-reward-callbacks.json:3811`.
- M09 lacks the complete scale-gated teleport network and persistent dream progress. `wrath_sleeping_dragon.rs:100–126` uses ephemeral topics.
- M10 lacks demonstrated pillar summons, occupancy and banishment cooldown. `authored-world-callbacks.json:8371` implements an authored alternative.
- M12 wardrobe checks initial mission value zero without proving Izsh or chest collection. `shared-outfit-callbacks.json:75`.


### the_queen_of_the_banshees_quest SLICE
- `classic_talk.rs:501–503` defers final acceptance instead of checking eligibility, teleporting and granting access.

### citizen_of_issavi_outfits_quest SLICE
- `cosmetic_item_use.rs:1349` publishes feedback only for surveys. Both addon uses need Fandom’s success messages, replacing generic replies at `shared-reward-callbacks.json:2797,2846`.

### a_piece_of_cake SLICE
- `world_contributions.rs:200,448` hard-codes four baker keywords and 200. Move to `cake-bakers.json` and `cake-actions.json`.
- `raid_runner/cake.rs:27,132,193` hard-codes February 21, event, raid and Golem keys. Use `schedule.json`, `schedule-gates.json`, `cake-extraction.json`.
- `raid_live_world/cake.rs:104` hard-codes machine 8886. Use `cake-actions.json`.
- `cake_brutus.rs:36–50,138–155` and `reward_claim_mint/cake.rs:16–34` hard-code keywords, categories, annual claim keys and quantity one. Use `brutus-rewards.json`.
- `party_kill_xp.rs:482` hard-codes 50% XP and `cake_event.rs:88` the regeneration key. Use `quests/cake-event.json`.
- `definitions/quests-00200-00299.json:1` has disabled personal stages and rewards. Biff must set s1, then personal delivery, extraction, eating and reward callbacks must advance s3–s6.
- `durability/cake_event.rs:465` grants only I Did My Part. Crystal `movements_cake_base_isle.lua:11` and Fandom also require Cake Conqueror.
- `1166_cake_challenge.sql:26,126–140` uses immediate phase advancement and 90-second bites. Fandom specifies ten-minute checks and hunger-based eating. These require shared server changes.


### feaster_of_souls_quest SLICE
- `world_callbacks.rs:2044–2057` hard-codes Vengoth STEP/player, empty state and return behavior plus source URLs. These belong in `world-callbacks/q115-feaster.json`.  
- `world_callbacks/phase.rs:195–201` hard-codes record 41’s historical source digest. It belongs in `world-callbacks/feaster-phase-routes.json`.  
- `questpc7-world-callbacks.json:17899–18037` collapses extraction, early exploration and blister sampling. Fandom specifies separate extract, exploration and timed damage-triggered sampling.  
- `q115-feaster.json:576,732,831,930` supplies room timers but lacks the source retry cooldowns and Brain Head group-entry sequence.  
- `q115-feaster.json:5,140,265,1235,390` omits Fandom’s complete linked combat, colored vortices, Fear subroom, two-toll labyrinth, Greater Hex and Weak Spot mechanics.  

### falconer_outfits_quest SLICE
- `authored_bindings/task_board_use.rs:27–35` — only weekly acceptance is supported. Shop purchases need receipt-backed quest transitions and completion.

### hot_cuisine_quest SLICE
- `npc_rules/validate.rs:13–37` — Fandom’s returning greeting and under-level refusal text are absent. The dialogue validator restricts new source references.
- `npc_program.rs:496` — durable cooking uses PostgreSQL time. A deterministic full-season execution remains unproved.


### rascoohan_outfits_quest SLICE
- Ratmiral encounter:4521–4770 lacks the six-charge water protection described by Crystal `creaturescripts_blue_shield.lua:1–66`.

### the_order_of_the_lion_quest SLICE
- `world_callbacks.rs:1249,2664` cannot express Crystal’s level-250 outbound USE teleport with Fandom Premium eligibility.
- `npc_rules/tests.rs:961–1009` pins the active programme inventory. Registering the missing mission requires coordinated changes outside scope.
- `npc_command/hero_of_bounac.rs:62–75` and `world-callbacks.json:11585` lack Fandom’s timer reset, night-cycle enforcement and escort scene.
- `world-callbacks.json:11420–11492` lacks Fandom’s full squads and Lion-kill jail behaviour. No confirmed depot/trader consumer of the final door flag was found.

### twisted_waters_world_change BROKEN
- `conversion.rs:821`, `terrain.rs:1009` — deposits remove water. The native map has 499 placements per channel against 1,000 required. Preserve water after debit. Fandom spoiler and Crystal fishing rules.  
- content** `npcs-01000-01295.json:1`, `dialogues-00000-00499.json:1` — missing phase-sensitive Yawno and Guide replies. Fandom transcripts.  
- `conversion.rs:442` — no local Premium gate found. Fandom requires Premium.  
- `changes.rs:359` — no shared 1,000-catch exhaustion counter. Fandom requires fishing to stop and the lake to clean at save.  

### cave_explorer_outfits_quest SLICE
- The two hard-coded production facts listed above require owner-side extraction.

### cradle_of_monsters SLICE
- | 2. Apparatus | MISSING | GAP server — Q/S lack spark alignment, decharger, 40-charge failure and 15-minute trial. |
- | 4. Mutagens | MISSING | GAP server — Q/S lack beam levers, 11 matching colours, 10-minute limit and optional Mutagenius at 16. |
- | 6. Collectors | MISSING | GAP server — Q/S lack assistant drops, coloured containers, three counters to 50 and failure at 100. |
- | 8. Hazard Golem | MISSING | GAP server — Q/S lack three guardian parts, trapdoor, escort, levers and blade buttons. |
- | Doors and trial cooldowns | MISSING | GAP server — S fixes three access tracks at zero. Q’s ten doors and Fandom’s four-hour trials have no playable progression. |
- | Doctor Marrow | WRONG | GAP server — `encounters/cradle.json:34` uses Crystal’s 50% threshold versus Fandom’s approximately 60%. Explosion and drunkenness are absent from `creatures-00000-00499.json:1`. |
- | The Monster | WRONG | GAP server — `encounter_phases/cradle.rs:331–368` decrements shields without Fandom’s regeneration. Lesser Hexed is absent from `creatures-01500-01999.json:1`. |
- **SERVER/JSON** — GAP server — `world_callbacks/cradle.rs:5,36–48` fixes five additional actors, westward pad spacing and shared floor in Rust. These belong in `cradle-party.json`.
- `encounter_phases/cradle.rs:10,27,50,92,112,257–261` and `kill_reward.rs:40` fix five roles, four antennas, ten posts, terminal index, puddle cap and neighbour order. These belong in `encounters/cradle.json`.
- Q’s disabled s1–s11 recipe has no runtime consumer. `world_callbacks/cradle.rs:53–54` discards W:71–82 admission and cooldown operations. The separate boss cooldown owner remains active.

### krailos_quest SLICE
- | MISSING | GAP server — Q, Ghorza’s dry lake, six carafes of five elemental souls, reset, 30 quartz powders and Shaggy Ogre Bag. |
- | MISSING | GAP server — Q, opposing faction exclusion, progress reset and 20-hour repeat rules. |
- | MISSING | GAP server — Q, simultaneous seven-mission completion and The Call of the Wild achievement. |

### parchment_room_quest SLICE
- Move the fixed spawn count and SQL quest facts into content-driven configuration.

### behemoth_quest SLICE
- Static field 2123 is absent from the durable rune target lookup (`spell_periodic.rs:71`, `native_world_item_cast.rs:295`). Crystal `destroy_field_rune.lua:2,14–18` permits removal.  

### ancient_aucar_outfits_quest SLICE
- `character_info.rs:237–238,489` hard-codes Ahau ×1 without equipment. Fandom requires the worn set. Move qualification and text to quest/title JSON.
- `character_info.rs:333–334,462–478` hard-codes Proconsul and Ancient Aucar looks 1598/1597. These belong in title/cosmetic JSON.
- `account_achievement.rs:604–619,646–653` hard-codes Galthen s8 → Mitmah addon 2. Move the dependency into authored quest JSON.
- `quest_grants.rs:216,232,242` embeds the Ancient Aucar addon grant selection. Use the existing cosmetic grant JSON.
- `quests-00200-00299.json:1` declares Warrior of the Iks, but no award callback consumes that intent after both addons. Fandom achievement 541.

### bigfoot_s_burden_quest SLICE
- B:713 lacks Premium admission. `world_callbacks.rs:2579` rejects Premium on read-only portals. Fandom requires Premium for Alpha.
- Endurance uses random setbacks instead of Fandom’s 20 attempts and tenth-attempt gasp. `r4_script_bigfoot_2.json:1228`.
- R:362,728,1020 lack complete Fandom reward selection and repeat-achievement progression. Native death bindings:164 and D:1305–1668 lack Dungeon Cleaner and Gnomish Art of War awards.

### overhunting_world_change SLICE
- `dispatch/.../benevola.rs:103–134` hard-codes wolf/wolves, trap/hunger/mission, yes and 30 seconds. Move these to `content/npcs/benevola-handover.json`.
- `world-change/src/counter.rs:71,216,413–424,591–603` and `owner.rs:280` hard-code the change key, phases 1/2 and lanes 0/1. Bind through `credited-kills.json`.
- `special_movement.rs:171` effect 32, `quest_state/capture_pickup.rs:156` quantity 1/free, `counters/benevola.rs:179,195` one-wolf handover belong in the capture and handover JSON.
- `npc_command.rs:1187–1194` accepts the guide topic without answering (`Ok None`). Fandom supplies four phase-dependent replies.
- `completion-binding-plan.json:1` contains disabled s1–s4 bindings. The personal implementation bypasses those stages. Natural AI luring remains unproved.

### soil_guardian_outfits_quest SLICE
- `items/src/item_cosmetics.rs:492–494` hard-codes duplicate refusal text and donor-path matching. Move feedback into cosmetic JSON.

### the_scatterbrained_sorcerer_quest SLICE
- Magic Door routing is absent. Crystal `magic_door.lua:3–24` defines the expected teleport behavior.

### their_masters_voice SLICE
- `counters.rs:638` has no production caller. Enforce 25 personal clears before Mage participation, per Fandom.
- `counter.rs:354,471` lacks immediate departure/death restoration and player notices, per Fandom. WORLDCHG-Q:34 deliberately retains Crystal’s hour timer and 100-clear threshold.
- `quests-00200-00299.json:1` lacks native requirement and completion bindings, including the authored outfit award.

### devil_helmet_quest COMPLETE
- `gameplay_transport/composed_admission/objects/dropdown.rs:51` hard-codes sewer appearance `435`. It should consume `content/movement/special-tiles.json:101`, already used by the plate mechanic.


### dragon_slayer_outfits_quest SLICE
- `npc_command/reward_callbacks/offer_topic.rs:64–65` hard-codes `dragon slayer trial` and `dragon slayer report`. These belong in `content/quests/shared-reward-callbacks.json:2983,2924`.
- `quests/src/quest/reward_callbacks.rs:517–524` supports Drome points, titles and achievements but lacks a Bestiary kill-total predicate for the Fandom exchanges.


### the_colours_of_magic SLICE
- Seasonal drops, readable letter, reverse pairing selection, standings, points, repeat participation and remaining world bonuses are incomplete against Fandom’s walkthrough.

### bored_mini_world_change SLICE
- `occurrence.rs:117–150` — ordinary opening remains available without event-specific dialogue. Fandom requires bored responses.
- `writer.rs:1910–1930` — one exchange per reset prevents Fandom’s repeated hand-ins. The authored once-only approximation is recorded.
- `reward_callbacks/weighted_exchange.rs:57–58` — weighted rewards prohibit achievement grants. Fandom requires Torn Treasures on Teddy.
- `r4_crystal_world_events.json:23–29` — no fake-spider kill completion or Someone’s Bored grant. Crystal death script lines 3–9 specify credit.

### elementalist_outfits_quest SLICE
- Shared terrain and encounter constants above remain in Rust under the owner rule.

### dream_warden_outfits_quest SLICE
- Fandom lantern timing, nebuliser extraction and randomized dream outcomes lack equivalent active bindings.
- Fandom cistern levers, pendulum, Shiversleep chamber, timeout and chest are replaced by two step tiles.

### oriental_outfits_quest SLICE
- PostgreSQL journey verification remains outstanding after the Cloud disconnection.

### stampede_mini_world_change COMPLETE
- `durability/world_event.rs:867–876` lacks Stampede Towncryer activation. Add the Fandom announcement through `content/npcs/towncryer.json`. Nonblocking.


### the_isle_of_evil_quest SLICE
- `npc-callbacks/isle-of-evil.json:607` permits Mastermind before the other claims, matching Crystal but conflicting with Fandom’s lockout. No verified compatible correction.

### treasure_hunt_quest SLICE
- | Fire Bug → encrypted text | GAP server — MISSING, D/B s1, no playable transformation |
- | Doll ritual, four dice, teleport, pirate remains | GAP server — 4 MISSING, D/B s4–s5, no ritual, code validation, passage or first map piece |
- | Snake, clean deck, sleeping pirates, parrots | GAP server — 4 MISSING, D/B s6, no playable island trials |
- | Exit and permanent re-entry restriction | GAP server — MISSING, C:5–127, no exit-state binding |



### oriental_trader_mini_world_change SLICE
- `world_event.rs:867` omits Yasir’s Towncryer announcement, required by Crystal `towncryer.lua:38` and Fandom.
- `npc_trade.rs:991` lacks the quest’s Premium gate. Fandom lists Premium for the event, although the achievement itself is free.
- `completion-binding-plan.json:1` lacks stage and completion bindings. The native encounter grants the achievement independently of the authored quest.
- `bindings.rs:103` activates Yasir with the ship without Crystal’s 60-second spawn delay (`oriental_trader.lua:65`).

### kazordoon_ore_wagons SLICE
- `world/src/map/facts/quest_callbacks.rs:2989,3021` excludes house tiles. All ten Lost Cavern wagons occupy house 3671 and return `NothingToUse`. Provide authorized wagon interaction consistent with Crystal `ore_wagons.lua:38–66`.

### frosty_percht_sleighs COMPLETE
- `world_event.rs:106–109,156` hard-codes December 22, January 10 and January season attribution. Move calendar facts into `content/npcs/conditional-contacts.json`. Source — Fandom Winterlight Solstice.
- `reward_claim_mint/quest.rs:615–623`, `winterlight_sleighs.rs:12–15,65` bind Frosty to seasonal eligibility and infer predecessors from `_variant`/`_final`. Declare predecessor mounts and season requirements in `content/quests/npc-callbacks/frosty-sleighs.json`. Source — Fandom Sleigh Mounts.

### the_ultimate_challenges SLICE
- `protocol-oteryn/src/arena.rs:45–65` hard-codes 360 seconds, three fees and ten rooms. These belong in `content/encounters/arenas/svargrond.json`.
- `prize_chest.rs:10–25` hard-codes UID 6220 and five selectors. Read `content/quests/authoring/svargrond-arena-chests.json:5` instead.
- `pit_exit.rs:8–10` hard-codes west offset six and floor −7. Use `barbarian-arena.json:45–55`.
- `donor.rs:136–170`, `arena_match.rs:481,705,731`, `portal_step.rs:122`, `quest/log.rs:583–586` hard-code rank, category, claim, pit and journal thresholds already represented by arena JSON.
- `item_look.rs:758–762` hard-codes goblet description text. It belongs in `svargrond-access.json`.
- Halvar payment, entrance gating, surrender transformation, trophy tile and repeat fights lack the source-equivalent routes described above. Crystal `201189f8` and Fandom Svargrond Arena document them.


### hellgate_quest SLICE
- `quest_callbacks/execute.rs:1288–1311,2258` — occupied closure is refused instead of relocating creatures to `(32630,31699,-10)` as Crystal specifies.
- PostgreSQL execution remains unverified following container loss.


### dark_trails_quest SLICE
- `dark-trails.json:22` has no native twenty-repair writer or 120-second reset. Crystal `actions_the_ancient_sewers.lua:24–38`.
- `encounters-00000-00107.json:1` describes Ravager’s timed exit without an identified live lever encounter. Crystal requires four players, four jars and a five-minute exit.
- `r4_boss_fights.json:1100` requires five instead of Fandom’s four or five. Shargon’s growth and trap reactions also lack identified live bindings.


### revenant_outfits_quest SLICE
- `appearance_change/observation/house.rs:24–35` — appearance-enabled Malice entry refuses the instance snapshot. Boss instances need a valid appearance read. Full attempt failed after 234.19s.
- `quest_tool_use.rs:870–881` — carried outfit callbacks send text without Crystal’s Holy Area effect from `usable_outfit_items.lua:26–27,90`.

### the_hunt_for_the_sea_serpent SLICE
- `quest_callbacks/execute.rs:3737`, `map/facts/assembly.rs:308` — first descent changes item 470 ground speed from 95 to 0. Crystal `movements_teleports.lua:1–50` requires reusable passage. Preserve item-ground speed.
- `npc_rules/evaluate.rs:332,605` — missing fish rejects before the authored failure replies are delivered. Crystal `captain_haba.lua:114–136` supplies feedback.

### factions SLICE
- `npc/src/npc_talk.rs:1236` uses static greeting words. Crystal guards check learned greetings and allegiance. Fandom permits subsequent `hi`.


### rift_warrior_outfits_quest SLICE
- `npc_command/quest_dialogue.rs:656–667` hard-codes topic `3` and outfit IDs `845`, `846`. These belong in `content/quests/shared-reward-offers.json` as dialogue requirements.

### windward_survey SLICE
- Earlier Stag stage 6 and count 20 are hard-coded in `durability/stag_beaks.rs:39,57,88,93`. They belong in `content/npcs/stag-beaks.json`.

### travora_ticket COMPLETE
- `quest_state/travora.rs:15` hard-codes `oteryn:quest-reward/travora/`. Read the existing prefix from `content/quests/reward-dialogue.json:138`.
- `paid_travel.rs:360,394` hard-codes Tiberius’s `passage` keyword. It belongs in `content/services/travel/paid-route-rules.json`.

### nomads_mini_world_change COMPLETE
- `world_event/board.rs:110–130` omits the active Nomads message required by Fandom.
- `world_event.rs:867–877` omits the active Nomads Towncryer message required by Fandom.

### targuna_quest SLICE
- | Lizzie acceptance and temple marker | MISSING · GAP content/server · QS, `map_marks.rs:9` — save/yes does nothing, needs stage 2 and red-south marker per Crystal Lizzie |
- **SERVER/JSON** GAP server · `dispatch/.../boss_activity.rs:886` hard-codes `oteryn:boss.herald_of_fire`, belongs in `content/encounters/bosses/room-gates.json`; `durability/.../creature_source_items.rs:190–191` hard-codes both Targuna field event keys, belongs in `content/items/creature-source-items.json`.
- `quests/.../map_marks.rs:9` supports only Cross. QS NPC `requested_by` metadata has no production caller of `loader.rs:107`; listed missing transitions lack playable bindings.

### shellodon_mount SLICE
- content** `too-hot-finale.json:70` jumps directly to shield six. Fandom requires heat, protective layers, research tasks, upgrades and the first casket.
- content** `too-hot-finale.json:202` uses glyphs and parasites instead of Fandom’s Mental-Nexus, Fleeting Thoughts and Madness mechanics.

### the_mutated_pumpkin SLICE
- `apps/game-server/src/node/raid_scheduler.rs:157,225-241` excludes the inactive raid and lacks the Fandom server-open anchor.
- `quest-state.json:1` lacks participation, timed portal, reward-room exit and eviction bindings required by Fandom.
- `crates/gameplay/items/src/fishing.rs:441-454,516-530` lacks the participant-specific reward, cooldown and achievement settlement described in Crystal `skinning.lua:272-284`.


### the_roost_of_the_graveborn_quest SLICE
- | MISSING | GAP server — `quest_tool_use.rs:493–547` has no bound Draconia arrival interaction for item 51976. |
- | MISSING | GAP server — P s3 lacks Greenshore's five adventurers, avatar phases, crystals and Fatal Bug kill credit. |
- | MISSING | GAP server — P s5 lacks Eldritch Dragon Lord's prior-relic gate, PoI access items and lava/totem mechanics. |
- | MISSING | GAP server — P s6 lacks Ice Horror's cannon timing, blockades, vulnerability phases and kill credit. |
- | MISSING | GAP server — P s7 lacks Gravedigger's 10-second totems, 30-second waves and lethal 21st stack. |
- | MISSING | GAP server — `monster_combat_lane.rs:1964` has partial Bone Overlord support without quest admission, spirit mechanics, phylactery encounter completion or credit. |
- | MISSING | GAP server — P lacks the five encounter cooldowns of 20 hours and their reset-item bindings. |
- | MISSING | GAP server — Q lacks charged head 52874, inert head 52873 and the fortnightly Ancestral Charge and Favour of the Ancients. |


### the_dream_courts_quest_dream_scar SLICE
- `encounter_phases/timed.rs:30,338,366,436–437,671,778` hard-codes sleep effect 33, 1,000 ms cadence, looks 235/241 and effect 3. Belong in `content/encounters/bosses/timed-phases.json`.
- `boss_room.rs:856` resolves weekdays. Fandom requires the five-boss cycle advancing on every server save.
- `phase_controller/timed.rs:105` excludes previous curse holders until reset. Fandom describes reusable timed transfers.

### steamship_world_change SLICE
- `npc_command/world_contributions.rs:188,421` immediately debits `coal` and refuses surplus. Fandom describes confirmation and continued acceptance.
- `six-region-talk.json:966–980` lacks Guide Luke’s funding-status response documented by Fandom.
- `changes/contributions.rs:7` runs seven saved days. Fandom and `WORLDCHG-Q.md:383` specify one.

### shadows_of_yalahar_quest SLICE
- `crates/gameplay/quests/src/quest/isle_of_evil/dialogue.rs:161–165` hard-codes Scutty's `research notes` exclusion. The keyword belongs to `authored-bindings/shadows-of-yalahar.json:308`.
- missing quest-specific random charging, ritual failure handling, ingredient draws, timed repair requests and guardian respawn mechanics detailed above.

## From the JSON integration (agent claims, not traced by a person)
- Order of the Stag stops at stage 1: cathedral hole (stand item + pick, bounac_cathedral.lua:65-151). JSON is tried first; server only if no route exists.
- Dark Trails: seance teleport missing on reward callbacks (barnabas_dee.lua, step to 33467,32048,8). Pollen 21088->21090 for 10 min needs per-use reward + transform + reset.
- Kazordoon ticket sale (gewen.lua:67-88) needs a new registered NPC rule programme; Lost Cavern wagons are blocked by house tiles.
- Blood Brothers four-player crystals. Brotherhood nightmare-rank alternative, levers 3045/3046. Yalahar map marks, rat outfit, last-fight teleports. Sorcerer Magic Door toggle.
- Lion Trophy prerequisite. Dragon Slayer Bestiary check. Schrodinger goblet/confetti. Afflicted bag 12413 draw (random_items.lua).
- Hellgate occupant relocation. Sea Serpent second descent (ground speed 0) and missing-fish reply. Revenant fog portal 33627,31422,10 is solid; Malice entry refused.
- Halvar payment/surrender/repeat. Mutated Pumpkin raid and reward room. Nomads announcements. Factions greeting conditions. Outfit topics hard-coded in quest_dialogue.rs.

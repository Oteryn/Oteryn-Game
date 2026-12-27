# Server gaps, batch 4

Codex Cloud claims from the quest audits, not traced by a person. D, N, W and J are file shorthands of the report; the full report of a quest is `<quest>.rep`.

### adventurers_guild SLICE
- `lost_palace_raider.rs:5–6,16–19,31` hard-codes both transition keys, thresholds 1 and 3, and achievement event identity. Belongs in `native-facts/transition-writer.json`.
- `quest_state/storage.rs:942` hard-codes the hoard callback key already defined in `native-facts/transition-writer.json:16`.
- `quest_callbacks/committed_copy.rs:34` hard-codes the reward sentence. Belongs in `hoard-treasures.json`.

### waterfall_quest SLICE
- `paced_movement.rs:1208–1228`, `floor.rs:492`. The eastward floor change encounters the blocked cliff before its callback can teleport the player. Crystal `movements_waterfall.lua:16–18` and Fandom require the jump into the upper pool.

### swamp_fever_world_change SLICE
- Bag inspection works, but no quest completion or Crystal random-bag USE is bound. Crystal `random_items.lua:2–32,196–218`; Oteryn deliberately selected inspection.

### tutorial SLICE
- `classic-quest-branches.json:794–812` contains Menesto replies without a selectable quest adapter or exchange effects. Crystal `menesto.lua:57–89` and Fandom establish the sequence.

## Gaps found while fixing the JSON part (traced by the content lane against Crystal 201189f8)

### the_ice_islands
- Husky fines (`iskan.lua:55-56,103-111`, `sven.lua:54-55,118-122`), chakoya spawns (`register_actions.lua:721-752`), greetings by quest state, the 5-minute wait between tool uses.
### targuna
- Red map mark (`map_marks.rs:9`), counted NPC replies, the 13 sandcastles (`movements_sandcastles.lua`), Adrian's deposit, red-floor plates, Herald portal (`boss_activity.rs:886`, `creature_source_items.rs:190-191`).
### dark_trails
- Repair speech, seance teleport, pollen 21088 -> 21090, Ravager and Shargon.
### the_order_of_the_lion
- Ledger (`action_evrard_quest.lua:6-17`, `hero_of_bounac.rs:62-75`), squads and jail, guard "pass" / "out" teleport (`bounac_guard.lua`).
### the_order_of_the_stag
- `stag_beaks.rs:39,57,88,93`, `court_warlock.rs:170-263`. The crypt room (32399-32404, 32466-32471, 5) is missing in our world, so stage 1 -> 2 cannot be played (`bounac_cathedral.lua:65-151`); the map part is ours, tell us if you need it first.
### the_dream_courts
- `boss_room.rs:856`, `reward_callbacks.rs:1830`, `timed.rs:104-119`.
### steamship
- `world_contributions.rs:188`, `contributions.rs:7`.
### the_scatterbrained_sorcerer / rascoohan / parchment_room
- `magic_door.lua:3-24`; blue shield (`creaturescripts_blue_shield.lua:1-66`, `r4_boss_fights.json:4521-4770`); Premium on `bundle_chest.rs:207`.
### shadows_of_yalahar / adventurers_guild
- Missions 5-13 mechanics; hunt start and palace cracks.
### kissing_a_pig
- A question row that only changes the topic cannot require an actor condition (`reward_callbacks.rs:1138-1163`), so a sober player hears Tim's questions and is refused only at the kiss.

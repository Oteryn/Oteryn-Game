# Lane f, second packet: slices 7 to 10

Tip ed3d7ad875d168b64af0f328bb34a87cb78561ee on parent 196f1c50. Nothing was compiled, linted or tested; no PostgreSQL was started. fmt.sh and git diff --check are clean.

| Slice | Commit | Content |
|---|---|---|
| 7 | 7bf6960d2c46576a2015abc5365be15e88e0cb6c | `live_target`: a tool use is chosen by what the map object shows now (pig, spores), with a refusal use |
| 8 | 37b2e9617ef50b2e27607e8db275f5670cc8acb0 | `callback_gate` (fight or World time), `callback_permit` (area tool, step reward), `outfit` in `step_hazard` |
| 9 | b9396603bf312deef99396f84f011438ecec584b | `entry_cooldown`: the lever writes the boss cooldown for the whole party |
| 10 | ed3d7ad875d168b64af0f328bb34a87cb78561ee | fragrance: repeatable carried use that takes one item and writes the present second; migration 5321 |

## Addition (a), fragrance
- Rule: Q/reward_callbacks/clock_refresh.rs, used in both repeatable clauses of Q/reward_callbacks.rs. Only the exact shape passes: one of the used item, one `any -> set_now` stamp, nothing else.
- The SQL proof refused the row too, so apps/game-server/migrations/5321_quest_carried_clock_refresh.sql patches `game_quest_carried_repeatable_complete` (anchors of 3346 and 4101 must each occur once, else it raises).
- Content row (not mine): the JSON in q-library.md:110-123 plus `key` (oteryn:quest-reward/...), `quest` oteryn:quest.the_secret_library_quest, an `npc` of the form oteryn:npc.x, empty keywords, topics 0, and `give`, `outfit`, `achievement` null; the track must be writable. It belongs in an embedded npc-callbacks file such as q115-secret-library.json; a new file there needs an include_str line in reward_callbacks.rs. An authored binding cannot hold it (carried_use there refuses state_ops and empty storage).

## Addition (b), ledger keys
Table `game_character_boss_cooldowns`, column `boss_key`, 72,000 s each:
oteryn:boss.ghulosh, oteryn:boss.gorzindel, oteryn:boss.lokathmor, oteryn:boss.mazzinor, oteryn:boss.grand_master_oberon.
These equal the keys in gaps2 r4_script_library.json. Written at the lever, not at the kill, as the donor does (boss_lever.lua:266-272), through the paid entry that other levers use. This differs from "existing kill cooldown ledger" only in the moment; the table is the same. The finale lever is not charged.
New content file: S/q/f/json/content/quests/mechanic-tables/r4_secret_library_cooldowns.json.

## Rows the content lane must write
Bigfoot:
- Pig: replace oteryn:quest-callback/bigfoot-burden/pig by a row with an empty selector (target_magic 35, transform 15701, reset_after_ms, reset_to 15829, tool_refusal) and `live_target` shows [15830].
- Spores: the 16 rows spores-1581x-1570x with target_definition never match. Use 4 rows (15817/15705, 15818/15706, 15819/15707, 15820/15708 to 15821; empty selector, target_magic 9, `live_target` shows the spore) and 2 rest rows without `shows`: 15817 reusable, and 15818 with alternatives 15819 and 15820, replacement 15817, spore_count 0..3 set 0, target_magic 3, "You have gathered the wrong spores. You ruined your collection."
- Grindstone 15825 at 32849,31890 / 32873,31908 / 32892,31917 z13: two rows each with effects.chance_band {1,12,15} (transform 15824, "You had no luck this time.") and {13,15,15} (15824, item_reward 15826, grindstone_status 0 to 1), effect 16, mission_grindstone_hunt 1. Not verified: whether item_reward pays again when the mission repeats (conditional grants are lane e's).
- Mushroom 15704: use_start, roll and lock rows.
Library:
- Desk: 28488 as a real item in custody; USE row at 32743,32689,-10 base 27881 ordinal 1, item_on_target 28488 selected and consumed; `callback_gate` fight library_desk; script lines "THE DARK KNOWLEDGE PILLS THE BOOK WITH RAW POWER. READY TO BE UNLEASHED!" and "THE DISCHARGE OF THE BOOK BREAKS LOKATHMORS STANCE!". Until that gate row exists the bare desk use stays.
- Vortex: `step_hazard` appearance 28673 on the Mazzinor room tiles, outfit {1065, 30000 ms, effect 12}; step script "The remains deporalize you temporaly." and Remove; the death script places 28673 for 60 s.
- Chalk: 28468 on 27836 at 33201,31763,-1, replacement 2873, to 33356,31309,-4, text "Once more you mix the chalk with a drop of your blood and a bit of water and renew the symbol on the floor...", and `callback_gate` world_time {from 1080, to 360}, "You can only use this entrance during the night."
- Bone fiddle: `callback_permit` area_tool; rows with item_on_target 28493 reusable and selected, direct_use_area 32807,32762 to 32809,32768,-10; 2 to 3 "*There was once a maiden fair, with dark eyes and silken hair. Far away from home she died. No grave, no wake, no mourning.*", 4 to 5 "You are playing the Peacock Ballad and the portal opens.", from 5 preserve "You are playing the bone fiddle."
- Ancient map: `callback_permit` step_reward; StepIn rows at 32881 and 32882,32820,-11, item_reward 28908, questline 5 to 6, "You have discovered an old writing desk that contains an ancient map."
- Raxias timer: donor text says ten minutes, its code 6,000,000 ms; suggested 600,000 ms.

## Tests (all unrun)
- Unit: *_tests.rs of live_targets, callback_gates, callback_permits, entry_cooldowns (both crates), clock_refresh.
- PostgreSQL q115_secret_library.rs: Lokathmor's lever writes one row of about 20 h; Mazzinor's lever refuses a waiting player with the donor's words and leaves the player in place. Needs the new JSON file.
- PostgreSQL carried_clock_refresh.rs: use, repeated command spends nothing, second use restarts the clock, two receipts. Red until the fragrance row exists.
- PostgreSQL live_target_tools.rs: red until the pig and spore rows exist. From the earlier packet, plain_quest_uses.rs also waits for Bigfoot rows.
- Not covered: a party of several members being charged or refused (the PostgreSQL cases use one player); lost reply of a Library lever (the shared entry path reconciles by receipt; I did not test it for these levers).

## Riskiest places
1. Migration 5321 rewrites a deferred payment proof by text anchors.
2. court_warlock.rs: Library levers now take the paid entry. Existing journeys that use them twice (questpc8 fixtures, quest_server_journeys) may now meet the cooldown. A crash after payment and before the room opens keeps the cooldown (BOSS-RAID 6.4).
3. live_targets.rs selection: a spore kit used on a creature, the ground or a carried item is not punished.

## Requests and registries
- Lane e: a held-lock check in scripts for the turtle, if `not: true` on `unlocked` does not already do it.
- No registry was edited. Check whether migration lists and the worker, fifo and logging counters need regenerating; I found no list that names migrations by file. Migrations 5322 to 5324 stay free.

## Not done
Gorzindel reservation (the controller owns one portal), distinct-food memory of the sacrifice, hawser claim test, death contributors and achievements outside the room, Spectulation achievement, Oberon HOLYAREA, harm_ward slot precision, Brokul step joint dispatch, fiddle feedback outside its area, telescopes (the donor has no night rule), rod duration and Bigfoot conditional grants (lane e). Dream Courts leftovers: strange bucket and slime barrier, sun fruit, talisman and compass, 2 s open door forms, far rod use, mine-miss POFF, Dream Scar weekday gate; stagger's south facing.

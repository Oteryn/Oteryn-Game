# Content that the slices of lane gb make possible

Donor: Crystal 201189f8, folder data-global. Positions are donor x,y,z; content uses `floor` = -z. Script rows go into `content/quests/mechanic-tables/`, reward rows into `content/quests/npc-callbacks/`. None of it was loaded.

## Remove or change with these slices
- `mechanic-tables/r4_script_bigfoot_2.json`: scripts repair-1 to repair-4 repeat the reply and the effect of their rows, which the server now shows itself: remove the four. Script beer: remove the `message` step, keep `say` "Gulp!".
- `world-callbacks/royal-bounacean-advisor.json`: remove `forest-entry` and `forest-return`. They are the same crossings as `galthen-forest-entry` / `-return` in `world-callbacks.json` (actions_yselda_entrances.lua).

## Phantom Army (children of the revolution, opens wrath of the emperor)
- OWNER DECISION first: the old rows are held on purpose until the arena exists. Release the accept row only together with the arena script below.
- Accept (npc/zalamon.lua:337-344): copy the row `oteryn:quest-reward/l2-zalamon-phantom-accept` of `m39-stories.json` under a NEW key, for example `oteryn:quest-reward/r4-zalamon-phantom-accept`. The hold in `native-facts/reward-callbacks.json` names the old key only. Keep the old row and the hold: a test asks for them. Take the donor's three text lines. The report row (stage 20 -> 21) is live already.
- This adds a transition to the definition: the published pin and its predecessors must follow, or unfinished saves are refused.
- Arena script (movements_click.lua): `on.step` with the positions 33258,31080,8 / 33266,31084,8 / 33259,31089,8 / 33263,31093,8. Require: `track` questline = 19, `unlocked`, and four `players` checks, each with an area of one tile and `at_least` 1. Steps: at 0 `lock` 600000 ms (shared), `say` "The army is complete again. You hear a hatch opening elsewhere, followed by a grinding sound." at 33261,31081,8, `transform` 1897 -> 1977 at 33265,31116,8; at 30000 the way back; at 30000 to 570000, every 30000, `spawn` of 20 (eternal guardian three times, then lizard chosen, again) with positions in 33252-33288, 31105-31134, 7; at 600000 `credit` with `area` (33242-33294, 31099-31139, 7) for the row 19 -> 20, then `move` of the area to 33353,31410,8 with effect 11, then `remove_creatures`.
- The plate says "A clicking sound tatters the silence." while fewer than four stand there: a second `step` script.

## Queen of the Banshees (the_queen_of_the_banshees.lua:62-70,137-150)
- Reward row, topic 8, keyword "yes": LastSeal, LastSealDoor, BansheeDoor = 1, next_topic 0, reply "So be it! Hmmmmmm...", failure_topic 0, failure_reply "You have spilled too much blood recently and the dead are hungry for your soul. Perhaps return when you regained you inner balance.". A row for "kiss" at topic 7 leads to topic 8.
- Script `on.reward` of it: require `zone_locked` with `not`, then `move` to 32202,31812,8 with effect 11.

## Postman: Markwin (markwin.lua:52-80)
- Greeting row, storage 0 -> 1, nine guards in `greeting_encounter` around 32418,32147,15, text "No! The hornless have reached my city! BODYGUARDS TO ME!". Storage 1 -> 2 "Well ... you defeated my guards! ...", then "Oh its you again. ...".

## Carried items (slice 2)
- Brotherhood and nightmare documents (dreamers_challenge_quest/actions_documents.lua): `reply` "You have received the ... outfit!" / "... addon!", `magic_effects` green, `failure_reply` "You have already obtained this outfit!" / "... addon!". The same for both Issavi addon items.
- Rift runner: `failure_reply` "No matter how often you try, you cannot decipher anything."
- `content/services/trade/exchanges.json`: `missing` = "You don't have these items." (uzgod.lua:71-73; also al_dee, seymour).

## Cobra (cobra.lua:48-69)
- Greeting row for hi/hello with `requires_actor_conditions: ["poison"]`, Thalas treasure 1 -> 2; script `on.reward`: message "Venture the path of decay!", `move` to 33396,32836,14 with effect 11. Other greeting: "Begone! Hissssss! You bear not the mark of the cobra!". A second row for stage 2 and more may meet a validator (same keywords): try it.

## Kissing a pig: Tim's question rows get `requires_actor_conditions: ["drunk"]` (the name that his kiss row uses now)

## Tools and altars
- Gravedigger brain heater (actions_brain.lua:3-11): in `gravedigger-brain-heater` replace `carried_inputs` by `offerings` i9659 at 33020,32332,10 and 33025,32332,10, `item_reward` i19078.
- Goshnar's tombstone (fluids.lua:156-171): `tool` i2874, `fluid` = the content number of blood, `targets` the tombstone. First step for "nobody on the south tile": the user to 32791,32332,10. Second for "a player there": `move` with that area. `say` "Muahahahaha..".
- Cursed Crystal (actions_Ointment.lua:3-22): reward row `carried_item` i21506, `carried_target` i10420, `take` one of each, `give` null, oneeyedjoe 2 -> 3 (minimum and maximum 2, set 3, no at_least), questline at least 3, `reply` "You unpetrify a banshee's scream near the evil crystal, your ears protected by wax. Thus the baleful artefact is destroyed.". Script `on.reward`: require `inside` (4 tiles around the pillar), `transform` 10797 -> 10870 with effect 3 (poff), after 5000 ms back.
- Desert dungeon, lion, krailos, bigfoot Alpha: `{"check": {"vocation": {"any_of": ["paladin", "royal_paladin"]}}}` and `{"check": {"premium": {}}}` where a script guards the callback.

## Targuna: Adrian (adrian.lua:64-90)
- Two quest callbacks that write `.../targuna/secondary_tasks/deposit_gold` and `.../withdraw_gold` 1 -> 2, and two scripts `on.banked` (`raised`, `lowered`) that `credit` them.
- Counted replies: `reply_count` and `reply_remaining` on the offers.

## Sven (sven.lua:118-122)
- 1500 gold for each husky: one row for each value of the counter (1 to 10, for example), fee 1500 x value, counter back to 0.

# Batch 1
Nothing here was loaded or run. Rows that change a quest definition say so.
- 3: The Queen's kiss row of `the_queen_of_the_banshees_quest`: `"completes": true`. It changes the published definition of that quest: list its hash.
- 5: Turn the 57 rules of content/dialogues/quest-batches/quests-5/blood_brothers_quest.json into rules of the programme quest-batch3-qn3-blood_brothers.json, in the donor's order (julius.lua:119-518), with `exclude_keywords` for `unless`. The keyword nodes at julius.lua:530-620 come first ("map" and "diary" give 7500 and 1000 experience). An NPC may name at most 9 items that he takes or asks for. "aaah" at topic 4 takes i8194 and sets Mission01 to 4. The rows that exist for topics 28 to 33 stay in shared-reward-offers.json and questpc7-programmes.json. The tracks of the programme change: list its hash.
- 6: beginning.json, `confirm-coat-3` and `confirm-coat-4`: add the guard `equipped` `armor` i3562; after them a rule for a coat that is carried and not worn (santiago.lua:145-159). Vulturenose's programme quest-batch3-b-the_shattered_isles_quest.json is not in npc-programmes/r4_source.json: list it after a check of its other NPC rules. Zirella 6 -> 7: scripts for the branch and the cart (zirella.lua:108-162), no donor script to copy.
- 9: offer in npc-offers/explorer-society.json and callbacks `explorer-society/{angus,mortimer}/ratha-hand-in`: `requires` `oteryn:quest-progress/quest/u7_6/explorer_society/skull_of_ratha/bag1/claimed` 1 to 1; storage `bag1` 0 -> 2.
- 10: after the patch: the stages s3 to s8 of Feral Trappers and Falconer, purchases at 3, 5 and 7, kills between. apps/game-server/src/qualification/client_phases/quest_sweep.rs:2432 accepts only the programme "weekly".
- 13: replace the rules `shoddy_beggar/scientist`, `give-plans` and `missing-payment` by an offer (topic 0 -> 11) and a reward row (topic 11, "yes", `fee {gold 1, include_bank}`, gives i9696, Questline and Mission1 1 -> 2; shoddy_beggar.lua:84-97). `open-mines` becomes a reward row with `map_mark` Cross "Lost Mines" at 33103,31811,7 (spectulus.lua:217).
- 15: two quest scripts, the binding row stays as it is (no new hash). Script on `tool` i5467, targets 2114, area 32594,31930,5: `transform` 2114 -> 2113, second step `after_ms` 120000 back. Script on the callback `oteryn:quest-callback/kissing-a-pig/ghost-beard-burn`: `require` `object` 2113 at 32594,31930,5. The selector of the row reads the placed object, so it still matches the lit basin (read in code, not run). The two minutes come from the gap list, not from the donor.

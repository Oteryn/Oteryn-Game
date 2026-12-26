# BL-q-bigfoot · Bigfoot’s Burden

Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, under `data-global/scripts/quests/bigfoot_burden/`. Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` uses `data-otservbr-global`. All 29 scripts match byte for byte. Both are donor hypotheses. A claim or imported transition alone does not establish an interaction.

Under `content/quests/`, B = `world-callbacks/r4_bigfoot_burden.json`, W = `world-callbacks/gnome-dailies.json`, G = `world-callbacks/bigfoot-gnomebase.json`, P = `npc-callbacks/gnome-dailies.json`, K = `kill-counters/r4_native.json`. N = `content/dialogues/quest-rules/quest-batch3-a-bigfoot_burden.json`. For missing rows S points to the inventory in `tools/content-schema/quest-authoring/batch3_status/bigfoot_burden.json`, which does not execute the step.

BL-qleft2 against 15e604c05. D = `native-death-bindings/r4_bigfoot_burden.json` (three new binary flags, six transitions, requires published save compatibility review). T = `mechanic-tables/r4_bigfoot_truffles.json`, merge only with S2 creature_steps.rs:44–123. PZ = 3583e2d23 `world-callbacks/r4_bigfoot_recruit.json`. Z = 0a8c93911 `crates/gameplay/quests/src/quest/world_callbacks/boss_room_fights.json`. Staged includes test fixtures (boss_room_tests.rs:371), pending production integration. Depths below use positive z. Track suffixes use `oteryn:quest-progress/quest/u9_60/bigfoots_burden/`.

| Crystal script | Behaviour | Ours | Evidence and remaining work |
|---|---|---|---|
| `actions_beer.lua:1-14` | Drink mushroom beer and clear NeedsBeer | written, waits for quest_script (S2:6) · needs Rust: beer outside needs_beer=1 | P:18 takes 15794 and clears the flag. The reward script delivers the refresh message and player speech after that use commits. |
| `actions_crystal.lua:1-32` | Repair five crystals with the reusable tool and restore each after 50–140 seconds | have | W:413 covers the 34 damaged crystals, tool, count and timed reset. |
| `actions_extractor.lua:1-25` | Extract seven sparks from ready crystalcrusher bodies | needs Rust: fresh corpse refusal | P:53 checks the active mission, advances the corpse and adds one spark through seven. Needs distinct refusal on fresh body 16197. The corpse outcome also speaks the required feedback. Use 15696 on 16197 without changing extracted_count. |
| `actions_matchmaker.lua:1-24` | Match the requested crystal and consume its partner | have | W:2657 covers seven requested IDs and refusal on a mismatch. |
| `actions_mouthpiece.lua:1-13` | Loot mouthpiece from UID 9307 | needs Rust: exact clock inequality and deadline write | Needs a wall-clock inequality against the stored deadline and a configured deadline write. The donor compares for exact inequality with the current second. S:6093. UID 9307 at 33502,32545,7 (startup/tables/chest.lua:3252–3255) gives 20057 against Mouthpiece. |
| `actions_mushroom.lua:1-25` | Grow a random decaying spore on a mushroom | written, waits for quest_script (S2:785,1856) · needs Rust: action IDs and placement receipt | Using 15704 places one of 15705–15708 for five seconds. A separate three-way draw locks that tile for 2, 3 or 4 minutes. |
| `actions_music.lua:1-43` | Play seven stored notes, restart on mismatch and finish at stage 22 | written, waits for quest_script (S2:113,1255,1896 and C:263) | N:12130 and PZ:2863–4709 supply the melody and correct notes. A miss across all seven branches of the used crystal resets melody_status at stage 21 and plays red sound. Correct notes 1–6 add player fireworks. |
| `actions_package.lua:1-8` | Unpack the lonely crystal | have | P:349 records the exchange. Fresh uses run through crates/gameplay/durability/src/durability/consume_transform.rs:44-60. |
| `actions_pig.lua:1-25` | Feed three truffles to the pig and transform them | written, waits for quest_script (S2:36 and C:315) · needs Rust: live transform and credit consistency | B:1745 still owns the fixed truffle. The tool fallback on live 15830 checks mission and count, credits mushroom_count, transforms to 15701 and emits effect 35. Requires T or another source of live truffles. |
| `actions_repair.lua:1-29` | Recall four damaged crystal golems with the bell | written, waits for quest_script (S2:1051) · needs Rust: selected bell identity and cap refusal | P:125–348 captures the golem and replaces the bell. Each successful carried use now delivers the status text and energy hit. |
| `actions_rewards.lua:1-96` | Claim golden fruits and three warzone chests | needs Rust: capacity, grants and achievements | B:1704 handles fruits. D:5–24 defines warzone1_reward through warzone3_reward. The server must check backpack slots and weight, grant the drawn prizes, clear the corresponding flag and credit achievements at 33016,31872 / 33024,31884 / 33028,31900 on z9 (startup/tables/chest.lua:328–341). |
| `actions_shooting.lua:1-34` | Fire five tiles north and count five hits or reset | written, waits for quest_script (S1:6 and S2:1183,1868) · needs Rust: cap reply with no raised target | PZ:1423,1888,2353 own the hits and resets. The 18 branches add effects at y31787–31785. A missed storage selection also checks for five hits. |
| `actions_spores.lua:1-36` | Collect four matching spores in order or reset the collection | needs Rust: unmatched kit use | B:1947 covers four correct and twelve wrong spore pairs with kit changes and count reset. S2:785 produces spores. Non-spore targets still need a fallback. Route unmatched 15817–15820 uses to spore_count=0 and kit 15817. |
| `actions_stone.lua:1-22` | Sink a stone and sometimes grant a whetstone | needs Rust: sink with random grant | S:2654. Needs a guaranteed sink transform on both outcomes and a conditional grant plus status on 3 of 15 rolls. Reward chance excludes transforms and paired random outcomes require a carried tool. On 15825 sink to 15824 under mission_grindstone_hunt and set grindstone_status with 15826 only on a win. |
| `actions_warzone1_crystal.lua:1-59` | Charge the Deathstrike portal | staged | Z:10 boss-fight-warzone-deathstrike at 33101,31908,10 charges the door at 33104,31908,10. |
| `creaturescripts_boss_room_kick.lua:1-18` | Cool down room occupants and eject after one minute | staged | Z:10–12 charge room witnesses and dismiss to 33001,31900,9 (data-global/lib/quests/bigfoot_burden.lua:3–41). |
| `creaturescripts_bosses_warzone.lua:1-28` | Credit damaging players for three warzone bosses | have | D:25 onward pairs mutually exclusive warzone_status comparisons per boss. Both credit boss_kills and the respective reward. Only ordered Abyssador sets door_golden_fruits. |
| `creaturescripts_parasite.lua:1-70` | Break Gnomevil walls on parasite deaths | needs Rust: master guard at death | Z:11 handles breach and wall restoration at 33098,31976–31979,11. Require a non-player master on parasite death at x33097 (lines 30–39). |
| `creaturescripts_versperoth_kill.lua:1-40` | Open the Abyssador portal on Versperoth death | written, waits for quest_script (S2:1218) | Versperoth death removes 2886 at 33075,31878,12. Z retains ownership of the portal and boss timers. |
| `creaturescripts_wiggler_kill.lua:1-12` | Credit up to ten Wiggler kills during Exterminators | have | K:72 supplies the gated kill counter. Party routing is in `crates/gameplay/dispatch/src/gameplay_transport/grizzly_kills.rs:283-318`. |
| `movements_gnomebase_teleport.lua:1-123` | Connect towns, Gnomebase, training and hunting areas | written, waits for quest_script (S1:1462, quest and rank guards) · needs Rust: previous tile and payment feedback | G:5,67 and B:146–1703 own all 24 routes. S1 separates the Xelvar hint from rank and stage refusals. See the effect and debit limitations below. |
| `movements_task_ear.lua:1-57` | Run the ear exam at stage 10 | written, waits for quest_script (S1:1032 and C:5, messages 2–8) | B:5 starts at 10 and sets gnomedix_msg=2. Seven timed checks at 32767,31771,10 advance it to 9. The last spawns Strange Slime at 32767,31772,10 and credits stage 11. |
| `movements_task_endurance.lua:1-48` | Enter, traverse and finish endurance | written, waits for quest_script (S2:1305) · needs Rust: forced landing and south facing | B:52,104 own entry and finish. The 104 AID 7816 tiles use the five-way draw and nested gasp. AID 7817 at 32750,31775,11 is excluded. |
| `movements_task_shooting.lua:1-81` | Run three stage 13 shooting lanes | staged | PZ:1365,1830,2295 target_range tracks the standing player at x32751/3/5, y31789, z10. Replace duplicate selectors B:1809–1946 only during coordinated integration. |
| `movements_task_truffles.lua:1-27` | Reveal truffles under a Mushroom Sniffer | staged | T:5 mushroom_sniffer on 15829 except action 100 rolls 2:1 for 15701 or 15830 with respective 40 s and 12 s resets. |
| `movements_task_x_ray.lua:1-51` | Apply a two-second skeleton disguise and advance at the end line | have | B:2623 applies the stage 8 disguise and blue effect on 19 tiles. B:3328 starts the four finishing tiles that advance to 10. |
| `movements_versperoth_spawn.lua:1-83` | Start Versperoth and alternate minion phases | staged | Z:12 boss-fight-warzone-abyssador starts on 16173 at 33075,31878,12 and restores saved HP. |
| `movements_warzone_boss.lua:1-55` | Admit eligible players to unlocked warzone boss rooms | staged | Z:10–12 doors at 33104,31908,10 / 33100,31978,11 / 33075,31878,12 check deathstrike, gnomevil and abyssador cooldowns. |
| `movements_warzone_teleport.lua:1-47` | Enter three warzones with rank, mission and access or payment | written, waits for quest_script (S1:2158, rank and mission guards) · needs Rust: phase and payment refusals | W:5–412 owns permanent access and paid entry. S1 checks rank 1440 before warzone_status on both branches of each pad. |

## Verification notes

The original audit counted 5 covered, 12 partial and 12 missing before the changes above. The older inventory includes held rows and is not a count of live callbacks.

All 119 distinct positions in the Bigfoot callbacks were checked against `content/world/placements/index.json` and its B3 regions. Stack ordinals exclude provisional objects as in `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bigfoot_dailies_fixtures.rs:39-40`. Crystal startup tables supply the endurance selectors (`teleport.lua:55-58`, `tile.lua:450-453`) and chest (`chest.lua:323-326`). No placement was changed.

Paid steps use an Oteryn receipt counter, `crystals-spent`, like the sled rides in `content/quests/world-callbacks/ice-islands-seals.json:14288-14313`. It starts at zero and never grants access. Free trips use read-only gates. The paired warzone rows share a selector, so they live together in W. The entry loader rejects a second owner of the same event (`crates/gameplay/quests/src/quest/world_callbacks.rs:1669-1678`).

The extractor age limit covers ten seconds before the body is ready plus 300 seconds in the ready form (`data/items/items.xml:34913-34918,34928-34932`). Commander Stone initializes the count at zero (`data-global/npc/commander_stone.lua:112-114`). The bell exchange follows `content/quests/npc-callbacks/m13-goblin-capture.json:91-137`. Neither the daily tasks nor the recruitment sequence are fully playable from start to finish.

S1 and S2 below are `content/quests/mechanic-tables/r4_script_bigfoot.json` and `r4_script_bigfoot_2.json`. C is `content/quests/world-callbacks/r4_bigfoot_script.json`.

## Not expressible in quest_script

BL-qs-bigfoot against 26715cc8b. Crystal paths use the directory above. Positions are x,y,z with positive depth. “Blocks” means the missing behaviour prevents recruitment or completion of the indicated mission, assuming the staged mechanics land. Callback suffixes in B and W use `oteryn:quest-callback/bigfoot-burden/`, P uses `oteryn:quest-reward/bigfoot-burden/` and PZ uses `oteryn:quest-callback/bigfoot/`. Map examples identify dynamic selectors, without restricting them to those examples.

| Crystal | Oteryn selector and progress | Missing operation | Blocks |
|---|---|---|---|
| actions_beer.lua:3–9,13 | P beer, carried 15794 anywhere, needs_beer | P only admits needs_beer=1. Need a carried consumption route with no storage write for other values. Reward scripts run after eligibility and cannot consume on their own. | No |
| actions_extractor.lua:3–14,24 | P extractor, 15696 on crystalcrusher corpse 16197 wherever killed, mission_raiders_of_the_lost_spark=1, extracted_count≠7 | Need a fresh corpse refusal before the ready-body adapter accepts 16194. Reward conditions cannot inspect the selected corpse appearance and a live corpse is outside map tool selection. | No |
| actions_mouthpiece.lua:3–8,12 | UID 9307, 2469 at 33502,32545,7, mouthpiece, Item 20057 | Compare for exact inequality with the current Unix second and store now plus BOSS_DEFAULT_TIME_TO_FIGHT_AGAIN. An elapsed timer changes the result for future values. | No, separate loot |
| actions_mushroom.lua:1–19,24 | All 15704, including 32904,31902,11, bigfoot/mushroom tile lock | The lock now requires a visible spore. No action ID check or placement receipt distinguishes a pre-existing spore from a newly created one. | No |
| actions_pig.lua:3–20,24 and movements_task_truffles.lua:7–19 | B pig at 32846,31822,14 and C pig-credit for live 15830 on 15829 e.g. 32863,31803,13 | The script rechecks live 15830 after the inventory read. Transform uses the first matching appearance on the trigger square. A credit is queued separately. No transaction binds success of the selected instance change to the count write (quest_callbacks/scripts.rs:457–482,899–907,1012–1054). | No for normal use with T |
| actions_repair.lua:3–23,28 | P repair-1 through repair-4, 15832 on damaged_crystal_golem wherever targeted, mission_tinkers_bell, golem_count | Capture takes and replaces the bell. Need reusable selected-instance capture and a refusal before reward selection discards all four rows at count 4. | No, P already counts captures |
| actions_rewards.lua:1–42,54–90 | D warzone1_reward through warzone3_reward, UID 3148–3150, 16182–16184 at 33016,31872 / 33024,31884 / 33028,31900 on z9 | Independent draws now exist. Need backpack space and capacity checks and one claim committing drawn Items, flag clear and both achievement writes together. | No, blocks chest claims only |
| actions_spores.lua:15–25,35 | B spores-15817-15705 through spores-15820-15708, mission_spore_gathering, any other target anywhere | The tool fallback cannot transform the carried kit to 15817 alongside spore_count=0, or match arbitrary non-map targets. A partial reset would desynchronize kit and count. | No |
| actions_stone.lua:3–17,21 | 15825 at 32849,31890 / 32873,31908 / 32892,31917 on z13, mission_grindstone_hunt | Sink to 15824 on every eligible use and couple a 3/15 roll to Item 15826, grindstone_status=1 and outcome text. Roll exists, but credit cannot mint (quest_state/writer.rs:1240–1258) and reward_chance requires player speech on both outcomes (world_callbacks/effects.rs:3980–3996). | Yes, Grindstone Hunt |
| creaturescripts_parasite.lua:28–44 | Z boss-fight-warzone-gnomevil, parasite at 33097,31976–31979,11 beside walls x33098 | Death now triggers, but exposes no master test or veto of the existing breach. | No, restricts breach |
| actions_shooting.lua:4,27–34 | PZ cannon-{1..3}-* at x32751/32753/32755, y31788, z10, shooting≥5 | With no raised target, quest_callbacks.rs:2540–2550 returns before use_start. Need a refusal hook before target filtering. | No |
| movements_gnomebase_teleport.lua:4–32,46–74,79–107 | B gnomebase-04–09,15–17,20–32 and G gnomebase-18–19 at the positions in the numbered donor lines and callback selectors | Need conditional previous-tile targeting for quest_line<1 on mixed rank/stage pads and a separate debit refusal for missing 16167. The fixed rollback effect covers single-effect routes. 32988,31862,9 is the destination of 20, absent from the six source pads at lines 4–9. | No |
| movements_task_endurance.lua:13–27,46–48 | AID 7816, 15472 at x32748–32752, y31774–31794 on z11 per data-global/startup/tables/tile.lua:340–448, between B endurance-entry and endurance-finish | Draw 2 shifts y+1. plain_uses.rs:112–127 checks landing admission and has no force or direction field for DIRECTION_SOUTH. | No |
| movements_warzone_teleport.lua:2–4,16–34 | W warzone-{1..3}-{access,crystal}, warzone1_access through warzone3_access at 33013,31880 / 33019,31886 / 33022,31902 on z9 | Need shared rank and warzone_status refusals before phase selection, then a separate missing-16242 refusal. The current phase preview rolls back when neither branch qualifies, before scripts_admit. | No |

## Integration notes for BL-qs-bigfoot

The twelve Crystal quest scripts cited by S1 and S2 match Canary at the revision above. Both are OTS_HYPOTHESIS_ONLY. The map check used the placement palette and B3 sectors, omitting provisional items. Creature shards are `content/creatures/definitions/creatures-01500-01999.json` for Strange Slime and `creatures-02000-02137.json` for Versperoth. Track bounds come from `content/quests/missions/quest-state.json` and N:366–435. No new tracks or creature values.

### Callback inventory

Checked the exact keys in both script files against the callback arrays. Of 91 distinct callback and reward keys, 36 are on the base, nine are in C and 46 are in PZ. The three additional names in use_start.starts define script entry points without callback rows (use_starts.rs:8–11).

| Script references | Owner under content/quests | Count |
|---|---|---|
| S1 ear starter and gnomebase | B:5,146–1703 and G:5,67 | 25 |
| S1 warzone | W:5–412 | 6 |
| S1 ear-credit-2 through ear-credit-8 | C:5,42,79,116,153,190,227 | 7 |
| S1 cannon and S2 shooting-cap candidates | PZ:1423–1829,1888–2294,2353–2759 | 18 |
| S2 melody tones 1–6 and wrong-note candidates including tone 7 | PZ:2863–4709 | 24 plus 4 final notes |
| S2 beer and repair | P:18,125,181,237,293 | 5 |
| S2 melody-reset and pig-credit | C:263,315 | 2 |

The 25 reported S1 misses are seven local ear credits and 18 staged cannon rows. The 24 reported S2 misses are staged melody rows. PZ is `content/quests/world-callbacks/r4_bigfoot_recruit.json` on `claude/happy-davinci-ijz3wy-bl-s2-puzzles` at `3583e2d237993ced66802ac3d0248828bedbf03b`. S2:1856,1868,1896 defines mushroom, shooting-cap and wrong-note respectively. No callback remains unaccounted for.

### Existing callbacks to coordinate

Keep all storage guards, offerings, return destinations and debit receipts. All 30 travel failure_message fields below must be null at integration. Preserve the two debit-specific responses in the server lane before switching over. No existing callback was edited.

| Existing keys | Field | Before | After |
|---|---|---|---|
| B gnomebase-04–09,15,26–30 | failure_message | "You need a teleport crystal in order to use this device." | null |
| B gnomebase-16–17 and G gnomebase-18–19 | failure_message | "You have no idea on how to use this device. Xelvar in Kazordoon might tell you more about it." | null |
| B gnomebase-20–25,31–32 | failure_message | "Your rank among the Gnomes is too low." | null |
| W warzone-{1..3}-access | failure_message | "You are not permitted to enter." | null |
| W warzone-{1..3}-crystal | failure_message | "You need a mission crystal or a job done with Gnomission to enter." | null |
| PZ melody-1-tone-{1..7} (2863–3324) | selector.native.ordinal | 3 | 2 |
| PZ melody-4-tone-{1..7} (4249–4709) | selector.native.ordinal | 4 | 3 |

For B gnomebase-04–09,15–17,26–30 and G gnomebase-18–19 change `effects` from the two-entry array of departure and destination effects 11 to `{"teleport_effect":11,"teleport_departure_effect":true,"failure_teleport_effect":3}`. The Xelvar script refusal omits effect 3 because a condition emits on the pad, while Crystal emits this puff on the restored origin. B 20–25 and 31–32 need separate origin and pad handling. On W, suppress the automatic origin effect for scripted refusals, including the fallback from failure_teleport_effect to teleport_effect (quest_callbacks.rs:4574–4588).

### Loader findings at dcb5ae6cf63388f65cfa949de294b66f95da09df

Paths below are relative to the quests crate’s src/quest or dispatch’s src/gameplay_transport. The checks were static. The server test plain_quest_uses.rs:11–84 was read only.

- quest_scripts.rs:56–77,185–207,872–886 accepts empty then with require, bare checks or wrapped conditions, and empty text or effect 0 as an omitted refusal cue. PZ cannon callbacks already omit failure_message. Single innocent rows reach require directly. Multiple hit rows with no eligible storage branch reach use_start (quest_callbacks.rs:2867–2929). The same missed-use path handles the 28 melody keys. use_starts.rs:68–83 requires every candidate key to belong to that fallback.
- quest_callbacks/scripts.rs:327–349,869–889,1012–1054 targets only the triggering player when area is absent. An empty positions list with on_player true emits only there. C uses seven disjoint USE storage branches so the exam starter keeps its STEP selector (world_callbacks/phase.rs:135–157). Credited keys are excluded from ordinary use and step dispatch (quest_callbacks.rs:2479,3711). Credits have no World context, so omit requires_world_admission (durability/src/durability/quest_state/writer.rs:1124–1133,1302–1333).
- Section 4 of quest-script-format.md:176–223 allows object checks on the triggering tile. S2:36 rechecks 15830 before crediting the selected tool use and leaves positions off effect 35. S2:785 uses any of 15705–15708 on the same tile before applying the cooldown (actions_mushroom.lua:15–19). The next step reads the updated stack (quest_callbacks/scripts.rs:399–402,425–431,817–852,908–922). No spore means no cooldown.
- leave_effect requires to and only on.step allows to (quest_scripts.rs:684–691,903–907). It cannot select the previous tile for a callback refusal. A reward on a corpse still uses the player's position when no live creature is targeted (quest_callbacks/script_actors.rs:802–814). An object check there cannot establish the selected corpse's age.
- quest_callbacks/script_actors.rs:213–233 distinguishes dice by size and die. S2 draws one of four spores and independently one of three lock durations. Crystal data/items/items.xml:33660–33679 gives all four a five-second decay. The map confirms 15704 at ordinal 1 on 32904,31902,11. The test step at 32750,31780,11 admits all three landings. Draws 4 and 5 have no stagger outcome.
- cosmetic_item_use.rs:1121–1153,1196–1201,1284–1298 selects eligible carried callbacks first, forwards reply only for survey uses and settles scripts after commit. S2 supplies successful beer and golem messages. mount_taming.rs:473–480,541–549 routes unmatched map tools to quest_callbacks/scripts.rs:708–793, which reads the live appearance.
- quest_callbacks.rs:3784–3934,4028–4032 selects a warzone phase before checking its script. The rank and mission conditions are authored for both W keys. They cannot deliver a refusal when phase selection has already rejected both.

Use `claude/happy-davinci-ijz3wy-bl-s2-puzzles` at 3583e2d23 for the cannon and melody keys. Provisional 14899 and 14902 in region-z10-x128-y124.b3 precede 15713 and 15715 respectively, hence the ordinal changes. Use B:5 as the sole ear starter. PZ:1111–1364 stages a different 30-second trial and exit triggers that would conflict with Crystal’s 28-second finish. The seven ear credits recheck the index and stage. S1 does not restart a timer after logout.

Travel uses B, G and W from the base. Checked `-bl-s2-travel` (4c6afaaba) and `-bl-travel2` (5cb89d2b4). No new travel owner. The audited Z file was absent at `-bl-s2-bosses` (966682a24), and T was absent at the base and the four checked branch tips. Their staged status above comes from the earlier audit. S2 handles live truffles when T produces them and removes portal blood independently of Z.

Review published save compatibility for `oteryn:quest.bigfoot_s_burden_quest` (published-pins/r4_published.json:1830). No published row changed. The build packs both directories into OUT_DIR/r4_mechanic_tables.{lengths,txt} and OUT_DIR/r4_world_callbacks.{lengths,txt} (crates/gameplay/quests/build_authored_bindings.rs:109–122). Refresh affected quest profiles, digests and world pins centrally after integration.

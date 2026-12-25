# BL-q-ferumbras · Ferumbras’ Ascension

Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, relative to `data-global/scripts/quests/ferumbras_ascension/`. Donor behavior is OTS_HYPOTHESIS_ONLY. See also `docs/agents/tasks/QCX-ferumbras-ascension.md:11–26` for the recorded Global comparison.
Our JSON paths are relative to `content/quests/`. Phase references are relative to `crates/gameplay/encounters/src/bosses/phase_controller/`. A dash means there is no executable row. A guardian proves only the selected fight. No chest claim establishes a puzzle.

| Crystal file and line | Behavior | Ours | Evidence | Remaining need |
|---|---|---|---|---|
| `actions_bone_flute.lua:3` | Play flute to an animal in the pen | missing | — | Needs live species and bounds check with three random results and success-only consumption |
| `actions_bone_flute_wall.lua:3` | Take one flute from the wall | have | `authored-world-callbacks.json:7183` | — |
| `actions_boots_of_homecoming.lua:3` | Use equipped boots in protection zone | missing | — | Needs equipped-instance identity, zone check and decaying alternate boots |
| `actions_color_levers.lua:3` | Roll a decay colour and match one of four levers | partly | `world-callbacks/r4_ferumbras_ascension.json:1139` | Post-access switches work. Needs persistent random colour and pre-access comparison |
| `actions_ferumbras_lever.lua:1` | Stage final group, demons and reset crystals | partly | `questpc7-death-objectives.json:405` | Needs simultaneous global crystal and essence reset with party admission |
| `actions_flower_puzzle_lever.lua:1` | Check nine flowers, move beams and grant timed passage | missing | — | Needs atomic nine-cell pattern, shared gate and personal expiry |
| `actions_grave_flower.lua:10` | Pick a grave flower and restore plant | have | `world-callbacks/r4_ferumbras_ascension.json:1783` | — |
| `actions_habitat_corrupted.lua:1` | Corrupted habitat summons lovely yielothax | partly | `world-callbacks/r4_ferumbras_ascension.json:1975` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_desert.lua:1` | Desert habitat summons lovely rotworm | partly | `world-callbacks/r4_ferumbras_ascension.json:4581` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_dimension.lua:1` | Dimension habitat summons lovely souleater | partly | `world-callbacks/r4_ferumbras_ascension.json:7141` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_grass.lua:1` | Grass habitat summons lovely frazzlemaw | partly | `world-callbacks/r4_ferumbras_ascension.json:9852` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_ice.lua:1` | Ice habitat summons lovely snake | partly | `world-callbacks/r4_ferumbras_ascension.json:12484` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_lever.lua:3` | Toggle habitat access lever | have | `world-callbacks/r4_ferumbras_ascension.json:15132` | — |
| `actions_habitat_mushroom.lua:1` | Mushroom habitat summons lovely scorpion | partly | `world-callbacks/r4_ferumbras_ascension.json:15214` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_roshamuul.lua:1` | Roshamuul habitat summons lovely deer | partly | `world-callbacks/r4_ferumbras_ascension.json:17810` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_habitat_venom.lua:1` | Venom habitat summons lovely polar bear | partly | `world-callbacks/r4_ferumbras_ascension.json:20483` | Terrain, basin and count only. Needs delayed swap, creature spawn and group reset |
| `actions_lever_first.lua:2` | First element lever and rejection | partly | `authored-world-callbacks.json:7591` | BL-scarlett owns sequence |
| `actions_lever_four.lua:2` | Fourth lever checks progress and ejects on failure | partly | `authored-world-callbacks.json:8878` | BL-scarlett owns sequence |
| `actions_lever_second.lua:2` | Second element lever and rejection | partly | `authored-world-callbacks.json:8020` | BL-scarlett owns sequence |
| `actions_lever_third.lua:2` | Third element lever and rejection | partly | `authored-world-callbacks.json:8449` | BL-scarlett owns sequence |
| `actions_mazoran.lua:1` | Stage party and spawn Mazoran | partly | `world-callbacks/r4_ferumbras_ascension.json:96`, `world-callbacks/r4_ferumbras_ascension.json:1401` | Needs initiator check, retry clock and shared victory window |
| `actions_mysterious_scroll.lua:3` | Decipher scroll for Rift Runner | have | `npc-callbacks/rift-runner.json:5` | — |
| `actions_plagirath.lua:1` | Stage party and spawn Plagirath | partly | `world-callbacks/r4_ferumbras_ascension.json:220`, `world-callbacks/r4_ferumbras_ascension.json:1444` | Needs initiator check, retry clock and shared victory window |
| `actions_purified_soul.lua:3` | Consume purified soul to banish Sin Devourer | missing | — | Needs named live target removal with item consumption |
| `actions_ragiaz.lua:1` | Stage Ragiaz and Death Dragons | partly | `world-callbacks/r4_ferumbras_ascension.json:344`, `world-callbacks/r4_ferumbras_ascension.json:1487` | Needs initiator check, retry clock and shared victory window |
| `actions_rat_lever.lua:1` | Admit group to Lord of the Lice | partly | `world-callbacks/r4_ferumbras_ascension.json:873`, `world-callbacks/r4_ferumbras_ascension.json:1659` | Needs initiator check, retry clock and shared victory window |
| `actions_razzagorn.lua:1` | Stage party and spawn Razzagorn | partly | `world-callbacks/r4_ferumbras_ascension.json:500`, `world-callbacks/r4_ferumbras_ascension.json:1530` | Needs initiator check, retry clock and shared victory window |
| `actions_reward.lua:1` | Once-only chest bundle, Hat Hunter and both Rift Warrior looks | partly | `questpc7-world-callbacks.json:8868` | Selected completion and bundle only. Group route needs final phase credit |
| `actions_sacrifice.lua:1` | Consume four distinct offerings and fill well | have | `authored-world-callbacks.json:9445` | — |
| `actions_shulgrax.lua:1` | Stage party and spawn Shulgrax | partly | `world-callbacks/r4_ferumbras_ascension.json:624`, `world-callbacks/r4_ferumbras_ascension.json:1573` | Needs initiator check, retry clock and shared victory window |
| `actions_statue.lua:1` | Extinguish statue, restore well and grant access | have | `authored-world-callbacks.json:10141` | — |
| `actions_tarbaz.lua:1` | Stage party and spawn Tarbaz | partly | `world-callbacks/r4_ferumbras_ascension.json:748`, `world-callbacks/r4_ferumbras_ascension.json:1616` | Needs initiator check, retry clock and shared victory window, multi-floor room |
| `actions_tarbaz_notes.lua:3` | Read signs after basin puzzle | partly | `authored-world-callbacks.json:6207`, `world-callbacks/r4_ferumbras_ascension.json:23140` | Both signs and eight basins require spirit-animal success, still unreachable |
| `actions_teleportation_rod.lua:1` | Send seven pieces once each and lift user one floor | partly | `world-callbacks/r4_ferumbras_ascension.json:23232` | Needs actor-relative floor change after successful send |
| `actions_the_shatterer_lever.lua:1` | Admit group to The Shatterer | missing | — | Blocked spawn (33406,32418,14) on 13775. Needs chained spawn, live release and 48-hour retry |
| `actions_the_shatterer_levers.lua:1` | Remove four sets of chains and free boss | missing | — | Needs shared count, relative random adds and relocation of existing boss |
| `actions_zamulosh.lua:1` | Stage Zamulosh with doubles | partly | `world-callbacks/r4_ferumbras_ascension.json:999`, `world-callbacks/r4_ferumbras_ascension.json:1740` | Needs initiator check, retry clock and shared victory window, stacked doubles |
| `creaturescripts_bone_capsule.lua:1` | Replace capsule and relocate Ragiaz on death | missing | — | Needs linked live boss relocation and capsule respawn |
| `creaturescripts_bosses_kill.lua:1` | Credit damaging players and change exits temporarily | partly | `native-death-bindings/r4_ferumbras_ascension.json:9`, `world-callbacks/r4_ferumbras_ascension.json:1401` | Needs per-player death clocks, shared exit expiry and final crystal reset |
| `creaturescripts_death_dragon.lua:2` | Revive Death Dragon with Ragiaz nearby | missing | — | Needs delayed corpse-position spawn and spectator query, donor targetMonster guard unresolved |
| `creaturescripts_disgusting_ooze_death.lua:2` | Chance of two ooze offspring | missing | — | Needs random split inheriting master |
| `creaturescripts_ferumbras_mortal_shell_death.lua:5` | Destabilized death creates Mortal Shell | partly | `ferumbras.rs:128` | Needs killer and monster speech |
| `creaturescripts_ferumbras_soul_splinter.lua:3` | Splinter produces invulnerable essence | have | `ferumbras.rs:132` | — |
| `creaturescripts_rift_invader_death.lua:1` | Invader deaths charge crystals and release splinters | partly | `ferumbras.rs:65` | Needs proximity counters and shared crystal transformations before splinters |
| `creaturescripts_the_shatterer_kill.lua:1` | Credit Shatterer kill, restore chains and retarget exit | partly | `native-death-bindings/r4_ferumbras_ascension.json:230`, `world-callbacks/r4_ferumbras_ascension.json:1702` | Needs fight, chain and lever reset and timed portal |
| `creaturescripts_zamulosh_clone.lua:1` | Replace dead clone and assign to master | missing | — | Needs think-time master selection and death replacement |
| `globalevents_ferumbras_ascendant_effect_1.lua:1` | First periodic effect group | missing | — | Needs independent three-second spectator effect schedule |
| `globalevents_ferumbras_ascendant_effect_2.lua:1` | Second periodic effect group | missing | — | Needs independent four-second spectator effect schedule |
| `movements_blue_gem.lua:1` | Activate blue gem terrain and order | partly | `authored-world-callbacks.json:7349` | BL-scarlett owns sequence |
| `movements_boss_teleport.lua:1` | Refuse repeat portal until piece held and retry ready | missing | — | Needs AID 24830–24836 map bindings and boss clock |
| `movements_desperate_soul.lua:3` | Remove desperate soul and briefly credit player behind it | missing | — | Needs previous-tile player lookup on monster step |
| `movements_entrance.lua:1` | Level and access gate, return by piece completion | partly | `npc-callbacks/r4_ferumbras_ascension.json:65`, `world-callbacks/r4_ferumbras_ascension.json:1354`, `world-callbacks/r4_ferumbras_ascension.json:23554` | Level failure shares the access fallback. Needs distinct return to previous tile |
| `movements_flower_puzzle.lua:1` | Cycle squares and move flowers between three tiles | missing | — | Needs step-driven shared four-state tile and linked flower relocation |
| `movements_gate_of_deathstruction.lua:3` | Gate lower tunnels by statue credit | have | `authored-world-callbacks.json:10193` | — |
| `movements_green_gem.lua:1` | Activate green gem terrain and order | partly | `authored-world-callbacks.json:7470` | BL-scarlett owns sequence |
| `movements_habitats_access.lua:1` | Enter habitats or bounce south | partly | `world-callbacks/r4_ferumbras_ascension.json:9762` | No donor writer found for HabitatsTimer. Needs timer source |
| `movements_lovely_monsters.lua:1` | Match lured creatures and credit nearby players | missing | — | Needs species filter and spectator increment on monster step |
| `movements_mazoran_fire.lua:3` | Deal fire damage on marked floor | missing | — | Needs typed combat damage and AID 34200 locations |
| `movements_plagirath_access.lua:3` | Check Lice access or bounce west | have | `world-callbacks/r4_ferumbras_ascension.json:6`, `native-death-bindings/r4_ferumbras_ascension.json:190` | — |
| `movements_razzagorn_access.lua:3` | Check Shatterer access or bounce east | partly | `world-callbacks/r4_ferumbras_ascension.json:51`, `native-death-bindings/r4_ferumbras_ascension.json:230` | Needs Shatterer fight to earn credit |
| `movements_red_gem.lua:1` | Activate red gem terrain and order | partly | `authored-world-callbacks.json:7228` | BL-scarlett owns sequence |
| `movements_seal.lua:1` | Eight seal destinations with retry and puzzle guards | partly | `world-callbacks/r4_ferumbras_ascension.json:23640`, `world-callbacks/r4_ferumbras_ascension.json:23757`, `authored-world-callbacks.json:9301` | Needs retry clocks and flower timer writer |
| `movements_shulgrax_lever.lua:3` | Flower access or bounce south | missing | — | Needs AID 34301 placement and timed grant |
| `movements_stair.lua:1` | Choose stair floor by pieces and face exit | have | `world-callbacks/r4_ferumbras_ascension.json:23861`, `world-callbacks/r4_ferumbras_ascension.json:23956` | — |
| `movements_vortex.lua:3` | Consume essences in vortex and spawn fragments | partly | `ferumbras.rs:30` | Needs monster step aggregation and randomized fragment spawns |
| `movements_zamulosh_teleport.lua:3` | First and repeat habitat exits | partly | `world-callbacks/r4_ferumbras_ascension.json:23986`, `world-callbacks/r4_ferumbras_ascension.json:24031` | Both thresholds and bounces bound. Needs species credit and joint reset |

## Scope and verification

The 66 scripts above cover 10 implemented behaviors, 38 partial behaviors and 18 missing behaviors. “Have” describes that script’s gameplay operation only. The selected QuestPC7 guardian route, its journal decision and its final chest checks remain separate. The new route cannot yet complete the group finale. BL-scarlett owns gem order.

- The exchange follows `data-global/npc/mazarius.lua:86–108`. It sets all three door flags as Crystal does. That bypasses the pre-access colour and MonsterDoor puzzles. Check the Global sequence before changing this behavior. The door readers are in `tools/content-schema/world-authoring/samples/quest-door-bindings.json:4185–4235`. The entrance requires Premium per QCX line 15.
- `data-global/scripts/quests/others/actions_fire_bug.lua:82–98,172` supplies the eight basins, two-minute restoration and final tool consumption. The spirit-animal flag starts unset. Giving out the wall flute cannot set it. Reading note one already requires eight basins and the count never falls, so both signs can check eight. Only the 16 disjoint basin branches and wall grant were inserted in the shared file. The profile collector reads that file at `tools/content-migration/quest_callback_profiles.py:530–547`.
- The stair uses the seven-piece test from `movements_entrance.lua:26–44` and QCX line 25. Crystal’s stair loop overwrites its result on each iteration. The grave flower restores the picked plant after two minutes. Crystal’s `actions_grave_flower.lua:11–13` queues different IDs (25530 and 25529) than the plant it changes.
- Each habitat replaces its 240 mapped tiles and basin immediately, with a one-hour lock per lever. Crystal delays the landscape by two seconds and schedules coordinated reset from the seventh activation. Without coordinated reset the count stops at eight. The exit requires earned animal credit, so terrain alone cannot open it.
- `creaturescripts_bosses_kill.lua:2–55,109–134` needs 44-hour retries, 332 hours for Mortal Shell, and a shared one-minute retarget. Native death effects only write progress (`crates/gameplay/quests/src/quest/source_deaths.rs:20–28`). Each damaging participant instead earns one exit use, with no expiry. Lice also grants repeat passage per QCX line 18. The Shatterer gates remain closed until its fight can run.
- For Tarbaz, Canary `04b83b512114bfd888000d6e1433ed8ecaec7c5b`, `data-otservbr-global/scripts/quests/ferumbras_ascension/actions_tarbaz.lua:15–18`, supplies the single-floor room bounds. Crystal spans floors. Zamulosh has one double at each of the two distinct positions in `actions_zamulosh.lua:5–12`. The encounter validator rejects duplicate positions and multi-floor rooms (`crates/gameplay/quests/src/quest/world_callbacks/effects.rs:3249–3261`).
- The Shulgrax seal checks the flag in `movements_seal.lua:94–119`. The nine required flower cells exceed the ordinary eight world requirements (`crates/gameplay/quests/src/quest/world_callbacks.rs:2326`). No writer opens this gate prematurely. Crystal’s 30-second flag (`actions_flower_puzzle_lever.lua:41–44`) also differs from the ten-minute Global account in QCX line 24.
- Checked every new selector, staging cell, spawn, room corner, swap cell and landing against the retained map, including native ordinals and blocking flags. No replacement coordinates were inferred for missing action IDs or the blocked Shatterer spawn.

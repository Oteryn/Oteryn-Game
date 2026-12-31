# Ferumbras' Ascension Quest

Static audit of `oteryn:quest.ferumbras_ascension_quest` against base `2062ad3e76e75a86c422a984cf72e573c243f00b`, with line numbers and ratings after the changes. OK means the cited binding implements the stated operation. It does not establish map reachability or a successful fight. The PostgreSQL slice covers only the opening. One row counts as one check, including repeated operations with the same rule.

Sources in descending order of authority

* Tibia Fandom [quest](https://tibia.fandom.com/wiki/Ferumbras%27_Ascension_Quest) (2025-07-13), [spoiler](https://tibia.fandom.com/wiki/Ferumbras%27_Ascension_Quest/Spoiler) (2026-08-29), [Mazarius transcript](https://tibia.fandom.com/wiki/Mazarius/Transcripts) (2015-11-12). The seal order below follows the guide. The seven pieces can be collected independently.
* Crystal [quest scripts](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/ferumbras_ascension) and [NPCs](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc) mazarius.lua, ....lua and heavenly_messenger.lua. Script names below omit the extension.
* No matching exception in `docs/architecture/OTERYN_GLOBAL_DEVIATIONS.md`. The specific decisions in `docs/agents/tasks/backlog/q-ferumbras.md:82–88` and `docs/agents/tasks/QCX-ferumbras-ascension.md:15–28` explain the KEPT entries. A recorded difference alone does not approve it.

Locations under `content/quests/`

| Reference | File |
|---|---|
| N | npc-callbacks/r4_ferumbras_ascension.json |
| W | world-callbacks/r4_ferumbras_ascension.json |
| B | world-callbacks/r4_boss_fights.json |
| D | native-death-bindings/r4_ferumbras_ascension.json |
| A | authored-world-callbacks.json |
| P | questpc7-world-callbacks.json |
| S | world-callbacks/r4_ferumbras_script.json |
| F2, F3 | mechanic-tables/r4_script_ferumbras_2.json and r4_script_ferumbras_3.json |

## Route and findings

| Result | Operation and source | Local evidence or gap |
|---|---|---|
| OK | Premium, 150, no prerequisite quest. Bring 30 Demonic Essences, Dwarven Ring and pick or shovel. Only essences are payment. | definitions/quests-00000-00099.json:1, N:44,81,129,164 and W:336 |
| WRONG | Mazarius hi at level 150, with grandfathering for pre-July 2018 access | content/dialogues/definitions/dialogues-00500-00858.json:1 greets before the guarded keywords. W:336 has no historic exemption. Server |
| OK | short → yes → demonic essence → yes, mazarius:86–108 | N:164,129,44,81. Trade 30 × 6499 for one 22182 and access. Confirmation text is abbreviated. |
| KEPT | First, monster and Tarbaz doors depend on puzzles instead of all opening at payment | W:96, A:10099, S:28. See backlog:82 and quest-door-bindings.json:4185–4235 |
| OK | North portal to dungeon and premature return to Mazarius, movements_entrance | W:336,2294 and F2:141,35591 |
| WRONG | The same portal has a separate shortcut on use | P:8218,8275 consumes ten floor essences and enters a fixed guardian sequence. Separate trigger from W:336. Content and server must reconcile existing saves and reward ownership. |
| MISSING | Seven repeat shortcuts, movements_boss_teleport AIDs 24830–24836, require piece and expired cooldown | No verified World selector for these seven shortcuts. The approach seals below are different portals. Server and map |
| OK | Plague, five tiles and Lord of the Lice lever, kill, south exit, repeat bypass | B:11338, D:189, W:644,6 |
| OK | Plagirath seal, lever, kill and timed exit | W:2421, B:3754, D:38, W:429 |
| WRONG | Disgusting Ooze split, creaturescripts_disgusting_ooze_death | dispatch-core source_death/death_scripts.rs:207–214 lacks master inheritance and successful split speech. Server |
| OK | Deceit, individual lever and habitat entrance | W:1521,1567,1227,1285 |
| OK | Eight habitat levers, landscapes, lures and area credit, actions_habitat_* and movements_lovely_monsters | W:960,1049,1138,1343,1432,1613,1702,1791, F2:3361–35247, F3:1020–2459, S:116, mechanic-tables/r4_ferumbras_reset.json:6 |
| WRONG | South exit after eight distinct rooms, walk through walls and repeat passage | W:2836 now takes eight shared credits without requiring seven personal pulls. S:116 counts matches without room identity. W:2777 handles repeat access. Distinct rooms and wall traversal need server or map verification. |
| OK | Zamulosh seal, lever, kill and green exit | W:2615, B:14763, D:264, W:725 |
| WRONG | Zamulosh doubles and forced team relocation | B:14938 stages doubles. The repeating strong and weak clone cycle and team check are incomplete. Server |
| OK | Fire, red, blue and green gems, ordered levers, wrong-order reset, elemental lever and seal | A:11053,11174,11295,11416–13089,13090,13138,13186 and F2:6,51,96 |
| WRONG | Shared pool refill and ejection after about five minutes | A:11082,11096 uses Crystal's one hour. Exact replacement timer lacks a source. Shared ejection requires server support. |
| OK | Mazoran lever, kill and exit | B:3440, D:8, W:386 |
| MISSING | Active lava during Mazoran, movements_mazoran_fire | content/encounters/callback-spawns.json:123 summons Rage. Server must distinguish active tiles from permanent lava. Fandom gives 1500 fire damage, Crystal 1000. |
| OK | Destruction, staging lever, release four chains, kill Shatterer, exit and repeat shortcut | B:12103,12238–12283 onward, D:229, W:687,51. Spawn tile needs map verification per backlog:45. |
| OK | Razzagorn seal, lever, kill and exit | W:2495, B:5173, D:98, W:515 |
| MISSING | Eruption of Destruction must explode after eight seconds unless killed | content/encounters/callback-spawns.json:111 only lists Demon. Server |
| OK | Undeath, pick Grave Flower, find Rite, signet, Bones and Vampire Teeth | W:768,816,864,912, A:14063 and content/interactions/reward_claims/reward-claims-00100-00199.json:1 |
| WRONG | Flower regrowth | W:791 uses 120 seconds. Fandom estimates 30 seconds. No exact replacement source |
| OK | Offer flower, ring, bones and teeth once each at southeast well, douse torch | A:13234,13780,13598,13416,13962. Separate last-offering cases |
| MISSING | Use Rite 22160 beside well to make blood flow before north gate | A:14014 tests only the statue. No source for scroll consumption or exact use area. Server needs the well transition linked to access. |
| OK | Ragiaz gate, lever, four Death Dragons, Bone Capsule, kill and exit | W:2458, B:3931,4044,4156, F3:767, D:68, W:472 |
| MISSING | Death Dragon resurrection, creaturescripts_death_dragon | B:4044–4068 places the four dragons. No repeat spawn on death located. Server |
| OK | Despair, first letter colour draw, matching lever and door | world-callbacks/r4_ferumbras_habitats.json:5,71,137,203,269,331,393,455 and W:96–335 |
| OK | Second letter, wall flute and matching animal in pen | A:10999, N:201–365 and mechanic-tables/r4_ferumbras_tools.json:6–250 |
| OK | Third letter, Fire Bug and eight basins, then fourth and fifth signs | A:10041–10998, W:1880,1926, F2:35248,35283. A carried Fire Bug suffices. |
| WRONG | Lure Desperate Soul, then hi → mission → tevon | F3:811,884 and S:6 credit the lure and open the door early. NPC ellipses has no dialogue. Crystal ....lua only installs focus. No source for reply text. |
| KEPT | Tarbaz single-floor bounds | B:7417, backlog:87 documents the encounter validator restriction |
| OK | Tarbaz seal, lever, kill and exit | W:2578, B:7417, D:158, W:601 |
| MISSING | Four Guilts, slowed detour, kill four Despairs and return | B:7521–7581 lacks this phase. Server and map |
| OK | Damnation, match garden colours, individual lever and ten-minute passage | mechanic-tables/r4_script_ferumbras.json:6, F2:3025,35806, S:60, W:2532, F3:957 |
| OK | Shulgrax lever, Sin Devourers, Damned Souls, optional Purified Soul use, kill and exit | B:6868, N:366, D:128, W:558, content/encounters/callback-spawns.json:107 |
| OK | Reusable Rod after each kill, actions_teleportation_rod. Only first use of a piece records it and moves up a floor. | Plagirath 22180 W:2018, Zamulosh 22176 W:2248, Mazoran 22177 W:1972, Razzagorn 22174 W:2110, Ragiaz 22175 W:2064, Tarbaz 22178 W:2202, Shulgrax 22179 W:2156. F2:35318–35590 |
| KEPT | Return through portal after all seven pieces and take the stairs | W:2294,2652,2747 checks every piece, correcting Crystal's overwritten loop result per backlog:84 |
| OK | Final seal, 15 places, lever and demons | W:2383, F2:35634, B:17589 |
| OK | Rift Invader deaths beside eight crystals, eight Splinters, Essences into vortexes | B:17911–19140, F3:2460 |
| OK | Rift Fragments, Destabilized Ferumbras, Mortal Shell death and south portal | B:19141–19313,17883. Creature convincing and fight balance unverified. |
| OK | Attempt clocks of 44 hours for bosses and 332 hours for Ferumbras | B:11473,12238,17874 and the seven seal fights above |
| OK | Physical chest contents, actions_reward, no fixed XP | P:8943–8980 bag 2853 contains 4 separate tapestries 22731, 4 carpets 22737, Teddy 22775, 10 crystal coins 3043 and 5 silver tokens 22516. Hat and Mysterious Scroll are chance drops, see QCX:28. |
| WRONG | Claim physical reward once after the source fight | P:8880–8918 requires programme 2, passages 8 and seal_7. D:8–287 has no Mortal Shell binding. Server needs durable final victory credit and compatible claims across both paths. |
| MISSING | Heavenly Messenger hi awards Rift Warrior and Hat Hunter | heavenly_messenger.lua has focus only. P:8941,8983 grants both on the shortcut chest. Server must prevent a second grant across claims. |

## Production Rust facts

Paths relative to `crates/gameplay/`. Report only.

* `dispatch-core/src/gameplay_transport/source_death/death_scripts.rs:209–212` rolls 1–20 below 3 and creates two oozes.
* `content/src/content/native_monster_callbacks.rs:442,444,446–447` fixes Mazoran → Rage of Mazoran, Plagirath → Disgusting Ooze, Razzagorn → Demon, Shulgrax → Sin Devourer and Damned Soul.
* `encounters/src/bosses/phase_controller/ferumbras.rs:26–48,75–79` stages all splinters at one anchor and unlocks Destabilized after all splinters die, then Shell. This is the separate guardian route. Names and count come from JSON.
* `quests/src/quest/death_objectives.rs:90–93` disallows additional positions for that phase. `quests/src/quest/published_quest_pins.rs:1940–1941` is a compatibility hash, not a reward rule.

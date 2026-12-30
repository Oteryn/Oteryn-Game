# Forgotten Knowledge Quest

The base is 2062ad3e76e75a86c422a984cf72e573c243f00b. Each numbered action or group of inseparable actions below counts once. OK means the content and a reader exist. It does not certify an unplayed room. WRONG and MISSING describe the base, followed by the disposition on the task branch. KEPT marks a documented compatibility path separate from the source journey.

The base has 27 OK, 14 WRONG, 17 MISSING and 1 KEPT. The source path starts in a rebuilt temple for the PostgreSQL slice.

## Reading the references

[Quest](https://tibia.fandom.com/wiki/Forgotten_Knowledge_Quest) and [walkthrough](https://tibia.fandom.com/wiki/Forgotten_Knowledge_Quest/Spoiler) from the retained Fandom archive, walkthrough revision 2026-08-11. Numbers in the wiki column refer to its wikitext. Compare the [Crystal scripts](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/forgotten_knowledge) and [NPCs](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc). Each local row carries its own evidence. The older Albinius pin has the identical SHA-256 as Crystal 201189f8. There is no specific exception in docs/architecture/OTERYN_GLOBAL_DEVIATIONS.md.

Paths relative to content/quests, with .json understood

* A = ../dialogues/quest-rules-supplemental/questpc2-albinius
* B = world-callbacks/r4_boss_fights
* C = native-reward-placement-aliases
* D = native-death-bindings/r4_forgotten_knowledge
* F = world-callbacks/r4_forgotten_knowledge
* K = authored-bindings/forgotten_knowledge_old_silver_key
* N = npc-callbacks/r4_forgotten_knowledge
* P = questpc7-world-callbacks
* R = mechanic-tables/r4_script_forgotten
* U = imbuement-unlocks
* W = authored-world-callbacks

## Walkthrough

| Step | Base | Wiki | Action, local evidence and disposition |
|---|---|---|---|
| 01 | OK | Quest header | Premium, no minimum level, 200 suggested. definitions/quests-00100-00199:1 record 45, K:5. This is definition evidence only. |
| 02 | MISSING | 19–29 | A fresh world's collective tome donations, consume-all and temple rebuilding have no active route. Crystal albinius.lua:112–128 assumes the rebuilt state. No verified shared total. |
| 03 | OK | 19–27 | Obtain five Heavy Old Tomes by trade, loot or chests. Mount Sternum tower, house, Valkyrie shack, Ancient Temple and White Flower Temple correspond to C:5,21,37,53,69, one per claim. |
| 04 | OK | 27–30 | Albinius temple / yes, five 23986, once. A:82,113,149, U:2. Unlock Basic and Intricate shrine access. |
| 05 | OK | 32,37 | Energy portal / yes, 50 Marsh Stalker Feathers. A:658. Violet round trip F:2584,2630. |
| 06 | OK | 39–47 | Diamond and golden levers P:16284,16327, R:470,763. Ten-minute mechanism and five top-damage credits of each, questpc7-death-objectives:1480, D:22,67. |
| 07 | WRONG | 47,60–62 | Replica gate also required the private Ivalisse stage 2. Removed that extra condition and unsourced success line at P:16370. R:1057 and the shared ledger enforce the two counts and readiness. |
| 08 | OK | 47–54 | Lloyd's one-to-five lever P:16410. Four prisms and their dormant forms P:16528–16603. |
| 09 | WRONG | 56 | Ten-minute eviction corrected from 30 minutes at P:16590. |
| 10 | MISSING | 56,60 | Defeat Lloyd after four prism cycles. Rebirth discarded D:156 at terminal settlement. The PostgreSQL run with the native map reproduced missing credit after the lethal hit (144.59 s). Added kill-counters/r4_forgotten_knowledge:5 for the same first-kill track, 0 to 1, for damaging participants. R:1544 sets the 20-hour cooldown. |
| 11 | MISSING | 60–62 | Fresh personal counts after Lloyd. D:22,67 add credits but D:156 does not retire them. |
| 12 | MISSING | 64–68 | Use shrine for Cloud Fabric, Electrify, Swiftness, Punch. U:35–42 already accepts the kill. |
| 13 | OK | 74 | Death portal / yes, 50 Pelvis Bones. A:1088, F:1596,1642. |
| 14 | OK | 76 | Read the lantern lore and search the floor by the web. Ghostsilver Lantern C:85. |
| 15 | MISSING | 76–78 | Iron-bar doorway moaning cue. No verified trigger tile or equivalent source script. |
| 16 | WRONG | 80–84 | Desk gives Old Note. Corrected the drawer message K:121,337. |
| 17 | OK | 86–88 | Heap of Rubbish gives Painting of a Girl. C:165. |
| 18 | WRONG | 90–92 | Portrait restores the desk. Text corrected K:64. K:39 still accepts direct carried use rather than requiring a desk target. |
| 19 | WRONG | 94–96 | Use desk again for one Old Silver Key. Corrected K:169,385. Repeat branches K:188,237,403,451. |
| 20 | WRONG | 98–104 | Toggle lantern N:870,902. Fixed key hint R:420. Lit wall and exit F:2735,2788. |
| 21 | OK | 102–117 | Challenger R:6. Five tiles, lever, Lady Tenebris and tentacles B:2574, kill D:112. |
| 22 | MISSING | 119–122 | Shrine for Lich Shroud, Reap, Vampirism. U:12–26 accepts the kill. |
| 23 | OK | 12,129 | Ice Islands through The Contactman, then ice portal / yes with 50 fish. N:784,825 and F:1964,2010. |
| 24 | OK | 385–394 | Dragon Mother help, assistance, yes. N:279,189,160. Decline and retry N:219,308. |
| 25 | MISSING | 395–397 | Added egg at topic 4, N:248. |
| 26 | WRONG | 131 | Ice challenger R:190, five-player lever B:2256. Fixed attempt limit to 17 minutes B:2412. |
| 27 | OK | 133–151 | Protect and heat the egg, melt Solid Frozen Horror, kill Melting Frozen Horror, hatch baby. B:2416–2572, D:90, ../encounters/definitions/encounters-00000-00107:1. |
| 28 | OK | 151,404–405 | Report to Dragon Mother for access_machine. N:337. |
| 29 | MISSING | 151 | The Mystic Flame at 32247,31030,12 already has a map teleport to 32273,31052,13. No access_machine check found. Crystal movements_ice_teleport.lua uses 26667 and another landing. Do not overlay a second teleport. |
| 30 | MISSING | 151–154 | Shrine for Quara Scale, Frost, Blockade. U:63–70 accepts the kill. |
| 31 | OK | 159 | Earth portal / yes, 50 acorns, or travel to Outlaw Camp. A:873, F:1688,1734. |
| 32 | WRONG | 411–422 | Forest Fury distress / yes, empty cage. N:720,686. Restored the reply about the phials and seeds. |
| 33 | OK | 161–165 | Cave and pond routing F:1087,1116,1321–1496. Cage on cave parrot, occupied cage N:128. |
| 34 | WRONG | 167–171 | Release three birds and recycle cage. npc-callbacks/r4_forgotten_knowledge_cage:5, world-callbacks/r4_forgotten_knowledge_cage:5. Tile target differs from direct use at the player's position. |
| 35 | WRONG | 171–175 | Reinvigorating Seeds from Orclops Ravager. W:761–2608 consumes one per planting like Crystal actions_plant.lua:415–425. Fandom requires one total. Locked by glade_plants.rs:42, unchanged. |
| 36 | OK | 175–183 | Stony pond, phial and five watered birches. F:1145–1320, W:2609–4456. |
| 37 | OK | 185–187 | Heal Giant Tree, timed bloom and Mystic Flame after three birds and five plants. F:5,2676, R:1272. |
| 38 | OK | 187–199 | Challenger R:67 and five-player lever B:13718. Possessed trees, mounted and shielded knight, steed and enraged kill B:13850, D:178. |
| 39 | MISSING | 201–206 | Shrine for Snake Skin, Venom, Slash, Chop, Bash. U:45–53 accepts the kill. |
| 40 | WRONG | 212–214,427–445 | New Frontier through Mortal Combat, questline 29. Ivalisse temple / father / yes / yes N:657,379,614,419. Corrected dialogue. Fire pair F:1780,1826. |
| 41 | MISSING | 220–226,448–476 | Added Silus hi / chalice / daughter / story / disguised / thirsty / learned. N:1050,933,970,1132,1008,1173,1094. Password zzubaran and lava access F:1497. The transcript in ../dialogues/quest-batches/quests-5/forgotten_knowledge:3 is inactive. |
| 42 | OK | 226–256 | Lava, staging portal R:128. Lever, Soulcatchers, three Corrupted Souls on one tile, three vortex stages, 30-second soul phases and death. B:15017,15217,15295, R:1119,1300,1389,1452, D:45. |
| 43 | WRONG | 258 | Corrected Zyrtarch limit to 17 minutes B:15187. |
| 44 | MISSING | 261,264–267 | Shrine for Dragon Hide, Scorch, Void. U:27–33,55–61 accepts the kill. |
| 45 | MISSING | 262,479–482 | Added return to Ivalisse, hi / temple / father. N:512,563,460. Requires learned password and Dragonking credit. |
| 46 | OK | 273 | Holy portal / yes, 50 Incantation Notes. A:443, F:1872,1918. |
| 47 | OK | 273–275 | Time Machine stance and travel. world-callbacks/r4_forgotten_script:5,37, R:1176,1225. |
| 48 | OK | 279 | Room of Cleansing, Old Machine gives one Imbuing Crystal C:101. |
| 49 | OK | 281–318 | Challenger R:250, five tiles, lever, normal, freezing and blazing Time Guardian. B:13915,14076, D:200 includes aliases. |
| 50 | MISSING | 306–318 | Optional Lost Time corpse 23729 on Time Waster. Crystal actions_lost_time.lua. Repeatable capture without a reward is rejected by reward_callbacks.rs:2527. |
| 51 | MISSING | 320–322 | Shrine for Demon Presence, Precision. U:72–78 accepts the kill. |
| 52 | OK | 336–338 | Six kills including Horror, Energy Gate, reentry and return F:2056–2583. Challenger R:311. |
| 53 | WRONG | 338–376 | One-to-fifteen lever B:2746. Fandom requires four occupied rooms, a lockout on leaving a cleared room and a second rotation after roughly 2–2.5 minutes. Crystal actions_the_last_lore_keeper.lua:1–8 and creaturescripts_bound_astral_power.lua:8–31 start one Power and spawn its successor immediately. B:2979,3051–3249 follows Crystal. Each death sets a 60-second mark. B:3250–3440 checks that mark for the Source, distortion, glyph and Keeper. Lore kill D:134. No exact respawn schedule or player lockout mechanism verified. |
| 54 | WRONG | Keeper | [The Last Lore Keeper](https://tibia.fandom.com/wiki/The_Last_Lore_Keeper) specifies 332 hours since Winter Update 2022. Corrected 14 days at B:3014. |
| 55 | MISSING | 378–380 | Shrine for Strike and Epiphany. U:3–11 accepts the kill. No source-route final shrine completion. |
| 56 | OK | 32 | Optional six rune part drops 24954–24959, ../loot/loot-00500-00999:1 and ../loot/loot-01000-01360:1. |
| 57 | MISSING | Rune | [Astral Shaper Rune](https://tibia.fandom.com/wiki/Astral_Shaper_Rune) and albinius.lua:64–71,144–169. Added offer, decline and exchange after Last Lore. All six different parts required for one 24960, N:98,68,5. |
| 58 | OK | Crystal | Optional Forbidden Fruit 24966 once, achievement npc-callbacks/forbidden-fruit:5. |
| 59 | KEPT | Project | Compatibility expedition P:16173,16227,16963,17018 and npc-callbacks/questpc7-programmes:1751,1830,2123. docs/agents/tasks/backlog/q-forgotten.md:7 preserves it. Its alternate completion skips the Horror. |

## Encounter timing and source index

All six initial fights specify a 72,000 second entry cooldown. Fandom line 32 gives the general entry rule. Line 60 describes the Lloyd repeat interval from the kill. The entry timer does not track a later kill independently. The other limits below are the configured room limits. B also gives a five-minute exit window after a kill.

| Encounter | Minutes | Local | Crystal 201189f8 script under data-global/scripts/quests/forgotten_knowledge |
|---|---:|---|---|
| Lloyd | 10 | P:16590, R:1544 | actions_lloyd.lua, creaturescripts_lloyd_preparedeath.lua, creaturescripts_energy_prism.lua, creaturescripts_energy_prism_death.lua |
| Tenebris | 30 | B:2701–2703 | actions_lady_tenebris.lua |
| Frozen Horror | 17 | B:2412–2414 | actions_frozen_horror.lua, creaturescripts_dragon_egg.lua, creaturescripts_melting_death.lua |
| Thorn Knight | 30 | B:13846–13848 | actions_the_thorn_knight.lua, creaturescripts_possessed_tree.lua, creaturescripts_thorn_knight_death.lua |
| Dragonking | 17 | B:15187–15189 | actions_dragonking_zyrtarch.lua, creaturescripts_corrupted_soul.lua, creaturescripts_soulcatcher_summon.lua, movements_dragonking_vortex.lua |
| Time Guardian | 30 | B:14058–14060 | actions_the_time_guardian.lua, creaturescripts_time_guardian_health.lua |
| Last Lore Keeper | 30 | B:3012–3014 | actions_the_last_lore_keeper.lua, creaturescripts_bound_astral_power.lua, creaturescripts_astral_source.lua, creaturescripts_distorted_source.lua, creaturescripts_astral_glyph_death.lua |

Shared routing comes from movements_entrance_teleport.lua, movements_challenger.lua and creaturescripts_bosses_kill.lua. The NPC files under data-global/npc are albinius.lua, a_dragon_mother.lua, a_weakened_forest_fury.lua, ivalisse.lua and chalice.lua. The generated edits to P come from tools/content-schema/quest-authoring/questpc7_forgotten_programme.py:60–96.

## Production boundary

All paths here are relative to crates/gameplay. The quest identity, family membership, portal locations, quantities and timers are data. The exceptions and special routing found in production are as follows.

* quests/src/quest/npc_rules/questpc2_albinius_source.rs:7–9,36–37 hard-codes the source revision 9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d, data-global/npc/albinius.lua and 1a476ee079849acee80dd99fb107ae5fd674c2d3c3343beed8002840d09cea18. These are source custody checks.
* dispatch-core/src/gameplay_transport/monster_profile_cycle/native_callbacks/tenebris.rs:29,45 selects oteryn:ability.spell.tenebris_ultimate.
* dispatch-monsters/src/gameplay_transport/source_death.rs:67,76,78 matches ThornKnightDeath, PossessedTree and CorruptedSoul. Creature IDs come from the death source table.
* content/src/content/native_w01_death_events_pin.rs:11,17,29,34,39,53,56,58,59,62–65 is a generated witness with the oteryn:creature. keys corrupted_soul, dragonking_zyrtarch, lady_tenebris, mounted_thorn_knight, possessed_tree, soul_of_dragonking_zyrtarch, the_blazing_time_guardian, the_enraged_thorn_knight, the_freezing_time_guardian, the_shielded_thorn_knight, the_time_guardian, thorn_minion and thorn_steed.
* quests/src/quest/death_objectives.rs:438–460 uses the predecessor centre and radius from kill-rule-bindings.json. The numeric radius is data. The quest key literal in published_quest_pins.rs:1944 is under cfg(test).
* dispatch-progression/src/gameplay_transport/imbuement.rs:303–307,916–929 and imbuement_unlocks.rs:4–13 use the tome flag, kill or alternative quest proof. They cannot enforce the seven post-kill shrine uses as written. The explicit boss-only and completion-only test starts at imbuement.rs:1090.
* dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:496–568 and dispatch-core/src/gameplay_transport/encounter_phases/shared_deaths.rs:76–85 check the timed world gate and player credit before movement. quests/src/quest/death_objectives.rs:585–603 reads the persisted counts.

* dispatch-core/src/gameplay_transport/encounter_phases.rs:875–888 and grizzly_kills.rs:260–282,438–445 replace the original list of recipients for a terminal Rebirth death. quests/src/quest/native_kills.rs:257–266 reads phase settlements from the counter table. The ordinary death rule remains available outside the encounter.

## Scope of proof

The dispatch test uses real callbacks on a constructed placement fixture. It supplies Premium, carried tomes and feathers, replica actors and movement between distant locations. It drives the NPC commands, STEP, USE and production damage and kill handling. It does not establish full World walkability, natural respawn, multiplayer handling, the other six fights or the missing shrine step. The old journey at questpc7_forgotten_story_fixtures.rs:576–579 seeds shrine knowledge, and lines 643–715 take the separate programme route.

The unchanged assertion for Lloyd's first-kill flag failed again on the pre-fix binary in 154.15 s. On 742925ca3, the test supplied 10 tomes and 100 feathers to cover both payments and refusals. It checked early refusal, paid 5 tomes and 50 feathers, refused both replays without charging, crossed the violet portal, refused the closed gate, activated both mechanisms, earned 5 + 5 kills and crossed the gate. Lloyd survived each of the four prism cycles. His terminal death persisted the 1 flag required for families 5, 10, 17 and 24. The test reads that mapping from U. It does not apply an imbuement.

PostgreSQL dispatch shard 5/48 with separate unit tests, exact case only

```text
FORGOTTEN_KNOWLEDGE POSTGRES_STARTED version=18.6 (Debian 18.6-1.pgdg13+2)
POSTGRES_CASE_COMPLETED forgotten-knowledge-energy duration=144.120876604s success=true
test gameplay_transport::monk_save::postgres_tests::quest_full_forgotten_knowledge_quest::albinius_to_lloyd ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1392 filtered out; finished in 144.12s
```

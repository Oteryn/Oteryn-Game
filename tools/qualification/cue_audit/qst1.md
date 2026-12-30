# Quest cues, first third

| PRESENT | DIFFERENT | MISSING | NO_ACTION | NOT_PLAYER | UNSURE | Total |
|---:|---:|---:|---:|---:|---:|---:|
| 613 | 123 | 282 | 116 | 24 | 0 | 1,158 |

Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8` through `forgotten_knowledge/movements_challenger.lua:61` inclusive. The first 950 of 2,850 hits in C path order expand into individual table entries and effect positions. Counts describe cues, so one crossed energy pattern contributes 28 rows.

Static review against Oteryn `bc1bfab206f7`. Item routing includes `connection/routing/use_item/from_memory.rs:8`, `item_use/from_memory.rs:112`, `connection/authority/composed.rs:2428` and reward publication in `quest_tool_use.rs:1093`. Speech delivered as text counts as DIFFERENT.

Second pass resolved 322 rows. Of these, 164 are new gaps. NO_ACTION cites the binding or registration boundary checked when no publisher exists.

## Publication and recheck

- Quest feedback reaches system chat via K/chat_intent.rs:343, crates/protocol-oteryn/src/chat.rs:625 and crates/client-ui/src/features/0007-chat/view.rs:169. Advance messages use crates/session/src/server_messages.rs:42.
- Boss effects reach Q/encounter_phases/stage.rs:92. Map magic uses crates/protocol-oteryn/src/native_map_cues.rs:42 and crates/client-ui/src/features/0350-item-effects/protocol.rs:4.
- Rechecked the six original groups of ten or more. Latch exit magic does not cover the start pattern. Document lever scenes run on success. Encounter movement flashes only the landing. Tell queues feedback while Say and Cry publish speech.
- Corrected two findings within those groups. Carrot UID 2241 flashes through its native binding, leaving UID 2242 missing. Occupied boss rooms use display names via C/court_warlock.rs:669 and C/encounter/occupied.rs:25 before the generic fallback. Both groups still have gaps.

## Missing and different cues

New counts only former UNSURE rows. TSV line numbers include the header. Each row identifies the change site for a group. Full paths and observed replacements are in the TSV.

Under `crates/gameplay/dispatch-*/src/gameplay_transport/`, Q means quests, K core, T monsters and L movement/loop_move. C means Q/quest_callbacks and data means content/quests.

| Rows | New | Cause | Change site | TSV lines |
|---:|---:|---|---|---|
| 31 | – | Lord of Elements latch skips the energy pattern and ZOOOOOOOM, then sends warnings as text | `C/shared_latch.rs:212`, `C/shared_latch.rs:104`, `C/shared_latch.rs:173` | 740-770 |
| 26 | 7 | Teleport callbacks omit arrival or additional effects | `C/execute.rs:4154` | 4, 99, 322-323, 527, 621, 635, 637, 661-662, 700, 716-717, 719-720, 772, 784, 800, 811, 828-829, 1017, 1023-1024, 1037-1038 |
| 18 | – | Document levers lack specific refusals | `C/execute.rs:3446` | 676-678, 680-682, 684-686, 688-690, 692-694, 696-698 |
| 16 | – | Encounter transfer emits only teleport 11 at arrival | `C/encounter.rs:2737` | 550-551, 907, 913, 918, 922, 937, 941, 957, 1074, 1081, 1085, 1092, 1123, 1127, 1130 |
| 15 | 1 | BossAction::Tell routes boss speech to text feedback | `T/monster_ai_cycle.rs:899` | 70, 89, 376-379, 954, 1125, 1137-1142, 1154 |
| 13 | 1 | Occupied room handler substitutes named system feedback | `C/encounter.rs:619` | 547, 804, 813-815, 906, 912, 917, 921, 936, 940, 956, 1080 |
| 13 | 13 | Feaster portal refusals lack return effects and capacity or wait messages | `Q/quest_callbacks.rs:1262` | 801, 803, 805-809, 812, 816, 820-823 |
| 9 | – | Julius map sends speech as text | `C/execute.rs:3446`, `C/execute.rs:4223` | 268-276 |
| 8 | 8 | Chest claims lack success or failure replies | `C/execute.rs:4223`, `C/execute.rs:3446` | 616-620, 924-926 |
| 8 | 8 | Altar spawns omit magic on charged and summon tiles | `L/elemental_arrival.rs:221` | 787-794 |
| 8 | 8 | Habitat lever refusal uses text instead of speech | `C/execute.rs:3446` | 862, 866, 870, 874, 878, 882, 886, 890 |
| 8 | 8 | Habitat basin reset flash runs immediately | `C/scripts.rs:445` | 865, 869, 873, 877, 881, 885, 889, 893 |
| 7 | – | Success feedback uses alternate wording | `C/execute.rs:4223` | 307, 415, 470, 725, 944, 1097, 1099 |
| 7 | – | Demon Oak square sequence advances silently | `C/execute.rs:4196` | 638-644 |
| 7 | – | Party admission drops station feedback and magic | `C/execute.rs:2277` | 645-648, 728-730 |
| 7 | – | Sequence failure ejects spectators without individual cues | `C/puzzle.rs:174` | 894-895, 897-899, 901-902 |
| 6 | – | Children of the Revolution uses rewritten speech | `C/execute.rs:4196` | 309, 317-319, 321, 325 |
| 6 | – | Rejected movement lacks return effects | `Q/quest_callbacks.rs:1262` | 324, 799, 1021-1022, 1035, 1039 |
| 6 | 6 | Oak returns lack magic and specific replies | `Q/quest_callbacks.rs:1262` | 629-634 |
| 6 | 6 | Boss room cooldown rejection skips party wait text | `C/entry_cooldowns.rs:72` | 1073, 1079, 1084, 1122, 1126, 1129 |
| 6 | – | Bloom tile changes lack opening and reset effects | `C/puzzle.rs:63` | 1100-1102, 1109-1111 |
| 6 | 6 | Lloyd rebirth omits prism and refocus cues | `K/encounter_phases/rebirth.rs:187` | 1143-1148 |
| 5 | – | Cake bites return without speech or specific refusals | `Q/cake_event.rs:578` | 7-11 |
| 5 | 5 | Vampire deployment drops dialogue and effects | `C/encounter.rs:1257` | 265-267, 280, 282 |
| 5 | 5 | Overlord objectives omit kill speech | `Q/quest_kill_objectives.rs:88` | 779-783 |
| 5 | 5 | Possessed tree summons omit destruction cues | `K/source_death/death_scripts.rs:223` | 1149-1153 |
| 4 | 4 | Ratmiral relocations omit flashes | `K/encounter_phases/boss_room.rs:1765` | 63, 69, 73-74 |
| 4 | – | Realm trial bindings replace dialogue | `data/world-callbacks/m07-realm-trial.json:296`, `data/world-callbacks/m07-realm-trial.json:225`, `data/world-callbacks/m07-realm-trial.json:212`, `data/world-callbacks/m07-realm-trial.json:262` | 299, 302-303, 306 |
| 4 | 4 | Boss portal creation and expiry omit magic | `K/encounter_phases/boss_room.rs:1223`, `K/encounter_phases/boss_room.rs:1419` | 562-563, 969, 979 |
| 4 | – | Tool success reply replaces donor speech or wording | `Q/quest_tool_use.rs:239` | 665, 667, 671, 834 |
| 4 | – | Tool rewards omit magic effects | `Q/quest_tool_use.rs:1094` | 669, 673, 1069, 1072 |
| 4 | – | Party transfer substitutes departure puff | `C/party_transfer.rs:296` | 731-734 |
| 4 | – | Encounter level check uses alternate reply | `C/encounter.rs:1599` | 802, 817-819 |
| 4 | – | Smoke anchored to lever instead of player | `C/execute.rs:4134` | 845-848 |
| 4 | – | Repeat sacrifice sends speech as text | `Q/quest_callbacks.rs:2678` | 927-930 |
| 3 | – | Horn interaction uses alternate replies | `C/execute.rs:4221` | 112, 114, 116 |
| 3 | – | Tool rewards omit limit and duplicate refusals | `Q/quest_tool_use.rs:876` | 164, 670, 674 |
| 3 | 3 | Crystal checks lack an item-specific reply | `Q/quest_callbacks.rs:1266` | 203, 213, 253 |
| 3 | – | Successful claims lack feedback | `C/execute.rs:4223` | 256, 261, 577 |
| 3 | – | Repeat claims lack failure messages | `C/execute.rs:3446` | 257, 260, 546 |
| 3 | – | Energy fence bindings replace dialogue | `data/world-callbacks/r4_cults_of_tibia.json:1705`, `data/world-callbacks/r4_cults_of_tibia.json:1719`, `data/world-callbacks/r4_cults_of_tibia.json:1876` | 391, 393-394 |
| 3 | 3 | Endurance tables omit expiry messages | `C/endurance.rs:38` | 404, 434-435 |
| 3 | 3 | Energy exits lack locked refusal | `Q/quest_callbacks.rs:1266` | 524-526 |
| 3 | – | Rejected movement lacks refusal message | `Q/quest_callbacks.rs:1266` | 798, 1036, 1040 |
| 3 | 3 | Pale gate never names outstanding bosses | `Q/quest_callbacks.rs:1266` | 825-827 |
| 3 | 3 | Unwelcome encounter omits spawn and death flashes | `C/encounter.rs:1224` | 830-832 |
| 3 | 3 | Recent challenge lacks a separate wait warning | `C/encounter.rs:1510` | 911, 920, 1078 |
| 3 | 3 | Active gems lack refusal flashes | `C/execute.rs:846` | 1009, 1026, 1041 |
| 2 | 2 | Barrel damage lacks explosion cues | `crates/gameplay/encounters/src/bosses/rum_barrel/native_death.rs:40` | 75-76 |
| 2 | 2 | Galthen USE refusals lack return magic | `Q/quest_callbacks.rs:3119` | 97, 106 |
| 2 | 2 | Drunk check rejects before speech | `C/execute.rs:428` | 118, 123 |
| 2 | 2 | No specific capacity warning on grant failure | `C/execute.rs:3446` | 172, 264 |
| 2 | 2 | Range omits dummy and starting puffs | `C/scripts.rs:445` | 233-234 |
| 2 | 2 | Realm lever omits key and wait refusals | `C/execute.rs:3446` | 296-297 |
| 2 | – | Realm travel skips departure magic | `C/execute.rs:3960` | 300, 304 |
| 2 | 2 | Cult levers lack full-room response | `C/encounter.rs:1510` | 329, 331 |
| 2 | – | Actor checks use alternate refusals | `C/script_actors.rs:786` | 416, 422 |
| 2 | 2 | Ravager death omits portal effects | `data/native-death-bindings/dark-trails.json:26` | 564-565 |
| 2 | 2 | Deepling boss transfers lack splash | `C/execute.rs:4154` | 597-598 |
| 2 | – | Demon Helmet portal lacks tile magic | `C/execute.rs:4186` | 599-600 |
| 2 | – | Offering failure toggles lever silently | `C/execute.rs:3452` | 649-650 |
| 2 | – | Exchange omits target magic | `C/execute.rs:4134` | 724, 935 |
| 2 | – | Machine switches lack ON/OFF speech | `C/execute.rs:4196` | 773-774 |
| 2 | – | Corpse claim sends speech as text | `C/corpse_rewards.rs:198` | 796-797 |
| 2 | 2 | Shatterer lever state omits cancel text | `K/encounter_phases/boss_room.rs:1934` | 949, 955 |
| 2 | 2 | Habitat entry omits timer denial | `data/world-callbacks/r4_ferumbras_ascension.json:1248` | 1029-1030 |
| 2 | 2 | Seal cooldown checks lack return magic | `C/script_actors.rs:815` | 1046, 1051 |
| 2 | 2 | Seal cooldown replies use alternate system text | `C/script_actors.rs:786` | 1047, 1052 |
| 2 | 2 | Flower timer flashes the player instead of the item | `C/script_actors.rs:815` | 1054, 1059 |
| 1 | – | Lion statue uses a different flower reminder | `data/authored-bindings/m03-25-years-time-machine.json:1377` | 2 |
| 1 | – | Time machine uses alternate travel text | `data/authored-bindings/m03-25-years-time-machine.json:72` | 5 |
| 1 | 1 | Lord Retro outfit lacks unlock text | `crates/gameplay/encounters/src/bosses/crystal_deaths/crystal_death_composition.rs:356` | 6 |
| 1 | – | Regeneration refresh skips login reminder | `Q/cake_event.rs:91` | 39 |
| 1 | 1 | Ratmiral outfit lacks congratulations | `data/native-death-bindings/quest-batch3-c-rascoohan_outfits_quest.json:1` | 71 |
| 1 | – | Erayo warning goes to feedback | `C/erayo.rs:89` | 110 |
| 1 | – | Extractor lacks unready-body failure reply | `Q/quest_tool_use.rs:1139` | 148 |
| 1 | – | Ear entry combines flashes | `C/scripts.rs:445` | 222 |
| 1 | 1 | Minion lifetime expires silently | `K/encounter_phases/boss_room.rs:2349` | 239 |
| 1 | 1 | Versperoth repeat wait lacks speech | `K/encounter_phases/boss_room.rs:1934` | 243 |
| 1 | 1 | Cult lever omits positional geyser speech | `K/encounter_phases/boss_room.rs:2088` | 328 |
| 1 | 1 | Guilt omits the second puff | `K/encounter_phases/boss_room.rs:2169` | 357 |
| 1 | 1 | Cults timer substitutes a named wait | `C/script_actors.rs:786` | 388 |
| 1 | 1 | Ice exit omits warmth message | `C/execute.rs:4223` | 407 |
| 1 | – | Soul absorption has alternate text | `data/mechanic-tables/r4_script_cults.json:633` | 452 |
| 1 | 1 | Shargon uses generic minimum party reply | `C/encounter.rs:2010` | 548 |
| 1 | – | Helmet response sends speech as text | `C/execute.rs:4223` | 572 |
| 1 | 1 | Sanctuary lacks rediscovery reply | `C/execute.rs:3446` | 576 |
| 1 | 1 | Oak wave guard lacks monster refusal | `C/wave.rs:196` | 601 |
| 1 | 1 | Oak victory uses alternate text | `C/execute.rs:4223` | 602 |
| 1 | 1 | Exhausted Oak part lacks puff | `C/execute.rs:4092` | 603 |
| 1 | 1 | Startup transform lacks flower flash | `C/execute.rs:1330` | 726 |
| 1 | 1 | Poltergeist unlock wording differs | `T/source_death/prepare_reward.rs:79` | 833 |
| 1 | – | Scroll binding changes wording | `data/npc-callbacks/rift-runner.json:38` | 909 |
| 1 | 1 | Ooze split omits announcement | `K/source_death/death_scripts.rs:208` | 971 |
| 1 | 1 | Habitat return flashes the player | `Q/quest_callbacks.rs:1262` | 1032 |
| 1 | 1 | Element seal lacks progress refusal flash | `Q/quest_callbacks.rs:1262` | 1049 |
| 1 | 1 | Portrait exchange uses different text | `Q/quest_tool_use.rs:1093` | 1083 |
| 1 | – | Lantern binding changes wording | `data/mechanic-tables/r4_script_forgotten.json:420` | 1090 |
| 1 | 1 | Lloyd lacks a party wait reply | `C/encounter.rs:1224` | 1091 |
| 1 | – | Active tree returns generic denial | `C/execute.rs:846` | 1107 |

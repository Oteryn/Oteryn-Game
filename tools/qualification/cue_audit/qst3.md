# Quest cue audit, third slice

| Status | Rows |
|---|---:|
| PRESENT | 491 |
| MISSING | 599 |
| DIFFERENT | 199 |
| NO_ACTION | 125 |
| NOT_PLAYER | 2 |
| UNSURE | 0 |

The 1,050 grep hits cover global hits 1,901–2,850 and 100 Crystal hits at `201189f871d23597b82caf88fd611454a2ddefb8`. The 1,416 rows include the 15 ordered lever messages in each tree. Equivalent map variants count separately.

## Gaps by cause

New counts the 671 rows previously outside MISSING and DIFFERENT. TSV lines include the header. The last column gives a first edit location for each family. The TSV identifies individual owners. Shared bindings represent the family when every variant lacks the same field.

| Cause | Rows | New | TSV lines | First edit location |
|---|---:|---:|---|---|
| Reward granted without feedback | 85 | 85 | 15, 25–35, 107, 147–154, 178–180, 186–205, 239–241, 246–247, 397–406, 653, 734, 760, 779–780, 838–839, 844–845, 974–978, 1092–1093, 1095, 1311–1319 | `content/quests/questl2-djinn-world.json:97` |
| Missing teleport effects | 84 | 78 | 168–169, 171–172, 175–176, 207, 220, 225–227, 229, 281, 285–286, 297, 300–301, 303, 305, 309, 311–314, 321, 327, 331–333, 335–336, 339–340, 369, 396, 419, 461, 480–481, 491–495, 505–506, 511–512, 530–533, 551, 563–564, 575, 580, 659–660, 678, 895, 907, 910, 934–939, 951, 990, 1008–1011, 1020, 1179, 1275, 1277, 1279, 1281, 1283, 1326 | `content/quests/world-callbacks.json:8536` |
| Missing use effects | 82 | 67 | 72, 84, 93–94, 96, 130–132, 138, 155–156, 158–162, 170, 173, 254, 256, 258, 261, 263, 268, 270, 272, 276, 278, 284, 287, 307–308, 338, 384, 394–395, 453, 456, 459, 473, 475–476, 478, 482, 486–487, 502–503, 535–536, 550, 574, 648, 673–674, 906, 909, 912, 914, 924, 932–933, 981, 991, 993, 1060, 1085, 1091, 1111, 1157–1158, 1160–1161, 1172, 1174, 1176, 1182–1183, 1197, 1201, 1260, 1284 | `content/quests/world-callbacks/dream-courts.json:6223` |
| Inquisition portal transfers omit destination speech | 62 | 0 | 420–450, 1327–1357 | `content/quests/world-callbacks/inquisition-wards.json:5` |
| Speech routed to text feedback | 52 | 52 | 23, 54–56, 157, 237, 302, 304, 306, 329, 337, 341, 371, 373, 375, 377, 379, 381, 383, 392, 452, 454, 458, 460, 462–464, 501, 891–894, 896, 982, 989, 992, 1017, 1034, 1048, 1065, 1084, 1132–1133, 1143, 1156, 1159, 1162, 1170, 1184, 1196, 1209–1210 | `content/quests/world-callbacks/dream-courts.json:8672` |
| Unconfigured refusal feedback | 47 | 47 | 39, 65, 73, 75, 174, 177, 182, 224, 228, 245, 282–283, 298, 455, 469, 547, 569, 585, 687–688, 691, 710, 713, 732, 761, 766, 778, 800, 802, 833, 887, 901, 928–929, 1014, 1049, 1064, 1087–1088, 1119, 1123, 1140, 1185, 1207, 1232, 1235, 1257 | `content/quests/world-callbacks/dream-courts.json:7903` |
| Replacement success text | 45 | 38 | 2, 4, 7, 11–12, 18–19, 134, 457, 525–526, 689–690, 708, 714, 725, 731, 733, 749, 759, 777, 785, 799, 801, 803, 805, 807, 819–820, 826, 831, 841, 897, 904, 986, 994–996, 1109, 1124–1127, 1208, 1259 | `content/quests/world-callbacks/cursed-crystal.json:332` |
| Missing action feedback | 44 | 40 | 63, 66, 68, 85, 97–99, 183–184, 230–232, 238, 250, 252–253, 255, 257, 259–260, 262, 264–266, 269, 271, 273, 275, 277, 279–280, 334, 474, 477, 479, 504, 588, 905, 908, 1216–1218, 1273–1274 | `content/quests/world-callbacks/dream-courts.json:6278` |
| Replacement failure text | 26 | 23 | 3, 5, 299, 310, 342, 364, 366, 391, 618, 624, 809, 911, 952, 987, 1026–1029, 1071, 1094, 1100, 1103, 1122, 1258, 1384, 1390 | `content/quests/world-callbacks/cursed-crystal.json:332` |
| Arena match transitions omit feedback | 20 | 20 | 467–468, 489–490, 1236–1240, 1242–1252 | `content/quests/world-callbacks/the-new-frontier-arena.json:58` |
| Missing empty chest feedback | 19 | 19 | 139–146, 181, 185, 242, 407, 735, 750, 781, 840, 846, 1063, 1320 | `content/quests/world-callbacks.json:7754` |
| Throne absorption uses rewritten speech or effects | 18 | 0 | 629, 632, 637–643, 1394, 1399, 1401–1407 | `content/quests/shared-access-callbacks.json:5436` |
| Missing refused step effects | 16 | 16 | 208–209, 211–212, 214–215, 415, 417, 1098–1099, 1101–1102, 1104–1105, 1322, 1324 | `content/quests/world-callbacks/the-first-dragon.json:547` |
| Missing encounter speech | 15 | 15 | 213, 216, 219, 320, 409, 513, 522, 528, 555, 557, 559–562, 1299 | `content/quests/world-callbacks/the-first-dragon.json:547` |
| Missing departure effects | 15 | 15 | 217, 471, 508–509, 524, 810, 813, 829, 834, 836, 842, 1096, 1212, 1220, 1233 | `content/quests/world-callbacks/the-first-dragon.json:547` |
| Missing player speech | 13 | 8 | 386, 590–591, 614, 1018, 1167, 1173, 1175, 1177, 1180–1181, 1229, 1380 | `content/quests/world-callbacks/ice-islands-seals.json:5` |
| Encounter phase omits script cues | 12 | 12 | 109–112, 125, 127–128, 206, 221–223, 554 | `content/quests/world-callbacks/r4_boss_fights.json:1145` |
| Different destination effect | 11 | 11 | 164, 510, 622–623, 625, 667, 1128, 1234, 1388–1389, 1391 | `content/quests/world-callbacks.json:7395` |
| Rookie Guard interactions omit cues | 11 | 11 | 709, 729, 762–765, 804, 806, 812, 818, 821 | `content/quests/world-callbacks/q115-rookie-guard.json:457` |
| Generic skull viewpoint speech | 11 | 11 | 1145–1155 | `content/quests/world-callbacks/unnatural-selection-journey.json:50` |
| Missing refusal effects | 8 | 8 | 515, 517, 519, 521, 582–584, 1015 | `content/quests/world-callbacks.json:12485` |
| Cancel routed to text feedback | 7 | 7 | 58, 507, 922, 953, 973, 1061, 1120 | `content/quests/mechanic-tables/r4_dream_courts_scripts.json:1042` |
| Demon Oak squares omit lure speech | 7 | 7 | 1285–1291 | `content/quests/world-callbacks.json:3616` |
| Missing carried tool effects | 6 | 6 | 105, 135–137, 249, 1171 | `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_tool_use.rs:239` |
| Encounter spawn effects omitted | 6 | 6 | 537–538, 552–553, 556, 558 | `content/quests/world-callbacks.json:12746` |
| Jump trail uses effect 2 | 6 | 6 | 1134–1139 | `content/quests/world-callbacks/troll-sabotage.json:161` |
| Occupied encounter feedback | 5 | 5 | 210, 825, 913, 988, 1106 | `content/quests/world-callbacks/the-first-dragon.json:547` |
| Drume skirmish feedback | 5 | 5 | 514, 516, 518, 520, 529 | `content/quests/world-callbacks.json:12485` |
| Rookie Guard encounter recovery | 5 | 5 | 822–824, 827, 832 | `content/quests/world-callbacks/q115-rookie-guard.json:1677` |
| Hoard description substitutions | 4 | 4 | 288, 290, 292–293 | `content/quests/hoard-treasures.json:3` |
| Wagon changes omit smoke | 4 | 4 | 316–319 | `content/quests/world-callbacks/beregar-railway.json:4657` |
| Inquisition portal refusal speech | 4 | 4 | 416, 418, 1323, 1325 | `content/quests/world-callbacks/inquisition-wards.json:31` |
| Stag surface cycle lacks effects | 4 | 4 | 576–579 | `crates/gameplay/dispatch-quests/src/gameplay_transport/world_respawns/night_cycle.rs:57` |
| Shrine progress has no presentation | 4 | 4 | 1030–1033 | `content/quests/world-callbacks.json:13716` |
| Carried recipes omit crafting feedback | 4 | 4 | 1192–1195 | `content/quests/carried-recipes.json:265` |
| Telescope changes the first sighting phrase | 3 | 0 | 347–349 | `content/quests/native-facts/sea-serpent.json:19` |
| Missing throne rejection effect | 3 | 3 | 630, 644, 1408 | `content/quests/shared-access-callbacks.json:5436` |
| Throne rejection text | 3 | 0 | 631, 645, 1409 | `content/quests/shared-access-callbacks.json:5436` |
| Library boss cleanup omits cues | 3 | 3 | 917–919 | `content/quests/world-callbacks/q115-secret-library.json:299` |
| Asura portal messages absent | 3 | 3 | 955, 957, 960 | `content/quests/world-callbacks/r4_secret_library_asuras.json:113` |
| Keeper interaction omits cues | 3 | 3 | 1198–1200 | `content/quests/world-callbacks/r4_wrath_of_the_emperor.json:5` |
| Demon Oak entry refusals | 3 | 3 | 1276, 1278, 1280 | `content/quests/world-callbacks/demon-oak.json:19` |
| Changed use effect | 2 | 2 | 51, 1166 | `crates/gameplay/dispatch-quests/src/gameplay_transport/encounter_phases/timed.rs:130` |
| Ritual speech rewritten | 2 | 2 | 388–389 | `content/quests/world-callbacks/ice-islands-ritual.json:5` |
| Changed player speech | 2 | 1 | 1117, 1165 | `content/quests/world-callbacks/tibia-tales.json:49` |
| Dive uses effect 53 | 2 | 2 | 1141–1142 | `content/quests/world-callbacks/troll-sabotage.json:57` |
| Crate disguise omits patrol speech | 2 | 2 | 1224–1225 | `content/quests/shared-reward-callbacks.json:11825` |

## Recheck of the three original groups with at least ten rows

* All 62 Inquisition transfers supply destinations without destination speech. Neither the callback speech field nor a separate speech override supplies the words.
* All 18 throne differences remain. Four use effect 6 in place of FIREAREA 7 on Infernatil and Ashfalor. Fourteen rewrite the spoken words.
* Of 16 missing use effects, 15 remain. The Port Hope ward uses `content/quests/mechanic-tables/r4_dream_courts_forms.json` and publishes through `quest_callbacks/scripts.rs:445`.

## Static publication trace

Under `crates/gameplay/dispatch-quests/src/gameplay_transport/`, `quest_callbacks.rs:2347` and `:4030` select use and movement callbacks. Rejected steps can return feedback at `:1266`. In `quest_callbacks/execute.rs`, check failure at 3446, departure at 3956, effects at 4134, 4154 and 4186, speech at 4196 and system text at 4223. Separate scripts publish effects, text and speech at `quest_callbacks/scripts.rs:445–455`.

The carried classifier at `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:112` handles food, potions and fluids. Food speech at `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:347` does not supply missing quest speech.

Under `crates/gameplay/dispatch-core/src/gameplay_transport/`, compare system feedback at `chat_intent.rs:175` with actor speech at `chat_intent/item_actions.rs:174`. Readers at `crates/session/src/guild_chat.rs:74–82` and `crates/session/src/presentation.rs:278` consume chat and map events. Map cue decoding uses `crates/protocol-oteryn/src/native_map_cues.rs:15–26`. No client event is inferred from unused text.

NO_ACTION records a missing equivalent in the examined dispatch and binding families. Its reference points to the selector or nearest related action. This static comparison does not verify live map placement or rendering.

# Quest cues, first third

| PRESENT | DIFFERENT | MISSING | NO_ACTION | NOT_PLAYER | UNSURE | Total |
|---:|---:|---:|---:|---:|---:|---:|
| 569 | 92 | 149 | 6 | 20 | 322 | 1,158 |

Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8` through `forgotten_knowledge/movements_challenger.lua:61` inclusive. The first 950 of 2,850 hits in C path order expand into individual table entries and effect positions. Counts describe cues, so one crossed energy pattern contributes 28 rows.

Static review against Oteryn `bc1bfab206f7`. Item routing includes `connection/routing/use_item/from_memory.rs:8`, `item_use/from_memory.rs:112`, `connection/authority/composed.rs:2428` and reward publication in `quest_tool_use.rs:1093`. Speech delivered as text counts as DIFFERENT. UNSURE includes unresolved routes and conditional branches and is excluded below.

## 241 missing or different cues

TSV lines count the header as line 1. Paths abbreviate `crates/gameplay/dispatch-quests/src/gameplay_transport/` as Q and its `quest_callbacks/` directory as C. For configurable cues the handler identifies where to trace the binding. The TSV gives individual triggers and observed replacements.

| Rows | Cause | Change site | TSV lines |
|---:|---|---|---|
| 31 | Lord of Elements latch skips the energy pattern and ZOOOOOOOM, then sends warnings as text | `C/shared_latch.rs:212`, `C/shared_latch.rs:104`, `C/shared_latch.rs:173` | 740-770 |
| 19 | Teleport callbacks omit arrival or additional effects | `C/execute.rs:4154` | 4, 99, 322-323, 527, 621, 635, 700, 719-720, 772, 784, 800, 828-829, 1023-1024, 1037-1038 |
| 18 | Document levers lack specific refusals | `C/execute.rs:3446` | 676-678, 680-682, 684-686, 688-690, 692-694, 696-698 |
| 16 | Encounter transfer emits only teleport 11 at arrival | `C/encounter.rs:2737` | 550-551, 907, 913, 918, 922, 937, 941, 957, 1074, 1081, 1085, 1092, 1123, 1127, 1130 |
| 14 | BossAction::Tell routes boss speech to text feedback | `crates/gameplay/dispatch-monsters/src/gameplay_transport/monster_ai_cycle.rs:899` | 70, 89, 376-379, 954, 1137-1142, 1154 |
| 12 | Occupied room handler substitutes generic or text feedback | `C/encounter.rs:619` | 547, 804, 813-815, 906, 912, 917, 921, 936, 940, 956 |
| 9 | Julius map sends speech as text | `C/execute.rs:4223`, `C/execute.rs:3446` | 268-276 |
| 7 | Success feedback uses alternate wording | `C/execute.rs:4223` | 307, 415, 470, 725, 944, 1097, 1099 |
| 7 | Demon Oak square sequence advances silently | `C/execute.rs:4196` | 638-644 |
| 7 | Party admission drops station feedback and magic | `C/execute.rs:2277` | 645-648, 728-730 |
| 7 | Sequence failure ejects spectators without individual cues | `C/puzzle.rs:174` | 894-895, 897-899, 901-902 |
| 6 | Children of the Revolution uses rewritten speech | `C/execute.rs:4196` | 309, 317-319, 321, 325 |
| 6 | Rejected movement lacks return effects | `Q/quest_callbacks.rs:1262` | 324, 799, 1021-1022, 1035, 1039 |
| 6 | Bloom tile changes lack opening and reset effects | `C/puzzle.rs:63` | 1100-1102, 1109-1111 |
| 5 | Cake bites return without speech or specific refusals | `Q/cake_event.rs:578` | 7-11 |
| 4 | Realm trial bindings replace dialogue | `content/quests/world-callbacks/m07-realm-trial.json:296`, `content/quests/world-callbacks/m07-realm-trial.json:225`, `content/quests/world-callbacks/m07-realm-trial.json:212`, `content/quests/world-callbacks/m07-realm-trial.json:262` | 299, 302-303, 306 |
| 4 | Tool success reply replaces donor speech or wording | `Q/quest_tool_use.rs:239` | 665, 667, 671, 834 |
| 4 | Tool rewards omit magic effects | `Q/quest_tool_use.rs:1094` | 669, 673, 1069, 1072 |
| 4 | Smoke anchored to lever instead of player | `C/execute.rs:4134` | 845-848 |
| 4 | Party transfer substitutes departure puff | `C/party_transfer.rs:296` | 731-734 |
| 4 | Encounter level check uses alternate reply | `C/encounter.rs:1599` | 802, 817-819 |
| 4 | Repeat sacrifice sends speech as text | `Q/quest_callbacks.rs:2678` | 927-930 |
| 3 | Horn interaction uses alternate replies | `C/execute.rs:4221` | 112, 114, 116 |
| 3 | Tool rewards omit limit and duplicate refusals | `Q/quest_tool_use.rs:876` | 164, 670, 674 |
| 3 | Successful claims lack feedback | `C/execute.rs:4223` | 256, 261, 577 |
| 3 | Repeat claims lack failure messages | `C/execute.rs:3446` | 257, 260, 546 |
| 3 | Energy fence bindings replace dialogue | `content/quests/world-callbacks/r4_cults_of_tibia.json:1705`, `content/quests/world-callbacks/r4_cults_of_tibia.json:1719`, `content/quests/world-callbacks/r4_cults_of_tibia.json:1876` | 391, 393-394 |
| 3 | Rejected movement lacks refusal message | `Q/quest_callbacks.rs:1266` | 798, 1036, 1040 |
| 2 | Realm travel skips departure magic | `C/execute.rs:3960` | 300, 304 |
| 2 | Machine switches lack ON/OFF speech | `C/execute.rs:4196` | 773-774 |
| 2 | Actor checks use alternate refusals | `C/script_actors.rs:786` | 416, 422 |
| 2 | Demon Helmet portal lacks tile magic | `C/execute.rs:4186` | 599-600 |
| 2 | Offering failure toggles lever silently | `C/execute.rs:3452` | 649-650 |
| 2 | Exchange omits target magic | `C/execute.rs:4134` | 724, 935 |
| 2 | Corpse claim sends speech as text | `C/corpse_rewards.rs:198` | 796-797 |
| 1 | Lion statue uses a different flower reminder | `content/quests/authored-bindings/m03-25-years-time-machine.json:1377` | 2 |
| 1 | Time machine uses alternate travel text | `content/quests/authored-bindings/m03-25-years-time-machine.json:72` | 5 |
| 1 | Regeneration refresh skips login reminder | `Q/cake_event.rs:91` | 39 |
| 1 | Erayo warning goes to feedback | `C/erayo.rs:89` | 110 |
| 1 | Extractor lacks unready-body failure reply | `Q/quest_tool_use.rs:1139` | 148 |
| 1 | Ear entry combines flashes | `C/scripts.rs:445` | 222 |
| 1 | Helmet response sends speech as text | `C/execute.rs:4223` | 572 |
| 1 | Soul absorption has alternate text | `content/quests/mechanic-tables/r4_script_cults.json:633` | 452 |
| 1 | Scroll binding changes wording | `content/quests/npc-callbacks/rift-runner.json:38` | 909 |
| 1 | Lantern binding changes wording | `content/quests/mechanic-tables/r4_script_forgotten.json:420` | 1090 |
| 1 | Active tree returns generic denial | `C/execute.rs:846` | 1107 |

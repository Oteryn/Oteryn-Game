# Quest cue audit, third slice

| Status | Rows |
|---|---:|
| PRESENT | 270 |
| DIFFERENT | 35 |
| MISSING | 93 |
| NO_ACTION | 0 |
| NOT_PLAYER | 0 |
| UNSURE | 990 |

1,050 call sites and 1,388 rows after expansion. Global hits 1,901–2,850 plus all 100 Crystal hits at `201189f871d23597b82caf88fd611454a2ddefb8`. Equivalent actions in the two map variants count separately.

## Confirmed gaps by cause

TSV line numbers include the header. Each row points to the affected binding. The last column gives the first binding to change.

| Cause | Rows | TSV lines | Binding |
|---|---:|---|---|
| Inquisition portal transfers omit destination speech | 62 | 420–450, 1313–1343 | `content/quests/world-callbacks/inquisition-wards.json:5` |
| Throne absorption uses rewritten speech or effects | 18 | 615, 618, 623–629, 1366, 1371, 1373–1379 | `content/quests/shared-access-callbacks.json:5436` |
| No magic effect on successful use | 16 | 24, 72, 138, 156, 162, 268, 276, 278, 453, 459, 1071, 1158, 1160, 1162, 1168, 1187 | `content/quests/world-callbacks/dream-courts.json:8672` |
| Replacement success text | 7 | 2, 4, 7, 11–12, 883, 1245 | `content/quests/world-callbacks/cursed-crystal.json:332` |
| Teleport destination effect omitted | 6 | 419, 461, 645, 664, 937, 1312 | `content/quests/world-callbacks/inquisition-wards.json:5` |
| No player speech on successful use | 5 | 600, 1159, 1161, 1163, 1167 | `content/quests/world-callbacks/r4_pits_of_inferno_route.json:526` |
| No feedback on successful use | 4 | 252, 275, 277, 279 | `content/quests/world-callbacks.json:10407` |
| Replacement failure text | 3 | 3, 5, 938 | `content/quests/world-callbacks/cursed-crystal.json:332` |
| Telescope changes the first sighting phrase | 3 | 347–349 | `content/quests/native-facts/sea-serpent.json:19` |
| Throne rejection uses text instead of speech | 3 | 617, 631, 1381 | `content/quests/shared-access-callbacks.json:5128` |
| Changed player speech | 1 | 1103 | `content/quests/world-callbacks/tibia-tales.json:49` |

## Scope and limits

The comparison is partial. UNSURE includes unresolved selectors, refusal branches and special encounter paths. A candidate reference alone does not establish publication. Some triggers give script IDs where the precise selector remains unresolved. Dynamic item names and player values use placeholders.

The carried-item classifier in `crates/gameplay/dispatch-items/src/gameplay_transport/item_use/from_memory.rs:112` accepts food, potions and fluids. Its food speech path in `crates/gameplay/dispatch/src/gameplay_transport/item_use/from_memory.rs:347` does not supply quest callback speech. The main callback publisher in `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs` reads magic at line 4115, teleport effects at 4147, player speech at 4193 and success messages at 4198. The gaps above generally require supplying the missing fields on the binding.

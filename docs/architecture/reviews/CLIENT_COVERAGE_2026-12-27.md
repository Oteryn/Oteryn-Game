# Desktop client coverage: mechanic, client test, e2e row

Static reading of 174b96ae, 2026-12-27. No test was run for this list.

COVERAGE: mechanic -> client test -> e2e row. Read-only; nothing in the worktree changed.
Base: /home/user/wt/hudpr at 174b96aef5f5ac85ccfd358b8f029ef7e3921674 (HEAD matched at start and at the end of reading). Static reading only: I ran no test and read no CI result.

ANSWER: Most mechanics have a client test and a server journey, but almost nothing joins the two. No scheduled or PR run drives the real client.

TOTALS (75 rows, best client class per row, counted by hand from the table)
- (a) parsing only: 0. (b) invented input/state: 18. (c) real caller or input path: 57.
- The (c) rows split into: 7 cP, 32 cW, 16 cS, 2 not settled (rows 17, 41).
  - cP = raw pointer/key/touch event through the input router.
  - cW = `Activate`/drag/value event fired at a production widget, queued command checked. It skips hit-testing, and the server state is usually invented. This is the weak form of (c).
  - cS = real client session loop with a scripted peer, usually no widget click.
- e2e: real client 4 rows (1, 2, 3, 59), manual dispatch only. Protocol-level client 63. None, none found or effectively none: 8 (5, 16, 44, 58, 69, 71, 74, 75).
- 12 rows cite an e2e row that is on the known-FAIL list (KF): 10, 11, 12, 14, 17, 18, 26, 27, 32, 48, 54, 59.
- Raw test counts (regex `#[test]`/`#[tokio::test`, misses macro-made tests): client-ui 984, apps/client/src 4701, apps/client/tests 254, client-runtime 91.

HOW THE E2E REALLY RUNS
- Real client: tools/qualification/full_stack/client/compose_client.sh:16 does login, snapshot, one step, logout, twice. `.github/workflows/full-stack-e2e.yml` adds the `client` suite only when `client_artifact_run_id` is given by hand; I found no workflow that builds that artifact. Nightly and labelled PRs run `portal` only.
- Even that run uses no mouse or keyboard: apps/client/src/bevy_shell/automation.rs triggers `Activate` and calls `play.view.arrow(direction)`.
- `.full` rows use `DevClientSession` (no window, not apps/client). `node-boot-qualification.yml` runs all of them nightly; PR/merge queue runs the journey groups plus row indexes 0-14.
- tools/qualification/node_boot/known_fail_rows.txt lists 32 `.full` rows whose failure does not fail the stage.
- `.client` rows are replays inside client lib tests, not real-client e2e. Without `E2E_ALL_CAPTURE_DIR` they use synthetic fixtures (read for W01a).

ABBREVIATIONS (under the worktree): BS=apps/client/src/bevy_shell, GU=BS/game_ui, F=apps/client/src/features, T=apps/client/tests, CP=apps/game-server/src/qualification/client_phases, W=CP/world.rs. P=protocol-level, KF=listed known FAIL, uv=unverified (part-read or inferred).

| # | mechanic | client test | e2e | gap |
|---|---|---|---|---|
| 1 | Login | c T/f_uilogin_browser_admission.rs:50 (part-read); cP BS/login/tests/text_input.rs:89 | real, compose_client.sh:16 | manual run only |
| 2 | Character/channel choice | cP BS/selection/picker_lifecycle_tests.rs:2 | real, same script | character preselected |
| 3 | Walk by key/touch | cP BS/input/hits/tests.rs:544 | real, one step; P CP/full_e2ef1.rs:78 | no key press in e2e |
| 4 | Click-to-walk | b F/0064-target-move/tests/play.rs:173 | P CP/full_e2ef1.rs:78 | mouse to route not joined |
| 5 | Own walk animation | b F/0502-actor-motion/tests/play.rs:54 | none | drawn motion vs server timing |
| 6 | Monster/NPC motion | b F/0502-actor-motion/tests/play.rs:262 | P W:1666 (W01a) | e2e checks positions only |
| 7 | Stairs, teleport | b F/0013-paced-movement/tests/play.rs:142 | P CP/full_e2ef1.rs:90 | floor redraw |
| 8 | Push creature/player | b F/0082-creature-push/tests/play.rs:20 uv | P CP/full_e2ef1.rs:94 | drag input |
| 9 | Doors, keys, rope, shovel | cS F/0011-world-interaction/tests/world_use_outcomes.rs:377 | P W:2079 (M06), W:2005 (M08) | mouse click |
| 10 | Attack by world click | b F/0011-world-interaction/tests/play.rs:61 | P KF W:1545 (C01) | calls the view, not the mouse |
| 11 | Attack from battle list | cW GU/hud/tests.rs:123 | P KF W:1545 | invented list |
| 12 | Action-bar spells | cW GU/actions/tests.rs:63 | P KF W:1566 (C04) | e2e not trusted |
| 13 | Crosshair spells | b F/local-cursor-spells/tests/play.rs:7 | P W:2012 (C18b) | aiming by mouse |
| 14 | Runes, use-with | cW GU/hud/tests.rs:845 | P KF W:1530 (C06) | e2e not trusted |
| 15 | Condition icons | b GU/hud/status_icons/tests.rs:332 | P W:2094 (C08) | real state to icon |
| 16 | Creature bars, names | b BS/creature_bars/tests.rs:10 | none | no e2e |
| 17 | Death, respawn | c uv F/local-death-respawn/tests/play.rs:7 | P KF CP/full_e2ef6.rs:180 (C20a-c) | e2e not trusted |
| 18 | Corpse, quick loot | cP BS/input/hits/tests.rs:160 | P KF CP/full_e2ef3.rs:47 (I07); W:1639 (W22a) | click to loot not joined |
| 19 | Open containers | cW GU/inventory/tests.rs:871 uv | P CP/full_e2ef3.rs:32 (I01) uv | real nested contents |
| 20 | Move items in inventory | cW GU/inventory/tests.rs:118 | P W:3474 (I18b) uv | slots spawned by hand |
| 21 | Drop/pick up from ground | cW GU/inventory/world_drag/tests/picking.rs:164 | P W:3467 (I18a) | nodes spawned by hand |
| 22 | Look, inspect | cW GU/item_details/tests.rs:345 | P W:2056 (I03) | hit-testing |
| 23 | NPC talk | cW GU/npc_shop/conversation_text_tests.rs:71 | P W:1687 (S10) | real NPC text |
| 24 | NPC trade, bank | cW GU/npc_shop/tests.rs:282 | P CP/full_e2ef4.rs:17 (E01) | real stock |
| 25 | Player trade | cW GU/trade/tests.rs:96 | P CP/full_e2ef4.rs:39 (E04) | two clients |
| 26 | Market | cW GU/market/tests/offers.rs:571 | P KF CP/full_e2ef4.rs:47 (E05); W:1962 (E06) | E05 not trusted |
| 27 | Stash | cW GU/stash/tests.rs:381 | P KF CP/full_e2ef4.rs:55 (E07) | e2e not trusted |
| 28 | Depot, inbox, search | cW GU/depot/tests.rs:436 | P W:1954 (E08) | search is only b |
| 29 | Mail, writing | cS F/0115-mail/tests/play.rs:260 | P W:1947 (E09) | widget to session |
| 30 | Store | cW GU/store/tests.rs:454 | P W:1940 (E10) | real catalogue |
| 31 | Coin market | cW GU/market/tests/coins.rs:39 | P W:3344 (G25) uv | real listing |
| 32 | Party | cW GU/party/tests.rs:430 | P KF CP/full_e2ef4.rs:56 (S01); CP/mp/mp09_party_xp.rs:300 | S01 not trusted |
| 33 | Guild | cS F/0040-guild/tests/play.rs:232 | P CP/full_e2ef4.rs:64 (S03) | widget click |
| 34 | Guild bank, war | cS F/0055-guild-bank/tests/play.rs:110 | P CP/full_e2ef4.rs:64 | widget click |
| 35 | VIP list | cW GU/hud/vip/presentation_cases.rs:126 | P W:1793 (S04a) | real status |
| 36 | Houses | b F/0049-house/tests/ownership.rs:7 | P W:1710 (S05) | no click path |
| 37 | Furniture rotate/wrap | cW BS/gameplay_dialogs/furniture_tests.rs:120 | P W:1976 (I10) | real house |
| 38 | Quest log, tracker | cP GU/journal/tests/text_input.rs:98 | P CP/full_row_w15a.rs:1 | real quest data |
| 39 | Quest chests | cS T/f_w15b_chest_click.rs:27 | P W:1646 (W15b) uv | mouse click |
| 40 | Cyclopedia character | cW GU/cyclopedia/tests.rs:111 | P W:3381 (G30) | real data |
| 41 | Bestiary, charms | c uv GU/bestiary/tests.rs:85 | P W:1933 (P01) | real data |
| 42 | Bosstiary, boss slots | cS GU/bosstiary/tests.rs:680 | P W:1925 (P02) | widget click |
| 43 | Cyclopedia map | cW GU/cyclopedia_map/tests.rs:63 | P W:1745 (W12) | real map |
| 44 | Minimap, markers | b GU/minimap/marker_editor_tests.rs:2 | none (CP/full_row_g10.rs: client-local) | no e2e |
| 45 | Prey | cW GU/prey/tests.rs:228 | P W:1917 (P03) | real data |
| 46 | Task board | cW GU/task_board/tests.rs:210 uv | P W:1910 (P04) | real data |
| 47 | Forge | cW GU/forge/tests.rs:433 | P W:1822 (P18) | real items |
| 48 | Imbuing | cP GU/imbuing/tests.rs:189; actions b :215 | P KF CP/full_e2ef7.rs:5580 (P21) | actions call `perform` directly |
| 49 | Wheel, gems | cW GU/wheel/tests.rs:741 uv | P W:1896 (P06), W:1718 (P07) | real data |
| 50 | Weapon proficiency | cW GU/proficiency/tests.rs:419 | P W:1888 (P08) | real data |
| 51 | Daily reward | cW GU/reward_wall/tests.rs:328 | P W:1881 (P09) | real data |
| 52 | Highscores | cS GU/highscores/live_tests.rs:147 | P CP/full_e2ef7.rs:107 (S11) | real server |
| 53 | Outfit, mount | b GU/outfit/tests.rs:76 | P W:1702 (S06) | calls `send` directly |
| 54 | Local chat | cW GU/chat/tests.rs:139 uv | P KF CP/full_e2ef4.rs:82 (S18) | e2e not trusted |
| 55 | Channels, private chat | cW GU/chat/tests/review.rs:104 | P W:1786 (S04c), W:2101 (S04b) | two clients |
| 56 | Typing indicator | cS F/0233-player-typing/tests/play.rs:78 | P W:3595 (S19) | drawing |
| 57 | Team finder | cP GU/team_finder/input_tests.rs:120 (close button); cW tests.rs:273 | P W:3532 (S14a) | real list |
| 58 | Options, hotkeys, bar setup | cW GU/options/keys.rs:295 | none: CP/full_row_g31.rs:1 fails by design | no driver exists |
| 59 | Logout | b BS/gameplay_dialogs/tests.rs:6 | real (manual); P KF CP/full_e2ef4.rs:73 (S09) | click path |
| 60 | Analysers | cW GU/analyser/tests.rs:527 | P W:3273 (G15) | real numbers |
| 61 | PvP modes, skulls | cS F/0087-pvp-expert/tests/play.rs:117 | P CP/full_e2ef7.rs:3885 (S08) uv | widget click |
| 62 | Training | cS F/0054-training/tests/play.rs:132 | P W:1844 (P14), W:1836 (P15) | widget click |
| 63 | Hirelings | cS F/0250-hireling-management/tests/play.rs:2 | P W:2042 (E12) | widget click |
| 64 | Arena, boss rewards | cS F/0170-arena/tests/play.rs:3 | P W:1725 (W17), CP/full_row_w03.rs:1 | widget click |
| 65 | Exiva settings | cS F/0147-exiva-settings/tests/play.rs:86 | P W:1829 (P17) | widget click |
| 66 | Livestream | b F/0290-cast-control/tests/play.rs:7 | P W:3574 (S17a) | S17b/c test refusals only |
| 67 | Light, weather | b F/0019-world-light/tests/play.rs:8 | P light CP/full_e2ef7.rs:961 (W20a) | weather: no e2e found |
| 68 | Sound | b BS/audio/tests.rs:203 | P W:1632 (W24) uv | e2e checks zone ids only |
| 69 | Messages, speech bubbles | b BS/text_messages/tests.rs:152 | none | no e2e |
| 70 | Bug/player report | cW GU/bug_report/tests.rs:70 | P W:3196 (G04) | form to server |
| 71 | Channel switch | cS F/0512-channel-switch/tests/play.rs:92 | none found uv | no e2e |
| 72 | Raids, daily boost | cS F/0149-raid-schedule/tests/play.rs:133 | P W:1761 (W04), CP/full_row_w13.rs:1 | display |
| 73 | Server dialogs | cW GU/feature_dialogs/tests/text_input.rs:98 | P W:3266 (G14) | real dialog |
| 74 | Tutorial | b GU/tutorial.rs:235 | none found uv | no e2e |
| 75 | Effects, missiles | cS F/0023-presentation/tests/native_missile_merged.rs:81 uv (by name) | none traced uv | drawing on real frames |

TEN WORST GAPS FOR A PLAYER (my ranking)
1. No automatic run uses the real client against a real server. The manual one covers login, one step and logout, without mouse or keyboard.
2. Monster motion (5, 6): drawn movement is tested on invented `ActorMotion`; no test found compares it with live server frames.
3. Fighting (10, 11, 12, 14): C01, C04 and C06 are listed known FAIL, and the world-click test bypasses the mouse.
4. Clicking UI: most widget tests fire `Activate` straight at the entity, so a covered, misplaced or unclickable button still passes.
5. Real server data in panels: most panel tests use invented state, so a mismatch with what the server sends is missed.
6. Loot and moving items (18, 20, 21): I07 is known FAIL; drag tests use hand-spawned slots, not laid-out windows.
7. Death and respawn (17): C20a, C20b and C20c are known FAIL.
8. What the player sees (5, 16, 44, 69): own walk animation, bars, names, minimap, messages and speech bubbles have no e2e.
9. Options, hotkeys and action-bar setup (58): G31 ends FAIL by design because no driver exists.
10. Chat, party, market, stash, imbuing, logout: S18, S01, E05, E07, P21 and S09 are known FAIL, so a new break there does not turn a run red.

Items 1, 4 and 5 are the likely reason tests missed visible client bugs. That is an inference from test design; I traced no specific bug.

NOT CHECKED
- Whether any test or unlisted `.full` row passes today. The KF list was seeded 2026-11-17, may be stale, and several of its reasons are fixture/admission failures rather than broken mechanics.
- Many client tests were read only in their first 15-35 lines; most e2e rows by header/registration, not full body. "real data", "widget click" and similar gaps mean the cited test does not cover it; another test might.
- One or two tests are cited per mechanic, so a class does not hold for every folder in it.
- 98 of 276 entries in crates/client-ui/src/features have no test there or in the same-named apps/client/src/features folder; I did not trace them to tests elsewhere.
- No rows for staff tools, premium, achievements/titles, blessings, animus, familiars, seasonal events or individual quests.
- No Tibia reference source was used, so the evidence classes do not apply.

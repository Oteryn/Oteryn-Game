# Node boot handover, 2026-12-23 00:20 UTC

Branch names below leave out the prefix `claude/happy-davinci-ijz3wy-`. "Row N" is the node boot row index.
Review findings and row rules referred to here are in `NODE_BOOT_HANDOVER_REVIEW.md` next to this file.

**Read this first: "written" does not mean "works".** Every scenario branch passed a reading review only. None of them has
been compiled at its current head, and no pull request is open for them. A row counts as fixed only when a node run shows it.

## 1. State at handover

| item | state |
|---|---|
| #4143 (login, 384 capabilities) | head 762e7e344a on `nbcaps-rv` and `nbcaps`. The parent session follows it |
| run 51204233981 on 762e7e344a | node boot: g-core and row 239 (G07). Building at 00:14. The parent session follows it |
| run 51204933558 on `nbtmp-n` 08c54092ac | `integration-regressions.yml`; the first compile of the server fixes with staging. In progress at 00:14. **Nobody follows it: read it first** |
| `nbserver`, `nbserver-rv` | still 7fbb7d7ea (reviewed). The newer server work is only on `nbtmp-n` |
| `nbtest` 7c1cb9a67c | throwaway: `nbtmp-n` plus every scenario branch except `e2epg-b/c`. Never merge it. Not compiled |
| Molehill PC | nothing of this session runs there. Owner rule: no PostgreSQL tests on the PC |

Proof for #4143 that exists:
- On 762e7e344a: fmt, Clippy with all targets (dispatch, game-server), 8 game-server lib tests.
- On cea84b77f6 only: all four dispatch lib shards at the default stack (4601, 2484, 2394, 2445 passed, 0 failed), and every
  test alone at 1536 KiB. Stacks: disconnect buffer 1697 -> 1126 KiB, appearance change 2038 -> 1531, open corpse 1728 -> 1156.
- Not run: dispatch lib tests on 762e7e344a, the red check with bound 255, `capability_handoff_225_saved_house_restore_postgres`,
  `capability_handoff_225_boss_entry_postgres`, and the red check without migration 5215.

## 2. Next steps, in order

1. Read run 51204933558. Fix compile errors on `nbtmp-n` in one batch.
2. When #4143 is in staging, merge staging into `nbtmp-n`. 762e7e344a is already merged there, so little should conflict.
3. Get the dispatch unit tests run (section 7), then send the coordinator the SHA for review: delta from 7fbb7d7ea up to
   fc42b7c9e4, then separately the holder handover, the house catalogue and the Store purchase. Push the reviewed head to
   `nbserver-rv`. The Store purchase is durable value: it must not land on the light gate alone; the coordinator decides the route.
4. Merge the fixed `nbtmp-n` into `nbtest` and dispatch node runs one at a time: `core`, `165:168`, `0:5`, `10:15`, `basic`,
   `230:241`, `307:340`, then the rest.
5. Open one PR per scenario branch in the order of section 5.

## 3. Red scenarios

### 3a. Cause traced, fix written, not proven on a node

| row | symptom | cause | evidence run | fix |
|---|---|---|---|---|
| rows 0:5 and 10:15 (shard fails at boot) | node misses its start-up deadline; a gap of 1.6-1.7 s in the log, BEGIN measured 2060/2084 ms | the house auction worker and the public house catalogue read all houses synchronously on the task that supervises the start. Inferred from code order and the gaps | 51175842995 | `nbtmp-n` 2074c8ae4e |
| `basic` shard, command 185 (Store purchase) | connection closes with `command_receipt_unresolved` | after the debit is issued, one busy holder pass parks the command; on wake an issued write closes the connection | 51175842995 | `nbtmp-n` 02715557c0 |
| W22a.full (20) | kill loot missing | (a) a busy holder in party_kill_settlement.rs, transient; (b) the retry unit was charged, then another waiter took the holder before the loot was written | 51125490665 | `nbtmp-n` d4ebb62ba6, 983ad40402 |
| W11 | a boss lever answers AuthorityRejected | a busy holder was reported as an authority refusal | 51125490665 | `nbtmp-n` bb5b08caf0; row: `e2erows-w` 3aa424f9e4 |
| G03, G07, W08, W10, P12b, P12a.client (167), P22a, P22c, P22d | command rejected without a reason | a busy holder became a rejection | 51144095833, 51144100273, 51161262203 | `nbtmp-n` bd4208992a |
| M03 | a cast is rejected now and then | same class; the refusal is now logged. The test must not retry a rejected cast | - | 7fbb7d7ea, `nbtmp-n` |
| S15a (319 group) | fixture cell differs | the row expected a wrong cell; it now prints expected and actual | 51144100273 | `e2ecov-p` 904d0d0436 |
| P22d.client | kill is not credited, logout during combat | the kill was not tracked | 51144100273 | `e2ecov-p` 904d0d0436 |
| G02.full | runs out of its 120 s | most of the budget goes to `full_row_g23::provision_promoted`. OPEN: do not raise the budget; only better evidence is written | 51144095833 | `e2erows-g` |
| G05.full, G38.full | the client library tests give no usable result | bounded wait and own evidence added | 51144095833 | `e2erows-g` d373e76d9a |

### 3b. Cause not found

- **P11.client (166)**, run 51161262203: `P11 expected fixture position (33225,31671,-13), admitted at (32369,32238,-7)`.
  Ruled out: Premium relocation, pending arrival or respawn, tutorial, `restore_pending_origin`, a house entry tile.
  fc42b7c9e4 logs `stored_position_replaced selected= house= reserved= walkable=`; the next node run names the cause.
  `e2eshared` waits for this row.
- **M04**: most likely the walk back from the rat spawn fails. Best guess only.
- **I19.client (314)**: gave no result in its run.

### 3c. Content or test definition, not server code

- **I17c.client**: shield 3412 lacks `mutually_exclusive_groups` (`non_quiver_left_hand`) in
  `content/items/definitions/spell-native-profiles.json`. Same gap: 8077-8081, 22889, 22890, 34099, 35524, 35848, 35849, 36666,
  37060, 39150, 39152, 39154, 39160, 43517, 45644. Belongs to the content line; not reported to it yet.
- **W15a**: the row wants NPC Mr Morris on Dawnport, which the loader excludes (loader.rs:1551, classic_quests.rs:61).
- **W15b**: no reachable chest proven. Candidate `kv.battleaxe` at (32305,32254,9).
- **W05a**: needs a run inside the server-save warning window.
- **W08**: also needs a completed Soulpit species.

### 3d. FAIL on purpose until a missing driver or precondition exists

Such rows print `needed:`. Do not turn them into PASS by hand.
G01, G06, G08, G15, G25, G26, G28, G31, G33, G35, G37; I17d.full; S17a-c, W06, W07, W08, W09, W18, W19b, W19d, W19e (.client).
S17b/c need a cast listener on the node.
Expected to turn red on their branches because the check became stricter: `e2erows-i` C19b, C07, C03, P02, P08, P09, P18, P20;
`e2ecore` C11, C14, W02, W11 (.client).

### 3e. Proven on a node

Runs 51120367886 (login: rows 230-240 three times, 25/25; g-core 26/26), 51125469101 (g-core 11/0, rows 307-314 18/0),
51125490665 (rows 14-24 25/0, spells PASS), 51125511074 (rows 165-167 9/0). These counts are logins and logouts, not scenario results.
G04.full and S14a-c passed on 3327a49f2; P10.client passed in 51161262203.
Baseline on main, run 50750262195: about 20 PASS and 236 FAIL of 261 rows.

### 3f. Scenarios that do not exist yet

- No `.client`: ADD-0012, 0023, 0026, 0031, 0066, 0083, 0146, 0240, 0286, 0287; C19b; E11; W05b (has no client surface);
  UI-CHARACTERS, UI-LOGIN, UI-MINIMAP, UI-OBJECT-OVERLAY, UI-PREFERENCES, UI-SPELL-BAR, UI-WORLD-VIEW.
- No `.full`: the 10 ADD entries, E11, S12, the 7 UI entries. No driver: G10, W19d (client probes the refusal only).
- Platform browser tests lack coin purchase, premium, bazaar, account closure, enforcement, highscores, guild season.

## 4. The server branch, `nbtmp-n` 08c54092ac

Compiled and run on the PC: everything up to 1f9216497a (partly; section 6). **Not compiled: everything after it.**

| commit | purpose |
|---|---|
| 23fc1cddc, e65899bdd, 22bf267f5, 7fbb7d7ea | reviewed base: Forge tick and house catalogue cost, raids as sets, a spell that never reached its lane is refused, named refusals |
| c12b109f32 | box deadline-wrapped operations so they leave the node stack (also in staging through #4144) |
| ceb0c6ee1e | bound the lane wait of a cast; review answers |
| b986db4c99 | stop digesting every creature on each monster swing |
| 568d7af95f | a finished logout is not parked and run again |
| d24cfa726f | read only creatures that own a native health event |
| 4345a0c1af | retry a busy Atelier balance fence |
| a9dc499329, 8c4519b6ca | repeat only the last login proofs; read the entry Character through the holder retry |
| a718546198 | build shared login data before the first login |
| 4fd7767796 | retry a refused arrival write; name why an entry stays unplayable |
| 27d6781f2e, b771d3b7b8 | a command that met a busy holder waits and repeats; proof that it keeps order, runs once and ends |
| 023b13fb27 | read a World's field cells once per monster pass (average hold 308 ms -> 57-79 ms) |
| ae307637bc, 0fda4541c8 | repeat a refused depot search; repeat an autowalk step that ran out of time |
| 4da86cd1c8, 1f9216497a | test fixtures |
| adb640417a | ground view and quest callback resume wait for the holder |
| bd4208992a | a busy holder no longer turns into a rejection or a lost house entry |
| bb5b08caf0, 3d60bb7696 | busy boss lever apart from an authority refusal; log path |
| fc42b7c9e4 | log why a saved login position was replaced |
| d4ebb62ba6, 983ad40402 | **durable value**: keep the holder from the retry charge to the write it pays for |
| 2074c8ae4e | build the house catalogue once before the node serves |
| 02715557c0 | **durable value**: an issued Store purchase waits for a busy holder |
| 04d3f94391, 08c54092ac | merge of 762e7e344a (contains staging 48bc057a36); formatting |

For the reviewer:
- Handover, repaired: item_mint.rs, retirement_workflow.rs, item_transfer.rs, map_item_mint.rs, item_loop_move.rs and its
  source_scene.rs, consume_transform.rs, character_forge_dust.rs, reward_claim_mint.rs, reward_claim.rs with mint.rs,
  task_board mint.rs and writer.rs, house_interior.rs. Not affected: `checkout_map_item_mint_receipt`, `reconcile_house_item`,
  item_forge_live.rs, and writers that charge inside the write's own transaction (Store `mint_atomic_in_transaction`).
- Handover, units: a dead connection spends at most one unit. A slow but living database can spend one per attempt, so three
  attempts within about 6 s plus backoff still lose the loot. That rest is S2's item C1.
- Store conditions of the coordinator: no channel or runtime guard during the wait; one second per command; every attempt reads the
  session fence again before a write; one request id never reaches the Platform with other values; only the typed busy result counts.
- About 133 `Err(_) =>` sites in dispatch may still turn a busy holder into a rejection. Not all were checked.
- After the next node run, read the `houses` stage time and list any synchronous start-up step above 100 ms.
- Review finding R1 is refuted: the swing stays due (`next_swing_pass_us` is not advanced) and the next pass comes at once, so at most one
  interval is lost. Known P3: Find Fiend logs `spell_cast_pending` per retry.
- Missing tests: a pending familiar stays pending; Find Fiend spends its budget first; a failed (not busy) checkout stays pending.
- Do not repeat the claim "about 20 000 creatures" for b986db4c99: it was never measured.
- The capacity lane's branch (`cap3`) builds on this one and also changes first_entry.rs, creation_vocation_entry.rs, db.rs and
  holder_retry_tests.rs. Keep further edits there small and tell that lane the compiled SHA.
- When S2's T11 lands, drop this branch's own RecoverySource fixture in client_e2e/legacy_support.rs.

## 5. Scenario branches and merge order

All based on staging of 22 December; merge staging before opening a PR. One PR per branch. Each needs, before its PR: compile, one
`/code-review high --max-findings all origin/staging...<branch>` (already done once for `e2erows-w`, `e2ecov-i17`, `e2eshared`,
`e2estats`, `e2eharness`), and the exact head pushed to `<branch>-rv`.

| order | branch | SHA | content and condition |
|---|---|---|---|
| 1 | #4143 | 762e7e344a | first |
| 2 | nbtmp-n -> nbserver | 08c54092ac | server fixes; most rows need them |
| 3 | e2eshared | 8a1512780d | shared helpers, review clean. Opens from exactly this SHA once P11.client passes on a node. Give the coordinator the run |
| 4 | e2eharness-rv | f3c152bedf | strict harness results, review clean. Opens when a node run on it has finished and every red row is explained. Can turn other sessions' PR runs red |
| 5 | e2esweeps | 2f847c5810 | sweeps, quest sweep fix. Contains e2eshared. Must land before e2ecore's strict group parser (`opt_in()`) |
| 6 | e2ecore | 3bd7188656 | core chain, matrix strict groups. Contains e2eshared |
| 7 | e2erows-w | 16da2652f7 | W rows; independent |
| 8 | e2erows-m, -l, -g | db0c5c7ebd, 533c0068f4, d373e76d9a | built on e2ecore up to d2c7ce3a9d |
| 9 | e2erows-h, -i, -k | c38abdcbd7, e3207c98ed, 22e039357a | built on e2ecore up to 2f775479fc |
| 10 | e2ecov-i17, e2ecov-p | ecbae33be8, 904d0d0436 | new `.client` rows |
| any | e2epg-b, e2epg-c | b766f6fdfe, f68b361ffc | PostgreSQL tests; `nbtmp-pg` 867045bb16 is both together. Proof on hosted runners only |
| any | e2estats | fa8c77f356 | client statistics, review clean. Needs client-ui test `0199-cyclopedia-character` green. Stays out of #4143 |

`nblogin` 701ff821cb was the separate login proof and is finished. Helper branches to delete later (owner's decision):
`nbtmp-n`, `nbtmp-pg`, `nbtmp-caps`, `nbtest`, `nblogin`, `nbhand`.

Merge adaptations already made in `nbtest`, to be repeated when the real branches meet:
- `client_replay.py` ROW regex `(?:full|client)_row_\w+::run_packet`; files `client_row_w21.rs` and `client_row_w21_mount.rs`;
  `Room` in `full_row_w21.rs` visible to `super`; rows 335 and 336 end with `.await;` without `?`.
- W11 journey: keep both constant blocks, staging's `in_talk_range` and `journey_route`, our `npc_lookup::live_npc`, and both test sets.
- Bootstrap arrays in run.sh, stage_scenarios.sh, provision_stack.sh, test_diagnostics.py and test_node_boot_tools.py are counted; every
  merge changes the count.
- `nbtest` still holds two throwaway timing commits, d1a04eaa3 and 5fa440a1b.

**Formatting:** `cargo fmt --all --check` reports differences on `nbtest` in full_e2ef1.rs, full_e2ef3_e2ei-c.rs, full_e2ef3_e2ei-d.rs,
npc_shop.rs, player_trade.rs, world.rs and client-ui `0004-item-view-move/mod.rs` (the list was cut at ten lines, so there may be more).
They come from the scenario branches. Run `cargo fmt --all` on each branch before its PR; `nbtmp-n` and `e2erows-w` are clean.

Workflow lines that need the owner's consent (never changed here), for the e2eharness PR text:
- `NODE_BOOT_FAILURE_LOG_DIR="$logs" bash tools/qualification/game_platform/run.sh | tee "$evidence"` at
  node-boot-qualification.yml:294, pr-postgres-harness.yml:706 and merge-group-gate.yml:1850;
- the redact loop (node-boot-qualification.yml:311, merge-group-gate.yml:1867) extended to pvp-node.log, node-boot.log, `replay-*.log`;
- a cargo cache for row shards; nightly-heavy-report.yml:47-51 and 91 match known rows by name only.

Rows that turn red with e2eharness: C04.full, W22b.full, S11.full, W20a.full. Already different by cause or root: C02, C03, C05, C06, C09,
C11, C12, W01b, W18, W23, E04, S01, S18, P16. After a complete node run, remove from `known_fail_rows.txt` the rows that pass; never add or
re-record one (open finding P2-5: C05, W18, C12, C04, C11, W22b, W23).

### Open findings per branch

Fixed and refuted ones are in the commit messages; these are the ones still open.

- **m**: inner Ok-skips (17, 18); 20: party and PvP rows depend on S11, a held Twist, C20d/S16a/C20a share character 1, E02 starter items,
  I12->I15, I01->I16, I06->I07; 22, 24, 28 uncertain; 25 at mp/bots.rs:589 and mp/observations.rs:34; 26 other callers; 27 M05 gates 2177/2179
  against 1638/1639 and 1629/1630 in E2EF1.md, E02 never exchanges platinum or crystal.
- **w**: W22b steps 2-5, W04, W05a, W03 expired group, W17 always Err, W18 leaves character 0 as house owner, W07/W13/W19b/d/e, W23.
- **h**: P18 forge dust; chance and calendar rows; P13; p07:442, p03; p17:207 and exact vitals in p06. P06 has a 180 s budget.
- **i**: c12 clocks, C18b, C04, C15 stamina, C03 gear, 13 uncertain. C19b does 10 logins within 120 s.
- **k**: S16b (character_bootstrap_intent.rs:290), M11a, S05, S07, E12, M09 knife, I05, K7, S10 day control, I18a, S15b, M08 crowbar.
  Refuted: E09 (full_row_e09.rs:620-635), K8, I17b.
- **l**: S11 against S13c highscore; L4 M06, E12, W15a, S16b, S08, S07, M11a; L7 p02, p03, p08, p18, p23c, w12, w15d, W17, I10, P04, M09, I06, S01, C02;
  L19 C18a, E10, S03, N01, N02, P21, C16a, W15b, W19a, W22b.
- **core**: early chain still uses `?`; I06; C13 needs a level 200 familiar; f6 cannot run twice on a kept stack.
- **sweeps**: 30 s per step, weak duplicate check, map kinds other than npc and monster_spawn.
- **g**: G02 budget; the G05 client unit test; compiler pins 1.100.0 in s16a_capture.sh and e2e_all/i18b_live.sh; g22_store_browse.rs not mounted.
- **epg-b**: w05a. **epg-c**: 6 (c01 damage), 10 (c09), 12; old names in tools/ci/pg_test_durations.json:129-131.

## 6. Dispatch test failures

**The six failures**, dispatch shard 1 on 0fda4541c, on the PC. All six are fixed: on 1f9216497a the same shard gave 4650 passed and 0 failed
without a database; with a database it gave 61 passed and 2 failed, and the two are other tests (next table).

| | test | cause | fix |
|---|---|---|---|
| A | `connection::tests::join_progress_distinguishes_refused_baseline_and_flushed_snapshot` | expectation did not cover the new channel refusal | 4da86cd1c8 |
| B | `holder_fifo_contract_tests::checkout_sources::holder_fifo_no_indirect_checkout_erasure` | a test helper hid the busy error behind a wildcard | 4da86cd1c8 |
| C | `worker_liveness_inventory` (two cases) | the inventory was not updated | 4da86cd1c8 |
| D | `depot_search_replay::depot_search_unknown_withdrawal_resumes_the_original_wire_command` | the fixture had no recovery evidence source (since #4120) | 4da86cd1c8 |
| E | `logout_release_retry::logout_release_retries_busy_holder_within_bound` | the logout future was 204 KB; boxed at its command entry, bound unchanged | 4da86cd1c8 |
| F | `seam_resume::busy_holder_resume_loss_publication_stays_inside_join_deadline_postgres` | stack overflow; the driver is boxed as in production, stack size unchanged | 1f9216497a |

**Found by the next run**, on 1f9216497a, shards 1 and 2 with a database. Shards 3 and 4 never finished. PostgreSQL may no longer run on the PC,
so these need a hosted run.

| test | state |
|---|---|
| `ground_projection_waits_for_a_busy_holder_postgres` | fix adb640417a, not rerun |
| `quest_callback_resume_waits_for_the_grizzly_lookup_postgres` | fix adb640417a, not rerun |
| `appearance_observation_retries_busy_holder_with_bounded_current_runtime_checks` | open. It moves virtual time close to the end of a 1 s window, then runs real queries; looks dependent on machine load, not proven. Rerun it alone |
| an outdated expectation, most likely in `busy_holder_join` (refused join sends error 1127 since #4069) | corrected in bd4208992a, not rerun |
| `client_e2e_depot_custody_retrieve_rollback_can_resume_and_retry` | red on purpose: the command-182 rollback defect is S2's (T11) |

Without a database, shard 2 gave 2435 passed, 0 failed. Separately, the three old `store_holder_busy` tests failed with a database in run
51066551458. 02715557c0 rewrites that file (six tests now); it has never been compiled.

## 7. How to run and read things

**Node boot**
```
gh api -X POST repos/oteryn/oteryn-game/actions/workflows/node-boot-qualification.yml/dispatches \
  -f ref=<branch> -f 'inputs[set]=custom' -f 'inputs[groups]=core' -f 'inputs[rows]=230:241' \
  -f 'inputs[basic]=false' -f 'inputs[spells]=false' -f 'inputs[repeat]=1'
```
- `rows` is one `start:end` with the end excluded (`239:240` is row 239), or `all`. `groups` may be empty. Check a plan first, locally:
  `python3 tools/qualification/node_boot/matrix.py plan --set custom --groups core --rows 239:240 --batch 10 --basic false --spells false --game-platform false --repeat 1`
- `core` contains no numbered row. G07 is row 239, in group `rows`.
- Row number to scenario: `matrix.row_scenarios()`. Useful: 2 C12, 3 C09, 4 C06, 5 C02, 10 W18, 11 C11, 14 W23, 16 W15a, 17 W10, 18 W08, 20 W22a, 22 W11,
  165-167 P10-P12a.client, 230-240 G01-G08 and others, 307-314 I17a-I19.client, 315-319 P12b and P22a-d, 320-327 S14a-S19, 328-339 W rows (.client).
- One node run at a time until the coordinator says otherwise. Compile before dispatch; do not cancel a run for a newer fix.
- Artifact: `gh run download <run> -R oteryn/oteryn-game -n node-boot-<run>-<shard> -D <dir>` with node.log, qualification-client.log, result.json.
- Read `SEAM_EVIDENCE e2e_all scenario=<row> status=` in the client log (`cause=` and `root=` name the reason), then the same time in node.log.
  Useful events: `holder_wait`, `command_receipt_unresolved`, `logout_busy` (`release_retry_unfenced` is only a retry marker), `stored_position_replaced`,
  `spell_cast_refused_unstarted`, `boss_activity_refused`. A green shard does not mean green rows.

**Compile and unit tests without the PC**
- `integration-regressions.yml` (dispatch with `ref`): compiles the game-server tests and one dispatch test shard, and runs one PostgreSQL case.
- No workflow runs the dispatch unit shards of a branch by hand. They and the PostgreSQL cases run in the heavy `staging -> main` run.
- `pg-test-rerun.yml` reruns chosen cases on the archives of a PostgreSQL harness run younger than a day.
- PC, if the owner allows it again: `C:\Users\Public\nbunit.sh <branch>` does fmt, Clippy, durability, all dispatch shards and game-server lib tests without a
  database; result in `nbunit.txt`. It has never been run. Tell the capacity and content lanes first; one big build at a time (17-35 GB per dispatch build).

**Quest census** (owner approved): once login and logout pass, run the whole quest census through `quest_sweep` in batches, and send totals (pass, fail, blocked,
skipped) with SHA and a list per quest to the content line and the parent. Keep "the sweep has no driver" apart from real content failures. Not started.

## 8. Traps

- A holder pass is a single try. "Busy" is normal and must be retried within the command's own window, never mapped to a rejection.
- `include!`-mounted dispatch files (store.rs, store/purchase_recovery.rs, store_receipt_outcomes.rs) are not rustfmt-clean by themselves; use `cargo fmt --all`, not
  `rustfmt` on the file.
- `docs/contracts/logging/events/gameplay_transport.json` must list every new `event=`. `nbroute_step_rejections_have_closed_schema_operator_evidence` counts
  22 rejections and 22 operator events in paced_movement.rs.
- Accounts are unique across branches. Free suffixes: 004c-004f, 0056-005f, 0071, 0078, 0099 and up. The last bootstrap entry must stay W11's.
- A row's dispatch in world.rs must match the grammar in matrix.py, or planning fails.
- `P01.full` ends as CAPTURED, so it never gets a verdict.
- `(127,127)` region: no walking route from the start tile (32536,32514,7) to Thais.
- With `set -o pipefail`, `cmd | grep -q` can fail although it matched.
- Desktop Commander: write a script file instead of quoting; calls return after 3 s; never print `ps` arguments of rustc.
- Migration number 5215 belongs to #4143. Never edit migration 3684.
- Limits of the owner: no raised timeouts, no loosened or ignored tests, no added known-fail rows, no edits in `.github/workflows/**` without consent, no force push,
  no `heavy-tests` label, no merges, #3986 stays on hold.
- Claude reviews replace Codex until 26 December. Record the final SHA of each risk-class change for the later Codex review.

## 9. Defects and questions not yet reported

- Weapon proficiency: Modify needs a committed revision that no reply exposes (crates/protocol-oteryn/src/weapon_proficiency.rs:163).
- P23c's register entry names a retired feature. M10 has an outdated guard text. Is PREY_V1 (140) meant to be offered?
- The node offers capability 290 without `OTERYN_CAST_ENABLED`.
- `boss_activity` Busy text; the server log repeats `house_disposition_deferred reason=delivery_failed` and `session_durability_failed stage=daily_boost`.
- Old branches: the W11 reward-room journey of `codex/local-quest-train-3989-3993-rv` is ported (`e2erows-w` 3aa424f9e4). From `node-boot-a2z`, do not port the W20a window or the old
  store refusal; 25c78dc913, 1579c43411 and 33b73d4b27 were judged worth having.
- For the owner: M05 doors (change the register or prove 1638/1639; recommended: prove, if reachable); row budgets of C10, C15, C20a, N07c, P04, S11, W10, W20b, W22a;
  a client row for S12 (recommended: no); sweeps in the full set (recommended: keep opt-in).

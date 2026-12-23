# Review findings, groups A to M, and the rules for row fixes

Raw findings as received; not verified when written. Section 5 of `NODE_BOOT_HANDOVER.md` lists what is still open per branch;
fixed and refuted ones are in the commit messages. Line numbers are those of staging 425bbdb288.
Group A went into e2eshared and e2ecore, B and C into e2epg-b and -c, D is branch g, E is e2eharness, F is w, J is e2esweeps.

## Rules used for row fixes

# Rules for E2E row fixes (every worker)
Context: node-boot E2E rows live in apps/game-server/src/qualification/client_phases/*.rs; harness in tools/qualification/node_boot/. Rows run against one real node per run.
- Findings come from a reviewer and are UNVERIFIED. Trace each in the code first. If wrong or already fixed, record why (file:line) and change nothing. Line numbers may have moved. `<` is written `<` in the backlog file.
- Changes may only make tests stricter or more reliable. Allowed: a fixed wait replaced by a wait for a named state under the same deadline. Not allowed: raised timeouts, loosened/removed/skipped checks, #[ignore], hand-made PASS, renamed register entries, `progress` reports without real observed progress. If the register entry (docs/agents matrix/ledger text or the row's own `//!` contract) is not fully proven, the row must stay FAIL with a named missing precondition (`needed:`).
- A stricter test that exposes a GAME defect stays strict; report the defect with file:line and do not change server code. Only exception: qualification-feature-gated fixture profiles in apps/game-server/src/node/serve/qualification_fixture.rs.
- Fixtures: provisioning works ONCE per untouched character and the birth vocation must match the profile, so a row that changes the build gets its own dedicated character. Copy the pattern of commits 6dbc9bcf6 and f8fe98e76 (run.sh account + INTENT op/name inserted before "Boss Chain Knight" and in the same order as BOOTSTRAP_ACCOUNTS, stage_scenarios.sh env, provision_stack.sh Premium SQL, `// Requires current Premium.` right after `if e2e_row_selected(N) {` in world.rs, test counts, test_diagnostics). Use only the account/op suffixes given in your packet. Profiles must be accepted by provision.py AND the node; test_row_fixtures.py guards it. Prefer an existing profile and character_prep::grant_items (max 8 entries, max 100 each, ONE call per session) over new profiles.
- Helpers, use them instead of new ones: character_prep.rs (dedicated_character, prepare_build, grant_item(s), connect_world_with_items, place_released_character, indexed_with_dedicated_character, from_npc_fixture), npc_lookup.rs live_npc, npc_sweep.rs balances, full_row_s15b.rs retreat_and_logout is in branch e2erows-k only (do not depend on it), pvp_fixture.rs (Open PvP World, dedicated killers), verdict.rs (indexed, indexed_timeout, bounded_wait, progress, context), full_row_p05::logout_after_combat.
- Logout policy is deliberate: logout_once fails at once on Busy and is itself a check; fixture_logout_retrying_busy is only for fixture setup and cleanup.
- Wire floor is POSITIVE 0..=15; internal TilePos.floor and bundle floor are negative.
- Do not touch .github/**, .github/repository-policy.json, tools/repository/**, prebuilt.py, known_fail_rows.txt. No refactoring beside the finding.
- This container is for light work only: NO cargo build/check/test/clippy and no heavy analysis. Use rg, python3 -m unittest in tools/qualification/node_boot (about 80 s, run once at the end), bash -n, and `rustfmt --edition 2024 <file>` only on files that `rustfmt --check` found clean before your edit. Nothing compiles here, so read the definition of every type, import, visibility and signature you use.
- `cd` into your worktree in every command (the shell cwd resets). Write nowhere else.
- Commit locally, one commit per finding or coherent group. Never push, amend, rebase, reset or stash. Use: git -c user.name=blakinio -c user.email=75369544+blakinio@users.noreply.github.com commit. End every message with
- Post nothing to GitHub and message nobody.
Return: commits; per finding and named row fixed / refuted (reason, file:line) / left open (why); commands run with results; what is unproven because nothing was compiled; game defects found.

## Groups A to L

    === A. Shared node boot helpers (apps/game-server/src/qualification/client_phases/) ===
    1. character_prep.rs:322: a restore error after the printed verdict ends the whole journey. Siblings: world.rs:1901, 1905, 1909, 1955 (release_row_characters), 1289, 2935, 2942, 3467. [sent earlier]
    2. recovery.rs:95: the replayed credential is sent before the new loss is durable, so the refusal may come from "session not Reconnectable" (resume.rs:320-321, 396-397) and not from the spent-nonce check (reconnect_commit.rs:286, 330). Sibling: admission.rs:112-133. Fix: wait for session_loss_row state 1 with the expected epoch, then use exchange_must_close.
    3. negatives.rs:141-150: silence counts as a refusal, because `exchange` ignores its read timeout. Siblings: :65-68 and :73. Fix: exchange_must_close with the exact expected reply per case; fail on the plaintext timeout.
    4. e2e_row_batch.rs:29-43 with fixture_gate in verdict.rs (~510): one unreleased character blocks rows that never use it, and is never re-checked. [sent earlier]
    5. character_release.rs:13-15, :45: a database or close error permanently marks the fixture unreleased. [sent earlier]
    6. character_prep.rs:301-302: the restore error hides the journey error. [sent earlier]
    7. disconnect_resume.rs:38: constant recovery nonce [0x72; 32], so a second use on the same database is refused. Fix: fresh random nonce.
    8. hotkey_equip.rs:16-95: assumes the starter wears nothing and depends on what shop_journey bought. Fix: acquire a declared equippable item inside the mechanic and drop the outdated skip.
    9. recovery.rs:187-198 and dev_client.rs:372-379: grace expiry has no lower bound. Fix: fail if the terminal state appears before the recorded grace deadline.
    10. character_core.rs:35-129: early `?` or return Err prints no FAIL verdict, so the slice is missing from the report. Fix: emit FAIL per slice before returning.
    11. UNCERTAIN, character_core.rs:12, :123: W15a.list-relogin may compare two empty journals. Fix if true: require the expected entries.
    
    === B. PostgreSQL client_e2e, rows g/i/m/p/s/w (crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/) ===
    1. Fixed short wait, then an assertion (service_liveness returns Ok when time is up; the server writes the command result before state updates): s16a.rs:45, s08.rs:60, s04b.rs:39, w01b.rs:137, w06.rs:77, w15d.rs:41, w19a.rs:48 (w19e reuses it), w19b.rs:40, w19c.rs:45, w19d.rs:46, w24.rs:32 and :41, w05a.rs:112 (6 s against a 5 s probe). Fix: client_e2e_combat_wait::for_client_state or a deadline loop, as in s10, w20b, w23.
       Opposite direction, "nothing arrives" in a short window: w19a.rs:70, w19c.rs:61, w24.rs:43, w01b.rs:105, w05a.rs:127. Fix: one more command round trip first, as in w01c.
    2. UNCERTAIN, w20b.rs:90: a real last-position write is not retried when the holder is busy. w01c.rs:125-150 already retries this. Fix: share its checkpoint_positions helper.
    3. Privacy refusals against a character that does not exist: p12b.rs:48-63 (target [0xff;16] is not a valid id), p11.rs:66-72 (id(60) is never created). Fix: a real second character with data and no consent, as p12c.rs:20 does.
    4. m09.rs:73-74: the spent ice hole is tried once and a normal miss looks the same. Sibling: postgres_tests/f_m09_fishing.rs:738-750. Fix: many casts, or a command id whose roll would catch.
    5. s13c.rs:43-60: Protect Party checks sorted timers, not who got the buff. Fix: compare per member.
    6. Main effect never asserted: s10.rs:149-164 (170 gold fare paid, client in Venore), p15.rs:125-132 (used-up weapon gone, skill gain), i18a.rs:6-33 (player walked next to the tile).
    7. Refusal reason not identified: w02.rs:51, w11.rs:35. Fix in the test: assert the exact decoded reason. The server mapping Busy to the same text (boss_activity.rs:761) is only a reported observation; do not change the server for it.
    8. The test wrapper replaces the production source: w05a.rs (SaveInput; publish through advance_server_save instead), w20a.rs (ClockInput; add one case that reads the real clock).
    
    === C. PostgreSQL client_e2e, rows add/c/e, named files, support (same directory; PT = its parent) ===
    1. c20d.rs:51-56, 72-87: the no-respawn claim is not observed. Fix: keep servicing longer than one refresh interval, then assert health 0 and unchanged position.
    2. e11.rs:39-43, :60; PT/support/coin_platform_fixtures.rs:53: the peer's wallet of 100 + 200 contradicts docs/contracts/PLATFORM_COIN_WIRE_V1.md:97-107. Fix: follow the contract (300/0) and add a case between 101 and 300.
    3. Capabilities taken from a constant, not from the owner's offer: legacy_support.rs:706-707 (S04b, S04c, S14a, S19), add0031.rs:61, c08.rs:37, c09.rs:58, c17b.rs:36, PT/death_publication.rs:174, PT/f_c03_native.rs:425, PT/f_c10_rest_status.rs:127-134. Fix: use owner.offered_capabilities(), or assert the offer separately. c08 and c17b explain in a comment that their fixture has no bundle map.
    4. depot_search.rs:69-73: rows are not checked after the retry. Fix: repeat the checks from lines 88-98.
    5. hotkey_equip.rs:109-169, 179-311: durable slot and receipt rows are not asserted. Fix: as in lines 89-97.
    6. c01.rs:39: health is 1, so fight modes are not proved. Fix: compare damage under two modes.
    7. add0031.rs:84-109: the test calls reconcile_tutorial_position itself and ignores the result of step(East). Fix: arrive by a client step and assert its result.
    8. store.rs, browse_field.rs, daily_boost.rs, depot_search.rs, hotkey_equip.rs, item_forge.rs drive raw wire frames, not the client Session or panel; item_forge.rs:81-86 and 685-722 also bypass dispatch. Fix: drive the main success path of each through Session and the panel, or rename them as wire tests where another client test already covers the feature.
    9. legacy_support.rs:1229, 1308, 1577, 1623; add0031.rs:125: waits end in a bare "elapsed". Fix: the named-state deadline helper in combat_wait.rs.
    10. c09.rs:88-107: the test ticks by itself and checks only ">"; let the served connection tick and assert the exact gain. e10.rs: assert the balance after purchase (60 to 35) in the panel and the wallet.
    11. No guard that a file in client_e2e/ is mounted (all 175 are today). Fix: a build-script or guard test that fails on an unmounted file.
    12. UNCERTAIN, support.rs:150 (used at :265, c02.rs:48, c05.rs:50, c13.rs:44, c16b.rs:92, c16c.rs:40): a 5 s wait where similar tests allow 20-25 s. No CI timeout was shown. Check CI history first; if real, use the named-state helper.
    13. UNCERTAIN, add0083.rs:22-35, :78: the wrapper leaves every method except admit and observe at its default, so another cause could produce the refusal. Fix: delegate all except channel_list, or assert the phase.
    
    The silence rule still applies. In each PR description list every finding as fixed, refuted (with the reason) or left open.

    Review findings, group D: scenario group G. Same owner instruction ("przekaż uwagi z review subchatowi do poprawy"), same rules, same staging SHA 425bbdb288. By reading only, not checked by me, so trace each before changing it. Paths are in apps/game-server/src/qualification/client_phases/. Do these after the node boot repair; they also explain why many G rows cannot pass even on a healthy node.
    
    P1
    1. G07: nothing rotatable near the arrival tile (32360,32253,7) in house 2987, so always "empty-catalogue" (full_row_g07.rs:218-228; server house_rotation.rs:215-290). Based on the source map, not the compiled bundle. Fix: seed one owned rotatable item next to the arrival tile.
    2. G01: reads only the first catalogue page (21 entries; upper_swamp_lane_4 is about 131st of 134) at full_row_g01.rs:182-191, 212-219, 230-236. Fix: follow the cursor as full_row_s05.rs:131-147 does. Also only the guest list of the house controls is exercised.
    3. G34 and G09: a wandering NPC (2-tile radius) is looked for on its exact spawn tile (full_row_g34.rs:163-176, full_row_g09.rs:112-125). Same pattern: full_row_p05.rs:811-823. Fix: match by NPC identity, then step into talk range.
    4. G05 (full_row_g05.rs:26-47): cargo +1.100.0 while node boot uses 1.100.1; a blocking build trips the 90 s watchdog and the cargo process lives on under later rows. Same pin: node_boot/s16a_capture.sh:21, 33 and e2e_all/i18b_live.sh:30. Fix: prebuild with 1.100.1, bounded wait, kill the child on abort. It is also a client unit test, not a session proof.
    5. G02 (full_row_g02.rs:119-126): needs level and promotion that only P20 and C04 happen to give; a failure after Save leaves points behind (:87). Fix: dedicated character, as in G23.
    6. G12 (weapon proficiency experience), G20 (a forgeable item and an identical pair): not seeded. G24 (completed trades of the first catalogue ware): UNCERTAIN in an `all` run. Fix: seed the first two; G24 makes one real trade.
    7. G19 (full_row_g19.rs:119-137, 210-213): never brings the two characters together, so it depends on row order; :213 waits for one direction only; same_guild is not checked. Fix: G15's walk, wait both ways.
    
    P2
    8. G38 (:14-20, 29-33): PASS without driving a joystick or hotbar. Tie PASS to the real test result, or mark the touch part as separate evidence.
    9. Rows that can never report PASS: G06 (:21), G26 (:102-108), G28 (:16), G29 (:87), G31 (:27), G33 (:29-43), G35 (:14-17, 30), G37 (:37). G26, G29 and G33 have stale reasons: prepare_owned_house exists, talking to Hanna starts a quest, and the server places seasonal NPCs. Start with those three. The others need a missing driver; write it if it belongs to the test client, otherwise report it.
    10. PASS proves only part: G22 (sorts compared as sets), G25 (:98-102, 118-124, 148-154, 167-168; compares a random id, no coin-market trade), G15 (no loot tracker proof), G18 (any non-zero look), G09 (:226-246, time value unchecked), G04 (:134-145, ignores Err and accepts RateLimited).
    11. G08 (:102-106, 161-162): construction self-use only, never taming a creature. Your grant does not cover that half.
    12. G11 (:83-93, 102-105): ignores equipped items; `.take(32)` runs before the filter, so the relog check can miss the item.
    13. G13 (:147-162): expected result comes from the protocol crate's own `matches`, and an empty result is accepted.
    14. g22_store_browse.rs is mounted nowhere. Move its sort check into G22 and delete the file.
    15. UNCERTAIN, G27 (:226-228): needs an earned badge; visibility checked only from the owner's view; a failure between accept and revoke leaves the friendship.
    
    A row whose driver is genuinely missing stays FAIL: never turn it into PASS or SKIPPED. If one of these needs a game change, report it.

    Review findings, group E: node boot scripts, staging 425bbdb288. Same owner instruction and rules. I checked items 1 and 2 in the code myself; the rest are the reviewer's, so trace them first. Paths are in tools/qualification/node_boot/ unless given in full.
    
    DO FIRST: 2 and 3. Until they are fixed, a full run cannot end green even on a healthy server, so do not read a red full run as a server failure alone.
    
    2. A `.client` capture row whose replay passes still fails the summary. qualification.rs turns `status=CAPTURED` into `e2e_capture`, and client_replay.py:288 prints `scenario=X replay=T status=PASS`, which SCENARIO in matrix.py:56-59 does not match, so :483-492 reports "missing terminal verdict ... (capture only)". 16 of 37 full shards have such rows. Fix: a CAPTURED row counts as passed only when every expected replay passed; a failed, missing or skipped replay stays FAIL.
    3. Rows whose replay always fails: P10.client (no entry in e2e_all/capture_replays.txt; it already replays inline), S19.full (its test is in apps/game-server, which PACKAGES in client_replay.py:33-36 lacks), I11.client and I13.client (MISSING-SERVER or SKIPPED reported as capture-missing or server-failed). Make the guard test cover every selected row.
    4. A failed capture step stops the whole batch: provision_stack.sh:381-399 (S16a), stage_scenarios.sh:300-332 (E01). Your #4131 fixed the S16a URL cause, not the abort. Fix: FAIL for that row, continue with the others.
    6. await_log (provision_stack.sh:756-759) and stage_scenarios.sh:143-190 do not notice a dead node, so the cause is misreported as "control socket mode". Evidence: job 157268072622, the node exited with E2010 "gameplay owner unavailable" 2.9 s after ready. Fix the harness, and include that exit in your server diagnosis.
    7. Replay failures leave no evidence: client_replay.py:241, :288; replays of one row overwrite the same log. Fix: one log per test, print its tail, parse `replay=` lines.
    8. stage_diagnostics.sh:411-415, 434-440 do not save failed_node_log, so the log of a later node is uploaded; game_platform/run.sh:11, 21-28 writes logs that are never uploaded.
    9. matrix.py:93 `[a-z0-9]+` silently drops creature_sweep, interaction_sweep, npc_sweep and quest_sweep. Fix: allow `_`, and list opt-in groups explicitly as not run.
    10. Group shards have no expected row ids (matrix.py:167-172, 512-515), so a row that stops reporting is not noticed. Fix: declare them.
    5. SKIPPED rows are never fatal (matrix.py:476-481): S16c, S16d, G33 and the sweeps. Fix: an explicit list of accepted skips; any other fails.
    11. 1.100.0 pins: s16a_capture.sh:21, 33; e2e_all/i18b_live.sh:30; full_row_g05.rs:33.
    12. Waits without a timeout: stage_scenarios.sh:227-238, client_replay.py:234, the cargo calls for E01 and S16a.
    13. Node exit codes after shutdown are not asserted: stage_scenarios.sh:434-446, 483-485. Record the code in launch_node and require 0.
    14. Redaction misses `postgresql://` (matrix.py:55). Small and worth doing early.
    15. e2e_all/report.py:137-142 aborts on `replay=` lines.
    
    HOLD, owner decision pending:
    1. known_fail_rows.txt: stage_fail_rows compares only cause and root (row/phase); the recorded assertion after `;` is dropped, so any new failure in the same phase counts as known. 13 of the 14 PR rows are affected. Making it stricter may turn PR and merge-queue runs red for everyone. You may prepare it on its own branch, but do not open a PR for it until I pass on the owner's answer.
    
    NOT ALLOWED without the owner naming it: edits under .github/workflows/**. Items 8 and 11 also need workflow changes (uploading all log files; restoring the cargo cache for row shards). Do the script part and write the exact workflow lines you would need into the PR description.

<wake reason="external-event" current-time="2026-12-22T08:45:54Z">
  <event source="github" kind="check_run.completed" from="system" trust="relay" untrusted-keys="check,title,summary,details_url">
    <!-- The following CI check failed on the PR. Investigate the failure and determine what action (if any) is needed. If you opened this PR, this wake ends in a pushed fix or in one comment on the PR saying what is failing and either why it isn't this PR's or what blocks the fix. A failure you already commented on this way needs no second comment. -->
    {"check":"game-gate","check_run_id":157497147094,"conclusion":"failure","details_url":"https://github.com/Oteryn/Oteryn-Game/actions/runs/51006333533/job/157497147094","head_sha":"f715e495d3f5525e5825a755501f7ba3b88ed10a","pr":"Oteryn/Oteryn-Game#4131"}
  </event>
</wake>

    The hold on group E item 1 (known_fail_rows.txt) is lifted. I had proposed preparing the stricter match now and enabling it only after the node boot repair. The owner's answer, verbatim: "no ale co to ma do tego jak i tak musimy odszuakc bledy bo jak sam wdizisz sa bledy ktorych testy i tak by nie widzialy, krotko". I read that as: do not wait, make hidden failures visible now.
    
    So implement it with the other harness fixes, right after items 2 and 3, and open its PR to staging without waiting for the server repair. Compare the first failing assertion as well as cause and root. Do not re-record signatures from a new run to get the list green: an entry whose recorded assertion no longer matches must show up as a new failure. Strip only values that change between runs, if any, and say which. List in the PR which rows turn red and why, and say plainly that it can turn other sessions' PR runs red once merged. No merge, as before.

## GROUP F (from parent, unverified, trace first)
Review findings, group F: full_row_w*.rs, staging 425bbdb288. Same owner instruction and rules; by reading only, not checked by me, so trace each first. `w10:222` means client_phases/full_row_w10.rs:222. The reviewer counts 17 of 32 W rows that cannot pass even on a healthy node.
    
    Small harness fixes, do these first:
    1. W10: w10:222 calls full_row_w22a::kill_and_open, which always looks up the kill for character 1 (w22a:29, 204); W10 fights as character 3. Pass the character index. Also: 150 s total budget (w10:303), and the start needs Hazard [1,1] (w10:131, 138), so no rerun.
    2. W15b: quest_journal.rs:7-41 rebuilds QuestState from the admission snapshot on each call, so the second query in one session gives RevisionMismatch (w15b:197, 210, 227). Keep one QuestState per session. Check character_core.rs for the same.
    3. W17: w17:191 compares whole Drome replies, whose disposition always differs. Compare state fields. The row still ends in Err (w17:250-267), because the ten fights and the reward are not written.
    4. Wandering NPC on its exact spawn tile: w09:1088, full_row_w11_journey.rs:135, w15a:257, w15c:210, w16:248, w19c:154. One shared lookup by identity within the wander radius (W19a already does it), also for G34, G09 and P05.
    
    Fixtures (declare every grant; never seed the result):
    5. W12: 10,000,000 gold not provided (w12:318-319, 407-408); not rerunnable.
    6. W02: needs level 250, and expects the lever position after the kill while the server returns the player to [33618,32523,15] (w02:379-393). W03: no level, lever about 1,270 tiles away (w03:139).
    7. W21: no reachable boss with a difficulty maximum; Phosphorus needs level 300 and relocation to (33679,32750,15) (w21:249-250).
    8. W15d: Way of the Monk progress and level 6 not seeded (w15d:163, 148-154).
    9. W22b: random prey list, Wealth Duplex and stamina of 840 or less not seeded (w22b:232, 254).
    10. W19c: UNCERTAIN, 80 gold for the trumpet (w19c:192-210); fireworks and toys not covered.
    
    Rows whose verdict is always FAIL:
    11. Literal FAIL: w05b:35, w06:27, w07:30, w19b:32, w19d:32, w19e:32. Last step always Err: w08:188, w13:236, w16:215, w03:293-298. W22b steps 2 to 5 (w22b:165, 190, 227, 247). Seed the items and write the effect step where the client has a way to do it; otherwise leave FAIL and report the missing driver.
    
    Timing and order:
    12. W01a (w01a:128, 192, 358, 247, 360) and W01b (w01b:498, 502): a correct server can still give FAIL. Compare the current position; accept the replacement rat within its spawn radius.
    13. W04 (w04:163, 117-131, 169): waits 175 s for a raid with a 24 h interval and accepts any warning text. W05a (w05a:144): waits for a reset nobody plans. Use the qualification clock or trigger and match the exact text.
    14. W13 makes shared character 1 a level-200 knight (w13:94), which breaks W01c (w01c:160-166); W23 leaves the home town changed (w23:238, 316). Use a dedicated character, or restore both.
    15. W09: 2 s race for the recast with file writes in between (w09:1378-1398); File::create_new and door revision 0 break reruns (w09:449, 1393, 1066).
    16. UNCERTAIN: single logout attempt right after combat: w06:89, w10:247, full_row_w11.rs:136, w13:217, W21. Use the retry loops in w22a:118 or w22b:342.
    17. UNCERTAIN: w22a:334 does not retry when the rat was just killed.
    
    Weak proof:
    18. W05d reads an epoch seeded by christmas_epoch.sql, so scheduling is not proved. W18 seeds ownership, auctions and podium stock in SQL without declare_seeded (w18:90-152) and leaves character 0 as owner (w18:282-300).
    19. Any creature or any refusal accepted: w01c:119, 166; w13:67; w06:85; w07:109; W19b, W19d, W19e.
    20. UNCERTAIN: the W23 reason in known_fail_rows.txt looks stale. Remove the row only if it passes.
    
    Suggested use: when the server repair allows a full run, items 1 to 4 plus group E items 2 and 3 should turn the most rows into real verdicts.

## GROUP H (from parent, unverified, trace first)
Review findings, group H: full_row_p*.rs, staging 425bbdb288. Same owner instruction and rules. I checked only H1 myself (by grep and by reading provision.py and qualification_fixture.rs); trace the rest first. `p01:568` means client_phases/full_row_p01.rs:568. By the reviewer's count, 17 of 24 P rows cannot pass on a healthy node, P15 cannot either, and P12b, P14 and P22a look sound.
    
    FIRST
    H1. Rows ask for fixture profiles and operations nobody implemented; they came with #4072 and stop in setup:
     - P01: `p01-sorcerer` (p01:1067), `--force-enflame` (p01:589, 1567)
     - P04: `p04-master-399`, `p04-task-board` (p04:185, 208)
     - P11: `p11-corridor-knight`, `item-<id>-<count>` (p11:976, 1000)
     - P22d: `p22d-sorcerer` (p22d:443) and log markers qualified_capacity, _step, _melee, _aggression, _combat, _combat_published (p22d:248, 482, 599, 1319-1326), which no server code emits
     - Also: full_row_w15c.rs:35 `w15c-sorcerer`; full_row_w09.rs:988, 1004 `w09-aid-audit`, `w09-inputs`; client_row_p04.rs `p04-master-*`, `item-N-1`; client_row_c20a.rs:145 `c20a`
     Search the lane branches behind #4072 before rewriting them, since the missing half may exist there. Use existing profiles and --items where they are enough. Add a test that every profile and operation a row uses is accepted by provision.py and by the node. New fixture code stays behind the qualification features.
    H2. Once H1 is fixed, P01 and P22d lose the socket in combat again, which blocked E10, E09, E08, E06, I10, I05 and S14a, S14c, S15a, S16c, S16d, S17a in the old run. Fix it with H1: one shared "retreat and log out, retry on Busy" on every exit of a hunt (P01, P02, P03, P05, P08, P09, P11, P22d, P23c), and a dedicated character for rows that change the build. P11 also drops three companions near living demons (p11:666-801).
    H3. P12c opens the PvP world through a process-wide OnceLock that already holds the normal one (world.rs:383-399, 1242; p12c:410). Key the loader by world and channel, and release the PvP characters too.
    H4. P01 prints only CAPTURED, never PASS (p01:66-70); P22d prints CAPTURED on an e2e_all line when P22D_CAPTURE_DIR is set.
    
    ROW AND SERVER DISAGREE
    H5. P04 expects refusal 0, server and P05 say 12 (p04:320-325). P07 expects SwitchDomain accepted (p07:323-343) and a gem on an empty wheel (p07:371-402); the server refuses both. P15 treats the refusal it expects as an error (p15:100-106, 274-285, 323-328; P14:303-316 is right). P05 decodes the trade window without the negotiated capability (p05:841; P08:320 is right). Decide from the reference which side is right; if it is the server, report it.
    H6. Always FAIL: p05:1009-1013 (stale, the Ammo slot exists), p08:554-558 and 573-577, p20:524-531 (contradictory Premium), p22b:88-105 and p23c:102-104 (fail on the correct refusal), p09:391-394, p12a:151-164 and 205-262. Where the feature is retired in the reference, the exact refusal is the thing to prove; otherwise seed the state or use the clock.
    
    FIXTURES
    H7. The shared character is a level-1 sorcerer: P17 needs level 8 for exiva, P20 a character without vocation (p20:279), P06 promoted, Premium, level 50 to 300 (p06:231-242, 314-336), P02 boss kills. Use dedicated accounts with declared profiles.
    H8. Not seeded: P05 5,000 gold, P07 gem gold, P18 forge materials (p18:259-270).
    H9. Chance or calendar: P02 (p02:201-240, 261), P03 (p03:126-133, 260-281; first reroll at :109 was Rejected, cause unknown, so log the detail), P04 (p04:96-140), P01 empty corpse (p01:897-899).
    
    SMALLER
    H10. NPC on its exact tile: p05:809-823, p08:289-302, p20:144-160; creature on its exact cell and race unchecked: p05:338-352, p01:310-407, p22d:128-179.
    H11. One logout attempt with Busy as failure: p22c:174-181, p06:191, p07:93, p12a:124, p12b:186, p14:121 and 174, p17:216, p18:171, p22a:178, p22b:187, p15:370 and 397. Use full_row_p05::logout_after_combat.
    H12. Order dependence: P01 after P02/P03 (charm fixture :37-46), P22c leaves a tracker entry that breaks P22d, P18:184, P20:275, P13:217-280.
    H13. Weak checks: p02:143-150, 241, 331-335, 351; p03:189-194; p06:272-280; p07:186, 211, 242, 261, 442.
    H14. Exact health and mana compared across a wait: p17:207, p06:293, 302, 383, 405. p22d:264-370 sends each step once.

## GROUP I (from parent, unverified, trace first)
Review findings, group I: full_row_c*.rs, staging 425bbdb288. Same owner instruction and rules; by reading only, not checked by me, so trace each first. `c02:61` means client_phases/full_row_c02.rs:61. The reviewer counts 13 of 16 C rows that cannot pass on a healthy node, C01 as timing-dependent, C05 as sound and C11 as partial.
    
    1. Final step always FAIL: c02:61-63, c09:52-53, c06:32 return PLATFORM_ADMISSION_GAP even after a clean journey (for C06 the reason is false: stage_scenarios.sh:387-388 supplies the grants). c07:181 and c19b:84 always end in Err; C19b also assumes a character without the starter kit (c19b:72). Return the journey result, but only where the journey really proves the register entry; rewrite C19b to check the kit per vocation.
    2. Level or vocation nobody provides (packet characters are level 1): C17b level 35 and 440 mana (c17b:204), C18b levels 60-120 (c18b:228), C08 level 10 (c08:170-173), C10 a soul spell from level 14 (c10:138), C07 level 15 (c07:72), C06 level 15 (c06:124, 161), C02 a level-6 Druid and a wand Sorcerer (c02:673-680). Dedicated declared characters, as C05 does with c05-exiva.
    3. C18b needs five spells no single vocation has (c18b:162-185, 221-224). One character per vocation.
    4. C04 step 4 looks for a spell pair with different primary and a shared secondary group, which player-spells.json does not contain (c04:326-347). Redesign it with same-primary pairs and separate timer checks.
    5. C12 waits for `c12_cast_clock` and `c12_harmony_damage` (c12:434, 577, 2576; client_row_c12.rs:1018), which the server never emits. Emit them only under qualification-cast-evidence, or measure from the client. c12:2496-2517 also searches `use_holder_wait purpose=`, while the server logs `event=holder_wait`, so the contention check never fires.
    6. C15 waits 780 s for +1 stamina, but above 2340 the server gives one minute per 360 s only after the first 600 s (c15:182-191; client_row_c15.rs:165). Preferred: start below 2340 or use the qualification clock.
    7. Gold that cannot be earned in time: C02 930 and 500 gold (c02:155-200, 579, 675), C06 190 (c06:170). Seed and declare it.
    8. C03 only fails on critical, perfect shot and fatal (c03:693-703, 767-787; stale reason at :42-44); equipped_offence.rs publishes effects 173 and 230 and the text "perfect shot". Grant the gear and assert those markers. Then also fix c03:659, 717, 720, where leech can pass on regeneration.
    9. NPC on its exact tile: c12:1688-1691, c07:226, c02:325-328.
    10. Logout during the fight lock: c04:462, c17b:334, c18b:345; retry loops beside monsters: c02:652, 692, c03:804, c09:415, 585, c15:179. Walk to a protection zone first, as profile_journey in world.rs does. Final logout result ignored: c01:355, c05:185-186.
    11. c01:171-205: a second rat hit breaks the armour check. Sum the hits.
    12. Weak proof: c06:228 accepts regeneration as healing; c17b:344-350 waits 100 ms and reuses an old receipt; C11 covers Battle Instinct only as inactive (c11:158, 387).
    13. UNCERTAIN: exact vitals across a wait (c01:314, c04:461, 470, c05:165, 181, c06:114, c08:206, c09:566, c10:174-177, c17b:313, 340, c18b:343, 355); chase timing (c01:229, 160-205); drained events (c07:114-115, 251-253; c17b:292-297); isolated sites (c08:328-344, c07:97-108); budgets below the sum of inner waits (c07:31, C08, C09, c04:504); 10 arrows (c02:602-612); spider near the regeneration test (c09:559-578).
    
    known_fail_rows.txt: the reviewer thinks all nine checked C entries are outdated and that they are test defects, not game gaps. The earlier rule holds: remove an entry when its row passes, never re-record it.

## GROUP J (from parent, unverified, trace first)
Review findings, group J: world.rs, the four sweeps, map files, staging 425bbdb288. Same owner instruction and rules; by reading only, not checked by me, so trace each first. Paths are in client_phases/. Good news from the same review: all 303 indexed rows are dispatched and planned, and every .full id has a driver.
    
    DO WITH THE HARNESS FIXES (after group E items 2 and 3):
    1. P1, lost failure: full_e2ef4_mount.rs:5-19 (called at world.rs:2938) turns a failed rat-reward lookup or first admission into an `E2EF4_GAP lifecycle` line nothing reads, so E01, E03, E04, E05, E07, S01, S03, S09 and S18 print no verdict and the shard can stay green. Emit FAIL for all nine rows. Same swallowing: full_e2ef4.rs ~202, ~210.
    2. world.rs:3478-3496 and ~3500-3620: sweeps, mp and core form one `?` chain, so one failure hides the rest. Collect errors and continue; the stage must still end red. Also full_e2ef6.rs run_dedicated_item_loss (`?` before the C20b row exists) and world.rs:4095 travel_to_spawn (follows a creature of any species).
    3. verdict::indexed returns nothing, so creature_sweep.rs:437 and quest_sweep.rs:2641 do not count a watchdog abort, and the next entry reuses the session. creature_sweep.rs:516 can wait 90 s without progress. Return the outcome and drop the session.
    4. world.rs:4231, 4243, 4248-4265 shop_journey: skips with Ok when Sam is off his tile. Match identity within the wander radius and make the skips errors.
    
    SWEEPS (opt-in, no hosted shard runs them; lower priority):
    5. npc_sweep cannot pass: placement_census runs in every batch and always has failures (npc_sweep.rs:419-486, 490, 552). Report the census separately. An unplaced NPC prints PASS (:462-470); print not-placed.
    6. npc_sweep.rs:1263 decodes shop windows without packed quotes although the client selects them. Use decode_npc_trade_window_selected.
    7. npc_sweep.rs ~1120-1145: exact spawn tile. :954-965, 1178-1192: a late reply is read as the next answer.
    8. creature_sweep.rs:988, 1314: reward-boss loot passes on an empty corpse. :663: the session is kept after hunt errors. :908: XP assumes no Premium, but provision_stack.sh:405-415 grants it when npc_sweep is also selected, and takes it from the account I07.full uses.
    9. quest_sweep.rs:189-216 and interaction_sweep.rs:383 silently leave out callbacks; list each as a gap. quest_sweep.rs:2719-2735 can overwrite a failed restore; :672, 740, 877, 1018 exceed the talk rate limit; :1013-1030 weak duplicate check; :2591, 2611 undo on the wrong character; :2520 30 s per step; :605-664 nearest NPC of any name.
    10. Greetings: "hello" (npc_sweep.rs:28) and "hi" (quest_sweep.rs:740, 877) are not accepted by Baa_leal, bo_ques, gabel, malor, ubaid, umar ("djanni'hah") and maryza ("hi maryza"). Take the greeting from content.
    11. Entries that always fail for lack of a driver, route or items: quest_sweep.rs 2422, 2443, 1416, 1419, 1732, 1746, 1013, 535, 795; interaction_sweep.rs 549, 1097, 1180, 1198, 1596-1609. Report them as harness gaps, separate from game failures, never as PASS.
    12. Repeat USE before the server's 200 ms gate: interaction_sweep.rs:1641, ~1121, ~1190; quest_sweep.rs:1015. Character not repositioned between entries: interaction_sweep.rs ~2007, quest_sweep.rs ~2594.
    13. map_journey.rs:55-70, 236-253: npc and monster_spawn samples can only be FAIL or SKIPPED, so the journey can succeed without one PASS for a kind. Require a minimum per kind. map_model.rs:213, 349: pz_border samples may be non-walkable.
    14. UNCERTAIN: creature_sweep.rs:624, 542; npc_sweep.rs ~1447-1540; interaction_sweep.rs:892, 1566; quest_sweep.rs:586.

## GROUP K (from parent, unverified, trace first)
Review group K: full_row S / I / M / E at 425bbdb2 (read-only reviewer; I have NOT verified these, trace each before fixing). Same rules as groups A-J: no loosened tests, no #[ignore], no raised timeouts, no hand-made PASS. Paths under apps/game-server/src/qualification/client_phases/; "s04c:224" = full_row_s04c.rs line 224. Some may already be fixed on your branches (I18c looks like your aeabd1e367; I17 rows were touched by #4131).
    
    P1
    1. Unconditional Err/FAIL even when every step works: I03 (i03:220), I10 (i10:217; validate_use_reply i10:104-115 errs even for Accepted/Committed), I14 (i14:214), I17d (i17d:328), M06 (m06:241), E09 (e09:625), E10 (e10:244), M10 (m10:57-64), S17a (s17a:74 at best MISSING-SERVER), S17b, S17c. Either add the missing last step and a real PASS, or list them as honest gaps; do not count them as covered.
    2. I18c: here() sends floor: -at.floor (i18c:288, used :391); server floor is +7 and encode_browse_field_intent rejects negatives. I18b (i18b:636-640) is right. Same negation in shared browse_field.rs:21 and :58, called from world.rs:3560.
    3. S04c: spam mute (s04c:224-238) is restored at admission (dispatch gameplay_transport/chat_intent.rs:1502-1520), but the row expects an Ok World line right after relog. Expect Muted, wait wait_seconds, then send.
    4. S15a: logout_after_combat (s15a:223-243) retries 70 s next to a live rat that renews the 60 s in-fight lock. Kill it or leave first, as S15b does.
    5. Prerequisites nothing provides: I17a (i17a:294-300) and I17b need no leather helmet, starter wears 3355; M11a (m11a:71-83) casts Levitate at login tile at level 1, the "levitate" profile (qualification_fixture.rs:101) is unused and there is no walk to a ledge; M09 (m09:453) knife 5908 has no seller, rod 150 gold vs 50 starter gold; E12 (e12:128-155) inactive hireling + private house; I05 (i05:113-135) 5,000 carried gold from rats in 300 s; S05 level/funds/house; S07 house and bed in Port Hope; S16b (s16b:266-267) character without vocation; S13c level for the party spell; I17c (302-327) sword 950 + quiver 400 gold; M08 (m08:473) 600 gold. I17c, M08 and M09's rod only have money if E06 ran earlier (market_scheduled_expiry.rs:264-330): seed gold per row.
    6. S06: "addon-acquisition" is required but no step earns an addon (s06:733-762); assert_eq!(armed, "armed") near s06:610 panics the whole stage; waits at s06:395 and ~518 give no watchdog progress.
    7. UNCERTAIN: S16c (188-196), S16d (154-161): no walking route Thais -> Dawnport, map not traced. S16c also FAILs at level >= 20 after a correct refusal (206-214). S16d needs a prohibited item (226-233).
    
    P2
    8. NPC searched only on its exact spawn tile, fails if it moved: s10:212, s16b:182, i05:201, i14:127 (also I11, I03), i17a:121, i17b:119, i17c:121, i17d:133, i18c:125, m08:195, m09:253, e09:272. Match by identity/name within a radius.
    9. qualification_spell_character.rs:300-323 refuses a profile unless the character is untouched: M11b (m11b:66-85), I19 (i19:210), S04c (character 0). I05 hunting with character 1 breaks M11b; M11b leaves level 9 and breaks I19. Fresh character per profile row.
    10. Both characters must see each other but are never placed: S04a, S14c, S19 (s19:490, 528).
    11. S02 (s02:448-457) compares both sessions as one tuple, so one reused session still passes; also needs exactly level 8 on rats in 300 s.
    12. viewer_join in s17b:16-34 and s17c:17-34 accepts any error, timeout included, as a refusal. Match the refusal code.
    13. S10 (s10:432) works only on Wednesday (Port Hope) or Saturday (Edron). Control the date.
    14. Exact timing: S15b (145, 199, 208) 2 s damage window; I18a (873) any nearby entity change counts as mutation; M11a (159) 100 ms; M09 (129) 50 ms. Wait for the specific event, filter to own actor/tile.
    15. Last client dropped without logout: S06 (~743), I10 (~155), I11 (~353), M08 (~442), M09 (543).
    16. Weak checks: S05 accepts DuplicateReplay (226), house entry without a position check (344-355), trivially true fresh-admission check (416); S13c does not record effects before the cast (332).
    17. E10 fixed purchase ids (e10:184, 207): a rerun on one database replays the old purchase.
    18. UNCERTAIN, needs a live run: E06 (125-133, 231) thousands of market queries without progress vs 90 s watchdog / 240 s limit; E09 (257-302) says "trade" to non-traders and may lose the session to the 20 s silence limit; I11 (169) seller of 2874; M08 crowbar target beyond the 160-tile route; M10 reason "look type 267 not served" looks stale (appearance_change/observation.rs:765).
    
    Rows judged to prove their entry regardless of order: S14a, S14b, I18b, E08 (E06 if inside the watchdog). Partly: S10, S15b, I18a. Order-dependent: S04a, S13c, S14c, S19, I11, I17c, I19, M11b. The rest cannot pass as written.
    Suggested order: 2, 3, 4 first; then fresh characters, placement and gold (5, 9, 10); then M11a and I17a/b; then 1. Two review parts are still running (client_row_*, remaining files); I will send them when done. No reply needed.

## GROUP L (client_row_*.rs, from parent 09:48Z, unverified, trace first)
P1
1. Registered replay cannot accept a real capture: P10.client no entry in capture_replays.txt; P11 S/e2e_p11.rs:49,57 reads p11-page.bin/p11-expected.txt but p11:566-577 writes others, e2e_p11_original_frame_replay (p11:231) unregistered (capture_replays.txt:92); W05a S/e2e_w05a.rs:29 w05a-countdown.bin only if countdown arrives (w05a:69-99): trigger one; S04a crates/client-ui/src/features/0043-vip/tests/e2e_s04a.rs:91,97 expects `number`, view has entry/group (0163_vip.sql:155-160); W15b S/e2e_w15b.rs:146-154,173-196,222-231 live seq into fresh session; M11a S/e2e_m11a.rs:22-39 constant content generation (right: e2e_c20d.rs:62-63). Same class: e2e_c07.rs:11-28,46-57; c16a:12-22,53-72; c17b:49,90-95; c17c:129-161; c19a:8-11; m05:70,113-117; m07:73-101. One shared replay-a-real-session helper.
2. Profiles no tool accepts (provision.py:11-15,46-49; node/serve/qualification_fixture.rs:36-55): C20a c20a (c20a:142-147); P04 p04-master-399/-400/-pool, item-3031-20, item-<id>-1 (p04:845-857,922,1189-1195,1248,1379,1392), full_row_p04.rs:185. Add to both lists or --items ID:COUNT.
3. encode_character_inventory (item_view.rs:554-586) refuses equipped items: E02 (e02:35-38,258), C06 (c06:51; ignores reply :43, captures only before). Capture raw wire payload.
4. Prerequisite never seeded (chars 0/1 level-1 Sorcerers): C17a 14/20 (c17a:26-29); C17b 35, 440 mana (c17b:145-163); C17d knight (c17d:51,69-72); S13a/b/c lvl 32 (s13c:185-240); W20b lvl 8 (w20b:57-64,131); M11a 12 (m11a:15-23); S16b (s16b:1-4,47-52); S08 PvP 8 (s08:121-134); I05/I15 Energy Ring (i05:25-31,i15:27-33); I14 meat (i14:17-24); M06 key (m06:84-94); P15 (p15:95-113,186); E06 bank gold; E12 (e12:52-55); W15a non-empty quest list (w15a:94-95). Walk refused: S07 ~566 tiles (s07:29-34), W16 ~590 (w16:113-116).
5. No verdict on success: C14 (c14:7-17), C18a (c18a:8-14,53-77), M07 (m07:6-14 wrong prefix), M11a (m11a:6-12,47-55). C09 always FAIL (c09:14-17).
6. FALSE GREEN: C16d (:22-33), C11 (:14-55), S15b (:65-94), W02 (:37-44), W11 (:41-46; :8 wrong key goshnar creature vs boss, S/e2e_w11.rs:11-12,121-124), C14 (:1-2). Drive the mechanic; until then uncovered.
P2
7. Outcome recorded, not required: i04:223 n04:62-67 p03:69 p08:58-88 p09:53-61 p16:31 p18:102-110 p20:123 p23c:45-65 p02:63 w03:82-85 w12:57 w15d:117-125 W17; s05:96 codes 4-10; I10 refusals only; P04 lacks kill progress/delivery/reset/soulseals. Missing half: M09 skinning, I06 loot, S01 shared XP, C02 ammo.
8. Value made by test: s06:96-100; c17c:91-100; S/e2e_p12c.rs:120-121; p19:220-224 never replayed (e2e_p19_replay_tests.rs:52-55); w01b:306.
9. NPC only on exact tile: c07:175 c16a:85-98 c16c:16-24 e01:86-99 e02:99-108 e09:97-115 i04:70-88 m08:165-180 m09:157-166 p20:36-49 P16 s10:119-132 s16a:151-164 w16:128-136; S10 weekday (s10:112-117). Good: approach in full_row_w05c.rs.
10. Any creature as target (root travel_to_spawn): c15:68-87 c17d:58-63 c18a:34-40 i06:50-60 n07c:96-112 s15b:34-44 w01a:162-172 w01b:182-194 w22a:46-56,73-77. Match species key.
11. Order dependence: C04 leaves char 1 at 100, C13 needs it; M01 (m01:823,939) C03 (c03:698,705-712) C20a (c20a:588-628) E05 (e05:178-186) E04 (e04:58-73) I16 P14; S11 empty highscore cut (s11:464) vs S13c.
12. Two verdicts after capture-write error: c02:12-15 c18b:169-175 i03:32-36.
13. Outer timeout shorter than inner waits: c10:14 c15:192 c20a:46 n07c:221 p04:1414 s11:737 w10:386 w20b:131 w22a:168. Do NOT raise; fit inner waits or report the inner step; else list for the owner.
14. One-shot reads: c15:76-87 c18a:42-49 i05:53 i14:30-37 m10:81 m11a:25-26 s04b:62-71,113-128 w01a:228-239 w05a:69-77 w15b:171-172 w24:74.
15. Object revision 0 assumed: m02:62 m05:124 m06:52 m07:93 m08:327 w15b:135.
16. No logout: C01 C02 C04 C06 C09 C10 C11 C14 C16a C16d C17a/b/d C18a/b E01 E10 I01 I03 I04 I06 I07 I12 I14 I16 M02-M08 M11a N07a-d P02 P03 P05-P09 P12a P12c P13 S18 W01a-c W02-W04 W05a W05c W11-W13 W22b. Ignored result: W15a/b/d W16 W17 W19a W20b W22a W23 W24, C13 observer.
17. C12 writes CAPTURED (:271-281) before durable checks (:293-443); create_new (:1546-1587).
18. s16a_capture.sh uses cargo +1.100.0 twice (e2eharness E11 fixes it).
19. UNCERTAIN: C18a index 1 (e2e_c18a.rs:166); C18b continue (:57-122); E10 coin source; S03 gates (:142-143); N01; N02; P21; C16a; W15b first 12 chests by x; W19a; W22b (:50-64); W24 cue 0 (:74-79).
Order: 5 + P10/P11 registry, then 1, then 2 and 4, then 6.
Coordinator 09:49Z: hold the -e2eharness-rv push until Codex findings on ec905e2d arrive; log_min_error item goes in that push.

## Group M

Review group M, the LAST part: full_e2ef*, mp/, hunt, small helper files at 425bbdb2. Static reading only; I have NOT verified these, trace each before fixing. Same rules (no loosened tests, no #[ignore], no raised timeouts, no hand-made PASS; known_fail_rows.txt: only remove rows that pass, never add the FAILs below to hide them). The login refusal fix comes first; without it no row runs. Paths relative to apps/game-server/src/qualification/client_phases/. KF = in known_fail_rows.txt.

Always FAIL and NOT in KF, so their stage goes red: C14, I04, I06, I07, I16; probably I01, I12, W15b. S03 can never PASS (MISSING-SERVER).

P1
1. Nine F4 rows (E01 E03 E04 E05 E07 S01 S03 S09 S18): finish_row (full_e2ef4.rs:2225) goes through require_platform_admission (2241), which turns Ok into Err (unit test 2274 asserts it); fixed Errs at 652, 793, 961, 1345, 1555, 1726, 1839, 1956. The reason (qualification.rs:2720) looks stale: connect_character uses platform_row_grant (world.rs:4892).
2. C14 (full_e2ef18.rs:397) always Err; InventoryCapacity is served and read in client_row_c03.rs:501, client_row_m01.rs:382.
3. I06 (full_e2ef3_e2ei-c.rs:491-498, 591, 1344) "missing server timestamps", but I15 reads committed_at (e2ei-d.rs:832-859).
4. I07 (e2ei-c.rs:1316) gap always Some; gold pouch 23721 + recipient unseeded; quiver 35562 needs PALADIN/NONE, default profile is sorcerer (run.sh:157); needs 403 gold in 120 s (1091).
5. P10 (full_e2ef6.rs:753) and C20a (1856) always MISSING-SERVER. P10 needs streak >=7 (594) and a knight (600) whose setup needs exura (429). C20a never passes receipt-loss-fields (1390), client_row_c20a.rs reads that table.
6. PvP on the no-PvP World: S08 (full_e2ef7.rs:4638), C20c/P16 (full_e2ef6.rs:2502), C16b (full_e2ef5.rs:1694), C16a (1880). Use the Open PvP World as full_row_s02.rs:258.
7. One sorcerer profile for rows needing others: C17d, P10 knight; C17c, C18a sorcerer/druid; S16a no vocation (full_e2ef6.rs:1321, also blocks C20a). Per-row profile.
8. Unseeded gold/level/Premium/items: full_e2ef7 S08 (3900), W20b (2585), P21 (5352, 5458), P19 (7404-7468), S13a/b (3019); full_e2ef6 C20a/b/c, P16 (1528), C20d (2595), S16a (1220); full_e2ef5 C16a-d (1251), C13, C16a/b, C17a/c/d no levelling; I16 7,500 gold (e2ei-a.rs:608); I04 (e2ei-b.rs:31-34); E05 fund_market only Paulie, outside the route window (full_e2ef4.rs:1101-1129), Naji is inside (client_row_p04.rs:842); P16 Henricus needs The Inquisition Quest (full_e2ef6.rs:2767); E12 house, hireling, 90,000 gold (hireling_food_readback.rs:37, hireling_lifecycle_checks.rs:99).
9. C20b (full_e2ef6.rs:2071) looks for the backpack on the ground, server puts it in the corpse (player_death_items.rs); client_row_c20b::capture (2065) errs when a main backpack exists, but the server gives a replacement bag.
10. C20c/P16 (2215-2271) quote mismatch reported as MISSING-SERVER, yet content/npcs/s10-nonquest.json binds the other blessings.
11. C18a needs empty hands (full_e2ef5.rs:2454-2463), starter kit fills both.
12. W15b quest_journal.rs:7-41 rebuilds QuestState per call; second query -> RevisionMismatch (full_row_w15b.rs:197, 210, 227). Keep one per session.
13. Waits over the 90 s watchdog without progress: full_e2ef7 463, 4756, 4797, 6066-6102, 979, 2722 (bounded_wait is a no-op at 2597, 4127, 7227); full_e2ef5 467, 4689, 3732, 1321, 3358; full_e2ef6 616, 693, 735, 1714, 2497, after 991. Report progress from real observations only.
14. NPC on exact tile: full_e2ef6.rs:1137-1144, 1574-1593; full_e2ef5.rs:1260-1273; full_e2ef20.rs:134 (187, 228); client_row_e02.rs:99; world.rs:4250 core shop logs skipped= and returns Ok, so no buy is tested and core stays green.
15. Core is one `?` chain (world.rs:3507-3640, full_e2ef3.rs:376-383, full_e2ef1.rs:1469-1584); first Busy logout fatal: e2ei-a.rs:108, e2ei-b.rs:613, e2ei-c.rs:461, e2ei-d.rs:184, full_e2ef1.rs:960, market_scheduled_expiry.rs:162, 236, hireling_food_readback.rs:463, full_e2ef19.rs:96. Use fixture_logout_retrying_busy and run_mechanic! (dev_client.rs:244).
16. combat_journey.rs:20-37 bare COMBAT_CHECK/SUMMARY lines for C01/C04: core alone gives C01.full FAIL (report.py:61-68, 108); with the row present report.py:162 raises "duplicate scenario result" and the whole report fails. Give the core slices own ids.

P2
17. Weak proofs: guild.rs:11; daily_boost.rs:133 (refusals pass); depot_search.rs:36, item_forge.rs:34; player_trade.rs:153; combat_journey.rs:54 (chase starts adjacent); q01_native_item_use.rs:376 require FishingMissingBait; spell_journey.rs:358; S04b full_e2ef19.rs:91, 203, 250-257; C14 full_e2ef18.rs:203, 307, 332, 375; S11 full_e2ef7.rs:397-410.
18. Skipped with Ok: hireling.rs:14, npc_shop.rs:2, 103, item_forge.rs:38, market.rs:41, stash.rs:36, prey.rs:37, imbue.rs:14/42/58, task_board.rs:22, vip.rs:37, player_trade.rs:35-60, browse_field, daily_boost, depot_search, death. Seed and fail on an unexpected refusal.
19. Rows 85-87 (S04b, C14, E02; world.rs:1899-1912) not wrapped in verdict::indexed: no watchdog or typed cause, invisible to row_selection.py. (You may already have changed this.)
20. Order/leftover state: W20a 120 s vs 160 s connect (full_e2ef7.rs:1321, 1139); party/PvP rows depend on S11 (3004, 6121); held Twist (full_e2ef6.rs:2235, 2664, 2727); C20d, S16a, C20a share character 1; E02 sells starter items (full_e2ef20.rs:211, 323); M02 may lose the rope for M07/I01 (full_e2ef1.rs:635-657); I12->I15 (e2ei-d.rs:116), I01->I16 (e2ei-a.rs:157), I06->I07 (e2ei-c.rs:474); E06 market clock not reset (market_scheduled_expiry.rs:49), seed_gold no-op with any gold (265); M09.client (q01_native_item_use.rs:298).
21. Peers left logged in on error: full_e2ef4.rs:849, 967, 1692, 1703, 1826, cleanup without InFight 1232, 1936; full_e2ef5.rs:1663, 2658; mp01_party_pvp.rs:47-57, 762-775; player_trade.rs:45-142; full_e2ef1.rs:878-882.
22. STEP-only routes needing doors/ladders: full_e2ef4.rs:276, 849, 967, 1253, 1654, 1703, 1831, 1860.
23. full_e2ef4_mount.rs reports a setup error only as E2EF4_GAP lifecycle: nine rows get no line and the shard can stay green (same path as in group J).
24. Exact vitals broken by a regeneration tick: full_e2ef5.rs:257, 457, 527, 2548, 3457, 3830, 4477; full_e2ef7.rs:2665, 2686, 2704, 2775, 2904-2977, 3178, 4582; full_e2ef1.rs:808, 819; e2ei-d.rs:951.
25. No deadline: full_e2ef7.rs:5924, 5937, 6692; e2ei-c.rs:1003; e2ei-d.rs:250; full_e2ef3.rs:277; full_e2ef20.rs:126; browse_field.rs:43, 89; npc_shop.rs:32, 55; player_trade.rs:106-144; core has no watchdog. Command cancelled midway but session reused: mp01 bounded (206), bots.rs:589, observations.rs:34.
26. Gives up on one ordinary refusal: P19 (6892, 6935, 7253-7283), S08 (6055), hunt (4511), connects without waiting for release (5636, 6370), barriers accept only [8,1] (6861, 2510); full_e2ef1.rs:977-997; hireling_food_readback.rs:139; combat_journey.rs:85, 113.
27. M05 uses 2177/2179 (full_e2ef1.rs:1175), register names 1638/1639 and 1629/1630. E02 never exchanges platinum/crystal (full_e2ef20.rs steps 22-30). hunt.rs:154 loots only the first entry. travel_to_spawn takes any species (world.rs:4107). full_e2ef3.md stale for I07, I08, I12, I13. I15 moves the character by database without declare_seeded (e2ei-d.rs:636-721).
28. UNCERTAIN: I12 (e2ei-d.rs:480-489, 525), I01 (e2ei-a.rs:394) gold per minute; combat_journey cases 2-6; MP01 610-619 vs 515-520; MP09 share copied from the server (159, 339); E07 (1427), E01 (621); store.rs:33, 145 first page only.

Judged to fully prove their entry: MP09, C19a, M01, M02, M03, M04, I08, I09, I13, I15.
This ends the review (groups A-M). Order: login refusal, then findings that hide results (15, 16, 19, 23 and L5/L6), then fixtures (7, 8), then the rest. No reply needed beyond the login message.


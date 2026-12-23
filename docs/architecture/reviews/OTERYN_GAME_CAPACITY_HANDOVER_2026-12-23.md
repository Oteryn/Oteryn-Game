# Handover of the capacity lane, 2026-12-23

The owner proposed on 2026-12-23 that the capacity lane hands its work to the E2E lane and to Server (S2).
The coordinator agreed to the split below on the same day. Condition: S2 starts stages 4 to 6 only after
#4161, the second repair PR and the promotion to `main`. This lane finishes `-capraid` (PC run, fixes, one
repair PR into `staging`) and stops. E2E takes the acceptance and load tests, points 4 and 5 of part A.

## Goal, not reached yet

200 logins at the same moment on one node, 95 % in game within 3 s, no refusals; then 500 and 1000.
No test has shown this so far. Design: `OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` (this branch).

## Done

PR #4162 is merged into `staging` as `7d91fc62ec9ecc610597c46163cba2f8c14f602a`. It is not on `main`.

## Part A, this lane finishes the open branch, E2E measures

1. Branch `claude/happy-davinci-ijz3wy-capraid`, head `518ae1af8ed5318d801865862e39b87795ecce69`, `staging`
   `7d91fc62` merged in. No PR yet. Contents:
   - a read runs as its own task, so a busy caller does not keep the database holder. Seen red and green on
     `9b8c05aa1a`;
   - a repeated field read of a step keeps the spell lane; an overtaken step is logged as
     `step_rejected_read_overtaken` and parked, not refused. **Never compiled in its tests, never run**;
   - live raids: discovery once a second and a pause after refused rounds. The pause compiled on the E2E
     branch; no test has run.
2. PC run: `~/oteryn-cap-pc/go.sh` in WSL `UbuntuNew` waits until no other compiler runs, then tests that
   head. Results: `~/oteryn-cap-pc/all.status`, logs in `out/`. Scripts: `captest/` on branch `-captest`.
   Expected: all cases green except the ten below; `red-dispatch` must fail both of its tests; Clippy and
   architecture check green.
   Ten cases that also fail on staging `0e218d8f`: c07_fire_deadline, drome_cube logout,
   logout_release_retry, outlaw_camp_journey, q115_dream_courts_encounters, server_save_sweep_projection,
   srx3_rotten_callbacks, store_holder_busy (two), task_board training_holder. In
   `character_authority_postgres`: oramond_survey and w05d_halloween_hare failed on `938c8772ce`.
3. Asked by the coordinator for the review of that PR:
   - the longest time the lane is kept. From the code it is one database pass, `DB_PASS_DEADLINE` = 2 s, not
     one statement. Test `a_stuck_field_read_gives_up_the_lane_at_the_pass_deadline` prints `LANE_WAIT`;
   - who is served meanwhile. `acquire()` callers queue. `try_acquire` callers do not: `level_up_live.rs:145`
     returns, so the live effect of a level-up may be lost (to check), `soul_kill_live.rs:122` stays queued,
     `player_trade/ports.rs:54` answers busy. Callers inside their own database pass still have to be checked.
4. Acceptance on the test server: one player for at least 5 minutes, then 10 of 10 logins at once. Ask before
   50, 100 and 200. 500 and 1000 are not approved on the PC. Keep the full SHA beside every result.
5. The login burst tools are not on `staging`. They are in commit `fdc32228ba`, `tools/qualification/capacity/`,
   reachable from `-capraid` and `-captest`.

## Part B, for Server (S2): logins side by side

1. Stage 4, chapter 13: the gate and the queue for the connection, lock order, conversion of the login, member
   lock and slot number. Not started in code. Today all writes use one connection.
2. Stage 5 and 6: more write connections. A login had 59 passes when last counted; the count after stage 3 is
   not measured. Chapter 13.7 explains why fewer passes are needed in any case.
3. Two passes of the first entry are saved in branch `claude/happy-davinci-ijz3wy-capentry`, head
   `a3b84d0eb9957b37be2b64c2864782d369c0f915`, six commits, no PR. It lands after the nbserver work.
4. The creature turn holds the holder, the runtime lock and the lane while it computes
   (`monster_profile_cycle.rs:348`, 23 s of about 110 s holder time in a run of 404 s).
5. Smaller findings: every step reads the ground from the database (about 100 ms); `current_session_at` runs two
   or three times a second for each player, caller unknown; equipment read in three passes on a cache miss;
   `listener.rs` polls every connection on each wake; `pg_settings` is read on each BEGIN;
   `spell_item_transaction.rs:161`, `admission_journal.rs:82`, raid scheduler and journal delivery about 5 % each;
   accounts exchange evidence at each login; an untrusted answer when the map in `shared_trust.rs` is full;
   check that `run_then_keep` uses `UnsettledWrites`.
6. Numbers: migrations 5212 to 5214 were reserved for this lane; 5212 is used, 5213 and 5214 are free again.
   Index 5212 is on the deploy list.
7. Codex review of the login work is due after 26 December, before `staging` goes to `main`.

## Rules that stay in force

- No raised limits or timeouts to pass, no weakened tests, no edited merged migrations, no force-push.
- One build at a time on the PC. No build or load on the VPS without asking; never prune there.
- Do not touch another lane's database or containers. Never print secrets or database URLs.

## Left behind by this lane, to remove after part A

- PC: `~/oteryn-cap-pc`, Docker volumes `cappc-cargo` and `cappc-target`, image `capbuild-pc:1`,
  `C:\Users\Public\cap-go.sh`.
- VPS: `~/oteryn-caplane`, volumes `capcargo-vps` and `captarget-vps`, image `capbuild-vps:1`.
- Branches: `-cap1a`, `-cap2`, `-capfix`; `-captest` only after the tools are no longer needed.

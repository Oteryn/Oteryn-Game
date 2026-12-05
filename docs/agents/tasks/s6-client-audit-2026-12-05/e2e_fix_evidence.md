# Client E2E repair evidence — PR #3783

Test-only repair of the four P1 classes reviewed on `401d6ab44b5f361f5e2260faabce3abb03e6f079`. The results below are local worktree evidence, not CI or independent review of a published SHA.

## 1. Test discovery

`apps/client/src/play.rs:166` mounts `audit_c10_tests`, and the analyser's auto-discovered `tests/play.rs:6` mounts `e2e_r00`. Both are reachable from `oteryn-client --lib` without Bevy. The twelve C10 bodies were registered as-is; passing them verifies discovery and their existing assertions, not full server-side scenarios.

| Row | `apps/client/src/play/audit_c10_tests.rs` | Existing boundary exercised |
| --- | ---: | --- |
| L11-118 | 15 | Coin Market confirmation and reinitialization lose the outgoing replay. |
| L11-119 | 53 | Depot open/refusal clears pending; no inventory move or custody is simulated. |
| L11-125 | 66 | Encoded gift quote and terminal unavailable result across Store reinitialization; no debit or credit. |
| L11-127 | 90 | House-transfer reducer applies an encoded destination acknowledgement; no item custody. |
| L11-132 | 149 | Training reducer rejects an empty reply with no pending command; no offline skill disposition. |
| L11-133 | 169 | Quest state rejects a delta with an outdated base revision. |
| L11-134 | 199 | Quest state refuses a delta without a base, then accepts it with the base revision. |
| L11-136 | 228 | Daily Reward reducer projects one receipt and a claimed wall. |
| L11-138 | 272 | Boss Reward reducer counts a moved result and not an empty result. |
| L11-139 | 302 | Daily Boost reducer regresses to the delayed reset epoch. |
| L11-150 | 325 | Exiva reducer keeps the decoded role list after an invalid reply. |
| L11-153 | 353 | Empty result with no pending Boss Encounter request; no reordered hazards. |

L11-102 (`apps/client/src/features/0010-analyser/tests/e2e_r00.rs:18`) sends actual KillLoot facts through `Outbox::push` and checks `gold` before logout and after re-entry. A fact for the retired mailbox cannot alter the fresh projection. This is a mailbox test, not a wire snapshot test. The twelve unrelated R00 bodies were removed; `e2e_coverage_r00.json` gives the missing input for each previously blocked row.

## 2. False-success paths

| Row | Test or ledger | Evidence |
| --- | --- | --- |
| L04-009 | `e2e_coverage_c08.json:51` | Blocked: after reply loss the owner has no switch destination or recovery lookup. |
| L12-206 | `apps/client/src/play/tests_audit.rs:329` | Logout/reinitialize clears a live report. The next requests traverse the real Session and report reducer; a replay for an earlier command is classified separately and the active result advances the visible report number. |
| L12-177 | `apps/client/src/play/tests_audit.rs:277` | Actual Session admission decodes queue position and retry delay, then installs generation two's spatial snapshot into a PlayView. No owner queue scheduler claim. |
| L12-217 | `apps/client/src/play/tests_audit.rs:476` | Actual Wheel commands read, resolve, and refresh a reshape offer over a scripted peer. The peer drops the resolution reply; re-entry projects the settled gem, revision, and funds with no second resolution command. |
| L09-018 | `e2e_coverage_r03.json:11` | Newly blocked: needs a durable committed house transfer with a lost reply and an authoritative destination lookup. |
| L13-283 | `apps/client/src/play/tests_audit.rs:150` | No client ack for the omitted probe; the production liveness handler answers probe 11 with the current applied sequence. |
| L13-284 | `e2e_coverage_c04.json:21` | Blocked: stale ack accounting belongs to the server's private liveness handler. The client harness does not exercise it. |
| L01-002 | `e2e_coverage_r02.json:6` | Newly blocked: the ambient input has no area provenance; batching a stale cue with silence masks the inter-frame playback. |
| L12-179 | `apps/client/src/bevy_shell/game_ui/options/tests.rs:455` | Apply must put the edited volume and scale into both live settings and reloaded preferences. |
| L12-182 | `apps/client/src/bevy_shell/game_ui/hud/battle/live_state_tests.rs:310` | Combat is available and a fresh target dispatches an attack; a decoded metadata reply after scope leave cannot re-enable the old target. |

## 3. Observed defects

| Row | Test or ledger | Evidence |
| --- | --- | --- |
| L08-017 | `apps/client/src/bevy_shell/login/bulletin_tests.rs:265` | January 13 and delayed January 12 both traverse the receiver and Calendar rendering; the displayed publication regresses without replacing the browser state in the test. |
| L13-241 | `apps/client/src/play/audit_c02.rs:74` | Actual pending Market funds queries decode two valid balance replies; the older reply regresses the published balance. |
| L13-242 | `e2e_coverage_c02.json:15` | Newly blocked: no distinct donor resource inputs were driven through the other features. |
| L13-243 | `e2e_coverage_c02.json:21` | Newly blocked: no revisioned position-keyed boss chest state and collection input. |
| L13-244 | `apps/client/src/play/audit_c02.rs:99` | An attributed XP push establishes `gained_xp == 37`; the analyser resync event resets it to zero. No occurrence-deduplication claim. |
| L13-245 | `e2e_coverage_c02.json:33` | Newly blocked: no independently revisioned public-chat membership event for this ordering. |
| L13-248 | `e2e_coverage_c02.json:39` | Newly blocked: no independently revisioned authoritative passability update for the corrected step. |
| L13-251 | `e2e_coverage_c02.json:45` | Newly blocked: unified spatial projection, no independently revisioned actor-type observation for both consumers. |
| L13-253 | `e2e_coverage_c02.json:51` | Newly blocked: profile-local personal pins have no server baseline/add event to reorder. |
| L11-093 | `apps/client/src/play/tests_audit.rs:211` | Two real Hazard Query intents enable valid responses; the delayed lower-sequence reply overwrites the newer hazard. |
| L11-137 | `apps/client/src/play/tests_audit.rs:237` | The old mailbox submits a real claim. A fresh pending query decodes the claimed offer, and the same claim cannot be resubmitted. The previous client defect does not reproduce; server exactly-once awarding is not asserted. |
| L13-307 | `apps/client/src/bevy_shell/game_ui/bosstiary/audit_cases.rs:5` | Real Refresh intents enable valid encoded cooldown snapshots; the displayed expiry falls from 9000 to 4000 on the delayed response. |

Delayed Market, Boss Encounter, and Bosstiary replies above are reducer-boundary characterization, not evidence that a mismatched reply passes Session validation. Retained defect tests have a positive initial projection and assert an observable wrong result; flip those assertions when the corresponding reducer behavior is fixed.

## 4. Timing

| Row | Test | Clock or synchronization |
| --- | --- | --- |
| L13-232 | `apps/client/src/play/tests_audit.rs:172` | A paused Tokio clock reaches real Session silence timeout and unusable state. A fresh session accepts its own probe and rejects old-generation wire traffic without an ack; no worker sleep or serve counter. |
| L13-294 | `apps/client/src/features/local-spell-action-bar/tests/item_cooldowns.rs:371` | A valid 750 ms reply enters the real bar reducer. The synthetic receipt timestamp holds elapsed time at zero, and the next tick dispatches spell 71 rather than the cooling item. Newly blocked for the combined inventory-use/lost-ack scenario (`e2e_coverage_c05.json:3`). |
| L03-007 | `apps/client/src/play/tests_audit.rs:626` | The real cooldown snapshot feeds the view at its receipt timestamp and again at exactly 900 ms. |
| L08-016 | `apps/client/src/features/0170-arena/tests/hazard_play.rs:17` | Arena polling and hazard rendering use explicit offsets from the snapshot's receipt time. The delayed reply remains a reducer fixture, not a live transport replay. |

## Local validation

Ran offline with `CARGO_BUILD_JOBS=5` after sourcing the local environment, using `/home/mole/oteryn-cache/codex-bin/cargo`.

```text
cargo test --locked -p oteryn-client --features bevy-shell --lib -- audit_c10_tests e2e_r00 tests_audit dated_event_reconnect_replaces_delayed_stale_bulletin_revision item_cooldown_result_selects_the_spell_fallback audit_c02 bosstiary_cooldown_keeps_newest_expiry global_options_apply_restart_and_cancel active_drome_reconnect_rejects_delayed_pre_disconnect_hazards stale_battle_target_reply_after_scope_leave
test result: ok. 39 passed; 0 failed; 0 ignored; 0 measured; 3288 filtered out; finished in 0.08s

cargo test --locked -p oteryn-client --features bevy-shell --lib
test result: ok. 3327 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 44.34s

cargo test --locked -p oteryn-client --lib
test result: ok. 1602 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 17.31s

cargo clippy --locked -p oteryn-client --features bevy-shell --all-targets -- -D warnings
Finished dev profile successfully (10.64s)
```

`cargo fmt -p oteryn-client -- --check` and `git diff --check` passed. No client Rust source file reaches 1000 lines. No new public function, enum variant, struct field, or trait method; no PostgreSQL cases or production changes.

## Changed files

- `apps/client/src/bevy_shell/audio/tests.rs`
- `apps/client/src/bevy_shell/game_ui/bosstiary/audit_cases.rs`
- `apps/client/src/bevy_shell/game_ui/hud/battle/live_state_tests.rs`
- `apps/client/src/bevy_shell/game_ui/options/tests.rs`
- `apps/client/src/bevy_shell/login/bulletin_tests.rs`
- `apps/client/src/bevy_shell/owner.rs` (test-only module removal)
- `apps/client/src/bevy_shell/owner/admission_tests.rs`
- `apps/client/src/features/0010-analyser/tests/e2e_r00.rs`
- `apps/client/src/features/0010-analyser/tests/play.rs`
- `apps/client/src/features/0170-arena/tests/hazard_play.rs`
- `apps/client/src/features/local-spell-action-bar/tests/item_cooldowns.rs`
- `apps/client/src/play.rs` (test registration)
- `apps/client/src/play/audit_c02.rs`
- `apps/client/src/play/tests.rs`
- `apps/client/src/play/tests_audit.rs`
- In this audit directory: `e2e_coverage_c00.json`, `e2e_coverage_c01.json`, `e2e_coverage_c02.json`, `e2e_coverage_c04.json`, `e2e_coverage_c05.json`, `e2e_coverage_c06.json`, `e2e_coverage_c07.json`, `e2e_coverage_c08.json`, `e2e_coverage_c09.json`, `e2e_coverage_c11.json`, `e2e_coverage_c12.json`, `e2e_coverage_c13.json`, `e2e_coverage_c14.json`, `e2e_coverage_r00.json`, `e2e_coverage_r01.json`, `e2e_coverage_r02.json`, `e2e_coverage_r03.json`, `e2e_coverage_r04.json`, `e2e_coverage_r05.json`, `e2e_defects_c02.json`, `e2e_defects_c06.json`, `e2e_defects_c14.json`, `e2e_defects_r03.json`, and this evidence file.

## Unfinished

The blocked ledger entries above are not coverage. P2/P3 findings outside the requested P1 repair remain outside this patch. Nothing was staged, committed, pushed, or submitted for review.

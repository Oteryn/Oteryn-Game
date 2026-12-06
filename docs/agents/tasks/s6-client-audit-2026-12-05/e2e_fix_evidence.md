# Client E2E repair evidence — PR #3783

Test-only repair of the four P1 classes reviewed on `401d6ab44b5f361f5e2260faabce3abb03e6f079`. The results below are local worktree evidence, not CI or independent review of a published SHA.

## 1. Test discovery

`apps/client/src/play.rs:166` mounts `audit_c10_tests`, and the analyser's auto-discovered `tests/play.rs:6` mounts `e2e_r00`. Both are reachable from `oteryn-client --lib` without Bevy. The twelve C10 bodies were registered as-is; passing them verifies discovery and their existing assertions, not full server-side scenarios.

| Row | `apps/client/src/play/audit_c10_tests.rs` | Existing boundary exercised |
| --- | ---: | --- |
| L11-118 | 15 | Coin Market confirmation and reinitialization lose the outgoing replay. reducer-level only |
| L11-119 | blocked | no production-entry test: reducer receives an injected refusal without a wire move or custody state |
| L11-125 | blocked | no production-entry test: reducer receives injected results without a wire credit or history entry |
| L11-127 | blocked | no production-entry test: reducer receives duplicate injected destinations without wire custody |
| L11-132 | blocked | no production-entry test: reducer receives empty bytes without a pending wire training request |
| L11-133 | blocked | no production-entry test: reducer is fed injected revisions without wire admission or mission contents |
| L11-134 | blocked | no production-entry test: reducer is fed injected revisions without wire admission or tracking state |
| L11-136 | blocked | no production-entry test: reducer receives one injected receipt with an already-claimed wall |
| L11-138 | blocked | no production-entry test: reducer receives injected moved and empty responses without duplicate wire delivery |
| L11-139 | `apps/client/src/play/audit_c10_tests.rs:54` | Daily Boost reducer regresses to the delayed reset epoch. reducer-level only |
| L11-150 | blocked | no production-entry test: reducer receives invalid delayed bytes rather than a valid stale wire role list |
| L11-153 | blocked | no production-entry test: reducer receives an empty result without a pending wire request or hazards |

L11-102 is blocked: no production-entry test exists because a retired `Outbox` cannot model stale wire traffic reaching the active tracker. Its hollow test file and mount were removed.

## 2. False-success paths

| Row | Test or ledger | Evidence |
| --- | --- | --- |
| L04-009 | `e2e_coverage_c08.json:51` | Blocked: after reply loss the owner has no switch destination or recovery lookup. |
| L12-206 | blocked | no production-entry test: replay uses a fresh-session command instead of an old-generation wire reply |
| L12-177 | blocked | no production-entry test: independent sessions bypass owner queue cancellation and retry |
| L12-217 | `apps/client/src/play/tests_audit.rs:243` | Actual Wheel commands read, resolve, and refresh a reshape offer over a scripted peer. The peer drops the resolution reply; re-entry projects the settled gem, revision, and funds with no second resolution command. reducer-level only |
| L09-018 | `e2e_coverage_r03.json:11` | Newly blocked: needs a durable committed house transfer with a lost reply and an authoritative destination lookup. |
| L13-283 | blocked | no production-entry test: client ACK assertion does not exercise server RTT sampling or visible latency |
| L13-284 | `e2e_coverage_c04.json:21` | Blocked: stale ack accounting belongs to the server's private liveness handler. The client harness does not exercise it. |
| L01-002 | `e2e_coverage_r02.json:6` | Newly blocked: the ambient input has no area provenance; batching a stale cue with silence masks the inter-frame playback. |
| L12-179 | blocked | no production-entry test: Cancel assertions omit the open draft and dialog state |
| L12-182 | blocked | no production-entry test: the Battle row is removed before the emblem so a dropped emblem behaves identically |

## 3. Observed defects

| Row | Test or ledger | Evidence |
| --- | --- | --- |
| L08-017 | blocked | no production-entry test: direct unversioned receive calls bypass the wire admission caller |
| L13-241 | blocked | no production-entry test: injected reducer results bypass session sequence and command-id admission |
| L13-242 | `e2e_coverage_c02.json:15` | Newly blocked: no distinct donor resource inputs were driven through the other features. |
| L13-243 | `e2e_coverage_c02.json:21` | Newly blocked: no revisioned position-keyed boss chest state and collection input. |
| L13-244 | blocked | no production-entry test: injected recovery starts a new interval without authoritative wire XP or deduplication |
| L13-245 | `e2e_coverage_c02.json:33` | Newly blocked: no independently revisioned public-chat membership event for this ordering. |
| L13-248 | `e2e_coverage_c02.json:39` | Newly blocked: no independently revisioned authoritative passability update for the corrected step. |
| L13-251 | `e2e_coverage_c02.json:45` | Newly blocked: unified spatial projection, no independently revisioned actor-type observation for both consumers. |
| L13-253 | `e2e_coverage_c02.json:51` | Newly blocked: profile-local personal pins have no server baseline/add event to reorder. |
| L11-093 | blocked | no production-entry test: injected reducer results bypass session sequence and command-id admission |
| L11-137 | blocked | no production-entry test: fresh scripted claimed state is not tied to settlement of the old wire request |
| L13-307 | blocked | no production-entry test: injected reducer results bypass session sequence and command-id admission |

The deleted Market, Boss Encounter, and Bosstiary cases were reducer-boundary characterizations, not evidence that a mismatched reply passes Session validation.

## 4. Timing

| Row | Test | Clock or synchronization |
| --- | --- | --- |
| L13-232 | `apps/client/src/play/tests_audit.rs:172` | A paused Tokio clock reaches real Session silence timeout and unusable state. A fresh session accepts its own probe and rejects old-generation wire traffic without an ack; no worker sleep or serve counter. reducer-level only |
| L13-294 | `apps/client/src/features/local-spell-action-bar/tests/item_cooldowns.rs:371` | A valid 750 ms reply enters the real bar reducer. The synthetic receipt timestamp holds elapsed time at zero, and the next tick dispatches spell 71 rather than the cooling item. Newly blocked for the combined inventory-use/lost-ack scenario (`e2e_coverage_c05.json:3`). |
| L03-007 | blocked | no production-entry test: fresh reducer snapshot bypasses lost-ack reconciliation and resource recovery |
| L08-016 | blocked | no production-entry test: injected reducer results bypass session sequence and command-id admission |

## Local validation

`cargo test -p oteryn-client --lib` passed all 1,583 portable client library tests. `cargo clippy -p oteryn-client --all-targets -- -D warnings`, `cargo fmt --all --check`, and `git diff --check` also passed. The Bevy-feature Clippy and library-test commands stop in `alsa-sys` because this environment does not provide the system `alsa.pc` package. No client Rust source file reaches 1000 lines. No new public function, enum variant, struct field, or trait method; no PostgreSQL cases or production changes.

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

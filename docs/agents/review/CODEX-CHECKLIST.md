<!-- Maintained by CP, who keeps this checklist updated. It is the review reference for the automated Claude PR review (.github/workflows/claude-review.yml) and for pre-push self-review. -->

# Pre-push self-review (D1456): catch what Codex would flag, before the push

Run this on your full diff (`git diff origin/main...HEAD`) BEFORE the single push. Fix every hit in the same push.
Every item below is a class that Codex has actually flagged on Oteryn PRs (P1/P2).

## Severity rubric (owner decision 2026-11-25)

Every reviewer (Codex sol and astra, Claude review, a person) grades with this
table. The grade follows the effect on a real caller, not the size of the code.

| Grade | What it is | Examples |
| --- | --- | --- |
| P0 | Security, value or save damage, broken `main` | auth or permission bypass; gold or items lost or duplicated; corrupted or unfenced character save; a red `main` build or gate |
| P1 | A real caller reaches a wrong result: a player flow, or a tool, workflow, gate or agent definition the repository runs | quest or dialogue cannot be finished or gets stuck; reward not granted, or a non-value reward (outfit, addon, flag) granted twice; action rolled back; server hang or blocked channel; migration or guard that rejects valid play; a gate that passes a PR it must hold; an agent or workflow file that does not parse |
| P2 | Content fidelity or a contained defect; behaviour still works | text differs from the source; item profile bonus missing or too small; wrong number in a description; NPC on the wrong tile nearby; a label such as "Unknown modifier"; stale docs or counts; a test that reads a retired file |
| P3 | Style and hygiene | naming, duplicated check, readability |

A reward of gold or items granted twice is value duplication, so P0.

Hard rule: a finding that does not name the `path:line` of a real caller (a
player, an admin or staff path, a tool, workflow, gate or agent the
repository runs, or CI for a broken `main`) that reaches a wrong result is at
most P2. A content-fidelity gap is P2 even when it is certain and real. The
grade follows the effect, not the file: a `content/*.json` error that makes a
quest unfinishable, drops a callback or blocks an offer is P1.

P2 content-fidelity findings are real gaps, not noise: the review owner lists
them (PR, `file:line`, finding, cited source) in one comment on the reviewed
PR, and the packet of the next content train carries that list and fixes them
as one group. They never block the PR under review.

## Persistence / SQL / migrations
1. **Unbounded reads.** Every SELECT/collect over players, worlds, rows, history, or a table cut needs a LIMIT, a page, or a proven small bound. (#2168 highscore_snapshot World cut)
2. **Role privileges in migrations.** A job or service role must be NOINHERIT with exactly the listed grants. Migrations must REJECT a pre-existing role that has extra direct privileges or memberships. Check both directions: grants made directly to the role and grants it reaches through a role membership. (#2168 0097)
3. **Lock before mutate.** Lock the rows (`FOR UPDATE`, in a stable lock order) before you delete or update rows that depend on them: ledger and skull rows, receipts. (#2203)
4. **Reject inconsistent inputs.** Empty consequences with a non-empty ledger, a missing receipt key, or an unknown cause: fail closed. Never treat them as a no-op. (#2203)
5. **Every new enum value or cause code needs a schema CHECK update**, plus a migration that adds it. (#2194 item_fee_burn causes)
6. **Idempotency and receipts.** Every value-moving write is keyed on a receipt. Include the epoch/reset id in the key when a reset can replay it (D1451). A retry must return the original outcome.
7. **Reconcile on restart/resume.** Every two-phase or external commit (Premium purchase, NPC bank, transfer) needs a resume/reconcile path that covers "committed, not acknowledged". (#2194)
8. **Migration safety.** Is it re-runnable? Do CHECKs drop or replace the right names? Do grants exist for every new table used by a runtime role?
9. **Validator matches the loader.** A Python or SQL validator accepts exactly what the Rust loader accepts: same fields, same bounds, same rejection of unknown keys.
10. **Indexes for paged twins.** A keyset or paged query and its count/next-page twin both use an index that matches their WHERE and ORDER BY.
11. **NULL in aggregates.** SUM, MAX and COUNT over an empty or all-NULL set: the code handles the NULL result (COALESCE, or an explicit None branch).
12. **Limits enforced atomically.** A cap (slots, stack, depot, offers) is counted and enforced in the same transaction or statement that writes the row, never in a read-then-write gap.
13. **Value conversion and grant-once.** Commit the input debit and output credit across persisted structures in one atomic write. Key login, migration and backfill grants to a durable grant-once identity. Grade P0 when a crash, relog, race or rerun can duplicate value.

## Session / transport
13. **Deadlines.** Every DB or presence write on the connection path runs inside the existing deadline (e.g. 10 s) or a bounded timeout, never unbounded. (#2164 connection.rs)
14. **Do not drop fields when relaying.** Kind, flags and rank must survive every hop (relay → session → client). Add an assertion test. (#2164 chat_relay online/offline kind)
15. **A capability gate on both sides.** A server frame is sent only when the capability was offered AND accepted. Add a test for a client without the capability. (#2202 pattern)
16. **Reconnect races.** A session prepared before an epoch/publish change must not write after it. Check the generation or fence. (#2167 known risk)
17. **Every end path closes durable state.** Logout, kick, disconnect, timeout, death and server shutdown each close or hand off the durable row a session opened (presence, lease, open trade).
18. **Fence and save outcomes are mapped explicitly.** Every variant of a fence or save result (stale generation, conflict, not found, transient) has its own branch. No `_ =>` that turns a failure into success.
19. **Wire outcomes match the spec.** Every error, rejection and success code sent to the client is the one the protocol document names for that case.
20. **One capability offer.** The capability set offered at boot equals the set offered per session. A capability is advertised only when its data source is loaded and reachable.

## Wiring / completeness (owner rule)
21. **A production caller exists** for each new function. Grep: no new `pub fn` that only tests call. It is composed in serve.rs or node, and registered in the dispatch.
22. **e2e through the real dispatch** in a named test, run by a named CI job. Check that the job's filter actually matches the test path.
23. **Tests deleted or weakened:** none. No `#[ignore]`, no `cfg(any())`, no loosened asserts.
24. **Deploy templates follow config.** A new required config key or environment variable is added to every deploy template, example env file and compose file that starts the binary.
25. **No duplicate test targets.** A test file is compiled by exactly one test target (`tools/repository/check_duplicate_test_sources.py`).

## Hygiene
26. **clippy `-D warnings` on all targets, and fmt.** No `explicit_counter_loop` or similar left in test code.
27. **Protocol codes.** No removed or renumbered codes (E8002). New codes are registered in the protocol registry and docs.

## Runtime / liveness
28. **Foreground vs background holders.** A request path never waits on a lock or slot that a background task (save, flush, sweep) can hold for long. Check lock order and that no guard is held across `.await` or I/O. (#3128)
29. **No silent end of a stream.** Every EOF or disconnect after a session is accepted (join, join_snapshot, dispatch) logs or returns its cause. A test asserts the cause, not just the close. (#3112)
30. **Overflow refuses, it does not wrap.** Additions to durable value (gold, bounty, counters) use checked arithmetic up to `i64::MAX` and refuse with a named outcome. Add a test at the bound. (#3115 ClaimBounty)
31. **Watchdogs bound the hang.** A watchdog or deadline covers the whole wait it guards (including retries and the shutdown path) and fails with a message naming the stage, instead of letting the job hang until the CI timeout.

## Recurring classes from the review retro (2026-11-18)
32. **A durable value moves in one transaction.** Boss death, chest, XP, quest settlement and their fallbacks commit together, or the code has a named recovery path. Test: fail between the writes, then replay. (#3263)
33. **No literal that an environment knob overrides.** When a harness or deploy setting replaces a value (route revision, port, limit), grep every literal copy of it; one source only. (route_revision 1109 vs 1116)
34. **Every new creation or admission path has a first-entry PG case** for each new character shape: create, enter the world, act once. (#3277 vocation first entry)
35. **One policy, one source.** A rule enforced in Rust, a validator and SQL is generated from or tested against one source with a parity test. (#3263 healer policy)
36. **Test-only code stays in test builds.** `cargo build --locked -p <package>` (no test targets) of the changed package is clean. (ungated `#[tokio::test]` in serving.rs)
37. **Exact counts and digests follow the data.** A change to rewards, tracks, catalogue, item profiles or placements updates every exact-count test (Rust and Python) and regenerates digests and pins; after the generators `git status --porcelain` is empty.
38. **Temporary files.** Tests and tools use `TempDir`, never a shared name or `temp_dir()` plus a pid.
39. **No blocking I/O on a frame or tick schedule** (Bevy main schedule, game tick): file, network and screenshot work runs off it.
40. **A feature flag is a boundary.** With the flag off, no route, job, worker or retention task of the feature runs or writes. A test proves it.

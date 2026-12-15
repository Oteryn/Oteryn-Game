# Delegating work and taking it back

A delegated agent knows only its packet. Most rework in this repository came
from packets that left out the base, the claimed numbers or the definition of
done, and from returned diffs that were pushed without review.

## How much to delegate at once

Send no more delegated tasks than results you can review and land in the
same day; unreviewed results pile up as open PRs that are later closed
unmerged. A delegated result lands on a branch; it becomes a PR only when it
is DONE or an `a` slice (`oteryn-dev` `references/mechanic.md`), and parked
work stays on its branch with a line in the tracking ledger, not as an open
PR.

## The packet

Write it as one self-contained file. Include, in this order:

0. **Consumer map (first, owner decision 2026-11-25):** for each symbol,
   value or behaviour the task changes: every caller and consumer, the
   invariants it touches, the scenario variants (solo and party, every
   consumer, error paths) and every test that asserts the changed value, all
   with `file:line`. The packet's writer reads callers and tests beyond its
   owned paths to confirm the map, within the `CONTEXT_ROUTING.md` read
   budget, and writes only inside the owned paths. A change that touches
   another subsystem's crate gets that owner's review of the map before code
   (`docs/architecture/subsystems/README.md`). For a risk class
   (`oteryn-coding`, *Risk classes*) the half-page plan follows the map and
   is reviewed before code.
1. **Task:** id, one-sentence goal, and whether the result must be DONE or a
   named PARTIAL slice (`oteryn-dev` `references/mechanic.md`, *What "done"
   means*).
2. **Base:** the exact `main` SHA to start from and the branch name. The
   worker's first step is to check that its `HEAD` equals that SHA, and to
   stop and report on a mismatch rather than build on another tree.
3. **Claimed numbers:** migration, capability, command and offer order,
   checked against `main` and open PRs at writing time.
4. **Owned paths:** the files and directories it may write. Everything else is
   read-only (read it freely for callers and tests); shared registration
   files are off limits (use the mounted directories and per-entry
   fragments).
5. **Scope and excluded scope:** what to build and what to leave alone, with
   the reference rules (manual note, TibiaData record, Canary/Crystal file
   and line) it must match.
6. **Success check:** the test or command that is red on the base and must be
   green on the result, named exactly (`oteryn-coding`, *Every task has a
   check*), plus the commands from `oteryn-dev` `references/local-checks.md`
   for the owned paths, and the pre-push list of `oteryn-coding` (*Before you
   push*). It must run where the worker runs: a PostgreSQL check only when
   the packet gives a database route (a PC lane's own database); otherwise a
   non-PostgreSQL test, with the PostgreSQL case run by the coordinator.
7. **Review:** for a Claude lane or child session that owns its branch,
   "you run the Codex review of your head and fix confirmed findings
   (`oteryn-review` §5 and its `references/batch-review.md`: one holistic
   whole-diff run, chunks only above about 1500 lines,
   every finding with no cap, pattern sweep, one batch fix)"; for a Codex lane, "no review, the coordinator
   reviews". Every content train PR and every PR with code in a risk class
   gets that review at effort medium, also when it carries `heavy-tests`.
8. **Report:** at most 15 lines: result, head SHA or diff name, commands run
   with pass/fail counts, open questions with options and a recommendation,
   what is still PARTIAL, and the line `Codex review <head SHA>: ...`.
   The launching session reads a Codex Cloud task's final message with
   `poll` or `status` from its own chat. A code-writing task's packet also
   says: "As the last step, write `.codex-status` at the repository
   root: line 1 is the `OTERYN_SETUP` line from
   `/workspace/oteryn-env/logs/setup-status` (or `OTERYN_SETUP MISSING`), line 2 is
   `RESULT DONE|PARTIAL|BLOCKED <one-line reason>`, line 3 the success
   check with pass/fail counts." The launching session reads that file from
   the task's diff and deletes it before committing. A read-only review
   packet writes no file. A task with status `error` and no diff died before
   any work (setup, network or capacity) and is relaunched from the same
   packet.

Keep the packet short and decided: write it for an engineer who has never
seen the repository, so it names the files, the function and type names, the
values taken from the source and the test for each step, and leaves open only
what any competent engineer would choose the same way. Point at repository
files (`AGENTS.md`, task card, README of a directory) instead of pasting them.
State what to do rather than what to avoid; a prohibition belongs only in the
limits below. Send Codex work (implementation packets, fix runs, any
code-writing run or work session) to Codex Cloud with model `gpt-6.2-sol` at
reasoning effort `medium` (owner decision 2026-12-15). Start each packet with
"Reasoning effort: medium."; a Codex lane on the PC that writes code uses the same
setting. Codex review runs in Codex Cloud, read-only, with `gpt-6.3-astra` only,
at effort `low` for a simple PR and `medium` for a complex one as the
run-selection table (`oteryn-review` `references/batch-review.md` §1) names,
never `high` and never `codex exec` on the PC (`oteryn-review` §5). Its
verified findings are fixed by a separate code-writing run (`oteryn-review` §5),
`gpt-6.2-sol` at `medium`.
Owner rule 2026-11-17 moved review to Codex Cloud; the owner decision of
2026-12-15 replaces every earlier Codex model and effort rule.

**Launch route (owner rule 2026-11-25).** Every session that needs Codex
Cloud (the coordinator, a lane, a child session) launches, polls and reads
its tasks from its own chat session with `scripts/codex-cloud.mjs`, using
that session's own login (`codex login --device-auth` in that cloud
session, never through the owner's PC). The owner's PC is not a launch relay: no
`cxnew`, `cxrev`, `cxgo` or other PC wrapper submits a task for a cloud
session. A session without a login reports that to the coordinator, which
launches for it from its own chat.
Repository subagents use the model and effort
set in their own `.claude/agents/*.md` definition: `oteryn-hard-worker` for a
risk class, `oteryn-impl-worker` for the rest.

Model tiers for every other Claude subagent, workflow agent or child session
(owner 2026-12-01): set the model explicitly, choosing the cheapest tier that
fits.
- `haiku`: mechanical work (lookups, listings, renames, log and check-run
  reads, regenerating files).
- `sonnet`: the default for delegated work, including security and integrity
  audits.
- `opus`: only risk-class design or contracts, a root cause `sonnet` did not
  settle, a logic conflict, a final P0/P1 verdict, or a deep audit whose
  reasoning is the work.
Escalate a tier only after a concrete miss, not in advance. Security and
integrity audits run as read-only Claude subagents, never in Codex Cloud (its
cyber-policy filter refuses them); never rephrase a prompt to pass that
filter. Codex review model and effort stay as set above.

Submit a Codex Cloud task with `scripts/codex-cloud.mjs` (2026-11-12: the old
`codex cloud exec --env "Oteryn/Oteryn-Game"` route answers "environment not
found"). It needs an existing `codex login` and the environment variable
`OTERYN_CODEX_ENV_CONFIG_ID` (set in the cloud environment; ask the
coordinator if it is missing). It reads the login file itself; never open that
file. Commands: `node .claude/skills/oteryn-waves/scripts/codex-cloud.mjs`
`check` (environment ready), `submit --prompt-file <packet> --branch <ref>
--title <tag> --model <gpt-6.2-sol|gpt-6.3-astra> --effort <low|medium>` (prints
the thread id; always pass the model and effort explicitly: `gpt-6.2-sol` `medium` to
write code, `gpt-6.3-astra` `low` or `medium` to review), `poll <thread>`, `status <thread>`,
`send <thread> --prompt-file <follow-up> --model <model> --effort <effort>` (without
`--model` or `--effort` a run defaults to `gpt-6.2-sol` at effort `medium`, the
code-writing setting; a review always passes `--model gpt-6.3-astra --effort <low|medium>`), `list`. The `codex
cloud exec` command cannot choose a model or effort, so it never starts a
task; use it only for `list`, `status` and `diff`. It calls the desktop
client's internal RPC, not an official API: if it fails, report the error
verbatim and do not retry a submit blindly.

## Risk-class packets: inventory, class sweep, self-check

Owner decision 2026-12-09, after first-round reviews of risk-class PRs kept
returning P1s in paths the packet never named (missed commit paths, House and
offline scopes, ownership changes, lock order) and pushes that had never
compiled. Paste these into every risk-class packet and every fix packet:

- Inventory first, code second. Before writing code, list in the report every
  caller, commit or write path, scope kind (Channel, House, Activity,
  offline, ownership or generation change) and lock site the change touches,
  each with `file:line`. A path left out of the inventory is a finding.
- Fix the class, not the line. The fix list is the verified tree-wide sweep
  of `oteryn-review` §7: every instance of each finding's class, sibling tests
  in other crates or languages included, plus the class guard test. Instances
  outside the packet's owned paths are reported `OUT OF SCOPE` for their
  owner, never left silent.
- Self-check before the push: review the diff against
  `docs/agents/review/CODEX-CHECKLIST.md` (a Codex worker at its packet
  effort, `gpt-6.2-sol` medium; a Claude worker at effort high) and put the result in the report
  (`oteryn-coding` *Before you push*, item 5).
- Never push an unbuilt crate. Route the pre-push build by dependency, not
  only by changed crate: `cargo check --tests` in Codex Cloud covers changed
  crates that do not depend on `oteryn-gameplay-dispatch`; dispatch and every
  crate that depends on it (for example `oteryn-game-server`) are built and
  tested on the PC lane or left to CI, and the report says which. A build is
  not a PostgreSQL run: the PostgreSQL pre-push rule of `oteryn-dev`
  `references/ci-merge.md` still applies.
- Size is a warning, not a split order. A risk-class change past about 800
  hand-written lines or spanning several paths is split only when the parts
  are independently reviewable and mergeable (`AGENTS.md`, *Work in
  batches*); an owner and its consumer stay in one PR.

The coordinator checks that a packet carries these lines before forwarding
it; a lane packet without them goes back to its lane.

## Limits to paste into every packet

The receiving agent cannot see this skill, so paste these lines verbatim:

- No Docker, no new third-party dependencies, no network access beyond what
  the task names; use only the database route this packet gives.
- Codex Cloud runs light checks only: `cargo fmt`, `cargo check` and Clippy
  of the changed crate, the named unit tests of the changed crate, and the
  focused non-Cargo checks the packet names for its paths (for a `.claude/`
  or governance change, the Python validator and its tests). No full
  workspace build, no full nextest, no PostgreSQL tests, no node boot and no
  heavy suite in Codex Cloud (owner 2026-11-30, repeated 2026-12-01). A
  required check Codex Cloud cannot run is run by the coordinator or a PC
  lane (item 6) or is left to GitHub CI; the packet says which. The
  dispatch crate (`oteryn-gameplay-dispatch`) is never compiled in Codex
  Cloud, not even for one named test: its build is OOM-killed there even with
  one Cargo job. Its tests run on the owner's PC lane or in GitHub CI (owner
  2026-12-03).
- Never weaken, skip or delete a test; never hand-edit pins or digests; never
  edit a merged migration.
- Never read credentials, tokens or `.env` files; never print a database URL.
- Do not commit notes, logs, validation JSON, `__pycache__`, evidence scratch
  directories or `*-FINAL.md` working files.
- Codex and child sessions: push only the packet's own branch, and only when
  the packet says so; never open PRs, merge or label. Repository subagents (`.claude/agents/`) push
  their own packet branch and report as their definition says, and never
  merge or label.

## Taking the result back

Before a returned diff goes onto a branch:

1. Apply it to a worktree on the packet's base and check it against current
   `main`: `git fetch origin main`, then
   `git merge-tree --write-tree origin/main HEAD`. Merge only on a conflict
   (exit 1, or GitHub reports the PR conflicted; `oteryn-dev`
   `references/ci-merge.md`, *Before every push*). Any other non-zero exit is
   an error to fix.
2. Read the full diff. Reject or trim: files outside the owned paths, stray
   notes/logs, weakened assertions, `#[ignore]`, hand-edited digests,
   renumbered migrations of other mechanics, unrelated refactors.
3. Check the claimed numbers are still free on `main`.
4. Run the success check and the validation yourself; the agent's own report
   is a claim, not evidence (`oteryn-verify`).
5. Review it (`oteryn-review`), push one commit with the result, then open or
   update the PR (`oteryn-dev` `references/mechanic.md`, *The PR*).

**Watching a Codex Cloud task (owner 2026-12-01).** The session that
launched a task checks it every 5 minutes until it ends, and records at
launch the time and, for a code-writing task, the branch head SHA. Each
check runs `poll <thread>` (a terminal state means finished) and, for a
code-writing task, `git ls-remote origin <branch>`; a changed SHA is
progress and restarts the clock. A finished task is read at once and its
diff taken back (below); it never waits for the next check. For a
code-writing task, real progress is a new commit or a new diff in the task,
never `IN_PROGRESS` or a reply: no new commit or diff for 30 minutes from
launch or the last change, or no step at all 15 minutes after launch, is a
stall; report it to the coordinator and relaunch from the same packet. A
read-only review task (`oteryn-review`) produces no commit while it traces
callers, so it is not stalled for lack of one. A review that ends without
a result is not simply resubmitted: first reconcile from the live task and
the PR (`docs/agents/OWNER_FUNDED_AI_POLICY.md`, failed or ambiguous
trigger). Resubmit only when the first request never started (no step, its
environment never came up) or a replacement is separately authorized;
otherwise it counts as that head's review.

A task that died without a result (capacity error, timeout) is restarted from
the same packet, not silently dropped. Track every delegated task until its
result is merged, rejected or explicitly parked.

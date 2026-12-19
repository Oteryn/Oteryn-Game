---
name: oteryn-dev
description: Router for landing a change in Oteryn-Game - the path from task card to merge, the rules that hold at every step, claiming migration/capability/command numbers, building a mechanic's file set, local checks, pins, CI, conflicts, content trains, red main and merging, and which other oteryn skill to load. Load first for any change to this repository, including a red game-gate, a pin-check failure, a number clash or a conflicted PR.
---

# Landing work in Oteryn-Game

This skill records current repository practice. It grants no authority:
merging, labelling, re-running and pushing stay with whoever the owner
authorised (root `AGENTS.md`, *Repository boundaries*). Machine contracts win
over this text (`docs/agents/BUILD_TEST_MATRIX.md`, *Machine authority*); if
they disagree, fix this skill in the same change.

## The skills and when to load them

| skill | load when |
|---|---|
| `oteryn-dev` (this) | any change: the path below, the rules, the scripts |
| `oteryn-coding` | before writing Rust, SQL or test code |
| `oteryn-debugging` | something fails or misbehaves, before a fix |
| `oteryn-review` | before landing or marking ready; when review findings arrive |
| `oteryn-verify` | before any claim: done, fixed, green, mergeable |
| `oteryn-waves` | planning more than one change, delegating, landing a content train |

## The path of one change

| Step | What | Read |
|---|---|---|
| 0 | Find the code: locate with `rg`, read line ranges, delegate wide searches | `references/navigation.md` |
| 1 | Task card, nearest `AGENTS.md`, reference rules; subsystem lane and consumer map; a risk class gets a reviewed plan before code | `references/content-world.md` (*Reference sources*), `docs/architecture/subsystems/README.md`, `oteryn-coding` (*Risk classes*) |
| 2 | Claim migration / capability / command / offer numbers against `main` **and open PRs** | `references/mechanic.md`, `scripts/next-free-numbers.py` |
| 3 | Write the check that goes red, then the code; capability file set, migrations, tests in mounted dirs | `oteryn-coding`, `references/mechanic.md` |
| 4 | Content, imports or pins touched: regenerate, pin-check, integration counts | `references/content-world.md` |
| 5 | Local checks for the changed paths, including jobs CI runs only after the merge, and the pre-push list | `references/local-checks.md`, `oteryn-coding` (*Before you push*) |
| 6 | Review your own diff; PR from the template with a parity table; DONE or a named PARTIAL | `oteryn-review`, `references/mechanic.md` (*The PR*) |
| 7 | One push; CI, red checks, conflicts, `heavy-tests`, content train, merge, red `main` | `references/ci-merge.md` |

Read only the reference for the step you are on. Step 5 is never skipped:
a push without it usually costs a full CI cycle and a second push.

A worker running from a packet (`.claude/agents/`, Codex, a child session)
does steps 0-6 and the push its packet allows, then reports; step 7 belongs
to the coordinator.

## Rules that hold at every step

The references point here instead of repeating these.

- Code is written by Codex Cloud (owner 2026-12-02). Claude sessions plan,
  write packets, review, integrate and push. They do not write product code,
  tests or content themselves unless it is truly needed: a Codex Cloud
  provisioning outage, a merge-conflict resolution, a generator run or a
  one-line mechanical edit. Codex Cloud runs light checks only. The required
  pre-push checks stay with the lane's owning session: for a game-server change
  into `staging`, its PostgreSQL partitions on the PC's staging checkout
  (`references/ci-merge.md`, *The staging integration branch*).
- Claude sessions run no heavy work in their own container (owner
  2026-12-05). Codex Cloud runs only the light checks of its own task (the
  rule above). Everything heavier, such as builds, cargo, generator runs and
  the required pre-push PostgreSQL partitions, runs on the PC with Codex CLI or
  the PC scripts. That includes regeneration after a conflict. A session's own
  container runs only git plumbing for a push, small reads, the text edits of a
  conflict resolution or a one-line mechanical edit. A heavy command found
  running in a session is stopped and moved.
- Review first, CI last (owner 2026-12-02). The `-rv` branch is the same
  candidate, not a second authoring branch: the lane's one authoring branch
  freezes its head by pushing it to `<branch>-rv` (no PR, so no CI) and sends
  READY with that SHA; the Codex review runs on it. A repair returns to
  AUTHORING, is pushed to `-rv` as a new frozen head, and gets a delta review
  of that repair, repeated until a review finds no P0/P1 (owner 2026-12-02;
  a cosmetic or metadata-only repair gets none). The PR branch then receives that exact SHA,
  or the PR opens on it, so CI runs once on a reviewed head.
- A mechanic is DONE as the mechanics ledger defines it (the file
  `docs/agents/tasks/MECHANICS_STATUS.md` points to); anything less is
  "slice done" / PARTIAL. Report progress from the ledger's totals. Mechanic
  PRs leave the ledger alone; one docs PR per wave updates its rows (owner
  decision, 2026-10-29; `references/mechanic.md`).
- One mechanic = one branch = one PR, merged when DONE; the one exception is
  an `a`/`b` split (`references/mechanic.md`).
- Work in progress is limited (owner 2026-11-25): finish and merge before
  starting new work; at most one content train in CI plus one in build.
- A change that touches another subsystem's crate needs that owner's review of
  the consumer map before code (`docs/architecture/subsystems/README.md`).
- Main red: revert the culprit PR at once. The revert tree must equal the last
  green `main` tree, or, when independent PRs merged after the culprit, the
  revert must be the culprit's exact inverse. A forward fix only when a revert is impossible, the fix
  is already green, or it meets the hotfix conditions, which merge it before
  its CI finishes (`references/ci-merge.md`, *Red `main`*).
- Tests stay as strict as they were: a red test is fixed, not skipped,
  ignored, quarantined, loosened or deleted.
- Generated pins, digests and derived registries are regenerated by their
  generator (`references/content-world.md`).
- A merged migration is history: fix forward with a new one.
- Push a branch only for work that becomes a PR or a train unit; Codex and
  worker results land in the target branch as commits, not in branches of
  their own. Whoever finishes or drops a task lists its leftover branches in
  the task record. `branch-cleanup.yml` deletes, weekly, the
  `claude/happy-davinci-ijz3wy-*` branches older than 14 days whose content is
  on `main` (tip on `main`, empty own diff, or the head of a merged PR) and
  that head no open PR; its run artifact lists each branch and SHA for a
  restore (owner 2026-12-13).
- Shared branches only move forward by new commits; CI starts from a real
  push. Re-run a job at most once, and only for an infrastructure death or a
  known lock-timeout signature (`references/ci-merge.md`).
- A green check counts for the head SHA it ran on, nothing else.
- `.github/workflows/**`, `.github/repository-policy.json` and
  `tools/repository/**` change only with the owner's consent for that change.
- Credentials, tokens, `.env` files and database URLs stay unread and
  unprinted (`set +x` before exporting a URL in a script).
- CipSoft game and login servers are off limits, and so is getting around any
  site's protections (captcha, Cloudflare, login, spoofed user agent).
- A new third-party dependency goes through the custody review its
  `Cargo.toml` change triggers.
- Read line ranges, not files (`references/navigation.md`).
- Evidence and scratch output larger than a few MB, and archives
  (`*.tar.gz`), stay out of git; every clone and cloud session pays for them.
- Claims need fresh evidence (`oteryn-verify`); another agent's report is a
  claim.
- Branches are cleaned up by the lane that made them (owner 2026-12-14).
  Merging a PR deletes only its head. When a PR or train merges or closes,
  the lane lists its other branches for that work (sub, pair, bak, wip,
  test vehicles, train units, closed drafts) and checks that each one's
  work is on `staging` or no longer needed. It sends the coordinator a
  `suffix sha` list, and the coordinator deletes them from the PC with an
  archive ref. A branch whose work is not on `staging` stays, and goes to
  the owner.

## Scripts

- `scripts/next-free-numbers.py [--ref origin/main]` - next free migration,
  capability, command, mechanic ordinal and offer order across `main` and
  open PRs; run it when claiming numbers and again before pushing.
- `scripts/main-health.sh [runs]` - last post-merge runs on `main` with the
  failing leaf jobs; run it before any merge round.
- `scripts/dup-migrations.sh [ref]` - prints any migration number used twice
  on `ref` (default `origin/main`), then each migration name (file name without
  its number) used twice as `name: ...`; a new number line is a P0, a new name
  line is a duplicate migration to remove.

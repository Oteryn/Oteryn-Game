---
name: oteryn-waves
description: Planning and running Oteryn-Game mechanics as waves - choosing and slicing mechanics, checking that parallel units share no files or numbers, pre-assigning numbers, writing delegation packets for Codex or subagents, landing a batch, and closing a wave with the ledger update and a retro. Load when planning more than one change, delegating, or landing a batch.
---

# Planning and landing waves

A wave is 3-4 mechanics built in parallel and landed together. Parallel work
is fast only while the units truly share nothing; most lost time in this
repository came from shared files, reused numbers, unreviewed returns and
pushes that CI had to judge.

## 1. Choose and slice

- Take the work from the mechanics ledger (the file
  `docs/agents/tasks/MECHANICS_STATUS.md` points to). Order, by owner
  decision: logic that exists with only test callers first (wire a real
  caller and a test), then PARTIAL rows missing one piece, then MISSING rows.
- One mechanic = one branch = one PR; the `a`/`b` split for a mechanic too
  big for one PR is in `oteryn-dev` `references/mechanic.md`.
- Work is split by subsystem lane S1-S9 (`docs/architecture/subsystems/README.md`):
  each lane's owner session writes its own crates. A slice that needs another
  subsystem's crate waits for that owner's review of its consumer map.
- Each slice is a tracer bullet: a thin path through every layer it touches
  (rules, storage, caller, wire, test), not one layer done completely. Write
  the blocking edges between slices explicitly.

## 2. Check that the wave can run in parallel

For each unit list the files it will touch, then look past the list:

- **hot files** no two units may share: routing, dispatch, registries,
  `connection.rs`, golden files, the capability capacity constant;
- **hidden shared surfaces:** migrations, `Cargo.lock`, generated content and
  pins, registry fragments with neighbouring numbers, and one runtime resource
  (a shared PostgreSQL database: each lane gets its own);
- **contracts:** two units that change one type, trait or protocol message
  contend even in different files.

Units that contend move to the next wave; doubt about one unit never holds
back the rest.

## 3. Pre-assign numbers centrally

Run `oteryn-dev` `scripts/next-free-numbers.py` and give each unit its
migration, capability, command and offer-order numbers in its packet. No
worker picks its own number.

## 4. Write the packets and dispatch

One self-contained packet per unit: `references/delegation.md` has the format
(consumer map first, base SHA the worker verifies, numbers, owned paths, the
red-then-green success check, effort by risk, limits to paste) and the rules
for taking results back. A risk class gets its reviewed plan before code
(`oteryn-coding`, *Risk classes*). Dispatch the whole wave at once, and only
as many units as you can review and land the same day.

Work in progress is limited (owner decision 2026-11-25): finish and merge
before starting new work, and keep one content train in CI plus one in build.

## 5. Land the wave through one content train

Owner decision 2026-11-25. The train is the one way finished units land
together; `oteryn-dev` `references/ci-merge.md`, *The content train*, has the
mechanics.

1. Review each returned unit (`oteryn-review`) and push it to its own unit
   branch. A unit is a coherent piece that can be dropped alone. The risk
   class of a unit matters more than its size; there is no line cap.
2. One writer owns the train branch `claude/happy-davinci-ijz3wy-ctrain-N`,
   cut from a fresh `main`. The writer merges the unit branches with the
   merge drivers and regenerates the derived files once.
3. Run what the PR gate never runs on the train tree, on a PC lane when one is
   available: Node boot and the integration shards (`oteryn-dev`
   `references/local-checks.md`, *Jobs that only run after the merge*). Label the
   train `heavy-tests`; the train's Codex review follows the per-PR rule
   (`oteryn-review`, *Independent review by Codex*) and runs on
   `gpt-6.3-astra` at effort medium even with that label.
4. A red unit leaves the train: bisect by unit, fix the unit on its own
   branch, rebuild the train from the units left. A main-red fix goes outside
   the train. A unit that changes after the train tested it stops the
   landing; test the train again.
5. Train green: check `main` health (`oteryn-dev` `scripts/main-health.sh`),
   then merge the units one by one, back to back, with no other merge at all
   in between (`oteryn-dev` `references/ci-merge.md`, *Merge conditions*).
   After the last one, `git rev-parse origin/main^{tree}` (`origin/staging`
   while the staging flow is in use) must equal the train head's `^{tree}`;
   then close the train and hand the unit branches over for deletion
   (`oteryn-dev`, *Branches are cleaned up*). When the train changed a
   derived file beyond the units, the train PR itself lands instead
   (`oteryn-dev` `references/ci-merge.md`, *The content train*).

## 6. Close the wave

- One docs PR updates the wave's rows in the mechanics ledger with donor and
  Oteryn file:line evidence; mechanic PRs never edit it.
- Retro, once per wave, at most three lessons. Candidates are the things that
  cost a re-push, a re-run, a review finding or a fix in another PR; keep one
  only if someone reading just the final code would repeat it, and cite its
  evidence (PR or run id). Each kept lesson ends in exactly one of:
  - a CI guard test, when a script or test can detect the pattern (a P0/P1
    class that recurs becomes a guard test, not a note; owner 2026-11-25);
  - one line in the skill that owns that kind of work (`oteryn-coding`,
    `oteryn-debugging`, `oteryn-review`, `oteryn-dev`, this skill);
  - dropped, with the reason.
  Skills change only through a reviewed PR; an agent proposes the line, it
  never edits a skill on its own initiative mid-task.
- Prune at the same time: delete any skill line that, since the last pruning,
  changed nothing an agent did or contradicts a newer rule. A skill that only
  grows is decaying.
- Every second wave, compare the counts against the 2026-10-29 baseline:
  share of red post-merge runs on `main` (about 88%), PRs with follow-up
  commits (161 of 300), duplicated fix commits (68 in 300 PRs), cancelled
  gate runs (83 of 500), PRs with any review (none since 2026-10-21). A
  lesson that moves none of them after two waves is a candidate for pruning.

## Sources

Adapted, not copied verbatim: EveryInc compound-engineering `ce-work`
execution strategy (MIT: parallel safety check, hidden shared surfaces, base
SHA check, bounded batches, abort on unowned writes) and `ce-compound` (MIT:
the lesson test); mattpocock/skills `to-tickets` (MIT: tracer-bullet slices,
blocking edges), `writing-for-agents` (MIT: decided packets, positive
instructions) and `retro` (MIT: mechanical mistakes become checks);
steipete/agent-scripts `codex-first` (MIT: serialized landing, verify the
merged result); the owner's wave decisions of 2026-10-29.

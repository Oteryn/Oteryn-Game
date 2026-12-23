# Oteryn Game: parallel database work and simultaneous logins

- Date: 2026-12-22
- Status: **REVISION 3 REVIEWED. ALL SIX DECISIONS APPROVED BY THE OWNER ON 2026-12-22** (chapter 9).
  Chapter 11 answers each point of both reviews. Corrections made while building a stage are marked in
  place.
- Base read: `staging` at `a4f44a9a`.
- Reopens: `WP3-V2-ROOT-OWNED-BOUNDED-PGPOOL-V1`
  (`OTERYN_GAME_WP3_V2_SUPERSEDING_ARCHITECTURE_DECISION_2026-09-12.md`), criteria 1 and 2.
- Evidence classes used below: **code** (read in the source), **measured** (from CI artifacts),
  **estimate** (arithmetic on stated inputs). Nothing here was run: no build, no test, no PostgreSQL.

## 1. Goal and answer

The goal is 200 logins at the same moment on one node, 95% of them in game within 3 seconds and none
refused; then 500 and 1000. Hardware may decide how many fit. The design must not.

The design stops this today in four places, and all four have to change:

1. **Before the database.** Two evidence slots per node, a trust record that every login rewrites, and
   256 connections per node (chapter 3).
2. **Too many passes.** The code shows at least 63 passes and 620 statements for one login on one
   shared connection. A real login made 195 passes and was not in game yet (chapter 2).
3. **One connection and one table lock.** All durable work of a node runs one pass at a time
   (chapters 4 and 5).
4. **One task for all connections,** and a map refresh whose cost grows faster than the square of the
   number of players in view (chapters 7 and 8).

More database connections alone do not reach the goal. Fewer passes alone do not either.

## 2. What one login costs

Static count from the code for an existing character of level 8 or more, with a vocation, on an
ordinary channel, without house or queue. "Statements" counts BEGIN, the settings statement, every
query and COMMIT. Leaves that were not resolved are left out, so the numbers are lower bounds.

| Part of the login | Passes | Statements | Passes with the table lock |
|---|---:|---:|---:|
| Read character, staff ban | 2 | 13 | 1 |
| Evidence from Platform: account, then signing trust | 10 | 66 | 0 |
| Publish sources, compose, name lock, channel, chat name, assignment | 6 | 67 | 2 |
| Commit of the session | 1 | 49 | 1 |
| House restore, promotion, titles, badges | 6 | 37 | 4 |
| First entry (conditions, build, equipment, starter items, home town, position, ...) | 31 | 321 | 15 |
| After entry (hazard, arrival, charms, cast facts, automatic spells) | 7 | 67 | 5 |
| **Sum of the resolved steps** | **63** | **620** | **28** |

Not in the sum:

- a repeated round after stale evidence: 16 more passes and 176 more statements;
- optional services: about 11 more passes (character store 3, offline training 4, prey 4);
- the join snapshot: call names point to about 12 passes (achievement notices, inventory, quest log,
  fight modes, chat, trade, quick loot). This part is **not confirmed**;
- first-entry leaves that were not resolved: premium gate, wheel, equipment effects, party presence,
  progression binding, familiar.

Every one of these passes is awaited inline by the task that serves the connection, except the
evidence publication, which runs as a task on the root and is then awaited.

Facts that one login reads again and again: the session row at least three times in first entry alone,
the gameplay fence at least nine times, the character root in almost every pass, the scope assignment
twice in first entry, the pending respawn twice. The home town is written twice with the same value.

**Measured** (CI runs 50756384653, 50941948437 and 50961487174; logins one after another; marked by
their harness as not qualifying; the last run admitted 0 of 10):

| Fact | Value |
|---|---|
| Time until the connection was admitted | 4.5 to 6.3 s, for one login at a time |
| First entry | 1.5 to 4.0 s |
| Evidence and compose, per round | 0.18 to 0.67 s; most logins needed two rounds |
| Commit of the session | 0.19 to 0.89 s |
| Statement time inside a tagged pass | 3 to 5 ms; soulpit reads about 11 ms |
| Holder busy in 10 s windows | 25 to 84% |
| Refused checkouts in a 10 s window, last run | 403 to 1700 |

**One real login, counted.** CI run 51058819352 (debug build, throwaway branch, reported by the nbtest
lane) traced one login: **195 passes**. It was refused after 4,989 ms in the join phase `sessions`, so a
complete login needs more. The most frequent call sites:

| Call site (`durability/`) | Passes |
|---|---:|
| `character_authority.rs:379`, `:233`, `:320`, `:448` | 21, 14, 10, 5 |
| `admission_journal.rs:82` | 15 |
| `native_admission_source.rs:619`, `:508`, `:548`, `:602` | 8, 5, 4, 3 |
| `character_equipment.rs:1721`, `:1673`, `:1771`, `:1610` | 6, 3, 2, 1 |
| `character_promotion.rs:82` | 6 |
| `character_death.rs:501`, `runtime_scope_assignment.rs:757` | 5, 5 |

- The block that loads the character state runs **twice** in this one login.
- The 195 are **not split** into first passes, repeats after stale evidence, and retries. The 63 above are
  therefore a lower bound, and 195 is not yet the number of passes that are really needed.
- The run was made before the fix of the health census. Its times include stalls of the single node
  task, so only the counts are used here.

Two conclusions. One login alone already misses the 3 second goal, so parallelism is not enough. And
waits of up to 17.5 s occurred with the holder only 32% busy, so waiting tasks do not pick up a free
holder in time.

A pinned-count test follows in stage 0. It records every pass of one login by call site, so a new
pass shows as a named difference. It needs PostgreSQL and therefore runs in CI only.

### 2.1 What the goal needs

**Estimate.** The time one login uses a connection is

`S x t + W x f`, with S statements, t time per statement, W commits that write, f extra time for the
flush of such a commit. Connections = logins x that time / (3 s x 60% use x (1 - E)). E is the share of
time in which an unconverted pass has the node to itself (5.2). f = 2 ms and E = 20% are assumptions;
the statement-time probe measures f, and stage 4 measures E.

| Logins at once | S | t | W | Without flush and stops | With both |
|---:|---:|---:|---:|---:|---:|
| 200 | 620 (today, **lower bound** from the code) | 3 ms (today) | 30 | 207 | 267 |
| 200 | about 1,900 (today, extrapolated from 195 passes) | 3 ms (today) | 93 | 633 | 818 |
| 200 | 120 | 1 ms | 10 | 14 | 20 |
| 200 | 60 | 1 ms | 6 | 7 | 10 |
| 200 | 60 | 0.5 ms | 6 | 4 | 6 |
| 500 | 60 | 1 ms | 6 | 17 | 25 |
| 1000 | 60 | 1 ms | 6 | 34 | 50 |
| 1000 | 60 | 0.5 ms | 6 | 17 | 30 |

W = 30 for today is also an assumption. The second row takes the 195 measured passes and assumes the same
number of statements and writing commits per pass as in the static count (620 / 63 and 30 / 63). It
includes repeats and retries, so it shows what a login costs now and not what it must cost.

The target is therefore at most 60 statements and about 10 passes per login, about 1 ms per statement,
and **10 working connections, read and write together**, for the first target of 200.

**What the 3 seconds must also hold.** The call to Platform uses no connection but does use the time:
one call for the account, about 100 ms (assumption), plus the wait for a slot. With 32 slots, 200 calls
start within about 0.6 s. The time that remains for the database work of the last login is then about
2.3 s and not 3 s, which raises 10 connections to about 13. The burst test decides, not this table.

The time per statement has to be explained first: 3 to 5 ms is far above a local round trip. Candidates,
none proven: the shared listener task polls the pass late; the statement cache holds 100 statements and
one login uses more; every pass reads server settings at its start; the flush at commit;
`game_runtime_scope_assignment_history_valid()` (migration 0003:416) scans the whole assignment history
on every locked fence.

These numbers meet the reopening criteria: criterion 1, because one connection would need at least 372 s
of work for 200 logins against a 3 s goal, and criterion 2 if chapter 5 is accepted.

## 3. Queues before the database

### 3.1 Trust: why logins make each other stale

What happens today (code):

1. Each login asks Platform for its account and then for the signing trust
   (`fresh_evidence.rs`, `refresh_fresh_admission`).
2. Platform gives **every** observation a new revision, even when nothing has changed. This is the
   accepted contract, not a choice of Game: an unchanged revision may never carry a newer time
   (`OTERYN_GAME_NATIVE_ADMISSION_SOURCE_EVIDENCE_DECISION_2026-09-06.md:81,87`). Game enforces it in
   `native_admission_source.rs`, `accept_native_source_observation`.
3. The trust floor is one row for the whole key set, for all accounts (`floor_key`,
   `native_admission_source.rs:159-171`).
4. The commit recomputes the composition and requires it to be **equal** to the one the login started
   with, trust row included (`fresh_admission_composition.rs`, `if current != expected`).

So each trust read by login B makes login A stale if A has composed but not committed. A then repeats
its round, which makes others stale. A login may do this three times (`FRESH_ADMISSION_ROUNDS`,
`mod.rs:1602`) and is then refused. More logins at once mean more refusals.

A re-read that keeps the revision and refreshes the time is not allowed by the contract, and it would
need Platform to change. Two changes in Game solve it without that:

**3.1a Accept newer trust that says the same.** At commit, the trust row may have moved forward if all
of this holds: same source authority, same key id, same public key, still trusted, same or smaller clock
uncertainty, revision and time not lower. The login keeps the **earlier** deadline, that of the
observation it was composed from.

- A revocation still stops it at once: the newest observation of its key then says not trusted, or
  carries another public key, and the commit is refused in the same transaction as today.
- A rollback still stops it: revision and time may not go down.
- The five-second age is not extended, because the older time counts.
- Account, character and runtime rows stay under exact equality. They belong to this login, so other
  logins do not move them.

*Every place that has to change, in one packet.* Relaxing one comparison does nothing while the others
stay:

| Place | Today | Change |
|---|---|---|
| `resolve_current`, trust floor against trust guard (`fresh_admission_composition.rs:1006-1015`) | any difference is `Unavailable`, which the caller turns into stale (`:834-851`) **before** `current != expected` is reached | cannot differ any more, see next paragraph; the check stays |
| `fresh_admission_revalidation`, `current != expected` (`:834-851`) | whole composition equal | equal except the trust part, which uses the rule above |
| `validate_locked` of the fresh binding (`foundation/fresh_admission_durability.rs:194-197`) | all four guard rows equal | three equal, the trust row by the rule |
| Trust check of one row (`:695-706`) | a newer revision only if `acquired` | the rule, for both cases |
| Claim transition (`foundation/admission_authority_publication.rs:845-849`) | all four guard rows equal | as above |

The rule is one function in foundation, called by all of them.

*Accept and publish in one transaction.* Today the floor is accepted in one transaction
(`accept_native_source_observation`) and the guard published in another
(`publish_fresh_admission_sources`). Between them floor and guard differ, and every login that commits
in that moment is stale. Both move into one transaction **in this packet**, not in stage 3. It takes the
relation locks first and the registration row second, the order the publication has today.

*Observations that arrive out of order.* With two calls to Platform under way, the one with the lower
revision may arrive last. It is refused today (`native_admission_source.rs:523`) and costs that login a
round. New: a lower revision is not an error. The login goes on with the newest stored row of its own key,
if that row passes the rule. Equal revision with other content stays an error.

*Correction while building 1a.* The text said here that a lower revision writes nothing. With several keys
that can lose a revocation: "K1 is not trusted" at revision 11 arrives after "K2 is trusted" at 12, and
K1's trusted row from revision 10 would go on counting. So an observation below the floor **is recorded for
its own key when it is the newest one of that key**, and the guard of that key is published with it. The
floor stays at 12. An observation that is not the newest of its key writes nothing.

*Several keys.* There is one floor row for the whole key set, and a read for another key id returns
nothing (`fresh_admission_composition.rs:169-171`). During a key change, logins with the old and the new
key would push each other out. So a login reads the **newest observation of its own key** from
`game_durability_native_source_observation_history`, which holds the key id and is written in the same
transaction as the floor. The floor row stays the revision of the whole set: it may not go down, and it
is the row that is locked. A key without an observation inside the five seconds is refused as today. The
trust guard is stored per key already; only the floor is one row for the set. Fresh and recovery trust have
different floors, and only fresh trust changes here.

*The search has a bound.* The primary key of the history does not contain the key id, rows are never
deleted, and the key id comes from the login. Without an index, a login with an old or unknown key would
walk the whole history. So 1a brings an **index migration**: `(registration_id, source_authority,
floor_subject, signing_key_id, source_revision DESC)`, only for rows with a key id, which leaves out the
far more numerous account rows. The search is then one step for every key, known or not. Stopping at the
first row older than five seconds was considered and not chosen: nothing enforces that the time never goes
down while the revision goes up, and before 3.1b each login adds a row, so a burst would still make the
walk long. Building the index blocks writes to the history once, at the start of the new version; how long
is measured on a copy of real size before the packet is merged.

*This weakens one case.* Today, as soon as an observation of another key moves the floor, a login with
the old key is refused. With the search per key it can still commit for **up to five seconds after the
last trusted observation of its own key**. If the owner of the key set replaced the key because the old one
is lost, those seconds count. An observation that says the old key is not trusted ends it at once.
Decision 5 names this.

*What is stored.* The operation of the login stays byte for byte as composed. A retry and the
reconciliation compare the stored one with the original (`fresh_admission/commit.rs:222`,
`reconciliation.rs:126`, `foundation/fresh_admission_durability.rs:488`), so a current trust row inside
it would turn an exact retry into a conflict. The row that was really current is recorded on its own, and
**not as a new column** of the receipts: `restore_receipt` (`commit.rs:254-284`) compares the whole row
with an expected list, so an older binary would refuse every receipt with an extra column. It goes into a
small table of its own, keyed by the replay key, written in the same transaction, and only when the row had
moved; no row means that it was the composed one. An older binary does not see the table, so the packet can
still be reverted.

This changes an authority check. It needs its own review and tests for: revoked, key replaced, rolled
back, a long history with an unknown key (the test checks that the index is used), old key after a key
change inside and after the five seconds, older than five seconds, unchanged, out of order, two keys at the same time, exact retry after the
trust row moved, and a revocation between check and commit on two connections (5.3).

**3.1b Share one trust read per node.** One task keeps the trust observation young, and logins use the
stored one while it is young enough (proposal: refresh at 2 s of age; never use past the five-second
rule). Two hundred logins then cost one or two trust reads instead of 200.

- Trade-off to accept: today a login reads trust itself, so a revocation made just before the login is
  seen. With sharing it may be seen up to the refresh age later. This stays inside the five-second
  window the contract already accepts. As soon as one read sees the revocation, every login still
  waiting to commit is refused.
- On each node this task is the only writer of the fresh trust floor and guard. Logins only read them,
  `FOR SHARE`. Between nodes the custody row decides who may write at all: `fence_custody`
  (`native_admission_source.rs:299`) accepts evidence only from the one node that the registration names.
  Two writers can therefore meet only around a change of custody, or if custody is one day shared. 3.2
  covers both and does not rely on there being one writer.
- A login whose key has no young observation asks the task for one read of that key. Equal demands share
  the read. The number that may wait is the limit of the evidence queue (3.3).
- The current decision forbids background refresh and shared waiters
  (`OTERYN_GAME_NATIVE_SOURCE_RESOURCE_ENVELOPE_DECISION_2026-09-06.md:93`), so 3.1b needs the owner.

What can be shared: the signing trust only. **Account security belongs to one account** and has to be
read for each login. Only two demands for the same account may share a read.

### 3.2 Evidence slots

A login holds one of two slots from before the call to Platform until its last pass is done. The third
demand gets `slots_retained` and must retry. Each observation costs five passes: pending check, pending
check again, checkpoint, accept, clear.

Proposal: accept the **account** observation in **one** pass, together with the guard publication and
the composition. The checkpoint exists to resolve an unclear publication. Accepting is already idempotent
by revision, and after an unclear commit the floor row itself shows whether it landed. This turns 12
passes per round (evidence, publish, compose) into one or two, and a slot is then held only for the
call to Platform.

**The trust observation is not part of that pass.** Its floor and guard are shared by all logins. A
login that wrote them would hold them exclusively until its commit, and all others would wait. This is
why 3.2 depends on 3.1b: one task accepts trust in its own short transaction. If the owner declines
3.1b, each login accepts trust in a separate short transaction before its account pass, and those run
one after another.

**The registration row and the floors.** `fence_custody` takes the single registration row `FOR UPDATE`
(`native_admission_source.rs:308`), and so does the accept (`:511`). With several connections this one
row would again serialise all logins. But it cannot simply become `FOR SHARE`: today it is the **only**
fence of the floors. `load_floor` (`fresh_admission_composition.rs:130-158`) reads the floor without a
lock and relies on the writer needing the registration row alone. With `FOR SHARE` on both sides, a
login could read trust revision 10, a revocation could commit as revision 11, and the login would still
commit. The guard rows have the same gap: `load_locked` (`admission_authority_guards.rs:714-732,766`)
takes no row lock and relies on the table lock. So these change **together**, in stage 3 and never
apart:

| Row | Compose and commit of a login | Writer |
|---|---|---|
| Registration | `FOR SHARE` | `FOR SHARE` to accept, `FOR UPDATE` only to change custody |
| Trust floor, trust guard | `FOR SHARE` until commit | trust task, `FOR UPDATE`; both sides take the trust lock first, see below |
| Account floor | `FOR SHARE`; `FOR UPDATE` at once in the pass that accepts it | the same |
| Runtime guard | `FOR SHARE` | assignment owner, `FOR UPDATE` |
| Account guard, character guard | `FOR SHARE` in a pass that only composes; `FOR UPDATE` in the commit | the same |

The last row differs from "`FOR SHARE` for all four": the commit writes the presence and the holder into
these two rows. A lock taken as shared and raised later can deadlock with a second login of the same
account. A pass that will write a row locks it `FOR UPDATE` from the start.

A first row cannot be locked before it exists. The account and character locks of 5.3 cover their own
rows. The first trust row is covered by the trust lock below, and a login without that row is refused.

**The trust lock.** PostgreSQL may let new shared row locks pass a writer that waits, so a stream of
logins could hold up a revocation. An announcement in memory would help on one node only. Instead there is
one advisory lock per trust floor, held until the end of the transaction, and it holds between nodes:

- Every pass of a login that locks the trust rows, compose or commit, takes it **shared** first.
- The trust task takes it **exclusive** before it reads floor and guard. Its queue is fair: a shared
  request that comes later waits behind the exclusive one. The revocation then waits only for the logins
  that already hold it, and those end within their pass deadline.
- Should two nodes write, they take turns on it. The second one then reads what the first one wrote; a lower revision writes
  nothing (3.1a). This also covers the first row: the second node finds it. If the insert still reports a
  unique violation, the task reads again once and does not treat it as an error.
- An old binary does not know this lock. It writes the floor with the registration row `FOR UPDATE`, and
  the shared registration row of the table above keeps it out. A long stream of new logins can delay such
  an old writer, but only while both versions run.

*Checked against 5.3.* It belongs to level 11, before the registration row, the floors and the guards. It
fits there, because the trust task takes nothing from levels 4 to 10 except the node incarnation, which
it and every login lock shared (level 8): it holds recovery admission, the relations and the incarnation
in shared modes, then this lock, then its rows. A revocation of the node takes the incarnation exclusive
and none of the trust rows, so it adds no cycle; the packet verifies this in the code. A login that waits here holds its account and
character locks, and the trust task never asks for those, so there is no cycle. Nobody raises shared to
exclusive. The lock is taken in its own statement and the rows are read in the next one. A login with an
account guard or character guard locks those at levels 5 and 6, before the trust lock.

The price: while the trust task waits, new commits wait with it, at most as long as the slowest login
commit that is already running. With a refresh every 2 s and one key this happens once per 2 s.
The burst test reports this wait on its own.

Tests on two connections and, for the third, with two nodes: a revocation gets through under a continuous
stream of logins from this node; the same with the stream from the other node; two first rows at the same
moment.

**The publication lane goes.** Each node has one lock around all publications, with a wait of at most
1 s (`fresh_evidence.rs:42-43,203-230`). Two hundred accepts through one lane miss that limit. It exists
to protect the two checkpoint slots. When account evidence no longer uses them, the lane is keyed by
account: two demands of one account follow each other, others do not wait.

**Slots left over from before.** The table `game_durability_native_source_publication_slots` stays, with
its check for two slots (migration 0004:92), and is no longer written. A new binary first resolves what
an old one left in it. So stage 3 needs no migration of this table and an old binary can come back. If
the owner keeps the checkpoint (decision 3), more slots do need a migration of that check.

### 3.3 Limits the owner decides

No limit is changed by this document.

| Limit | Today | Accepted where | Reason given there | 200 | 500 | 1000 |
|---|---:|---|---|---:|---:|---:|
| Evidence slots `NSRC-INFLIGHT` | 2 | Native source resource envelope, line 65 | Security and trust side by side; "first-slice policy, not measured" | 32 | 64 | 128 |
| Evidence queue `NSRC-QUEUE` | 8 | same, line 66 | "Fixed small burst budget" | 200 | 500 | 1000 |
| Unclear publications `NSRC-PENDING-PUBLICATION` | 2 | same, line 68; also a database check in migration 0004:90 | Bound to the two slots | not needed with 3.2 | same | same |
| Shared waiters and background refresh | forbidden | same, line 93 | Not in the first slice | trust only | trust only | trust only |
| Connections before admission `NET03-PREADMISSION-CONNECTIONS` | 256 | First-slice limits decision 2026-08-25, line 49 | Conservative first value | 256 | 500 | 1000 |
| Listener stop: refuse at 256 open connections | 256 | same decision; the listener enforces it | same number | 256 | 500 | 1000 |
| Players online on one node | same 256, no limit of its own | `mod.rs:384-387` | None registered | own limit | own limit | own limit |
| Platform: admissions of all players per minute, `PORTAL_NATIVE_ADMISSION_REQUESTS_PER_MINUTE` | 120, may be set from 1 to 600 | Platform configuration, reported by the Platform lane, not read here | Not known here | 200 or more | 500 or more | **above 600, the setting must be widened** |
| Handshakes at once `NET03-HANDSHAKE-AUTH-WORK` | 64 | same decision, line 50 | Conservative first value | 64 | measure | measure |

How the values were chosen (estimate):

- **Slots** assume a call to Platform takes about 100 ms and all calls start within about 0.6 s. The
  real time of a call alone has not been measured. At 128 KiB per slot, 128 slots are 16 MiB.
- **Queue** equals the burst, so nobody is refused. At 1 KiB per entry this is at most 1 MiB. The wait
  limit of 1 s (`NSRC-QUEUE-WAIT`) stays.
- **Connections.** Players who are online use the same 256 places as logins in progress. With 200
  online, only 56 can log in. The two have to be counted apart. The registered outbound queue allows
  1 MiB per session, so 1000 players could need 1 GiB in the worst case.
- **Handshakes** wait and are not refused, so 64 may be enough; processor time is the real limit.

**Platform limits every burst today.** Its admission budget covers all players together. At the default
of 120 per minute, at most 120 of 200 players can enter in that minute, whatever Game does. The first
target cannot be met or measured before the owner sets this number. Each observation is also a durable
write there. That capacity was not checked, because its repository is outside this lane.

## 4. Read pool

### 4.1 What may move

A plain read does not conflict with the table lock: `EXCLUSIVE` lets ordinary reads through. A
read-only transaction needs no table lock at all. A pool of read connections therefore works next to
today's writer, without touching the lock.

- Transaction: `REPEATABLE READ READ ONLY`, as in `begin_observation_transaction` (`db.rs:3038`). All
  statements see one moment.
- Fence: the observe variants that exist already (`observe_session_fence`, `observe_gameplay_fence`,
  `observe_fenced_root`, `observe_item_only_fence`, `observe_recovery_fence`,
  `observe_current_incarnation`). They check the same facts without locks.
- A read that takes locks stays on a write connection: `FOR UPDATE`, `FOR SHARE`, or an advisory lock.

### 4.2 The rule that keeps it safe

**A pooled read never decides a write.** It may fill the login, a window or a snapshot. A write proves
its own facts again under its own locks, and compares the revision it was given.

**"Nothing to write" is a write decision too.** If a pooled read says that the starter items are there or
the home town is right, and the write is skipped, the read has decided. This is allowed only under these
conditions:

- All pooled reads of one login run in **one** read-only transaction, so they see one moment. It is short
  and holds one read connection once.
- The login holds its place in the character queue (5.7) from before that snapshot until memory was
  filled. No other task of this node changes the character in between.
- After the snapshot, the first write pass of the login checks the root revision, the session generation
  and the revision of each skipped fact under its lock. If one moved, the read is repeated. A login that
  has no write of its own makes this check once, as a locked read on a write connection.
- A pooled read refuses a character or account that 5.6 has blocked, because the result of its last
  commit is not known yet. It waits on that key and not on a connection.

**As built in stage 2.** "Nothing to write" is not decided by a pooled read. One **locked** read on the
write connection (`read_entry_state`) proves the fence and says which entry steps are done; first entry
skips those and runs the others with their own proof. This gives the same guarantee without the four
conditions, for one short pass per login. The pooled reads therefore only fill the login. They run as
several short snapshots, each with the fence, because no decision depends on two of them agreeing. The
position, arrival, respawn and tutorial of a login do decide one thing together, the entry cell, so they
share one snapshot.

A read that starts after a commit was acknowledged sees that commit, because it is the same database
and not a copy. A read that started earlier may be older. Anything put into live memory therefore
carries its revision, and live memory drops a value older than the one it has.

### 4.3 Login on the read pool

The 31 first-entry passes become a few reads in one transaction: the session, assignment, root,
interpretation and build; conditions, spells, stance and progression; equipment and items. Only real
writes stay on the writer: starter items once, a home town that really changed, and the arrival or
respawn that is used up. A check "is there anything to write" is one locked read (4.2, *As built*).

Two reads check less than their locked twins, on purpose:

- The assignment check of first entry compares the committed assignment with the runtime, but does not
  walk the whole assignment history. That check locks the writer row; startup and every writer keep it.
- The pooled fence reads the generations without locking them. A login that loses its session in between
  is refused by its next write or by the final session read before it is published.

**The join as built in stage 2.** A trace of the code for an ordinary login found 22 passes on the write
connection between "positioned" and "in game". This is a count from the code, not a measurement. Now on
the read pool: achievements and their two checks, known spells, the session's name and chat speaker, quick
loot, appearance, quest tracker, bestiary and bosstiary trackers, the seasonal journal, personal map marks,
the fence that opens a quest refresh, and the question whether the session belongs to an activity handoff at
all. Still on the writer:

- the quest state (about 17 statements): it takes shared locks on the Character root and the save row, so
  it waits for a quest writer, and many commands call it. The planned memory model covers it;
- carried inventory, public chat access, guild chat custody, the private channel list (it takes an
  advisory lock), the expert mode fence with its spell-owner pass, and the PvP state read;
- a wheel gift, the bundle map and the save-event epoch, when the login has them;
- every read of a House session, because a House proves its access rows with locks.

Start with 6 read connections. The number is configuration.

## 5. Several write connections

### 5.1 Which login steps of different characters truly conflict

| Step | Conflict between two different characters | What to do |
|---|---|---|
| Account guard, account ban, account services | None, if the accounts differ | Lock per account |
| Character root, guard, session, use ledger | None | Lock per character |
| Items and equipment | None | Lock per character |
| Signing trust floor and guard | **Yes**, shared rows | One writer per node (3.1b); trust lock, shared for logins and exclusive for the writer (3.2) |
| Native source registration | **Yes**, one row `FOR UPDATE` | `FOR SHARE`, only together with locks on the floors and guards (3.2) |
| Scope assignment, runtime guard, node incarnation | Only read; shared locks agree with each other | Keep `FOR SHARE` |
| Recovery gate | Only shared by logins | Keep |
| Number of players on the channel | **Yes**, a count | The place is reserved in memory (`reserve_runtime_player`); the channel read is a second check |
| Presence of party, guild and VIP | Only with members of the same group | Lock per group, after the login |
| Numbered feeds and outboxes | **Yes**, the order of numbers | 5.7 |

Two rules are already held by unique indexes and not by the table lock: one live session per character
(migration 0001:50) and one live session per account (migration 0002:41).

### 5.2 The gate: old and new locking side by side

Today two things serialise work: the table lock (495 call sites in 302 files) and the single
connection. The second is easy to miss. A pass that takes no table lock is still alone today. So a list
of table-lock sites is not enough to find everything that depends on being alone.

The gate makes the safe case the default. It has two parts.

**Inside the node:** a lock in memory, taken in `checkout_idle_holder` (`db.rs`), before any SQL, and
released when the connection returns. Every checkout of the shared pool ends in this one function: the
passes, the background checkout, and the raw ones. A gate at the pass would miss the raw ones. These
hand out the bare connection through `checkout_ready`:

- `node/admin_socket.rs:342,516`, `admin_socket/character_rescue.rs:57`, `admin_socket/gpo_3.rs:80`,
  `admin_socket/raid/schedule.rs:242`, `admin_socket/spawn.rs:328,545`;
- `node/admin_outfit_correction/socket.rs:44,80`, `node/offline_admin.rs:201`,
  `node/serve/world_reset.rs:242,254`;
- `drome_cube_use/kooldown_aid.rs:438`; and `try_issue_semantic_pass_by`, which goes through
  `checkout_ready_at`.

A test scans the source and fails when a connection of the shared pool is taken anywhere else.

- A pass handed out in the ordinary way takes the gate **alone**.
- A **converted** pass asks for the gate **shared**, and names its keys.
- Result: an unconverted pass is alone in the node, exactly as today. Converted ones run side by side.
  No one has to find a place before it is safe; a place that was missed is only slow.

The gate sits at the checkout and not at the start of the transaction on purpose. The raw users above
start a transaction directly on the connection, and some passes may send single statements without one.
All of them need a checkout first. The gate costs no statement.

**Connections that never go through the gate.** Some parts open their own connection to the game
database. They run next to the holder today already, so conversion takes nothing from them. But they are
not alone and not held by the gate:

| Connection | What it does | Why it is safe, or what it needs |
|---|---|---|
| Retained receipts (`db.rs:1799-1825`, `character_command/retained_receipts.rs:56-60,139-150`) | reads pages; writes a stop row per operation | Fences recovery and node in its transaction; unique key with "do nothing". Member lock |
| Detached spell item read (`spell_item_transaction.rs:1310`, same pool) | reads, then rolls back | Writes nothing, fences the scope. Member lock, because the pool is shared |
| Recovery locator (`node/recovery_locator.rs:81`) | marks outbox rows | Row lock with `SKIP LOCKED`, and the revision in the write. Member lock |
| Analytics spool (`node/serve/analytics_spool.rs:31`) | appends through one SQL function | Own stream per process; no game rows. Member lock |
| Chat relay (`serving.rs:314`) | extends a lease per world, sends notices | One row with "on conflict update". Member lock |
| Party icon listener (`serving.rs:416`) | listens only | Writes nothing; needs no lock |

"Member lock" is the lock from 5.8, so that a node that lost its slot stops writing here as well. The
reasons in the table come from reading the code. Stage 4 turns each into a test or a corrected row.

**Towards everyone else** (another node, SQL functions, admin tools): these are held off by the table
lock today, and stay so. **A site that takes the table lock today takes `ROW EXCLUSIVE` on the 17
relations when it is converted, always, and before anything else, also if it only reads them.** A plain
read would conflict with nothing and would no longer wait for an old writer on another node. No helper
below it may take the `EXCLUSIVE` lock: raising the mode while another converted transaction holds the
same one is a deadlock. The debug check of 5.3 refuses it. PostgreSQL lets `ROW EXCLUSIVE` run next to itself and blocks it against
`EXCLUSIVE`, so every old table lock keeps excluding converted work without being changed. The locks on
account and character are database locks, not memory locks, so that they also hold between nodes.

**Fairness.** A waiting exclusive lock holds back all later shared ones. Each unconverted pass is
therefore a short stop for everyone. The gain grows as unconverted passes become rare, so the login and
the frequent background passes (soulpits, raids, projections) come first.

### 5.3 Global lock order

Every converted transaction takes its locks in this order and skips what it does not need. Within one
level, keys are sorted.

0. Place in the character queue, in memory (5.7)
1. Gate in memory, shared; then a connection
2. Recovery admission, shared
3. The 17 relations, `ROW EXCLUSIVE`, in the present lexical order
4. World and content state, shared (world reset, active content)
5. Accounts
6. Characters (advisory key, then the root row)
7. Sessions, transports, attempts
8. Scopes: channel, house, ground (**always before items**)
9. Groups: party, guild, market side
10. Items, by id
11. Shared single rows; for trust: the trust lock, then registration, floors, guards (3.2)
12. Feed numbers and outboxes, last

**Waiting for the gate.** A checkout never waits today. It answers "busy" at once, and the caller lets go
of its lane before it tries again (`without_holder_wait`, `mod.rs:1897-1903`; `attack/ranged/commit.rs:512`;
the reservation in `db.rs:2289`; `equipment_move.rs:229`; `composed_admission/resume.rs:95`). This is what
prevents a deadlock between a lane and the holder. A queue that waits would remove it. Therefore:

- Level 0, the gate and a connection are **never waited for** while a lane, the runtime lock or another
  guard is held. Such a caller uses the variant that answers "busy" at once, lets go, and tries again.
- `holder_wait_forbidden` marks these places today. The waiting variant refuses to start there, and a
  test covers it.
- A task that has a connection never asks for a second one, nor for level 0.
- A caller that waits for something else gives up its reservation, as
  `without_holder_reservation` does today.
- Memory is updated under the runtime lock while level 0 is held. This is safe only because nobody waits
  for level 0 under the runtime lock.

**Triggers and foreign keys take locks too.** A site can follow the list and still break it in SQL. There
are 1,493 triggers in the migrations, and 238 migration files refer to the character roots. Two examples:

- Item rows are written first and the insert of a ground place then takes the channel lock in a trigger
  (migration 0034:21-33). Converted code takes the channel lock itself, before items.
- An entry in the VIP list refers to the other character's root (migration 0163:14). The check takes a
  key share lock there. If A adds B while B adds A, and both hold their own root `FOR UPDATE`, this is a
  cycle.

Rules: converted code locks a root with `FOR NO KEY UPDATE`, which does not conflict with that check. For
each module, the list from 5.4 also names the locks its triggers and foreign keys take. Where the key
share lock would still conflict, the transaction names the other character at level 6. Old code on
another node still uses `FOR UPDATE` (a search on single lines finds about 59 places outside tests, 5 of them
with `NO KEY`), so a cycle stays possible until all is converted. Every converted transaction therefore
repeats a deadlock error (`40P01`) from the start, a bounded number of times, inside its deadline. The
server has rolled it back, so this is safe.

**Read after the lock, not with it.** At `READ COMMITTED` a statement that waited for a lock still works
with the snapshot from before the wait. A lock is taken in its own statement, and the facts are read in
the next one, as `recovery_fence_is_current` does (`character_authority.rs:887-889`). This also holds for
counts and for "no such row yet".

Today's code does not have one order. `checkout_initial_carried_view` takes recovery first and the
relations second; `publish_fresh_admission_sources` does it the other way round. With one connection
this cannot deadlock inside the node. Each converted site must follow the list above, and a debug check
in the lock helper fails a test that takes a lower level after a higher one.

The about 60 existing advisory locks (`oteryn:<domain>:<key>`) are given a level in one table in the
code. A trade, a gift or a market sale names **all** its characters before the first lock. If a further
character is only found later, the transaction ends and starts again with the full list.

### 5.4 How each place is found and converted

1. The gate makes every place safe before it is looked at.
2. A source scan writes the list of unconverted places. A test holds the number, and it may only go
   down.
   The scan lists three more things: every helper named `..._locked` that takes no row lock itself (first
   ones: `load_locked`, `guard_projection_locked`, `load_floor`), every trigger and foreign key on the
   written tables, and every writing transaction at `REPEATABLE READ`.
3. Per module, in one change: list the tables it reads and writes; give each of those helpers a real
   lock; for each rule that spans several rows
   (a count, a `max + 1`, "no such row yet", a sum), name the lock or the unique index that holds it;
   then switch the module.
4. Per module, one test with **two** connections that are stopped between check and write. It must fail
   when the key is left out. For the login this includes a revocation of trust and of the account that
   commits between the check and the commit.
5. A module whose rule cannot be named stays unconverted. This is a normal outcome.

Order: login and logout; soulpits, raids and projections; movement of items; combat rewards; market and
store; guild and houses; admin tools last or never.

### 5.5 Why an item or a session can never be written twice

An item change holds, all at once:

- the lock on every character or container owner it touches, before it reads the item;
- a compare in the write itself: the item is changed only if owner and revision are still the ones that
  were read, and the number of changed rows is checked;
- the primary key of the item;
- the receipt of the command with a unique key, in the same transaction. A repeated command finds the
  receipt and changes nothing.

Two transactions on the same item share at least one owner, so the second waits, reads again and sees
the new owner. If a site forgets a key, the compare still stops the second write. Before a module is
converted, its item writes must have the compare; sites without it get it first.

A session holds the lock on account and character, the two unique indexes from 5.1, and the generation
numbers of session, lease and scope, as today. A late write of an old connection fails on its
generation, whichever connection carries it.

### 5.6 A commit with an unknown result

Today one unknown commit closes the only connection, and the whole node waits for a new one. With
several connections:

1. Only the affected connection is closed. The others go on.
2. The keys of that transaction (account, characters) are blocked in memory, and no unconverted pass
   starts, because it would rely on the old transaction being over.
3. Each work connection holds a session lock with its own number. The number comes from a sequence in the
   database and is **never used again**, not after a restart either. With a reused number, a new connection
   could hold the lock and look like the lost one. Another connection asks for the lock
   of the lost one. It is granted only when the old server process has ended, and with it the
   transaction. Then the receipt is read: present means done, absent means it did not happen.
4. The keys are released and unconverted passes may start again.

If the old server process hangs, step 3 waits, with today's bound. Converted work on other characters
goes on during that time; unconverted work waits, as all work does today. Prepared transactions stay switched off (`max_prepared_transactions = 0`), so no
transaction can outlive its connection.

### 5.7 Publishing after the commit

**Live memory.** With one connection, results reach memory in commit order. With several, two results
for the same character could arrive in the wrong order. The rule: the task takes a place in a queue for
the character **before** the gate and before it takes a connection (level 0 in 5.3), and leaves it only
after memory was updated. A task that needs several characters takes all places at once, sorted.
Different characters do not wait for each other. Memory also compares the revision and drops an older
one. The rules about waiting in 5.3 apply.

**Feeds and outboxes.** Several readers use "give me everything after number X". With parallel
transactions number 8 may be committed before number 7. A reader that has seen 8 never sees 7. Known
examples are the guild war notices (`guild_war.rs:50`), the enforcement position (migrations 0835 and
2835), the delivery order (0998), the analytics spool (4131), the gold movements (3620), the market
end sequence (0191) and the scan of retained creates, which pages by `scan_key` up to a maximum it read
before (`retained_receipts.rs:94-98`). Two solutions:

- feeds with few entries: a lock per feed, taken last (level 12), so numbers follow commits;
- busy feeds: the row stores its transaction id, and the reader stops at the oldest transaction that is
  still open.

A module that writes a feed is converted only after its feed has one of the two. Order numbers built
with `max + 1` for each character are safe under the character lock.

### 5.8 Losing the slot fence

Today the only connection holds a session lock on the node's slot, so a second node with the same slot
cannot write (`db/holder_recovery.rs`). With several connections:

- One **fence connection** holds the slot lock, exclusive. It does no other work. An idle connection does
  not notice that it is lost, so the node sends a small query over it at a fixed interval (proposal: 5 s)
  and treats no answer as lost.
- Every write and read connection, and each of the side connections marked in 5.2, holds a second lock,
  the **member lock** of the slot, shared.
- A new owner of the slot takes the slot lock, then the member lock exclusive. It gets the second only
  when every connection of the old owner is gone. It then raises a slot number in the database and
  releases the member lock.
- Each new connection takes the member lock shared and then compares the slot number with the one its
  process has. An old process that connects again sees a higher number and closes.

If a process loses its fence connection, it gives out no more connections, lets running passes end
within their deadline, closes all connections, and starts again as a new owner. Running transactions
are still safe in that moment: their connections hold the member lock, so no new owner can write yet.

If a single work connection is lost, its transaction is gone with it. Only that connection is replaced.

**This must be shipped before it is needed.** A binary of today takes only the slot lock
(`db/holder_recovery.rs:135`). If stage 5 were taken back to such a binary, it would get the slot as soon
as the fence connection is gone, while work connections of the old process still write. Member lock and
slot number therefore ship **one release earlier** (stage 4b), still with one connection, and that
release already follows the whole procedure as a new owner. From then on:

- Stage 5 may go back to the 4b release at any time.
- **Rollback floor:** nothing older than 4b may start while a process of stage 5 or later has a
  connection. Going below needs this order: stop admission, end all sessions, stop every node of the new
  version, check in the database that no member lock is held, and only then start the old version.

A dead process is noticed by the server after about 30 s through the keepalive settings, as today. All
connections need the same settings.

### 5.9 Size and memory

Stage 5 starts with 1 fence, 2 write and 6 read connections. Stage 6 goes to 4 write and 6 read, the 10
working connections of 2.1. The first target is therefore claimed after stage 6 at the earliest and not
after stage 5. The numbers are configuration, and one write connection gives today's behaviour. The side
connections of 5.2 come on top, as today. The runtime for database work has one worker thread today and needs
more. The 12 MiB budget of the present decision assumes one connection (`I + max(R, T) + Q + A`), so it
has to be replaced by a base plus an amount per connection. The amount has to be measured.

Waiting for a connection becomes a queue in arrival order that wakes the next task directly, not a loop
of refused attempts. Only callers that hold nothing may enter it (5.3). It replaces the mechanism behind the long waits with an idle holder.

## 6. Stages

Each stage can be shipped alone. "Way back" says what taking it back needs.

| Stage | Content | Needs the owner | Way back |
|---|---|---|---|
| 0 | Pass ledger, pinned-count test and statement-time probe | no | remove |
| 1 | Fewer passes in the login; background passes give way to logins | no | revert |
| 1a | 3.1a with accept and publish in one transaction; one new table and one index, in one migration | decision 5, approved | revert; table and index stay, unused |
| 2 | Read pool; first entry and join on it | yes: more connections, new memory budget | pool size 0 |
| 3 | Account evidence in one pass, one trust task, row locks on floors and guards, new evidence limits, own limit for players online | yes: chapter 3.3 | old limits and revert; the slot table was kept |
| 4 | Gate, lock order, waiting rules, still **one** write connection | yes: chapter 5 | revert |
| 4b | Member lock, slot number, connection numbers, still one write connection; one migration | same approval | revert, as long as stage 5 has not run |
| 5 | Fence connection and second write connection, for the login only | same approval | write connections = 1, or the 4b release; not below 4b without the drain in 5.8 |
| 6 | Module after module, four and more write connections | same approval | per module |
| T | Character queue (5.7), then one task per connection (chapter 7) | no | revert |
| M | Shared map snapshot (chapter 8) | no | revert |

Stages 4 and 4b change nothing visible. They prove with tests on two connections that the gate, the order
and the change of owner hold, before a second connection exists in production.

**Gate for stage 5: memory locks inside an open transaction.** Some code takes the lock of the runtime, the
spell states, the attack state or the door again while its transaction is open. An audit found no deadlock
today, but only because there is one write connection: a second checkout answers "busy" at once. With two,
one transaction can hold a row and wait for the memory lock while the other holds the memory lock and waits
for the row. Before the second write connection, list every such place and either prove its order against
5.3 or move the lock out of the transaction. The audit is `ARCH-SPELL-LOCK-2` (branch `-s2t12`). It applies
to stage 6 for each module too.

T needs the character queue first. It was planned in stage 2, but the locked entry read (4.2) left it
without a user there, so it is proposed as the first part of T. Today the single listener task keeps results of one
character in order by accident. With one task per connection only the queue does. M depends on no other
stage.

**Known cost of stage 1a alone.** Until 3.1b (stage 3) every login still brings its own trust. Accepting
it now takes the `EXCLUSIVE` admission relation lock, and the login then publishes again. A measurement
of 1a alone therefore does not show the final effect.

**What proves each stage.** The pass count of one login. Then a real burst: all logins released at the
same moment, with 10, 50, 100 and 200 players; the report gives admitted, refused, and the time at 50%
and 95%. No stage is called done on the count alone.

## 7. One task per connection

All connections and all ended sessions of a listener are polled in one function
(`listener.rs`, `serve_listener_with_drain`). Each wake-up polls every connection, on one thread. One
slow step delays everyone, and a login that waits for the database is only continued when this loop
comes round. This probably adds to the time per statement in chapter 2.

Change: the listener only accepts. Each connection is its own task; an ended session is one as well. A
supervisor holds the tasks, stops them at shutdown and waits for them, with today's rules.

What makes it more than a small change:

- The futures borrow the authority and the listener's state. They need shared ownership instead.
- Parts of the login use state bound to a task or thread. Each use has to be carried over on purpose:
  holder ownership, trace, deadline, join progress.
- The futures are not `Send`. **First step:** one task per connection on one thread (`LocalSet`). This
  removes the polling of all by all. **Second step:** several threads, after the futures are `Send`.
- The simulation lock of a channel stays one lock. Tasks run in parallel outside it. No database wait
  may happen while it is held.

## 8. Map refresh

For each viewer, `observe_channel_entities_projected` (`composed_admission/world_map.rs:80-428`) takes
the simulation lock, copies **all** entities of the channel, and then drops those out of view. For each
player in view it searches the whole player list from the start, and does so again for other marks. With
P players in one place this is P viewers x V in view x P in the list.

Change:

1. Build one shared snapshot per tick and channel, with players indexed by id and entities sorted into
   map squares. The simulation lock is taken once per tick, not once per viewer.
2. Each viewer reads only the squares in its view, outside the lock.
3. Send only what changed since the last snapshot the viewer received.

The cost per viewer then depends on what it sees, not on how many players are online. Players who all
stand in the same view still have to see each other; this part stays P x V and is limited by the size
of the view. Step 1 also helps a login burst, because every new player makes its neighbours refresh.

## 9. Decisions asked of the owner

| Decision | Owner, 2026-12-22 | Scope |
|---|---|---|
| 1 Limits | **approved** | 32 evidence slots and a queue of 200 for the first target, the higher values of 3.3 for 500 and 1000, a separate limit for players online |
| 2 Platform budget | **approved** | 600 per minute now, a wider maximum before the test with 1000; done by the Platform lane |
| 3 One trust read per node | **approved** | refresh about every 2 s; a revocation may be seen up to 5 s late |
| 4 Evidence in one pass without checkpoint slots | **approved** | stage 3; if the server dies during the check, no trace of the unfinished check remains and the player logs in again; the slot table is kept so that stage 3 can be reverted |
| 5 Newer trust that says the same | **approved** | with the old key for up to 5 s after a key change |
| 6 Read pool and several write connections | **approved** | about 10 connections, in the stages of chapter 6, new memory budget, rollback floor from stage 5 |

Load tests on the owner's computer are approved up to 200 players. The place for 500 and 1000 is not decided.

What was asked:

1. The limits in 3.3. This includes the 256 connections of the listener and a separate limit for players
   online.
2. Platform's budget of 120 admissions per minute for all players. Without a higher number the first
   target cannot be reached.
3. One shared trust read per node, with the trade-off in 3.1b.
4. Evidence accepted in one pass without the checkpoint slots (3.2). It builds on decision 3.
5. Newer trust that says the same is accepted at commit (3.1a). This includes one weaker case: after a
   key change, a login with the **old** key can still commit for up to five seconds after the last trusted
   observation of that key. Today it is refused as soon as the new key is observed. An observation that
   says the old key is not trusted still stops it at once.
6. A read pool and several write connections in place of the single connection, with a new memory
   budget, and a rollback floor from stage 5 on (chapters 4 and 5).

## 10. Not known yet

- How the 195 measured passes split into needed passes, repeats and retries, and how many a login that
  gets into the game makes. The pass ledger of stage 0 answers this.
- The statement count of the join snapshot, and the open leaves in chapter 2.
- Why one statement takes 3 to 5 ms, and how long the flush at commit takes. The probe of stage 0 answers
  both when it runs in CI.
- How long the call to Platform takes alone, and what burst Platform can carry.
- The share of time that unconverted passes will have the node to themselves (E in 2.1).
- Memory per additional connection.
- All writing transactions at `REPEATABLE READ`. Such a transaction keeps the snapshot from before it
  waited for a lock, so it may not be converted as it is. Two openers are known:
  `begin_locking_observation_transaction` (`db.rs:3058`) and `highscore_snapshot.rs:311`.
- Which item writes have no compare on owner and revision.
- Which locks the triggers and foreign keys of each module take.

The last three are lists that a source scan can produce. They are the first work of stage 4.

## 11. Answers to the reviews

### 11.1 First review

The review of `ef2191a3` ended with "approve with changes". Each point was checked in the code first.

| Point | Answer | Where |
|---|---|---|
| B1 shared registration row removes the fence of floors and guards | **Changed.** One difference: the account and character guards are locked `FOR UPDATE` in the commit, because the commit writes them and raising a shared lock can deadlock | 3.2, 5.1, 5.4 |
| B2 raw checkouts bypass the gate | **Changed.** Gate in `checkout_idle_holder`. Three more places found: `spawn.rs:545`, `admin_outfit_correction/socket.rs:44,80` | 5.2 |
| M1 writers that never use the holder | **Changed.** Listed with reason and member lock. One more user of the receipt pool found: `spell_item_transaction.rs:1310` | 5.2, 5.8 |
| M2 waiting can deadlock | **Changed.** Level 0 and rules for waiting | 5.3, 5.7, 5.9 |
| M3 3.1a names too few places | **Changed.** All places in a table; accept and publish in one transaction in the same packet; a lower revision uses the newer row | 3.1a |
| M4 one floor row for the key set | **Changed.** Newest observation per key, floor as revision of the set | 3.1a |
| M5 do not change the stored operation | **Changed.** Its own table and not a column, because an older binary refuses a receipt with an extra column | 3.1a |
| M6 stage 5 cannot be reverted alone | **Changed.** Stage 4b, rollback floor, drain order. The migration for stage 3 is **declined** (decision 4 is approved): the slot table is then kept and no longer written, so its check is no obstacle | 3.2, 5.8, 6 |
| M7 triggers and foreign keys | **Changed.** `FOR NO KEY UPDATE`, scan per module, channel before items, repeat on `40P01` | 5.3, 5.4 |
| M8 converted reads take no conflicting lock | **Changed.** `ROW EXCLUSIVE` always and first; no raising | 5.2 |
| M9 pooled reads decide writes | **Changed.** One snapshot per login **and** a check of the revisions afterwards; blocked keys also stop pooled reads | 4.2, 4.3 |
| M10 publication lane and estimate | **Changed.** Lane keyed by account; flush, exclusive stops and Platform in the estimate; 10 working connections in both places | 2.1, 3.2, 5.9 |
| Minor: `REPEATABLE READ` openers, lock then read, connection number, probe of the fence, retained create scan, T after the queue, Platform budget, listener limit | **Changed**, all | 10, 5.3, 5.6, 5.8, 5.7, 6, 3.3, 9 |

### 11.2 Second review

The review of `dca9eff0` ended with "approve with changes", text only.

| Point | Answer | Where |
|---|---|---|
| D1 the search for a key has no bound | **Changed.** Index in the migration of 1a; the stop after five seconds is declined with its reason; test with a long history and an unknown key | 3.1a, 6 |
| D2 a weaker case after a key change | **Changed.** Named in the text and in decision 5; the sentence that a row with another key still stops the login was wrong and is corrected | 3.1a, 9 |
| D3 one writer and the announcement hold per node only | **Changed.** Advisory lock, shared for logins and exclusive for the trust task; it replaces the announcement; first row and old binaries covered; checked against 5.3. One addition: the custody row already lets only one node accept evidence, so two writers meet only around a change of custody | 3.1b, 3.2, 5.1, 5.3 |
| D4 the measured login | **Changed.** 195 passes added, not split; the row for today is marked as a lower bound, and a second row is extrapolated from the measurement | 1, 2, 2.1, 10 |

## 12. Stage 3 as written, 2026-12-22

Branch `claude/happy-davinci-ijz3wy-cap3`. Written, **not compiled and not tested** when this chapter was
added. Where it differs from chapter 3, this chapter says what the code does.

**Shared trust (3.1b).** There is no periodic task. A login that finds no young answer reads the trust, and
the logins with the same key wait for that read. An accepted read answers later logins for 2 s from the start
of its exchange. At most 200 logins wait, each at most 5 s, and at most 64 keys are remembered. A node
without logins asks Platform nothing. The owner approved a refresh about every 2 s; the age of what a login
sees is the same.

**One pass (3.2).** The account answer is accepted, the guards that lag are published and the login is
composed in one transaction. If the login cannot be composed, the answer is accepted alone, so a refusal is
kept. Demands of one account follow each other from the exchange to the acceptance. The source slot is free
after the exchange.

**Who writes the trust guard.** The acceptance of the trust writes it. A login only checks it. If the guard
still lags, for example after a restart between two versions, the login rolls back and runs once more with
the trust lock alone.

**Row locks (3.2).** As in the table, with these additions:

- The relation locks of the evidence tables stay `EXCLUSIVE` until stage 4. They also keep out writers that
  did not get row locks: the assignment owner, the readiness publication, the offline world rebind and the
  transfers of houses and activities. Stage 4 has to convert or gate them.
- The raid scheduler still takes the World lock at the start of its pass. Its pass reads the guard table
  `FOR SHARE`, which waits for every login's `EXCLUSIVE` lock on that table. Without the early World lock it
  could hold the guard rows and wait for the World, while an operation that holds the evidence relations waits
  for the guard: a deadlock. Shorten that lock in stage 4, together with the relation locks (decided 2026-12-23).
- The reconnect still takes the registration row `FOR UPDATE`. With several write connections each reconnect
  would stop the logins for one short pass. Convert it before stage 5.
- Recovery trust is still read by each reconnect. Two answers can arrive in the wrong order; the older one is
  then refused and the client tries again. The shared read could serve it too. Not decided.
- One account written for the first time by two connections at once ends with a unique violation and a retry.
- Custody names one node incarnation, so two nodes cannot accept evidence today. The tests use two
  connections of one node in its place.

**Limits (3.3).** 32 slots, a queue of 200, free slots in arrival order. Only the admission evidence has
them; the other clients of the same transport keep two slots and eight requests. The 256 connections before
admission no longer count the players online. All open connections of one node stay within 512, a new
registered limit, so 256 players can be online while 256 log in. Cast viewers still count as before
admission. The numbers for 500 and 1000 come with their
own measurement.

The number 512 is ours, a start value for the step of 200 players. The owner decided only that players
online get a limit of their own. It is twice `listener.max_connections`, so a node can be set lower. The
planned values are 1000 for the step of 500 players and 2000 for 1000.

**The 64 handshake places.** A connection used to keep its place (`NET03-HANDSHAKE-AUTH-WORK`) from the TLS
handshake to the end of its admission. In a burst of 200, 136 logins waited behind the first 64, and the
evidence queue of 200 could never fill. The place protects against peers nobody has authenticated: the
processor time of handshakes, and entry frames of up to 1 MiB each.

A connection now gives the place back as soon as its handshake is done, and waits for its entry frame without
one. A frame of at most 32 KiB is read without a place; every valid login fits in that. A larger frame takes a
place again before its buffer exists. The handshakes stay at 64 at once, and the frames retain at most
72 MiB instead of 64. What follows is bounded by the 256 connections before admission and by the evidence
queue. Larger frames, cast viewers and World login probes take a place, because they have no queue of their
own. The test `two_hundred_logins_wait_for_no_handshake_unit` holds 200 logins in the admission at once.

**Silent peers.** 64 peers that connect and send nothing used to hold all places until the entry deadline,
20 s in the node configuration. A peer now has 5 s with a place for its handshake
(`listener.handshake_deadline_ms`, 5000 when absent). After the handshake a peer may stay silent until the
entry deadline, because a client may open its next connection ahead of its login. It holds one of the 256
connections before admission in that time, but no place. The tests are
`silent_peers_keep_a_login_out_for_the_handshake_deadline_only`,
`peers_silent_after_tls_keep_no_login_from_its_handshake_unit` and
`a_connection_opened_ahead_keeps_no_unit_and_may_speak_after_the_handshake_deadline`. The change that lets the
silent peer wait without a place is not compiled or run yet.

**Forged grants.** A login checks the signature, bindings and times of its grant in memory before its first
database read, while the node has a trust answer about the key that is younger than 2 s. Under load that is
almost always so. Without such an answer the database read stays first, for a reason: the key comes from
Platform, and the key id in a grant is not authenticated. Asking Platform first would let anyone spend
evidence slots and Platform calls with random key ids, without a known character. The full check after the
evidence is unchanged, so the early one can refuse a login but never admit one.

What stays open:

- A login still waits while 64 handshakes run. That is processor time, about as long as the handshakes take.
- **Limit per address before admission, configurable.** The listener has none, so one address can hold all 256
  connections before admission until the entry deadline. The listener cannot tell the addresses apart today:
  the Platform edge passes the raw TCP stream on and sends no PROXY protocol header (ADR-0024), so by reading
  every player arrives from the address of the edge. The limit therefore belongs in the edge, or the edge must
  send the header first. A small fixed number would also hit load tests and players who share one address.
  To be decided before the server is open to the public.
- Logins with an unknown key id read the database before their grant is checked, at most 256 at once.
- The slots and the queue together hold 232 logins. With more than 232 in the evidence step at once, the rest
  are refused for the moment and retry inside their admission.

## 13. Stage 4: the plan before the code, 2026-12-23

Paper only. The code starts after the promotion to `main`. This chapter answers the four questions asked
before stage 4 and changes the order of work where the first load test showed something new. The rules
themselves stay in chapter 5.

### 13.1 What the first load test showed

One node with the code of `ed701dd526`, the owner's computer, all logins released at once:

- One player got in after 2.7 to 4.5 s and was cut off after 12 to 23 s. Of 10 and of 50 players none got
  in. Each was refused with `postgres_holder` after about 5 s.
- The single connection was **not** full. It worked 2 to 3 s in each 10 s, stood idle for up to 0.8 s at a
  time, and logins waited 1 to 37 s meanwhile. A returned connection was kept for an owner that was not there.
- One login takes about 59 passes of about 7 ms. For 200 logins this is about 80 s on one connection. This
  is arithmetic from two measured numbers, not a measurement.

Two things follow. A queue must hand the connection to a task that is **waiting**, never to a name. And
even a queue without gaps misses the target of 3 s by far, so both are needed: several connections and
fewer passes.

### 13.2 Which passes may run side by side

| Group | Side by side with | Key | When |
|---|---|---|---|
| Login of different accounts | each other and every group below | account, then character | first, stage 5 |
| Logout, save, reconnect | the same, other characters | account, then character | first, with the login |
| Raids, soulpits, projections of one scope | logins, and other scopes | scope | second. They load the connection with no player online |
| Reads of the periodic refresh | everything | none, a snapshot and a check of the revision | second, on the read pool where 4.1 allows it |
| Change of one character's items | other characters | character, then item | stage 6; see 13.6 first |
| Trade, gift, market, guild, house | what shares no key | all characters sorted, then the group | stage 6 |
| Trust writer | not with a login's commit | trust lock, exclusive | as in stage 3 |
| World reset, active content, admin tools, everything not converted | **nothing** | gate, alone | stays |

Two passes of the same character never run side by side.

### 13.3 What replaces the single holder as guarantee of order

The single connection gives five guarantees at once. Each gets its own replacement, and each has its own
test on two connections before a second write connection exists:

| Guarantee today | Replacement | Chapter |
|---|---|---|
| Nobody writes between my check and my write | row or advisory lock by key, in the order of 5.3; unconverted passes stay alone behind the gate | 5.2, 5.3 |
| Results of one character reach memory in the order of their commits | place in the character's queue, taken before the gate, left after memory was updated | 5.7 |
| Numbers of a feed are committed in their order | lock per feed, taken last; or the reader stops at the oldest open transaction | 5.7 |
| Only one process writes for the slot | fence connection, member lock, slot number | 5.8 |
| A lost answer to a commit stops all that depends on it | the keys of that transaction stay blocked until its server process has ended | 5.6 |

**Order of arrival.** The queue for a connection serves waiting tasks in the order of arrival. It wakes the
next one when a connection returns, and the connection is not kept for anyone who is not waiting at that
moment. A login that makes many passes keeps its **old ticket** between them, so it is always ahead of later
arrivals when it asks again. The repair of 2026-12-23 keeps this for one connection; its test, a login of 59
passes against eight fast repeaters inside 5 s, stays valid for the queue of stage 4.

**A pass that must be alone** waits in the same queue. While it is first, no later shared pass overtakes it.
Otherwise a steady stream of logins would keep it out for ever.

### 13.4 Session fencing

Nothing about the generation changes, and no pass may drop its check because it now has a lock:

- Each writing pass reads the session's generation **after** it has the lock on account and character, in its
  own statement, and writes only if it is still the current one.
- Login, reconnect and logout raise or end the generation under the same two locks. So a pass of the old
  connection is either finished before the change, or it finds the new generation and writes nothing.
- The generation of the scope and the slot number are read in the same transaction. They fence the process;
  the session's generation fences the connection of the player.
- The unique indexes for one live session per character and per account stay as the last barrier.

Test: two connections, the old session stopped between check and write, the new login commits. The old one
must write nothing. The test must fail when the check is moved in front of the lock.

### 13.5 Lock order

5.3 stays as it is. Three additions from the work since then:

- The raid scheduler takes the World lock at the start of its pass to avoid a deadlock with the `EXCLUSIVE`
  relation locks of the evidence tables (chapter 12). Both are removed in **one** change, never one alone.
- The reconnect takes the registration row `FOR UPDATE`. Change it to a shared lock before stage 5.
- **Busy is never an answer about data.** On `ed701dd526` a busy connection was read as "this map is not
  served" and ended the session. With more connections a lock that cannot be had at once becomes a
  normal event, so this mistake would grow. A read for a refresh returns three different things: the value,
  "not now", and "wrong". Only the last one ends a session. "Not now" is repeated only while nothing was
  written in the pass. A source scan looks for places that turn the first error into "nothing found".

### 13.6 What remains if the state of a character lives in memory

The owner approved the principle that progress is kept in memory and saved within 5 s, 10 s at most.
Another lane writes that design. This is what it means for the stages here:

| Work | With that model |
|---|---|
| Gate, lock order, queue for the connection | **stays** |
| Login, logout, reconnect side by side | **stays**; that model does not touch them |
| Member lock, slot number, unknown commit | **stays**, and matters more: a save that was lost now holds seconds of play |
| Queue per character (5.7) | **stays**; the save of a character uses the same queue |
| Trade, market, guild, houses with their keys | **stays**; value that moves between two owners is not saved later |
| Converting each step, swing, cast and drop on the ground on its own | **falls away**; one pass, the save of a character, takes their place |
| Read pool for the reads of a step | mostly falls away |

So stages 4, 4b and 5 can be built before that design is ready. Stage 6 starts with the save of a character
and with trade and market. The conversion of single game actions waits for the decision.

### 13.7 Order of work

1. The lists: unconverted places, raw checkouts, writers at `REPEATABLE READ`, item writes without a
   compare, locks of triggers and foreign keys, memory locks taken inside an open transaction. Output: a
   table and a test that holds the numbers.
2. Gate and the queue for the connection, still one write connection. The busy variant for callers that hold a
   lane, the waiting variant for all others.
3. The lock helper with the levels of 5.3 and its debug check.
4. Conversion of the login with its tests on two connections, together with the relation locks of the
   evidence tables and the raid scheduler.
5. Stage 4b: member lock and slot number.
6. Load test with one write connection. It must be no worse than before.
7. Stage 5: second write connection, then the same load test with 10, 50, 100 and 200 players.

Each step is one change with its own review. After step 7 the numbers decide between more connections and
fewer passes for each login. With 59 passes of 7 ms, 200 logins in 3 s would need about 28 connections, so
fewer passes are needed in any case; with the 4 write connections of stage 6 the writing part of a login may
take about 60 ms.

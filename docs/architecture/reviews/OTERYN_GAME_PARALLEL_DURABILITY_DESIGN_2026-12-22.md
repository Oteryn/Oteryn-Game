# Oteryn Game: parallel database work and simultaneous logins

- Date: 2026-12-22
- Status: **DESIGN FOR REVIEW**. No code for the write connections (chapter 5) starts before this
  document is reviewed and the owner has approved it.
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
2. **Too many passes.** One login makes at least 63 passes and 620 statements on one shared
   connection (chapter 2).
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

Two conclusions. One login alone already misses the 3 second goal, so parallelism is not enough. And
waits of up to 17.5 s occurred with the holder only 32% busy, so waiting tasks do not pick up a free
holder in time.

A pinned-count test follows in stage 0. It records every pass of one login by call site, so a new
pass shows as a named difference. It needs PostgreSQL and therefore runs in CI only.

### 2.1 What the goal needs

**Estimate.** Connections = logins x statements x time per statement / (3 s x 60% use).

| Logins at once | Statements per login | Time per statement | Connections |
|---:|---:|---:|---:|
| 200 | 620 (today) | 3 ms (today) | 207 |
| 200 | 620 | 1 ms | 69 |
| 200 | 120 | 1 ms | 14 |
| 200 | 60 | 1 ms | 7 |
| 200 | 60 | 0.5 ms | 4 |
| 500 | 60 | 1 ms | 17 |
| 1000 | 60 | 1 ms | 34 |
| 1000 | 60 | 0.5 ms | 17 |

The target is therefore at most 60 statements and about 10 passes per login, about 1 ms per statement,
and 8 connections for the first target of 200. The time per statement has to be explained first: 3 to 5 ms is far above a local
round trip. Two candidates, neither proven: the shared listener task polls the pass late, and
`game_runtime_scope_assignment_history_valid()` (migration 0003:416) scans the whole assignment history
on every locked fence.

These numbers meet the reopening criteria: criterion 1, because one connection would need 372 s of
work for 200 logins against a 3 s goal, and criterion 2 if chapter 5 is accepted.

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

**3.1a Accept newer trust that says the same (first stage 1 packet).** At commit, the trust row may
have moved forward if all of this holds: same source authority, same key id, same public key, still
trusted, same or smaller clock uncertainty, revision and time not lower. The login keeps the
**earlier** deadline, that of the observation it was composed from.

- A revocation still stops it at once: the row then says not trusted, or holds another key, and the
  commit is refused in the same transaction as today.
- A rollback still stops it: revision and time may not go down.
- The five-second age is not extended, because the older time counts.
- The same rule already exists for a guard that was acquired by the operation:
  `fresh_admission_durability.rs`, `State::SigningTrust`, the `acquired ||` branch.
- Account, character and runtime rows stay under exact equality. They belong to this login, so other
  logins do not move them.
- Places: the comparison in `fresh_admission_revalidation`, and the first check of the trust row in
  `fresh_admission_durability.rs`. The receipt must record the row that was really current.

This is small, but it changes an authority check. It needs its own review and tests for revoked, key
replaced, rolled back, older than five seconds, and unchanged.

**3.1b Share one trust read per node.** One task keeps the trust observation young, and logins use the
stored one while it is young enough (proposal: refresh at 2 s of age; never use past the five-second
rule). Two hundred logins then cost one or two trust reads instead of 200.

- Trade-off to accept: today a login reads trust itself, so a revocation made just before the login is
  seen. With sharing it may be seen up to the refresh age later. This stays inside the five-second
  window the contract already accepts. As soon as one read sees the revocation, every login still
  waiting to commit is refused.
- The current decision forbids background refresh and shared waiters
  (`OTERYN_GAME_NATIVE_SOURCE_RESOURCE_ENVELOPE_DECISION_2026-09-06.md:93`), so 3.1b needs the owner.

What can be shared: the signing trust only. **Account security belongs to one account** and has to be
read for each login. Only two demands for the same account may share a read.

### 3.2 Evidence slots

A login holds one of two slots from before the call to Platform until its last pass is done. The third
demand gets `slots_retained` and must retry. Each observation costs five passes: pending check, pending
check again, checkpoint, accept, clear.

Proposal: accept the observation in **one** pass, together with the guard publication and the
composition. The checkpoint exists to resolve an unclear publication. Accepting is already idempotent
by revision, and after an unclear commit the floor row itself shows whether it landed. This turns 12
passes per round (evidence, publish, compose) into one or two, and a slot is then held only for the
call to Platform.

`fence_custody` takes the single registration row `FOR UPDATE` (`native_admission_source.rs:298`), and
so does the accept itself. With several connections this one row would again serialise all logins. Only
a change of custody needs the exclusive lock; the evidence path needs `FOR SHARE`.

### 3.3 Limits the owner decides

No limit is changed by this document.

| Limit | Today | Accepted where | Reason given there | 200 | 500 | 1000 |
|---|---:|---|---|---:|---:|---:|
| Evidence slots `NSRC-INFLIGHT` | 2 | Native source resource envelope, line 65 | Security and trust side by side; "first-slice policy, not measured" | 32 | 64 | 128 |
| Evidence queue `NSRC-QUEUE` | 8 | same, line 66 | "Fixed small burst budget" | 200 | 500 | 1000 |
| Unclear publications `NSRC-PENDING-PUBLICATION` | 2 | same, line 68; also a database check in migration 0004:90 | Bound to the two slots | not needed with 3.2 | same | same |
| Shared waiters and background refresh | forbidden | same, line 93 | Not in the first slice | trust only | trust only | trust only |
| Connections before admission `NET03-PREADMISSION-CONNECTIONS` | 256 | First-slice limits decision 2026-08-25, line 49 | Conservative first value | 256 | 500 | 1000 |
| Players online on one node | same 256, no limit of its own | `mod.rs:384-387` | None registered | own limit | own limit | own limit |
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

Platform must carry the same burst: each observation is a durable write there. Its capacity was not
checked, because its repository is outside this lane.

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

A read that starts after a commit was acknowledged sees that commit, because it is the same database
and not a copy. A read that started earlier may be older. Anything put into live memory therefore
carries its revision, and live memory drops a value older than the one it has.

### 4.3 Login on the read pool

The 31 first-entry passes become a few reads: one for the session, assignment, root, interpretation and
build, one for conditions, spells, stance and progression, one for equipment and items. Only real
writes stay on the writer: starter items once, a home town that really changed, and the arrival or
respawn that is used up. A check "is there anything to write" is a read.

Start with 4 read connections. The number is configuration.

## 5. Several write connections

### 5.1 Which login steps of different characters truly conflict

| Step | Conflict between two different characters | What to do |
|---|---|---|
| Account guard, account ban, account services | None, if the accounts differ | Lock per account |
| Character root, guard, session, use ledger | None | Lock per character |
| Items and equipment | None | Lock per character |
| Signing trust guard | **Yes**, one shared row | 3.1a and 3.1b |
| Native source registration | **Yes**, one row `FOR UPDATE` | `FOR SHARE` (3.2) |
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

**Inside the node:** a lock in memory, taken where a pass is handed out (`checkout_semantic_measured`
and the background checkout in `db.rs`), before any SQL.

- A pass handed out in the ordinary way takes the gate **alone**.
- A **converted** pass asks for the gate **shared**, and names its keys.
- Result: an unconverted pass is alone in the node, exactly as today. Converted ones run side by side.
  No one has to find a place before it is safe; a place that was missed is only slow.

The gate sits at the checkout and not at the start of the transaction on purpose. Some code starts a
transaction directly on the connection (for example `node/admin_socket.rs:363`), and some passes may
send single statements without one. All of them need a checkout first. The gate costs no statement.

**Towards everyone else** (another node, SQL functions, admin tools): these are held off by the table
lock today, and stay so. A converted transaction that touches the 17 relations takes them in
`ROW EXCLUSIVE` mode. PostgreSQL lets `ROW EXCLUSIVE` run next to itself and blocks it against
`EXCLUSIVE`, so every old table lock keeps excluding converted work without being changed. The locks on
account and character are database locks, not memory locks, so that they also hold between nodes.

**Fairness.** A waiting exclusive lock holds back all later shared ones. Each unconverted pass is
therefore a short stop for everyone. The gain grows as unconverted passes become rare, so the login and
the frequent background passes (soulpits, raids, projections) come first.

### 5.3 Global lock order

Every converted transaction takes its locks in this order and skips what it does not need. Within one
level, keys are sorted.

1. Gate in memory, shared
2. Recovery admission, shared
3. The 17 relations, `ROW EXCLUSIVE`, in the present lexical order
4. World and content state, shared (world reset, active content)
5. Accounts
6. Characters (advisory key, then the root row)
7. Sessions, transports, attempts
8. Scopes: channel, house, ground
9. Groups: party, guild, market side
10. Items, by id
11. Shared single rows
12. Feed numbers and outboxes, last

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
3. Per module, in one change: list the tables it reads and writes; for each rule that spans several rows
   (a count, a `max + 1`, "no such row yet", a sum), name the lock or the unique index that holds it;
   then switch the module.
4. Per module, one test with **two** connections that are stopped between check and write. It must fail
   when the key is left out.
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
3. Each work connection holds a session lock with its own number. Another connection asks for the lock
   of the lost one. It is granted only when the old server process has ended, and with it the
   transaction. Then the receipt is read: present means done, absent means it did not happen.
4. The keys are released and unconverted passes may start again.

If the old server process hangs, step 3 waits, with today's bound. Converted work on other characters
goes on during that time; unconverted work waits, as all work does today. Prepared transactions stay switched off (`max_prepared_transactions = 0`), so no
transaction can outlive its connection.

### 5.7 Publishing after the commit

**Live memory.** With one connection, results reach memory in commit order. With several, two results
for the same character could arrive in the wrong order. The rule: the task takes a place in a queue for
the character **before** it takes a connection, and leaves it only after memory was updated. Different
characters do not wait for each other. Memory also compares the revision and drops an older one.

**Feeds and outboxes.** Several readers use "give me everything after number X". With parallel
transactions number 8 may be committed before number 7. A reader that has seen 8 never sees 7. Known
examples are the guild war notices (`guild_war.rs:50`), the enforcement position (migrations 0835 and
2835), the delivery order (0998), the analytics spool (4131), the gold movements (3620) and the market
end sequence (0191). Two solutions:

- feeds with few entries: a lock per feed, taken last (level 12), so numbers follow commits;
- busy feeds: the row stores its transaction id, and the reader stops at the oldest transaction that is
  still open.

A module that writes a feed is converted only after its feed has one of the two. Order numbers built
with `max + 1` for each character are safe under the character lock.

### 5.8 Losing the slot fence

Today the only connection holds a session lock on the node's slot, so a second node with the same slot
cannot write (`db/holder_recovery.rs`). With several connections:

- One **fence connection** holds the slot lock, exclusive. It does no other work.
- Every write and read connection holds a second lock, the **member lock** of the slot, shared.
- A new owner of the slot takes the slot lock, then the member lock exclusive. It gets the second only
  when every connection of the old owner is gone. It then raises a slot number in the database and
  releases the member lock.
- Each new connection takes the member lock shared and then compares the slot number with the one its
  process has. An old process that connects again sees a higher number and closes.

If a process loses its fence connection, it gives out no more connections, lets running passes end
within their deadline, closes all connections, and starts again as a new owner. Running transactions
are still safe in that moment: their connections hold the member lock, so no new owner can write yet.

If a single work connection is lost, its transaction is gone with it. Only that connection is replaced.

A dead process is noticed by the server after about 30 s through the keepalive settings, as today. All
connections need the same settings.

### 5.9 Size and memory

Start with 1 fence, 4 write and 4 read connections; the numbers are configuration, and one write
connection gives today's behaviour. The runtime for database work has one worker thread today and needs
more. The 12 MiB budget of the present decision assumes one connection (`I + max(R, T) + Q + A`), so it
has to be replaced by a base plus an amount per connection. The amount has to be measured.

Waiting for a connection becomes a queue in arrival order that wakes the next task directly, not a loop
of refused attempts. It replaces the mechanism behind the long waits with an idle holder.

## 6. Stages

Each stage can be shipped and taken back alone.

| Stage | Content | Needs the owner | Way back |
|---|---|---|---|
| 0 | Pass ledger and pinned-count test | no | remove |
| 1 | 3.1a (newer trust that says the same); fewer passes in the login; background passes give way to logins | no | revert |
| 2 | Read pool; first entry and join on it | yes: more connections, new memory budget | pool size 0 |
| 3 | Evidence in one pass, shared trust read, new evidence limits, own limit for players online | yes: chapter 3.3 | old limits |
| 4 | Gate and lock order, still **one** write connection | yes: chapter 5 | revert |
| 5 | Fence connection and second write connection, for the login only | same approval | write connections = 1 |
| 6 | Module after module, four and more write connections | same approval | per module |
| T | One task per connection (chapter 7) | no | revert |
| M | Shared map snapshot (chapter 8) | no | revert |

Stage 4 changes nothing visible. It proves with tests on two connections that the gate and the order
hold, before a second connection exists in production. T and M do not depend on the database stages.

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

1. The limits in 3.3, and a separate limit for players online.
2. One shared trust read per node, with the trade-off in 3.1b.
3. Evidence accepted in one pass without the checkpoint slots (3.2).
4. A read pool and several write connections in place of the single connection, with a new memory
   budget (chapters 4 and 5).

## 10. Not known yet

- The statement count of the join snapshot, and the open leaves in chapter 2.
- Why one statement takes 3 to 5 ms.
- How long the call to Platform takes alone, and what burst Platform can carry.
- Memory per additional connection.
- Which writing transactions use `REPEATABLE READ`. Such a transaction keeps the snapshot from before
  it waited for a lock, so it may not be converted as it is.
- Which item writes have no compare on owner and revision.

The last two are lists that a source scan can produce. They are the first work of stage 4.

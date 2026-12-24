# Oteryn Game: one plan for scale

Status: **proposal, 2026-12-24.** The owner confirmed the direction on this day: the game is built for tens of thousands
of monsters, hundreds of thousands of actions and hundreds of players, and cannot keep working as it does now. Not
approved yet: the amendments to DUR-02 and DUR-03 (section 6 of the memory design) and the second write connection.
This plan joins two designs and changes neither:

- `OTERYN_GAME_CHANNEL_MEMORY_SAVE_DESIGN_2026-12-22.md` ("mem"): play in memory, one save per channel;
- `OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` ("cap"): writes side by side, simultaneous logins.

Labels: **[R]** read in code, **[M]** measured by another lane, **[T]** target, not measured by anybody.

## 1. What stops scale today

1. **Monsters think inside a database transaction.** `monster_profile_cycle.rs` takes the only write connection, opens a
   transaction and computes the turn in it, with the runtime and the spell states locked [R]. The capacity lane measured
   23 s of about 110 s of holder time for this in a run of 404 s [M]. More monsters means everybody waits longer.
2. **All durable work of a node shares one connection** [R]. It also gives five guarantees of order (cap 13.3), so it
   cannot simply be multiplied.
3. **A plain step makes at least 8 read passes, a login about 59** [counted in code, mem 0.1 and cap 13.1].
4. **The connection was often idle while others waited** [M, cap 13.1]. So the queue is part of the problem, not only
   the number of writes.

## 2. What Canary and Crystal do

Read at the donor heads on 2026-12-24.

| | Canary | Crystal | Oteryn after this plan |
|---|---|---|---|
| Monsters and combat | memory; no query in the monster and combat sources | the same | memory |
| Ranking of targets | worker threads; the result is checked against an epoch when it returns (`monster.cpp`) | main thread | worker threads per channel, same check |
| Connections | one handle behind `databaseLock` | pool of 1 to 32, transaction pinned to a thread | several, ordered per character |
| Saving everybody | sample configuration: every hour, asynchronous saving off | the same | about every 5 s, at most 10 s |
| After a crash | each player at another moment | the same | the whole channel at one moment |
| Market | memory first; only an offline partner is saved at once | the same | one transaction, never rolls back |

They are fast because play does not touch the database, not because they write in parallel. That part is taken over.
Their save model is not: it can duplicate or lose items between two players.

## 3. The target

1. **A channel is the unit of parallel work.** Each channel has its own simulation, in memory. Channels never wait for
   each other and never for the database.
2. **A monster turn never holds a connection.** It reads memory, computes, applies, and puts what must be saved in the
   channel's list. Heavy pure work (choosing targets, paths) goes to worker threads with a copy; the answer is used only
   if the epoch is still the same.
3. **Only monsters near players think.** Others wait without cost and without a timer of their own.
4. **The database gets one save per channel** about every 5 s, plus the actions that must commit first (mem 1.3).
5. **Writes of different characters run side by side**, those of one character in order (cap 5).

## 4. Order of work

| Step | Content | Contract change |
|---|---|---|
| 1 | Monster and raid cycle: no pass when nothing is due; the turn is computed before the connection is taken | none |
| 2 | mem A0, A1, A2: no lock held over a database wait; step and swing read memory | none |
| 3 | Load test 1 (section 5), as the base line for the rest | none |
| 4 | cap 4 and 4b: gate, lock order, queue for the connection, member lock | owner's approval |
| 5 | cap 5: second write connection, login first. In parallel mem C1 | owner's approval; DUR-02 |
| 6 | mem C2 and C3 together: items, potions, loot, ground in memory | DUR-02, DUR-03 |
| 7 | Worker threads for targets and paths, if load test 2 shows that a channel needs them | none |

Every step is its own change with its own review and can be taken back alone. Nothing enters the running promotion to
`main` unless the owner says so.

## 5. Targets and the tests that prove them

All numbers are targets [T]. Only 500 players per channel is an earlier owner decision (D128); the others are proposals.

| Test | Load | Passes when |
|---|---|---|
| L1 monsters | one node, 10 000, 30 000, then 50 000 monsters in memory, 2 000 of them active | a channel turn at p99 under 50 ms; **zero** passes for turns with nothing to save |
| L2 play | one channel with 50, 200, then 500 players that move, fight and loot | answer to a step or a swing at p95 under 100 ms, p99 under 250 ms on the server; no refusal because of a busy database |
| L3 actions | several channels, 1 000, 5 000, then 20 000 actions per second on the node | save age p99 under 7 s, never over 10 s; no channel slows another by more than 10 % |
| L4 logins | 50, 100, then 200 at the same moment | 95 % in game within 3 s, none refused (the goal of cap 1) |
| L5 crash | node killed under the load of L2 | at most 10 s lost; no item twice or missing; trade, bank, market and Store complete |
| L6 slow database | 200 ms added to each commit, then an outage of 8 s and of 60 s | play goes on in the first two; a clean hold in the last |

"Hundreds of thousands of actions" means 20 000 per second for 10 s in L3, and a full hour without growth of memory.

Rules: a real node and a real PostgreSQL, the full SHA beside every result, no raised limit to pass. A failed row says
what the limit was: processor, lock, queue or database. The hardware for production is chosen from these results.
Loads above 200 players need the owner's word before they run on the PC.

## 6. Not known

- How many monsters one channel can carry today. Nobody has measured it.
- Whether one core per channel is enough at 500 players. Step 7 depends on it.
- The complete list of what a monster turn writes. It is the first result of step 1.

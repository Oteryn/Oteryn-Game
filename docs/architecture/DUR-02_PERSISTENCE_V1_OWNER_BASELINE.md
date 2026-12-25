# DUR-02 — Persistence v1 Owner Baseline

- Status: **OWNER_ACCEPTED**
- Gate: `DUR-02 — Persistence v1`
- Owner decision date: 2026-08-12
- Owner decision time: 09:41 +02:00
- Source type: `USER_SOURCE`
- Decision packet: `DUR-02_PERSISTENCE_V1_WHOLE_GATE_RECONCILIATION.md`
- Consumes: `DUR-02_PROFILE_NEUTRAL_CHARACTER_PERSISTENCE_OWNER_BASELINE.md`
- DecisionStatus after terminal delivery: **ACCEPTED**
- DeliveryStatus after terminal closeout: **LIFECYCLE_CLOSED**
- ImplementationStatus: **NOT_STARTED**
- Runtime authority: **NONE**
- PostgreSQL DDL/migration execution authority: **NONE**

## 1. Owner acceptance

After the lifecycle-closed whole-gate reconciliation reduced the historical Persistence-v1 catch-all to six genuinely common persistence decisions and explicitly classified all fourteen historical DUR-02 subjects, the owner was presented the complete recommendation and replied:

> tak

This is binding acceptance of:

- the six-rule minimum whole-DUR-02 closure package;
- all fourteen historical subject dispositions;
- the exact destination ownership assigned to moved subjects;
- the implementation-unblocking boundary described by the reconciliation;
- all explicit exclusions and downstream numeric/tooling decisions;
- the supersession/reopening discipline of the reconciliation packet.

The accepted Character persistence partial baseline remains binding and is consumed by this whole-gate baseline; it is not superseded or weakened.

## 2. Canonical whole-gate status

After this owner-baseline delivery is merged and its task lifecycle is terminally closed:

```text
DUR-02 — Persistence v1
DecisionStatus       = ACCEPTED
DeliveryStatus       = LIFECYCLE_CLOSED
ImplementationStatus = NOT_STARTED
Runtime authority    = NONE
DDL/migrations       = NOT_AUTHORIZED by architecture acceptance alone
```

Therefore:

```text
DUR-02 architecture accepted
!= PostgreSQL schema implemented
!= migration files executed
!= Rust persistence runtime implemented
!= server runtime implemented
!= production persistence enabled
```

A later implementation package must explicitly receive implementation authority and prove the applicable migration, concurrency, crash, restore, access-control and E2E behavior on exact revisions.

## 3. Accepted rule 1 — migration authority and immutable migration history

For the current native game database boundary (`oteryn_game`), use one authoritative ordered migration history with project-owned explicit migration artifacts checked into `blakinio/Oteryn-v2`.

Binding rules:

- native game migrations are owned by the game repository/migration authority, never Platform;
- Platform and game migration histories remain separate under ADR-0004;
- migration artifacts are explicit, reviewable and immutable after release/merge;
- production game runtime startup never performs authoritative `auto-create`, `auto-update` or schema synchronization;
- production runtime credentials do not receive routine DDL authority;
- schema migration runs through a dedicated least-privilege migration command/job/role with auditable result;
- ordinary server startup validates supported schema/migration compatibility and fails closed on unsupported state;
- multiple game crates/modules may contribute migration source, but the current `oteryn_game` boundary resolves to one authoritative migration ledger/history;
- migration identifiers/content are not reused or silently reinterpreted after release;
- concurrent migration execution requires a database-visible single-winner exclusion mechanism before implementation is accepted.

A genuinely separate future game persistence authority/database/service may use a distinct migration history only after an explicit architecture decision establishes that boundary.

The exact Rust migration crate/library, file naming syntax and deployment orchestrator remain implementation choices unless later evidence shows they alter correctness.

## 4. Accepted rule 2 — transaction isolation, locking and retry correctness

Persistence v1 has no blanket isolation level that substitutes for an invariant proof.

Binding rule:

```text
correctness-sensitive transaction
-> name invariant + authority rows/constraints
-> prove anomaly closure under selected isolation + locks/constraints
-> READ COMMITTED only when that proof is explicit
-> otherwise bounded SERIALIZABLE or stricter accepted domain mechanism
-> retry/reconcile under the same semantic operation identity
```

Consequences:

- application-only check-then-write is not sufficient for uniqueness, ownership, lease, quota or value-conservation correctness;
- advisory locks are never the sole durable authority for ownership, uniqueness, quota, lease or value conservation;
- deadlock/serialization retries preserve OperationId/TransactionId/Command identity where one exists;
- retries do not manufacture a new semantic operation;
- external side effects cannot live inside blindly retried transactions unless their own idempotency/commit protocol is proven;
- retry/backoff counts remain implementation/performance policy;
- stricter domain contracts such as DUR-03 may impose stronger transaction rules.

## 5. Accepted rule 3 — common durable audit/outbox substrate

Use one ANL-compatible semantic substrate pattern for game-domain mandatory durable evidence:

```text
authoritative mutation
+ required revision/receipt
+ immutable retained durable event record
+ mutable crash-safe publication enqueue/checkpoint state
= one owning PostgreSQL transaction
```

Binding rules:

- ANL-01 remains owner of EventId, event envelope, schema/version, durability/privacy class, payload-byte semantics and replay rules;
- each gameplay/domain contract decides which events are mandatory;
- publication is at-least-once and EventId-stable;
- consumers remain idempotent;
- publisher claim/checkpoint state is restart-safe and mutable, while retained event semantic content is immutable during its accepted retention lifetime;
- claiming/submitting work is not proof of delivery;
- publisher crash leaves work retriable/reconcilable;
- ambiguous broker outcome reuses the same EventId and exact semantic content rather than reconstructing a new event;
- attempted publication never deletes the immutable retained event evidence merely because submission was attempted;
- replay rebuilds evidence/projections and never replays authoritative gameplay mutation;
- best-effort telemetry stays outside the mandatory authoritative transaction;
- item/currency/value conservation remains DUR-03-owned even when it consumes the common substrate.

Physical table/index/partition/broker choices remain downstream.

## 6. Accepted rule 4 — durable acknowledgement, runtime checkpoint and disaster RPO are separate

For a mutation whose contract declares it durable:

```text
success acknowledged
=> owning PostgreSQL transaction committed
=> ordinary process/GameNode restart or failover must reconstruct the committed result
```

Persistence v1 permits no application-chosen loss of already acknowledged committed durable mutations during an ordinary process/node restart.

A lost response after commit is reconciled from durable state/receipts; it does not justify replaying the semantic mutation blindly.

Separately:

- FND-03 owns runtime simulation checkpoint/replay semantics for transient/channel execution state;
- a runtime checkpoint is not a substitute for committed Character/item/database durability;
- disaster PITR to an older point may exclude later committed writes according to a separately accepted/measured disaster-recovery RPO;
- disaster RPO is not permission for ordinary runtime to lose acknowledged committed data.

Exact runtime checkpoint cadence, WAL/archive cadence, RPO and RTO remain downstream OPS/PERF/product policy.

### 6.1 Amendment: channel-batched play mutations

**Status: PENDING.** This clause has no effect until an independent review accepts it. Basis: section 14, an explicit
owner decision. On 2026-12-22 the owner answered "Tak, 5 s i limit 10 s" ("Yes, 5 s and a limit of 10 s") to a save
of play about every 5 s with at most about 10 s of rollback after a server failure; on 2026-12-24 the owner ordered it
to be built. Rationale and failure rules: `reviews/OTERYN_GAME_CHANNEL_MEMORY_SAVE_DESIGN_2026-12-22.md`.

What it changes: for the mutations it names, the reply no longer implies a commit. What it does not change: everything
above for every other mutation, and the rule that a committed result survives a restart.

A mutation class may be declared *channel-batched*. For such a class the reply reports a result applied by the current
runtime owner. It is not a durable acknowledgement in the sense of section 6, and the implication "success acknowledged =>
owning PostgreSQL transaction committed" does not apply to it until the commit of the batch that contains it.

All of the following are required:

(a) every mutation of the class is recorded in one total order per runtime scope, and the durable state of the scope is always
a prefix of that order. The order may be committed in several consecutive PostgreSQL transactions. Only a mutation that the durable owner refuses permanently may be left out,
together with every later mutation of each Character it touched and every later mutation that depends on one left out; every session touched is then ended and reloaded;
(b) the age of the oldest applied mutation without a known commit never exceeds 10 seconds while simulation advances. At this
limit the scope stops simulation until the commit is known;
(c) an unplanned loss of the owning process or its authority may lose only a suffix of that order, for the scope as a whole;
after it no session of the scope resumes without a reload from durable state;
(d) a mutation that is not channel-batched and depends on, or touches, state of the scope commits in the same transaction as
the outstanding prefix or after it. An exemption is named by the owning contract and limited to outstanding values that cannot leave their Character;
(e) logout, scope change and planned shutdown commit the outstanding order completely before authority is released;
(f) each logical transaction keeps its own identity, receipt, audit and outbox evidence, evidence is published only after the commit, and
no proof of one logical transaction may satisfy a guard for another in the same physical transaction;
(g) all effects of one command, including progression paid for by an item, are committed together or not at all;
(h) the unit of a background save is a prefix of that order **across all Characters of the scope**, never the outstanding
changes of one Character. If A drops an item and B picks it up, the save that holds B's pickup also holds A's drop, or an earlier save
does. Saving B alone would leave the item with both after a crash. Test: `a_crash_between_two_saves_leaves_a_prefix_across_characters`;
(i) the database enforces one location per item by itself: the deferred constraint triggers that call `game_item_location_exclusivity_guard()`
(migrations 0025, 0035, 0076, 0128, 0151, 0191, 0994, 2807, 2809, 2842, 3645) count the twelve location tables at commit and refuse a live
item without exactly one location. In each table the item is a key of its own, so it cannot stand there twice either, and an
ItemInstanceId is the primary key of a row that cannot be deleted, so it is never used again. The triggers stay as they are and no save may
bypass them. `game_item_custody_findings()` (migration 5282) lists every id that breaks this; it must be empty after every crash test;
(j) an action that commits first freezes **every** Character whose stored rows it reads or changes and commits after the outstanding changes of
all of them, both sides of a trade included. Tests: `a_trade_saves_the_pending_play_of_both_sides_first`,
`a_trade_does_not_start_while_the_play_before_it_is_unsaved`;
(k) a background write never overwrites a newer committed state. Experience and training compare the values they started from, position and conditions
compare lease and age in the statement itself. A session that has ended, or whose lease was replaced, writes nothing.
Tests: `a_save_never_covers_newer_values`, `an_ended_session_writes_nothing`;
(l) the writer is **on by default** (owner decision of 2026-12-24). `background_save = false` in the `[database]` section of the node turns it off.
While it is off every mutation is written at once as in section 6. Because no setting means on, a node may construct the writer only in the
change that also gives **every** commit-first action its call of (j). Tests: `the_background_save_is_on_unless_it_is_turned_off`,
`while_it_is_off_everything_is_written_at_once`.

**What "prefix" means when mutations share nothing.** Two mutations depend on each other when they have a Character, an item or a container in common, and
through a chain of such mutations. In (a), (c) and (h) only this order counts. A mutation is committed with or after every earlier one that it depends on; two that do not depend
on each other have no order, and their saves may run at once on several connections. What is durable is then a set that is closed under "depends on": it never holds
an effect without its cause, for one Character or across several. No save is sent while one that it depends on has no answer, and the drops, pickups, loot and corpses of a Channel are one owner, so one save of them runs at a time.
Each scope has up to 63 streams of save numbers (migrations 5280, 5284 and 5286); within one stream a save is sent only after the answer to the one before it, and an unknown COMMIT is asked
again with the same number in the same stream. (b) counts the oldest mutation of all. Tests: `an_entry_waits_for_every_save_that_shares_an_owner`, `independent_groups_are_saved_at_once`,
`two_independent_saves_run_on_two_connections_postgres`, `two_saves_of_one_corpse_keep_their_order_postgres`.

Never channel-batched: player trade, market, mail, Store, bank, NPC purchase and sale, houses, depot and stash, bazaar, forge,
imbuing, NPC dice, Character deletion, rename and World transfer, login and session fences, receipts that Platform acknowledges, and
any other operation in which value is paid for a random result. A class that no accepted contract
declares channel-batched is not. Section 6 applies to all of these without change. Disaster RPO remains separate.

Declared with this amendment, and nothing else (stage C1, design section 8.2): XP of an ordinary kill, skill and magic
tries, the stamina debit that belongs to them, HP and mana, conditions and cooldowns, and position. An item class is
declared only by a later amendment that shows its table by table proof.

**Second declaration, PENDING as well (design section 8.3.1; ordered by the owner on 2026-12-24).** These item classes, and no
other: a use of plain food or of a plain potion outside of the Tibiadrome; a drink from, or a pour between, carried vessels; a move or sort inside
the backpack tree of one Character; a drop of a carried item on a plain Ground tile; a TRANSFER of one entry of a monster's corpse into the main backpack, by hand or by one Quick Loot command for several
entries; a pickup of a stack whose own drop still waits in the same order; one shot from the quiver with the ammunition it spends; one
charge of a rune cast on a monster; a conjure with the stack it makes;
a piece of gear put on, changed or taken off between the main backpack and its slot, by hand or with an equipment hotkey, when it has no imbuement, no charges and no contents. It may run out by time while it is worn: the receipt has the moment of the move, which the database checks;
the time that such an item was worn;
USE of a torch that lies in the main backpack itself: it lights or puts out the torch at the moment of the use, which the database checks in the same way;
the MINT of the corpse of an ordinary kill in a Channel with its loot, by the Character who did the most damage.
Their proof is that nothing is proven anew: each is one entry of the order and is written by its ordinary writer with every guard of its tables, with ids and expected
values that were fixed before it entered the order. Several share a physical transaction only while no two change the same item or the worn items of
the same Character, and the deferred constraints are checked after each. Two that only read one container, or that put different items into it, may share one. Several
sorts, and the worn time of several items, may share one since migration 5283: the database keeps one receipt for each of them, and still refuses a second write to one timed item.
Drops, pickups, loot and corpses share a physical transaction among themselves, under the spell lane of the Channel, which is taken once for all of them. The MINT of a corpse
and loot out of that corpse are never in one transaction. Every other change of gear, a pickup of a stored item, craft, charges, the end of a timed item and quest rewards are not declared.

The node records less than what is declared: these item classes, position with HP, mana and rest, conditions, and skill and magic tries with
their stamina debit. Experience of a kill is still written by its own background route. Section 8.2.1 of the design names the exceptions.

## 7. Accepted rule 5 — PITR and restore safety envelope

Production Persistence v1 must be PITR-capable and restore-tested before production-readiness claims.

Binding architecture requirements:

- PostgreSQL base-backup + WAL/PITR capability or an equivalently proven continuous-recovery mechanism appropriate to the accepted topology;
- backup/archive access follows least privilege and accepted encryption/key-management policy;
- replication/high availability is not treated as a backup substitute;
- restore is exercised against named backup artifacts/revisions on a registered operations path rather than existing only as documentation;
- restore validation includes schema/migration ledger, Character/FND-04 fences, operation receipts, durable journal/publication state and all later domain invariants required by accepted owners;
- restored service starts with admission and authoritative mutation closed until reconciliation passes;
- disaster restore establishes a strictly newer non-rollback recovery/authority fence outside values that could have rolled back with the database snapshot, or an equivalently proven mechanism;
- pre-restore TransportBinding/GameSession/lease/runtime authority that cannot be proven current is fenced and cannot resurrect;
- post-restore replay republishes committed durable evidence only and never resubmits gameplay commands as uncommitted work.

Numeric RPO/RTO, backup cadence/retention, provider/topology and restore-drill frequency remain OPS/PERF/product/privacy/security-owned.

## 8. Accepted rule 6 — common compatible schema evolution

Native game persistence follows:

```text
EXPAND
-> MIGRATE / BACKFILL / TRANSFORM
-> VALIDATE
-> CUT OVER compatible readers/writers
-> CONTRACT only after the rollback/compatibility window is intentionally closed
```

Binding rules:

- migrations are deterministic, observable and bounded;
- partial/resumable work is restartable/idempotent where applicable;
- destructive contraction does not occur while an old compatible reader/writer may still serve traffic;
- incompatible writers are fenced before cutover/contract;
- semantic data migrations carry explicit source/destination definition/revision meaning and never silently reinterpret persisted data;
- new authoritative constraints are enabled only after existing data is safely validated/migrated;
- large backfills use bounded batches/progress/resume evidence and do not monopolize gameplay transactions without an accepted maintenance plan;
- rollback is a recovery plan, not a requirement that every migration has a simplistic reversible `DOWN` script;
- unsafe/lossy reversal may require roll-forward repair, compatibility fallback, restore or compensating migration;
- released migration history remains immutable evidence;
- implementation tests every supported mixed-version/cutover window required by the release contract.

Exact zero-downtime guarantees are not implied; maintenance versus online migration remains evidence-driven per migration/release.

## 9. Binding fourteen-subject reconciliation

The historical DUR-02 scope is reconciled as follows:

| # | Historical subject | Binding disposition | Owner / consequence |
|---|---|---|---|
| 1 | migration mechanism and schema ownership | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 1 + ADR-0004 |
| 2 | Character state model and revision fencing | `SATISFIED` | GAME-CHAR + Character persistence partial baseline |
| 3 | Character lease/session persistence ownership | `SATISFIED` | FND-04 + Character persistence partial baseline |
| 4 | inventory/equipment/ground-item transfer transaction boundaries | `MOVED` | GAME-ITEM-01 + DUR-03 |
| 5 | idempotency keys and duplicate-command handling foundation | `SATISFIED` | FND-02 + ANL identities + Character operation receipts; later domain specifics remain domain-owned |
| 6 | isolation levels, locking and retry policy | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 2 |
| 7 | transactional outbox, publication checkpoint, deduplication and recovery | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 3 + ANL-01 semantic ownership |
| 8 | critical audit/journal versus best-effort telemetry semantics | `SATISFIED` | ANL-01 + Character persistence partial baseline |
| 9 | atomic item/currency/security evidence with authoritative mutation | `MOVED` | owning mutation domain + ANL-01; item/currency conservation in DUR-03 |
| 10 | checkpoint interval / maximum accepted progress loss | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 4; numeric runtime/DR values remain downstream |
| 11 | market/guild/house/reward consistency classes | `MOVED` | economy -> EXP-ECONOMY-01; guild/social -> EXP-SOCIAL-01; houses -> EXP-HOUSES-01; recurring/meta rewards -> GAME-META-01; encounter/event rewards -> EXP-EVENTS-01; item/currency conservation -> DUR-03 |
| 12 | partitioning where justified | `IMPLEMENTATION_DEFERRED` | PERF/implementation evidence; no speculative sharding |
| 13 | backup, PITR, restore tests, RPO and RTO | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 5 for capability/safety; numeric objectives downstream |
| 14 | compatible migration rollout and rollback | `RETAIN_DUR02 -> ACCEPTED` | whole DUR-02 rule 6 |

A `MOVED` disposition does not accept the destination gameplay gate. It prevents generic Persistence-v1 from becoming a second semantic owner.

## 10. Consequence for GAME-ITEM-01 and DUR-03

Whole DUR-02 acceptance does **not** require GAME-ITEM-01/DUR-03 to be accepted first.

The ownership chain is now explicit:

```text
accepted DUR-02
-> common persistence substrate + accepted Character/FND-04 persistence may be separately implemented

GAME-ITEM-01 accepted
+ DUR-03 accepted
-> durable item/currency/value mutation may be implemented/proven
```

Until GAME-ITEM-01 and DUR-03 are accepted, no server implementation may claim durable item/currency/value conservation merely because DUR-02 is accepted.

## 11. Implementation transition boundary

This acceptance removes the final generic architecture blocker before a **separately authorized server/persistence foundation implementation programme** for already accepted scopes.

A future implementation programme may be decomposed into bounded executable increments such as:

```text
server bootstrap / GameNode shell
-> protocol-oteryn transport/runtime adapter
-> admission + GameSession + CharacterLease
-> PostgreSQL migration/persistence substrate
-> Character/FND-04 persistence
-> minimal ChannelRuntime
-> later movement/combat/item/content vertical-slice increments
```

However, this baseline itself grants **no implementation authority**. A separate owner authorization/task must explicitly permit code/DDL/migrations and define its exact implementation scope and evidence.

## 12. Preserved authority boundaries

- ADR-0004 remains authoritative for PostgreSQL and separate Platform/game ownership.
- DUR-01 remains authoritative for durable identifier representation.
- GAME-CHAR and the Character persistence partial baseline remain authoritative for Character semantics/storage envelope.
- FND-04 remains authoritative for account presence, GameSession, CharacterLease, reconnect/recovery and ControlLoss semantics.
- FND-03 remains authoritative for runtime execution/checkpoint/replay semantics.
- ANL-01 remains authoritative for event/audit semantic contracts and privacy/durability classes.
- GAME-ITEM-01 + DUR-03 retain item/currency/value semantics and conservation.
- domain gates retain market/social/house/reward semantics.
- PERF/OPS/product/privacy/security retain numeric production recovery, capacity, backup-retention and related operational policy.

Persistence is a correctness substrate; it does not invent gameplay semantics.

## 13. Explicitly not decided

This owner baseline does not choose:

- SQL table/column/index/constraint names;
- exact Rust PostgreSQL driver, ORM/query builder or migration library;
- database pool settings;
- numeric timeouts/retry/backoff;
- exact RPO/RTO/backup cadence/retention;
- backup provider/topology/region layout;
- partition/shard keys;
- read replica/cache topology;
- item/currency/market/guild/house/reward schemas or gameplay semantics;
- profile-specific PvP Character extensions;
- production deployment topology;
- unresolved Reference mechanics.

## 14. Supersession and reopening

A later accepted decision may reopen a specific clause only with named evidence such as:

- a PostgreSQL concurrency anomaly not closed by the accepted transaction policy;
- implementation evidence showing the common durable journal/publication substrate cannot satisfy an accepted domain invariant;
- a database/migration-tool limitation that changes correctness rather than convenience;
- measured performance/maintenance evidence requiring partitioning or another persistence topology;
- security/privacy/legal requirements requiring stronger separation, retention or restore behavior;
- an accepted domain contract proving a historical subject was assigned to the wrong owner;
- disaster-recovery evidence requiring a stronger non-rollback authority fence;
- an explicit owner decision superseding ADR-0004 or this baseline.

ORM defaults, library preference, OTS database schemas, convenience or desire to shorten review are not sufficient supersession evidence.

## 15. No runtime or production authority

This owner acceptance does not authorize:

- PostgreSQL DDL or migration execution;
- Rust persistence adapters/repositories;
- GameNode/server runtime implementation;
- protocol listener/transport implementation;
- FND-04 runtime admission/session/lease implementation;
- database provisioning/credentials;
- durable item/currency/value mutation;
- Platform database changes;
- production backup/restore configuration;
- production deployment or traffic.

It closes the architecture gate so a **later explicitly authorized** implementation task can begin from binding contracts rather than another generic persistence design pass.

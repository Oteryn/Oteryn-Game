# Oteryn Game: play in memory, one save per channel

Status: **design, pending review. No code is allocated.** Date: 2026-12-22.
Code read at `b64cc301c250634d44492bf682377bf4d3fe6888` (PR #4135). It does not change any contract until
the amendments in section 6 are accepted. It covers parts A (play does not wait for the database) and
C (saving in batches). Part B (locks, connections, simultaneous logins) belongs to the capacity design;
its section numbers are cited as "cap".

Evidence labels: **[R]** read in the code for this document, **[I]** reported by a read-only inventory and
not read again, **[E]** estimate, nothing measured. Paths: `GT` = `crates/gameplay/dispatch/src/gameplay_transport`,
`DU` = `crates/gameplay/durability/src/durability`, `M` = `apps/game-server/migrations`.

## 0. The decision and the answer

The owner decided on 2026-12-22, in answer to "do you approve a save about every 5 s, with a limit of
about 10 s of rollback after a server failure?": **"Tak, 5 s i limit 10 s"** ("Yes, 5 s and a limit of 10 s").
The question described: XP, skills, potions, loot and the backpack work in memory and are saved together
for the channel; rare loot, level-up, death and quest completion start a save at once without the player
waiting; trade, market, mail, Store, bank, houses, forge, imbuement and NPC dice never roll back; a short
database outage pauses play.

The design in five sentences:

1. Every kind of row is in exactly one class: **owned** by the channel and kept in memory, **shared** and
   never decided from memory, or **notified** (section 1). A row nobody classified counts as shared.
2. What happens to owned rows is applied in memory, answered at once and put in **one ordered list per
   channel**; about every 5 s the list is written in order, in one transaction.
3. An action on a shared row writes the waiting list and itself **in the same transaction**, and answers
   after the commit.
4. When the oldest unsaved action is 10 s old, the channel stops play until the database answers.
5. Because everything unsaved in a channel is saved in order and lost in order, a crash moves the whole
   channel back to one moment. No item can be on both sides of that moment.

For comparison, Canary and Crystal load the character at login, play without the database, and save each
player separately; their sample configuration has an interval of one hour. A crash there puts players back
to *different* moments, which is how items get duplicated or lost between them. [R]

### 0.1 What waits today

| Action | Database work before the answer | |
|---|---|---|
| Step | movement equipment is read per step; no commit | [I] |
| Melee swing | weapon facts when due; the bounty talisman is read per attacking session in every drain, before the runtime lock | [R] `GT/attack/drain.rs` |
| Ranged shot with ammunition | commit per shot, called with the runtime and spell states borrowed mutably | [R] `drain.rs:808`, `attack/ranged/commit.rs:3` |
| Spell, rune | commit; the reply then also waits for the reward of the kills it caused | [R] `composed_admission/spells.rs:349` |
| Potion, food, equip, quick loot, NPC trade, market, mail, imbuement | read, then commit | [I] |
| Skill tries, conditions, damage | already in memory; skill tries saved by a 1 s worker | [I] |
| Position | saved every 300 s and at shutdown | [I] |

## 1. What is in memory, what is saved, what commits first

### 1.1 Three classes

| Class | Who writes | In memory | Written |
|---|---|---|---|
| **Owned** | only the channel that has the character, or the ground, now | yes, and memory decides | in the channel batch |
| **Shared** | anyone | only as a display | commit first |
| **Notified** | mostly outsiders, but play needs it often | a copy with a revision | commit first; the owner reads it again after a notice |

**Default.** A table not in the list is shared. A test lists every table that a runtime role can write and
fails on one without a class. As with the gate in cap 5.2, a forgotten place is slow, not wrong.

**Whole actions.** An action that touches one shared or notified row is commit-first as a whole. Example:
moving an item from a street tile to a house tile.

### 1.2 The list

| Rows | Class | Note |
|---|---|---|
| XP, level, skills, magic level, mana spent, HP/mana, soul, stamina, food, conditions, cooldowns, position | owned | |
| Kill counters: bestiary, bosstiary, charm points, task and quest progress | owned if the row belongs to one character | account-wide rows are shared |
| Worn equipment, backpack and everything in it, gold coins carried | owned | |
| Item charges, imbuement time, ammunition | owned | the imbuing itself is commit-first |
| Ground items and corpses of the channel, outside houses | owned by the channel | |
| Quest state and quest reward of one character | owned, with an early save | world-wide or account-wide quest rows are shared |
| Bank balance (per account and world), guild bank | shared | |
| Depot, stash, inbox, mail, market offers and escrow | shared | depot could become owned later; not needed for the goal |
| House items, doors, rent, beds | shared | |
| Party, guild, bans, premium, Store entitlements, prey wildcards, account achievements | shared | |
| Outside-changed character facts: Store XP boost, blessings, charm expansion, prey slot, cosmetics, guild membership | notified | |

### 1.3 Commit first, always

Player trade, market, mail, Store, bank, NPC buy and sell, houses, depot and stash, forge, imbuing, NPC dice,
bazaar, and **every other action where a player pays for a random result** (item crafting with a roll,
skinning, gem reveal, mystery items). Otherwise somebody who can influence a crash gets a second roll. The
list of random actions has to be completed by reading `DU/item_craft*`, `consume_transform*` and `item_use*`
before stage C2; until an action is on the owned list it is commit-first by the default of 1.1.

The reply of a commit-first action comes after its commit, as today. What is new is only the prefix: the
waiting list of the channel is written before it, in the same transaction (section 2.4).

### 1.4 Writers outside the channel

| Writer | What it changes for an online character | Rule |
|---|---|---|
| Store item delivery, mail to a recipient, market expiry and match (60 s worker), house rent letters | inbox rows, account bank balance | shared; nothing to do. The owner gets a notice so that the display is refreshed |
| Store XP boost, blessings, charm expansion, cosmetics; refund and revocation of these | character rows, **today without asking whether the character is online** [I] | notified: the writer raises an `external_revision` on the character in its own transaction and sends a notice. The owner reads the rows again. A missed notice is caught by the batch, which reads the revision of every character it writes |
| Prey wildcards | account row | shared |
| Store character customisation | waits for logout already (`service_decision.rs`, `StoreServiceWait::InSession`) [I] | unchanged |
| Bank transfer to an offline or online recipient | account bank balance | shared |
| Guild staff removal | guild rows | notified |
| Staff confiscation and compensation | refused while online [I] | unchanged. "Online" ends only after the last save (3.5) |
| Staff outfit correction | goes through the live channel already [I] | unchanged |
| Staff kick, ban, character rescue; bazaar transfer; house transfer; activity handoff; arena end; login that takes over a session | **ends the session** by SQL (`session_state = 3`) or by a disconnect row [R for the first, `node/admin_socket.rs:1613`, `DU/activity_handoff/entry.rs:545`, `DU/arena_match/terminal.rs:61`] | must first ask the owner to save and release (3.6) |
| Staff views and tools that read owned rows, bazaar valuation | reads | show the last save, up to 10 s old, and say so. If the reader **decides** from it (bazaar valuation), it needs the save request of 3.6 as well |
| Ground decay, field expiry, timed item expiry, imbuement clock, server-save sweep of the ground, world reset | item and ground rows | these run inside the node today [R for the owner sweep, `GT/source_item_cycle.rs`]. They become entries in the channel list. Until one is converted it runs as a commit-first action, so its prefix is written first |

**Not traced, to be closed before the stage that needs it:** the premium evidence caller, auction settlement,
the prey reset caller, forge, party and guild commits in detail, and boss reward expiry (before C3); and a full
check of triggers that write owned rows from outside writers. The item tables alone have over 100 trigger
statements in the migrations. [R, counted, old replaced ones included]

## 2. The batch

### 2.1 The list (journal)

One list per channel, or per instance, held by the runtime owner. An entry carries: its number in the list,
the command and session that caused it, its transaction and event ids, the ids of new items, the characters,
items and tiles it touches, and what to write. New ids are made in the node. That is possible today:
`operator_files::uuid_v7` is used for transactions in most actions [R]; the places that let SQL make them
(for example `GT/equipment_combat_charges.rs:149`) have to change when they are converted.

The order of items lying on one tile comes from a database sequence when the row is written
(`M/0034:11-20`) [R]. Writing in list order keeps the order in memory and in the database the same.

The answer to a repeated command comes from memory while its entry is not saved, and from the receipt
afterwards. The receipts are part of the batch.

### 2.2 How entries are written

Writing all actions one by one with today's SQL is not possible for the frequent ones. 200 players with 1.5
actions per second and 15 statements each need about 4,500 statements per second [E]; one connection does
at most about 1,000 with 1 ms each. Writing only the end state of everything is not allowed either: DUR-03
wants a receipt and proof for each item transaction. So it depends on the kind:

| Kind | Written as |
|---|---|
| XP, skills, HP, conditions, counters, position | one statement per table for all characters of the batch, with the end value and the expected old revision |
| Ammunition, runes, potions, food, charges | all uses of **one stack** in the batch become one consumption with one transaction id, the total, and the list of commands it covers; one statement for all stacks |
| Moves, equip, loot, floor, quest items | one transaction record each, in list order, with today's SQL |

A stack's group of uses ends when any other entry touches the same stack, so order is kept.

**The item guards must see one action at a time.** Several checks run at commit and assume that a physical
transaction holds one action. Two examples in `M/0011` [R]: a ground placement needs an item whose
`last_transaction_id` is still empty, so "dropped by a monster, then picked up" in one transaction would fail;
the ground removal proof compares with the item's *last* transaction, so two moves of one item would fail.
Therefore each item entry runs as: `SAVEPOINT`, today's SQL, `SET CONSTRAINTS ALL IMMEDIATE`, `SET CONSTRAINTS
ALL DEFERRED`, release. This checks each action by itself, as strictly as today, and an error names its entry.
The checks identify a transaction by `created_xact_id`, and `pg_current_xact_id()` stays the same inside
savepoints. [E: to be proven by the first test of stage C3. Later migrations replaced some of these functions;
all of them have to be read then. A table keyed by physical transaction would need its key changed.]

### 2.3 The transaction

1. Locks in the order of cap 5.3, all characters of the batch sorted.
2. Checks: current node registration (`prove_current_incarnation`), channel generation, session generation of
   each character.
3. Channel row: `UPDATE ... SET batch_seq = n WHERE generation = g AND batch_seq = n - 1`. One new table with
   one row per channel.
4. The entries. Outbox rows in the same transaction; nothing is sent out before the commit.
5. Number-ordered feeds last, with the feed lock of cap 5.7.

Batches of one channel never overlap. **Unknown result:** read `batch_seq`. `n` means committed, `n - 1` means
send the same batch again. While it is unknown nothing newer of this channel is written.

**Size.** A batch may be cut anywhere in the list, because every prefix of the list is a correct state. It is
cut so that one transaction takes at most about 100 ms [E], and the rest follows at once. This matters while
there is one write connection: a long batch would block logins.

**Connection.** The batch uses the shared write connection, with the gate taken shared and its characters named
(cap 5.2), and the member lock. Channels take turns, with their 5 s shifted against each other.

### 2.4 Commit-first actions and actions not converted yet

1. Check in memory and reserve what it needs (DUR-03 7.1). Reserved items cannot be used by anything else.
2. Wait until an earlier batch of the channel has its result.
3. One transaction: the waiting list, then a savepoint, then the action. If the action is refused, only the
   savepoint is undone and the waiting list is saved anyway.
4. After the commit, update memory, release the reservation, answer.

So this costs no extra commit, only the statements for the waiting entries. It is also what makes each stage
usable alone: an action that is not converted runs today's SQL behind the prefix, and memory reads the rows it
changed again.

**Exception in stage C1.** While only XP, skills and counters are in the list, an unconverted item action does not
need the prefix: these values cannot be passed to another character, so nothing can be duplicated. It needs the
prefix only if it *decides* from one of them (a level requirement, a quest reward for kills).

## 3. Failure rules

### 3.1 What bounds the 10 s

Measured is the age of the **oldest action that was shown to a player and is not known to be committed**,
including a batch on its way or with an unknown result. The clock is the node's monotonic clock.

| Age | What happens |
|---|---|
| about 5 s | normal save |
| over 7 s | alarm; no new sessions in this channel |
| 10 s | **hold** |

A crash loses at most this age, so at most 10 s of play. Commit-first actions are never lost.
The commit setting of PostgreSQL stays synchronous. Restoring an old backup is a different case and stays under
DUR-02 section 7.

### 3.2 Hold: an outage longer than 10 s

The channel stands still. This is how the loss stays at 10 s although the outage lasts minutes: during the hold
nothing happens that could be lost.

- **Stopped:** damage, monsters, spells, item use, moves of items, steps, decay, conditions, cooldowns and every
  other timer. Nobody can die.
- **Possible:** chat that does not need the database, looking, turning, opening windows already loaded. A request
  that needs a save gets "the server is saving, please wait" and is not queued.
- **Logout** is noted and carried out after the save.
- The player sees one clear message, not a frozen client.
- When the save succeeds, timers continue where they stopped, after a short countdown (proposal: 3 s).
- After **60 s** (proposal, the same as today's grace) the players are disconnected with a message. The node keeps
  the state and keeps trying. The characters cannot log in meanwhile: their sessions are not released, and there
  is no database to log in with.

A brief outage under 10 s is not noticed, except by commit-first actions, which wait.

### 3.3 Node death and lost right to write

- **Death:** the list is gone, the database has the last batch. All characters of the channel and its ground go
  back to the same moment. Logging in loads the character as today.
- **Lost right:** there is no timed lease today. A node loses its right when a newer registration replaces it, and
  each write checks this [R, `DU/runtime_scope_assignment.rs`]. A replaced node is refused at its next batch. It must
  then throw away its list, answer nothing more and disconnect everybody. It never tries to rescue the list.
- A replaced node plays on for at most the time until its next batch, 5 s, and never over 10 s. Two nodes cannot
  both save.
- **A planned** move to another node is not this case; it uses 3.5.

### 3.4 One bad entry

A temporary error (deadlock, serialisation, lost connection) repeats the whole batch with the same number.
A refusal that will repeat:

1. The savepoint names the entry. A joint statement that fails is repeated per character to find it.
2. Dropped are this entry and all **later** entries that depend on it, directly or through another: same item, same
   stack, same tile position, a container of it, or a value it created. Earlier entries stay valid.
3. Everything else is committed. One bad row never stops a channel.
4. All characters touched by a dropped entry are disconnected and loaded from the database; touched tiles are read
   again. **A session never continues after a rollback**, also not within the 60 s grace: the client has seen more than
   the server has, and the receipts are missing.
5. An alarm with the entry, never silent. It is always a bug of ours, because memory allowed it. Three in ten minutes
   (proposal) close the channel for new sessions.

XP and other joint values of a touched character are kept; they do not depend on an item.

### 3.5 Logout, channel change, planned restart

- **Logout and channel change:** the character takes no more actions, an early save runs, and the session is released
  in the same transaction as the last entries (this is a commit-first action, 2.4). The character is "offline" for everybody
  only from that commit. The new channel then loads from the database. A switch never carries memory across.
- **Planned restart:** stop new sessions, hold every channel, save every list completely, release the sessions, then stop.
  Today's shutdown has 10 s in total and 3 s for positions (`node/serve.rs:131-133`) [R]. The save needs its own budget
  before that one starts (proposal: 60 s). If the database does not answer in it, the restart is **cancelled and reported**,
  not forced; an operator can force it and then loses up to 10 s.

### 3.6 Others who end a session

A kick, a ban, a second login or a bazaar sale must not take saved-looking things away from the player or from others who
dealt with them. A player could also use it on purpose: die, log in elsewhere, be alive again. So there are two cases:

- **The owner of the channel is alive:** the request goes to it ("save and release this session"). It does 3.5 and confirms
  by the release in the database. The requester waits up to 10 s. No answer: a ban stays recorded and blocks the next login; the
  other requests fail and can be repeated.
- **The owner is dead or replaced:** its registration is replaced first, then the session ends. This loses up to 10 s, as in 3.3.

No code may end a session of a living owner by SQL alone. If it happens anyway, the batch's session check refuses the
entries of that character, and 3.4 applies. That is safe against duplication, but takes up to 10 s from others too, so it counts
as a bug.

## 4. The early save, and items not saved yet

**What starts it:** loot from a list of rare items (by value or by a mark in the content), level-up, death, quest completion.
The player does not wait.

**It is always the normal batch of the whole channel, only sooner.** It writes the list from its start up to at least this entry.
Never one character alone: if A gave an item to B over the floor and only B were saved, a crash would give the item back to
A as well. If a batch is already on its way, the next one starts directly after it; several reasons are combined into one.

**Death.** Shown at once. The blessings are a notified row, so the death entry reads them inside its transaction and computes
the losses from what is really there; the character root's lock keeps a Store delivery or refund before or after it. Respawn, and
leaving the game while dead, wait for this commit. A crash before it puts the whole channel back to before the death, killer and loot
included.

**An item that is not saved yet** looks normal to the player. There is no mark, because within the channel it is a full item:

| The player wants to | What happens |
|---|---|
| use, wear, drop it, or let somebody pick it up | at once, in memory; it goes into the same list |
| trade it to a player | both see the trade window as usual; after both accept, list and trade are committed together. Seen as a short "saving" |
| sell it, put it on the market, mail it, put it in the depot or a house, forge it | the same: list and action in one transaction, then the answer |
| the database is not answering | the action waits, then ends with "try again"; the item stays where it was |

So a thing that left the channel, or that became money, can never belong to a moment that is rolled back.

## 5. Why nothing is duplicated

1. An owned item can only be used by the one channel that owns it, and only through memory under one lock.
2. Its unsaved history is in one ordered list. What is in the database is always a prefix of that list.
3. Every way out of the channel (trade, market, mail, depot, house, logout, channel change) commits together with the prefix
   before it. So nothing outside can depend on something that may still be lost.
4. Shared rows are never decided from memory.
5. A batch number is used once, a transaction id is used once, and a replaced owner cannot write.

## 6. Amendments (pending on acceptance)

Basis: DUR-02 section 14 allows reopening by an explicit owner decision. The decision is the one quoted in section 0.
The DUR files are not edited on this branch.

### 6.1 DUR-02, new section 6.1

> **6.1 Channel-batched play mutations (owner decision 2026-12-22: "Tak, 5 s i limit 10 s").**
> A mutation class may be declared *channel-batched*. For such a class the reply reports a result applied by the current
> runtime owner. It is not a durable acknowledgement in the sense of section 6, and the implication "success acknowledged =>
> owning PostgreSQL transaction committed" does not apply to it until the commit of the batch that contains it.
>
> All of the following are required:
> (a) every mutation of the class is recorded in one total order per runtime scope, and the durable state of the scope is always
> a prefix of that order;
> (b) the age of the oldest applied mutation without a known commit never exceeds 10 seconds while simulation advances. At this
> limit the scope stops simulation until the commit is known;
> (c) an unplanned loss of the owning process or its authority may lose only a suffix of that order, for the scope as a whole;
> after it no session of the scope resumes without a reload from durable state;
> (d) a mutation that is not channel-batched and depends on, or touches, state of the scope commits in the same transaction as
> the outstanding prefix or after it;
> (e) logout, scope change and planned shutdown commit the outstanding order completely before authority is released;
> (f) within a batch each logical transaction keeps its own identity, receipt, audit and outbox evidence, and evidence is published
> only after the commit.
>
> Never channel-batched: player trade, market, mail, Store, bank, NPC purchase and sale, houses, depot and stash, bazaar, forge,
> imbuing, NPC dice and any other operation in which value is paid for a random result. A class that no accepted contract
> declares channel-batched is not. Section 6 applies to all of these without change. Disaster RPO remains separate.

### 6.2 DUR-03

**§3.1, add:** "Loot, conjured or rewarded items created by a channel-batched MINT are runtime-only until the commit of their batch.
Their ItemInstanceId is allocated when the MINT is applied and is not reused if the batch is lost."

**§4, add after the list:** "For a channel-batched transaction (DUR-02 §6.1) `T` counts as committed with its batch. Properties 1-11 hold
for every prefix of the scope's order. Several uses of one stack may form one BURN `T` that lists every covered command."

**§7.1 item 4, §7.2 and §7.3, replace for this class only:** "For a channel-batched transaction between owned locations of one scope,
the affected value stays available to later mutations **of the same scope**, which are ordered after it. It is not available to a transaction
outside the class, unless that commits in one transaction with the outstanding prefix or after it. An ambiguous batch blocks all later commits of
the scope until it is classified. The batch's PostgreSQL transaction is the durable linearization point. FND-03's rule that no database work
holds the mutation lane is unchanged."

**§8, last two points, add:** "A channel-batched drop is acknowledged as a runtime result. A crash before the commit restores the item
at its previous location together with the whole scope; it never leaves the item at both or at neither. After the commit this section applies
without change."

**§9.1, add:** "The same applies to a channel-batched pickup. A pickup by another character is ordered after the drop, and both are
durable or lost together."

FND-03 and the generation fences are not changed. ADR-0009 needs one sentence that points to DUR-02 §6.1.

## 7. Tests

With a real PostgreSQL, two characters and two processes where a process dies. A *kill* ends the node without shutdown code.
After each kill: load everything, then check that each item id has exactly one place, that the total amount per item type and gold equals one
prefix of the list, and that all characters and the ground are at the same prefix.

| # | Test |
|---|---|
| 1 | **Kill between any two steps.** Points: after memory applied, before the reply, after the reply, after the list is cut, after the transaction starts, after the locks, after each entry, before the commit, after the commit before the node knows, after memory is marked saved. Run for each action kind |
| 2 | **Exchange over the floor.** A drops, B picks up, B drops something else, A picks it up; kill at every point of 1; also with an early save caused by B alone |
| 3 | Same, B then sells, trades, mails, stores in the depot, puts in a house, logs out, changes channel. Each time with a kill before and after that commit |
| 4 | Mint, pick up, move twice, stack, consume, all in one batch: item guards accept it, and each is refused when its receipt is removed |
| 5 | Batch with unknown result, while a commit-first action waits and a new action is applied. Both outcomes: committed and not |
| 6 | The same batch sent twice; the same command sent again before and after the save, and after a reconnect |
| 7 | Database stops for 3, 9, 12 and 90 s: no simulation after 10 s, nobody dies in the hold, timers continue, players disconnected after the limit, everything saved afterwards; a kill during the hold loses at most 10 s |
| 8 | A second node takes over while entries are unsaved: the old one writes nothing more, answers nothing more |
| 9 | One bad entry at the start, middle and end of a batch: exactly it and its dependants are missing, the others are saved, touched sessions are reloaded |
| 10 | Store blessing, XP boost, refund during unsaved play and at the moment of a death: one consistent result in both orders |
| 11 | Kick, ban, second login, bazaar sale and house transfer with unsaved entries: nothing lost with a living owner |
| 12 | Planned restart with full lists; planned restart with a dead database is refused |
| 13 | Random sequences of all actions by several characters with kills at random points, compared with a simple model |
| 14 | Source check: each table has a class; nobody outside the list writes an owned table; no session is ended by SQL alone |

## 8. Stages

Each stage is usable alone and reviewed alone. "Cap" gives the place relative to the capacity stages.

| Stage | Content | What the player notices | Cap | Contract change | Way back |
|---|---|---|---|---|---|
| **A0** | No runtime or spell-state guard held over a database wait (ranged shot first; casts to be checked). Kill rewards no longer delay the reply of a spell or rune | others no longer wait for one player's shot; faster spell reply | independent, now | none | revert |
| **A1** | Copy in memory of worn equipment, speed, weapon and talisman, loaded at login, updated after each commit with its revision. Step and swing read no database | steps and swings without database wait | after the character queue (first part of cap T) | none | switch back to the read |
| **A2** | `external_revision`, the notice, the save-and-release request (3.6). Without the list it only refreshes and releases | nothing | after A1 | none | revert; the column stays |
| **C1** | List, batch, `batch_seq`, hold, final save, table classes. Content: XP, skills, counters, position | hunting without database waits for XP | **after cap 4** (gate, lock order) | 6.1 | switch: every entry is saved at once |
| **C2** | Ammunition, runes, potions, food, charges | shots, runes and potions answer at once | after C1 | 6.2 | same switch, per kind |
| **C3** | Moves, equip, loot, floor, corpses, decay | looting and moving at once | after C2 and **before cap 6 converts the item modules**, so that they are converted once | 6.2 | same switch, per kind |
| **C4** | Quest state and rewards, remaining timers | | after C3; cap 6 for the rest | none | same switch |

The switch makes the action commit-first again. It works in a running version, because a commit-first action saves the list. A version
without the list may only start after a planned restart with everything saved. **No version older than A2 may run next to a node with C1 or
later**, because it ends sessions without asking.

New migrations: A2 one, C1 one, C2 one (receipt with a command list), C3 only if test 4 finds a guard that needs it. Numbers come from the coordinator.

**Go or stop after each stage.** Before C1, C2 and C3 the statement time and statements per action are taken from the capacity stage 0 ledger
and compared with the estimate of 2.2. C1 ends with 200 characters hunting in one channel: batch time, the longest time that logins waited for a
batch, age of the oldest entry. If C2 alone brings more statements through prefixes than it saves (every unconverted loot action writes the waiting
entries first), C2 and C3 are released together.

## 9. Open points

For the owner, all have a proposal and none blocks A0 to A2: 60 s until disconnect in a hold; which loot counts as rare; what the message says.

For the review:

1. Is the savepoint method of 2.2 enough for **all** item guards of later migrations?
2. The list of random actions (1.3) and the writers not traced (1.4).
3. Instances (boss rooms, arena) have their own list. A handoff between channel and instance follows 3.5 and may therefore take one commit longer.
4. Memory: about 1 KB per entry [E]; at 200 players and 1.5 actions per second for 10 s about 3 MB per channel.
5. Nothing here is measured. The capacity session has been asked for the statement ledger.

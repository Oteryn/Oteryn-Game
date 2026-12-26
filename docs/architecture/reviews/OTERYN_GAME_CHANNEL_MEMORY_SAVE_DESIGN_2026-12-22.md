# Oteryn Game: play in memory, one save per channel

Status: **design, revision 3, review clean at `7fed4b58` with three conditions, taken over in 8.1. A0 to A2 are allocated as one train after T10.** Date: 2026-12-22.
On 2026-12-24 the owner ordered the background saving to be built: C1 is allocated as 8.2 describes it, C2 and C3 as far as 8.3 proves them. The amendments are in the owning documents since then, marked pending review.
Revision 1 is `8f9d5af5419f24934e45eb902882debce955bd47`, revision 2 is `fb07ca60339381a80238870adc006e1a1f77a35a`; section 10 answers
each point of their reviews. **What an implementer needs for A0, A1 and A2 is in 8.1, for C1 in 8.2.** The call sites of C1 are in 8.2.1. Folding many item actions into one row (C2, C3) is not possible with today's guards; 8.3 says why, table by table. **8.3.1 is what is built instead: an item action is one entry of the list and one of today's transactions.** 8.4 lists every action that still makes a player wait.
Code read at `b64cc301c250634d44492bf682377bf4d3fe6888` (PR #4135). It does not change any contract until
the amendments in section 6 are accepted. It covers parts A (play does not wait for the database) and
C (saving in batches). Part B (locks, connections, simultaneous logins) belongs to the capacity design;
its section numbers are cited as "cap". It is
`docs/architecture/reviews/OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` at
`04b6c8bf75e1be03b54f7f35f19f7aa911cf88f9` on branch `claude/happy-davinci-ijz3wy-capgame`; it is not on staging.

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
   channel**; about every 5 s the list is written in order, in a few transactions one after the other.
3. An action on a shared row first has the waiting list saved, then commits itself, and answers after that commit.
4. When the oldest unsaved action is 10 s old, the channel stops play until the database answers.
5. Because everything unsaved in a channel is saved in order and lost in order, a crash moves the whole
   channel back to one moment. No item can be on both sides of that moment.

For comparison, Canary and Crystal load the character at login, play without the database, and save each
player separately; their sample configuration has an interval of one hour. A crash there puts players back
to *different* moments, which is how items get duplicated or lost between them. [R]

### 0.1 What waits today

| Action | Database work before the answer | |
|---|---|---|
| Step | no commit, but **at least 8 read passes on the write connection** (PvP lock 1, speed 2 or 3, equipment 3, special movement 2), one more for a step through a field, that one while the runtime is held. The session check takes the admission lock (17 tables, `EXCLUSIVE`, for the whole database) **at least twice per step** | counted in code by the capacity session at `05079be9`, not measured |
| Melee swing | weapon facts when due; the bounty talisman is read per attacking session in every drain, before the runtime lock: 2 read passes per attacker, one attacker after the other, with the spell states held | [R] `GT/attack/drain.rs` |
| Ranged shot with ammunition | commit per shot, awaited while the runtime and the spell states are borrowed mutably, so the channel's runtime is held for the whole commit | [R] `drain.rs:808`, `attack/ranged/commit.rs:3-80` |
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
| Kill counters: bestiary, bosstiary, charm points, task and quest progress | **commit as today**, one transaction per kill, not in the batch | each kill has its own receipt with its own revision step (`M/0019`); batching them is a later choice (8.3) |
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
bazaar, Character deletion, rename and World transfer, login and session fences, receipts that Platform acknowledges, and **every other action where a player pays for a random result** (item crafting with a roll,
skinning, gem reveal, mystery items). Otherwise somebody who can influence a crash gets a second roll. The
list of random actions has to be completed by reading `DU/item_craft*`, `consume_transform*` and `item_use*`
before stage C2; until an action is on the owned list it is commit-first by the default of 1.1.

The reply of a commit-first action comes after its commit, as today. What is new is only that the waiting
list of the channel is saved before it (section 2.4), for **all** Characters that take part.

### 1.4 Writers outside the channel

| Writer | What it changes for an online character | Rule |
|---|---|---|
| Store item delivery, mail to a recipient, market expiry and match (60 s worker), house rent letters | inbox rows, account bank balance | shared; nothing to do. The owner gets a notice so that the display is refreshed |
| Store XP boost, blessings, charm expansion, cosmetics; refund and revocation of these | character rows, **today without asking whether the character is online** [I] | notified: the writer raises an `external_revision` on the character in its own transaction and sends a notice. The owner reads the rows again. A missed notice is caught by the next batch, which reads the revision of every character it writes. A difference does not refuse the batch, because the batch never writes these rows; it only makes the owner read them again. A copy is therefore at most about 5 s old in normal play and 10 s at worst, so a revoked XP boost may count that much longer. Where it matters (death, purchase) the row is read in the transaction |
| Prey wildcards | account row | shared |
| Store character customisation | waits for logout already (`service_decision.rs`, `StoreServiceWait::InSession`) [I] | unchanged |
| Bank transfer to an offline or online recipient | account bank balance | shared |
| Guild staff removal | guild rows | notified |
| Staff confiscation and compensation | refused while online [I] | unchanged. "Online" ends only after the last save (3.5) |
| Staff outfit correction | goes through the live channel already [I] | unchanged |
| Staff kick, ban, character rescue; bazaar transfer; activity handoff; arena end; house transfer; **house rent and eviction; bed sleep; offline world administration** | **ends the session** by SQL (`session_state = 3`) or by a disconnect row. Found by search [R]: `DU/activity_handoff/entry.rs:545`, `DU/arena_match/terminal.rs:61`, `DU/house_transfer.rs:293`, `M/0149:250`, `M/3673:949`, `M/4331:37,111`, `M/4332:36,150` (older house rent versions replaced). The ordinary release is `DU/fresh_admission/offline_terminal.rs:36` | must first ask the owner to save and release (3.6). Added after the review: `DU/core_modules.rs:755-770`, `DU/fresh_admission/retired_holder_release.rs`, and by search `DU/house_scope_handoff.rs:1227` |
| Staff views and tools that read owned rows, bazaar valuation | reads | show the last save, up to 10 s old, and say so. If the reader **decides** from it (bazaar valuation), it needs the save request of 3.6 as well |
| Ground decay, field expiry, timed item expiry, imbuement clock, server-save sweep of the ground, world reset | item and ground rows | these run inside the node today [R for the owner sweep, `GT/source_item_cycle.rs`]. They become entries in the channel list. Until one is converted it runs as a commit-first action, so the list is saved first |

**Not traced, to be closed before the stage that needs it:** whether every second login goes through `DU/core_modules.rs:755-770`, and account closure
(both before A2; the trigger of 3.6 shows what is missed); the premium evidence caller, auction settlement,
the prey reset caller, forge, party and guild commits in detail, and boss reward expiry (before C3; until then they are commit-first by default); and a full
check of triggers that write owned rows from outside writers. The item tables alone have over 100 trigger
statements in the migrations. [R, counted, old replaced ones included]

## 2. The batch

### 2.1 The list (journal)

One list per channel, or per instance, held by the runtime owner. An entry carries: its number in the list,
the command and session that caused it, its transaction and event ids, the ids of new items, the characters,
items, containers and tiles it touches, and what to write. It also carries **the values as they were right after this action**
(XP, HP, stack size, revision), because a save may end at any entry and must then write the values of that moment, not of now.
**All effects of one action are one entry**: a scroll and the XP it gives, an item and the quest state it changes, a kill with the
XP of all its members (its counters and loot commit apart, 8.2). They are saved together or not at all. New ids are made in the node. For transaction ids that is already so in many actions
(`operator_files::uuid_v7`) [R]; some let SQL make them (for example `GT/equipment_combat_charges.rs:149`) [R] and have to
change when they are converted. **Looted items get their
id in SQL** (`DU/item_mint.rs:850`) [R]. In stage C3 the node must make it when the monster dies, otherwise an item that is not saved has no name.
How the other mints do it is to be listed before C3.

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
| XP, skills, HP, conditions, position | one statement per table for all characters of the batch, with the end value and the expected old revision |
| Ammunition, runes, potions, food, charges | all uses of **one stack** in the batch become one consumption with one transaction id, the total, and the list of commands it covers; one statement for all stacks |
| Moves, equip, loot, floor, quest items | one transaction record for **each** action, as DUR-03 asks, many actions per statement, in **runs** (below) |

A stack's group of uses ends when any other entry touches the same stack, so order is kept.

**Runs.** The list is cut into pieces that follow each other without a gap. Each piece is **its own PostgreSQL transaction with its own
number** (2.3). A run ends before an entry that would touch something this run has touched already. So inside one run every item, stack, container and
row occurs once, and the run can be written with one statement per table. The state after each run is a prefix of the list, so a crash
between two runs is as harmless as one between two batches.

Revision 1 wanted savepoints and "waves" that sorted independent entries together. Both were wrong. A row written inside a savepoint carries
another `xmin` than the transaction, and several proofs compare it. And a wave takes entries out of order, so a state between
two waves is not a prefix: half of an agreed swap over the floor could be saved. **A batch transaction uses no savepoint and calls no SQL function
with an `EXCEPTION` block around its writes**, which would open a hidden one; a test checks this.

**When a run ends.** The existing checks ask "is there a proof in this physical transaction?". They stay exactly as strict as
today only if a second action cannot lend its proof. Therefore each kind of action has a written set of **keys**, and an equal key ends the run:

| Check in the database | Key |
|---|---|
| Item change, mint, container entry, ground place (`M/0011`, `M/0128:540-568`: any loop line of this item in this transaction switches the older proofs off) | the item |
| One change of the equipment row per action (`M/3769:116-127`) | the character's equipment row |
| Contents, order, capacity and **owner** of a container; the order on a tile (`M/0034:11-20`) | **every container on the path up to the root**, because the owner and the depth are found by walking up (`M/0227:271-278`); the tile or corpse |
| A proof through the character root or a character row (`M/0179:95-108`, `M/0009:50-135`) | the character root |
| Quest rewards and callbacks proven by `xmin` (`M/0999:88`, `1003:96`, `1300:555-566`, `3804:43`, `4255:24`), world tally (`M/4101:57,106`) | the character's quest state; the world tally is shared, so commit first |
| **One per transaction for everybody:** container sort (`M/0299:18`, `UNIQUE(created_xact_id)`), timed and charge writes (`M/0058:99-105`) | container sort: the next one ends the run, what stands before it still shares one (8.3.1). Timed and charge writes: not in the list |

**A kind of action without a written key set is a run of one.** That is today's transaction with today's guards. So a kind nobody has
read is slow, not unsafe. The remaining risk is a key set that is written wrongly; for that, test 4 removes each receipt in a run that contains a second action.
A kind gets a key set only after the final body of its guards was read in a **migrated database**, because later migrations replaced many of them.
All guards that use `xmin` are listed in 10.1.

**How values and uses go into a run.** In C1 this is fixed by 8.2. XP **from kills**: the rewards of one character in the run become one receipt with the list of all rewards it covers and one
step of the character revision, because `M/0009` accepts only revision + 1 with one receipt per revision. Each reward keeps its own unique
occurrence id in a new child table, so it cannot be paid twice. A level-up closes the group. XP that another check proves by its own receipt is **never merged**: a quest
hand-in, for example, needs a receipt with exactly its occurrence id and amount (`M/1300:555-566`). It keeps its own receipt and revision step, has the character root as a key, and so
ends the run if the character already has XP in it. HP, conditions and position: the value after the run's last entry
of that character. Stack uses: the total within this run. **Protective charges of worn items are not merged**: each belongs
to one swing and one victim and must fall by exactly 1 (`M/3333:20-45`).

**How many runs.** Simulated, not measured: 200 players, 0.3 item actions and 1.2 stack uses per second each, 5 s, about 1,500 entries.

| Keys | All 200 equally active | 60 of 200 do everything |
|---|---|---|
| the whole character is one key | 52 runs | 93 |
| two item actions of one character always collide, uses do not | 18 | 33 |
| they collide in 3 of 10 cases | 10 | 17 |

Which row is true depends on the key sets; with the character root as a key for many kinds it can be the first. With some 25 statements per run and today's 3 to 5 ms per statement,
18 runs need 1.4 to 2.3 s of every 5 s on one connection, and 52 or more do not fit into 5 s [E]. **That is too
much for one shared write connection.** So C3 needs one of these first, decided by measurement: a run sent in **one round trip** (one SQL function that takes
the run as arrays, which leaves mainly the commit and the row work), or the several write connections of cap 5. C1 has no item actions and needs
one or two runs per batch.

### 2.3 The transaction

A save is a row of runs; each is one transaction:

1. Channel row first: `UPDATE ... SET batch_seq = n WHERE generation = g AND batch_seq = n - 1`. One new table with one row per channel.
   The statement raises an error in SQL when it changes no row, so that an abandoned backend also stops. If the
   global order of cap 5.3 puts it elsewhere, it goes there, but always **before any `COMMIT` can be sent**.
2. Locks in the order of cap 5.3, all characters of the run sorted.
3. Checks: current node registration (`prove_current_incarnation`), channel generation, and for each character that its **session, lease and scope
   generation** are those of the entries and the session is not ended.
4. The entries. Outbox rows in the same transaction; nothing is sent out before the commit.
5. Number-ordered feeds last, with the feed lock of cap 5.7.

**A short reconnect** raises only the connection generation; session, lease and scope stay. Today's check compares it too
(`DU/character_progression.rs:522-545`) and would refuse entries made before the reconnect. The run therefore does not compare it. The new connection takes
over the same memory. Receipts keep the generation under which the command came. The command itself was checked against the current connection when it was applied.

**A revoked session that is not ended can still be saved** (`security_revoked` with state 1 or 2). It accepts no new input. This is what 3.6 needs.

Runs of one channel never overlap. **Unknown result:** the text, ids and times of the run stay as they were sent. On a new connection the channel row is read
with `FOR UPDATE`. The old backend holds that row from step 1 until its end, so this read waits for a commit that is still under way instead of
seeing the old value. `n` means committed. `n - 1` means send the same run again. If that send fails because it changed 0 rows, read again; a number that is neither means the right to write is lost
(3.3). While it is unknown nothing newer of this channel is written.

**Size.** A run may also end earlier than the keys demand, because every prefix of the list is a correct state. It is
ended so that one transaction takes at most about 100 ms [E], and the rest follows at once. Other work may use the connection between two runs. This matters while
there is one write connection: a long batch would block logins.

**Connection.** The batch uses the shared write connection, with the gate taken shared and its characters named
(cap 5.2), and from cap 4b on the member lock. It **needs no place in the character queue (level 0)**: its values were copied before, and under the
root lock (level 6) it compares the stored values with those it started from. Channels take turns, with their 5 s shifted against each other.

### 2.4 Commit-first actions and actions not converted yet

1. Check in memory and **freeze everything the action may read or change**: each character it involves with all of its owned rows, its whole container tree,
   and every tile or corpse it touches. From here until step 4 no action of anybody changes these; others see "busy" or wait.
   Only HP, conditions, cooldowns and position go on, unless the action reads them. XP for a frozen character waits until step 4.
2. Save the list up to here, as normal runs, and wait for the result. An empty list needs nothing. **If an entry that touched something frozen was dropped (3.4), the
   action ends here** with "try again".
3. Run the action in its own transaction, with its own locks and gate mode: alone while it is not converted (cap 5.2),
   shared afterwards.
4. After the commit, update memory, lift the freeze, answer. A refusal only lifts the freeze.

**Rules of the freeze.**

- **All or nothing, never waited for.** Everything is frozen in one step under the runtime lock. If one part is frozen already, nothing is frozen and the action
  answers "busy" at once; the client may try again. So two actions never wait for each other, and there is no deadlock.
- **It ends by itself.** It has the deadline of its action (the command deadline that exists today). When it passes before step 3 has started, the freeze is
  lifted and the action answers "try again". With an unknown result it stays until the result is known.
- **Death goes first.** If a frozen character is killed, the death is put down at once and takes no more damage or input. An action that has not started step 3
  ends; one that has is finished first. Then the death commits. A freeze can never save a character.
- **Others are not delayed.** A kill shared by a party gives XP to all other members at once. The part of the frozen member waits as its own entry with the same death,
  and enters the list when the freeze is lifted.
- **Sweeps work tile by tile.** Decay, field expiry and the server-save sweep leave a frozen tile out and come back to it. They never freeze a whole channel.

Reserving only the item that the player named is not enough. An NPC payment looks at **all** coins of the backpack in the database
(`DU/item_fee_burn.rs:1012-1026`) [R] and may burn a stack that, in memory, was dropped meanwhile and lies in another player's bag. A converted action may freeze less: it
gets exact item ids and revisions from memory, and its SQL refuses anything else.

New entries of others between 2 and 3 cannot touch what is frozen. If the node dies between 2 and 3, the list is
saved and the action did not happen. That is a correct state.

**Why not in one transaction.** The batch takes `ROW EXCLUSIVE` and then characters, places and items. An unconverted action then asks for
the `EXCLUSIVE` table lock, or for an account that comes earlier in the order. Both are forbidden in cap 5.3 because they can deadlock.
When both sides are converted they may be joined, if all locks of both are taken at the start. This is an optimisation, not needed for safety.

**Cost.** One more commit for each such action, if something is waiting. It is also what makes each stage usable alone: an action that is
not converted runs today's SQL after the save, and memory reads the rows it changed again.

**Exempt actions.** Saving first is the rule. A short written list names exceptions, and a test fails if an exempt action reads a waiting
value. In C1 the list waits only with XP, skills, HP, conditions and position, which cannot pass to another character. Exempt there are: potion, rune,
ammunition, floor and loot moves, moves within the own backpack, **kill counters and loot of a kill**, and **decay, field expiry and item timers that read
no waiting value**. **Not exempt is everything that decides from these values:**

- equip and swap: they read the stored level and vocation (`DU/character_equipment.rs:1172-1184`) [R];
- pickup and loot into the backpack **while a level change of that character waits**: the capacity comes from the stored level (`DU/item_loop_move.rs:12-14`) [R];
- potions, runes and food with a level or magic level requirement, **while such a change waits**;
- a scroll or item that gives XP, a reward for kills, a death.

Because a level-up starts an early save anyway (section 4), "while it waits" is short. For a kill in C1 this means: the loot is committed as today, the XP a few seconds later.
A crash between them loses XP, not items, and the loot cannot be made twice because it is bound to that death. From C2 on, no item action is exempt.

## 3. Failure rules

### 3.1 What bounds the 10 s

Measured is the age of the **oldest action that was shown to a player and is not known to be committed**,
including a batch on its way or with an unknown result. The clock is the node's monotonic clock.

| Age | What happens |
|---|---|
| about 5 s | normal save |
| 7 s | **brake**: actions with items are no longer applied at once, they wait for the save like commit-first actions. Alarm; no new sessions in this channel. Moving and fighting go on |
| 10 s | **hold** |

The brake is for a database that works but is too slow for the number of actions. Without it such a load would stop the whole channel
although nothing is broken. The brake lets fewer actions in until the list is short again. If it is on often, the channel has too many players
for the present speed; the number of players per channel is then lowered, never the limit.


A crash loses at most this age, so at most 10 s of play. Commit-first actions are never lost.
The commit setting of PostgreSQL stays synchronous. Restoring an old backup is a different case and stays under
DUR-02 section 7.

### 3.2 Hold: an outage longer than 10 s

The channel stands still. This is how the loss stays at 10 s although the outage lasts minutes: during the hold
nothing happens that could be lost. A commit-first action is stopped as well: one that has not started its own transaction ends with "try again"; one
with an unknown result is settled first, before the hold is lifted.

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

A temporary error (deadlock, serialisation, lost connection) repeats the same run with the same number.
A refusal that will repeat:

1. The failed run is repeated as two halves, the earlier first, and so on, until a run of one entry fails. That names it. This costs about ten extra transactions for a
   run of 500 [E]; test 9 measures it with a full list. The clock of 3.1 goes on meanwhile.
2. Dropped are this entry and **every later entry of every character it touched**, and every later entry that shares an item, stack, container, tile, corpse or value
   with a dropped one, and so on until nothing is added. Earlier entries stay valid.
3. Everything else is committed. One bad row never stops a channel.
4. All characters touched by a dropped entry are disconnected and loaded from the database; touched tiles are read
   again. **A session never continues after a rollback**, also not within the 60 s grace: the client has seen more than
   the server has, and the receipts are missing.
5. An alarm with the entry, never silent. It is always a bug of ours, because memory allowed it. Three in ten minutes
   (proposal) close the channel for new sessions.

Point 2 is wide on purpose. Revision 1 kept XP and other values of the character although the item that paid for them was dropped; that can make value. With
the wide rule a dropped scroll takes its XP, and a dropped quest item its quest state and points, with it, and nobody has to find out which later action needed
the new level. For the touched characters it is like a crash, at most 10 s. After it the database is the list **without a closed group**, no longer
a pure prefix. This happens only here.

### 3.5 Logout, channel change, planned restart

- **Logout and channel change:** the character takes no more actions, an early save runs, and the session is released
  in a commit-first action after it (2.4). The character is "offline" for everybody
  only from that commit. The new channel then loads from the database. A switch never carries memory across.
- **Planned restart:** stop new sessions, hold every channel, save every list completely, release the sessions, then stop.
  Today's shutdown has 10 s in total and 3 s for positions (`node/serve.rs:131-133`) [R]. The save needs its own budget
  before that one starts (proposal: 60 s). If the database does not answer in it, the restart is **cancelled and reported**,
  not forced; an operator can force it and then loses up to 10 s.

### 3.6 Others who end a session

A kick, a ban, a second login or a bazaar sale must not take saved-looking things away from the player or from others who
dealt with them. A player could also use it on purpose: die, log in elsewhere, be alive again. So there are two cases:

- **The owner of the channel is alive:** the request goes to it ("save and release this session"). It does 3.5 and confirms
  by the release in the database. The requester waits up to 10 s. No answer: the request fails and can be repeated.
- **The owner is dead or replaced:** its registration is replaced first, then the session ends. This loses up to 10 s, as in 3.3.

**A ban or a security revocation cuts the connection at once** (coordinator, 2026-12-22). It does not wait for the save. In one transaction it is
recorded, blocks the next login and marks the session `security_revoked`; the node then takes no further input from it and closes the connection. Only
saving and releasing the character may take up to 10 s more. The entries made before the cut are saved, also for the sake of others who dealt with that
player. Such writers exist already: `node/admin_socket.rs:1230`, `admin_socket/gpo_3.rs:518`, `node/world_admission.rs:159`,
`DU/platform_streams/security_revocation.rs:213` [R]. They only mark; the release follows from the owner.

**Requests made inside SQL.** House rent ends sessions in a function that holds the property locks (`M/4332:36,150`) [R]. Waiting for the owner there can
deadlock, because the owner's save may need the same rows. So it becomes three steps: record the eviction as due and commit; ask the owners and wait, with no
lock held; a second transaction checks that the sessions are released and finishes the eviction. If one is not released in time, the eviction stays due and
the worker comes back. The other SQL enders of 1.4 (`M/0149:250`, `M/3673:949`, `M/4331:37,111`) follow the same pattern.

**Two more enders.** `DU/core_modules.rs:755-770` ends the predecessor session when a newer scope owner authorises a stale one; the new state is a bound parameter, so a text
search for `session_state = 3` does not find it [R]. If the predecessor's owner is still alive, it must be asked first.
`DU/fresh_admission/retired_holder_release.rs` releases sessions only of holders proven to be ended, under a sealed world reset [R]: that is the
second case above and stays.

**The database enforces it.** From A2 a trigger on the session table records every end of a session that has no reason of 8.1 (A2.4) behind it. From C1 it refuses.
It sees bound parameters and SQL functions alike, which a source check cannot.

No code may end a session of a living owner by SQL alone. If it happens anyway (before C1), the run's session check refuses the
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
| trade it to a player | both see the trade window as usual; after both accept, the list is saved, then the trade is committed. Seen as a short "saving" |
| sell it, put it on the market, mail it, put it in the depot or a house, forge it | the same: the list is saved, the action is committed, then the answer |
| the database is not answering | the action waits, then ends with "try again"; the item stays where it was |

So a thing that left the channel, or that became money, can never belong to a moment that is rolled back.

## 5. Why nothing is duplicated

1. An owned item can only be used by the one channel that owns it, and only through memory under one lock.
2. Its unsaved history is in one ordered list. What is in the database is a prefix of that list, also between two runs; the one exception (3.4) removes an action
   together with everything that depends on it.
3. Every way out of the channel (trade, market, mail, depot, house, logout, channel change) commits only after everything
   before it is saved. So nothing outside can depend on something that may still be lost.
4. Shared rows are never decided from memory. While such an action runs, everything of the channel that its SQL could read is saved and frozen.
5. Each run is checked by the same database guards as a single action today, because no two entries in it share a key.
6. A run number is used once, a transaction id is used once, and a replaced owner cannot write.

## 6. Amendments (pending on acceptance)

Basis: DUR-02 section 14 allows reopening by an explicit owner decision. The decision is the one quoted in section 0.
Since 2026-12-24 the texts stand in the owning documents, marked pending review. They have no effect before that review accepts them.

### 6.1 DUR-02, new section 6.1

> **6.1 Channel-batched play mutations (owner decision 2026-12-22: "Tak, 5 s i limit 10 s").**
> A mutation class may be declared *channel-batched*. For such a class the reply reports a result applied by the current
> runtime owner. It is not a durable acknowledgement in the sense of section 6, and the implication "success acknowledged =>
> owning PostgreSQL transaction committed" does not apply to it until the commit of the batch that contains it.
>
> All of the following are required:
> (a) every mutation of the class is recorded in one total order per runtime scope, and the durable state of the scope is always
> a prefix of that order. The order may be committed in several consecutive PostgreSQL transactions. Only a mutation that the durable owner refuses permanently may be left out,
> together with every later mutation of each Character it touched and every later mutation that depends on one left out; every session touched is then ended and reloaded;
> (b) the age of the oldest applied mutation without a known commit never exceeds 10 seconds while simulation advances. At this
> limit the scope stops simulation until the commit is known;
> (c) an unplanned loss of the owning process or its authority may lose only a suffix of that order, for the scope as a whole;
> after it no session of the scope resumes without a reload from durable state;
> (d) a mutation that is not channel-batched and depends on, or touches, state of the scope commits in the same transaction as
> the outstanding prefix or after it. An exemption is named by the owning contract and limited to outstanding values that cannot leave their Character;
> (e) logout, scope change and planned shutdown commit the outstanding order completely before authority is released;
> (f) each logical transaction keeps its own identity, receipt, audit and outbox evidence, evidence is published only after the commit, and
> no proof of one logical transaction may satisfy a guard for another in the same physical transaction;
> (g) all effects of one command, including progression paid for by an item, are committed together or not at all;
> (h) the unit of a background save is a prefix of that order **across all Characters of the scope**, never the outstanding
> changes of one Character. If A drops an item and B picks it up, the save that holds B's pickup also holds A's drop, or an earlier save
> does. Saving B alone would leave the item with both after a crash. Test: `a_crash_between_two_saves_leaves_a_prefix_across_characters`;
> (i) the database enforces one location per item by itself: the deferred constraint triggers that call `game_item_location_exclusivity_guard()`
> (migrations 0025, 0035, 0076, 0128, 0151, 0191, 0994, 2807, 2809, 2842, 3645) count the twelve location tables at commit and refuse a live
> item without exactly one location. In each table the item is a key of its own, so it cannot stand there twice either, and an
> ItemInstanceId is the primary key of a row that cannot be deleted, so it is never used again. The triggers stay as they are and no save may
> bypass them. `game_item_custody_findings()` (migration 5282) lists every id that breaks this; it must be empty after every crash test;
> (j) an action that commits first freezes **every** Character whose stored rows it reads or changes and commits after the outstanding changes of
> all of them, both sides of a trade included. Tests: `a_trade_saves_the_pending_play_of_both_sides_first`,
> `a_trade_does_not_start_while_the_play_before_it_is_unsaved`;
> (k) a background write never overwrites a newer committed state. Experience and training compare the values they started from, position and conditions
> compare lease and age in the statement itself. A session that has ended, or whose lease was replaced, writes nothing.
> Tests: `a_save_never_covers_newer_values`, `an_ended_session_writes_nothing`;
> (l) the writer is **on by default** (owner decision of 2026-12-24). `background_save = false` in the `[database]` section of the node turns it off.
> While it is off every mutation is written at once as in section 6. Because no setting means on, a node may construct the writer only in the
> change that also gives **every** commit-first action its call of (j). Tests: `the_background_save_is_on_unless_it_is_turned_off`,
> `while_it_is_off_everything_is_written_at_once`.
>
> Never channel-batched: player trade, market, mail, Store, bank, NPC purchase and sale, houses, depot and stash, bazaar, forge,
> imbuing, NPC dice, Character deletion, rename and World transfer, login and session fences, receipts that Platform acknowledges, and
> any other operation in which value is paid for a random result. A class that no accepted contract
> declares channel-batched is not. Section 6 applies to all of these without change. Disaster RPO remains separate.

### 6.2 DUR-03

**§3.1, add:** "Loot, conjured or rewarded items created by a channel-batched MINT are runtime-only until the commit of their batch.
Their ItemInstanceId is allocated when the MINT is applied and is not reused if the batch is lost."

**§4, add after the list:** "For a channel-batched transaction (DUR-02 §6.1) `T` counts as committed with its batch. Properties 1-11 hold
for every durable state that DUR-02 §6.1(a) allows. Several uses of one stack may form one BURN `T` that lists every covered command."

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

**§15, amendment TIMED-RT-1b, replace** "A physical transaction carries at most one timed write (`DUR03-RL-01-TIMED`)" **by:** "A *logical* transaction carries at most
one timed write (`DUR03-RL-01-TIMED`). A physical transaction may carry several only for channel-batched mutations, at most one per item." This needs a new version of the
guard of `M/0058`. It keeps today's refusal for every physical transaction **without** a row in the table of batch transactions (8.3, 1). Comparing `transaction_id` instead
would check nothing, because that column is unique already (`M/0054:71`). It is a condition for C2.

**§40, add:** "For a channel-batched mutation the reply to the player is a *runtime result*, not `success acknowledged` in the sense of this section. The
implication holds from the commit of its batch. A receipt, an audit record, an outbox event and any answer to another service are given only after that commit."


### 6.3 ADR-0009 §11

The list of critical durable operations names inventory and equipment changes, pickup, drop and loot, one-time rewards, durable death consequences and item transformations.
They stay on the list. **Add after it:** "An operation that DUR-02 §6.1 declares channel-batched is atomic, idempotent and recoverable in this sense from the commit of its batch.
Before that it may be lost, but only as part of one common suffix of its Channel or Instance and never beyond 10 seconds of simulation. No crash may leave an
item present in two locations or in none."

### 6.4 FND-03

FND-03 has no state in which a scope keeps its authority but does not simulate. `Degraded` (§16.8) lets local simulation go on, `Checkpointing` (§16.10) is a planned
cut. **Add §16.8.1 `Held`:** "The scope keeps its current ownership generation, but an owning contract forbids simulation until a durable commit is known. No
simulation input is executed and no timer advances; commands that were already reserved get one terminal result (§15.2), new ones are rejected with backpressure (§15.1).
Control, fencing, chat without durable effect and the pending commit are served. New admissions are refused. It ends with the known commit, with
`Fenced`, or with planned shutdown." §12.4 stays: no database work in the mutation lane.

The generation fences are not changed.

## 7. Tests

With a real PostgreSQL, two characters and two processes where a process dies. A *kill* ends the node without shutdown code.
After each kill: load everything, then check that each item id has exactly one place, that the total amount per item type and gold equals one
prefix of the list, and that all characters and the ground are at the same prefix.

| # | Test |
|---|---|
| 1 | **Kill between any two steps.** Points: after memory applied, before the reply, after the reply, after the list is cut, after the transaction starts, after the locks, after each statement, before the commit, after the commit before the node knows, **between two runs of one save**, after memory is marked saved. XP, HP and stacks are those of the last saved entry, not newer. Run for each action kind |
| 2 | **Exchange over the floor.** A drops, B picks up, B drops something else, A picks it up; kill at every point of 1; also with an early save caused by B alone |
| 3 | Same, B then sells, trades, mails, stores in the depot, puts in a house, logs out, changes channel. Each time with a kill before and after that commit |
| 4 | Mint, pick up, move twice, stack, consume, all in one save: accepted, as several runs. Then for **each** kind with a key set: a run with this action and a second one with other keys, the receipt or proof line of one removed, once at the first and once at the last place, also in a **later** run for an item that moved in an earlier one: refused each time |
| 4a | Two entries with an equal key never share a run; a kind without a key set is alone; a run transaction contains no savepoint and no hidden one (all rows of the run have the `xmin` of its transaction) |
| 4b | 200 characters each use a charged item in the same second: all in one run after the new guard, two writes of one item refused |
| 5 | Run with unknown result, while a commit-first action waits and a new action is applied. Outcomes: committed; not committed; **old backend still committing when the node asks**; second send changes 0 rows |
| 5a | NPC payment while the payer's coins are dropped and picked up by somebody else at every point of 2.4; the save before it drops an entry of the payer: no payment |
| 6 | The same batch sent twice; the same command sent again before and after the save, and after a reconnect; **entries made before a short reconnect are saved after it** |
| 6a | A slow database (each statement delayed) with many item actions: the brake comes on, the channel does not reach the hold, nothing is lost |
| 7 | Database stops for 3, 9, 12 and 90 s: no simulation after 10 s, nobody dies in the hold, timers continue, players disconnected after the limit, everything saved afterwards; a kill during the hold loses at most 10 s |
| 8 | A second node takes over while entries are unsaved: the old one writes nothing more, answers nothing more |
| 9 | One bad entry at the start, middle and end of a batch: exactly the closed group of 3.4 is missing, among it a scroll with its XP and a quest item with its state; the others are saved, touched sessions are reloaded; time measured with a full list |
| 10 | Store blessing, XP boost, refund during unsaved play and at the moment of a death: one consistent result in both orders |
| 11 | Kick, ban, second login, bazaar sale and house transfer with unsaved entries: nothing lost with a living owner. After a ban no input of that player is accepted from the moment of its commit, and the connection closes without waiting for the save. House rent with the owner saving at the same time: no deadlock |
| 12 | Planned restart with full lists; planned restart with a dead database is refused |
| 13 | Random sequences of all actions by several characters with kills at random points, compared with a simple model |
| 13a | **Every ItemInstanceId once.** The whole set of live ids with amount and holder in memory equals the set in the database, and `SELECT * FROM game_item_custody_findings()` is empty, after: a crash at the number, between two Characters and at the COMMIT of a save; a crash between two saves; an unknown COMMIT, written and not written; a login during a save; a takeover; drop, pickup, corpse loot and trade, each with a crash in the middle, at the COMMIT and with a lost answer; a Channel change; a planned stop; split and merge of stacks. Written, not run: `authority_cases/channel_save_items.rs`. CI and the test server run the query after every crash test |
| 14 | Source check: each table has a class; nobody outside the list writes an owned table; every writer of an input of the copy of A1 updates or drops it. Database check (trigger of 3.6), run with the whole test suite: no session of a living owner is ended without its release, also with bound parameters and inside SQL functions |

## 8. Stages

Each stage is usable alone and reviewed alone. "Cap" gives the place relative to the capacity stages.

| Stage | Content | What the player notices | Cap | Contract change | Way back |
|---|---|---|---|---|---|
| **A0** | No runtime or spell-state guard held over a database wait (ranged shot first; casts to be checked). Kill rewards no longer delay the reply of a spell or rune | others no longer wait for one player's shot; faster spell reply | independent, now | none | revert |
| **A1** | Copy in memory of worn equipment, speed, weapon and talisman, loaded at login, updated after each commit with its revision. Step and swing read no database | steps and swings without database wait | independent; if the character queue (cap T) exists, the copy uses its order | none | switch back to the read |
| **A2** | `external_revision`, the notice, the save-and-release request (3.6). Without the list it only refreshes and releases | nothing | after A1 | none | revert; the column stays |
| **C1** | List, batch, `batch_seq`, hold, final save, table classes. Content: XP from ordinary kills, skills, HP, conditions, position (8.2) | nothing directly; fewer writes per kill and second | **after cap 4** (gate, lock order); the member lock from 4b on | 6.1 | switch: every entry is saved at once |
| **C2** | Ammunition, runes, potions, food, charges | shots, runes and potions answer at once | after C1 | 6.2 | same switch, per kind |
| **C3** | Moves, equip, loot, floor, corpses, decay | looting and moving at once | after C2 and **before cap 6 converts the item modules**, so that they are converted once | 6.2 | same switch, per kind |
| **C4** | Quest state and rewards, remaining timers | | after C3; cap 6 for the rest | none | same switch |

The switch makes the action commit-first again. It works in a running version, because a commit-first action saves the list. A version
without the list may only start after a planned restart with everything saved. **No version older than A2 may run next to a node with C1 or
later**, because it ends sessions without asking.

**What A0 has to keep.** After the guards were released and the commit is back, the shot is checked again: shooter alive, same session, target alive and in reach, the shooter's trade
and freeze state. If the ammunition is paid and the target is gone or dead, the shot counts as fired and does no damage; nothing is given back. The same rule is written for a spell with a
reagent and for a rune. Two shots of one shooter never overlap. Kill rewards leave the reply, but keep their order of deaths and the logout handshake of `GT/kill_reward.rs:1-14`:
a logout still waits until the rewards of that player are settled. The capacity session confirmed that a cast also waits for a connection while the guards are held
(`GT/native_combat_cast.rs`, about line 3164) [counted in code].

**What A1 has to cover.** Step: PvP lock, speed, movement equipment, special movement, field effect. Swing: weapon and talisman. Acceptance: after warm-up a step, a refused step and a swing
make **zero** passes on the write connection, measured with `observe_passes` (on `-capgame`, not on staging). The rules are in 8.1.

New migrations: A2 one (with the session trigger), C1 two (channel and batch rows; XP receipt with a list of kill rewards), C2 two (receipt with a command list; timed guard that knows batch transactions), C3 one or none (the run
function, if chosen). Container sort needs none: it stays a run of one. Numbers come from the coordinator.

**Go or stop after each stage.** Before C1, C2 and C3 the statement time and statements per action are taken from the capacity stage 0 ledger
and compared with the estimates of 2.2. C1 ends with 200 characters hunting in one channel: batch time, the longest time that logins waited for a
batch, age of the oldest entry.

**C2 and C3 probably have to be released together.** With C2 alone every move or loot saves the waiting ammunition first: at 60 moves per second up to 60
small extra commits per second in one channel [E]. C2 may be built and reviewed first, but is switched on alone only if a measurement shows that it helps.
C3 is not allocated until the runs of 2.2 were counted on recorded play and one of its two ways to write a run fast enough was measured.

### 8.1 A0, A1 and A2 as they are to be built

**A0.** As above: guards are released before a database wait, the shot or cast is checked again afterwards, kill rewards leave the reply. Approved in the second review.

**A1: the copy of what a step and a swing need**

1. **Content.** One value per character in the runtime owner: worn items with definition, tier, charges, remaining time and imbuements; quiver content; weapon proficiency;
   talisman and quest-track values; discovery speed; PvP state (skull, blocks, forfeited protection). Level, skills, base speed and haste are in the owner already and are not copied.
2. **Not in the copy: the character revision.** A step reads it only to hand the same number to the fence check of the same transaction (`DU/character_equipment.rs:400-412`) [R]. It proves nothing.
3. **The fence.** Today each step checks session and scope generation in the database. With the copy nobody checks them per step. In its place each channel makes **one read per
   second for all its characters**: the channel's ownership generation, and per character session state, equipment revision, PvP revision and, from A2, `external_revision`.
   A replaced owner stops the channel; an ended session is closed; a different revision drops that copy. So a missed update lasts at most about 1 s, and a replaced node
   simulates at most about 1 s longer than today. It still cannot write anything, because every write checks the fence itself. It is one statement on a **read
   connection**, never on the shared write connection, and it never waits behind a login or a save. The age counts from the **start of the last read that succeeded**, so a slow read
   counts like a failed one: at 10 s the channel holds as in 3.2.
4. **One way in.** `owner_copy.after_commit(character, change)` is called after **every** commit that names the character, and also after a write whose **outcome is unknown**; that one always drops. The default change is *drop*: the next step or swing reads
   everything once, in one pass. A writer may instead give the new values with their revisions; the owner takes them only if the revision is the next one, otherwise it drops.
5. **Two commits out of order.** A read notes the copy's drop counter before it starts. If the counter moved while it ran, its result is not used and it reads again. So an old
   read never overwrites a newer change.
6. **While a copy is missing** a step waits for the read, outside the runtime lock, as every step does today.
7. **Who has to call it.** The complete list with lines is the inventory of 2026-12-22 (`5dd530a9`). In groups:

| Input | Writers | First version |
|---|---|---|
| Worn item | own commands (equip, use, craft, imbue, forge, coin exchange, NPC, quest) | drop |
| | **not the owner's command:** timed item clock (`GT/timed_item_clock.rs:564,675`), imbuement clock (`GT/imbuement_clock.rs:994`), expiry workers, **charges of the defender on an attacker's hit** (`GT/equipment_combat_charges.rs:168`), death losses, corpse and ground workers | the first two and the charges give their new values, because they are frequent; the rest drop |
| Quiver content | shot, conjure, moves, container sort | the shot gives the new count; the rest drop |
| PvP state | an attack writes **both** players (`DU/pvp_live.rs:452,473`); a death writes the **killers**, who may be in another channel by then (`DU/pvp_death_consequences.rs:69,195`); expiry worker | drop for each character named; another channel sees it by the read of rule 3 |
| Talisman, quest tracks, proficiency, discovery speed | task board, quest writers, reward claims, proficiency, discovery | drop |
| Services on an online character | none may write these inputs: they need the session to have ended | rule 3 as a net |

8. **Tests.** After warm-up a step, a refused step and a swing make **zero** passes on the write connection (`observe_passes`). For each row of the table: change it through its real writer while the
   player moves; the next step or swing uses the new value. A commit between the start and the end of a read. A write with an unknown outcome. A read of rule 3 that hangs. A replaced node stops within the time of rule 3. Test 14 finds a writer that does not call rule 4.
9. **The rest of a plain step**, traced by reading at `7da341fe` (nothing was run). A step on a channel with native gameplay and a bundle map takes about 11 or 12 passes before the reply:

   | Read | When | With A1 |
   |---|---|---|
   | PvP state of the character | every step | in the copy |
   | Gameplay fence, twice for speed and once for the Cyclopedia | every step | replaced by rule 3 |
   | Cyclopedia row for the speed bonus, twice | position maps into the bundle | **added to the copy**; its only writer found is `character_cyclopedia/storage.rs:177` |
   | Session, worn items, session again | every step | in the copy |
   | World policy: fence, session, runtime guard, policy row | bundle map | session from rule 3; guard and policy belong to the channel owner, not to the character |
   | Field pass | decided per world, not per tile; it can be returned unused | must be decided per tile **before** the checkout |
   | Cask, step-in effect, quest, portal and door phases | already decided in memory per tile | unchanged, they stay reads |

   Fields on the ground stay a read in this train: that memory knows "no field here" is not proven, because the list of all field writers does not exist. Rule 8 therefore claims zero passes only for a step in a world whose field pass is not needed, and counts exactly one field pass otherwise. Not traced: the daily boost on a source map, the quest callbacks and the cake phase. The test with `observe_passes` decides about them; a pass it finds is either added here or named as an exception.

**A2: outside changes and ending a session**

1. `external_revision` on a new row per character, not on the character root, because the root allows only typed successors (`M/0009:45-73`). Writers of notified rows raise it in their own transaction.
2. A notice in the node, and the read of A1 rule 3 as the net.
3. "Save and release this session" as in 3.6. Without the list it only releases.
4. **The trigger** on the session table. An end (`session_state` becomes 3) is in order when, **at commit**, one of these is true:
   - the owner's release of this session is recorded in the same or an earlier transaction. The row names session, lease generation and who released. The ordinary release, channel switch, handoff, arena end and house transfer write it;
   - the session's scope has a **newer assignment generation** than the session, so its owner was replaced;
   - the registration of the owning node has ended or was replaced.

   The check is deferred to the commit, so the order of statements inside a transaction does not matter. Bed sleep (`M/0149:250`) and rent (`M/4332:36,150`) set state 3
   themselves, so they pass only with a release row; until they are changed as in 3.6 the trigger **records** them and does not refuse. It is switched to refuse in C1, with its own review, after the whole test suite left no record.

### 8.2 C1 as it is to be built

**The simple choice.** The batch holds XP of ordinary kills, skill and magic tries, stamina, HP and mana, conditions and position. Everything else commits as today, including kill counters, loot,
quests and death. This keeps all proofs of the counters as they are.

| Table | Per save and character |
|---|---|
| `game_channel_batches` (new): world, channel or instance, ownership generation, `batch_seq`, physical transaction id | one row per channel, updated; first statement |
| `game_character_roots` | one step for XP, then one step for skills, if there are any |
| `game_character_xp_receipts` | one row of the new kind *group*; its amount is the sum of its rewards |
| `game_character_xp_receipt_rewards` (new): reward occurrence (primary key), group receipt, character, amount | one row per rewarded kill |
| `game_party_kill_xp_receipts`, `game_party_kill_xp_members` | one per kill and one per member, as today. The member row points to the reward instead of the receipt, and `game_party_kill_xp_complete` (`M/0141:102-117`) compares with it |
| `game_character_progression_state` | level, XP, revision |
| `game_character_build_receipts`, `game_character_build_state` | one receipt with the values before and after |
| condition snapshot, position | the last value |

Rules:

1. **One save is one transaction.** Inside C1 no two entries need different runs, because the values of a character are grouped. The section on runs (2.2) starts to matter with C2.
2. **A cut.** Under the runtime lock the list is closed and the current values of all changed characters are copied. The transaction is built from that copy, outside the lock. Entries after the cut belong to the next save.
3. **A kill is one entry for all its members.** It is kept or dropped for all of them (3.4).
4. **Revision.** Counters and other commits move the character revision between two saves, so memory does not predict it. The save locks the root, takes the stored revision and adds one per step. What it does compare is the
   **XP total and the skill values it started from** with the stored ones, as `DU/character_build/transaction.rs` does today for skills. A difference is a refusal (3.4).
5. **A reward is paid once.** Under the root lock the save checks the occurrence in both places, single receipts and reward rows. The same check is added to the single path. So a kill counted before a switch of version is not paid again after it.
6. **Kills that are not ordinary stay whole and commit first**, with today's transaction after a save of the list: every kill where the XP transaction also records something else or another proof needs it in the same
   transaction. Known: boss room victory (`GT/party_kill_settlement.rs:600-625`), Rotten Blood (`DU/quest_state/rotten_blood.rs:310-335`), Soul War and Primal hazard (`M/0709:42-65`, `M/0708:88`). The kind is decided before the XP is given.
   **An unknown kind counts as not ordinary.**
7. **Level-up** starts an early save. Until then the actions of 2.4 that read the level are not exempt.
8. **Counters and loot of an ordinary kill** commit as today, without a save before them, and need not wait for the XP. The counter's receipt copies the stored level and XP (`DU/bestiary_progress.rs:335-337`); these are the values of that
   moment in the database and are right as such. A crash can leave the counter without the XP of the same kill, never the other way of getting something twice.
9. **Death is a commit-first action:** freeze, save the list, then today's death transaction. It therefore reads the true XP and skills. Section 4 describes the same from the player's side.
10. **The skill worker** (each second) and the position save (each 300 s) end; the batch does both.

**What C1 gives, and what it does not.** After A0 nobody waits for XP or skill commits any more, so C1 changes no waiting time by itself. It removes one transaction per rewarded member and kill and one per training player and second,
and builds what C2 and C3 stand on. The counter and loot transactions stay. Before C1 is allocated the ledger has to show the share of these two in the write time. If it is small, C1 is built together with C2 and C3 or not at all.

#### 8.2.1 What is built, and where play has to call it

Built on 2026-12-24: `DU/channel_batch` (one transaction per save), `DU/db/channel_save.rs` (the run of a save), migrations 5280 to 5282,
`GT/channel_journal` (list, saver, freeze, hold), `GT/list_saver.rs` (its construction, the saver of the node and its log) and `GT/list_end.rs`
(the end of a session). It is **on by default** (owner, 2026-12-24); `background_save = false` in `[database]` of the node's configuration turns it
off. Then the node makes no list: every caller writes at once as before.

**What the running node records:** item actions (8.3.1), position with HP, mana and rest, conditions, and skill tries, mana spent and hunting
stamina. The rounds of the saver take the training of everybody; between them only a new level is recorded and asks for the early save.
Still direct are: a House resident and the first refill of a vocation, because a batch row cannot carry them; the conditions of somebody whose
respawn is pending, because the snapshot of the death is newer; the training of an exercise run and a stamina that grows or that is spent without
tries. A direct writer of training refuses while the list owes training of that session (`owes_training`).

**The XP of an ordinary kill is in the list** (`GT/kill_reward/list_experience.rs`; written, not run). One entry holds all members, and the save is the one of 8.2.
What the kill reads comes from three places:

- **Level and total:** `DU/experience_gate.rs`, one value per node and Character. Every unsaved kill holds it. The other writers of these two columns
  (`character_experience_transaction.rs`, `character_death/commit.rs`, `admin_value/stats/correction/write.rs`) call `direct_write` with the row locked:
  while a kill is unsaved they are refused as "not ready", which every caller tries again after an early save, and else memory forgets the value.
- **Everything else that changes the amount:** `DU/kill_picture.rs`, read in one pass for the hunting group and used for at most 3 s
  (`kill_picture/copies.rs`). A stored command of the player, a party command, a step of the task board and the end of a session forget it at once.
  So Platform, the Store and an event of the World count at the latest after 3 s.
- **Who took part, stamina and distance:** the running game, as before.

The kill commits as before when a World event or a Store boost by hunting minutes has a part in it, when it may pay bounty dust, for forge
creatures, Soul War, Primal, Rotten Blood and overlords, when a member has other progression content, and when a value is not known. The route of a death is chosen
once (`experience_route`), so no transaction pays a death that is in the list. Its corpse with the loot is in the list too (8.3.1).

**The Bestiary kill of the principal is in the same entry** (`KillFacts::bestiary`, `DU/channel_batch/bestiary.rs`; written, not run). It has the
occurrence, command and receipt of the direct writer (`DU/bestiary_progress.rs`), so a death counts once on both ways. The count is raised from the
stored row under the lock of the root, so there is no expected value and nothing to refuse for a difference. Each counted kill keeps a receipt and a
revision step of its own; the kills of different Characters share their statements. The tracker and the titles read the store, so they are asked
again after the save (`take_saved_credits`). The talisman is the one of the picture at the death.

Prey and task board credit are still transactions of their own behind the game; they are rule 8. Prey needs the gold of the corpse and the live
selection; the board makes rewards and items and needs the lane. The picture says which kills the board of a member counts
(`TaskBoardData::wanted_kills`). For any other kill nothing is written for this member and there is no pass, except to reload a quest copy that
lost its revision.

A new level is seen by XP and the skill page at once. HP, mana, speed, spells and titles of the level follow its early save, because their owner
(`GT/level_up_live.rs`) reads the stored Character.

**A planned stop** closes the input, saves the list for at most 15 seconds (`LIST_SAVED_AT_STOP`), and only then writes the last positions and
withdraws. It is shorter than the 60 seconds of 3.5, because the host kills the node 30 seconds after it asked for the stop. If the list is not
saved in this time, the owner ends with an error and says how many entries are lost.

A missing `commit_first` is the dangerous kind: the action would commit before the play it builds on. `item_writer_contract_tests.rs` names every
writer of items and every end of a session.

| Where | Call |
|---|---|
| `GT/channel_states.rs`, `ChannelSessionStates` | field `channel_journal`, made once per scope with its ownership generation |
| `GT/serving.rs:487`, beside the position writer | `run_list_saver` (`GT/list_saver.rs`) as a holder owner of its own; `ChannelOwner` by the composed owner. `run_last_position_writes` still runs for what the list does not carry and finds the rest unchanged; `run_training_checkpoints` runs as before. `RunEnd` other than `Off` and `Saved` ends the process with an error |
| `ChannelOwner::collect` | `capture_last_position` (`GT/last_position/capture.rs:95`) → `record_position`; the capture half of `save_conditions_at_actor_end` (`GT/condition_persistence.rs:178`) → `record_conditions`; the prepare half of `save_spell_training_once` (`GT/training_save.rs:323`) → `record_training`, completed from `take_saved_training()` |
| Ordinary kill: `GT/kill_reward/list_experience.rs`, before the lane | `record_kill`. `Held`, `Full` → the kill is settled later. Every other refusal → today's transaction, which waits for the unsaved kills of its members. After a save `take_saved_credits` tells which Bestiary kills are stored |
| Death and respawn: `GT/composed_admission/death.rs:434,754`, `GT/pvp_death.rs`, `GT/promotion_death.rs:49` | `commit_first` of the dead Character and of every killer whose row changes |
| Logout, channel change: `GT/logout.rs:297`; `GT/composed_admission/release.rs:361`, `grace_expiry.rs:340` | `leave`, then `released` after the commit |
| Ends asked for from outside (3.6) | the owner is asked, then `leave`; A2's trigger is the net |
| Player trade, market, mail, bank, guild bank, Store, NPC shop and trade, depot, stash, forge, imbuing, item craft, houses | `commit_first` with **both** sides where there are two, held until memory shows the result |
| Character delete, rename, World transfer | they need the session to have ended, so `leave` came first; nothing to add |
| Level or skill read from the database by any other action (quest, task board, spell learning, equip requirement) | `commit_first`, or the value from memory |
| Admission | refused while `!accepts_sessions()` |
| Every loop that moves or hurts: monster cycles, attack, step, cast | `play()` first. `Brake`: nothing new that needs the list. `Held`: nothing at all, timers stand still. A session with an `ending()` is disconnected |
| `DU/party_kill_xp.rs`, `reconcile_in_transaction`; `DU/quest_state/rotten_blood.rs:318` | read `grouped_reward_id` beside the single receipt, or a grouped kill looks unpaid |

**A refusal without a name.** PostgreSQL also answers with an error when it restarts, or when somebody ends the connection. Such an error says nothing about the save, and
3.4 would drop good play for it. So a nameless refusal counts only if the same owner can open its row in the database right after it (`store.rs`, `answers`, at most 2 s);
otherwise the same save is sent again. A database that still answers but cannot write (disk full) is not told apart from a bad entry until `SqlxFailureClass` names SQLSTATE
classes 40, 53, 57P and 58 (owner of `DU/core_modules.rs`).

### 8.3 C2 and C3: table by table, and why they stay commit-first

Read on 2026-12-24 at `b9ed2aa0`. The packet allowed C2 and C3 where a table can be proven safe against duplicates. **None can be today without changing
guards that other lanes own**, so no item row is folded and items keep the guarantees they have. The table says why. What takes the wait away without a fold is in 8.3.1.

**The common reason.** The item guards run at the *end* of the physical transaction and compare a receipt with the item as it is *then*:
`src.last_transaction_id = NEW.transaction_id` and `src.quantity = NEW.source_quantity_after` (`M/0083:85-215`), the same for spell lines, shots and conjured items
(`M/0034`), equipment (`M/0035:75-121`) and timed writes (`M/0058:121-131`). Two receipts for one item in one physical transaction therefore refuse each other: after the second use the
first receipt no longer describes the item. The other half of the proof is `created_xact_id = pg_current_xact_id()`: a receipt is good only in its own transaction. Folding ten potions into
one row needs a new receipt kind and a new arm in every one of those guards. They were replaced by many later migrations, some of which patch
the body text of the installed function (`M/2807`, `M/3333`), so their final text exists only in a migrated database. Changing them blind is how items get duplicated.

#### C2: ammunition, runes, potions, food, charges

| Table | Writer today | Proof that stands in the way | Decision |
|---|---|---|---|
| `game_item_use_records` (food, potions) | `DU/item_use.rs`, one row per command | names stack, entry and flask as they are at commit (above) | commit first. Way: receipt with a list of commands, `quantity_before - quantity_after = count` |
| `game_spell_item_receipts`, `game_spell_item_lines` (ammunition, runes, conjured items) | `DU/spell_item_transaction.rs`; a shot is one receipt with exactly one line, `before = after + 1` (`M/0184`) | the same, and the one-unit rule | commit first. Way: the shot rule becomes `before = after + shots` with the range of ordinals |
| `game_character_equipment_state` | every shot and equip | revision + 1 per receipt, and the receipt must equal the final row (`M/0035:63-121`) | commit first, together with the row above |
| `game_item_timed_state_writes`, `game_item_timed_states` (charges, burning time) | `DU/item_timed*`, one write | one per item and physical transaction; until `M/5283` one per transaction (`M/0058:99-105`) | worn time and torches are entries of the list, the rest commits first, finding 1 |
| `game_pvp_swing_charge_writes` | defender's charges on a hit | one row per swing and victim, proven by the harm row of the same transaction (`M/3333:20-45`) | commit first, finding 2 |
| `game_item_condition_potion_receipts` and the other effects of a use | with the use | hang on the use record | with the use |
| `game_item_audit_outbox` | one event per use | `created_xact_id` | one event per receipt, whatever its size |

#### C3: moves, equip, loot, floor, corpses, decay

| Table | Writer today | Proof that stands in the way | Decision |
|---|---|---|---|
| `game_item_instances` | all | revision + 1 with one receipt per step; many deferred triggers, among them public views and world reset | commit first |
| `game_item_ground_locations`, `game_item_container_entries`, `game_item_nested_entries`, `game_item_corpse_container_entries`, `game_item_container_slots`, `game_character_equipment_slots` | moves, loot, death, decay | primary key per table, and the one-location guard of DUR-02 §6.1 (i) over all of them. This guard needs **no** change: it looks at the final state, so a net move A to C is fine for it | the guard is ready; the receipts below are not |
| `game_item_loop_move_receipts`, `game_item_loop_move_lines` | `DU/item_loop_move.rs` | each line is proven against the custody at commit; a chain drop, pickup, drop leaves only its last step true | commit first. Way: one net line per item with the list of commands |
| `game_item_mint_receipts`, `game_item_mint_reservations` (loot, corpses) | `DU/item_mint.rs:850` | the item, transaction and event ids are made in SQL (`game_character_uuid_v7()`), so memory cannot name the item before the commit; `minted_transaction_id` is unique | commit first. Way: ids from the caller |
| `game_item_container_sort_receipts` | sort | none since `M/5283`; before, `UNIQUE(created_xact_id)` (`M/0299:18`) | an entry of the list |
| `game_item_audit_outbox` | all | as in C2 | as in C2 |
| Ground decay, field expiry, corpse decay (`M/0015`) | workers | receipt in the same transaction | commit first, in the background. Nobody waits for them |

#### Answers to the open findings

1. **Timed guard.** The exemption can now be written: a row of `game_channel_batches` whose `batch_xact_id` is the current transaction can only come from `game_channel_batch_advance`, because the runtime role
   has no write right on that table (migration 5280). The exemption is sound for *different* items. It is **not** installed: without a timed entry in the list it would be a loosened guard without a user.
2. **Protective charges.** Answer: they stay outside. A charge belongs to the harm of its swing, so it can be batched only with that harm, and PvP harm is commit-first.
   Hits by monsters need no harm row and follow finding 1 when it is built.
3. **Kill counters.** They stay as they are, one transaction per kill in the background. C1 does not need them, and a crash between a counter and its XP loses XP but gives nothing twice (8.2 rule 8).
4. **Keys.** A net fold does not need the runs of 2.2: with one line per item no two lines of a save share an item, so all lines go into one set of statements and container paths are no key any more. This replaces the runs for C3.
   What is left to prove is that the *final* tree satisfies every guard, for which each guard has to be read in a migrated database.
5. **Measurement.** Still none. Nothing here was run.

**The smaller next step, recommended before a fold.** DUR-02 §6.1 (a) allows the order to be committed in several consecutive transactions. So an item action can enter the list as *one entry that is
one of today's transactions*, unchanged with all its proofs, and the saver commits them one after another in order. Nobody waits, every guard stays, and a crash still leaves a prefix. It saves no
database work, so it needs the write rate of a channel to be measured first. It needs from the owners of `DU/item_use.rs`, `DU/spell_item_transaction.rs`, `DU/item_loop_move.rs` and `DU/item_mint.rs`: ids given by the
caller, expected values given by the caller, and a form that runs on a given transaction.

C4 (quest state and rewards) stays an outline. Its rewards are items, so it waits for C3.

#### 8.3.1 Item actions behind the game, as they are written

Ordered by the owner on 2026-12-24. This is the smaller next step above. **The code is written on top of C1, and the node constructs the list (8.2.1).** The amendments
of section 6 that allow it are pending review.

**An entry.** The player acts, memory decides with a copy of what he carries, and one entry goes into the list. It holds its transaction id, event id, the id of every item it makes, and each value it expects.
The saver runs today's writer with all its guards and compares its result with the one that the player was shown. A repeat uses the same ids, and the receipt of the entry proves whether it was written.

**Groups.** Consecutive entries share one physical transaction as long as no key is equal. The deferred checks run after every entry (`SET CONSTRAINTS ALL IMMEDIATE`), so each receipt meets the rows as its own action left
them. A key is each item an entry changes and the Character when it changes worn items. A sort and the time of a worn item had one fixed key each, because the database took one of them in a transaction (`M/0299:18`, `M/0058:99-105`); migration 5283 takes several. Items come first, plain entries of C1 last. A group starts no
further entry 50 ms after it took the admission relations, because that lock stops every session of the database.

**Under the spell lane.** Loot and a drop change rows of the Ground or of a corpse. Their owner lock is only safe under the spell lane. The saver takes the lane before `BEGIN`, once for a group of them. Entries that need the lane and entries that do not are never in one group, and kills and training are not in a group under the lane, so the lane is held for item work only. Of a mixed round the list makes two saves, each a closed set: whatever an entry depends on is in its save or in an earlier one (`GT/channel_journal/list.rs`).
Order: lane, free connection, audit activation, recovery gate, admission relations, then the rest (header of `DU/channel_batch/store.rs`). Nobody waits for the saver while he holds the lane.

**Saves at the same time** (written, not run). The order that counts is between entries that share a Character, an item or a container; there is no order between the others. With more than two write connections
the list has a stream of save numbers for each connection that is not kept for waiting players, at most seven (`SAVE_STREAMS`, `M/5284`). A free stream takes the next group, but no entry that shares an owner with a save on its way
or with an older entry that waits (`List::pick`). So an entry goes out only when what it depends on is committed or in the same save, and it does not matter which save ends first. The Ground and the corpses of a Channel count
as one owner, because the store counts 40 corpses in a scope and 32 things on a cell under one lock for the Channel (key 33): one save under the lane at a time. While a refused save is taken apart the others wait. Whoever waits
for his own entries waits for those only (`List::reached_by`).

**Several Channel processes on one database** (written, not run). A save and a player's own pass lock the admission relations in the shared mode with one write connection as well, and one lock for each owner (`DU/db/pass_locks.rs`). So the
processes do not wait for each other. A pass that names no owner locks them `EXCLUSIVE` as before, and so does every pass of an older version, which is correct beside a new one and only slower.

**More than one write connection** (written, not run; the default stays 1). `write_connections` may be 1 to 64 and needs `slot_member_lock`; a restart is enough to change it. More than `cores` is allowed and says so in one line. Each connection opens when it is needed and closes after ten minutes without use, so 64 cost nothing until they are used. The `max_connections` of PostgreSQL has to cover the write and read connections of every process and some more. The database tasks have `runtime_threads` worker threads, by default one for each core and at most four. No order depends on their number: passes already ran on the threads of the node, the recovery of the holder starts one task only, and every order comes from the holder queue, a lane or a lock in the database. The scope has one stream of save numbers for each lane but the first (up to 63, `M/5286`). The operator tools may claim
their slot with the member lock too (`M/5285`). A process without the member lock waits at its start for the members of the one before it and gives up with `recovering_slot_members`; a binary from before the lock already refuses the newer schema. A melee hit or a shot at a
player names both players, so their locks are taken in one order before the first row, and two who hit each other cannot deadlock (`checkout_players_pass`). A cast and a cycle of player fields find their victims and sources only inside the transaction. They lock the
relations `EXCLUSIVE`, like trade, market, houses, guilds, bank, mail, Store, world events, resets and stored Ground or corpses. Hits of one World still wait for each other at the World party lock.

**The corpse of an ordinary kill** (`DU/item_mint/queued.rs`, `GT/kill_reward/list_kill.rs`; written, not run). The settle still plans the loot. Then it gives the corpse and every item in it their ids, puts all of
them as one entry into the list and binds the corpse at once: it can be opened, and its killer loots it before its save. Loot names the corpse, so it is saved behind it and goes when it goes. The save writes the
reservations and the mints of the ordinary kill in one transaction with these ids. One read before it finds the room on the Ground; unsaved corpses count as stored ones. With 40 corpses in the scope or 32 things
on the cell the kill commits as before, or first waits for the unsaved ones. The corpse is stored as before for a quest, a boss, a world event, an Instance, a body without loot rules, remains that a quest tool
reads, and a kill in which somebody else did the most damage. The time in which only the killer may loot counts from the save, so it can be up to 5 s longer. Rare loot, a level and a shared kill ask for the early
save. After a crash the XP and the counters of a kill can be there without its corpse.

**A refused entry.** Every later entry goes that has the same session, or that touches an item of a refused one, and so on. Those sessions end and load again. The others are saved.

**An action that commits first** freezes its parties and waits for their entries before it takes the lane. A command that needs stored items does the same at one gate (`GT/connection/serve/command.rs`). A writer that the server
starts asks (`server_item_write`). `GT/item_writer_contract_tests.rs` holds the list of all writers with the answer of each and fails for a new one.

**What it costs.** Each entry still makes its statements. The transaction, the fence, the lane and the COMMIT are paid once for a group of up to 64 item entries, and a group under the lane ends after 50 ms like
every other. So loot and drops of a Channel are no longer limited by one COMMIT each. **This is counted, not measured, and goes into the load tests.**

**Switches and figures** (written, not run). In `[database]`: `write_connections` (1 to 64), `read_connections` (0 to 32), `runtime_threads` (0 to 64, 0 is automatic), `save_group_items` (1 to 64, default 64), `save_group_time_ms` (1 to 1000, default 50). While somebody plays, each Channel writes one line `channel_saves` about every 10 s: entries produced and saved,
groups and the mean number of entries in one, the time from an action to its COMMIT (p50, p99), the age of the oldest unsaved entry, and the time of one transaction (p50, p99) without the wait for a connection. The same line has the write connections of the process: in use, idle and waited for now, the wait for one (p50, p99), COMMITs in a second, transactions that waited 5 ms or longer for their first locks, deadlocks (40P01) and refusals with 40001 (`DU/db/write_figures.rs`). It names nobody (`GT/channel_journal/figures.rs`).

**The load tool** (written, never compiled or run): `apps/game-server/examples/channel_save_load`, started by hand, by no CI job. 500 synthetic players on a Channel move, use runes, drop and pick up, kill and loot from memory, with the real list, saver and item writers, for 1, 2, 4, 8, 16, 32 and 64 write connections and groups of 1, 16 and 64, a minute each. Then two Channels play on one database at the same time. It prints one table with the figures above, and fails on a dropped entry, on play that a planned stop could not save and on any row of `game_item_custody_findings()`.

    OTERYN_LOAD_DATABASE_URL=... cargo run --release -p oteryn-game-server --example channel_save_load

It needs an empty database on a disposable PostgreSQL 18 server and a superuser there, and `max_connections` of 100 or more for 64 write connections. It refuses a database that has Characters. The two Channels are two roots with their own holder slot and runtime in one process, so the counts of the write connections are those of both together. Corpses from memory stay few (one in 1.5 s), because a Channel makes 40 of them at most.

### 8.4 What still makes a player wait for the database

**Behind the game since 8.3.1** (written, not run): plain food, potions outside of the Tibiadrome, fluids between carried vessels, every move and sort inside the backpack tree, putting on, changing and taking off plain gear, also with a hotkey, a drop on a plain tile and its pickup while the drop is unsaved, Quick Loot of a monster's corpse and Loot All as one entry while everything wanted fits, one entry of a monster's corpse into
the backpack, also before that corpse is saved, a look at an item, opening and scrolling a container. Map objects that need nothing stored, and a key in a door, do not ask the database for the item. The first such action after a login, or after an
action that commits first, still reads the carried items once, and the first loot waits for the entries before it. The rows below say what is left.

Found on 2026-12-24 at `b9ed2aa0` by a search for every call in `GT` of a `DurabilityRoot` function that takes a database pass; lines are the calls. Not measured. Left out: what never
rolls back (1.3), login and logout, administration, and workers for which nobody waits. "Files of" is who works on them today.

| Action | Where the player waits | Why it still commits first | What removes the wait | Files of |
|---|---|---|---|---|
| Step | `paced_movement.rs:844` equipment; `movement_equipment.rs:223`; `paced_movement/step_in_effect.rs:182`; field effects `field_step_ingress.rs:829` | reads only, except the effect of a tile | the copies of A1: read from memory, updated by the writer of the item | lane P |
| Shot with ammunition | `attack/ranged/from_memory.rs`, `attack/ranged/commit.rs`, `owner_copy/shots.rs`, `spell_item_transaction/queued.rs` | one unit per receipt (8.3 C2) | nothing for ammunition of a worn quiver (written, not run): the unit leaves the quiver copy when the shot hits, and each shot is one entry of the list. Stays stored: a throwing weapon, ammunition in its own slot, weapon charges, the Tibiadrome, a shot during a stored command | lane P |
| Spell without items | nobody waits while the copies are there: `native_combat_cast/from_memory.rs` (written, not run) | the first cast after a login and after a change of the worn items, the quiver, the talisman or the account reads its caster once and is stored; so is every cast that harms a player, starts a delayed strike or a field, trains with a receipt, or finds the copy of the Ground older than 3 s | nothing is needed. Training that waits in the list never delays or refuses a cast (`list_training.rs`) | nobody |
| Rune out of a carried bag, by USE and by hotkey | nobody waits while the copies are there: `rune_use_bridge/from_memory.rs`, `native_combat_cast/from_memory.rs` (written, not run); the charge is one item entry (cause 5265) | stored as before: a worn rune (its use moves the equipment revision), the Tibiadrome (no charge is used), a rune that makes a field, summons, convinces or works on an object, a hit on a player, a hit that a quest counts, and the first rune after the copies are gone | a copy of the worn items for the worn rune; nothing for the rest | nobody |
| Conjured rune, ammunition or food | nobody waits while the copies are there: `world_item_cast/from_memory.rs`, `spell_item_transaction/queued/conjure.rs` (written, not run). Reagent and made items are one entry of the list, one receipt as before | stored as before: a worn reagent, a full main backpack (food then falls on the ground), an item that decays from its making, a black skull with an aggressive conjure, and the first cast after the copies are gone | nothing is needed | nobody |
| Worn or world-changing rune, familiar, field removal, a player's field, stance | `native_combat_cast.rs:3530,4005`, `player_field.rs:876`, `field_removal.rs:241,342,388`, `composed_admission/spells.rs`, `familiar_cast.rs:661,1334,1414`, `stance_cast.rs:267` | a field is a row of the Ground that everybody sees (`field_removal.rs:241`), and the hit of a player's field has a receipt of that row (`player_field.rs:883-956`). A familiar has companion rows and an actor of its own. The receipt of a stance binds the exact revision of the Character (`stance_cast.rs:90-116`), which every kill, quest step and level moves | the Ground of the Channel in memory (section 6); a stance receipt without the Character revision | nobody |
| Combat numbers of the Cyclopedia | `attack/cyclopedia.rs:290` | nobody waits: it runs beside a swing that has read the worn rows again, and is left out while the database is busy | nothing is needed | nobody |
| Scroll, condition potion, potion in the Tibiadrome, fluid on the ground, cosmetic item, gourmet dish | `item_use_gourmet.rs:295,426`, `item_use_temple_scroll.rs:184`, `condition_potions.rs:272`, `drome_cube_use/kooldown_aid.rs:319`, `cosmetic_item_use.rs` | the result is only known from stored state (run of the arena, active conditions, clock of the database) | a copy of that state | nobody |
| Equip, unequip and swap between a slot and the main backpack (command 9) | nobody waits while the copies are there: `loop_move/from_memory/equip.rs`, `character_equipment/queued.rs` (written, not run). One entry of the list, the ordinary receipt as before. What a Character wears has one copy, `owner_copy/unsaved_worn.rs`: every reader of a live Character settles its stored read there | an item that runs out by time while it is worn moves here too. Its receipt has the moment of the move (`moved_at_unix_ms`, migration 5266), the clock of the wear starts there, and the move that takes it off writes its last wear in the same transaction. stored as before: an item with an imbuement, charges or entries of its own, an item that burns wherever it is, one whose time is over, the ring i9393 (`loop_move/from_memory/equip.rs`, `left_to_its_owner`), a quiver, ammunition, the extra slot, a carried collection quest, a move that the rules refuse, a level rule while a new level is unsaved, and the first change after the copies are gone. Another writer of the worn items is refused until the save | the clock of row "Timed items" for the items with charges or an imbuement | nobody |
| Hotkey equip | nobody waits while the copies are there: `loop_move/from_memory/equip.rs`, `character_equipment/hotkey.rs` (written, not run). Memory and the stored writer choose the item with the same functions, and the receipt keeps the words of the press | stored as before: whatever the row above leaves there, an item in a carried bag or in the loot pouch, a hand that has to be freed first, a container that the player chose for what comes off, and ammunition | nothing is needed: such a press is rare | nobody |
| Pickup of a stored item, drop on a tile with a rule | `loop_map_pickup.rs:276,620,635`, `equipment_move.rs:917` | about 30 stored writers of the Ground could take the item between answer and save | every one of these writers asks the list first. Nothing for a drop that is still unsaved: no stored writer can see it, so its pickup is one entry behind it (`loop_move/from_memory.rs`, written, not run). In the one pass between the two saves such a writer could still take it; the pickup is then refused and the session ends, and nothing is doubled | nobody |
| Quick loot by category, into the Gold Pouch, of one item in an open corpse, of a bag with something in it, or when something does not fit; its settings; corpse of a player; loot that could finish a collect quest; loot into a full or too heavy backpack | `quick_loot.rs:359` (`execute_quick_loot_with_view`), `item_quick_loot.rs:545` (`corpse_plan`), `item_ref_admission.rs:608,627` | the categories and the pouch need the stash, Premium and the quiver rules; the owners of a player's corpse; quest state. A command that finds nothing in memory also goes to the transaction, because a corpse may be known to the stored rows only | the plain Click and Loot All are one entry since 8.3.1 (`loop_move/from_memory/quick_loot.rs`, written, not run); C4 for the rest | nobody |
| Look at a worn item, a readable document or an arena trophy; depot and mail text | `item_look.rs`, `mail_text.rs:167`, `depot.rs:197,288` | worn items and texts are not in the copy | the copy of the worn items | nobody |
| Timed items, torch, imbuement clock | `timed_item_clock.rs:573,690`, `torch_lifecycle.rs:209`, `timed_item.rs:284` | the clocks run in the background and nobody waits for them. USE of an item with charges waits, and so does USE of a torch on the Ground, worn or in a bag. USE of a torch in the main backpack itself does not wait (`torch_lifecycle.rs:56`; written, not run). The equip of an item that runs out by time only does not. The writers are two groups with two states (listed 2026-12-25). Torches (`game_torch_clocks`): `game_torch_use` (migration 4153:110), `game_torch_drain` (4153:189, from `spell_item_temporal.rs`) and the triggers for a new and a retired torch (4153:280). Charges and times (`game_item_timed_states`): USE and the worn clock (`item_timed_state.rs:500,511,952,963`), hits (`equipment_combat_charges.rs:168`), a field (`equipment_field.rs:206`), exercise weapons (`exercise_training.rs:227`), crusher (`item_craft/crusher.rs:122`), dispenser (`consume_transform/dispenser.rs:269`), coin and magic converter (`coin_exchange.rs:681,847`), repair (`item_timed_runtime/repair.rs:153`), enchanting (`item_craft/enchanting.rs:248`), a claimed reward (`reward_claim_mint/charges.rs:84`) and the House functions (migrations 0945:225,358 and 1167:173,307,508). `game_torch_use` and `game_torch_drain` take the time of the database when they run (4153:160,193). So a use from memory has its own function, `game_torch_use_at` (migration 5266:46), which takes the moment of the use: a torch that is lit and put out before the save has burned for the time between. The copy of the carried items is the one owner of that time (`ItemUseInventory::torches`). The last 5 s of a stage and its end stay with the drain, which begins the next stage at the stored deadline and so needs no moment. The age of a worn item comes from its equip receipt: the moment that the saver gives (migration 5266; the database refuses one in the future, older than 90 s or before the last one of the Character), or the commit time when there is none | The other torches: one on the Ground needs its owner lock and the distance (4153:156), a worn one moves the equipment revision (`game_torch_apply`). For charges `TimedRuntime::sessions` is the owner of the worn items, and hits, field and exercise ask it. The worn clock saves within the 10 s rule already: each round of the list takes the time since the last mark, at least 4 s, as one entry of the item (`timed_item_save.rs`, `item_timed_runtime/queued.rs`; written, not run). The guard of the timed rows takes the worn time of several items in one transaction since migration 5283, still one write for each item, so the clocks of all worn items share a save; each costs a row of `game_item_timed_state_writes` in each round. Without a list it saves once a minute as before | nobody |
| Tools, craft, harvest, skinning, terrain, coins | `item_craft/harvest.rs:127`, `item_craft/skinning.rs:108`, `item_craft/terrain.rs:729`, `item_craft/enchanting.rs:166`, `item_craft/conversion.rs:63`, `item_rotate.rs:214,422`, `consume_transform_use.rs`, `coin_use.rs` | burn and mint in one receipt with ids made in SQL; some results are random; coins commit their acceptance and their result in two transactions | ids from the caller for one kind after the other; the random ones stay | nobody |
| Offline and dummy training | `loop_training/exercise.rs:509,617,802`, `loop_training/mod.rs:243` | start and stop only. Shots collect their charges and tries in memory and a checkpoint saves them | nothing is needed | nobody |
| Resting and hunting stamina | `hunting_stamina.rs:410,558` | nobody waits: the minutes of a hunt are saved with the tries in the list, resting and minutes without tries with their own receipt | nothing is needed | nobody |
| Conditions, last position, training | `last_position/listed.rs:51`, `list_training.rs:104`; the direct writers `condition_persistence.rs`, `last_position/periodic.rs`, `training_save.rs` for what the list does not carry | nobody waits: they are in the list since 2026-12-24 (written, not run) | a House resident, the first refill of a vocation and an exercise run in a batch row | nobody |
| Ordinary kill | `party_kill_settlement.rs:484,578,649`, `kill_reward.rs:4547`, `prey/kill.rs:55`, `quest_kills.rs:121`, `hive_shared_kills.rs:31` | XP is in C1; counters, charms and quest steps have receipts of their own | A0 moved them into the background; the caster still waits for the kills of the own spell. A dead creature leaves the view at once and its body is shown from memory (`GT/list_corpse.rs`), except while a script of its own decides. It opens when the kill is settled: since 8.3.1 the settle puts the corpse into the list and no longer commits it (`kill_reward/list_kill.rs`, written, not run). Since 8.2.1 its XP counts in memory for all members at once and is saved with the list, with the Bestiary kill in the same entry. Prey keeps its transaction behind the game, and so does the task board of a member who has a task for this kill | lane P (`kill_reward.rs`) |
| Quest step, door, lever, collect, reward | `quest_callbacks/execute.rs:1612,1868`, `quest_callbacks.rs:1397,2253`, `quest_callbacks/rewards.rs:105`, `quest_callbacks/soul_war_reward.rs:256`, `quest_timer_cycle.rs:59`, `quest_stage_events.rs:63`, `falcon_chests.rs:197`, `viola_book.rs:184` | once per Character, reward is an item | C4 | nobody |
| Boss rooms, Soul War, Primal, Rotten Blood, Drome, arena, Soulpit, raids | `boss_rewards.rs:143,214`, `boss_reward_settlement.rs:533`, `primal_callbacks.rs:556-828`, `rotten_blood_callbacks/advanced/*.rs`, `soul_war_callbacks/*.rs`, `tibiadrome.rs:214,458,961`, `arena_match.rs:646,697,758`, `soulpit.rs:162,291`, `raid_live.rs:290-705` | shared state of an occurrence | stay; per fight, not per hit. The per-step parts already run behind the step: `soul_war_cloak_blood/step.rs:57-70` and `spite_step/creature.rs` only queue, and `rotten_blood_callbacks/advanced/footprints.rs` drains `native_move_events` in a background unit or after the step | `raid_*` lane M, else nobody |
| Outfit, mount, prey, bestiary, wheel, task board, daily reward, titles, VIP, exiva | `mount_taming.rs:1031`, `composed_admission/wheel_gift.rs:119`, `daily_reward.rs:455`, `cyclopedia_character.rs:139-308`, `cyclopedia_tracker.rs:237,361`, `character_info.rs:134-338`, `quest_log_source.rs:142,219`, `vip.rs:101`, `exiva_settings.rs:75`, spells learned at a level `automatic_spell_progression.rs:120` | rare, or a list opened by the player | stay. Nobody but the one who clicked waits, if the pass runs outside the runtime lock | nobody |
| NPC talk with a trade, travel or promotion | `npc_command/*.rs` | money or an item for something | stay (1.3) | nobody |

The table is by action, with examples. A file that it does not name belongs to one of its groups or to what is left out; the search named 301 files of `GT`, some of them for a commit in memory only.
Three rows are in fights and happen many times per second: step, shot and spell. They come first, then equip and pickup.

## 9. Open points

For the owner, all have a proposal and none blocks A0 to A2: 60 s until disconnect in a hold; which loot counts as rare; what the message says.

For the review:

1. The final text of every guard after all migrations. It needs a migrated database and is read before each kind gets its key set (2.2). Until then the kind is a run of one.
2. The list of random actions (1.3) and the writers not traced (1.4): premium, auction, prey, forge, party, guild. By default they are commit-first, so an unread one is slow, not wrong.
3. Instances (boss rooms, arena) have their own list. A handoff between channel and instance follows 3.5 and may therefore take one commit longer.
4. Memory: about 1 KB per entry [E]; at 200 players and 1.5 actions per second for 10 s about 3 MB per channel.
5. Whether C1 alone is worth its cost (8.2, last paragraph).
6. Nothing here is measured. The number of runs is simulated, the read passes are counted in code. The ledger of the capacity session waits for its first run with PostgreSQL.

## 10. Answers to the reviews

### 10.0 Second review

"Fixed" means: changed in this document. No finding was rejected.

| Point | Answer | Where |
|---|---|---|
| **F1** kill counters cannot be batched as written | Fixed by the simple choice: they are not in the batch. Grouped receipts are an open finding for later | 1.2, 8.2, 8.3 (3) |
| **F2** the timed guard keyed by `transaction_id` checks nothing | Fixed. Lifted only for a transaction with a batch row | 6.2, 8.3 (1) |
| **F3** protective charges cannot be merged | Fixed: never merged. How two hits on one item fit into one save is open | 2.2, 8.3 (2) |
| **F4** which session ends are in order | Fixed. Deferred trigger with three accepted reasons; it records first and refuses from C1 on. `admin_socket.rs:1613` was test code and is removed from the list | 8.1 A2.4, 1.4 |
| **F5** every container on the path is a key | Fixed. The consequence for the number of runs is stated | 2.2, 8.3 (4) |
| **F6** freeze | Fixed: all or nothing, busy at once, deadline, death first, sweeps per tile, party members not delayed | 2.4 |
| **F7** decay, field expiry and item timers in C1 | Fixed: exempt if they read no waiting value | 2.4 |
| B2, I6, I8 "partly" | B2 by F2, I6 by 8.2 (table and rule 5), I8 by F4 | |
| A1 writer list | Done as an inventory; what it did not trace is named | 8.1 A1.7, A1.9 |
| Capacity: member lock only from 4b on | Taken over | 2.3, 8 |
| Capacity: does a batch need level 0 | No. It compares stored values under level 6 | 2.3 |
| Capacity: the character queue is now the first part of stage T | Taken over; nothing here assumes it | 8 |
| Capacity: no measured times yet | Stated as a condition | 8.2, 8.3 (5) |

### 10.0a First review

Where revision 3 changed an answer again, 10.0 counts.

"Fixed" means: changed in this document. No finding was rejected.

| Point | Answer | Where |
|---|---|---|
| **B1** savepoints change `xmin` | Fixed. No savepoints at all; each run is an own transaction, so these guards need no change | 2.2, test 4a, 10.1 |
| **B2** one action per physical transaction | Fixed. Container sort stays a run of one. The timed guard gets a new version keyed by logical transaction, as a condition for C2; DUR-03 §15 is amended. The other `UNIQUE(created_xact_id)` tables (guild `M/0132:60,97`, staff `M/4135:199,222`) and `(loss_id, created_xact_id)` (`M/3645:291`) belong to commit-first actions | 2.2, 6.2, 8 |
| **B3** a loop line switches older proofs off | Fixed without touching the guard: an item occurs once per run, so the line belongs to the only action on it. Matching the item's `last_transaction_id` was considered; it would replace a widely used guard and is not needed. Test 4 removes the receipt in a later run too | 2.2, test 4 |
| **B4** new entries between saving and the action | Fixed. Everything the action's SQL can read is frozen, not only the named item; the action ends if the save dropped something it touches | 2.4, test 5a |
| **I1** connection generation after a short reconnect | Fixed. Session, lease and scope are compared, not the connection | 2.3, test 6 |
| **I2** old backend still committing | Fixed. Read with `FOR UPDATE`; 0 rows means read again; the run stays frozen | 2.3, test 5 |
| **I3** dropping an entry can create value | Fixed. All effects of an action are one entry, and all later entries of a touched character go too | 2.1, 3.4, test 9 |
| **I4** equip and pickup read the level | Fixed. Equip is not exempt; pickup and level-bound items are not while a level change waits | 2.4 |
| **I5** key needs the equipment row | Fixed. Own key | 2.2 |
| **I6** XP accepts only revision + 1 | Fixed. XP from kills: one receipt per run and character with a list of rewards, one migration in C1. XP proven by another check keeps its own receipt and step | 2.2, 8 |
| **I7** ADR-0009 §11, DUR-03 §40, FND-03 | Fixed. Text for all three | 6.2, 6.3, 6.4 |
| **I8** missed session enders | Fixed. Added; the check moves into the database, so it sees bound parameters | 1.4, 3.6, test 14 |
| **I9** house rent waits with locks held | Fixed. Record, commit, ask and wait, finish | 3.6, test 11 |
| A0: check again after the guards; order of kill rewards | Fixed | 8 |
| A1: all equipment writers | **Partly.** Writers of the equipment row and slots are listed (direct statements, not dynamic SQL). The copy also depends on the worn item, level and PvP state; the inputs are named, their writers are to be listed before A1 | 8, test 14 |
| Hold must stop commit-first actions | Fixed | 3.2 |
| One by one may be slow | Changed to halves; measured in test 9 | 3.4 |
| Final guard bodies; random actions; premium, auction, prey, forge, party, guild | **Not settled.** Each has a safe default until it is read | 9 |
| Ban and revocation cut at once | Taken over as decided | 3.6, test 11 |
| Branch and SHA of the capacity design | Added | top |

**Found while answering:** a save needs 18 to 93 runs with 200 active players in one channel, unless item actions of one character rarely collide (2.2). Without a faster way to send a run, or more write
connections, C3 does not reach its goal there. C1 does not depend on it. C2 does if it is released together with C3 (section 8).

### 10.1 Guards that use `xmin`

Found by search in `M` at `b64cc301` [R; which ones are the current version is not checked]: 0023:122, 0031:114, 0072:137, 0179:103-105, 0223:24, 0745:137, 0999:88, 1003:96, 1300:563,762, 1315:71, 1357:496,537,610,
1423:646,648,962,964, 2858:42, 3436:12, 3643:77, 3651:295, 3661:289, 3673:521, 3689:267, 3692:994, 3694:148, 3703:19, 3804:43, 4101:57,106, 4119:98-277, 4227:75-114, 4255:24, 5204:196.
All keep working, because a run has no savepoint. A kind that relies on one of them needs its key before it may share a run.
# Oteryn Game: play in memory, one save per channel

Status: **design, revision 3, review clean at `7fed4b58` with three conditions, taken over in 8.1. A0 to A2 are allocated as one train after T10; C1 to C4 are not allocated.** Date: 2026-12-22.
Revision 1 is `8f9d5af5419f24934e45eb902882debce955bd47`, revision 2 is `fb07ca60339381a80238870adc006e1a1f77a35a`; section 10 answers
each point of their reviews. **What an implementer needs for A0, A1 and A2 is in 8.1, for C1 in 8.2.** C2 to C4 are an outline with open findings (8.3).
Code read at `b64cc301c250634d44492bf682377bf4d3fe6888` (PR #4135). It does not change any contract until
the amendments in section 6 are accepted. It covers parts A (play does not wait for the database) and
C (saving in batches). Part B (locks, connections, simultaneous logins) belongs to the capacity design;
its section numbers are cited as "cap". It is
`docs/architecture/reviews/OTERYN_GAME_PARALLEL_DURABILITY_DESIGN_2026-12-22.md` at
`04b6c8bf75e1be03b54f7f35f19f7aa911cf88f9` on branch `claude/happy-davinci-ijz3wy-capgame`; it is not on staging.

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
   channel**; about every 5 s the list is written in order, in a few transactions one after the other.
3. An action on a shared row first has the waiting list saved, then commits itself, and answers after that commit.
4. When the oldest unsaved action is 10 s old, the channel stops play until the database answers.
5. Because everything unsaved in a channel is saved in order and lost in order, a crash moves the whole
   channel back to one moment. No item can be on both sides of that moment.

For comparison, Canary and Crystal load the character at login, play without the database, and save each
player separately; their sample configuration has an interval of one hour. A crash there puts players back
to *different* moments, which is how items get duplicated or lost between them. [R]

### 0.1 What waits today

| Action | Database work before the answer | |
|---|---|---|
| Step | no commit, but **at least 8 read passes on the write connection** (PvP lock 1, speed 2 or 3, equipment 3, special movement 2), one more for a step through a field, that one while the runtime is held. The session check takes the admission lock (17 tables, `EXCLUSIVE`, for the whole database) **at least twice per step** | counted in code by the capacity session at `05079be9`, not measured |
| Melee swing | weapon facts when due; the bounty talisman is read per attacking session in every drain, before the runtime lock: 2 read passes per attacker, one attacker after the other, with the spell states held | [R] `GT/attack/drain.rs` |
| Ranged shot with ammunition | commit per shot, awaited while the runtime and the spell states are borrowed mutably, so the channel's runtime is held for the whole commit | [R] `drain.rs:808`, `attack/ranged/commit.rs:3-80` |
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
| Kill counters: bestiary, bosstiary, charm points, task and quest progress | **commit as today**, one transaction per kill, not in the batch | each kill has its own receipt with its own revision step (`M/0019`); batching them is a later choice (8.3) |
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

The reply of a commit-first action comes after its commit, as today. What is new is only that the waiting
list of the channel is saved before it (section 2.4).

### 1.4 Writers outside the channel

| Writer | What it changes for an online character | Rule |
|---|---|---|
| Store item delivery, mail to a recipient, market expiry and match (60 s worker), house rent letters | inbox rows, account bank balance | shared; nothing to do. The owner gets a notice so that the display is refreshed |
| Store XP boost, blessings, charm expansion, cosmetics; refund and revocation of these | character rows, **today without asking whether the character is online** [I] | notified: the writer raises an `external_revision` on the character in its own transaction and sends a notice. The owner reads the rows again. A missed notice is caught by the next batch, which reads the revision of every character it writes. A difference does not refuse the batch, because the batch never writes these rows; it only makes the owner read them again. A copy is therefore at most about 5 s old in normal play and 10 s at worst, so a revoked XP boost may count that much longer. Where it matters (death, purchase) the row is read in the transaction |
| Prey wildcards | account row | shared |
| Store character customisation | waits for logout already (`service_decision.rs`, `StoreServiceWait::InSession`) [I] | unchanged |
| Bank transfer to an offline or online recipient | account bank balance | shared |
| Guild staff removal | guild rows | notified |
| Staff confiscation and compensation | refused while online [I] | unchanged. "Online" ends only after the last save (3.5) |
| Staff outfit correction | goes through the live channel already [I] | unchanged |
| Staff kick, ban, character rescue; bazaar transfer; activity handoff; arena end; house transfer; **house rent and eviction; bed sleep; offline world administration** | **ends the session** by SQL (`session_state = 3`) or by a disconnect row. Found by search [R]: `DU/activity_handoff/entry.rs:545`, `DU/arena_match/terminal.rs:61`, `DU/house_transfer.rs:293`, `M/0149:250`, `M/3673:949`, `M/4331:37,111`, `M/4332:36,150` (older house rent versions replaced). The ordinary release is `DU/fresh_admission/offline_terminal.rs:36` | must first ask the owner to save and release (3.6). Added after the review: `DU/core_modules.rs:755-770`, `DU/fresh_admission/retired_holder_release.rs`, and by search `DU/house_scope_handoff.rs:1227` |
| Staff views and tools that read owned rows, bazaar valuation | reads | show the last save, up to 10 s old, and say so. If the reader **decides** from it (bazaar valuation), it needs the save request of 3.6 as well |
| Ground decay, field expiry, timed item expiry, imbuement clock, server-save sweep of the ground, world reset | item and ground rows | these run inside the node today [R for the owner sweep, `GT/source_item_cycle.rs`]. They become entries in the channel list. Until one is converted it runs as a commit-first action, so the list is saved first |

**Not traced, to be closed before the stage that needs it:** whether every second login goes through `DU/core_modules.rs:755-770`, and account closure
(both before A2; the trigger of 3.6 shows what is missed); the premium evidence caller, auction settlement,
the prey reset caller, forge, party and guild commits in detail, and boss reward expiry (before C3; until then they are commit-first by default); and a full
check of triggers that write owned rows from outside writers. The item tables alone have over 100 trigger
statements in the migrations. [R, counted, old replaced ones included]

## 2. The batch

### 2.1 The list (journal)

One list per channel, or per instance, held by the runtime owner. An entry carries: its number in the list,
the command and session that caused it, its transaction and event ids, the ids of new items, the characters,
items, containers and tiles it touches, and what to write. It also carries **the values as they were right after this action**
(XP, HP, stack size, revision), because a save may end at any entry and must then write the values of that moment, not of now.
**All effects of one action are one entry**: a scroll and the XP it gives, an item and the quest state it changes, a kill with the
XP of all its members (its counters and loot commit apart, 8.2). They are saved together or not at all. New ids are made in the node. For transaction ids that is already so in many actions
(`operator_files::uuid_v7`) [R]; some let SQL make them (for example `GT/equipment_combat_charges.rs:149`) [R] and have to
change when they are converted. **Looted items get their
id in SQL** (`DU/item_mint.rs:850`) [R]. In stage C3 the node must make it when the monster dies, otherwise an item that is not saved has no name.
How the other mints do it is to be listed before C3.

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
| XP, skills, HP, conditions, position | one statement per table for all characters of the batch, with the end value and the expected old revision |
| Ammunition, runes, potions, food, charges | all uses of **one stack** in the batch become one consumption with one transaction id, the total, and the list of commands it covers; one statement for all stacks |
| Moves, equip, loot, floor, quest items | one transaction record for **each** action, as DUR-03 asks, many actions per statement, in **runs** (below) |

A stack's group of uses ends when any other entry touches the same stack, so order is kept.

**Runs.** The list is cut into pieces that follow each other without a gap. Each piece is **its own PostgreSQL transaction with its own
number** (2.3). A run ends before an entry that would touch something this run has touched already. So inside one run every item, stack, container and
row occurs once, and the run can be written with one statement per table. The state after each run is a prefix of the list, so a crash
between two runs is as harmless as one between two batches.

Revision 1 wanted savepoints and "waves" that sorted independent entries together. Both were wrong. A row written inside a savepoint carries
another `xmin` than the transaction, and several proofs compare it. And a wave takes entries out of order, so a state between
two waves is not a prefix: half of an agreed swap over the floor could be saved. **A batch transaction uses no savepoint and calls no SQL function
with an `EXCEPTION` block around its writes**, which would open a hidden one; a test checks this.

**When a run ends.** The existing checks ask "is there a proof in this physical transaction?". They stay exactly as strict as
today only if a second action cannot lend its proof. Therefore each kind of action has a written set of **keys**, and an equal key ends the run:

| Check in the database | Key |
|---|---|
| Item change, mint, container entry, ground place (`M/0011`, `M/0128:540-568`: any loop line of this item in this transaction switches the older proofs off) | the item |
| One change of the equipment row per action (`M/3769:116-127`) | the character's equipment row |
| Contents, order, capacity and **owner** of a container; the order on a tile (`M/0034:11-20`) | **every container on the path up to the root**, because the owner and the depth are found by walking up (`M/0227:271-278`); the tile or corpse |
| A proof through the character root or a character row (`M/0179:95-108`, `M/0009:50-135`) | the character root |
| Quest rewards and callbacks proven by `xmin` (`M/0999:88`, `1003:96`, `1300:555-566`, `3804:43`, `4255:24`), world tally (`M/4101:57,106`) | the character's quest state; the world tally is shared, so commit first |
| **One per transaction for everybody:** container sort (`M/0299:18`, `UNIQUE(created_xact_id)`), timed and charge writes (`M/0058:99-105`) | the whole run, until 8.3 (1) is solved |

**A kind of action without a written key set is a run of one.** That is today's transaction with today's guards. So a kind nobody has
read is slow, not unsafe. The remaining risk is a key set that is written wrongly; for that, test 4 removes each receipt in a run that contains a second action.
A kind gets a key set only after the final body of its guards was read in a **migrated database**, because later migrations replaced many of them.
All guards that use `xmin` are listed in 10.1.

**How values and uses go into a run.** In C1 this is fixed by 8.2. XP **from kills**: the rewards of one character in the run become one receipt with the list of all rewards it covers and one
step of the character revision, because `M/0009` accepts only revision + 1 with one receipt per revision. Each reward keeps its own unique
occurrence id in a new child table, so it cannot be paid twice. A level-up closes the group. XP that another check proves by its own receipt is **never merged**: a quest
hand-in, for example, needs a receipt with exactly its occurrence id and amount (`M/1300:555-566`). It keeps its own receipt and revision step, has the character root as a key, and so
ends the run if the character already has XP in it. HP, conditions and position: the value after the run's last entry
of that character. Stack uses: the total within this run. **Protective charges of worn items are not merged**: each belongs
to one swing and one victim and must fall by exactly 1 (`M/3333:20-45`).

**How many runs.** Simulated, not measured: 200 players, 0.3 item actions and 1.2 stack uses per second each, 5 s, about 1,500 entries.

| Keys | All 200 equally active | 60 of 200 do everything |
|---|---|---|
| the whole character is one key | 52 runs | 93 |
| two item actions of one character always collide, uses do not | 18 | 33 |
| they collide in 3 of 10 cases | 10 | 17 |

Which row is true depends on the key sets; with the character root as a key for many kinds it can be the first. With some 25 statements per run and today's 3 to 5 ms per statement,
18 runs need 1.4 to 2.3 s of every 5 s on one connection, and 52 or more do not fit into 5 s [E]. **That is too
much for one shared write connection.** So C3 needs one of these first, decided by measurement: a run sent in **one round trip** (one SQL function that takes
the run as arrays, which leaves mainly the commit and the row work), or the several write connections of cap 5. C1 has no item actions and needs
one or two runs per batch.

### 2.3 The transaction

A save is a row of runs; each is one transaction:

1. Channel row first: `UPDATE ... SET batch_seq = n WHERE generation = g AND batch_seq = n - 1`. One new table with one row per channel.
   The statement raises an error in SQL when it changes no row, so that an abandoned backend also stops. If the
   global order of cap 5.3 puts it elsewhere, it goes there, but always **before any `COMMIT` can be sent**.
2. Locks in the order of cap 5.3, all characters of the run sorted.
3. Checks: current node registration (`prove_current_incarnation`), channel generation, and for each character that its **session, lease and scope
   generation** are those of the entries and the session is not ended.
4. The entries. Outbox rows in the same transaction; nothing is sent out before the commit.
5. Number-ordered feeds last, with the feed lock of cap 5.7.

**A short reconnect** raises only the connection generation; session, lease and scope stay. Today's check compares it too
(`DU/character_progression.rs:522-545`) and would refuse entries made before the reconnect. The run therefore does not compare it. The new connection takes
over the same memory. Receipts keep the generation under which the command came. The command itself was checked against the current connection when it was applied.

**A revoked session that is not ended can still be saved** (`security_revoked` with state 1 or 2). It accepts no new input. This is what 3.6 needs.

Runs of one channel never overlap. **Unknown result:** the text, ids and times of the run stay as they were sent. On a new connection the channel row is read
with `FOR UPDATE`. The old backend holds that row from step 1 until its end, so this read waits for a commit that is still under way instead of
seeing the old value. `n` means committed. `n - 1` means send the same run again. If that send fails because it changed 0 rows, read again; a number that is neither means the right to write is lost
(3.3). While it is unknown nothing newer of this channel is written.

**Size.** A run may also end earlier than the keys demand, because every prefix of the list is a correct state. It is
ended so that one transaction takes at most about 100 ms [E], and the rest follows at once. Other work may use the connection between two runs. This matters while
there is one write connection: a long batch would block logins.

**Connection.** The batch uses the shared write connection, with the gate taken shared and its characters named
(cap 5.2), and from cap 4b on the member lock. It **needs no place in the character queue (level 0)**: its values were copied before, and under the
root lock (level 6) it compares the stored values with those it started from. Channels take turns, with their 5 s shifted against each other.

### 2.4 Commit-first actions and actions not converted yet

1. Check in memory and **freeze everything the action may read or change**: each character it involves with all of its owned rows, its whole container tree,
   and every tile or corpse it touches. From here until step 4 no action of anybody changes these; others see "busy" or wait.
   Only HP, conditions, cooldowns and position go on, unless the action reads them. XP for a frozen character waits until step 4.
2. Save the list up to here, as normal runs, and wait for the result. An empty list needs nothing. **If an entry that touched something frozen was dropped (3.4), the
   action ends here** with "try again".
3. Run the action in its own transaction, with its own locks and gate mode: alone while it is not converted (cap 5.2),
   shared afterwards.
4. After the commit, update memory, lift the freeze, answer. A refusal only lifts the freeze.

**Rules of the freeze.**

- **All or nothing, never waited for.** Everything is frozen in one step under the runtime lock. If one part is frozen already, nothing is frozen and the action
  answers "busy" at once; the client may try again. So two actions never wait for each other, and there is no deadlock.
- **It ends by itself.** It has the deadline of its action (the command deadline that exists today). When it passes before step 3 has started, the freeze is
  lifted and the action answers "try again". With an unknown result it stays until the result is known.
- **Death goes first.** If a frozen character is killed, the death is put down at once and takes no more damage or input. An action that has not started step 3
  ends; one that has is finished first. Then the death commits. A freeze can never save a character.
- **Others are not delayed.** A kill shared by a party gives XP to all other members at once. The part of the frozen member waits as its own entry with the same death,
  and enters the list when the freeze is lifted.
- **Sweeps work tile by tile.** Decay, field expiry and the server-save sweep leave a frozen tile out and come back to it. They never freeze a whole channel.

Reserving only the item that the player named is not enough. An NPC payment looks at **all** coins of the backpack in the database
(`DU/item_fee_burn.rs:1012-1026`) [R] and may burn a stack that, in memory, was dropped meanwhile and lies in another player's bag. A converted action may freeze less: it
gets exact item ids and revisions from memory, and its SQL refuses anything else.

New entries of others between 2 and 3 cannot touch what is frozen. If the node dies between 2 and 3, the list is
saved and the action did not happen. That is a correct state.

**Why not in one transaction.** The batch takes `ROW EXCLUSIVE` and then characters, places and items. An unconverted action then asks for
the `EXCLUSIVE` table lock, or for an account that comes earlier in the order. Both are forbidden in cap 5.3 because they can deadlock.
When both sides are converted they may be joined, if all locks of both are taken at the start. This is an optimisation, not needed for safety.

**Cost.** One more commit for each such action, if something is waiting. It is also what makes each stage usable alone: an action that is
not converted runs today's SQL after the save, and memory reads the rows it changed again.

**Exempt actions.** Saving first is the rule. A short written list names exceptions, and a test fails if an exempt action reads a waiting
value. In C1 the list waits only with XP, skills, HP, conditions and position, which cannot pass to another character. Exempt there are: potion, rune,
ammunition, floor and loot moves, moves within the own backpack, **kill counters and loot of a kill**, and **decay, field expiry and item timers that read
no waiting value**. **Not exempt is everything that decides from these values:**

- equip and swap: they read the stored level and vocation (`DU/character_equipment.rs:1172-1184`) [R];
- pickup and loot into the backpack **while a level change of that character waits**: the capacity comes from the stored level (`DU/item_loop_move.rs:12-14`) [R];
- potions, runes and food with a level or magic level requirement, **while such a change waits**;
- a scroll or item that gives XP, a reward for kills, a death.

Because a level-up starts an early save anyway (section 4), "while it waits" is short. For a kill in C1 this means: the loot is committed as today, the XP a few seconds later.
A crash between them loses XP, not items, and the loot cannot be made twice because it is bound to that death. From C2 on, no item action is exempt.

## 3. Failure rules

### 3.1 What bounds the 10 s

Measured is the age of the **oldest action that was shown to a player and is not known to be committed**,
including a batch on its way or with an unknown result. The clock is the node's monotonic clock.

| Age | What happens |
|---|---|
| about 5 s | normal save |
| 7 s | **brake**: actions with items are no longer applied at once, they wait for the save like commit-first actions. Alarm; no new sessions in this channel. Moving and fighting go on |
| 10 s | **hold** |

The brake is for a database that works but is too slow for the number of actions. Without it such a load would stop the whole channel
although nothing is broken. The brake lets fewer actions in until the list is short again. If it is on often, the channel has too many players
for the present speed; the number of players per channel is then lowered, never the limit.


A crash loses at most this age, so at most 10 s of play. Commit-first actions are never lost.
The commit setting of PostgreSQL stays synchronous. Restoring an old backup is a different case and stays under
DUR-02 section 7.

### 3.2 Hold: an outage longer than 10 s

The channel stands still. This is how the loss stays at 10 s although the outage lasts minutes: during the hold
nothing happens that could be lost. A commit-first action is stopped as well: one that has not started its own transaction ends with "try again"; one
with an unknown result is settled first, before the hold is lifted.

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

A temporary error (deadlock, serialisation, lost connection) repeats the same run with the same number.
A refusal that will repeat:

1. The failed run is repeated as two halves, the earlier first, and so on, until a run of one entry fails. That names it. This costs about ten extra transactions for a
   run of 500 [E]; test 9 measures it with a full list. The clock of 3.1 goes on meanwhile.
2. Dropped are this entry and **every later entry of every character it touched**, and every later entry that shares an item, stack, container, tile, corpse or value
   with a dropped one, and so on until nothing is added. Earlier entries stay valid.
3. Everything else is committed. One bad row never stops a channel.
4. All characters touched by a dropped entry are disconnected and loaded from the database; touched tiles are read
   again. **A session never continues after a rollback**, also not within the 60 s grace: the client has seen more than
   the server has, and the receipts are missing.
5. An alarm with the entry, never silent. It is always a bug of ours, because memory allowed it. Three in ten minutes
   (proposal) close the channel for new sessions.

Point 2 is wide on purpose. Revision 1 kept XP and other values of the character although the item that paid for them was dropped; that can make value. With
the wide rule a dropped scroll takes its XP, and a dropped quest item its quest state and points, with it, and nobody has to find out which later action needed
the new level. For the touched characters it is like a crash, at most 10 s. After it the database is the list **without a closed group**, no longer
a pure prefix. This happens only here.

### 3.5 Logout, channel change, planned restart

- **Logout and channel change:** the character takes no more actions, an early save runs, and the session is released
  in a commit-first action after it (2.4). The character is "offline" for everybody
  only from that commit. The new channel then loads from the database. A switch never carries memory across.
- **Planned restart:** stop new sessions, hold every channel, save every list completely, release the sessions, then stop.
  Today's shutdown has 10 s in total and 3 s for positions (`node/serve.rs:131-133`) [R]. The save needs its own budget
  before that one starts (proposal: 60 s). If the database does not answer in it, the restart is **cancelled and reported**,
  not forced; an operator can force it and then loses up to 10 s.

### 3.6 Others who end a session

A kick, a ban, a second login or a bazaar sale must not take saved-looking things away from the player or from others who
dealt with them. A player could also use it on purpose: die, log in elsewhere, be alive again. So there are two cases:

- **The owner of the channel is alive:** the request goes to it ("save and release this session"). It does 3.5 and confirms
  by the release in the database. The requester waits up to 10 s. No answer: the request fails and can be repeated.
- **The owner is dead or replaced:** its registration is replaced first, then the session ends. This loses up to 10 s, as in 3.3.

**A ban or a security revocation cuts the connection at once** (coordinator, 2026-12-22). It does not wait for the save. In one transaction it is
recorded, blocks the next login and marks the session `security_revoked`; the node then takes no further input from it and closes the connection. Only
saving and releasing the character may take up to 10 s more. The entries made before the cut are saved, also for the sake of others who dealt with that
player. Such writers exist already: `node/admin_socket.rs:1230`, `admin_socket/gpo_3.rs:518`, `node/world_admission.rs:159`,
`DU/platform_streams/security_revocation.rs:213` [R]. They only mark; the release follows from the owner.

**Requests made inside SQL.** House rent ends sessions in a function that holds the property locks (`M/4332:36,150`) [R]. Waiting for the owner there can
deadlock, because the owner's save may need the same rows. So it becomes three steps: record the eviction as due and commit; ask the owners and wait, with no
lock held; a second transaction checks that the sessions are released and finishes the eviction. If one is not released in time, the eviction stays due and
the worker comes back. The other SQL enders of 1.4 (`M/0149:250`, `M/3673:949`, `M/4331:37,111`) follow the same pattern.

**Two more enders.** `DU/core_modules.rs:755-770` ends the predecessor session when a newer scope owner authorises a stale one; the new state is a bound parameter, so a text
search for `session_state = 3` does not find it [R]. If the predecessor's owner is still alive, it must be asked first.
`DU/fresh_admission/retired_holder_release.rs` releases sessions only of holders proven to be ended, under a sealed world reset [R]: that is the
second case above and stays.

**The database enforces it.** From A2 a trigger on the session table records every end of a session that has no reason of 8.1 (A2.4) behind it. From C1 it refuses.
It sees bound parameters and SQL functions alike, which a source check cannot.

No code may end a session of a living owner by SQL alone. If it happens anyway (before C1), the run's session check refuses the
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
| trade it to a player | both see the trade window as usual; after both accept, the list is saved, then the trade is committed. Seen as a short "saving" |
| sell it, put it on the market, mail it, put it in the depot or a house, forge it | the same: the list is saved, the action is committed, then the answer |
| the database is not answering | the action waits, then ends with "try again"; the item stays where it was |

So a thing that left the channel, or that became money, can never belong to a moment that is rolled back.

## 5. Why nothing is duplicated

1. An owned item can only be used by the one channel that owns it, and only through memory under one lock.
2. Its unsaved history is in one ordered list. What is in the database is a prefix of that list, also between two runs; the one exception (3.4) removes an action
   together with everything that depends on it.
3. Every way out of the channel (trade, market, mail, depot, house, logout, channel change) commits only after everything
   before it is saved. So nothing outside can depend on something that may still be lost.
4. Shared rows are never decided from memory. While such an action runs, everything of the channel that its SQL could read is saved and frozen.
5. Each run is checked by the same database guards as a single action today, because no two entries in it share a key.
6. A run number is used once, a transaction id is used once, and a replaced owner cannot write.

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
> a prefix of that order. The order may be committed in several consecutive PostgreSQL transactions. Only a mutation that the durable owner refuses permanently may be left out,
> together with every later mutation of each Character it touched and every later mutation that depends on one left out; every session touched is then ended and reloaded;
> (b) the age of the oldest applied mutation without a known commit never exceeds 10 seconds while simulation advances. At this
> limit the scope stops simulation until the commit is known;
> (c) an unplanned loss of the owning process or its authority may lose only a suffix of that order, for the scope as a whole;
> after it no session of the scope resumes without a reload from durable state;
> (d) a mutation that is not channel-batched and depends on, or touches, state of the scope commits in the same transaction as
> the outstanding prefix or after it. An exemption is named by the owning contract and limited to outstanding values that cannot leave their Character;
> (e) logout, scope change and planned shutdown commit the outstanding order completely before authority is released;
> (f) each logical transaction keeps its own identity, receipt, audit and outbox evidence, evidence is published only after the commit, and
> no proof of one logical transaction may satisfy a guard for another in the same physical transaction;
> (g) all effects of one command, including progression paid for by an item, are committed together or not at all.
>
> Never channel-batched: player trade, market, mail, Store, bank, NPC purchase and sale, houses, depot and stash, bazaar, forge,
> imbuing, NPC dice and any other operation in which value is paid for a random result. A class that no accepted contract
> declares channel-batched is not. Section 6 applies to all of these without change. Disaster RPO remains separate.

### 6.2 DUR-03

**§3.1, add:** "Loot, conjured or rewarded items created by a channel-batched MINT are runtime-only until the commit of their batch.
Their ItemInstanceId is allocated when the MINT is applied and is not reused if the batch is lost."

**§4, add after the list:** "For a channel-batched transaction (DUR-02 §6.1) `T` counts as committed with its batch. Properties 1-11 hold
for every durable state that DUR-02 §6.1(a) allows. Several uses of one stack may form one BURN `T` that lists every covered command."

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

**§15, amendment TIMED-RT-1b, replace** "A physical transaction carries at most one timed write (`DUR03-RL-01-TIMED`)" **by:** "A *logical* transaction carries at most
one timed write (`DUR03-RL-01-TIMED`). A physical transaction may carry several only for channel-batched mutations, at most one per item." This needs a new version of the
guard of `M/0058`. It keeps today's refusal for every physical transaction **without** a row in the table of batch transactions (8.3, 1). Comparing `transaction_id` instead
would check nothing, because that column is unique already (`M/0054:71`). It is a condition for C2.

**§40, add:** "For a channel-batched mutation the reply to the player is a *runtime result*, not `success acknowledged` in the sense of this section. The
implication holds from the commit of its batch. A receipt, an audit record, an outbox event and any answer to another service are given only after that commit."


### 6.3 ADR-0009 §11

The list of critical durable operations names inventory and equipment changes, pickup, drop and loot, one-time rewards, durable death consequences and item transformations.
They stay on the list. **Add after it:** "An operation that DUR-02 §6.1 declares channel-batched is atomic, idempotent and recoverable in this sense from the commit of its batch.
Before that it may be lost, but only as part of one common suffix of its Channel or Instance and never beyond 10 seconds of simulation. No crash may leave an
item present in two locations or in none."

### 6.4 FND-03

FND-03 has no state in which a scope keeps its authority but does not simulate. `Degraded` (§16.8) lets local simulation go on, `Checkpointing` (§16.10) is a planned
cut. **Add §16.8.1 `Held`:** "The scope keeps its current ownership generation, but an owning contract forbids simulation until a durable commit is known. No
simulation input is executed and no timer advances; commands that were already reserved get one terminal result (§15.2), new ones are rejected with backpressure (§15.1).
Control, fencing, chat without durable effect and the pending commit are served. New admissions are refused. It ends with the known commit, with
`Fenced`, or with planned shutdown." §12.4 stays: no database work in the mutation lane.

The generation fences are not changed.

## 7. Tests

With a real PostgreSQL, two characters and two processes where a process dies. A *kill* ends the node without shutdown code.
After each kill: load everything, then check that each item id has exactly one place, that the total amount per item type and gold equals one
prefix of the list, and that all characters and the ground are at the same prefix.

| # | Test |
|---|---|
| 1 | **Kill between any two steps.** Points: after memory applied, before the reply, after the reply, after the list is cut, after the transaction starts, after the locks, after each statement, before the commit, after the commit before the node knows, **between two runs of one save**, after memory is marked saved. XP, HP and stacks are those of the last saved entry, not newer. Run for each action kind |
| 2 | **Exchange over the floor.** A drops, B picks up, B drops something else, A picks it up; kill at every point of 1; also with an early save caused by B alone |
| 3 | Same, B then sells, trades, mails, stores in the depot, puts in a house, logs out, changes channel. Each time with a kill before and after that commit |
| 4 | Mint, pick up, move twice, stack, consume, all in one save: accepted, as several runs. Then for **each** kind with a key set: a run with this action and a second one with other keys, the receipt or proof line of one removed, once at the first and once at the last place, also in a **later** run for an item that moved in an earlier one: refused each time |
| 4a | Two entries with an equal key never share a run; a kind without a key set is alone; a run transaction contains no savepoint and no hidden one (all rows of the run have the `xmin` of its transaction) |
| 4b | 200 characters each use a charged item in the same second: all in one run after the new guard, two writes of one item refused |
| 5 | Run with unknown result, while a commit-first action waits and a new action is applied. Outcomes: committed; not committed; **old backend still committing when the node asks**; second send changes 0 rows |
| 5a | NPC payment while the payer's coins are dropped and picked up by somebody else at every point of 2.4; the save before it drops an entry of the payer: no payment |
| 6 | The same batch sent twice; the same command sent again before and after the save, and after a reconnect; **entries made before a short reconnect are saved after it** |
| 6a | A slow database (each statement delayed) with many item actions: the brake comes on, the channel does not reach the hold, nothing is lost |
| 7 | Database stops for 3, 9, 12 and 90 s: no simulation after 10 s, nobody dies in the hold, timers continue, players disconnected after the limit, everything saved afterwards; a kill during the hold loses at most 10 s |
| 8 | A second node takes over while entries are unsaved: the old one writes nothing more, answers nothing more |
| 9 | One bad entry at the start, middle and end of a batch: exactly the closed group of 3.4 is missing, among it a scroll with its XP and a quest item with its state; the others are saved, touched sessions are reloaded; time measured with a full list |
| 10 | Store blessing, XP boost, refund during unsaved play and at the moment of a death: one consistent result in both orders |
| 11 | Kick, ban, second login, bazaar sale and house transfer with unsaved entries: nothing lost with a living owner. After a ban no input of that player is accepted from the moment of its commit, and the connection closes without waiting for the save. House rent with the owner saving at the same time: no deadlock |
| 12 | Planned restart with full lists; planned restart with a dead database is refused |
| 13 | Random sequences of all actions by several characters with kills at random points, compared with a simple model |
| 14 | Source check: each table has a class; nobody outside the list writes an owned table; every writer of an input of the copy of A1 updates or drops it. Database check (trigger of 3.6), run with the whole test suite: no session of a living owner is ended without its release, also with bound parameters and inside SQL functions |

## 8. Stages

Each stage is usable alone and reviewed alone. "Cap" gives the place relative to the capacity stages.

| Stage | Content | What the player notices | Cap | Contract change | Way back |
|---|---|---|---|---|---|
| **A0** | No runtime or spell-state guard held over a database wait (ranged shot first; casts to be checked). Kill rewards no longer delay the reply of a spell or rune | others no longer wait for one player's shot; faster spell reply | independent, now | none | revert |
| **A1** | Copy in memory of worn equipment, speed, weapon and talisman, loaded at login, updated after each commit with its revision. Step and swing read no database | steps and swings without database wait | independent; if the character queue (cap T) exists, the copy uses its order | none | switch back to the read |
| **A2** | `external_revision`, the notice, the save-and-release request (3.6). Without the list it only refreshes and releases | nothing | after A1 | none | revert; the column stays |
| **C1** | List, batch, `batch_seq`, hold, final save, table classes. Content: XP from ordinary kills, skills, HP, conditions, position (8.2) | nothing directly; fewer writes per kill and second | **after cap 4** (gate, lock order); the member lock from 4b on | 6.1 | switch: every entry is saved at once |
| **C2** | Ammunition, runes, potions, food, charges | shots, runes and potions answer at once | after C1 | 6.2 | same switch, per kind |
| **C3** | Moves, equip, loot, floor, corpses, decay | looting and moving at once | after C2 and **before cap 6 converts the item modules**, so that they are converted once | 6.2 | same switch, per kind |
| **C4** | Quest state and rewards, remaining timers | | after C3; cap 6 for the rest | none | same switch |

The switch makes the action commit-first again. It works in a running version, because a commit-first action saves the list. A version
without the list may only start after a planned restart with everything saved. **No version older than A2 may run next to a node with C1 or
later**, because it ends sessions without asking.

**What A0 has to keep.** After the guards were released and the commit is back, the shot is checked again: shooter alive, same session, target alive and in reach, the shooter's trade
and freeze state. If the ammunition is paid and the target is gone or dead, the shot counts as fired and does no damage; nothing is given back. The same rule is written for a spell with a
reagent and for a rune. Two shots of one shooter never overlap. Kill rewards leave the reply, but keep their order of deaths and the logout handshake of `GT/kill_reward.rs:1-14`:
a logout still waits until the rewards of that player are settled. The capacity session confirmed that a cast also waits for a connection while the guards are held
(`GT/native_combat_cast.rs`, about line 3164) [counted in code].

**What A1 has to cover.** Step: PvP lock, speed, movement equipment, special movement, field effect. Swing: weapon and talisman. Acceptance: after warm-up a step, a refused step and a swing
make **zero** passes on the write connection, measured with `observe_passes` (on `-capgame`, not on staging). The rules are in 8.1.

New migrations: A2 one (with the session trigger), C1 two (channel and batch rows; XP receipt with a list of kill rewards), C2 two (receipt with a command list; timed guard that knows batch transactions), C3 one or none (the run
function, if chosen). Container sort needs none: it stays a run of one. Numbers come from the coordinator.

**Go or stop after each stage.** Before C1, C2 and C3 the statement time and statements per action are taken from the capacity stage 0 ledger
and compared with the estimates of 2.2. C1 ends with 200 characters hunting in one channel: batch time, the longest time that logins waited for a
batch, age of the oldest entry.

**C2 and C3 probably have to be released together.** With C2 alone every move or loot saves the waiting ammunition first: at 60 moves per second up to 60
small extra commits per second in one channel [E]. C2 may be built and reviewed first, but is switched on alone only if a measurement shows that it helps.
C3 is not allocated until the runs of 2.2 were counted on recorded play and one of its two ways to write a run fast enough was measured.

### 8.1 A0, A1 and A2 as they are to be built

**A0.** As above: guards are released before a database wait, the shot or cast is checked again afterwards, kill rewards leave the reply. Approved in the second review.

**A1: the copy of what a step and a swing need**

1. **Content.** One value per character in the runtime owner: worn items with definition, tier, charges, remaining time and imbuements; quiver content; weapon proficiency;
   talisman and quest-track values; discovery speed; PvP state (skull, blocks, forfeited protection). Level, skills, base speed and haste are in the owner already and are not copied.
2. **Not in the copy: the character revision.** A step reads it only to hand the same number to the fence check of the same transaction (`DU/character_equipment.rs:400-412`) [R]. It proves nothing.
3. **The fence.** Today each step checks session and scope generation in the database. With the copy nobody checks them per step. In its place each channel makes **one read per
   second for all its characters**: the channel's ownership generation, and per character session state, equipment revision, PvP revision and, from A2, `external_revision`.
   A replaced owner stops the channel; an ended session is closed; a different revision drops that copy. So a missed update lasts at most about 1 s, and a replaced node
   simulates at most about 1 s longer than today. It still cannot write anything, because every write checks the fence itself. It is one statement on a **read
   connection**, never on the shared write connection, and it never waits behind a login or a save. The age counts from the **start of the last read that succeeded**, so a slow read
   counts like a failed one: at 10 s the channel holds as in 3.2.
4. **One way in.** `owner_copy.after_commit(character, change)` is called after **every** commit that names the character, and also after a write whose **outcome is unknown**; that one always drops. The default change is *drop*: the next step or swing reads
   everything once, in one pass. A writer may instead give the new values with their revisions; the owner takes them only if the revision is the next one, otherwise it drops.
5. **Two commits out of order.** A read notes the copy's drop counter before it starts. If the counter moved while it ran, its result is not used and it reads again. So an old
   read never overwrites a newer change.
6. **While a copy is missing** a step waits for the read, outside the runtime lock, as every step does today.
7. **Who has to call it.** The complete list with lines is the inventory of 2026-12-22 (`5dd530a9`). In groups:

| Input | Writers | First version |
|---|---|---|
| Worn item | own commands (equip, use, craft, imbue, forge, coin exchange, NPC, quest) | drop |
| | **not the owner's command:** timed item clock (`GT/timed_item_clock.rs:564,675`), imbuement clock (`GT/imbuement_clock.rs:994`), expiry workers, **charges of the defender on an attacker's hit** (`GT/equipment_combat_charges.rs:168`), death losses, corpse and ground workers | the first two and the charges give their new values, because they are frequent; the rest drop |
| Quiver content | shot, conjure, moves, container sort | the shot gives the new count; the rest drop |
| PvP state | an attack writes **both** players (`DU/pvp_live.rs:452,473`); a death writes the **killers**, who may be in another channel by then (`DU/pvp_death_consequences.rs:69,195`); expiry worker | drop for each character named; another channel sees it by the read of rule 3 |
| Talisman, quest tracks, proficiency, discovery speed | task board, quest writers, reward claims, proficiency, discovery | drop |
| Services on an online character | none may write these inputs: they need the session to have ended | rule 3 as a net |

8. **Tests.** After warm-up a step, a refused step and a swing make **zero** passes on the write connection (`observe_passes`). For each row of the table: change it through its real writer while the
   player moves; the next step or swing uses the new value. A commit between the start and the end of a read. A write with an unknown outcome. A read of rule 3 that hangs. A replaced node stops within the time of rule 3. Test 14 finds a writer that does not call rule 4.
9. **The rest of a plain step**, traced by reading at `7da341fe` (nothing was run). A step on a channel with native gameplay and a bundle map takes about 11 or 12 passes before the reply:

   | Read | When | With A1 |
   |---|---|---|
   | PvP state of the character | every step | in the copy |
   | Gameplay fence, twice for speed and once for the Cyclopedia | every step | replaced by rule 3 |
   | Cyclopedia row for the speed bonus, twice | position maps into the bundle | **added to the copy**; its only writer found is `character_cyclopedia/storage.rs:177` |
   | Session, worn items, session again | every step | in the copy |
   | World policy: fence, session, runtime guard, policy row | bundle map | session from rule 3; guard and policy belong to the channel owner, not to the character |
   | Field pass | decided per world, not per tile; it can be returned unused | must be decided per tile **before** the checkout |
   | Cask, step-in effect, quest, portal and door phases | already decided in memory per tile | unchanged, they stay reads |

   Fields on the ground stay a read in this train: that memory knows "no field here" is not proven, because the list of all field writers does not exist. Rule 8 therefore claims zero passes only for a step in a world whose field pass is not needed, and counts exactly one field pass otherwise. Not traced: the daily boost on a source map, the quest callbacks and the cake phase. The test with `observe_passes` decides about them; a pass it finds is either added here or named as an exception.

**A2: outside changes and ending a session**

1. `external_revision` on a new row per character, not on the character root, because the root allows only typed successors (`M/0009:45-73`). Writers of notified rows raise it in their own transaction.
2. A notice in the node, and the read of A1 rule 3 as the net.
3. "Save and release this session" as in 3.6. Without the list it only releases.
4. **The trigger** on the session table. An end (`session_state` becomes 3) is in order when, **at commit**, one of these is true:
   - the owner's release of this session is recorded in the same or an earlier transaction. The row names session, lease generation and who released. The ordinary release, channel switch, handoff, arena end and house transfer write it;
   - the session's scope has a **newer assignment generation** than the session, so its owner was replaced;
   - the registration of the owning node has ended or was replaced.

   The check is deferred to the commit, so the order of statements inside a transaction does not matter. Bed sleep (`M/0149:250`) and rent (`M/4332:36,150`) set state 3
   themselves, so they pass only with a release row; until they are changed as in 3.6 the trigger **records** them and does not refuse. It is switched to refuse in C1, with its own review, after the whole test suite left no record.

### 8.2 C1 as it is to be built

**The simple choice.** The batch holds XP of ordinary kills, skill and magic tries, stamina, HP and mana, conditions and position. Everything else commits as today, including kill counters, loot,
quests and death. This keeps all proofs of the counters as they are.

| Table | Per save and character |
|---|---|
| `game_channel_batches` (new): world, channel or instance, ownership generation, `batch_seq`, physical transaction id | one row per channel, updated; first statement |
| `game_character_roots` | one step for XP, then one step for skills, if there are any |
| `game_character_xp_receipts` | one row of the new kind *group*; its amount is the sum of its rewards |
| `game_character_xp_receipt_rewards` (new): reward occurrence (primary key), group receipt, character, amount | one row per rewarded kill |
| `game_party_kill_xp_receipts`, `game_party_kill_xp_members` | one per kill and one per member, as today. The member row points to the reward instead of the receipt, and `game_party_kill_xp_complete` (`M/0141:102-117`) compares with it |
| `game_character_progression_state` | level, XP, revision |
| `game_character_build_receipts`, `game_character_build_state` | one receipt with the values before and after |
| condition snapshot, position | the last value |

Rules:

1. **One save is one transaction.** Inside C1 no two entries need different runs, because the values of a character are grouped. The section on runs (2.2) starts to matter with C2.
2. **A cut.** Under the runtime lock the list is closed and the current values of all changed characters are copied. The transaction is built from that copy, outside the lock. Entries after the cut belong to the next save.
3. **A kill is one entry for all its members.** It is kept or dropped for all of them (3.4).
4. **Revision.** Counters and other commits move the character revision between two saves, so memory does not predict it. The save locks the root, takes the stored revision and adds one per step. What it does compare is the
   **XP total and the skill values it started from** with the stored ones, as `DU/character_build/transaction.rs` does today for skills. A difference is a refusal (3.4).
5. **A reward is paid once.** Under the root lock the save checks the occurrence in both places, single receipts and reward rows. The same check is added to the single path. So a kill counted before a switch of version is not paid again after it.
6. **Kills that are not ordinary stay whole and commit first**, with today's transaction after a save of the list: every kill where the XP transaction also records something else or another proof needs it in the same
   transaction. Known: boss room victory (`GT/party_kill_settlement.rs:600-625`), Rotten Blood (`DU/quest_state/rotten_blood.rs:310-335`), Soul War and Primal hazard (`M/0709:42-65`, `M/0708:88`). The kind is decided before the XP is given.
   **An unknown kind counts as not ordinary.**
7. **Level-up** starts an early save. Until then the actions of 2.4 that read the level are not exempt.
8. **Counters and loot of an ordinary kill** commit as today, without a save before them, and need not wait for the XP. The counter's receipt copies the stored level and XP (`DU/bestiary_progress.rs:335-337`); these are the values of that
   moment in the database and are right as such. A crash can leave the counter without the XP of the same kill, never the other way of getting something twice.
9. **Death is a commit-first action:** freeze, save the list, then today's death transaction. It therefore reads the true XP and skills. Section 4 describes the same from the player's side.
10. **The skill worker** (each second) and the position save (each 300 s) end; the batch does both.

**What C1 gives, and what it does not.** After A0 nobody waits for XP or skill commits any more, so C1 changes no waiting time by itself. It removes one transaction per rewarded member and kill and one per training player and second,
and builds what C2 and C3 stand on. The counter and loot transactions stay. Before C1 is allocated the ledger has to show the share of these two in the write time. If it is small, C1 is built together with C2 and C3 or not at all.

### 8.3 C2 to C4: outline and open findings

Not to be implemented from this document. Each needs its own section first, table by table like 8.2.

1. **Timed guard (C2).** The refusal of a second timed write in one physical transaction may be lifted only if that transaction has its row in `game_channel_batches`, each write is a line of that batch, and the items differ. Runtime code that is not the batch cannot insert such a row.
2. **Protective charges (C2)** stay one write per swing and victim. Two hits on the same item in one save therefore need two runs, or a proof that covers several swings. Open.
3. **Kill counters.** To batch them, a grouped receipt per character and race with the list of deaths is needed, and one root step for all, against `M/0019:44-60`, `M/0623` and `M/0009`. Not needed for C1.
4. **Keys (C3)** contain every container on the path. With that, two moves inside one backpack always collide, so the first row of the table in 2.2 (52 to 93 runs) is the likely one. C3 depends on a run in one round trip or on more write connections.
5. **Measurement.** There are no measured statement times yet; all go or stop decisions wait for them.

## 9. Open points

For the owner, all have a proposal and none blocks A0 to A2: 60 s until disconnect in a hold; which loot counts as rare; what the message says.

For the review:

1. The final text of every guard after all migrations. It needs a migrated database and is read before each kind gets its key set (2.2). Until then the kind is a run of one.
2. The list of random actions (1.3) and the writers not traced (1.4): premium, auction, prey, forge, party, guild. By default they are commit-first, so an unread one is slow, not wrong.
3. Instances (boss rooms, arena) have their own list. A handoff between channel and instance follows 3.5 and may therefore take one commit longer.
4. Memory: about 1 KB per entry [E]; at 200 players and 1.5 actions per second for 10 s about 3 MB per channel.
5. Whether C1 alone is worth its cost (8.2, last paragraph).
6. Nothing here is measured. The number of runs is simulated, the read passes are counted in code. The ledger of the capacity session waits for its first run with PostgreSQL.

## 10. Answers to the reviews

### 10.0 Second review

"Fixed" means: changed in this document. No finding was rejected.

| Point | Answer | Where |
|---|---|---|
| **F1** kill counters cannot be batched as written | Fixed by the simple choice: they are not in the batch. Grouped receipts are an open finding for later | 1.2, 8.2, 8.3 (3) |
| **F2** the timed guard keyed by `transaction_id` checks nothing | Fixed. Lifted only for a transaction with a batch row | 6.2, 8.3 (1) |
| **F3** protective charges cannot be merged | Fixed: never merged. How two hits on one item fit into one save is open | 2.2, 8.3 (2) |
| **F4** which session ends are in order | Fixed. Deferred trigger with three accepted reasons; it records first and refuses from C1 on. `admin_socket.rs:1613` was test code and is removed from the list | 8.1 A2.4, 1.4 |
| **F5** every container on the path is a key | Fixed. The consequence for the number of runs is stated | 2.2, 8.3 (4) |
| **F6** freeze | Fixed: all or nothing, busy at once, deadline, death first, sweeps per tile, party members not delayed | 2.4 |
| **F7** decay, field expiry and item timers in C1 | Fixed: exempt if they read no waiting value | 2.4 |
| B2, I6, I8 "partly" | B2 by F2, I6 by 8.2 (table and rule 5), I8 by F4 | |
| A1 writer list | Done as an inventory; what it did not trace is named | 8.1 A1.7, A1.9 |
| Capacity: member lock only from 4b on | Taken over | 2.3, 8 |
| Capacity: does a batch need level 0 | No. It compares stored values under level 6 | 2.3 |
| Capacity: the character queue is now the first part of stage T | Taken over; nothing here assumes it | 8 |
| Capacity: no measured times yet | Stated as a condition | 8.2, 8.3 (5) |

### 10.0a First review

Where revision 3 changed an answer again, 10.0 counts.

"Fixed" means: changed in this document. No finding was rejected.

| Point | Answer | Where |
|---|---|---|
| **B1** savepoints change `xmin` | Fixed. No savepoints at all; each run is an own transaction, so these guards need no change | 2.2, test 4a, 10.1 |
| **B2** one action per physical transaction | Fixed. Container sort stays a run of one. The timed guard gets a new version keyed by logical transaction, as a condition for C2; DUR-03 §15 is amended. The other `UNIQUE(created_xact_id)` tables (guild `M/0132:60,97`, staff `M/4135:199,222`) and `(loss_id, created_xact_id)` (`M/3645:291`) belong to commit-first actions | 2.2, 6.2, 8 |
| **B3** a loop line switches older proofs off | Fixed without touching the guard: an item occurs once per run, so the line belongs to the only action on it. Matching the item's `last_transaction_id` was considered; it would replace a widely used guard and is not needed. Test 4 removes the receipt in a later run too | 2.2, test 4 |
| **B4** new entries between saving and the action | Fixed. Everything the action's SQL can read is frozen, not only the named item; the action ends if the save dropped something it touches | 2.4, test 5a |
| **I1** connection generation after a short reconnect | Fixed. Session, lease and scope are compared, not the connection | 2.3, test 6 |
| **I2** old backend still committing | Fixed. Read with `FOR UPDATE`; 0 rows means read again; the run stays frozen | 2.3, test 5 |
| **I3** dropping an entry can create value | Fixed. All effects of an action are one entry, and all later entries of a touched character go too | 2.1, 3.4, test 9 |
| **I4** equip and pickup read the level | Fixed. Equip is not exempt; pickup and level-bound items are not while a level change waits | 2.4 |
| **I5** key needs the equipment row | Fixed. Own key | 2.2 |
| **I6** XP accepts only revision + 1 | Fixed. XP from kills: one receipt per run and character with a list of rewards, one migration in C1. XP proven by another check keeps its own receipt and step | 2.2, 8 |
| **I7** ADR-0009 §11, DUR-03 §40, FND-03 | Fixed. Text for all three | 6.2, 6.3, 6.4 |
| **I8** missed session enders | Fixed. Added; the check moves into the database, so it sees bound parameters | 1.4, 3.6, test 14 |
| **I9** house rent waits with locks held | Fixed. Record, commit, ask and wait, finish | 3.6, test 11 |
| A0: check again after the guards; order of kill rewards | Fixed | 8 |
| A1: all equipment writers | **Partly.** Writers of the equipment row and slots are listed (direct statements, not dynamic SQL). The copy also depends on the worn item, level and PvP state; the inputs are named, their writers are to be listed before A1 | 8, test 14 |
| Hold must stop commit-first actions | Fixed | 3.2 |
| One by one may be slow | Changed to halves; measured in test 9 | 3.4 |
| Final guard bodies; random actions; premium, auction, prey, forge, party, guild | **Not settled.** Each has a safe default until it is read | 9 |
| Ban and revocation cut at once | Taken over as decided | 3.6, test 11 |
| Branch and SHA of the capacity design | Added | top |

**Found while answering:** a save needs 18 to 93 runs with 200 active players in one channel, unless item actions of one character rarely collide (2.2). Without a faster way to send a run, or more write
connections, C3 does not reach its goal there. C1 does not depend on it. C2 does if it is released together with C3 (section 8).

### 10.1 Guards that use `xmin`

Found by search in `M` at `b64cc301` [R; which ones are the current version is not checked]: 0023:122, 0031:114, 0072:137, 0179:103-105, 0223:24, 0745:137, 0999:88, 1003:96, 1300:563,762, 1315:71, 1357:496,537,610,
1423:646,648,962,964, 2858:42, 3436:12, 3643:77, 3651:295, 3661:289, 3673:521, 3689:267, 3692:994, 3694:148, 3703:19, 3804:43, 4101:57,106, 4119:98-277, 4227:75-114, 4255:24, 5204:196.
All keep working, because a run has no savepoint. A kind that relies on one of them needs its key before it may share a run.

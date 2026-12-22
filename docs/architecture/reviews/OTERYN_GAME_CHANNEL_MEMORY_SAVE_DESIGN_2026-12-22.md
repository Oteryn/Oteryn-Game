# Oteryn Game: play in memory, one save per channel

Status: **design, revision 2, pending second review. No code is allocated.** Date: 2026-12-22.
Revision 1 is `8f9d5af5419f24934e45eb902882debce955bd47`; section 10 answers each point of its review.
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
| Staff kick, ban, character rescue; bazaar transfer; activity handoff; arena end; house transfer; **house rent and eviction; bed sleep; offline world administration** | **ends the session** by SQL (`session_state = 3`) or by a disconnect row. Found by search [R]: `node/admin_socket.rs:1613`, `DU/activity_handoff/entry.rs:545`, `DU/arena_match/terminal.rs:61`, `DU/house_transfer.rs:293`, `M/0149:250`, `M/3673:949`, `M/4331:37,111`, `M/4332:36,150` (older house rent versions replaced). The ordinary release is `DU/fresh_admission/offline_terminal.rs:36` | must first ask the owner to save and release (3.6). Added after the review: `DU/core_modules.rs:755-770`, `DU/fresh_admission/retired_holder_release.rs`, and by search `DU/house_scope_handoff.rs:1227` |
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
**All effects of one action are one entry**: a scroll and the XP it gives, an item and the quest state it changes, a kill with its
XP, charm and task points. They are saved together or not at all. New ids are made in the node. For transaction ids that is already so in many actions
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
| XP, skills, HP, conditions, counters, position | one statement per table for all characters of the batch, with the end value and the expected old revision |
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
| Contents, order and capacity of a container; the order on a tile (`M/0034:11-20`) | the direct container; the tile or corpse |
| A proof through the character root or a character row (`M/0179:95-108`, `M/0009:50-135`) | the character root |
| Quest rewards and callbacks proven by `xmin` (`M/0999:88`, `1003:96`, `1300:555-566`, `3804:43`, `4255:24`), world tally (`M/4101:57,106`) | the character's quest state; the world tally is shared, so commit first |
| **One per transaction for everybody:** container sort (`M/0299:18`, `UNIQUE(created_xact_id)`), timed and charge writes (`M/0058:99-105`) | the whole run |

**A kind of action without a written key set is a run of one.** That is today's transaction with today's guards. So a kind nobody has
read is slow, not unsafe. The remaining risk is a key set that is written wrongly; for that, test 4 removes each receipt in a run that contains a second action.
A kind gets a key set only after the final body of its guards was read in a **migrated database**, because later migrations replaced many of them.
All guards that use `xmin` are listed in 10.1.

**How values and uses go into a run.** XP **from kills**: the rewards of one character in the run become one receipt with the list of all rewards it covers and one
step of the character revision, because `M/0009` accepts only revision + 1 with one receipt per revision. Each reward keeps its own unique
occurrence id in a new child table, so it cannot be paid twice. A level-up closes the group. XP that another check proves by its own receipt is **never merged**: a quest
hand-in, for example, needs a receipt with exactly its occurrence id and amount (`M/1300:555-566`). It keeps its own receipt and revision step, has the character root as a key, and so
ends the run if the character already has XP in it. HP, conditions and position: the value after the run's last entry
of that character. Stack uses: the total within this run.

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
(cap 5.2), and the member lock. Channels take turns, with their 5 s shifted against each other.

### 2.4 Commit-first actions and actions not converted yet

1. Check in memory and **freeze everything the action may read or change**: each character it involves with all of its owned rows, its whole container tree,
   and every tile or corpse it touches. From here until step 4 no action of anybody changes these; others see "busy" or wait.
   Only HP, conditions, cooldowns and position go on, unless the action reads them. XP for a frozen character, and its death, wait until step 4.
2. Save the list up to here, as normal runs, and wait for the result. An empty list needs nothing. **If an entry that touched something frozen was dropped (3.4), the
   action ends here** with "try again".
3. Run the action in its own transaction, with its own locks and gate mode: alone while it is not converted (cap 5.2),
   shared afterwards.
4. After the commit, update memory, lift the freeze, answer. A refusal only lifts the freeze.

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
value. In C1 the list waits only with XP, skills, counters and position, which cannot pass to another character. Exempt there are: potion, rune,
ammunition, floor and loot moves, and moves within the own backpack. **Not exempt is everything that decides from these values:**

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

**The database enforces it.** From A2 a trigger on the session table records every end of a session that has neither a release by its owner nor a replaced owner
behind it. From C1 it refuses. It sees bound parameters and SQL functions alike, which a source check cannot.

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
guard of `M/0058` that compares `transaction_id` instead of the physical transaction and still requires different items. It is a condition for C2.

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
| **A1** | Copy in memory of worn equipment, speed, weapon and talisman, loaded at login, updated after each commit with its revision. Step and swing read no database | steps and swings without database wait | after the character queue (first part of cap T) | none | switch back to the read |
| **A2** | `external_revision`, the notice, the save-and-release request (3.6). Without the list it only refreshes and releases | nothing | after A1 | none | revert; the column stays |
| **C1** | List, batch, `batch_seq`, hold, final save, table classes. Content: XP, skills, counters, position | hunting without database waits for XP | **after cap 4** (gate, lock order) | 6.1 | switch: every entry is saved at once |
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
make **zero** passes on the write connection, measured with `observe_passes` (on `-capgame`, not on staging). The copy depends on more than the equipment row:

| Input of the copy | Changed by | How the copy notices |
|---|---|---|
| Which item is worn | writers of the equipment row and slots (list below) | equipment revision |
| The worn item itself: definition, charges, remaining time, imbuements, forge tier | expiry (changes the definition of a held item in place), charge use, imbuing, forge, repair, ammunition | the item's `state_revision`, the revision of its timed row, and of its imbuement row |
| Level, vocation, skills, speed values | progression, death, promotion | character revision and the owner in memory |
| PvP state, special movement | combat, conditions | owner in memory; which of these rows have a writer outside is to be read before A1 |

A1 alone is safe only if every writer of these inputs tells the owner after its commit; the owner then takes over the returned revisions or drops the copy and reads again. The writers of the other
three rows are to be listed before A1. For the equipment row and slots they are, by search [R], in `DU/`: `character_atelier/custody.rs`, `character_equipment.rs`, `consume_transform.rs`, `consume_transform/cake.rs`, `dawnport_departure.rs`,
`item_fee_burn/atelier.rs`, `item_loop_move/floor_transform/expiry.rs`, `item_timed_state.rs`, `item_use.rs`, `npc_trade/shop_options.rs`, `player_death_items.rs`,
`quest_state/native_kills/outfit.rs`, `quest_world_callback.rs`, `spell_item_temporal.rs`, `spell_item_transaction.rs`, `starter_grant.rs`, `starter_grant/newhaven.rs`;
and SQL functions in `M/0095`, `M/0621` and `M/4153` (which version is current is to be checked). One function applies a change to the copy,
and test 14 fails for a writer of an input that does not call it. Until a writer returns its new revisions, the copy of that character is dropped after its commit and read again.

New migrations: A2 one (with the session trigger), C1 two (channel row; XP receipt with a list of kill rewards), C2 two (receipt with a command list; timed guard by logical transaction), C3 one or none (the run
function, if chosen). Container sort needs none: it stays a run of one. Numbers come from the coordinator.

**Go or stop after each stage.** Before C1, C2 and C3 the statement time and statements per action are taken from the capacity stage 0 ledger
and compared with the estimates of 2.2. C1 ends with 200 characters hunting in one channel: batch time, the longest time that logins waited for a
batch, age of the oldest entry.

**C2 and C3 probably have to be released together.** With C2 alone every move or loot saves the waiting ammunition first: at 60 moves per second up to 60
small extra commits per second in one channel [E]. C2 may be built and reviewed first, but is switched on alone only if a measurement shows that it helps.
C3 is not allocated until the runs of 2.2 were counted on recorded play and one of its two ways to write a run fast enough was measured.

## 9. Open points

For the owner, all have a proposal and none blocks A0 to A2: 60 s until disconnect in a hold; which loot counts as rare; what the message says.

For the review:

1. The final text of every guard after all migrations. It needs a migrated database and is read before each kind gets its key set (2.2). Until then the kind is a run of one.
2. The list of random actions (1.3) and the writers not traced (1.4): premium, auction, prey, forge, party, guild. By default they are commit-first, so an unread one is slow, not wrong.
3. Instances (boss rooms, arena) have their own list. A handoff between channel and instance follows 3.5 and may therefore take one commit longer.
4. Memory: about 1 KB per entry [E]; at 200 players and 1.5 actions per second for 10 s about 3 MB per channel.
5. Nothing here is measured. The number of runs is simulated, the read passes are counted in code. The ledger of the capacity session waits for its first run with PostgreSQL.

## 10. Answers to the first review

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

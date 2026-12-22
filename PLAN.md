# Store unit kind SERVICE on the Game side: plan

Planning branch, never merged. No code was written or run for this plan; it comes from reading only.

- Game base: `71a9c4837d9a928f6a7b3ea96577fe73ce065d04`.
- Contract: Oteryn-Platform `8dc4d874afaf8d76611c5d4969f07c46ca97804c`, `docs/contracts/OTERYN_V2_STORE_SERVICE_KIND_AMENDMENT_2026-12-22.md` ("contract" below). Its header still says `PROPOSED — AWAITING OTERYN-GAME AGREEMENT`; Platform should update it when the agreement is recorded.

Path prefixes used below:

| Prefix | Path |
|---|---|
| `DISP/` | `crates/gameplay/dispatch/src/gameplay_transport/` |
| `DUR/` | `crates/gameplay/durability/src/durability/` |
| `NAS/` | `crates/gameplay/native-admission-source/src/` |
| `MIG/` | `apps/game-server/migrations/`; a bare number such as `MIG/3880` is the file with that prefix |

## 0. Result

Today each service commits its effect, its receipt and its outbox row in one transaction, so that part of the contract is already met for a success. Four things are missing:

1. **A stored refusal.** The receipt table accepts only `COMMITTED` (`MIG/0345_store_delivery_receipts.sql:21`, `DUR/store/storage.rs:510-558`). A business refusal today is an error to the player and nothing in the database.
2. **A decision without a player.** Every service effect needs a live gameplay fence. Only cosmetics (`DUR/store/cosmetic_tokens.rs:366-477`) and Prey v2 (`DUR/prey/store_v2.rs:14-110`) can be decided by a worker.
3. **`REVOKE_UNCLAIMED`** and a common lock with DELIVER.
4. **Restore handling.** A reopened SERVICE delivery is ignored today, and that would block the whole restore (section 3.3).

Proposed shape: one function `decide_store_service` in durability, called by the player's session, the node worker and the restore tool. It writes one immutable decision row per operation and copies the Prey v2 design. Six decisions I took are in section 6; three open questions are in section 7.

### Your list, checked

| Your place | Verdict |
|---|---|
| `rulesets/economy/store/platform-catalogue.json`, 34 units | Confirmed. All 34 are `COSMETIC` now (304 offers, 267 COSMETIC and 37 ITEM units). The file is generated: change `tools/content-schema/store-authoring/build_runtime_catalogue.py:357` (also `:395`) and its test `:140`. |
| `DISP/store/catalogue.rs:149-152` | Confirmed, and stricter than a filter: at `:152` one unknown kind makes the **whole catalogue** `None`. Also `:180`, which requires COSMETIC for character services. |
| `DISP/store/services.rs` `platform_unit` | Confirmed at `:126-136`. |
| `DISP/store/receipt_outbox.rs:347`, `:373` | Confirmed. `:225` (premium) and `:257` (`_ => None` for every REVOKE) matter too. |
| `DISP/store/character_services.rs` `fulfil` | Confirmed: `:193` requires COSMETIC, `:218` turns a refusal into `OfferUnavailable` with nothing stored. |
| `NAS/store.rs:627`, `:673` | Confirmed. `:627` must **not** gain SERVICE: a restore conflict is never the answer for a service. `:673` and `:704` must. |
| Stored `REJECTED`, sessionless path | Missing today, as you said. |
| `REVOKE_UNCLAIMED`, same lock | Missing. There is also no common lock to share (section 2.3). |
| 409 on intent read | Confirmed. `NAS/store.rs:404-410` accepts 409 only for purchase and publish, so a 409 on read becomes `InvalidResponse`. |
| Notice, accepted, read | The restore tool already has this order (section 3.3). |
| Prey guard | Missing. `sales_selected` exists (`NAS/store_prey_v2.rs:562-564`) but only the v2 path reads it (`DISP/store/prey_v2.rs:72-74`). |

### What the list missed

1. `NAS/store_wire.rs:82`: the closed set of unit kinds.
2. `NAS/store_wire.rs:287-289`: every non-DELIVER intent must be `ITEM`, so a SERVICE revoke cannot be decoded.
3. `NAS/store_wire.rs:207-217` and `:233-239`: three new DELIVER members, four `STORE_SERVICE_*` codes, and `STORE_LINE_REVOKED` for DELIVER.
4. `NAS/store.rs:599-616`: the receipt encoder knows only `COMMITTED`.
5. `DISP/store.rs:186-197`: `platform_unit_kind`, where an unknown revision falls back to `ITEM`.
6. `DISP/store/prey_retry.rs:275`: the permanent slot requires COSMETIC.
7. `rulesets/economy/store/platform-predecessors.json` (used at `DISP/store.rs:172`, `:230-251`): the current catalogue must be added before the change, or retained COSMETIC orders no longer resolve.
8. **Exact migration check at start.** A build whose migration count differs from the database refuses it (`DUR/schema.rs:105-107`). This decides how scenario 14 can work (section 4).
9. **Character deletion and world transfer** look at pending reservations (`DUR/character_services.rs:322-334`, `DUR/character_services/world_transfer.rs:13-30`). They must treat a stored refusal as finished. XP boosts, wildcards and store blessings are not in those lists.
10. The player protocol has no answer for "refused after payment, coins returned" (`crates/protocol-oteryn/src/store/purchase.rs:16-24`).
11. Purchases left without an answer: at login only name and sex change are recovered (`DISP/store/character_services.rs:54-81`), and Prey when the Store opens (`DISP/store/prey_retry.rs:8`). Hirelings, XP, wildcards and blessings wait for the player to retry.
12. Qualification settings list `["ITEM","COSMETIC"]`: `tools/qualification/game_platform/prepare.py:165`, `test_store_browse.py:57`, `tools/qualification/node_boot/compose.override.yml:14`.

## 1. Offer groups

In every row the effect, receipt and outbox row are already in one transaction today, but only with a live gameplay fence, only as a success, and only after an `ACCEPTED` purchase answer was stored.

| Group | Applied today by | Refusals to store | What has to move |
|---|---|---|---|
| **Blessings** (8) | `grant_store_blessing`, `DUR/store/blessing_delivery.rs:102-183`. The copy is inserted by trigger `game_store_blessing_delivery_proven`, `MIG/3053_character_store_blessing_copies.sql:38-73` | `TARGET_INELIGIBLE`. Never `ALREADY_OWNED` | Seven of the eight have only the plain purchase journal (`DISP/store.rs:1186`); Twist of Fate has a checkout (`blessing_delivery.rs:42`). The trigger must also accept a SERVICE decision. Blessings are read from the database at death, so an online character is safe |
| **Hireling unlocks** (13), **sex change** `25437`, **rename** `25438` | `apply_store_hireling_service`, `DUR/store/hireling_delivery.rs:16-75`, then `apply_effect`, `DUR/store/hireling_reservation.rs:218-286` | Unlock: `ALREADY_OWNED`. Rename and sex change: `TARGET_INELIGIBLE` when the hireling is gone, sold or active | `apply_effect` returns `AuthorityRejected` for a missing or active hireling (`:264-278`); split that from real authority errors. The chosen name and hireling are already in the reservation. `25440` stays ITEM on its current path |
| **XP boosts** (5) | `apply_store_service`, `DUR/store/services.rs:313-345`, then `settle_service` `:371-433` and `DUR/store_hunting_xp.rs:36` | `ALREADY_OWNED` when a Store or daily boost is active, `LIMIT_REACHED` after five on one day | The check exists at reservation only (`store_hunting_xp.rs:10-34`); repeat it at the decision. Active state is read from the database |
| **Wildcards** (5, 20) | The same function, then `credit` `services.rs:606-640` | `LIMIT_REACHED` for the whole pack | Cap check at reservation (`:526`) must be repeated under the balance lock, without counting this order's own reservation. Prey v2 already does this (`DUR/prey/store_v2.rs:170-189`) |
| **Prey slot**, and list expansion where listed | `deliver_prey_store`, `DISP/prey.rs:303-325`, then `decide_prey`, `DUR/prey/command.rs:317-1127`, receipt at `:1084-1096` | `ALREADY_OWNED` | The largest change. The proof trigger wants a player Prey receipt from the same transaction (`MIG/3552_permanent_prey_slot_store.sql:44-88`). Add a direct grant like `game_store_prey_grant_slot` (`MIG/3880_store_prey_profile.sql`). The live slot is loaded at admission (`DISP/prey.rs:383-397`), so the session path reloads it after the commit; a grant by the worker shows at next login |
| **Charm expansion** | `grant_charm_expansion`, `DUR/store/charm_expansion.rs:62-130` | `ALREADY_OWNED` | It takes **no operation lock** and inserts the effect with `ON CONFLICT DO NOTHING` (`:116`), so an owned expansion looks like a success. Use the common lock and check the row count. Read from the database (`DUR/charm_state.rs:264`), so online is safe |
| **Name change** | `apply_store_character_service`, `DUR/store/character_services.rs:248-358` | `NAME_UNAVAILABLE`, `TARGET_INELIGIBLE` | The refusal is found at `:317-318` and thrown away. `change()` raises `character_revision`, which a live session also holds, so the worker must not do it while the character is in session (decision D4) |
| **Sex change** | The same function | `TARGET_INELIGIBLE` when it no longer fits (`:323-325`) | As for the name change |

All groups can also be refused with `TARGET_INELIGIBLE` (account closed, character deleted or moved, no purchase record), `ACCOUNT_NOT_FOUND`, `GRANT_UNKNOWN`, `INTENT_INVALID` or `LINE_REVOKED`.

### The common decision transaction

Order, modelled on `DUR/prey/store_v2.rs:28-108`:

1. Recovery fence (`assert_recovery_fence`), then admission relations and the purchase-request lock.
2. Account guard, then character root.
3. The delivery lock `oteryn:store-delivery:<op>`, then the older `oteryn:store-restore-operation:<op>`.
4. If a decision exists: same intent bytes return the stored receipt; other bytes change nothing and raise an alarm.
5. Load Game's purchase record and compare it with the intent.
6. Re-check the group's rules and choose a code. For a success, apply the effect.
7. Close the reservation, whatever the outcome.
8. Insert the decision and the exact receipt bytes, which are also the outbox row. Commit.

A database, lock or commit error rolls everything back and leaves the intent pending. Only a business refusal is stored. Prey v2 locks the character before the account, character commands the account before the character; a deadlock between them ends in a rollback and a retry, and step 3 needs a test for it.

## 2. Schema

Migrations 5204-5209 are reserved. The base ends at `5203`, and I found no `5204` or higher on the main, staging and s2 branches I fetched. Recheck when claiming.

| Number | Content |
|---|---|
| 5204 | Decisions and receipts (2.1), immutability guards, role grants, extension of `game_store_prey_profile_guard` (`MIG/3880`) so an operation id cannot live in two profiles |
| 5205 | Closing reservations after a refusal, revoke or 409 (2.2) |
| 5206 | Proofs for blessings, XP, wildcards, charm expansion and Prey slot |
| 5207 | Proofs for hireling services, name change and sex change |
| 5208, 5209 | Spare, for review repairs |

### 2.1 New tables

`game_store_service_decisions`, one row per operation, never updated:

- `operation_id` (key), `operation_kind` (`DELIVER` or `REVOKE_UNCLAIMED`), `delivery_operation_id` for a revoke;
- `purchase_request_id`, account, character, world, entitlement, offer key, catalogue revision;
- intent bytes (at most 4096) and `binding_digest`;
- `outcome`, `result_code`, `recovery_generation`, `decided_at`, `created_xact_id`;
- `local_only`: true only for the 409 case, where intent bytes, digest and most identity fields are null, the code is `STORE_LINE_REVOKED` and no receipt row may exist.

There is **no foreign key to the character**, because a refusal must be possible for a character that is gone. `store_delivery_receipts` has such a key, which is one reason not to put refusals there.

`game_store_service_receipts`, one row per operation and recovery generation: exact receipt bytes (at most 1024) and `published_in_generation`. This is the outbox for SERVICE, as in Prey v2. A deferred check requires a receipt row for every decision that is not `local_only`, and an effect for every committed DELIVER.

For a success the code also writes the existing `store_delivery_receipts` row, because the current effect proofs join it. It does **not** write `store_receipt_outbox`, or the same receipt would be published by two workers. `write_receipt` (`DUR/store/storage.rs:510-558`) is split for that.

### 2.2 Existing guards to widen

Each guard keeps its current arm for COSMETIC orders and gains one: "a SERVICE decision written by this same transaction".

- `MIG/3053:38-73` blessings; `MIG/3552:44-88` Prey slot; `MIG/0912_charm_expansion_store_purchase.sql:29-55` charm.
- `MIG/4119_store_services.sql:152`, `:209-234` and `MIG/4227_store_services_remainder.sql:82-120` XP and wildcards.
- `MIG/0720_store_hireling_delivery.sql:84-131`, re-declared in `MIG/3596_prey_store_after_character_services.sql:15-27`.
- `MIG/3562_character_service_sex_change.sql:79-103`, `:117-130`, `:174-245` name and sex.
- Release: `game_store_release_restored_reservation`, `MIG/3300_store_restore_reservations.sql:55-81`, covers cosmetics, Prey, charm and hirelings; `MIG/3562:110` adds name and sex changes. It lacks `game_store_service_purchases` (XP, wildcards). `game_prey_purchase_release_guard` `:29-53` must accept a stored refusal.

### 2.3 Locks

Most groups lock `oteryn:store-delivery:<hex>`. Name and sex change lock `oteryn:store-restore-operation:<uuid>` (`DUR/store/character_services.rs:287`), and charm expansion locks nothing. A revoke can only be safe when all groups share one lock, so the decision function always takes both, in the order above.

## 3. Crash, retry, race and restore

### 3.1 Crash and retry

| Failure | Result |
|---|---|
| Crash before the purchase request | Reservation and journal exist, no debit. The same `purchase_request_id` is sent again |
| Purchase answer lost | The intent carries `purchase_request_id`, so the worker decides without the answer |
| Crash before the decision commits | Nothing stored; decided on the next pass |
| Commit uncertain | Read the decision again under the lock; never a new effect |
| Receipt acknowledgement lost | The same bytes are published again |
| Player's session and worker decide together | The lock lets one win; the other returns the stored result |
| Same operation, other intent bytes | Nothing applied, alarm |
| 404, 429, 503, malformed read | Stays pending |

### 3.2 Refund race

The worker reads the revoke, then the DELIVER intent it names. It needs that second read because the DELIVER refusal carries the digest of the DELIVER bytes. Both decisions are written in one transaction with the table from contract §5. If the DELIVER read gives 409, Game stores the local decision and still answers the revoke `COMMITTED`. If it gives anything else, both stay pending.

### 3.3 Restore

The restore tool already does the right thing first: the notice is stored and published until Platform has recorded it (`apps/game-server/src/bin/oteryn-game-ops.rs:731-752`), and only then does reconciliation start (`:760-795`). Nodes are fenced until then (`DUR/character_authority.rs:846-854`). The decision transaction checks the same recovery generation, so an intent read before the restore cannot be applied after it.

**Today a restore with one reopened service would never finish.** `publish_restore_conflict` returns `None` for any kind but ITEM and COSMETIC (`DISP/store/receipt_outbox.rs:347`), the operation stays outstanding, and Platform keeps answering "reconciling". So the tool must decide services itself:

- It passes no authority to `reconcile_operation` (`receipt_outbox.rs:116-118`) and opens one only when Prey v2 is configured (`oteryn-game-ops.rs:762-777`). It must always open one.
- It must handle a reopened `REVOKE_UNCLAIMED` too.
- Sessions left over in the restored database must not count as "in session", or a name change would stay pending and block the restore. All nodes are stopped at that point.
- A decision that survived the restore gets a new receipt for the new generation with the same outcome, as in `reattest_prey_store_v2` (`DUR/prey/store_v2.rs:233-295`).

Refunded deliveries are listed as `REJECTED`, not `REOPENED`, so the filter at `receipt_outbox.rs:114` skips them. A 409 also carries no purchase id. Game therefore starts from its own records: for each accepted service purchase without a decision it reads the intent, using the index on `game_store_accepted_operation(answer)` (`MIG/3300:22-23`). If the restored journal has no answer, the worker first repeats the purchase request and gets the stored answer; it must do so only for purchases already sent.

### 3.4 The 14 scenarios of contract §10

| # | Scenario | Game behaviour | Proof |
|---|---|---|---|
| 1 | One of each group | One decision, effect and receipt | PG case per group, then shared stack |
| 2 | Lost answer, then lost acknowledgement | Decided from the intent; same bytes again | PG with a scripted Platform |
| 3 | Name taken meanwhile | `NAME_UNAVAILABLE`, name hold released | PG |
| 4 | Wildcards over the limit | `LIMIT_REACHED`, balance unchanged | PG |
| 5 | Refund raced with delivery | One lock; exactly one wins | PG with two connections, both orders |
| 6 | Refund after apply | Revoke `REJECTED` / `LINE_ALREADY_CLAIMED` | PG |
| 7 | Restore before a refunded refusal | 409, local decision, nothing published, reservation released | PG restore |
| 8 | Restore before an applied service | Reopened, decided once in the new generation | PG restore, purchase record present and absent |
| 9 | `OPERATION_CONFLICT` | Only when the id already has other Game evidence; nothing applied | PG |
| 10 | SERVICE not enabled | `PURCHASE_DISABLED` releases the reservation; outfits and mounts unchanged | PG, shared stack |
| 11 | Portal checkout | Platform only | Platform test |
| 12 | Second blessing, second unlock | Delivered; `ALREADY_OWNED` | PG |
| 13 | Hireling sold before delivery | `TARGET_INELIGIBLE` | PG |
| 14 | Rollback to a build without SERVICE | Stays pending, decided after the upgrade | Codec test now, build swap on the shared stack; see section 4 |

## 4. What stays off, and older builds

**Off until SERVICE is enabled:** the catalogue keeps the 34 units as `COSMETIC` through steps 1-7, so Game offers no SERVICE unit and Platform creates no SERVICE intent. After step 8 the 34 offers are listed as SERVICE and Platform answers `PURCHASE_DISABLED` until its setting changes. Between those two moments these offers cannot be bought on the test stack.

**Never off:** deciding, refunding and publishing for intents that already exist. Otherwise a rollback of sales would leave paid orders stuck.

**An older build with a SERVICE intent leaves it pending**, as the contract requires:

- The pending list has only kind, id and revision (`NAS/store_wire.rs:201`), so it still decodes.
- The intent read fails on `unit_kind` (`:82`), and `reconcile_operation` returns `None` (`DISP/store/receipt_outbox.rs:223`). Nothing is stored or published.
- The worker's cursor moves on (`:56-59`), so other orders are not blocked.

**Two limits on rollback:**

1. A build without migrations 5204-5207 will not start on a database that has them (`DUR/schema.rs:105-107`). The migrations therefore land first, in their own release with no SERVICE code. That release is the oldest rollback target.
2. A Game **restore** run with an older tool cannot finish while a service is reopened (section 3.3). Restores need a tool that knows SERVICE.

## 5. Steps

Lines are hand-written, estimated, without generated data. Each step is one reviewable change in a risk class. Tests go into the auto-mounted directories.

| # | Step | Code | Tests | Test that proves it |
|---|---|---:|---:|---|
| 1 | Migrations 5204-5207 only; current code keeps working | 650 | 350 | All existing Store PG suites unchanged; new cases: decision immutable, refusal for a missing character, commit without effect fails |
| 2 | Wire: kind, members, codes, REVOKE, receipt encoder, 409 on DELIVER read | 300 | 350 | All `store-service-v1` fixtures byte for byte, invalid ones refused, `store-wire-v1` unchanged |
| 3 | Decision core: locks, replay, REVOKE, local decision, re-attestation, publication; with wildcards as first group | 700 | 600 | Scenarios 4, 5, 6, 9; crash before commit; lock-order case |
| 4 | Blessings, XP, charm expansion, Prey slot | 550 | 500 | Scenarios 1 and 12, and a refusal per group with the reservation released |
| 5 | Hirelings, name change, sex change; deletion and transfer obligations | 550 | 550 | Scenarios 3 and 13; in-session name change stays pending; a refused order no longer blocks deletion |
| 6 | Worker and restore tool: pending SERVICE and REVOKE, unanswered purchases, authority in the tool | 450 | 500 | Scenarios 2, 7, 8; a restore with a reopened service ends in `Acknowledged` |
| 7 | Purchase path: kind filters, session calls the decision, Prey guard, player answer | 500 | 450 | With v2 sales selected, SERVICE Prey offers are not listed and a purchase is refused before any reservation or request; retained orders still finish |
| 8 | Catalogue change: generator, predecessor snapshot, fixtures, qualification settings | 120 | 150 | Generator check clean; exactly 34 units changed; an order under the old revision still resolves |
| 9 | Scenarios 1-14 on the shared test stack with Platform | 0 | 250 | Contract §10 report |

Total: about 3,800 lines of code and 3,700 of tests. Steps 1-3 are in sequence. Steps 4 and 5 can run in parallel after 3; steps 6 and 7 follow them. Step 8 goes in only when Platform's support is merged too.

Prey guard details for step 7: the slot has the same offer key in v1 and v2 and is already replaced in the v2 list (`DISP/store/prey_v2.rs:39-46`), but `store:prey-wildcards-5` and `-20` have other keys and stay in it. The guard is needed in the v2 price list, the player catalogue, and `purchase_retained_or_new` (`DISP/store.rs:910-1269`) before the reservation.

## 6. Decisions taken in this plan

Object to any of these and I will change the plan.

- **D1. No purchase record means refusal, for every service.** Contract §3 allows applying the simple ones from the intent alone. Refusing with `TARGET_INELIGIBLE` keeps one path and always refunds. It can only happen after a restore, because the record is written before the first request.
- **D2. A purchase record that contradicts the intent** gives `STORE_INTENT_INVALID`, which refunds. `STORE_OPERATION_CONFLICT` is kept for an id that already has other Game evidence.
- **D3. An unknown `catalog_revision` stays pending with an alarm.** It usually means an older build. A known revision with a wrong offer or grant gives `STORE_GRANT_UNKNOWN`.
- **D4. Name and sex change of a character in session** are done by the session's own purchase or recovery path. The worker leaves them pending until logout or a retry. A refund request still works meanwhile, as it does not touch the character.
- **D5. An XP boost is checked at delivery for "none active" and "fewer than five today"**, not for the exact step of the price ladder that was paid.
- **D6. Old COSMETIC orders for the 34 offers keep today's path**, including `STORE_OPERATION_CONFLICT` after a restore.

## 7. Open questions

1. **Player answer after a paid refusal.** The protocol has no code for "refused, coins returned" with a reason. I recommend a new capability with a reason field, shown only after Platform accepted the receipt; older clients get `OfferUnavailable`. The alternative is to reuse `OfferUnavailable` for everyone, which saves about 200 lines but does not meet contract §6. Which one?
2. **Refusal while the player is offline.** Contract §6 does not say whether the player must be told at next login. The plan shows it on a purchase retry and in the Store history (Platform's `STORE_REVERSAL`). Is that enough, or is a login message wanted? That would need a "seen" marker in 5204.
3. **Which build is the rollback target for scenario 14?** Because of the exact migration check it must contain 5204-5207. Is "the release of step 1" accepted by Platform and the owner as the proof, or must a build from before the migrations be able to run? The second needs a change to the schema check, which this plan does not include.

## 8. Not checked

- Nothing was compiled or run, and no PostgreSQL case was executed.
- The database role of the restore tool on the new tables. Prey v2 gives `oteryn_game_control` read access only (`MIG/3880`); step 1 must confirm which role writes there.
- Whether some table inventory must list the new tables. Outside its own code and tests, `game_store_prey_operations` is named only in migrations 3880, 3881 and 4227, so I expect none; the PG suites in step 1 will show it.

# u-map: World cutover from release A to release B (design only, no code)
Base `8ed5887b`. Version 3: answers the independent review of version 2 (`7c220b84`).
Paths: M = `apps/game-server/migrations`, DU = `crates/gameplay/durability/src/durability`, WR = DU`/world_reset`, N = `apps/game-server/src/node`,
OPS = `apps/game-server/src/bin/oteryn-game-ops.rs`, A = `crates/gameplay/dispatch/src/gameplay_transport`.
**Tuple** = (target digest, map revision, server, client, frame digest) of an epoch or job. A **cutover** is a reset whose target tuple differs from the
epoch's tuple: another file, or the same file with new native content.
Executed on a private PG16 scratch install (952 migrations, to 5232): rights of `oteryn_game_runtime` for the statements named in section 1, the decoration
carry (6.8), the one-time key fill (6.1) and, for version 2, the cyclopedia guard patch (6.6). The rest is read from source.

## 1. Traced current state: no supported A->B route exists
- `game_world_reset_publish` has no caller outside tests and no role holds EXECUTE (M/0148:418-465). `..._initialize` (0148:384-416) is called only by
  `tools/qualification/node_boot/world_epoch.sql`. OPS only exports a House catalogue (2219-2249).
- A->B is refused three times: M/4107:40-41 wants epoch digest = target; M/4505:44-52 wants the whole tuple unchanged when Houses are held (M/5209:4-14), also for the
  same file; WR/activation.rs:67-76 builds source and target from one catalogue and WR/content_preflight.rs:20-57 compares that source with the epoch.
- `ops content activate` with other digests: OTC01 "content cutover requires a World reset" (M/0148:355-359).
- Boot of B over epoch A: the file is checked against node.toml only (N/serve.rs:3822-3836) and N/serve/world_reset.rs:195-199 returns the epoch without a compare.
  Only the map changed: the boot is SILENT. The native content changed too: it stops late, at `Step::Activation` ("digest", serve.rs:2819-2858), after registration.
  After a silent boot DU/character_cyclopedia/world.rs:28-30 refuses EVERY login; auctions (M/4251:41-44) and House metadata (M/3611:16-19) fail too.
- **The node's own role cannot finish a published reset job.** Three denials, all run: no EXECUTE on `game_world_reset_activate` (0148:513, 4505:138), and `FOR UPDATE` on
  `game_world_reset_jobs`, where the role has only SELECT (0148:53), in WR/activation.rs:122 and in WR/census.rs:72-78. The census runs before every Ground
  item (WR/ground_retirement.rs:30) and in activate (:125). Tests pass because they run as owner.
  The daily Server Save sweep (M/4117, DU/server_save_sweep.rs) is a separate path with its own grants and is not affected.
- Positions: `coordinate_frame_digest` is derived from map_revision (`crates/gameplay/world/src/map/boot.rs:40-49`), so it changes with every file.
  `A/last_position/admission.rs:15-65` accepts an older frame only for one hard-coded pair. After A->B every saved position would become `entry_start`.
- Accepted owners: ADR-0021 §4.7, HOUSE-CUSTODY0 §3.6 (`:178-191`), CHAR-POSITION0 (`:150-160`).

## 2. Shape: one new command on the existing reset
`oteryn-game-ops --config <ops> world-reset cutover --node-config <node.toml of B> --epoch <active N> --request <file>`
It uses the schema-owner credential of `projection resync` (OPS 2087-2109). `world-reset initialize` writes epoch 0 for a World without one, from the same inputs.
World, digest and map revision come from node.toml and pass the boot's bundle check. Native digests come from the manifest the node will use after a reset:
`OTERYN_WORLD_RESET_TARGET_MANIFEST`, else `OTERYN_NATIVE_GAMEPLAY_MANIFEST` (as world_reset.rs:147-151, serve.rs:2806-2811). House keys and kinds come from the
release's House files through `metadata_over` (N/serve/public_house_catalogue.rs:106-185). The retained request file follows `content activate` (OPS 1993-2076).

## 3. Operator flow
| # | Step | Writes | Fence | Crash / repeat |
|---|---|---|---|---|
| 1 | Stop every node of the World; database backup | guards `ready=false` | readiness withdrawal | A killed node leaves `ready=true`: step 3 refuses. `assignment revoke` or `replace` fences the guard (M/3692:979-1035, M/3703:3-65), then repeat. |
| 2 | Install release B, migrate | schema only | migration owner | unchanged |
| 3 | `world-reset cutover` | ONE transaction: evidence of B, RETIRING job, Channel cohort | `lock_admission` (0148:364-379), job lock, SHARE locks on the House and decoration tables, assignments. Refuses by name: a `ready` guard, a House conflict (section 5), Ground of an Instance | Before commit: nothing written. Repeat with the retained request: "already published". Other target for the same epoch: 23514. After activation the same request changes nothing. |
| 4 | Start node B, `assignment replace` for every Channel to it | registration, new generations | assignment CAS; drain needs generation > cohort's (0148:166-180) | "drain wait" (17) until all Channels are assigned; restart. |
| 5 | Boot retires Ground (`recover_retiring`) | one item per transaction, receipt per item | census rechecked per item | Resumes at the next item with the same reservation. |
| 6 | Boot activates N+1 | ONE transaction: epoch N+1, active pointer, job ACTIVATED, content issuance per Channel, World event, cyclopedia rows moved, House decorations carried | 0148:470-512 + House recheck (4505:104-129) | Before commit: still RETIRING, step 5 repeats. After: epoch N+1 = B. |
| 7 | `content activate` for the sequence of step 6, once per Channel | `game_house_properties` kind, rent, content digest | grant check + advisory lock (M/4242:31-63) | Exact replay, repeatable. Until done, House reads fail closed (`house_management/query.rs:141`); nothing is lost. |
| 8 | Same boot: `game_public_house_catalogue_sync` (M/1351:234-262) | catalogue rows of (N+1, B) | epoch and map compare | Never gates gameplay; the next boot repeats it. |

Text for the deploy document:
- Both manifest variables must be the same for the command and for the node of B; unset `OTERYN_WORLD_RESET_TARGET_MANIFEST` unless it names B.
- Boot never starts a cutover. After step 3 there is no cancel (ADR §4.7): finish, or restore the step 1 backup.
- **Going back after step 6** is a new cutover B->A from epoch N+1 with the NEW binary and file A, or the step 1 backup with the old binary. The old binary cannot
  run on the migrated database: it requires exactly its own migration list (DU/schema.rs:75-125, checked for every connection at DU/db/holder_recovery.rs:172-175).
  A binary with the same migrations but the wrong file is refused by section 7.

## 4. Rust changes
Unit **u-login** (separate, goes first) fixes two login refusals that a cutover would trigger for good; u-map depends on it:
- *House login after a digest change*: the saved row stays as read for the exact-row check (DU/house_transfer/admission.rs:78), and ONE working record, normalised to the current pin,
  is used everywhere else: A/house_transfer/movement.rs:1023-1029, A/house_transfer/admission.rs:367-377, `admission/unpublished.rs:455, 491-508`, A/house_transfer.rs:1339-1345
  (lost-ack recovery) and :1443, DU/house_transfer/admission.rs:103.
- *Timed outfit after a server digest change*: A/condition_persistence.rs:57-63 rejects the whole snapshot; only its Outfit instances are dropped.

Unit u-map:
- WR/census.rs:77 and WR/activation.rs:122 lose `FOR UPDATE`. Safe: `lock_admission_relations` before each read takes the same relation locks as publish and activate
  (0148:364-379), and `game_world_reset_activate` locks the job itself (0148:478).
- WR/activation.rs, content_preflight.rs: for a cutover the source tuple comes from the locked epoch row, not from B's catalogue or manifest. Safe: publish proved every Channel
  equals the epoch (0148:451-456) and OTR03 closes issuance while RETIRING (0148:350-352).
- WR/activation.rs `activate`, on NEW_EPOCH next to `cake_event::after_reset`: `UPDATE game_world_cyclopedia SET bundle_digest, catalogue_digest WHERE world_id AND area_id>0`.
  In Rust because only the binary knows the area catalogue digest. An A->A save uses the same UPDATE.
- OPS: both commands, argument tests, word list; `metadata_over` visible to the ops binary, also returning retired identities.
- `last_position/admission.rs:15-65`, `last_position/capture.rs:435-452`, `character_home_town.rs:133`: the hard-coded pair goes; rule of section 5.
- N/serve.rs, N/serve/world_reset.rs: section 7. Docs: deploy README, error registry 2018, exit 24, node.json.

## 5. Durable state after a cutover
- Characters, depot, inbox, market, bank, guilds: not keyed by the map, no row touched. Ground items are retired as in every reset; this is the only item removal.
- **Positions: kept when the tile exists**, not migrated. CHAR-POSITION0:150-160: valid = same World, walkable in the active bundle, not a House tile; the digest is diagnostics.
  Exact tile if free; blocked or occupied: nearest free tile within 3, same floor; gone: `entry_start`. No epoch history is read, so a skipped release or a hand-edited epoch
  loses nothing. The next capture writes B's digests.
- **Saved inside a House** (with u-login): the cell is judged under the current pin. House, access and tile valid: same tile, else nearest free tile of that House; otherwise the
  House entrance, else `entry_start`. Never a refusal (CHAR-POSITION0:116-125).
- **Asleep in a bed**: safe with u-login.
  - Sleep ends the session (M/0149:249-251), so a sleeper never blocks the drain. `game_house_bed_sleepers` and its receipts hold World, House and coordinates, no digest (0149:14-35).
  - The final position names the House (`bed_sleep_production.rs:176-206`), so the next login takes the House path above.
  - Rest is settled from the sleep receipt before the position is read (`last_position/capture.rs:408-413`, DU/bed_regen.rs:97-135, M/0166:45-90): the whole offline
    time counts, the cutover included, once, and the sleeper row is deleted.
  - A kit bed stays installed through the decoration carry. A map bed that B removes only means the owner cannot wake the sleeper by USE (M/3778:191-200) until he logs in.
- **Installed House decorations** (beds, rotated or switched map objects; the kit is consumed): rows are keyed by bundle (M/1162:29-40) and read by it (1162:237-238, M/3778:46-51).
  An A->A save keeps them; a file change would lose them. Step 6 therefore carries the rows of held Houses to B: same definition, same deadline. The key is tile and ordinal
  (`crates/gameplay/world/src/map/view.rs:191`), so it is stable across files. A row carries only if B has the same base entry at that key; otherwise the House is a step 3 conflict. A's base entry is
  `before_key` of the row's receipt with `before_revision=0`; file A is not needed. `game_house_base_materializations` is not carried: B's first load creates its own timers
  and skips carried rows. Rows cannot change between steps 3 and 6, because every writer needs a live House session (1162:103-114).
- **Cyclopedia**: rows with area_id>0 move in step 6 with their pool, also for an area absent from B. The first login or spawn pass creates the rows of N+1 from them
  (DU/character_cyclopedia/respawn.rs:164-250). Row 0 stays.
- Fresh map-item takes are keyed by bundle (M/0077): B offers them again.

**House conflicts.** Step 3 writes nothing and prints ALL conflicting House keys with reasons. For a held House:
1. absent or retired in B; 2. its key maps to other tiles; 3. an interior item stands on a tile that is not the same House in B;
4. an installed decoration has no equal base entry in B;
5. its kind changes and M/4261:33-43 would skip the row in step 7, leaving House reads closed: every kind change unless `state=1`, no unsettled auction and no winning bid.
   Kinds belong to the release, not to the file, so the command passes them; they are not stored as evidence.

2 and 3 are checked again in step 6; 1, 4 and 5 cannot change in between. A conflict is resolved in B or by an accepted evacuation (EXP-HOUSES-01 §14.7); the command never moves an item.
A vacant House that was auctioned once keeps its tile rows and counts as held (M/5209:4-14). This stays: its tiles are never rewritten (M/4251:127-129), so letting it pass
with changed tiles would close its auction for good. The refusal names it as "vacant, installed tiles differ".

### Every other table with a bundle digest or map revision (column scan of the installed schema)
| Tables | What the cutover does |
|---|---|
| `game_world_reset_epochs`, `_jobs`, `_bundle_house_catalogues`, `game_content_activations` | written by steps 3 and 6 |
| `game_world_cyclopedia`; `game_house_base_decorations`, `_decoration_receipts`; `game_house_properties.content_digest` | step 6; step 6; step 7 |
| `game_public_house_catalogue*`, `game_house_auction_catalogue`, `game_content_activation_temples`, `_bundle_bindings`, daily boost | first boot of B rewrites them; auctions fail closed until then |
| `game_house_base_materializations`, `game_exercise_dummy_reservations`, `game_map_item_mint_*`, `game_boss_room_publications`, `game_world_raid_firings` | nothing; B starts its own rows |
| `game_server_save_occurrences` (M/4117:3-19) | history. A save not yet swept for epoch N is never swept (it is selected by epoch and tuple); the reset has retired that Ground. The next save writes a row for N+1 |
| `game_character_condition_snapshots` (M/0821) | nothing; with u-login only a timed outfit is dropped, other conditions stay |
| `game_character_cyclopedia` | nothing; completed discovery stays, half-found points restart (`character_cyclopedia/storage.rs:99-134`) |
| `game_item_ground_locations`, field rows | retired in step 5 |
| `admin_character_rescue_destinations`, `game_world_house_instances` | NOT renewed: rescue refuses until the operator enters B's destination; the second has no production reader |
| Activity handoff, entry, placement, return, boss-entry rows, `game_rotten_bak_*`, `game_primal_pod_callbacks`, forge reservations | history after the drain; open rows: section 10 |
| Receipts with a digest (death, ring, harvest, seed, field, floor reward, terrain, `content_digest`) | nothing; history |

## 6. Migration 5234 outline
1. `game_world_reset_bundle_house_catalogues ADD house_keys JSONB` (nullable): source id -> key for every House id of the file, retired ones included, so it depends on identities only.
   **Exactly one NULL -> value fill**: the table gets its own trigger function (the shared one, 0148:55-58, stays) that allows an UPDATE only from NULL to a value with all other
   columns equal. Tried: the fill passes; a second value, back to NULL, changed tiles and DELETE are refused. Without it a keyless row of A would block B->A for good.
   A stored value that differs from the release's identities is refused by name.
2. `game_world_reset_house_moves(world, target, kinds, base_entries)`: (house_key, reason) for each conflict of section 5; step 6 calls it with NULL for the last two. Tile bytes as in M/4251:50. All kinds, guildhalls too.
3. Patch `house_catalogue_matches`: arm for bundle epoch -> different bundle, with evidence of B including keys and equal tiles.
4. Patch `house_matches`: when the tuple differs, also for the same file, require no `house_moves` row instead of the equal tuple (4505:44-52).
5. Patch `game_world_reset_publish`: when the tuple differs, refuse a `ready` Channel guard of the World and any Ground row with `scope_kind=2`. The second would hold step 5 forever
   (WR/ground_retirement.rs:48-55; activate wants no Ground at all, 0148:498), because only the activity's own cleanup removes it (DU/item_decay_retire/activity_retirement.rs). A->A keeps publishing on a live World.
6. Patch `game_cyclopedia_pool_guard` (M/3359:4-37): a bundle change passes only if World, area, legacy flag and pool are unchanged AND the active epoch names `NEW.bundle_digest`
   and was written by this transaction (`xmin = pg_current_xact_id()::xid`, as M/3692:994). A change of only the area catalogue passes today (3359:17-20).
7. `GRANT EXECUTE ON game_world_reset_activate TO oteryn_game_runtime`. It cannot start a reset: it needs the owner's job and binding, the caller's current registration, a finished drain
   and empty Ground. The assertion at A/postgres_tests/world_reset_activation.rs:85-88 changes for this function. Not enough without the census change of section 4.
8. Decoration carry, inside `game_world_reset_activate` (definer; the runtime role has no right on these tables) when the bundle differs. Receipt `event_kind` 4: `command_id` NULL,
   session and character of the last receipt, `before_key` = base entry (or B's old row), `intent` = source digest. The state guard gets an arm for kind 4 that requires the equal source row.
   Use UPDATE for rows B already has, then INSERT for the rest: tried A->B->A; an `ON CONFLICT` upsert is refused, because the guard sees the INSERT first.
All patches: `pg_get_functiondef` + `strpos` check + `replace`; search_path set on new functions; REVOKE from PUBLIC; the only grant is item 7.

## 7. Named boot refusal
`BootError::WorldEpochMismatch`, `BOOT_WORLD_EPOCH_MISMATCH`, code 2018, exit 24, CONFLICT, TERMINAL (2016/22 and 2017/23 belong to u-ver).
- Compared: the node's whole tuple with the RETIRING job's tuple, or else the active epoch's tuple. The manifest choice is that of section 2, so the check qualifies the native room before registration.
  A node without a bundle is refused over a bundle record. This names today's silent map mismatch and today's late "digest" refusal.
- No epoch row: boots as epoch 0 and prints the hint `world-reset initialize`; a World with cyclopedia content admits nobody until then.
- Place: BEFORE `Step::Registration` (serve.rs:4835), at the line u-ver marks. A wrong start neither consumes the authorization nor fences the serving node.
  `recover_retiring` repeats the comparison under its own read, because a job can be published in between.
- Event `world_epoch_mismatch` (error) in `docs/contracts/logging/events/node.json`: world_id, reset_epoch, phase, field (first differing part), expected_digest, configured_digest. Hint: `world-reset cutover`.
- Hand-edited epoch row: boot and cutover trust the row; the cutover also needs each Channel's activation equal to it (0148:451-456), else 23514.

## 8. Tests (none written or run)
PostgreSQL, auto-mounted, `Ok(())` without the admin URL. Model: `apps/game-server/src/lifted_tests/auto/p04_full_bundle_monday_reset.rs`.
1. A->B on a populated World, **node connected as `oteryn_game_runtime`** for steps 4-8: character, depot, market offer, owned House with interior item and kit bed, Ground item,
   cyclopedia pools. Custody and pools equal before and after; only Ground is retired; login works, monsters spawn. The same with an A->A job and with the same file plus new native content.
2. Same request repeated before activation, after activation, and with a changed target.
3. Crash after publish; after part of the Ground; after activation but before step 7 (House reads refuse, replay restores them).
4. Named refusal without a job: `ready` guard, Instance Ground. After `revoke`/`replace` the first publishes. A->A on a live World still publishes.
5. House conflicts 1-5, each named, all listed in one run, no job; vacant House without tiles passes, with changed tiles is named. Kind change of a vacant, unauctioned House passes. Recheck at activation.
6. Boot B over epoch A, A over a job for B, same file with other native content, no bundle over a bundle epoch: named refusal and event, authorization unused, guard still ready. No epoch: boots.
7. Positions after A->B: free, blocked, missing; saved in a House (kept, moved, access lost); two releases skipped. Logged out with a timed outfit plus another condition (u-login).
   Asleep in a kit bed: same House cell, rest credited once, sleeper row gone, bed still installed; owner wake after the cutover. Replaces `last_position/tests.rs:423-485`.
8. A->B->A: evidence row of A without keys is filled once; decorations and pools survive.
9. Migration: patched functions keep search_path, owner and ACL; guard cases of 6.1, 6.6 and 6.8. OPS: arguments and retained request.

## 9. Decisions (all settled) and rejected alternatives
1 schema-owner credential publishes. 2 a held House with changed tiles is refused by key. 3 native content may change while Houses are held, also with the same file. 4 House rows are refreshed by
step 7, with the kind check in step 3. 5 `world-reset initialize` ships. 6 position rule of section 5. 7 exactly one NULL to value fill. 8 native entry -> bundle is out of scope; the database arm stays closed.
9 the grant of 6.7, together with the census change.
Rejected: reset at boot on a mismatch (a wrong file would retire Ground); editing the epoch row (0148:55-58, Ground of A stays); a second cutover service or new roles; relaxing the digest checks;
wiping the database or the cyclopedia rows; a position pair per release or a match by epoch history.

## 10. Open points and what settles each
| Open | Settled by |
|---|---|
| Time of publish, Ground retirement and activation on a full-size World | measuring on a copy of the test database |
| Further missing rights of the runtime role in steps 5-6; Ground of A retired under B's binary (WR/ground_retirement.rs:11-16 takes no map input); step 7 end to end | test 1 |
| Open Grizzly return row (DU/quest_state/grizzly_boss.rs:254-259 compares stored frames) and open activity handoff, entry or return rows | a test with one open row of each across A->B |
| Forge receipts across a digest change | a lost-ack replay test after the cutover |
| Whether a killed node really leaves Instance Ground, and that a restart of A clears it before step 3 | a kill test inside an activity |

# u-map: World cutover from bundle A to bundle B (design only, no code)
Base `fe8a7e64`. M = `apps/game-server/migrations`, WR = `crates/gameplay/durability/src/durability/world_reset`,
N = `apps/game-server/src/node`, OPS = `apps/game-server/src/bin/oteryn-game-ops.rs`. A = `crates/gameplay/dispatch/src/gameplay_transport`, DU = `crates/gameplay/durability/src/durability`.
Version 2. Read from source. Executed: only the guard patch of section 6 item 6, on a private PG16 scratch install as superuser.

## 1. Traced current state: no supported A->B route exists, none was missed
- `game_world_reset_publish` has no caller outside tests and no role holds EXECUTE (M/0148:418-465). `..._initialize` (0148:384-416) is
  called only by `tools/qualification/node_boot/world_epoch.sql`. OPS only exports a House catalogue (2219-2249).
  `game_admin_world_create/retire` (M/3661) creates an empty World or retires one; it does not move it to another file.
- A->B is refused three times: (a) M/4107:40-41 wants epoch digest = target; (b) M/4505:44-52 wants the whole epoch tuple unchanged when
  Houses are held (held = M/5209:4-14); (c) WR/activation.rs:67-76 builds source and target from the same catalogue and
  WR/content_preflight.rs:27-43 compares that source with the epoch.
- `ops content activate` with other digests: OTC01 "content cutover requires a World reset" (M/0148:355-359).
- Boot with file B over epoch A is SILENT: the file is checked against node.toml only (N/serve.rs:3825-3836), and with no RETIRING job
  N/serve/world_reset.rs:195-199 returns the epoch without comparing digests. Later features fail one by one: House auctions (M/4251:41-44),
  House metadata (M/3611:16-19), daily boost (`daily_boost.rs:40-45`). Cyclopedia is worst: DU/character_cyclopedia/world.rs:28-30 fails, so EVERY
  login is refused and no monster respawns. This is the test-host case. Its World has epoch 0, whose digest was then edited by hand.
- **The automatic Server Save cannot finish under the node's own role** (correction of version 1). `oteryn_game_runtime` has no EXECUTE on
  `game_world_reset_activate` (0148:513, 4505:138; asserted false by A/postgres_tests/world_reset_activation.rs:85-88), and
  WR/activation.rs:120 takes `FOR UPDATE` on the jobs table, where the role has only SELECT (0148:53). The tests pass because they run as owner.
- Positions: `coordinate_frame_digest` is derived from map_revision (`crates/gameplay/world/src/map/boot.rs:40-49`), so it changes with every file.
  `A/last_position/admission.rs:15-65` accepts an older frame only for one hard-coded pair, which
  does not end at the current pin. After A->B every saved position would become `entry_start`. This contradicts the accepted rule (section 5).
- Accepted owners: ADR-0021 §4.7 (`docs/architecture/ADR-0021-world-map-runtime-loading.md:357-399`): a new bundle activates only at a planned reset and
  the old one never boots over half-retired Ground. HOUSE-CUSTODY0 §3.6 (`:178-191`), CHAR-POSITION0 (`:150-160`).

## 2. Shape: one new command on the existing reset; no second mechanism
`oteryn-game-ops --config <ops> world-reset cutover --node-config <node.toml of B> --epoch <active N> --request <file>`
It uses the schema-owner credential already used by `projection resync` (OPS 2087-2109, `deploy/synology-game/README.md:65`): AGREED. No new role; one node grant (6.7).
`world-reset initialize` (AGREED) writes epoch 0 for a World without one, from the same inputs; the deploy document names both commands.
The World, digest and map revision come from node.toml and pass the same bundle check as boot. Native digests come from
`OTERYN_NATIVE_GAMEPLAY_MANIFEST`. The `source_house_id -> house_key` map comes from `metadata_over` (N/serve/public_house_catalogue.rs:106-185).
The retained request file follows `content activate` (OPS 1993-2076).

## 3. Operator flow: writes, fence, crash and repeat
| # | Step | Writes | Fence | Crash / repeat |
|---|---|---|---|---|
| 1 | Stop every node of the World; database backup | guards `ready=false` (graceful stop) | existing readiness withdrawal | A killed node leaves `ready=true`: step 3 refuses. `assignment revoke` or `replace` fences the guard (M/3692:979-1035, latest body M/3703:3-65), then repeat. |
| 2 | Install release B, migrate | schema only | existing migration owner | unchanged behaviour |
| 3 | `world-reset cutover` | ONE transaction: catalogue evidence of B, RETIRING job, Channel cohort | `lock_admission` (0148:364-379), job lock, House SHARE locks, assignment SHARE lock; refuses if any Channel guard of the World is `ready`; `--epoch` must be active | Before commit: nothing written. Unknown commit: repeat with the retained request returns "already published". Another target for the same epoch: 23514. After activation the same request still matches job N and changes nothing. |
| 4 | Start node B, `assignment replace` for every Channel to it | registration, new generations | existing assignment CAS; drain needs generation > cohort's (0148:166-180) | Exits "drain wait" (17) until all Channels are assigned; restart. `replace` also works after `revoke` (`runtime_scope_assignment.rs:1520-1524`). |
| 5 | Boot retires Ground (automatic in `recover_retiring`) | one item per transaction, receipt per item | fresh-generation census rechecked per pass (WR/ground_retirement.rs:28-59) | Resumes at the next item with the same reservation. |
| 6 | Boot activates N+1 (automatic) | ONE transaction: epoch N+1, active pointer, job ACTIVATED, content issuance per Channel, World event, **cyclopedia rows moved to B** | 0148:470-512 + House recheck (4505:104-129) | Before commit: still RETIRING, step 5 repeats. After: next boot finds no RETIRING job and epoch N+1 = B. |
| 7 | `content activate` for the sequence issued in step 6, once per Channel | `game_house_properties` kind/rent/content digest only | grant check + advisory lock (M/4242:31-63) | Exact replay, repeatable. Until done, House reads fail closed (`house_management/query.rs:141`, `house_destroy.rs:305`); nothing is lost. |
| 8 | Same boot, automatic: `game_public_house_catalogue_sync` (M/1351:234-262, N/serve/public_house_catalogue.rs) | catalogue rows of (N+1, B), state row, `ready` | its epoch and map compare | Before it the state still names A and `ready` is false. It never gates gameplay; the next boot repeats it. |
Boot never starts a cutover: step 5 needs the job written by step 3. After step 3 there is no cancel (ADR §4.7): the way out is to finish, or restore
the step 1 backup. Going back after step 6 is another cutover B->A from epoch N+1.

## 4. Rust changes (small)
- WR/activation.rs, content_preflight.rs: when the job target differs from the epoch's bundle, take the source tuple from the locked epoch row, not from B's
  catalogue. This is safe: publish proved every Channel equals the epoch (0148:451-456) and OTR03 closes issuance while RETIRING (0148:350-352).
- OPS: the command, its argument tests and the word list. `metadata_over` becomes visible to the ops binary.
- WR/activation.rs `activate`: on NEW_EPOCH, next to `cake_event::after_reset`, `UPDATE game_world_cyclopedia SET bundle_digest=B,
  catalogue_digest=<this binary's> WHERE world_id AND area_id>0`. In Rust because only the binary knows the catalogue digest. The phase read loses
  `FOR UPDATE`: `lock_admission_relations` before it already serializes activations, and the function locks the job itself.
- `last_position/admission.rs:15-65`, `last_position/capture.rs:435-452`: the hard-coded pair is removed (section 5). `character_home_town.rs:133` and the
  House re-entry (A/house_transfer/movement.rs:1023-1027, DU/house_transfer/admission.rs:103) follow the same rule.
- N/serve.rs, N/serve/world_reset.rs: the named refusal (section 7). Docs: deploy README; in the same change registry 2018, exit 24, node.json.

## 5. Durable state when B differs
- Characters, depot, inbox, market, bank, guilds: no row touched; none is keyed by the map.
- Ground items: retired under the accepted ADR policy, exactly as in every Server Save. This is the only item removal.
- **Positions: not migrated, kept when the tile exists.** Accepted rule (CHAR-POSITION0:150-160): valid = same World, tile walkable in the active bundle, not
  a House tile; the digest is diagnostics only. So under a bundle pin ANY stored row of this World applies, whatever its frame or map digest:
  exact tile if walkable and free; tile there but blocked or occupied: nearest free tile within 3, same floor; tile gone: `entry_start`.
  No epoch history is read, so a hand-edited epoch row or a skipped release loses no position. The next capture writes B's digests.
- **Saved inside a House** (found now): today such a Character is refused at EVERY login after any release that changes the map or the server digest
  (movement.rs:1023-1027 -> A/house_transfer/admission.rs:396). New: the stored cell is judged under the current pin. House, access and tile still valid:
  same tile, else nearest free tile of that House; otherwise the House entrance, else `entry_start`. Never a refusal (CHAR-POSITION0:116-125).
- **Cyclopedia**: every row with area_id>0 moves in step 6 with its pool unchanged, also an area absent from B. The first login or spawn pass then creates
  `game_world_cyclopedia_epochs` for N+1 from those rows (DU/character_cyclopedia/respawn.rs:164-250). Row 0 (legacy source) stays; its digest is never compared.
  An ordinary A->A save uses the same UPDATE, which also covers a release that changes only the area catalogue.
- Houses: step 3 refuses with the list of ALL conflicting House keys and reasons (AGREED), and writes nothing, if a held House is absent or retired in B, if its key maps to other tiles, or if
  an interior item stands on a tile that is not the same House in B. Vacant Houses without tiles pass (M/5209). The same check runs again in step 6.
  A refusal is resolved in file B, or by an accepted evacuation (EXP-HOUSES-01 §14.7); the command never moves or deletes an item.
- Map-placed House decorations and fresh map-item takes are keyed by bundle (M/1162, M/0077): B offers them again, as each epoch does today.

### Every other table with a bundle digest or map revision (column scan of the installed schema, 952 migrations, to 5232)
| Tables (guard) | What the cutover does |
|---|---|
| `game_world_reset_epochs`, `_jobs`, `_bundle_house_catalogues`, `game_content_activations` (immutable or function-only) | written by steps 3 and 6 |
| `game_world_cyclopedia` (pool guard M/3359); `game_house_properties.content_digest` (grant check) | step 6; step 7 |
| `game_public_house_catalogue*`, `game_house_auction_catalogue`, `game_content_activation_temples`, `_bundle_bindings`, daily boost (upsert by epoch or activation) | first boot of B rewrites them; auctions fail closed until then |
| `game_house_base_decorations`, `_materializations`, `_decoration_receipts`, `game_exercise_dummy_reservations`, `game_map_item_mint_*`, `game_boss_room_publications`, `game_world_raid_firings` (digest in the key, or immutable) | nothing; B starts its own rows |
| `game_character_cyclopedia` (none on the digest) | nothing; completed discovery stays, half-found points restart (`character_cyclopedia/storage.rs:99-134`) |
| `game_item_ground_locations`, field rows (retirement receipts) | retired in step 5 |
| `admin_character_rescue_destinations` (compared), `game_world_house_instances` (immutable) | NOT renewed: rescue refuses until the operator enters B's destination; the second has no production reader |
| Activity handoff, entry, placement, return and boss-entry rows, `game_rotten_bak_*`, `game_primal_pod_callbacks` (compared while open) | history after the drain. To test: an open Grizzly return row, which compares two stored frames (DU/quest_state/grizzly_boss.rs:255-259) |
| Receipts with a digest: death, ring offering, harvest, seed drop, field removal, floor reward, terrain, `content_digest` (immutable) | nothing; history |

## 6. Migration 5234 outline
1. `ALTER TABLE game_world_reset_bundle_house_catalogues ADD house_keys JSONB` (nullable; source id -> key). Old rows keep NULL and stay valid for A->A only.
   The table is immutable, so evidence of B imported earlier without keys is refused by name; see open decision 7.
2. `game_world_reset_house_moves(world, target)`: returns (house_key, reason) for each conflict of section 5, using tile bytes `int4send(x)||int4send(y)||int2send(floor)`
   (M/4251:50; same native floor sign as the bundle catalogue, `public_house_catalogue.rs:203`). All House kinds are checked, guildhalls too. The command prints these rows.
3. Patch `house_catalogue_matches`: extra arm for bundle epoch -> different bundle, with evidence of B including keys and equal tiles.
4. Patch `house_matches`: for that arm, require no `house_moves` row instead of the unchanged tuple (4505:47-52).
5. Patch `game_world_reset_publish`: if target <> epoch target, refuse when a Channel guard of the World is `ready`. A->A keeps publishing on a live World.
6. Patch `game_cyclopedia_pool_guard` (M/3359:4-37): a digest change passes only if World, area, legacy flag and pool are unchanged AND the active epoch row names
   `NEW.bundle_digest` and was written by this transaction (`xmin = pg_current_xact_id()::xid`, as M/3692:994). Tried on scratch: move with a new epoch passes and
   keeps pools; plain change, later transaction, other digest, changed pool and row 0 are refused.
7. `GRANT EXECUTE ON game_world_reset_activate TO oteryn_game_runtime`. It cannot start a reset: it needs the job the schema owner wrote, that job's binding, the
   caller's current registration, a finished drain and empty Ground. The assertion at world_reset_activation.rs:88 changes for this one function.
All patches: `pg_get_functiondef` + `strpos` check + `replace`; search_path set again on new functions; REVOKE from PUBLIC; the only grant is 6.7.

## 7. Named boot refusal
New `BootError::WorldEpochMismatch`, `BOOT_WORLD_EPOCH_MISMATCH`, code 2018, exit 24, CONFLICT, TERMINAL (2016/22 schema and 2017/23 NPC catalogue belong to u-ver).
- Expected digest: the RETIRING job's target if there is one, else the active epoch's `target_digest`. Configured digest: the bundle digest. A node without a
  bundle is refused when the expected record is a bundle one (`target_digest <> server_digest`).
- No epoch row: boots as epoch 0, but a World with cyclopedia content then admits nobody (world.rs:30). The boot prints the hint `world-reset initialize`.
- Place: BEFORE `Step::Registration`, at the line u-ver marks for such checks in N/serve.rs. A wrong start then neither consumes the single-use authorization nor fences the serving
  node. `recover_retiring` repeats the comparison under its own read, because a job can be published in between.
- Event `world_epoch_mismatch` (error) in `docs/contracts/logging/events/node.json`: fields world_id, reset_epoch, phase, expected_digest, configured_digest.
  The hint names `world-reset cutover`.
- Hand-edited epoch row: boot and cutover trust the row. Cutover also needs each Channel's activation equal to it (0148:451-456), else 23514. Rows the edit left
  behind are repaired by the next activation; until then cyclopedia rows refuse logins (named by u-adm's `admission_permanent_failure`) and auctions stay closed.

## 8. Tests (none written or run)
PostgreSQL, auto-mounted, `Ok(())` without the admin URL. Model: `apps/game-server/src/lifted_tests/auto/p04_full_bundle_monday_reset.rs`.
1. A->B on a populated World, **with the node connected as `oteryn_game_runtime`**: character, depot, market offer, owned House with interior item, Ground item,
   cyclopedia pools. Custody rows and pools equal before/after; only Ground is retired; a login succeeds and monsters spawn.
2. Same request repeated before activation, after activation, and with a changed target.
3. Crash after publish; after part of the Ground; after activation but before step 7 (House reads refuse, replay restores them).
4. `ready` guard refuses with no job and no evidence row; after `revoke`/`replace` it publishes. A->A on a live World still publishes.
5. House removed, re-keyed, tile removed, tile given to another House: named refusal, no job. Vacant House without tiles passes. Recheck at activation.
6. Boot B over epoch A, boot A over a job for B, no bundle over a bundle epoch: named refusal + event, authorization unused, guard still ready. No epoch: boots.
7. Positions after A->B: free, blocked, missing and House cell; saved inside a House (kept, moved, access lost); epoch row edited by hand; two releases skipped.
   Replaces the pair tests `last_position/tests.rs:423-485`.
8. Migration: patched functions keep search_path, owner and ACL; the six guard cases of 6.6. Refusal text lists every House key. OPS: argument and retained-request tests.

## 9. Rejected alternatives
- Reset automatically at boot on a mismatch: a wrong file would retire Ground without an operator decision.
- Update the epoch row, or initialize epoch 0 again: history is immutable (0148:55-58) and Ground of A would remain under B.
- A separate cutover table or service, or new roles: duplicates drain, retirement and activation (MAP-OVERLAY-1c:178-186).
- Relax the digest checks of section 1: hides the mismatch. Wipe the database, or delete the cyclopedia rows: loses durable value.
- Position pair per release, or match by epoch history (version 1): fails when a release is skipped or an epoch row was edited; stricter than the accepted rule.

## 10. Decisions
Agreed: 1 schema-owner credential publishes; 2 a held House whose tiles changed is refused, with its keys listed (stricter than §3.6, since M/4251:127-129
never rewrites installed tiles); 5 `world-reset initialize` ships and is in the deploy document. 6 is replaced by the position rule of section 5.
Open (recommendation first):
3. Native content may change in the same cutover while Houses are held: YES (4505 forbids it today), because a new release normally changes both.
4. House row refresh: step 7 (existing replay). Alternative: inside step 6; no closed window, but kind and rent must then be stored with the job.
7. Evidence of B imported before 5234 without keys: refuse by name. Alternative: allow one NULL -> value fill in the immutability trigger.
8. First native-entry -> bundle cutover: out of scope; the database arm stays closed.
9. NEW, the grant of 6.7: YES. Alternative: the operator command activates too, but it holds no node registration, so it would need a second path.

## 11. Not proven
Whether Ground rows written under A retire under B's binary (the path takes no map input, WR/ground_retirement.rs:11-16; test 1 decides); step 7 end to end;
whether other statements of steps 5 and 6 also lack a right of the runtime role (test 1 decides); the guard patch under that role; publish and activation time on a
full-size World.

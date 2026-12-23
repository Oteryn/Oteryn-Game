# u-map: World cutover from bundle A to bundle B (design only, no code)
Base `fe8a7e64`. M = `apps/game-server/migrations`, WR = `crates/gameplay/durability/src/durability/world_reset`,
N = `apps/game-server/src/node`, OPS = `apps/game-server/src/bin/oteryn-game-ops.rs`. Read from source; nothing was executed.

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
  House metadata (M/3611:16-19), daily boost (`daily_boost.rs:40-45`), cyclopedia (`character_cyclopedia/world.rs:28-30`).
- Positions: `coordinate_frame_digest` is derived from map_revision (`crates/gameplay/world/src/map/boot.rs:40-49`), so it changes with every file.
  `crates/gameplay/dispatch/src/gameplay_transport/last_position/admission.rs:15-65` accepts an older frame only for one hard-coded pair, which
  does not end at the current pin. After A->B every saved position would become `entry_start`. This contradicts the accepted rule (section 5).
- Accepted owners: ADR-0021 §4.7 (`docs/architecture/ADR-0021-world-map-runtime-loading.md:357-399`): a new bundle activates only at a planned reset,
  resumes after a crash, and the old bundle never boots over half-retired Ground. HOUSE-CUSTODY0 §3.6 (`:178-191`), CHAR-POSITION0 (`:152-159`).

## 2. Shape: one new command on the existing reset; no second mechanism
`oteryn-game-ops --config <ops> world-reset cutover --node-config <node.toml of B> --epoch <active N> --request <file>`
It uses the schema-owner credential already used by `projection resync` (OPS 2087-2109, `deploy/synology-game/README.md:65`); no new role or grant.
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
| 6 | Boot activates N+1 (automatic) | ONE transaction: epoch N+1, active pointer, job ACTIVATED, content issuance per Channel, World event | 0148:470-512 + House recheck (4505:104-129) | Before commit: still RETIRING, step 5 repeats. After: next boot finds no RETIRING job and epoch N+1 = B. |
| 7 | `content activate` for the sequence issued in step 6, once per Channel | `game_house_properties` kind/rent/content digest only | grant check + advisory lock (M/4242:31-63) | Exact replay, repeatable. Until done, House reads fail closed (`house_management/query.rs:141`, `house_destroy.rs:305`); nothing is lost. |
Boot never starts a cutover: step 5 needs the job written by step 3. After step 3 there is no cancel (ADR §4.7): the way out is to finish, or restore
the step 1 backup. Going back after step 6 is another cutover B->A from epoch N+1.

## 4. Rust changes (small)
- WR/activation.rs, content_preflight.rs: when the job target differs from the epoch's bundle, take the source tuple from the locked epoch row, not from B's
  catalogue. This is safe: publish proved every Channel equals the epoch (0148:451-456) and OTR03 closes issuance while RETIRING (0148:350-352).
- OPS: the command, its argument tests and the word list. `metadata_over` becomes visible to the ops binary.
- `last_position/admission.rs`: replace the hard-coded pair by the World's epoch history (section 5).
- N/serve.rs, N/serve/world_reset.rs: the named refusal (section 7). Docs: deploy README sequence; error registry; node.json.

## 5. Durable state when B differs
- Characters, depot, inbox, market, bank, guilds: no row touched; none is keyed by the map.
- Ground items: retired under the accepted ADR policy, exactly as in every Server Save. This is the only item removal.
- Positions: not migrated. A row is admitted if its (frame, map) digests equal those derived from ANY epoch in this World's immutable history; then the cell is
  re-checked on B. Blocked, missing or House tile: nearest free cell within 3, else home temple / entry_start (CHAR-POSITION0:113,152-159).
  A frame that is in no epoch of this World still falls back to entry_start.
- Houses: step 3 refuses with the House key and the reason, and writes nothing, if a held House is absent or retired in B, if its key maps to other tiles, or if
  an interior item stands on a tile that is not the same House in B. Vacant Houses without tiles pass (M/5209). The same check runs again in step 6.
  A refusal is resolved in file B, or by an accepted evacuation (EXP-HOUSES-01 §14.7); the command never moves or deletes an item.
- Map-placed House decorations are not item custody; they are keyed by bundle and materialize again from B (M/1162:29-49,151-198). Fresh map-item
  takes are keyed by bundle and epoch (M/0077), so B offers them again, as each epoch does today.

## 6. Migration 5234 outline
1. `ALTER TABLE game_world_reset_bundle_house_catalogues ADD house_keys JSONB` (nullable; source id -> key). Old rows keep NULL and stay valid for A->A only.
   The table is immutable, so evidence of B imported earlier without keys is refused by name; see open decision 7.
2. `game_world_reset_house_moves(world, target)`: returns (house_key, reason) for each conflict of section 5, using tile bytes `int4send(x)||int4send(y)||int2send(floor)`
   (M/4251:50; same native floor sign as the bundle catalogue, `public_house_catalogue.rs:203`). All House kinds are checked, guildhalls too. The command prints these rows.
3. Patch `house_catalogue_matches`: extra arm for bundle epoch -> different bundle, with evidence of B including keys and equal tiles.
4. Patch `house_matches`: for that arm, require no `house_moves` row instead of the unchanged tuple (4505:47-52).
5. Patch `game_world_reset_publish`: if target <> epoch target, refuse when a Channel guard of the World is `ready`. A->A keeps publishing on a live World.
All patches: `pg_get_functiondef` + `strpos` check + `replace`; search_path set again on new functions; REVOKE from PUBLIC; no new grant.

## 7. Named boot refusal
New `BootError::WorldEpochMismatch`, name `BOOT_WORLD_EPOCH_MISMATCH`, CONFLICT, TERMINAL, with a new code and exit code from the registry owner.
- Expected digest: the RETIRING job's target if there is one, else the active epoch's `target_digest`. Configured digest: the bundle digest. A node without a
  bundle is refused when the expected record is a bundle one (`target_digest <> server_digest`).
- No epoch row (uninitialized World): boots as epoch 0, as today.
- Place: after Database, BEFORE Registration (N/serve.rs:4835). A wrong start then neither consumes the single-use authorization nor fences the serving
  node. `recover_retiring` repeats the comparison under its own read, because a job can be published in between.
- Event `world_epoch_mismatch` (error) in `docs/contracts/logging/events/node.json`: fields world_id, reset_epoch, phase, expected_digest, configured_digest.
  The hint names `world-reset cutover`. The train also plans refusals for migration and NPC catalogue mismatch; all three should share this place.

## 8. Tests (none written or run)
PostgreSQL, auto-mounted, `Ok(())` without the admin URL. Model: `apps/game-server/src/lifted_tests/auto/p04_full_bundle_monday_reset.rs`.
1. A->B on a populated World: character, depot, market offer, owned House with interior item, Ground item. Custody rows equal before/after; only Ground is retired.
2. Same request repeated before activation, after activation, and with a changed target.
3. Crash after publish; after part of the Ground; after activation but before step 7 (House reads refuse, replay restores them).
4. `ready` guard refuses with no job and no evidence row; after `revoke`/`replace` it publishes. A->A on a live World still publishes.
5. House removed, re-keyed, tile removed, tile given to another House: named refusal, no job. Vacant House without tiles passes. Recheck at activation.
6. Boot B over epoch A, boot A over a job for B, no bundle over a bundle epoch: named refusal + event, authorization unused, guard still ready. No epoch: boots.
7. Positions: free, blocked and House cell after A->B; frame outside this World's history. Replaces the pair tests `last_position/tests.rs:423-485`.
8. Migration: patched functions keep search_path, owner and ACL. OPS: argument and retained-request tests.

## 9. Rejected alternatives
- Reset automatically at boot on a mismatch: a wrong file would retire Ground without an operator decision.
- Update the epoch row, or initialize epoch 0 again: history is immutable (0148:55-58) and Ground of A would remain under B.
- A separate cutover table or service: duplicates drain, retirement and activation. New publisher/activator roles: designed earlier and not kept (MAP-OVERLAY-1c:178-186).
- Relax the digest checks of the features in section 1: hides the mismatch. Wipe the database: loses durable value.
- Add a position pair per release: needs a code change per file and fails when a World skips a release.

## 10. Open decisions (recommendation first)
1. Who publishes: the schema-owner credential, as `projection resync`. Alternative: a new granted role.
2. Held House whose tile set changed but whose items still fit: REFUSE in this version, because installed tiles are never rewritten (M/4251:127-129).
   The accepted minimum (§3.6) covers interior items only, so this is stricter. Alternative: also migrate `game_house_tiles`; larger, separate unit.
3. Native content may change in the same cutover while Houses are held: YES (4505 forbids it today), because a new release normally changes both.
4. House row refresh: step 7 (existing replay). Alternative: inside step 6; no closed window, but kind and rent must then be stored with the job.
5. `world-reset initialize` as an operator command: YES. No deploy document initializes an epoch, and without one neither cutover nor refusal engages.
6. Positions through epoch history: YES. It implements CHAR-POSITION0; without it the cutover loses every saved position.
7. Evidence of B imported before 5234 without keys: refuse by name. Alternative: allow one NULL -> value fill in the immutability trigger.
8. First native-entry -> bundle cutover: out of scope; the database arm stays closed.

## 11. Not proven
Whether Ground rows written under A retire under B's binary (the path takes no map input, WR/ground_retirement.rs:11-16; test 1 decides); step 7 end to end;
publish and activation time on a full-size World; whether any live World already has an epoch row.

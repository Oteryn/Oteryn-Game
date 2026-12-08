# ADM-G18 restore lifecycle

This is the Phase 4 Game wire slice under [ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md), [ADM-02 §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md) and [ADM-03](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md). The [Platform wire ratification](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md) governs transport. Game publishes the closed schemas and [fixtures](fixtures/adm-g18/). Platform and Game require executor integration before enabling these commands in any environment.

| Operation | Version | Kind | Minimum risk | Permission |
| --- | --- | --- | --- | --- |
| `db.migrations.apply` | 1 | command | R4 | `game.db.admin` |
| `db.restore` | 1 | command | R4 | `game.db.admin` |
| `player.character.restore` | 1 | command | R4 | `game.player.value.write` |

## R4 controls and result lifecycle

Every request requires the scoped permission, a reason and fresh step-up. An execution also requires a distinct authorized approver with current evidence bound to the approved intent and preview. The dry run reads current evidence and computes effects without changing Game authority. It has its own operation ID and always returns `result: null`. Its successful response contains the existing closed `dry_run_preview` object. The console shows the impact before approval and passes the digest verbatim in execution with a fresh operation ID. The digest is opaque to Platform. Game binds it to the operation and version, environment, exact target, typed intent with `preview_digest` removed, current authoritative fences and the effects displayed. An absent, expired or changed preview fails execution with `ADM_PREVIEW_STALE`. A dry run omits `preview_digest` or supplies null. A supplied execution digest is an unpadded base64url SHA-256 string.

Both database operations use an empty ADM target. In params, `database_id` selects a configured database in the agent's current environment, and `maintenance_window_id` selects an approved window for that database. Both are case-sensitive ASCII IDs of 1–128 characters from `A-Z a-z 0-9 _ -`. Game resolves the full affected scope from its pinned inventory and verifies authority for that whole scope. A world or channel selector cannot narrow a database-wide effect. Host transitions use separately authenticated ADM-03 commands and verified receipts. Admission closure or drain alone does not prove a process stopped. A maintenance window must fence reopening for every affected World and Channel while an effect or its reconciliation is outstanding.

The preview uses the existing `Effect` shape. The primary effect comes first.

| Operation | Primary effect | Further effects |
| --- | --- | --- |
| `db.migrations.apply` | `database_schema`, ID is the database, revisions are the highest applied versions before and after the plan | One `database_migration` per pending migration in execution order. ID is the decimal migration version, before revision is null, and after revision is the embedded checksum in lowercase hex. |
| `db.restore` | `database_recovery`, ID is the database, revisions are the current and planned recovery generations | `restore_reconciliation` for the same database and generation transition, representing the post-cutover Game and Platform gates. The signed request supplies the selected source. |
| `player.character.restore` | `character`, ID is the Character, revisions are the current and projected Character revisions | Changed skill and custody aggregates are included in the approved plan. Use stable Game aggregate IDs or opaque snapshot references for individual effects. |

The digests in the wire fixtures exercise opaque digest echoing. Fixture signatures use the public keys in [test-keys.json](fixtures/adm-g18/test-keys.json).

Long executions send accepted after durable admission, then progress at recorded safe points, then one terminal response. Only a committed success carries its closed result body. The other statuses carry `result: null`. Cancellation can occur before issuance. Once issuance is possible, the owning executor must resolve the effect and retain the terminal evidence. Keep these outcomes distinct:

| Evidence | Meaning |
| --- | --- |
| `NotIssued` | The owner can prove that the effect was never submitted. A pre-effect refusal can be finalized. |
| `ReadFailed` | The owner could not read the authoritative effect record. Keep the operation unresolved. |
| `IssuedUnknown` | Submission may have crossed the irreversible boundary. Reconcile the same effect without issuing it again. |
| `Committed` | The owner has the durable receipt committed with the authoritative effect. Recover the response from that receipt. |

The executor rechecks current permission, scope, owner epoch, approval, request lifetime and operation fences at the effect boundary. The effect and its durable receipt commit together at the owning authority. The retained terminal response is reconstructed from owner evidence if result delivery fails. Expiry after issuance closes new authority and leaves reconciliation active. An authenticated exact replay returns the recorded outcome without another effect. Conflicting reuse of an admitted operation ID returns `ADM_IDEMPOTENCY_CONFLICT`. Platform does not resend an operation ID. A retryable refusal only enables a fresh request after authority has established that the original effect was never issued. Game reconciliation and result delivery retries address the existing operation.

## Database migrations apply

**Params.** Required `database_id` and `maintenance_window_id`. Optional `preview_digest`. Game selects the migration set embedded in the locally pinned build.

**Preview.** Identify the database and current schema, the pinned release, and the ordered pending migration IDs with checksums. Bind the exact plan, applied ledger and current maintenance evidence. The migration owner serializes with the existing SQLx migration writer. Unknown, unsuccessful or checksum-mismatched applied rows refuse the plan. Order pending entries by version. A changed release, schema, plan or maintenance fence invalidates the preview.

**Committed result.** `migration_plan_digest` is the lowercase hexadecimal SHA-256 of the canonical ordered plan of migration versions and checksums. `applied_count` is a uint32. Zero means the verified plan was empty and the receipt records a no-op. Execute only the approved pending migrations and record each applied SQLx ledger entry. The operation requires a transactional batch that can atomically retain the ADM effect receipt with the migration ledger and DDL. Refuse migration plans that cannot meet this boundary. Commit requires the maintenance fence to remain held and the resulting ledger to match the pinned build.

The PostgreSQL owner takes the same database lock as the standalone SQLx migrator, validates applied checksums and stages the pending DDL and SQLx rows in an outer transaction. Game control provisions the window through `admin_g18_maintenance_windows`. The owner binds the signed window to the observed maintenance revisions and locks admission, session and assignment relations against reopening. Migration `3663` checks the window and credential deadline at commit. The ADM caller retains the signed response, audit and GPO-0 effect receipt in that same transaction. Provision this migration through the existing operator migrator before enabling the ADM route.

Enable the route with an `[adm_g18_migrations]` agent configuration containing the pinned `database_id` and an absolute `credential_file` path. The default configuration leaves it off. GPO-0's environment trust currently supports test, pre-production and staging. The environment trust key, explicit operation policy, Game authority grants and global owner epoch must all be provisioned locally. Give both administrators exact grants for the database and window. Scope the agent's operation policy to every World in the database's maintenance plan.

The credential issuer publishes a private agent-owned JSON file containing the migration role's `username` and `password`. The role must be a separate, non-superuser PostgreSQL login with an expiry no more than 30 minutes away and only the privileges its pinned migrations and receipt transactions require. The owner takes the server, database and transport settings from the ordinary agent's pinned PostgreSQL route. Game reads a fresh credential for each preview or execution and closes the elevated session after the transaction. The ordinary transport and receipt reconciliation continue on the normal agent login.

## Database restore

**Params.** Required `database_id`, `maintenance_window_id` and `source`. Optional `preview_digest`. The closed source variants are:

| `source.kind` | Other required members |
| --- | --- |
| `backup` | `backup_manifest_digest` |
| `point_in_time` | `backup_manifest_digest`, `restore_point` |

`backup_manifest_digest` is a lowercase hexadecimal SHA-256 identifying a verified manifest in pinned local staging. `restore_point` is a positive canonical decimal uint64 Unix timestamp in seconds. The point must be within the verified archive coverage rooted at that backup. Resolve staged input through the owning backup service. Requests carry no filesystem path, URL, connection string or process argument.

The host stages a bounded version-1 candidate record in a pinned directory. Its file name is the backup manifest digest followed by `.backup.json` for a logical backup or `.<restore_point>.json` for PITR. Game opens the checked descriptor, verifies the canonical backup metadata digest and database ID, and binds the candidate database name and OID. A PITR candidate must match the requested point within the attested archive range. The record supplies the backup label and historical recovery generation for reconciliation.

**Preview.** Identify the affected database, backup or point, expected predecessor and planned successor recovery generation, scope of admission closure, and reconciliation gates. Bind the verified artifact, archived log coverage, current recovery fence, maintenance window, and current stop and save evidence. Allocate the successor generation only during execution. Restore into a staged destination and keep the active authority fenced. The nonrollback cutover owner must commit the active-authority switch and its restore-effect receipt in one durable decision. The candidate store remains fenced until that decision is readable. ADM, the recovery register, and the effect evidence needed to resolve a crash must survive replacement of the Game PostgreSQL store.

**Committed result.** `restore_event_id` is the canonical UUIDv7 of the Game restore notice, and `new_recovery_generation` is a positive canonical decimal uint64. Terminal success requires the durable restore effect, completion of the Game integrity gates and an authenticated Platform `ACKNOWLEDGED` for the same event and generation. Game repeats the identical restore notice bytes and republishes retained or reconciled command evidence following the [Restore Reconciliation contract](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/OTERYN_V2_GAME_RESTORE_RECONCILIATION_CONTRACT.md). Re-epoch affected projections under their owning resync protocols. Keep admission closed while acknowledgement or a required projection or Store gate is outstanding. An unreachable Platform leaves the operation reconciling. Resume from the retained restore event and durable effect evidence.

ADM-03 defines stop, start, readiness and reconciliation controls. The cutover owner supports verified candidates staged in the active database's PostgreSQL cluster. A separate control database keeps the cutover receipt beyond the lifetime of either Game database. Provision its [receipt schema](../../../../crates/gameplay/durability/src/adm_g18_cutover/receipts.sql) outside Game backup coverage and grant the cutover writer SELECT and INSERT on the receipt table. The writer also needs ownership of the configured Game databases and PostgreSQL CREATEDB permission for the alias switch. Both databases must disallow connections. PostgreSQL refuses rename while a backend or prepared transaction still holds either database. The two renames keep both aliases quarantined and commit with the physical receipt and exact Restore Reconciliation notice bytes. The notice publisher reads that committed receipt and requires the same database OID, recovery event, and recovery generation from an integrity-checked Game authority before calling the Platform mTLS endpoint. The host interlock and reopening workflow still need an ADM production caller.

## Character restore

**Params.** Required `snapshot_manifest_digest`, a lowercase hexadecimal SHA-256 of an immutable, verified Game-owned aggregate snapshot, and `expected_character_revision`, a positive canonical decimal uint64. Optional `preview_digest`. The ADM target requires the Character and its World. Node and account selectors are invalid. Game resolves the current account, World and all applicable Channel assignments under the Character owner.

**Preview.** Identify the Character, the exact snapshot and the current and proposed revisions of the affected aggregate. Bind the current recovery and session-generation fences, admitted content and item definition revisions, the proposed skill and inventory changes, and the item provenance checks. A live session, pending holder, wrong World, missing snapshot or contradictory inventory lineage fails closed. The owner locks the Character root and fences admission before mutating. It repeats the checks under that same fence, including protection from writes or handovers by a previous generation.

**Committed result.** `character_revision` is the resulting positive canonical decimal uint64. `reminted_items` is the uint32 count of new instances. `provenance_digest` is the lowercase hexadecimal SHA-256 binding the committed typed provenance records. Restore Character-owned progression and skills and only inventory proven eligible for recovery by the item authority. Each replacement instance receives a fresh identity, with provenance linking its original item lineage, snapshot and restore operation. The item authority checks the original lineage across snapshots and operations under the same transaction locks. Refuse the aggregate if current lineage cannot rule out duplicate live value, including previous remints, transfers, splits and escrow. Historical item IDs are provenance references. Commit the Character revision, permitted custody changes, new instances, provenance/audit and effect receipt in one transaction. The existing whole-store recovery notice path and account-level assets are outside this Character effect. The offline fence reader compares the World and Character, checks current durable session holders, and binds recovery and lease generations, progression and the current Character-owned custody graph. The mutation owner must reacquire the same recovery, admission, account, Character and custody locks and compare the result to the approved fence.

## Refusals

| Code | Retryable | Condition |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | no | Version unavailable or the operation is disabled in the environment. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_REPLAY` | no | Signer, signature or nonce check failed. |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | no | Effective permission, scope, risk floor, reason, step-up or distinct approval failed. |
| `ADM_AGENT_SUPERSEDED` | no | The owner epoch changed. |
| `ADM_INVALID_PARAMS` | no | Closed params or target violated, or digest supplied on a dry run. |
| `ADM_EXPIRED` | no | Request lifetime failed or its requested maintenance window expired. |
| `ADM_PREVIEW_STALE` | no | Missing, expired or mismatched confirmed preview. |
| `ADM_IDEMPOTENCY_CONFLICT` | no | An operation ID is bound to a different intent. |
| `ADM_TARGET_NOT_FOUND` | no | Authorized target or staged snapshot/backup absent. |
| `ADM_PRECONDITION_FAILED` | no | Authoritative state contradicts a required fence, proof or integrity condition. |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY` | yes | Dependency unavailable or serialization fence busy, with proof of no issuance. |
| `ADM_INTERNAL` | yes, once | Unexpected pre-effect failure, with proof of no issuance. |

## Execution dependencies

GPO-0 owns signer trust and rotation, commit-boundary effect authorization, authoritative R4 approvals, preview digest verification, effect lookup and durable attempt/delivery reconciliation. The migration caller integrates those APIs and requires the environment-scoped opt-in above. Database restore and Character restore remain unadvertised.

Database restore requires the live host maintenance interlock, an authority store outside Game backup coverage, and a production caller that reconciles Platform notice delivery, Store and projection resync. The staged receipt verifier checks the terminal stop receipt against the host owner's held sequence. The current deferred-stage admission API requires signed `params.plan_digest` and `params.plan_expires_at`. The `db.restore` v1 request binds its plan through `preview_digest`.

Character restore requires an authoritative historical snapshot producer and a typed Character/item restore transaction with complete lineage checks and retained provenance. The current custody cut compares the observed Character-owned locations. Before a remint, the item owner must establish the outcomes of missing historical instances across transfers, splits, escrow and previous remints.

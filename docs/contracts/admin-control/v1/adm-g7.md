# ADM-G7 Game backup inventory

This profile uses the completed logical archives from the existing Game
`pg_dump -Fc` job. It covers the local Game database backup spool for one
environment. ADM-01 §6.4 assigns `db.backup.list` to R0 and
`db.backup.run` and `db.backup.verify` to R2. The latter two require the
shared GPO-0 mutation profile before activation. The storage engine choice
between the current tools and pgBackRest remains open.

## db.backup.list v1

| Item | Contract |
| --- | --- |
| Kind and minimum risk | Query, R0 |
| Permission | `game.db.read`, granted for the entire environment's database |
| Target | Empty ADM-01 target, with all target identifiers absent or null |
| Params | Closed object with required integer `limit` in 1–100 |
| Success | `succeeded` with the closed inventory result defined below |
| Dry run | Unsupported for this query. The request must carry `dry_run: false`. |

`result` contains `published_at`, the UTC timestamp of the host inventory
snapshot, and `backups`, at most `limit` entries in descending archive-ID
order. A successful empty inventory has an empty array. For each entry:

| Member | Type and meaning |
| --- | --- |
| `backup_id` | UTC spool stamp in `YYYYMMDDTHHMMSSZ` format, used as the opaque logical archive identifier |
| `created_at` | The same stamp in UTC RFC 3339 form. The spool stamp records the start of the backup job and can be used to calculate age. |
| `size_bytes` | Canonical decimal string containing the positive logical archive size |
| `sha256` | Lowercase 64-digit hex SHA-256 of the published logical archive bytes |
| `restore_test` | Null when no completed test is known for those exact bytes. Otherwise a closed object with enum `status` (`passed` or `failed`) and UTC RFC 3339 `completed_at`. |

The host publishes an atomic, bounded JSON snapshot. The agent reads only
that metadata using a local configured path. It has no access to the backup
spool, database credentials for backup, the host supervisor, or Docker
through this profile. A row identifies a completed `daily/<stamp>/game.dump`
from the [Oracle Game backup producer]. The scope includes the whole
logical Game database in the selected environment. Requests that identify a
World, node, account or character are invalid. A World-scoped grant cannot
disclose cluster-wide backup metadata.

### Refusals and replay

| Code | Retryable | Condition |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | No | Wrong version or inventory route absent from the configured catalog |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | No | ADM-01 signer or signature failure |
| `ADM_INVALID_PARAMS` | No | Closed request, limit, target or dry-run violation |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING`, `ADM_PREVIEW_STALE` | No | ADM-01 permission, risk or policy-raised control check refused |
| `ADM_REPLAY` | No | The delivery nonce was already consumed |
| `ADM_IDEMPOTENCY_CONFLICT` | No | The same operation ID carries a different binding |
| `ADM_EXPIRED` | No | The signed window ended before the successful read could be retained |
| `ADM_TARGET_UNAVAILABLE` | Yes | The host inventory is absent, unreadable or malformed, or the retained result could not be resolved |
| `ADM_LIMIT_EXCEEDED` | No | The published snapshot exceeds 65,536 bytes |
| `ADM_BUSY`, `ADM_INTERNAL` | Yes | A local snapshot read is in progress or the agent encountered an internal failure |

Terminal refusals carry null `result` and null `dry_run_preview`. The read
has no mutation or preview effect. Game admits the read under the current
local catalog and policy and commits the successful signed read receipt with
its audit row. During the signed window, identical ID and intent with an
unused nonce returns the same retained receipt, including after snapshot
replacement. ADM delivery recovery uses the existing journal and original
signed result. Platform never resends the operation ID. An unresolved
receipt commit stays unresolved pending authoritative lookup.

### Host publication and restore test

On the Oracle backup host, run the Game-owned
[`game-backup-inventory.py`](../../../../deploy/oracle/game-backup-inventory.py)
after the deployed backup job. Give it `--spool` pointing at the host's
Game backup volume containing `daily/`, and `--catalog` pointing at the
agent-visible metadata file. Prepare the destination directory as
host-owner writable with its group inherited and readable by the admin
agent. The publisher records up to the newest 100 completed archives.
`--limit` can cap the number hashed per invocation. Publication is atomic
and serializes with other publishers of the same file.

A host operator or host scheduler can pass `--restore-test` to test the
newest complete logical archive before publishing. This job uses the
preloaded PostgreSQL image pinned by the existing offsite verification.
It streams the selected archive into a networkless, non-root container,
creates a disposable PostgreSQL cluster on bounded tmpfs, restores the
archive with `pg_restore --exit-on-error`, and checks for a successful
Game SQLx migration in the restored database. A restore or probe failure
publishes `failed` and exits nonzero. Failure to start the test, timeout or
an archive changed during the job leaves the prior catalog intact.
A later inventory publication carries the last test outcome only while the
archive ID and checksum match. This host job requires 4 GiB of tmpfs
capacity within a 6 GiB container memory limit and uses a 30-minute
container deadline. It publishes metadata only.

### Enablement

Omit `db.backup.list` from the agent policy for the pinned Platform receiver.
Keep its v1 advertisement disabled until the Platform catalogue supports
that operation and version. Configuring the inventory and policy entry below
causes the pin to reject the entire `/hello` with `400 ADM_UNKNOWN_OPERATION`.
The agent exits startup before polling.
[Platform catalogue phase-2 names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other hello names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
· [HTTP error](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L142-L144)

The agent defaults to no backup inventory. Once the Platform catalogue and
closed result schema support the operation, publish the snapshot for the
specific environment to a trusted local directory where only the host
producer can write, give the agent read access solely to the
metadata, and configure `[backup_inventory].catalog_path` with its absolute
path. Also add a `[operations."db.backup.list"]` policy entry with
`min_risk_class = "R0"`, `allowed_permissions = ["game.db.read"]` and
`worlds = []`. GPO-0 owns the per-environment signer trust, result key and
delivery-bound acknowledgment profile. Apply that trust profile before
enabling this route.

[Oracle Game backup producer]: https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/deploy/oracle/game-backup.py

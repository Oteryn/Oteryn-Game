# Oteryn analytics worker

The worker polls the ADM-G8 Game telemetry spool and commits a private
pseudonymous fact store in a separate PostgreSQL database. Its input is
[spool v1](../../../docs/contracts/admin-analytics/spool-v1.md). The worker
accepts session starts and ends, deaths and level changes. It records
unsupported and invalid observations in the checkpoint and advances past
them. The worker surfaces a missing source sequence as `SourceGap` and stops
before acknowledging any part of that batch. Investigate the two databases'
restore or retention history before resuming.

## Provisioning for integration

1. Apply Game migration 3669 with the Game migrations. Game producers use
   the existing runtime role to execute the spool registration and append
   functions.
2. Provision PostgreSQL 18 database `oteryn_analytics`. Apply
   [foundation.sql](migrations/foundation.sql) there once, as its provisioning
   owner, in a transaction (for example `psql -X --single-transaction -v
   ON_ERROR_STOP=1 -f migrations/foundation.sql` while connected to that
   database). Apply later analytics-only migrations to this database.
3. Give the worker two distinct least-privilege logins. The Game login inherits
   `oteryn_game_analytics_spool_reader`. The analytics login inherits
   `oteryn_analytics_writer`. A diagnostics reader can inherit
   `oteryn_analytics_reader` for `analytics_rollup.ingestion_progress`.
   Reserve `oteryn_analytics_curated` for future curated views. Neither login
   needs application authority, the Game admin role, or a superuser credential.
4. Run `oteryn-analytics-worker` under a supervisor with
   `OTERYN_ANALYTICS_GAME_URL`, `OTERYN_ANALYTICS_DATABASE_URL`,
   `OTERYN_ANALYTICS_EPOCH` (positive decimal integer), and
   `OTERYN_ANALYTICS_KEY_FILE` (service-readable file containing exactly
   32 random bytes). Errors print the failure class and, for PostgreSQL
   errors, the SQLSTATE if available. Monitor checkpoint progress and
   alert when a live producer's observed minute frontier is over five
   minutes behind, including a missing frontier.

## Privacy and replay

The worker HMACs an operational actor ID under the current epoch key and a
purpose label for account or character. The issue function returns the UUIDv7
bound to that private token, creating it atomically if needed. The worker can
execute issuance. Reader, writer and curated roles cannot read the identity map.
A purpose-authorized re-link procedure and its audit are ADM-G15 work.
Session pairing uses a separate HMAC label and binds stream, GameSessionId,
generation and character. The raw GameSessionId and the fence do not enter
ordinary analytics facts.

Run one worker per Game database and analytics database pair. Batches are at
most 1,000 rows. A batch's receipts, facts, loss counts and checkpoint commit
together in the analytics database. The Game acknowledgement runs after that
commit. A lost acknowledgement causes a retry from the durable checkpoint.
A replay of a previously processed event can advance the transport checkpoint
without repeating its fact. An event ID with a different envelope digest is
counted as invalid.

Before changing the epoch, stop emission and close and drain the old streams
with the old worker. Verify their checkpoints and acknowledgements at the last
source sequence, stop the old worker, install a fresh key and increment the
epoch. Producers resume with new stream IDs. An old unclosed stream blocks
rotation until its remaining observations have been accounted for. An existing
epoch rejects a different key. The privacy policy owns the production rotation
interval and any approved exception for abandoned streams.

## Delivery boundary

This integration slice provides the Game spool, checkpointed worker, identity
issuance and session, death and level facts. Production collection requires
producer integration, an approved privacy epoch and retention profile, raw
spool/fact/mapping expiry and legal hold handling. Current facts use indexed
tables. Daily partition maintenance and retention are pending.

Item, currency and market ingestion need purpose-approved durable feeds and
their own consumer checkpoints. Existing item and market retention profiles
limit use to proof and reconciliation. ADM-G9 supplies session, death and
level events. ADM-G14 supplies further telemetry and its fact consumers.
Activity rollups need per-world source coverage with explicit missing-stream
and loss semantics. Activity queries need a new schema revision and Platform
pins alongside the existing economy query variants. This slice does not
activate the worker or change the ADM operation catalog.

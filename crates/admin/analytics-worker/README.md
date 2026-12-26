# Oteryn analytics worker

The worker polls the ADM-G8 Game telemetry spool and commits a private
pseudonymous fact store in a separate PostgreSQL database. Its input is
[spool v1](../../../docs/contracts/admin-analytics/spool-v1.md). The worker
accepts session starts and ends, deaths and level changes, and the kills and
loot drops that a producer counted per minute. It records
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

## Rollups and retention

After the foundation, apply `economy.sql`, `telemetry_partitions.sql`,
`activity.sql`, `retention.sql` and `loot.sql`, in that order, each in a
transaction. Stop the previous worker while upgrading. Apply `loot.sql` and
start this worker before a Game node that counts kills and loot runs with
`OTERYN_ANALYTICS_SPOOL_ENABLED=1`; an older worker counts those events as
unsupported and drops them. The worker processes telemetry and
durable economy facts, refreshes dirty World/day rollups and runs expiry at the
end of a spool sweep. Eligible fact days are partitioned on demand. Ordinary
retention is 90 UTC days for telemetry and 400 UTC days for economy facts.
Minute rollups expire after seven UTC days, hourly rollups after 400 UTC days,
and daily rollups retain aggregate counts and sums. Holds are placed and
released by the analytics provisioning owner in
`analytics_private.legal_hold`. Retention preserves rows intersecting a
live hold, and preserves the pseudonym map while a retained fact uses it.

`analytics_rollup.creature_kills` and `analytics_rollup.loot_drops` hold the
kills and the dropped units per World, UTC day, creature and item, also of
loot that nobody took. They are read through the reader login, for example
`SELECT item_key, sum(units) FROM analytics_rollup.loot_drops WHERE world_id =
$1 AND day_ms >= $2 GROUP BY item_key`. The counts keep no raw facts. A crash
of a node loses at most the counts that it had not sent, about two minutes.

The Game control role starts prospective economy coverage by recording
`enabled_from` in `game_analytics_spool.economy_capture` after the source
projection is approved. The feed derives item custody deltas, gold movement
entries and executed Market trades in the authoritative transaction. Market
settlements use one identifier across buyer and seller history. The feed
carries no account, character, custody or counterparty identity. An
acknowledgement names committed records explicitly, including records whose
sequence was allocated before a faster transaction made a later record
visible. There is no reconstruction of pre-activation history.

The agent must have a separate `oteryn_analytics_reader` login configured by
`OTERYN_ADMIN_ANALYTICS_READER_URL`. Set `OTERYN_ADMIN_ACTIVITY_V2=1` after the
Platform consumer supports both new advertisements. Authorize the two
operations with scoped `game.analytics.read` rules. The Activity executor
reads aggregates through the read-only login. See the
[Activity wire contract](../../../docs/contracts/admin-control/activity-v2/README.md).

ADM-G9 supplies session, death and level events. ADM-G14 supplies further
telemetry. The production retention policy and Platform advertisement remain
deployment decisions.

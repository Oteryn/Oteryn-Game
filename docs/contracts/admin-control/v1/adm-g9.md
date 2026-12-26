# ADM-G9 death and progression observation source

The [ADM-G8 spool v1 contract](https://github.com/Oteryn/Oteryn-Game/blob/31152cd4138432706454077c5ba6bf01193db108/docs/contracts/admin-analytics/spool-v1.md)
defines the envelope, stream ordering, retry keys, and drop counters. ADM-G9
offers `PLAYER_DIED` after a fresh runtime death commit and `LEVEL_CHANGED`
when the same receipt records a level decrease. Missing source provenance
maps to the contract's `OTHER` cause. Both envelopes carry the account proven
by the death transaction, the committed Character and the exact fenced
GameSession and connection generation.

The existing death writer commits its effect and receipt together. Dispatch
offers observations after commit. Exact receipt replay, conflicting reuse,
stale generation, failed reads and unknown commit acknowledgement produce
no observation. A later death-item projection failure leaves the earlier
observation valid. The stream scope checks node, World and Channel separately.

Set `OTERYN_ANALYTICS_SPOOL_ENABLED=1` in an environment that has applied
ADM-G8 migration 3669. The producer is off by default. A stream admits at most
1,024 queued observations, each at most 4 KiB encoded. The nonblocking offer
counts `queue_full` on overflow and `publish_failed` on a failed envelope
or closed receiver.

The publisher registers the stream with the node's runtime database role on
a separate single-connection pool. It appends FIFO batches of up to 1,000
events with local counters. It retries an unconfirmed append once with the
same event values and counts abandoned batches as `publish_failed`.
The kills and the dropped loot are counted in memory per UTC minute, at most
4,096 different counts at a time. With the heartbeat the publisher sends the
minutes that are over as `CREATURE_KILL_AGG` and `LOOT_DROP_AGG`, and at an
orderly end the open minute too. A count that finds no room is counted as
`queue_full`.
PostgreSQL owns capacity rejection and its `spool_full` counter. Registration
and append each have a two-second timeout per attempt. An idle publisher
sends a heartbeat every minute. On orderly shutdown the node allows up to ten
seconds to drain the queue and attempt an empty close. Watermarks remain
unset while the source coverage is incomplete.

Pinned examples follow the G8 envelope. [PLAYER_DIED](fixtures/adm-g9/player-died.json)
[LEVEL_CHANGED](fixtures/adm-g9/level-changed.json)
[CREATURE_KILL_AGG](fixtures/adm-g9/creature-kill-agg.json)
[LOOT_DROP_AGG](fixtures/adm-g9/loot-drop-agg.json)

Session start, session end and XP-driven levels need their own producer
boundaries. There is no ADM operation or host action in this observation path.
GPO-0 is independent of this source.

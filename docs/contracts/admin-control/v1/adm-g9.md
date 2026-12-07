# ADM-G9 death and progression observation source

The [ADM-G8 spool v1 contract](https://github.com/Oteryn/Oteryn-Game/blob/b473b316adae9cb19c6b2ef19aad896f23e472f8/docs/contracts/admin-analytics/spool-v1.md)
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

The node can supply a bounded producer when ADM-G8's adapter is configured.
The default composition leaves it absent. A stream admits at most 1,024 queued
observations, each at most 4 KiB encoded. The offer is nonblocking. Overflow
increments `queue_full`. A failed envelope or closed receiver increments
`publish_failed`. The adapter takes the immutable FIFO entries and submits
the cumulative local counters. ADM-G8 owns Game database spool capacity,
append/acknowledgement, retries, and the analytics consumer.

Pinned examples follow the G8 envelope. [PLAYER_DIED](fixtures/adm-g9/player-died.json)
[LEVEL_CHANGED](fixtures/adm-g9/level-changed.json)

Session start, session end and XP-driven levels need their own producer
boundaries. There is no ADM operation or host action in this observation path.
GPO-0 is independent of this source.

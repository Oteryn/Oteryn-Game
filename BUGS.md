# E08

- **NOT FIXED** — `crates/gameplay/dispatch/src/gameplay_transport/depot_search.rs:195`. With 3 depot, 4 stash and 2 Inbox units, the requested single Retrieve All returned `Retrieved(4)` in PostgreSQL, where the draft expected `Retrieved(9)`. The v1 contract gives the stash balance and the depot/Inbox batch separate durable owners and immutable receipts. Moving all three sources in one command with a recoverable aggregate result requires a shared durable transaction and receipt contract across the stash and item-loop mechanics. The branch tests both existing batches and their custody changes.

- **FIXED** — `crates/client-ui/src/features/0153-depot-search/protocol.rs:69`. After an accepted capacity refusal, the mixed result should retain depot 3 and Inbox 2 and show the capacity message. The captured-reply regression failed with an empty result list before the fix and passed afterward. Fix commit `481af72179db145e4bf7b0923d685ea948417fcd`.

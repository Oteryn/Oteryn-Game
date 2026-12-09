# Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` (staging).

## f-m02

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs` checks the live controller again after approach pacing so a superseded transport cannot retry the queued action. On PostgreSQL, `new_generation_fences_pending_door_use_during_the_retry_cooldown` reported `Committed` before the fix and verified `TooFar` with an unchanged door after the fix.
- Reverted fixes and tests — none.
- Open bugs — none recorded for M02.
- Validation — 13 new PostgreSQL cases, 2 client replays, 29 existing unit tests and 6 existing PostgreSQL cases passed. The all-targets check passed for dispatch and client. The existing PostgreSQL fixture now binds the durable lease for every scenario. To fit the local memory limit, the existing unit tests were temporarily mounted alongside their support in a smaller test shard. The mount changes were restored after the run.

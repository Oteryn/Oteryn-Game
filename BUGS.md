# W01b

- **NOT FIXED.** A connected observer should receive the spawn warning before the successor enters view. The carrier only appends the cell to `SpawnDriveReport.warnings`, and the respawn job discards that report after checking success (`crates/gameplay/entities/src/carrier.rs:1726`, `crates/gameplay/entities/src/carrier/spawn_realization.rs:431`, `crates/gameplay/monster-ai/src/monster_owner_cycle/respawn_job.rs:90`). The client has no spawn-warning frame to replay. Publishing one requires a wire change or integration with the presentation mechanic, outside this task's fix scope.

# Unique source-function coverage after tests

Measured each owned package with `cargo llvm-cov --locked -p <package> --lcov --output-path /tmp/after.lcov` and retained each export before the next run. Also measured task-supervisor with `RUSTFLAGS='--cfg tokio_unstable'` and `--features diagnostics`. Used the same source-declaration counts as [the baseline](covp3-before.md).

| Crate | Before | After | After excluding dead declarations | Tests added |
| --- | ---: | ---: | ---: | ---: |
| client-simulation | 17/32 (53.13%) | 31/32 (96.88%) | 31/31 (100%) | 4 |
| client-domain | 2/5 (40.00%) | 4/5 (80.00%) | 4/4 (100%) | 2 |
| task-supervisor | 34/38 (89.47%) | 38/38 (100%) | 38/38 (100%) | 1 |

The task-supervisor default configuration went from 32/36 to 36/36. The combined count includes both diagnostics-only spawn implementations. The click-walk tests use the public paced API and real state machine. Existing workspace consumers of `ClickWalk` are the input tests in `apps/client/src/input.rs`. The client runtime uses server target walking for ground clicks.

## Dead code (2 functions)

- `crates/client-simulation/src/lib.rs:19 <SimulationError as Display>::fmt`. A workspace search for `SimulationError`, `ClientSimulation`, and the callers of `apply` found no display formatting of this error. The synthetic client harness propagates it into the boxed error returned from Rust `main`, whose termination reporting uses `Debug`.
- `crates/client-domain/src/movement.rs:19 StepDir::is_diagonal`. A workspace search for `is_diagonal` and the client-domain `StepDir` imports found calls on protocol and gameplay direction types only.

## Unreachable (1 error arm)

- `crates/task-supervisor/src/lib.rs:63 spawn_named`, diagnostics async spawn error. Tokio's `Builder::spawn` returns `Ok(join_handle)` on both future-size paths. Calling it outside a runtime panics inside the spawn API before any `Err` can reach this arm. See `vendor/tokio-1.53.1/src/task/builder.rs:87`. The function itself is covered.

## Bugs found

None in the tested cases.

## Red proof

Each named integration test was run in isolation with `cargo test --locked -p <package> --test <target> -- --exact <test>`. Each mutation compiled and failed the expected outcome assertion. After restoration, all seven new tests passed in the coverage runs.

| Test | Temporary change | Observed failure |
| --- | --- | --- |
| `a_new_projection_starts_empty_at_revision_zero_in_its_session` | Initialize the projection revision to 1. | Revision was 1 instead of 0. |
| `entity_references_keep_distinct_entities_addressable` | Discard the upper 32 bits of entity IDs. | The keys collided and the map held one entity instead of two. |
| `embedded_step_speeds_round_up_to_a_server_beat` | Round the step duration down to the previous beat. | The 550 ms step took 500 ms. |
| `a_paced_walk_waits_for_acknowledgement_and_pacing_then_stops_on_refusal` | Use zero delay after a successful step. | The next north step became available 1 ms before its deadline. |
| `cancelling_an_in_flight_walk_prevents_a_follow_up_after_the_acknowledgement` | Leave the walk goal intact on cancellation. | An east step was emitted after acknowledging the cancelled move. |
| `continuing_a_walk_preserves_the_visual_position_and_uses_the_new_step_duration` | Clear the carried offset. Separately, return a zero duration. | The starting offset became `[0, -32]` instead of `[-16, -32]`. The duration became 0 ms instead of 600 ms. |
| `the_process_watchdog_reports_missing_heartbeats_while_tasks_keep_their_outputs` | Independently suppress watchdog startup, enable heartbeat tracking for lifecycle tasks, disable heartbeat tracking for heartbeat tasks, and panic instead of returning the preserved output. | The mutations yielded zero stalls, two stalls, zero stalls, and a failed join outcome assertion, respectively. |

Workspace formatting and locked Clippy on all targets of the three owned packages passed with warnings denied.

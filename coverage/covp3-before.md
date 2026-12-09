# Unique source-function coverage before tests

Base commit `1884bdb4911d30b20dd57b00f0ceea404d67f0b7`.

Ran `cargo llvm-cov --locked -p <package> --lcov --output-path /tmp/before.lcov` separately for each package and retained each LCOV export before the next run. Also measured the task-supervisor diagnostics configuration with `RUSTFLAGS='--cfg tokio_unstable'` and `--features diagnostics`.

Counts use one entry per hand-written function declaration in the owned library sources. LCOV symbols were Rust-demangled and matched to source declarations. Generic instantiations and duplicate symbols count once. Async functions use the body execution count when available. Tests, derives, macro expansions, and anonymous closures have no separate entries. Distinct diagnostics implementations have distinct declaration lines.

## Uncovered functions

## client-simulation (17/32)

- `crates/client-simulation/src/lib.rs:19 <oteryn_client_simulation::SimulationError as core::fmt::Display>::fmt`
- `crates/client-simulation/src/movement.rs:23 <oteryn_client_simulation::movement::StepSpeedTable>::parse`
- `crates/client-simulation/src/movement.rs:40 <oteryn_client_simulation::movement::StepSpeedTable>::embedded`
- `crates/client-simulation/src/movement.rs:47 <oteryn_client_simulation::movement::StepSpeedTable>::step_duration`
- `crates/client-simulation/src/movement.rs:64 oteryn_client_simulation::movement::step_toward`
- `crates/client-simulation/src/movement.rs:88 <oteryn_client_simulation::movement::ClickWalk>::new`
- `crates/client-simulation/src/movement.rs:96 <oteryn_client_simulation::movement::ClickWalk>::goal`
- `crates/client-simulation/src/movement.rs:99 <oteryn_client_simulation::movement::ClickWalk>::set_goal`
- `crates/client-simulation/src/movement.rs:102 <oteryn_client_simulation::movement::ClickWalk>::cancel`
- `crates/client-simulation/src/movement.rs:105 <oteryn_client_simulation::movement::ClickWalk>::next_step`
- `crates/client-simulation/src/movement.rs:116 <oteryn_client_simulation::movement::ClickWalk>::on_result`
- `crates/client-simulation/src/movement.rs:122 <oteryn_client_simulation::movement::ClickWalk>::next_paced_step`
- `crates/client-simulation/src/movement.rs:129 <oteryn_client_simulation::movement::ClickWalk>::on_paced_result`
- `crates/client-simulation/src/walk.rs:38 <oteryn_client_simulation::walk::Glide>::continuing`
- `crates/client-simulation/src/walk.rs:46 <oteryn_client_simulation::walk::Glide>::duration`

## client-domain (2/5)

- `crates/client-domain/src/lib.rs:13 <oteryn_client_domain::ClientEntityRef>::new`
- `crates/client-domain/src/lib.rs:41 <oteryn_client_domain::ClientWorldProjection>::empty`
- `crates/client-domain/src/movement.rs:19 <oteryn_client_domain::movement::StepDir>::is_diagonal`

## task-supervisor (34/38)

- `crates/task-supervisor/src/lib.rs:25 oteryn_task_supervisor::start_watchdog`
- `crates/task-supervisor/src/lib.rs:92 oteryn_task_supervisor::spawn_lifecycle_supervised`
- `crates/task-supervisor/src/lib.rs:107 oteryn_task_supervisor::spawn_supervised_with_heartbeat`
- `crates/task-supervisor/src/lib.rs:530 <oteryn_task_supervisor::TaskGuard>::run_preserving`


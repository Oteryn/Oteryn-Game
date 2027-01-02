# Auto-mounted dispatch PostgreSQL tests

`crates/gameplay/dispatch/build.rs` mounts every `*.rs` file in this directory into
`gameplay_transport::monk_save::postgres_tests` (`include!` in
`monk_save_postgres_tests.rs`), sorted by name, as `mod <file stem>;`.

A new mechanic's live-dispatch PostgreSQL test goes here as one new file instead of
another `#[path] mod` line in `monk_save_postgres_tests.rs`, the shared list every
mechanic used to edit. The module is a sibling of `fixture`, `fresh_fixture` and the
other explicit mounts, so `super::fixture` keeps resolving. A test that needs routed
PostgreSQL returns early when no admin URL is configured.

Put new shared fixtures in test-free modules under `support/` so every shard can
use them. Keep cross-entry dependencies in support or the parent fixtures.

`OTERYN_DISPATCH_PG_SHARD=k/n` selects one group of entries by source size: the
entries themselves plus the support modules they reach. A shard mounts only those
support modules, and entries which share a large support group stay together.
Shard 1 runs the unit tests and the remaining primary-only PostgreSQL tests in
`monk_save_postgres_tests.rs` and its explicit modules. With
`OTERYN_DISPATCH_PG_UNITS=separate`, all auto-mounted entries run on shards 2
through n. Leaving `OTERYN_DISPATCH_PG_SHARD` unset mounts the complete suite.
Run `python3 tools/repository/check_dispatch_pg_shards.py 3`
from the repository root to check coverage and measure the mounted sources.

The value command inventory lives in `tests/value_commands.tsv` relative to the
dispatch crate. Run `cargo test -p oteryn-gameplay-dispatch --lib value_command_guard`
with the shard selector unset to validate the whole inventory. The guard checks
the production mechanic manifests and handwritten ingress routes. It accounts for
the shared training write path, which runs before mechanic dispatch.
Each coverage case is a plain Rust test in a module named after its command,
with a compile-time assertion for the wire ID. Each PostgreSQL mount with
coverage also declares a `value_command_guard` test so the fast archive runs
the guard on the shard that compiles the cases. The guard uses the build's
mount list and the compiled test harness to verify that each local case is
runnable. Shared command IDs can have additional pending payload variants.

The `antidup` support module uses a fresh fixture database for each scenario
phase. It reads the live item instances, attributes and Game-owned balances in
one PostgreSQL snapshot. Coin balances live in Platform. The Store dispatch
fixture checks its Platform test double's debit and delivery receipt separately.
For an interrupted write, the fixture holds a PostgreSQL table lock until the
command is blocked, drops the serving future, then terminates the blocked
backend before it releases the lock. For a competing-session phase, the fixture
prepares the contender before the incumbent acquires its claims. After the value
operation reaches its write, the fixture starts the independent admission commit
and releases the lock concurrently. A successful case emits
`ANTIDUP_EXECUTED` after its assertions. A route-less invocation emits no marker.

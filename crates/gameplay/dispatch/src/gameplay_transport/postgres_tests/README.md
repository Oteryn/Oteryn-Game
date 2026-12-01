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

`OTERYN_DISPATCH_PG_SHARD=k/n` selects one group of entries by source size.
The explicit PostgreSQL tests run in shard 1. Leaving the variable unset mounts
the complete suite. Run `python3 tools/repository/check_dispatch_pg_shards.py 3`
from the repository root to check coverage and measure the mounted sources.

The value command inventory lives in `tests/value_commands.tsv` relative to the
dispatch crate. Its `value_command_guard` test checks every command ID in the
production mechanic manifests and reports pending coverage. Command IDs shared
by multiple payload variants can have additional pending suboperations.

The `antidup` support module uses a fresh fixture database for each scenario
phase. It reads the live item instances, attributes and Game-owned balances in
one PostgreSQL snapshot. Coin balances live in Platform. The Store dispatch
fixture checks its Platform test double's debit and delivery receipt separately.
For an interrupted write, the fixture holds a PostgreSQL table lock until the
command is blocked, drops the serving future, then terminates the blocked
backend before it releases the lock. A successful case emits
`ANTIDUP_EXECUTED` after its assertions. A route-less invocation emits no marker.

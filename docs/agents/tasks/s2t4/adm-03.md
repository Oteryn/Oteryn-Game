# ADM-03 host lifecycle executors

Lane of sprint S2 on staging `f807b679a4a6cdae64dd37fcef5c09265601fc8d`, branch
`claude/happy-davinci-ijz3wy-s2adm03`. S2 lands it in a train. Production stays
refused with `ADM_FORBIDDEN` for every verb.

| Verb | State | Executor |
| --- | --- | --- |
| `status`, `start` | done before; `start` now also takes a staged successor launch | `host_lifecycle/plan.rs`, `host_lifecycle/transition.rs` |
| `stop`, `restart`, `deploy` | PARTIAL: no runtime path issues the drain receipt | `host_lifecycle.rs`, `transition.rs`, `store.rs` |
| `apply-nodespec`, `install-cert` | PARTIAL: no shipped game unit reads the selections | `configuration.rs`, `pointer.rs` |
| `provision-node` | slice done; no real host run | `provision.rs` |
| `clear-reconciliation` | slice done; no real host run | `plan.rs`, `journal.rs` |
| ADM-01 delegation | PARTIAL: no ADM-01 path issues one | `delegation.rs` |

Paths outside the packet's list, needed by the verbs: migrations
`5200_admin_host_transition_evidence.sql` and `5201_admin_host_delegations.sql`
in `apps/game-server/migrations`, and the lock file for `rustls` and `rcgen` (test only),
both already workspace dependencies.

## Decisions taken inside the contract

- `reconciliation_id` is the audit ID of the failed entry. `evidence_digest` is
  the expected revision of a status preview made after it.
- A release with any migration scope other than `none` is refused.
- The nodespec allowlist is installed configuration and is empty by default.
- `chain.pem` must include its trust anchor.

## Open owner decisions

1. Which operation issues the drain receipt, and who approves the ADM-01 parent?
   `world.restart` is R3 and `node.drain` R2, but approvals exist only for R4.
2. Who applies and attests a migration for a deploy that needs one?
3. Which nodespec keys may change, and does the game unit take its configuration
   and certificate from `activation`?
4. Who checks `image_digest`, which a native package cannot prove?

## Validation

- `cargo fmt --all --check`: pass
- `cargo build --offline --locked -p oteryn-admin-agent`: pass, no warnings
- `cargo test --offline -p oteryn-admin-agent`: pass, 274 library tests. The PostgreSQL
  cases return early without a database, so they prove nothing here.
- `cargo test --offline -p oteryn-admin-contracts`: pass
- `python3 deploy/admin-host-lifecycle/smoke-postgres-socket.py --dry-run`: pass
- `python tools/agents/validate_governance.py`: pass
- `python -m unittest discover -s tools/agents/tests`: 5 failures in the `test_gpo0_*`
  modules, the same 5 on the base commit
- Not run: Clippy, the PostgreSQL cases, migrations 5200 and 5201 on a server,
  the architecture check, any run with a real systemd unit

To run on the PC or in CI: the agent library tests with
`OTERYN_TEST_POSTGRES_ADMIN_URL` and `REQUIRE_ADMIN_PG=1`. The new cases are in
`crates/admin/agent/src/tests/postgres/host_lifecycle_evidence.rs`.

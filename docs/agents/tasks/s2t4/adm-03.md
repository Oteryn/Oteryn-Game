# ADM-03 host lifecycle executors

Lane of sprint S2 on staging `f807b679a4a6cdae64dd37fcef5c09265601fc8d`, branch
`claude/happy-davinci-ijz3wy-s2adm03`. S2 lands it in a train. Production stays
refused with `ADM_FORBIDDEN` for every verb.

| Verb | State | Executor |
| --- | --- | --- |
| `status`, `start` | done before; `start` now also takes a staged successor launch | `host_lifecycle/plan.rs`, `host_lifecycle/transition.rs` |
| `stop`, `restart`, `deploy` | PARTIAL: no runtime path issues the drain receipt | `host_lifecycle.rs`, `transition.rs`, `store.rs` |
| `apply-nodespec`, `install-cert` | slice done; the game unit reads the selections; no real host run | `configuration.rs`, `pointer.rs` |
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
- A deploy records the pair it leaves and the pair it selects (`planned`) in the
  journal before it stops the node. The safe point is `after-switch` as soon as both
  links moved, also when the launch is then refused.
- The database confirms the digest of the staged launch secret before the stop
  (`host_successor_accepts` in migration 5200). The secret never leaves the host.

## Owner decisions (2026-12-21, test/staging only)

1. The game runtime issues the drain receipt when `world.save_now` commits after a
   committed drain. Staging policy sets `min_risk_class = R4` for `world.restart`
   and `node.drain`; the host action keeps its own approval. One person may give
   both approvals, but never the requester of either.
2. ADM-03 keeps refusing a release with a migration scope other than `none`; such
   releases use the existing operator deploy. A later design covers stop, migrate,
   start.
3. The game unit reads binary, launch authorization, configuration and certificate
   from `activation/`. The staging nodespec allowlist is `listener.max_connections`,
   `listener.entry_deadline_ms` and `boot.pass_deadline_ms` only: no database,
   identity, Platform or file-path key.
4. The release-signing pipeline checks `image_digest`. The host records it as
   provenance and relies on `package_digest`.
5. `deploy` switches the content, map and World bundle pins of `node.toml` together
   with the release. The package carries them in `nodespec/content.toml`; the
   allowlist of decision 3 is unchanged. Implemented.
6. A `rollback` may run from a proven stopped unit without a drain receipt
   (`drain_receipt` null). An open reconciliation must be cleared first. Implemented.

## Follow-up, not implemented

- Decision 3 is implemented by `deploy/admin-host-lifecycle/oteryn-game-server.service`
  and the README. Still open: a run of the real Game server and the supervisor on a
  staging host.
- No build step writes `nodespec/content.toml` or assembles a release package yet.
- Outside this lane: `deploy/synology-game/node.toml.template` sets
  `database.holder_slot` twice, so a filled copy is not valid TOML.
- Decision 1: runtime drain, save and receipt; the R4 policy and an end-to-end
  `world.restart` at R4; the delegation call.
- To design with decision 1: how the receipt digest returns to the console and the
  ops signer, and fitting countdown, drain, save and the second approval into the
  30-minute approval window.

## Validation

- `cargo fmt --all --check`: pass
- `cargo build --offline --locked -p oteryn-admin-agent`: pass, no warnings
- `cargo test --offline -p oteryn-admin-agent`: pass, 288 library tests. The PostgreSQL
  cases return early without a database, so they prove nothing here.
- `cargo test --offline -p oteryn-admin-contracts`: pass
- `python3 deploy/admin-host-lifecycle/smoke-postgres-socket.py --dry-run`: pass
- `python3 deploy/admin-host-lifecycle/test_stage_release.py`: pass, 5 tests. No CI job
  runs it. The host's own verifier and pin check also accepted one package, made with
  a small test World bundle and a stand-in executable
- `python tools/agents/validate_governance.py`: pass
- `python -m unittest discover -s tools/agents/tests`: 5 failures in the `test_gpo0_*`
  modules, the same 5 on the base commit
- Game unit in an isolated Ubuntu 24.04 container with systemd 255, with a stand-in
  executable that uses the node's `secure_file` checks: start, stop and restart with
  switched selections pass; a missing certificate or NPC pin ends in `failed`
- Not run: `stage_release.py` with a real Game build and World bundle, Clippy, the PostgreSQL cases, migrations 5200 and 5201 on a server,
  the architecture check, the supervisor or the Game server under systemd

To run on the PC or in CI: the agent library tests with
`OTERYN_TEST_POSTGRES_ADMIN_URL` and `REQUIRE_ADMIN_PG=1`. The new cases are in
`crates/admin/agent/src/tests/postgres/host_lifecycle_evidence.rs`.

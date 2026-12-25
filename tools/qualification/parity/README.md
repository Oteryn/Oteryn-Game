# Gameplay qualification inventory

The architecture check reads these inputs during the normal Rust policy gate.
Each detector also runs as a Rust test in `oteryn-architecture-check`.

| Behavior | Inventory |
| --- | --- |
| Runtime table reads have a runtime writer | `sql_reads.allowlist` |
| SQL formula guards have Rust parity coverage | `registry.toml` and `formulas.allowlist` |
| Deferred UI updates tolerate removed entities | `ui.allowlist` |
| Command handlers report normal refusals as outcomes | `refusal.allowlist` |

The four active allowlists record the finding ID, owning lane, source location,
detector subject and expected behavior. The pinned inventory records every
approved identity. Delete the active row when its behavior is covered. CI checks
both directions: each reported site must be covered or approved, and each active
exception must still be reported. Registering parity coverage retires its
formula exception.

The PostgreSQL cases in `character_authority_postgres::formula_parity` verify
that formula guards are enabled on the production tables and compare installed
guard bodies with Rust over the supported input ranges. The tests return early
when no PostgreSQL test route is configured.

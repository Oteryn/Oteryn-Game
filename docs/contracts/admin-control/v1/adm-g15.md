# ADM-G15 guarded Game database reads

## `db.query.read` v1

| Field | Contract |
| --- | --- |
| Kind and minimum tier | Query, R1 |
| Permission | `game.db.query` |
| Target | One canonical, hyphenated World UUID in `target.world_id`. All other target members are null. Both the agent and the operation policy must include the world. |
| Params | Closed object `{"sql":"…"}`. The required string is 1–1,024 ASCII bytes. |
| Dry run | This R1 query has no preview. `dry_run=true` and params containing `preview_digest` are rejected with `ADM_INVALID_PARAMS`. |
| Success | Closed object `{"records":[{"character_id":"…","name":"…","level":null}]}`. Character IDs are UUID strings. Each row has all three fields, with `level` an integer or null when progression is absent. An empty query result has an empty `records` array. |
| Refusal or expiry | `result` and `dry_run_preview` are null. The outer ADM envelope carries the status, error and durable audit reference when available. |

The v1 allowlist accepts this statement with either optional clause omitted.

```sql
SELECT character_id, name, level FROM admin_read.sql_characters
[ORDER BY character_id] [LIMIT n]
```

Keywords and identifiers are ASCII case-insensitive. ASCII whitespace is
accepted between tokens. `n` consists of decimal digits and must be in
1–5,000. The grammar admits the displayed identifiers and clauses only.
Game orders all rows by character UUID and binds the signed world and row
limit to a fixed prepared statement. An unbounded request refuses if the
world produces more than 5,000 rows. An explicit limit returns the first
`n` rows or the available rows if fewer exist.

Game reads through the `oteryn_game_admin_sql_read` role in a read-only
transaction with a 10-second PostgreSQL statement timeout, a 4 MiB
`work_mem` setting and the signed execution deadline. The view uses the
existing Game visibility rule for live character records and projects only
the signed world, character ID, display name and level. The response
excludes account references and session evidence.

After the query, the agent rechecks its pinned signer, time window,
permission and world scope before finalizing the receipt. The SQL read is
side-effect free. The signed result and ledger row commit together in the
Game admin store before result delivery. The ledger retains the full signed
request, including the original SQL text. Receipt delivery follows the
ADM-01 acknowledgment and reconciliation protocol. A captured nonce replay
returns `ADM_REPLAY`. Game's retained-result path returns the recorded
receipt for a matching binding if the verifier sees a fresh nonce, and
refuses conflicting bindings. Platform submits each operation ID once. [Platform shared controls](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#shared-controls-and-wire-conventions)

| Error | Retryable | Condition |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | No | Disabled, unknown operation or unsupported version |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | No | Signer or signature refused |
| `ADM_EXPIRED`, `ADM_REPLAY` | No | Closed window or reused nonce |
| `ADM_INVALID_PARAMS` | No | Invalid target shape, params, SQL grammar or dry run |
| `ADM_FORBIDDEN` | No | Permission or world policy is missing |
| `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | No | Pinned policy requires additional controls |
| `ADM_TARGET_NOT_FOUND` | No | World is outside the agent's configured scope |
| `ADM_IDEMPOTENCY_CONFLICT` | No | The operation ID is already bound to another intent |
| `ADM_LIMIT_EXCEEDED` | No | Limit validation, row budget or statement timeout |
| `ADM_TARGET_UNAVAILABLE` | Yes | Required Game database route or restricted role is unavailable |
| `ADM_INTERNAL` | Once | Unexpected decoding or store failure |

If receipt COMMIT has an unknown outcome, Game resolves it through durable
receipt lookup and leaves delivery unresolved until it has evidence.
A stale-preview refusal is inapplicable at the contract's R1 tier.

### Environment enablement

Game-side activation requires migration 3660, the existing agent read login
with a `SET ROLE` path through `oteryn_game_admin_read`, and an R1 policy rule
allowing `game.db.query` in the permitted Worlds.

Omit `db.query.read` from the agent policy for the pinned Platform receiver.
The operation is absent from the pinned hello catalogue. A policy opt-in
would cause the receiver to reject the entire `/hello` with
`400 ADM_UNKNOWN_OPERATION`. Enable the policy only with a receiver that
supports the operation and its version.
[Pinned phase-2 catalogue](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other advertised operations](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Pinned hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
Environment rollout follows GPO-0 result trust and rotation. GPO-0 owns the
shared live revocation fence and owner-epoch-fenced delivery evidence.

The pinned [request, result and guard refusal fixtures](fixtures/adm-g15/)
use the ADM fixture signing seed. The generated schemas are
[params](db.query.read.params.schema.json) and [result](db.query.read.result.schema.json).

## Remaining ADM-G15 operations

`analytics.sql.read` depends on the separate analytics database owner,
pseudonymised `analytics_curated` views and a dedicated reader role.
`analytics.identity.relink` requires the private identity map and its
restricted lookup procedure. `analytics.export` requires a durable artifact
owner and a scoped, short-lived download route for named-query output.

# GPO-1 World maintenance, drain and restart

## Accepted Game-owned channel impact (version 1)

`public.game_maintenance_channel_impact_v1` provides one bounded, read-only snapshot for a node's current Channel assignment. It is the Channel population and Game state input for a future `world.maintenance.control` dry run. The Game Runtime Operations deployment can enable the read in test, pre-production or staging by granting `EXECUTE` on the exact signature to its Game runtime role. Migration 3637 revokes `PUBLIC` access and grants no execution privileges. The ADM catalog does not advertise this SQL interface. Production requires separate owner acceptance.

```sql
GRANT EXECUTE ON FUNCTION public.game_maintenance_channel_impact_v1(uuid, uuid, uuid, numeric, numeric)
    TO oteryn_game_runtime;
```

The function takes five required arguments in the order shown. SQL uses UUID or numeric casts at the call boundary. The JSON fixture represents the same inputs with canonical lower-case UUIDv7 strings and canonical positive decimal strings up to `18446744073709551615`.

| Argument | PostgreSQL type | Meaning |
| --- | --- | --- |
| `world_id` | `uuid` | World from the Game-owned target binding |
| `channel_id` | `uuid` | Channel under that World |
| `node_id` | `uuid` | Game node incarnation from the caller's current registration |
| `registration_revision` | `numeric` | Exact node registration revision |
| `scope_ownership_generation` | `numeric` | Exact Channel ownership generation |

The function reads the Channel assignment, its latest retained assignment receipt and the node registration in the same database snapshot as its other observations. The assignment and receipt must agree and the registration must be current for the supplied binding. The supervisor must independently recheck ownership and authorization under its effect fence at every commit.

The closed result uses the following fields when `outcome` is `snapshot`.

| Field | Closed type |
| --- | --- |
| `scope` | The five canonical arguments above |
| `game_admission` | `state` (`open`, `closed`, or `maintenance`) and `revision` (UUID or null). An absent Game admission override yields `open` with a null revision. |
| `runtime` | Null if no Runtime guard publication matches the current assignment. Otherwise contains `ready` (boolean) and `publication_revision` (positive decimal string). |
| `resident_sessions` | `active` and `reconnecting`, nonnegative integer counts with a combined maximum of 10,000 |

Population follows Game's Channel capacity attribution. Each nonterminal durable session in the World counts against its current Channel or, for an instance without a current Channel, its recorded origin Channel. It includes retained rows that can still require terminal cleanup. No session identifiers or generations leave the owner. A count of zero gives a snapshot of the population only. A Runtime guard publication can show committed readiness or withdrawal and is separate from fresh Runtime Status heartbeats, Game admission policy, and Platform admission policy.

The other closed result is `{"outcome":"not_issued","code":<ADM code>}`. Database failures surface as `ReadFailed` at the caller. Neither branch issues an operation or commits an effect, so this interface cannot return `IssuedUnknown` or `Committed`. A repeat call reads current evidence.

| Code | Condition | Retryable |
| --- | --- | --- |
| `ADM_INVALID_PARAMS` | Missing or invalid UUIDv7, or a missing, nonintegral or out-of-range revision | No |
| `ADM_TARGET_UNAVAILABLE` | No current assignment and registration matching the full scope binding | Yes, after resolving the current owner |
| `ADM_LIMIT_EXCEEDED` | More than 10,000 attributed nonterminal sessions | No |

[Pinned native request and result fixtures](fixtures/gpo-1/maintenance-impact.v1.json) · [Version 1 schema](fixtures/gpo-1/maintenance-impact.v1.schema.json) · [SHA-256 manifest](fixtures/gpo-1/SHA256SUMS)

## ADM operation awaiting integration (§11)

`world.maintenance.control` version 1 is an R4 command. The signed World ID, optional node target where applicable and `reason.ticket_ref` come from the ADM envelope. Node-targeted work requires a node target, and any Channel target must resolve under the signed World. Closed `params` carry `action`, `maintenance_window_id`, `expected_runtime_revision`, `expected_owner_epoch`, `expected_build_revision`, and `readiness_ref`. Approved execution also carries `preview_digest`. Action grants are `game.world.maintenance.set` for `ENTER_MAINTENANCE` and `EXIT_MAINTENANCE`, `game.world.drain` for `DRAIN`, and `game.world.restart` for `RESTART`.

The Game dry run needs to resolve the Game-owned window, build and runtime revisions, affected Channels and session population, and the exact ordered stage plan with permissions and deadlines. The requester needs step-up within five minutes of issuance. Admission requires a distinct approver, approval less than 30 minutes old bound to the Game preview and exact intent, approver step-up within five minutes of approval, and an atomic authorization check for both actors over the frozen plan. The ADM success receipt identifies the admitted job, plan digest, exact scope and window. Job progress requires durable supervisor stage receipts. Enter closes applicable Game admission. Drain also proves quiescence inside its window. Restart requires matching drain and save receipts before its process transition. Exit requires current readiness. The supervisor stops at the last safe state on a prerequisite or deadline failure. The four actions leave Platform admission policy independently effective.

Missing grant maps to nonretryable `ADM_FORBIDDEN`. An admission prerequisite failure maps to nonretryable `ADM_PRECONDITION_FAILED`. An expired request and a changed preview map to `ADM_EXPIRED` and `ADM_PREVIEW_STALE`. A conflicting reuse maps to `ADM_IDEMPOTENCY_CONFLICT`. The shared ADM result envelope carries these refusals with a null result. Stage labels require their own Game evidence, including `RUNTIME_OWNER_SUPERSEDED`, `BUILD_MISMATCH`, `DRAIN_INCOMPLETE`, `SAVE_UNCONFIRMED`, `MAINTENANCE_CONFLICT`, and `READINESS_UNCONFIRMED`.

GPO-0 must supply the environment-bound issuer trust, R4 preview-before-approval path, commit-time authorization fence for both actors, preview verification, and durable effect and delivery evidence. GPO-1 still needs the Game-owned window and build/readiness resolution, plan digest and job admission, deferred supervisor stages, and Runtime Status display integration. No ADM request or result schema is registered by this slice.

The GPO-1 supervisor stages will call the Game effect functions owned by ADM-G4R and shared by legacy `world.state.set`, `node.drain` and `world.restart`. GPO-1 owns its request, impact preview, job admission and stage receipts. The inspected ADM-G4R head pins legacy wire behavior. Shared maintenance effect functions are pending on that lane. [ADM-G4R at 702765093](https://github.com/Oteryn/Oteryn-Game/tree/702765093675bbdf793acbd4b90602cd56467842)

[Platform proposed operations §11](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#11-world-maintenance-drain-and-restart) · [Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md#L195)

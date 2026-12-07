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

## Game-owned maintenance windows (version 1)

Game Runtime Operations provisions a window with `game_register_maintenance_window_v1(window_id, world_id, starts_at, ends_at)`. The two IDs are UUIDv7 and the bounds are finite PostgreSQL `timestamptz` values with `starts_at < ends_at`. The function returns `created`, `retained` for the exact same identity, World and bounds, `conflict` for reuse with changed scope or bounds, or `invalid` for malformed input. Provision a new ID to change the bounds. `game_cancel_maintenance_window_v1(window_id, world_id)` returns the durable cancellation time, including on an exact repeat, or SQL null for an unknown window or mismatched World. Replaying registration preserves any cancellation.

For preview, `game_read_maintenance_window_v1(window_id, world_id)` returns the stored `starts_at` and `ends_at` when the uncancelled window is current or scheduled. For admission or a stage, `game_lock_maintenance_window_v1(window_id, world_id)` requires database time in `[starts_at, ends_at)` and holds a row lock that serializes cancellation with the caller's effect transaction. Both functions return zero rows when their conditions fail. The effect caller uses the earlier of its own deadline and the returned `ends_at` for the commit-time deadline check. It independently verifies the approved targets, current ownership, stage authority and readiness evidence.

Migration 3637 grants no function execution by default. An opted-in Game environment grants the two provisioning functions to `oteryn_game_control` and the two readers to `oteryn_game_runtime`. Game control owns provisioning and cancellation. The Platform and ADM delivery agent do not have direct write access to the window owner.

## Scoped impact read (version 1)

`game_maintenance_scope_impact_v1(window_id, world_id, node_id)` resolves the Game-owned window and every currently assigned Channel within the requested World in one database snapshot. A null `node_id` selects the World cohort. A node ID selects only its Channels within that World. The read checks each assignment and registration through the Channel impact owner above. The closed `snapshot` contains the World ID, nullable node ID, window ID and bounds as decimal Unix microsecond strings, and up to 64 Channel snapshots ordered by Channel ID. Stage authorization, host-wide impact, build qualification, and restart readiness still require their corresponding Game or supervisor evidence.

The closed `not_issued` result uses `ADM_INVALID_PARAMS` for malformed IDs, `ADM_PRECONDITION_FAILED` for a missing, cancelled, expired or differently scoped window, `ADM_TARGET_UNAVAILABLE` for an empty or unavailable Channel cohort, and `ADM_LIMIT_EXCEEDED` for a cohort or Channel population over its bound. Retryability follows the Game error convention. A Channel refusal fails the whole read. Deployment opts in by granting function execution to `oteryn_game_runtime` in the Game environment.

[Pinned scoped request and results](fixtures/gpo-1/maintenance-scope-impact.v1.json) · [Version 1 schema](fixtures/gpo-1/maintenance-scope-impact.v1.schema.json) · [SHA-256 manifest](fixtures/gpo-1/SHA256SUMS)

## ADM operation awaiting integration (§11)

`world.maintenance.control` version 1 is an R4 command. The signed World ID, optional node target where applicable and `reason.ticket_ref` come from the ADM envelope. Node-targeted work requires a node target, and any Channel target must resolve under the signed World. Closed `params` carry `action`, `maintenance_window_id`, `expected_runtime_revision`, `expected_owner_epoch`, `expected_build_revision`, and `readiness_ref`. Approved execution also carries `preview_digest`. Action grants are `game.world.maintenance.set` for `ENTER_MAINTENANCE` and `EXIT_MAINTENANCE`, `game.world.drain` for `DRAIN`, and `game.world.restart` for `RESTART`.

The Game dry run needs to resolve the Game-owned window, build and runtime revisions, affected Channels and session population, and the exact ordered stage plan with permissions and deadlines. The requester needs step-up within five minutes of issuance. Admission requires a distinct approver, approval less than 30 minutes old bound to the Game preview and exact intent, approver step-up within five minutes of approval, and an atomic authorization check for both actors over the frozen plan. The ADM success receipt identifies the admitted job, plan digest, exact scope and window. Job progress requires durable supervisor stage receipts. Enter closes applicable Game admission. Drain also proves quiescence inside its window. Restart requires matching drain and save receipts before its process transition. Exit requires current readiness. The supervisor stops at the last safe state on a prerequisite or deadline failure. The four actions leave Platform admission policy independently effective.

Missing grant maps to nonretryable `ADM_FORBIDDEN`. An admission prerequisite failure maps to nonretryable `ADM_PRECONDITION_FAILED`. An expired request and a changed preview map to `ADM_EXPIRED` and `ADM_PREVIEW_STALE`. A conflicting reuse maps to `ADM_IDEMPOTENCY_CONFLICT`. The shared ADM result envelope carries these refusals with a null result. Stage labels require their own Game evidence, including `RUNTIME_OWNER_SUPERSEDED`, `BUILD_MISMATCH`, `DRAIN_INCOMPLETE`, `SAVE_UNCONFIRMED`, `MAINTENANCE_CONFLICT`, and `READINESS_UNCONFIRMED`.

GPO-0 supplies the shared issuer trust, commit-time grant fence and owner-epoch delivery attempt APIs on its task branch. GPO-1 still needs the R4 preview-before-approval path, current approval and preview verification, build and readiness resolution, plan digest and job admission, deferred supervisor stages, and Runtime Status display integration. The native window owner is available independently of the ADM command registration.

The GPO-1 supervisor stages will call the Game effect functions owned by ADM-G4R and shared by legacy `world.state.set`, `node.drain` and `world.restart`. GPO-1 owns its request, impact preview, job admission and stage receipts. ADM-G4R supplies `set_world_admission` for the admission transition. The shared drain and restart effects are pending. [ADM-G4R World admission function](https://github.com/Oteryn/Oteryn-Game/blob/0ec9c91d46cdfb87b8881492ee904810b899fba4/apps/game-server/src/node/world_admission.rs#L123)

[Platform proposed operations §11](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#11-world-maintenance-drain-and-restart) · [Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md#L195)

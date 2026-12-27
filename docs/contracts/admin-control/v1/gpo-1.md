# GPO-1 World maintenance, drain and restart

## Accepted Game-owned channel impact (version 1)

`public.game_maintenance_channel_impact_v1` provides one bounded, read-only snapshot for a node's current Channel assignment. It is the Channel population and Game state input for a future `world.maintenance.control` dry run. The Game Runtime Operations deployment can enable the read in test, pre-production or staging by granting `EXECUTE` on the exact signature to its Game runtime role. Migration 4148 revokes `PUBLIC` access and grants no execution privileges. The ADM catalog does not advertise this SQL interface. Production requires separate owner acceptance.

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

Migration 4148 grants no function execution by default. An opted-in Game environment grants the two provisioning functions to `oteryn_game_control` and the two readers to `oteryn_game_runtime`. Game control owns provisioning and cancellation. The Platform and ADM delivery agent do not have direct write access to the window owner.

## Scoped impact read (version 1)

`game_maintenance_scope_impact_v1(window_id, world_id, node_id)` resolves the Game-owned window and every currently assigned Channel within the requested World in one database snapshot. A null `node_id` selects the World cohort. A node ID selects only its Channels within that World. The read checks each assignment and registration through the Channel impact owner above. The closed `snapshot` contains the World ID, nullable node ID, window ID and bounds as decimal Unix microsecond strings, and up to 64 Channel snapshots ordered by Channel ID. Stage authorization, host-wide impact, build qualification, and restart readiness still require their corresponding Game or supervisor evidence.

The closed `not_issued` result uses `ADM_INVALID_PARAMS` for malformed IDs, `ADM_PRECONDITION_FAILED` for a missing, cancelled, expired or differently scoped window, `ADM_TARGET_UNAVAILABLE` for an empty or unavailable Channel cohort, and `ADM_LIMIT_EXCEEDED` for a cohort or Channel population over its bound. Retryability follows the Game error convention. A Channel refusal fails the whole read. Deployment opts in by granting function execution to `oteryn_game_runtime` in the Game environment.

[Pinned scoped request and results](fixtures/gpo-1/maintenance-scope-impact.v1.json) · [Version 1 schema](fixtures/gpo-1/maintenance-scope-impact.v1.schema.json) · [SHA-256 manifest](fixtures/gpo-1/SHA256SUMS)

## ADM preview and job admission (§11)

`world.maintenance.control` version 1 is an R4 command. The signed World ID, optional node target where applicable and `reason.ticket_ref` come from the ADM envelope. Node-targeted work requires a node target, and any Channel target must resolve under the signed World. Closed `params` carry `action`, `maintenance_window_id`, `expected_runtime_revision`, `expected_owner_epoch`, `expected_build_revision`, and `readiness_ref`. Approved execution also carries `preview_digest` and the three members of the [signed job plan](#signed-job-plan). Action grants are `game.world.maintenance.set` for `ENTER_MAINTENANCE` and `EXIT_MAINTENANCE`, `game.world.drain` for `DRAIN`, and `game.world.restart` for `RESTART`.

The Game dry run needs to resolve the Game-owned window, build and runtime revisions, affected Channels and session population, and the exact ordered stage plan with permissions and deadlines. The requester needs step-up within five minutes of issuance. Admission requires a distinct approver, approval less than 30 minutes old bound to the Game preview and exact intent, approver step-up within five minutes of approval, and an atomic authorization check for both actors over the frozen plan. The ADM success receipt identifies the admitted job, plan digest, exact scope and window. Job progress requires durable supervisor stage receipts. Enter closes applicable Game admission. Drain also proves quiescence inside its window. Restart requires matching drain and save receipts before its process transition. Exit requires current readiness. The supervisor stops at the last safe state on a prerequisite or deadline failure. The four actions leave Platform admission policy independently effective.

Missing grant maps to nonretryable `ADM_FORBIDDEN`. An admission prerequisite failure maps to nonretryable `ADM_PRECONDITION_FAILED`. An expired request and a changed preview map to `ADM_EXPIRED` and `ADM_PREVIEW_STALE`. A conflicting reuse maps to `ADM_IDEMPOTENCY_CONFLICT`. The shared ADM result envelope carries these refusals with a null result. Stage labels require their own Game evidence, including `RUNTIME_OWNER_SUPERSEDED`, `BUILD_MISMATCH`, `DRAIN_INCOMPLETE`, `SAVE_UNCONFIRMED`, `MAINTENANCE_CONFLICT`, and `READINESS_UNCONFIRMED`.

The node socket resolves the approved World, its assigned Channels, runtime publication revisions, current registration, and the maintenance window. The v1 node executor requires all affected Channels to be held by the processing node and compares `expected_build_revision` with that process's build ID. `expected_owner_epoch` binds the caller Channel's Game scope ownership generation. `expected_runtime_revision` binds its Runtime guard publication revision. An exit requires a ready publication for every planned Channel and a matching `readiness_ref` for the caller Channel's Runtime guard decision identity. These checks are separate from the agent's current delivery epoch.

The signed preview response carries `result.kind=preview` with the ordered plan. Its `dry_run_preview.digest` is the GPO-0 digest over the typed artifact and signed intent. Preview authorization and its receipt persist together. Execution reconstructs the plan, compares it with the committed preview, and uses GPO-0's active approval and current grants inside the effect transaction. The durable owner derives the required World and Channel targets from the approved plan. At commit it requires the original attempt receipt and node receipt to match the job and its plan while the window is locked. The result carries `kind=admitted`, the job UUID, a separate digest of the plan, the resolved World and node, and the window. Game admission or process state only changes through a separately authorized supervisor stage.

An installation enables the preview by configuring GPO-0 environment trust and the explicit operation policy. The Game runtime also needs window read access and execution grants for `game_maintenance_scope_impact_v1` and `game_lock_maintenance_topology_v1`. All functions default to no runtime execution grant. Give the separate `game_admit_maintenance_job_v1` execution grant only together with the [stage executor](#stage-executor); without the executor an admitted job stays pending.

The signed job plan below binds the Game preview to the shared deferred job. The signed envelope names one permission, the one of the action. `RESTART` also needs `game.world.drain` for its `close_admission` and `drain` stages. Game reads that grant from the current policy, by a lookup for the same actor. Job admission requires every stage grant for the requester and for the approver on every target of the plan, under the authority snapshot that authorized the command, and refuses with `ADM_FORBIDDEN`. A deferred stage is checked again with its own grant when it begins. No wire member carries the lookup, so this needs no change of the request. The dry run checks only the grant of the action. The [stage executor](#stage-executor) runs the stages and writes their receipts. The Runtime Status progress display remains pending. [GPO-0 deferred stage contract](https://github.com/Oteryn/Oteryn-Game/blob/b5dbc6542c741751d1e86e6172def94f598a41cb/docs/contracts/admin-control/v1/gpo-0.md#L124)

[Signed preview, admission and refusal fixtures](fixtures/gpo-1/world-maintenance-control.v1.json)

The GPO-1 stages call the Game effect functions owned by ADM-G4R and shared by legacy `world.state.set`, `node.drain` and `world.restart`. GPO-1 owns its request, impact preview, job admission and stage receipts. ADM-G4R supplies `set_world_admission` for the admission transition. `node.drain` supplies the drain effect: it closes admission and reports the remaining sessions without ending them. The restart effect is pending. [ADM-G4R World admission function](https://github.com/Oteryn/Oteryn-Game/blob/0ec9c91d46cdfb87b8881492ee904810b899fba4/apps/game-server/src/node/world_admission.rs#L123)

The host lifecycle contract requires a verified drain and save receipt before a separately authorized process transition. Its current delegation supports legacy `world.restart` and `node.drain`. GPO-1 restart needs a host executor and a delegation binding for its admitted job and exact stage evidence. [Host lifecycle delegation](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md#delegated-transition-authorization)

### Stage executor

Job admission stores the signed job plan and its stages in the same transaction as the maintenance job. A stage is still not authorized by that. Game control gives each stage its own authority with `game_admin_provision_stage_authority`, and the stage begins only while the shared GPO-0 checks hold: the preview and the approval of the R4 command are still valid, so a stage must begin within 30 minutes of the approval. No Game process calls `game_admin_provision_stage_authority` yet.

The node of the plan looks for authorized stages every five seconds, runs at most the next stage of each job, and commits the effect together with its receipt. Before each effect it checks that the planned node holds exactly the planned Channels under its current registration, the build and the open window. A changed fact is `ADM_PRECONDITION_FAILED`. The first stage also binds the runtime revision and the owner epoch of the command. Later stages do not, because the job's own effects may move both. Each stage needs its grant on the World and on every planned Channel, for the requester and for the approver. A missing grant is `ADM_FORBIDDEN`.

| Stage | Effect |
| --- | --- |
| `close_admission` | Sets the World admission: `maintenance` for `ENTER_MAINTENANCE`, `closed` for `DRAIN` and `RESTART`. Admission that is already not open stays as it is. |
| `drain` | Waits until no durable session of the World remains. It never ends a session. When its authority ends first, the decision is `ADM_EXPIRED` and the World stays closed. When the World was opened again, the decision is `ADM_PRECONDITION_FAILED`. |
| `verify_readiness` | Succeeds only for current Channel readiness of the exact owner. |
| `open_admission` | Sets the World admission to `open`. |
| `save` | Refused with `ADM_UNKNOWN_OPERATION`: the stage executor is not connected to `world.save_now` yet. |
| `restart` | Refused with `ADM_UNKNOWN_OPERATION`: the host supervisor has no delegation for a maintenance job yet. |

A refused stage stops the job. `RESTART` therefore ends today after its drain, with the World closed until a separate `EXIT_MAINTENANCE` or `world.state.set`. An operator runs `world.save_now` as its own command after the drain.

The executor is off by default. An installation turns it on with `maintenance_stages_enabled = true` in the `[admin]` section of the node configuration, and with execution grants to the Game runtime role for `game_maintenance_stages_due_v1(uuid,uuid)`, `game_maintenance_stage_observe_v1(uuid,numeric)`, `game_maintenance_refuse_stage_v1(uuid,bigint,text,bigint,text)` and `game_lock_world_drain_population_v1(uuid,uuid)`.

### Signed job plan

The command signs its deferred job in three flat members of `params`, with the same meaning as in `guild.disband`. A command carries all three or none of them. A dry run may omit them: it returns the window and stage order from which the signer builds the plan. A second dry run with the members gives the `preview_digest` to approve. An execution without them is refused with `ADM_INVALID_PARAMS`.

| Member | Meaning |
| --- | --- |
| `plan_expires_at` | End of the job, UTC RFC3339 in whole seconds with a literal `Z`. It is not before the envelope's `expires_at` and not after the window's end. |
| `stage_ids` | One canonical UUIDv7 for each stage, all different, in stage order. |
| `plan_digest` | SHA-256 over the RFC 8785 form of the plan, unpadded base64url. |

The plan is a GPO-0 job plan (`contract`, `job_id`, `expires_at`, `stages`). `job_id` is derived from `stage_ids` as in [ADM-G12](adm-g12.md#deferred-job-identity). The execution uses it as `admin_operation_id`; a dry run must use another ID. Each stage has `deadline` equal to `plan_expires_at` and one target, the complete signed envelope `target` with its null members.

| Action | Stage operations, in order | Stage permission |
| --- | --- | --- |
| `ENTER_MAINTENANCE` | `world.maintenance.close_admission` | `game.world.maintenance.set` |
| `EXIT_MAINTENANCE` | `world.maintenance.verify_readiness`, `world.maintenance.open_admission` | `game.world.maintenance.set` |
| `DRAIN` | `world.maintenance.close_admission`, `world.maintenance.drain` | `game.world.drain` |
| `RESTART` | `world.maintenance.close_admission`, `world.maintenance.drain` | `game.world.drain` |
| `RESTART`, continued | `world.maintenance.save`, `world.maintenance.restart`, `world.maintenance.verify_readiness` | `game.world.restart` |

Stage `params` are exactly `action`, `maintenance_window_id`, `permission` and `readiness_ref` (null when the command has none). `expected_revision_digest` is the digest of a JSON array of strings. For the first stage it is `[world_id, maintenance_window_id, expected_runtime_revision, expected_owner_epoch, expected_build_revision, operation]`. The stages move the runtime revision and the owner epoch themselves, so for every later stage it is `[world_id, maintenance_window_id, expected_build_revision, operation]`. A later stage gets its custody proof from the receipts of the stages before it.

Game rebuilds the plan on every dry run that carries the members and on every execution. A different digest or number of stages is `ADM_PREVIEW_STALE`. A missing member, a repeated stage ID, a wrong time or a wrong `admin_operation_id` is `ADM_INVALID_PARAMS`. The `plan_digest` of the `admitted` result is another value: it is the digest of the Game `MaintenancePlan`, which also lists the affected Channels.

[Signed job plan vector](fixtures/gpo-1/world-maintenance-job-plan.v1.json) holds the dry run, its preview, the plan and the execution. It pins the signature and the plan only: its execution has empty `approvals`, so it is not an admissible R4 command, which also needs the [distinct approver](#adm-preview-and-job-admission-11). The execution in the older [signed fixtures](fixtures/gpo-1/world-maintenance-control.v1.json) has no job plan. It stays a valid signature vector, but Game no longer accepts that shape for an execution.

### Game-owned progress evidence

`game_read_maintenance_job_v1(world_id, job_id)` reads the admitted plan, plan digest, deadline, admission time and the latest terminal decision for each stage, when Game has committed or refused it. It binds stage decisions to the exact parent admission request and returns them in plan order. A wrong World or unknown job yields no row. An empty stage receipt list means Game has only recorded admission. Platform-facing progress needs a separately versioned Runtime Status transport. The Game runtime role needs an explicit execution grant for the internal read.

`game_lock_world_drain_population_v1(world_id, admission_revision)` holds the Game admission fence and the exact closed or maintenance revision for its caller's transaction. It returns `admission_changed` when the supplied revision is absent or no longer closes admission, `sessions_pending` when any durable session remains nonterminal, or `empty` when those conditions hold and no such session remains. `empty` proves the durable session population only. A stage still needs the current window, scoped authorization and supervisor evidence for a runtime drain, save or restart. Calling the population check also requires an explicit Game runtime execution grant.

[Platform proposed operations §11](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#11-world-maintenance-drain-and-restart) · [Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md#L195)

# GPO-11 · Game event controls

The Platform contract was reviewed at commit
`324919d1f98c1c196cbc005a18e6566ffabc6268`. Game owns event scheduling,
execution, cleanup and observations. Platform consumes evidence.
[Proposed Game operations §10][proposal] · [Panels capability matrix][matrix]

## 10.1 Event-instance observation v1

The Game producer profile covers the currently active, committed firings of the
existing raid scheduler. Each snapshot is for one canonical `WorldId` and
`ChannelId`. Game reads its current incarnation, ready assignment, positive
active World reset epoch, and the firing's frozen Channel target under one
repeatable, read-only PostgreSQL snapshot. It includes a firing only when its
target has the same owner generation, its scheduler state is running, and
`fired_at_ms <= observed_at_ms < deadline_ms`. This is scheduler-state evidence.
Activation of a live actor, delivery of a reward, successful cleanup, and native
admission each require evidence from their own authority.

The node sends `POST /internal/v1/game-auth/native-event-instances` with its
purpose-bound Runtime Status mTLS identity. This route is a separate v1
profile. Platform receiver registration is pending. In test, pre-production
or staging, enable the producer after the receiver is deployed by setting
`event_instances_enabled = true` in `[platform.runtime_status]`. This opt-in
defaults to false. Production use requires the separate owner decision.
[Runtime Status observation model][observation]

The body is at most 24 KiB. JSON objects in this profile have exactly the
members shown below. Identifiers are lowercase canonical UUIDv7 strings.
Revisions, epochs, generations and timestamps use canonical unsigned decimal strings. Epochs,
generations and the readiness source revision are positive. All times use
Unix milliseconds from the Game database.

| Member | Type and meaning |
| --- | --- |
| `contract_version` | Integer `1` |
| `operation` | Literal `ReportEventInstancesV1` |
| `world_id`, `channel_id`, `node_id` | World, Channel and source node incarnation |
| `assignment_epoch`, `scope_ownership_generation` | Current Runtime Status assignment fence |
| `readiness_source_revision` | Revision of the Game ready publication in the same snapshot |
| `reset_epoch` | Game's current initialized World reset epoch |
| `observed_at_ms` | Game transaction timestamp |
| `active_instances` | Complete array of up to 32 currently active committed raid firings in increasing `event_instance_id` order |
| `active_instances[].event_instance_id` | Scheduler firing ID |
| `active_instances[].event_definition_id` | Game production key, at most 512 bytes |
| `active_instances[].bundle_digest` | Exact SHA-256 content-bundle digest bound by the firing, 64 lowercase hex digits |
| `active_instances[].fired_at_ms`, `active_instances[].deadline_ms` | Firing and expiry times |

The receiver must authenticate the current Runtime Status identity and match
the World, Channel, assignment epoch and owner generation to the current
assignment. Match the readiness source revision to the corresponding current
ready Runtime Status publication. Within that fence, order observations by
`observed_at_ms`. Older observations are superseded and equal times require
equal bodies. Reject future observations and expire the view at 15 seconds
after observation or sooner when the assignment or readiness is withdrawn.
An empty array is an observed absence within this producer's coverage. When
Game cannot establish readiness, ownership, or an initialized reset, or the
read or size bound fails, it emits no snapshot. Platform then uses the
freshness rule. Game runs the observation independently at the five-second
Runtime Status cadence, with one exchange in flight and no backlog.

The closed HTTP 200 acknowledgement is
`{"contract_version":1,"result":"accepted"}` with `result` one of
`accepted`, `refreshed` or `superseded`. A replay of the same observation
may return a refreshed or superseded acknowledgement. It cannot affect
the scheduler. The producer uses the next independently sampled observation
after any delivery outcome.

| HTTP refusal | Body | Meaning |
| --- | --- | --- |
| 400 | Empty | Malformed observation |
| 401 | Empty | Peer identity or allowed scope check failed |
| 409 | Empty | Assignment, readiness or observation conflict |
| 429 | Empty | Receiver capacity exhausted |
| 503 | Empty | Receiver temporarily unavailable |

The pinned request and response fixtures are
[`observation-active.json`](fixtures/gpo-11/observation-active.json),
[`observation-empty.json`](fixtures/gpo-11/observation-empty.json), and
[`observation-replies.json`](fixtures/gpo-11/observation-replies.json).
Fixtures are pinned at Game fixture tree `c23e466f2eb839d2b94fe12968117399978f1f05`.
The active example uses the admitted Ab'Dendriel bears-and-wasps raid definition.

## 10.2 Pending ADM v1 command

`world.event.control` v1 is pending. It requires a scoped senior GM with
`game.world.event.control`. The remaining contract and executor must cover
`START`, `STOP`, and `CANCEL`, with `target.world_id` and `reason.ticket_ref`. Close the parameter object around `channel_id` (optional),
`event_definition_id`, `definition_revision`, `event_instance_id`,
`expected_state_revision`, `action` and the schedule window. The Game scheduler
classifies the resolved transition and its reward and cleanup impact. Only
allowlisted, non-destructive transitions on one Channel that is a strict
subset of the World qualify for R3. Whole-World changes, including changes
covering the only Channel, and destructive effects require R4. R3 requires
step-up within five minutes and a Game dry run. R4 additionally requires
independent scoped approval less than 30 minutes old. Unapproved definitions
and unclassified impacts require refusal. The command contract must pin the
mappings for `EVENT_DEFINITION_UNAPPROVED`,
`EVENT_TRANSITION_INVALID`, `EVENT_SCHEDULE_CONFLICT`,
`EVENT_CLEANUP_UNSAFE`, and `WORLD_NOT_READY` from Platform §10.

Game needs the GPO-0 effect authorization fence and current scoped grants,
R4 approval evidence bound to the exact preview and revisions, and the
shared logical-operation ledger and delivery-attempt reconciliation. The typed
preview must show resolved scope, the definition and instance revisions, the
proposed transition, and reward and cleanup impact. A committed result needs
the old and new state, definition and instance references, resulting state
revision and transition time. A deferred result needs a distinct job-admission
variant.

The scheduler must recheck the actor's current permission and scope at the
commit boundary and, for R4, the independent approver's as well. It must
commit the receipt atomically with the effect inside the authorized window.
Deferred stages require stable effect keys and separate, current authorization. Destructive cleanup
also needs a bounded authoritative asset manifest and a fenced cleanup owner.
The command must keep unissued attempts, failed reads, unknown issued
outcomes, and committed effects distinct.

### Event refusal codes

The closed `ErrorCode` of this contract holds five event codes. A Platform whose
pinned schema does not hold them would refuse the whole answer, so the agent
sends the fallback code until the operator sets `event_error_codes_enabled = true`
at the top level of the agent configuration. The switch is off by default. Turn it
on only after Platform confirms that its new pin is deployed. It applies to every
error the agent writes, so the retained answer and the agent ledger hold the code
that was sent. The Game socket and database always use the event code. Turning the
switch off again does not rewrite answers and ledger rows that were stored with an
event code.

| Code | Retry | Fallback |
| --- | --- | --- |
| `EVENT_CLEANUP_UNSAFE` | no | `ADM_PRECONDITION_FAILED` |
| `EVENT_DEFINITION_UNAPPROVED` | no | `ADM_PRECONDITION_FAILED` |
| `EVENT_SCHEDULE_CONFLICT` | no | `ADM_PRECONDITION_FAILED` |
| `EVENT_TRANSITION_INVALID` | no | `ADM_PRECONDITION_FAILED` |
| `WORLD_NOT_READY` | yes | `ADM_TARGET_UNAVAILABLE` |

## 10.3 Game effect for a reserved raid cancellation

Migration 3647 adds the Game database owner functions
`game_event_reserved_raid_cancel_plan` and `game_event_cancel_reserved_raid`.
They cover whole-World cancellation of an existing legacy raid scheduler
reservation before its start and before the first issued stage, including
advance announcements. Feroxa has a separate occurrence owner and falls
outside this effect. Scheduled reservations are bound to the active World
reset and admitted bundle. The plan includes the frozen Channel generations,
the schedule window and the current scheduler revision. It classifies every
supported cancellation as R4 and reports zero reward and cleanup impact.

The write locks the reserved firing, recomputes the plan under the scheduler
and reset fences, and compares it to the plan presented by the trusted
caller. It checks the execution deadline and the reserved start time against
the database clock while holding those locks. The transaction cancels the
firing, advances the scheduler revision, and records the receipt together.
The durable receipt key is issuer and logical operation ID. Reuse must match
the intent digest, World, instance and exact approved plan. The live raid
runner checks the receipt after locking a cancelled firing, so a queued
poll cannot issue an announcement, wave or LOST cleanup for the reservation.

The ADM caller and the runtime and control database roles lack execute
privilege on the two database owner functions. The runtime role can read only the
firing IDs in the withdrawal view. The future GPO-0 owner must establish the
actor's and approver's current scoped grants, signature and approval
bindings in the same transaction before invoking the write. Its delivery
ledger must authorize disclosure of retained receipts. These functions are
an internal database interface. The Game ADM agent and socket registration,
command fixtures, `START`, and `STOP` are pending.

[proposal]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#10-game-event-controls
[matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md
[observation]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_RUNTIME_STATUS_PROJECTION_CONTRACT.md#required-semantic-observation-envelope

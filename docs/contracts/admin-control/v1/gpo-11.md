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

## 10.2 ADM v1 operations

The three operations need `target.world_id` and refuse any other target member. The
agent offers them only when its policy has a rule for them, and there is no such
rule by default. `world.event.control` also needs environment trust and a published
Game authority snapshot. Add the rules only after Platform confirms that its
pin with these schemas is deployed. The signed vector for the whole operator flow
is `fixtures/gpo-11/world-event-control.v1.json`.

### `world.event.instance.list` v1

A query at R1 with `game.world.event.read`. The operator picks the instance to
cancel here. The Runtime Status observation of §10.1 lists running firings only, so
a reservation never appears there. Parameters are `limit` (1 to 100) and `cursor`,
the last `event_instance_id` of the previous page. The result has the World, the
database time `observed_at_ms`, and the instances in the order of their ID.

An instance is `SCHEDULED` before its start and `RUNNING` until its deadline.
Cancelled and ended instances are not listed. Each has every value a CANCEL has to
name, the frozen Channel IDs, and `cancellable`: whether the Game would have accepted
a CANCEL at `observed_at_ms`. It is `false` once an advance announcement
or another stage was issued. The list takes no lock. The command checks the
same conditions again under the scheduler fences.

### `world.event.definition.list` v1

A query at R1 with `game.world.event.read`. It lists the raids that have a schedule
in the active reset of the World, in the byte order of their key. Parameters are
`limit` (1 to 100) and `cursor`, the last `event_definition_id` of the previous page.
A World without an active reset has an empty page.

`definition_revision` is the digest of the active content bundle and `state_revision`
the revision of the raid's schedule. `active_instance_id` names its reserved or
running instance. `startable` says whether the scheduler would have taken a START at
`observed_at_ms`. It covers what the database knows: the source of the raid, no other
raid reserved or running, and no pending operator reservation. The node alone knows
its allowlist, the catalogue and the pause between raids, so a START can still be refused.
The list takes no lock.

### `world.event.control` v1

A command at R4 with `game.world.event.control`. This release has two transitions:
`START` of a new firing, and `CANCEL` of a reservation before its start (§10.3). Both
cover the whole World. `STOP` is refused with `EVENT_CLEANUP_UNSAFE` (§10.4).
`channel_id` is reserved for a transition on one Channel and is refused with
`ADM_INVALID_PARAMS`.

For a `CANCEL` the parameters repeat the chosen instance: `action`, `event_instance_id`,
`event_definition_id`, `definition_revision`, `expected_state_revision` and
`schedule_window`. `reason.ticket_ref` is mandatory (`ADM_CONTROL_MISSING`).

1. The dry run returns the frozen plan, one effect per instance and Channel, and
   the preview digest. Values that differ from the schedule are refused with
   `EVENT_SCHEDULE_CONFLICT`.
2. The execution carries that digest in `preview_digest` and one independent
   approval. Any change since the preview is refused with `ADM_PREVIEW_STALE`.

Requester and approver each need a current grant for the World target and for that
target with each frozen `channel_id`. The Game checks both in the transaction of the
effect. A committed result has `kind: transitioned`, the old and new state, the
resulting `state_revision` and `transitioned_at_ms`. The admin ledger returns the
stored receipt for a repeated delivery of the same operation.

#### START

A START is one more firing of the native raid scheduler, through the same owner and
fences as `world.raid.trigger` ([ADM-G13](adm-g13.md)). Rewards, announcements, waves
and the end are those of the pinned definition, so the plan states both impacts as
`DEFINITION`. The parameters have this meaning:

| Param | Value for a START |
| --- | --- |
| `event_instance_id` | A new UUIDv7 of the console. It becomes the firing ID. |
| `event_definition_id`, `definition_revision` | As `world.event.definition.list` shows them. The raid must also be on the node's `raid_allowlist`. |
| `expected_state_revision` | `state_revision` of the definition. |
| `schedule_window` | Bounds, not an exact time. The start must not be before `starts_at_ms` and the deadline of the firing not after `ends_at_ms`. Leave room for the approval. |

The raid starts when the execution commits. `old_state` is `NOT_STARTED`. `new_state`
is `RUNNING`, or `SCHEDULED` for a raid whose first wave comes early, which gets its
warning time first. The runner sends that warning on its next tick, and after it a
`CANCEL` is refused. Treat a START as final.

| Refusal | Cause |
| --- | --- |
| `EVENT_DEFINITION_UNAPPROVED` | Not on the allowlist, not in the catalogue, or the node has no allowlist. |
| `EVENT_SCHEDULE_CONFLICT`, on the execution `ADM_PREVIEW_STALE` | Another bundle or schedule revision, or the firing does not fit in the window. |
| `EVENT_TRANSITION_INVALID` | The ID names an existing firing, or the raid cannot start in this reset: no interval raid, retired, needs a world change, or already ran and does not repeat. |
| `ADM_BUSY` | Another raid is running or reserved, or the pause between raids is not over. |
| `WORLD_NOT_READY` | The reset, the bundle or the custody of the Channel is not current. |
| `ADM_TARGET_UNAVAILABLE`, `ADM_LIMIT_EXCEEDED` | A Channel is not ready, or the World has more than 12 Channels. |

`NOT_STARTED` and `DEFINITION` are new members of closed enums. A Platform offers START
only after its pin holds these schemas.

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

The runtime and control database roles lack execute privilege on these two owner
functions. The runtime role can read only the firing IDs in the withdrawal view.
Migration 5244 adds the two functions the node socket calls,
`game_event_control_plan_v1` and `game_event_control_cancel_v1`. The second takes
the approved plan from the stored preview, proves both grants with the shared effect
authority, and passes the issuer and intent digest of the registered attempt to
the owner. All of it commits with the socket receipt.

[proposal]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#10-game-event-controls
[matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md
[observation]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_RUNTIME_STATUS_PROJECTION_CONTRACT.md#required-semantic-observation-envelope

## 10.4 STOP is refused: what a safe stop needs

`STOP` of a running firing stays refused with `EVENT_CLEANUP_UNSAFE`. Setting the firing
to cancelled would make each Channel end its run as lost and remove the raid creatures
(`D/raid_runner/effects.rs`, `lose`). That is not a safe stop:

- **Players inside.** Only a completed run evacuates the Pale Count lair and closes its
  access. A lost run (`GT/raid_live.rs`) does not, so players would stay in it.
- **No proof.** Each Channel cleans up on its own later tick. An offline Channel does it
  under its next owner. A receipt written with the command could not state that the
  World is clean.
- **Pause between raids.** `last_end_at_ms` moves only when a running firing is
  acknowledged. After a stop the next raid could start at once.
- **Wrong evidence.** The run outcome would say that the source was lost, not that an
  operator stopped it. A stop also races with a boss death and its reward.
- **No manifest.** Nothing lists the creatures, placed objects, waiting steps, portals
  and players of one firing.

The design that would allow it, as one later change:

1. The command moves the firing to a new state `STOPPING` under the scheduler lock, with
   the approved plan. A boss death that committed first wins, and the stop is refused.
2. Each target Channel commits one fenced `STOP` step under its owner generation. The step
   withdraws the waiting steps first, so nothing new spawns. Then it closes the portals,
   moves the players out through the exit of the definition, removes the placed objects,
   and removes the creatures without loot or kill credit.
3. The step writes the manifest of what it removed, by count and kind, and its own outcome
   `STOPPED_BY_OPERATOR`. Loot and rewards that were already committed stay with the players.
4. A Channel without an owner keeps the step pending. The next owner runs it before it
   admits players.
5. The last acknowledgement ends the firing and moves the scheduler clock. Until then the
   instance list shows `STOPPING`, and no other raid starts.
6. The command answers with `STOPPING`, not with a finished stop. The instance list and the
   manifest prove the end.

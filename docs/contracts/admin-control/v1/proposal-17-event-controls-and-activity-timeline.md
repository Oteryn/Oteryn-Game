# Proposal 17 · Game event controls and case-bound activity timeline

**Status: ANSWERED BY PLATFORM, IMPLEMENTED IN GAME, NOT ADVERTISED.** The contracts
are [GPO-11 §10.2 and §10.3](gpo-11.md) and [GPO-10 §9](gpo-10.md), and they win
where this file differs. This file keeps the reasons and the decisions. Production
needs a separate owner decision.

Source references are `path:line` at Game commit `7c62b4896c`. `M/` stands for
`apps/game-server/migrations/`, `D/` for `crates/gameplay/durability/src/durability/`.

## Decisions

| Question | Platform answer | In Game |
| --- | --- | --- |
| Is `CANCEL` alone useful as the first release? | Yes, at R4 with an approval, and only together with a live list of the instances. | `world.event.instance.list` v1 and `world.event.control` v1 come together. |
| The five new event codes or only the fallbacks? | The new codes go into the schema. Game sends the fallbacks until Platform says that its new pin is deployed. | One agent switch, `event_error_codes_enabled`, off by default. |
| Version 2 of the timeline or a separate operation? | A separate operation at version 1. The Platform catalogue takes only version 1 of a name. | `incident.evidence.activity.list` v1. The timeline v1 is unchanged. |
| Is an account-wide subject needed? | No. | It stays refused with `CASE_SCOPE_REQUIRED`. |

**Open for the owner:** the retention of the two activity families. 30 days is only a
proposal. Game has no default: a scope must state its `retention_hours`, and no purge exists.

## Part A · `world.event.control` v1

### A.1 What each action can do

| Action | State today | Proposal |
| --- | --- | --- |
| `CANCEL` of a reserved legacy raid before its start | The Game effect exists (`M/3647`). Migration 5244 connects it to the node socket. | Implemented. |
| `START` of a new firing | Exists as `world.raid.trigger` and `world.raid.schedule` ([ADM-G13](adm-g13.md)), both R4. | Implemented through the same owner as `world.raid.trigger` ([GPO-11 §10.2](gpo-11.md)). Those operations stay. |
| `START` of an already reserved firing ahead of its time | Not available. The facts of a firing are immutable (`M/0153:44-55`). | Refuse. Cancel and trigger instead. |
| `STOP` of a running firing | Not available. No operator owner exists. The scheduler only ends a run at its own end or on scope loss (`D/raid_runner/effects.rs:156`), and only that path has a cleanup action (`M/0782:57-58`). | Refuse with `EVENT_CLEANUP_UNSAFE` until a fenced cleanup owner with an exact asset manifest exists ([GPO-11 §10.4](gpo-11.md)). Then R4. |
| World event epochs and rounds | Not controllable by an operator (`M/0172`, `M/3827`). | Out of scope for v1. |

A receiver must offer only `CANCEL` and `START`, and `START` only once its pin holds `NOT_STARTED` and
`DEFINITION`. The rest of Part A describes `CANCEL`; GPO-11 §10.2 has the rules of `START`.

### A.2 Authority and risk

- Kind `command`, operation version 1, permission `game.world.event.control`, scoped
  to the World.
- `CANCEL` is **R4**. Every current firing covers the whole World and the plan
  function returns `risk_class` R4 (`M/3647:92-102`). It needs an independent
  approval less than 30 minutes old, bound to the exact preview.
- **R3** is reserved for an allowlisted, non-destructive transition on one Channel
  that is a strict subset of the World, with a step-up of at most five minutes and
  a dry run. No current event qualifies, so v1 refuses an R3 request with
  `ADM_RISK_CLASS_MISMATCH`.
- Requester and approver each need a current grant in the Game authority snapshot
  at commit ([GPO-0](gpo-0.md)).

### A.3 Request

`target.world_id` and `reason.ticket_ref` are required. `params` is closed:

| Param | Type | Rule |
| --- | --- | --- |
| `action` | `START`, `STOP`, `CANCEL` | Only `CANCEL` and `START` execute in v1. |
| `event_instance_id` | canonical UUID | Game `firing_id`. |
| `event_definition_id` | string, 1–128 characters | Game raid key. Must match the instance. |
| `definition_revision` | lowercase hex SHA-256 | Digest of the admitted bundle. Must match. |
| `expected_state_revision` | positive decimal string | Scheduler revision the operator saw. |
| `schedule_window` | object `starts_at_ms`, `ends_at_ms` | Unix milliseconds. Must equal the planned window. |
| `channel_id` | canonical UUID, optional | Must be absent for `CANCEL`: a legacy raid covers the World. |
| `preview_digest` | unpadded base64url SHA-256 | Absent on the dry run, required on execution. |

### A.4 Preview and result

A dry run writes no gameplay state. It returns the plan below and a digest over it.
Execution recomputes the plan under the scheduler locks and refuses a difference.

| Field | Game owner |
| --- | --- |
| `action`, `risk_class`, `world_id` | plan function, `M/3647:92-102` |
| `event_instance_id` | `firing_id`, `M/0153:16-30` |
| `event_definition_id` | raid key, `M/3647:92-102` |
| `definition_revision` | bundle digest as hex, `M/3647:95` |
| `state_revision` | raid schedule revision, `M/3647:96`; table `M/0153:2-14` |
| `reset_epoch` | active World reset, `M/3647:92-102` |
| `schedule_window` | reserved start bounds, `M/3647:97-99` |
| `targets[]` = `channel_id`, `owner_generation` | frozen Channel owners, `M/3647:80-86`; at most 12 |
| `old_state`, `new_state` | `SCHEDULED`, `CANCELLED`, `M/3647:92-102` |
| `reward_impact`, `cleanup_impact` | `NONE`, `NONE`. Nothing was spawned or announced. |
| `transitioned_at_ms`, new `state_revision` | execution only, `M/3647:163-170`. The result has `kind: transitioned`. |

The result says that Game will not start this firing. The runner reads the
withdrawal before it reserves, starts or announces (`D/raid_runner.rs:188`, `:256`, `:597`).

### A.5 Refusals

The codes marked *new* were added to the closed `ErrorCode` enum
(`crates/admin/contracts/src/envelope.rs`). Until the operator turns on
`event_error_codes_enabled`, the agent sends the fallback.

| Code | New | Retry | Fallback | Meaning |
| --- | --- | --- | --- | --- |
| `EVENT_DEFINITION_UNAPPROVED` | yes | no | `ADM_PRECONDITION_FAILED` | Not a supported legacy raid. Feroxa has another owner (`M/3647:59-64`). |
| `EVENT_TRANSITION_INVALID` | yes | no | `ADM_PRECONDITION_FAILED` | Unknown, already started, already cancelled or first stage issued (`M/3647:37`, `:65-75`, `:156-158`). |
| `EVENT_SCHEDULE_CONFLICT` | yes | no | `ADM_PRECONDITION_FAILED` | Schedule revision or Channel set changed (`M/3647:76-78`, `:87-89`). |
| `EVENT_CLEANUP_UNSAFE` | yes | no | `ADM_PRECONDITION_FAILED` | The transition would need cleanup that has no owner. |
| `WORLD_NOT_READY` | yes | yes | `ADM_TARGET_UNAVAILABLE` | Reset or bundle of the World is not active (`M/3647:46`). |
| `ADM_BUSY` | no | yes | – | Scheduler lock held (`M/3647:49`). |
| `ADM_PREVIEW_STALE` | no | no | – | Plan differs from the approved preview (`M/3647:149-151`). |
| `ADM_EXPIRED` | no | no | – | Command window over (`M/3647:145-147`, `:153-155`). |
| `ADM_IDEMPOTENCY_CONFLICT` | no | no | – | Operation ID kept under another intent (`M/3647:132-143`). |
| `ADM_INVALID_PARAMS`, `ADM_FORBIDDEN`, `ADM_CONTROL_MISSING`, `ADM_RISK_CLASS_MISMATCH` | no | no | – | Shared ADM checks. |

### A.6 Idempotency, audit and limits

- The receipt key is `(issuer, operation_id)` and one firing can be cancelled once
  (`M/3647:5-13`). An exact replay returns the stored result and does nothing else.
- Receipt, withdrawal and Game ledger entry commit in one transaction. The effect
  authority of requester and approver is checked in the same transaction.
- After an unknown commit, Platform reads the retained result. It never sends the
  operation again under a new ID.
- Audit: actor, approver, ticket, definition and revision, targets, window, old and
  new state, preview digest.
- One instance per command, at most 12 Channels, one command in flight per World.
- The database owner reads the clock. A cancel at or after the start refuses.

### A.7 Not available

- `STOP` ([GPO-11 §10.4](gpo-11.md)), a Channel-scoped firing, and control of world event epochs or rounds.
- A cancel of a firing whose advance announcement was already sent.
- A reason text shown to players when an event is cancelled.

The [Runtime Status observation](gpo-11.md) lists running firings only, so a reserved
firing never appears there. `world.event.instance.list` v1 is therefore an own
operation. It shows reserved and running instances and whether each can be cancelled.

## Part B · `incident.evidence.activity.list` v1

### B.1 Scope

The timeline `incident.evidence.timeline.list` v1 returns only
`case_linked_game_receipt` and has no transition kind. Its schemas name the families
`session_transition` and `sanction_transition`, and Game refuses them there. The two
families have their own operation. It is a history for one assigned case. It is not
general monitoring of players.

Kind `query`, **R1**, version **1**, permission `game.incident.evidence.read`.
Restricted references need `game.incident.evidence.restricted.read` in addition. Both
apply only inside the assigned case, World and Character.

### B.2 Request and result

The params are those of the timeline v1. `event_families` takes the two activity
families only. An event has the members of a timeline event and the closed object
`transition`. The page adds `covered_from`, which also keeps an empty page apart from
an empty timeline page.

| Family | `kind` | Detail | Game owner |
| --- | --- | --- | --- |
| `session_transition` | `STARTED` | `session_generation` | `game_durability_reconnect_sessions`, a fresh admission |
| `session_transition` | `ENDED` | none | the same row, when the last session of the admission ends |
| `sanction_transition` | `APPLIED`, `REVOKED`, `EXPIRED` | `sanction_kind` | `game_platform_enforcement_streams`, which also holds staff bans, mutes and warnings; `game_staff_disconnects` |

`occurred_at` is the database time of the projection, as in the timeline v1. The owner
time that this file first proposed can be older than a page that was already read, and
that page would then miss the event.

Never included: chat or private messages, IP addresses, device data, reconnect
material, tokens, raw journal rows, other Characters and the free text of a sanction.

### B.3 How Game records it

- Triggers of migration 5246 insert the event in the owner's own transaction, only for
  an enabled case scope that also has a row in `incident_activity_scopes`. They add no
  database round trip to a gameplay action. Without such a row they write nothing.
- The families have their own table with the key
  `(source_authority, evidence_epoch, event_id)` and their own revisions.
- Private activities and houses open a successor session under the same admission.
  These pairs are folded into one stay.
- Coverage starts when the row is added. Earlier history is not filled in, and a window
  that starts earlier is refused with `EVIDENCE_CUT_INCOMPLETE`.
- A repeated projection of one owner row is a no-op. The same key with other content
  is a failed capture.
- A failed capture never refuses the login, logout or sanction. It leaves a gap, and a
  window over the gap is refused with `EVIDENCE_CUT_INCOMPLETE`.

### B.4 Not available

- An `account` subject, and sanctions of a whole account.
- A history of connection losses, reconnects and Channel switches as such. A Channel
  switch is a logout and a login, so it shows as an end and a start.
- The reason a session ended.
- An `EXPIRED` event for a sanction that only runs out and whose row does not change.
- Character deaths. The receipts exist (`M/0016:39`) and could be a later family.
- A purge of old activity events. It waits for the retention decision of the owner.

## Enablement

No operation of this file is in `/hello` by default. The pinned Platform receiver
refuses the whole `/hello` when it sees an operation it does not know
([GPO-10](gpo-10.md#environment-enablement)). The order is:

1. Game merges the schemas and the signed vectors.
2. Platform pins and deploys them.
3. Platform confirms.
4. The operator adds the policy rules, and turns on `event_error_codes_enabled`.

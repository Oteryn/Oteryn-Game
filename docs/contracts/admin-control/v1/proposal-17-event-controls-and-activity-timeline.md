# Proposal 17 · Game event controls and case-bound activity timeline

**Status: PROPOSED.** Nothing in this file is accepted, advertised or executable.
It adds no schema file, no catalogue entry and no permission grant. It extends
[GPO-11 §10.2 and §10.3](gpo-11.md) and [GPO-10 §8](gpo-10.md). The accepted
documents win where they differ. Production needs a separate owner decision.

Source references are `path:line` at Game commit `7c62b4896c`. `M/` stands for
`apps/game-server/migrations/`, `D/` for `crates/gameplay/durability/src/durability/`.

## Part A · `world.event.control` v1

### A.1 What can be built today

| Action | State today | Proposal |
| --- | --- | --- |
| `CANCEL` of a reserved legacy raid before its start | The Game effect exists (`M/3647`). It is revoked from every role (`M/3647:105-106`, `:177-178`) and has no agent, socket or executor registration. | Implement first. |
| `START` of a new firing | Exists as `world.raid.trigger` and `world.raid.schedule` ([ADM-G13](adm-g13.md)), both R4. | Keep those operations. `START` here refuses with `EVENT_TRANSITION_INVALID`. |
| `START` of an already reserved firing ahead of its time | Not available. The facts of a firing are immutable (`M/0153:44-55`). | Refuse. Cancel and trigger instead. |
| `STOP` of a running firing | Not available. No operator owner exists. The scheduler only ends a run at its own end or on scope loss (`D/raid_runner/effects.rs:156`), and only that path has a cleanup action (`M/0782:57-58`). | Refuse with `EVENT_CLEANUP_UNSAFE` until a fenced cleanup owner with an exact asset manifest exists. Then R4. |
| World event epochs and rounds | Not controllable by an operator (`M/0172`, `M/3827`). | Out of scope for v1. |

A receiver must offer only `CANCEL` until a later revision accepts another row.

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
- Both requester and approver need a current grant in the Game authority snapshot
  at commit ([GPO-0](gpo-0.md)).

### A.3 Request

`target.world_id` and `reason.ticket_ref` are required. `params` is closed:

| Param | Type | Rule |
| --- | --- | --- |
| `action` | `START`, `STOP`, `CANCEL` | Only `CANCEL` executes in v1. |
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
| `transitioned_at_ms`, new `state_revision` | execution only, `M/3647:163-170` |

The result says that Game will not start this firing. The runner reads the
withdrawal before it reserves, starts or announces (`D/raid_runner.rs:188`, `:256`, `:597`).

### A.5 Refusals

The codes marked *new* are not in the closed `ErrorCode` enum
(`crates/admin/contracts/src/envelope.rs`). The implementing revision adds them. For
a receiver that does not know them, Game sends the fallback.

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
- Receipt, withdrawal and Game ledger entry commit in one transaction. The first two
  exist. The ledger and effect-authority binding is part of the implementation.
- After an unknown commit, Platform reads the retained result. It never sends the
  operation again under a new ID.
- Audit: actor, approver, ticket, definition and revision, targets, window, old and
  new state, preview digest.
- One instance per command, at most 12 Channels, one command in flight per World.
- The database owner reads the clock. A cancel at or after the start refuses.

### A.7 Not available today

- An executor, socket route, agent mapping, schema and vectors for this operation.
- `STOP`, a Channel-scoped firing, and control of world event epochs or rounds.
- A cancel of a firing whose advance announcement was already sent.
- A reason text shown to players when an event is cancelled.

The [event observation v1](gpo-11.md) supplies the instance list. It is opt-in per
environment. The panel needs it, because no operation here lists instances.

## Part B · Activity families for `incident.evidence.timeline.list`

### B.1 Scope

The accepted v1 returns only `case_linked_game_receipt` for a Character
(`crates/admin/agent/src/channel/incident.rs:10-14`). Its closed schemas already name
the families `session_transition` and `sanction_transition` and the subject
`account`; Game refuses them. This part proposes Game producers for the two families
and a version 2 result. It is a history for one assigned case. It is not general
monitoring of players.

Kind `query`, **R1**, version **2**. Permission `game.incident.evidence.read`.
Restricted references need `game.incident.evidence.restricted.read` in addition.
Both apply only inside the assigned case, World and subject.

### B.2 Request

Same closed parameters as v1. `event_families` may now contain
`session_transition` and `sanction_transition`. `subject.type` stays `character`.

### B.3 Result version 2

Version 1 carries no transition kind, so an old receiver cannot show what happened.
Version 2 keeps every v1 field and adds the closed object `transition`:

| Family | `kind` | Detail | Game owner |
| --- | --- | --- | --- |
| `session_transition` | `STARTED` | `session_generation` | `game_durability_reconnect_sessions`, start time `M/0180:5`, set by the database clock `:8-26` |
| `session_transition` | `ENDED` | none | `game_character_session_ends`, `M/0596:10-14`, trigger `:23-38` |
| `sanction_transition` | `APPLIED`, `REVOKED`, `EXPIRED` | `sanction_kind` | receipts `M/2835:26-35`, state streams `:14-23`; staff bans `M/0988:19-33`; staff disconnects `M/0988:38-44` |
| `case_linked_game_receipt` | `RECEIPT` | `operation` | `M/3646:44-54`, projection `:61-105` |

`occurred_at` is the owner's committed database time. `evidence_epoch`,
`source_revision`, redaction, watermark and gap state keep the v1 meaning. A
restricted field stays masked unless the second permission holds.

Never included: chat or private messages, IP addresses, device data, reconnect
material, tokens, raw journal rows, other Characters and the free text of a sanction.

### B.4 How Game records it

- A projection trigger on the owner's row inserts the event in the owner's own
  transaction, only when an enabled scope matches the World and Character. It adds
  no database round trip to a gameplay action. Without a matching scope it writes nothing.
- The v1 event table requires an admin operation and ledger reference, both unique
  (`M/3646:44-54`). The new families need their own table with the key
  `(source_authority, evidence_epoch, event_id)`.
- Coverage starts when the scope is enabled. Earlier history is not filled in, and
  the response reports the start of coverage as a gap.
- A duplicate projection of one owner row is a no-op. A row with the same key and
  other content aborts.

### B.5 Refusals, replay, audit, limits

- `CASE_SCOPE_REQUIRED`, `EVENT_FAMILY_DENIED`, `WINDOW_OUTSIDE_RETENTION`,
  `CURSOR_STALE`, `EVIDENCE_CUT_INCOMPLETE` exist and keep their meaning. A family
  that is not enabled for the scope returns `EVENT_FAMILY_DENIED`.
- Each page binds actor, case, query, evidence cut and policy revision. The same
  operation returns the retained page receipt (`M/3646:144-149`). Access is checked
  again for each page.
- Each page writes a read audit (`M/3646:122-140`) with scope, window, families,
  count and cursor digest, not with the disclosed values.
- Page size 1–100, window at most 7 days, retention 30 days, purge at most 1,000 rows
  per call (`M/3646:154-167`).

### B.6 Not available today

- Any producer for the two families and the version 2 schemas.
- An `account` subject. Scopes are bound to one Character (`M/3646:3-14`). It needs
  new scope columns and a policy decision.
- A history of connection losses, reconnects and Channel switches. Game keeps only
  the last release cause per Character, best effort (`M/5217:34-44`).
- A filter for entries into and returns from private activities. Each uses its own session
  row, so it would show as an extra end and start. The producer must fold these pairs.
- The reason a session ended, and ends of sessions of a Character without a root row.
- A start time for sessions created before `M/0180`.
- Character deaths. The receipts exist (`M/0016:39`) and could be a later family.

## Enablement

The pinned Platform receiver refuses the whole `/hello` when it sees an operation or
version it does not know, as recorded in [GPO-10](gpo-10.md#environment-enablement).
Platform must therefore accept the catalogue first. The agent policy stays off until then.

## Questions for Platform and the owner

1. Is `CANCEL` alone useful as the first release of `world.event.control`?
2. Should Platform map the five new codes, or does it want only the fallbacks?
3. Does Platform accept a version 2 timeline result, or a separate operation?
4. Does the owner approve the two activity families, and 30 days of retention for them?
5. Is an account-wide subject needed? Until decided it stays refused.

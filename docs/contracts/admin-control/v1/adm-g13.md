# ADM-G13 raid and creature controls

Command bodies under [ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md).
The versions below are for Platform negotiation. The Game agent advertises
them only after the effect path and its conformance checks are available in
the configured environment. An absent grant or allowlist keeps them disabled.

| Command and version | Game domain owner | Risk | Successful result body |
|---|---|---|---|
| `world.raid.schedule` v1 | World raid scheduler | R4 | `{"schedule_id":"<UUIDv7>"}` |
| `world.raid.trigger` v1 | World raid scheduler | R4 | `{"firing_id":"<UUIDv7>"}` |
| `world.spawn.creature` v1 | Channel creature authority | R2 | `{"spawn_id":"<UUIDv7>","count":1}` |

Use `game.world.events` and a reason with a case or change reference for all
three commands. Raid effects resolve to the full world, including worlds
with one channel. Require recent requester step-up and a distinct approver
with scope over the world and recent approver step-up for R4 execution.
An authorized requester may dry run before the independent approval.
The R2 spawn profile is confined to a single channel and a bounded set of
ordinary, reversible, reward-free creatures.

## Signed scope and typed parameters

Only `target.world_id` supplies the canonical world UUIDv7. In these profiles
`target.node_id`, `target.character_id`, and `target.account_ref` are null.
Game resolves the current owner from its topology. Spawn takes the distinct
canonical channel UUIDv7 in `params.channel_id`, scoped to that world.

Each params body and nested object is closed. All fields listed are required
except `preview_digest` on a raid dry run. Digests carry 32 bytes with
unpadded base64url encoding. Catalog keys are lowercase, at most 128 ASCII
bytes, and accept lowercase letters, digits, underscore, hyphen and dot
after the operation-specific prefix. Key syntax grants no catalog access.

| Params | Type and meaning | Applies to |
|---|---|---|
| `raid_key` | A `raid:` catalog key. Game resolves its enabled definition and checks a per-environment raid allowlist. | Both raid commands |
| `expected_bundle_digest` | Digest of the pinned running content bundle. | All commands |
| `expected_raid_state_digest` | Game-observed digest binding the raid key, current reset epoch, native schedule revision, active firing and pending ADM reservations. | Both raid commands |
| `expected_channel_set_digest` | Game-observed digest of the ordered set of assigned channels and their owner generations for this world. | Both raid commands |
| `preview_digest` | Digest returned by Game's matching preview. Omit or use null on a dry run. Supply a valid digest on execution. | Both raid commands |
| `scheduled_at_ms`, `start_before_ms` | Positive Unix milliseconds at most 2^53−1. The scheduler may start the firing once in this half-open window. Start must precede the deadline. | Schedule |
| `stage_id` | Canonical UUIDv7 for the native firing. Reserve the execution operation ID ahead of its distinct preview request, then flip the UUID's least significant bit to derive the stage ID. | Schedule |
| `plan_digest`, `plan_expires_at` | Digest of the immutable GPO-0 job plan and its UTC deadline in canonical `YYYY-MM-DDTHH:MM:SS.sssZ` form. The deadline is the same instant as `start_before_ms`. | Schedule |
| `channel_id` | Canonical channel UUIDv7. Game checks membership and the current assignment in the signed world. | Spawn |
| `creature_key` | An `oteryn:creature.` catalog key on the environment's spawn allowlist. | Spawn |
| `position` | Closed `{x,y,z}` integer anchor. `x` and `y` are signed 32-bit map coordinates and `z` is a signed 16-bit floor. | Spawn |
| `count` | Integer 1–16. The Channel allows at most 16 active ADM creatures and enforces the native total actor limit. | Spawn |

### Raid trigger and schedule

Trigger commits one native firing and its channel targets within the signed
command window. The result confirms admission of the firing. The existing
raid runner owns waves, announcements and terminal firing state. The native
trigger currently supports active legacy XML raids without a world-change
prerequisite. It shares the automatic scheduler's global margin, exclusion,
once-per-epoch checks and advance-warning delay. It requires a current
initialized raid schedule and refuses a world with more than 32 assigned
channels or an unavailable target channel.

Schedule commits one immutable reservation and the ADM receipt within the
signed command window. The scheduled start must be in the future and within
the 15-minute scheduling horizon. The reservation binds the definition,
bundle, reset epoch, resolved targets, start bounds and authority evidence.
A conflicting firing or reservation refuses. The native scheduler may consume
the reservation once under its own authorized, expiring stage, with its
firing and stage receipt committed together. The schedule receipt confirms
the reservation. The native stage receipt records whether it fired, expired
or was refused after a precondition changed. Game control must provision the
independent stage decision for the current Game owner. Without a decision the
reservation stops excluding other raids at the deadline. The signed plan has
one stage, `world.raid.schedule.fire`, with the ordered checked channel target
cuts. Its expected revision digest binds the bundle, native raid state and
channel set. The stage's closed params are `raid_key`, `scheduled_at_ms` and
`start_before_ms`. The reservation excludes competing legacy global firings
while it is open. The stage verifies the same raid state cut that admission
pinned, with its own reservation excluded from the digest. Neither operation edits catalog
timers or bypasses the native scheduler's eligibility and exclusion rules.

Recheck target scope, requester and approver grants, bundle, eligibility, reset
epoch and the resolved channel assignments at the effect boundary. Acquire the
native scheduler's world/raid locks so the automatic scheduler and ADM compete
for the same firing and reservation constraints. Re-resolve current fences for
each deferred stage. A missing or changed channel in the approved set refuses
the whole admission or firing. Deferred work expires at its independently
authorized deadline. It cannot extend the original approval or reissue it.
Each admitted firing has a durable ID for channel effects, with generation
fences checked against the current owners during execution.

**Preview.** Return `status: succeeded`, `result: null`, and the existing
`dry_run_preview: {effects,digest}` from the same read-only plan. The ordered
effects list contains `raid_bundle` and `raid_state` rows keyed by the raid key,
then `raid_channel` rows sorted by channel UUID. Their `before_revision` fields
hold the bundle digest, raid state digest and channel owner generation,
respectively. The plan exposes the intended operation, timing and raid key
from the signed request and the pinned catalog/scope from these rows.
`after_revision` mirrors pinned read dependencies, and is null for the raid
state whose revision is allocated at commit. The signed preview carries the
digest of the separate GPO-0 `oteryn.admin-effect-preview.v1` artifact. The
artifact binds the operation, version, signed target, and canonical effect
intent. The proposed `raid_trigger` and `raid_schedule` impact variants
carry the raid key, bundle and raid state digests, and the ordered channel
UUIDs and owner generations. The schedule impact also includes
`scheduled_at_ms` and `start_before_ms`. Game recomputes the artifact from current facts
while holding the effect fence. Changed evidence makes the digest stale.
The approver's authorization also binds the exact immutable plan, with a
distinct operation ID for the execution command. A dry run admits no
firing or reservation and changes no schedule.

Hash the revision cuts with the ADM canonical JSON digest. The raid state
object contains `raid_key`, `reset_epoch`, `schedule_revision`,
`active_firing_id`, and `pending_reservations`. Encode both numeric
revisions as decimal strings and use null for an absent running firing.
An eligible admission has an empty reservation list. Hash the channel set as
the sorted array of `{channel_id, owner_generation}` objects, with each
generation encoded as a decimal string. For schedule, hash the immutable
job exactly as pinned by the signed plan fixture, including the ordered
resolved targets and `expected_revision_digest`. Compute that revision
digest over a canonical two-element JSON array. Its first element is the
string `oteryn.adm-raid-schedule-revisions.v1` and its second element is the
object with `bundle_digest`, `raid_state_digest`, and `channel_set_digest`.

### Creature spawn

Resolve the creature in the pinned bundle and check its allowlist, spawn
budget, placement safety and the current channel owner just before commit.
The channel must place the full requested batch on distinct admissible
positions at the anchor or within two tiles on the same floor. Exclude
blocked and occupied tiles, protection zones, houses and transition tiles.
Use the channel's placement authority under its generation fence and a stable
tile order within the radius. A failed check leaves the entire batch absent.
Admin-spawned creatures must carry native provenance so the runtime can
remove them and suppress loot, experience and quest/achievement credit.
Commit the placement record and receipt atomically. The runtime projects
that record once by spawn ID under the current generation. Report success
only for an authoritative placement with durable completion evidence, and
return the exact count in its receipt. This profile has no dry run.

These profiles mutate World or Channel state and do not take a player target.
Any player session write introduced by a deferred stage still requires its
native current session-generation fence. Host process control remains under
[ADM-03](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md).

## Outcome, refusal and recovery

A committed effect has `status: succeeded`, its closed result body and the
ledger reference in `game_ledger_id`. Keep the existing ADM-01 envelope.
Pre-effect refusals have a null result and preview plus the standard error.
Use `status: expired` for a closed issuance window and `rejected` for other
authoritative pre-effect refusals.

| Code | Retryable | Boundary |
|---|---|---|
| `ADM_UNKNOWN_OPERATION` | No | Unknown operation or version. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_REPLAY`, `ADM_AGENT_SUPERSEDED` | No | Shared authentication, nonce and delivery fences. |
| `ADM_INVALID_PARAMS` | No | Wrong shape, extra field, malformed or missing scope, invalid bounds, or unsupported preview mode. |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | No | Environment allowlists, policy, scoped grants, declared risk or required reason, step-up, approval or preview evidence. |
| `ADM_EXPIRED` | No | The request's signed window has closed or timed out before effect. |
| `ADM_TARGET_NOT_FOUND` | No | Unknown world, channel outside the world, or unknown catalog key. |
| `ADM_PRECONDITION_FAILED` | No | Definition is ineligible or disabled in content, requested tile set cannot be used, or schedule window falls outside the current policy. |
| `ADM_PREVIEW_STALE` | No | R4 execution does not match the current checked preview plan. |
| `ADM_IDEMPOTENCY_CONFLICT` | No | An operation ID already binds a different canonical intent. |
| `ADM_LIMIT_EXCEEDED` | No | Environment spawn cap, budget or bounded preview exceeded. |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY` | Yes | Authoritative pre-effect unavailability or a conflicting raid, reservation or lock. |
| `ADM_INTERNAL` | Yes, once | Unexpected failure with authoritative no-effect evidence. |

Keep `NotIssued`, `ReadFailed`, `IssuedUnknown` and `Committed` distinct. A
failed ledger read or lost reply does not prove absence of an effect. Retain
and return the exact authorized outcome for an identical recorded attempt.
Reconcile an uncertain outcome by issuer, operation ID and canonical binding
under the current owner fence. Atomically write the effect and the authoritative
receipt, then publish the signed result through the shared acknowledgment
journal. Platform never resends an operation ID. Retryability communicates
the refusal class, with any subsequent operator action separately authorized
after resolution under the shared Platform rules.

## Conformance and activation

[Fixtures](fixtures/adm-g13/) contain deterministic test-only signatures for
the execution examples, refusal alternatives and raid previews, with their
closed body schemas. Raid preview examples pin the impact
variants in the shared GPO-0 artifact format. Schema, mode and signature tests
cover structure. Live authority, timing, stale previews, durable effects and
replay require the production-caller suite.
The native trigger prepares a firing and its frozen channel targets in the
caller’s transaction. The mounted `adm_raid_trigger_commit_makes_a_catalog_wave_visible_to_the_channel_runner`
case tests rollback, a stale channel generation, committed wave handoff and
native step replay through the production durability and runner calls.
The dispatch case `adm_raid_trigger_spawns_catalog_creatures_through_the_live_raid_driver`
checks actual creature actors in the Channel after a committed native trigger.
The mounted signed Node dispatch cases exercise refusal, bad input, exact
replay, conflicting reuse and expiry through the production executor.
The raid cases also check stale previews and the schedule case verifies
that the native scheduler consumes one authorized stage. The spawn case
checks an all-or-none placement, the exact Channel generation and the
durable receipt. The Channel carrier test covers hidden reservations,
rollback and the lethal reward guard.

Use GPO-0's strict `authorize_effect` API in the same transaction as the
native trigger and ADM receipt. Save the exact target list from the fenced
plan before staging the firing and targets. Pass the authenticated execution
command and that list, with the signed WorldId and each resolved ChannelId
in separate fields. Roll back the staged writes on refusal. GPO-0 checks
current requester and approver grants against each target and fences
revocation and expiry through commit. [GPO-0 commit-time authority]

Trigger and schedule use GPO-0 approval, typed previews, the effect ledger
and delivery attempts. Enable their signed trust operation grants and set
the Game Server `[admin].raid_allowlist` per environment. Also set
`[admin].raid_schedule_enabled` for schedule admission and consumption.
Enable spawn with its signed trust operation grant and the Game Server
`[admin].creature_spawn_allowlist`. The current ADM agent has one local
GameNode route. Spawn uses the Channel owned by that node and refuses an
assigned Channel on another node with `ADM_TARGET_UNAVAILABLE`. The
placement uses the current bundle Map and Ground census. It reserves the
complete batch while the transaction is in flight. The Channel uses the
durable placement and receipt to publish the actors through the current
generation or to release the reservation after authoritative rollback.
Lethal settlement consults the actor's spawn provenance before awards.

[GPO-0 commit-time authority]: https://github.com/Oteryn/Oteryn-Game/blob/b5dbc6542c741751d1e86e6172def94f598a41cb/docs/contracts/admin-control/v1/gpo-0.md#commit-time-authority

# GPO-2 in-world broadcast

## §9 world.broadcast.publish v1

**Acceptance.** The Game-owned planning contract is accepted for test, pre-production and staging. The ADM executor and channel delivery are pending. Enabling production requires a separate owner decision.

This is an ADM v1 command for a scoped senior GM holding `game.world.broadcast`. The existing `world.broadcast` command keeps its own contract. The target contains the canonical lowercase UUIDv7 `world_id`. Node, character and account selectors are forbidden. The command requires a reason code, reason text, a case reference in `reason.ticket_ref`, and step-up within the previous five minutes.

### Closed parameters

| Member | Type and constraints |
|---|---|
| `audience` | Exactly `{"kind":"WORLD"}` or `{"kind":"CHANNEL","channel_id":"<canonical UUIDv7>"}`. The selected channel must belong to the target world. |
| `locale` | Two or three lowercase ASCII letters, optionally followed by a hyphen and two uppercase ASCII region letters. A template must exist in exactly this locale. |
| `message` | Exactly `{"kind":"TEXT","text":"…"}` or `{"kind":"TEMPLATE","template_id":"…","template_revision":"…","substitutions":{}}`. The template ID and substitution keys start with a lowercase ASCII letter, use lowercase letters, digits or underscores, and are at most 32 bytes. The current enabled template revision must match. |
| `starts_at`, `broadcast_expires_at` | UTC RFC3339 strings at whole-second precision, with a literal `Z`. Expiry follows the start by at most 15 minutes. Preview and admission require an unexpired schedule and a start at most 24 hours ahead. |
| `expected_topology_revision` | Positive signed-64-bit integer encoded as a canonical decimal string. |
| `plan_expires_at`, `stage_ids`, `plan_digest` | The [signed job plan](#signed-job-plan). Required on execution. A dry run carries all three or none. |
| `preview_digest` | Required on execution. Omit on dry run. |

Rendered text must contain a non-whitespace character and fit in 255 UTF-8 bytes, the native server-notification limit. Game rejects Unicode control characters, U+061C, U+200E–U+200F, U+2028–U+202E and U+2066–U+2069. Templates use named `{key}` tokens. Requests supply the exact token set with at most eight substitutions of at most 64 UTF-8 bytes each under the same text restrictions. Replacement is literal and single-pass. Template revisions use the topology revision's integer encoding.

### Signed job plan

The command signs one deferred stage for each Channel, with the same three flat members as `guild.disband`. A dry run without them returns the Channels Game resolved. The signer builds the plan from that scope and sends a second dry run with the members, whose `preview_digest` is the one to approve and execute.

- `plan_expires_at` equals `broadcast_expires_at`.
- `stage_ids` has one canonical UUIDv7 for each Channel of `scope.channel_ids`, all different, in the scope's order. A broadcast to more than 32 Channels cannot be planned and returns `ADM_LIMIT_EXCEEDED`.
- `plan_digest` is SHA-256 over the RFC 8785 form of the GPO-0 job plan (`contract`, `job_id`, `expires_at`, `stages`), encoded as unpadded base64url. `job_id` is derived from `stage_ids` as in [ADM-G12](adm-g12.md#deferred-job-identity). The execution uses it as `admin_operation_id`; a dry run must use another ID.

Every stage has the operation `world.broadcast.publish.channel`, the `deadline` `plan_expires_at`, the single target `{"world_id":"…","channel_id":"…"}` and the params `{"expected_topology_revision":"…"}`. Its `expected_revision_digest` is the digest of the JSON array `[world_id, channel_id, expected_topology_revision, operation]`.

Game rebuilds the plan on every dry run that carries the members and on every execution. A different digest or number of stages is `ADM_PREVIEW_STALE`. A missing member, a repeated stage ID, another expiry or a wrong `admin_operation_id` is `ADM_INVALID_PARAMS`.

[Signed job plan vector](fixtures/gpo-2/publish-job-plan.json) holds the dry run, its preview, the plan and the execution. It pins the signature and the plan only: its execution has empty `approvals`, so it is not an admissible R4 command, which also needs the [second independent approver](#game-owned-planning-and-rollout). The older `publish-request.json` has no job plan. It stays a valid signature vector, but Game no longer accepts that shape for an execution.

### Game-owned planning and rollout

Migration 3638 installs the roster and approved-template owner. The Game control role provisions complete canonical channel rosters and approved templates in each environment's Game database. Newly provisioned rows default to disabled. Topology coverage requires an enabled roster with a current lease. A topology producer must invalidate the lease before changing canonical membership and advance the revision before enabling the replacement roster. Runtime placement records describe custody and cannot certify complete canonical coverage. The runtime role can lock and read the provisioned evidence in its transaction. Platform submits through ADM and has no Game database write role.

Game classifies the resolved audience as R3 when one selected channel is a strict subset of the world. A `WORLD` selector or a `CHANNEL` selector in a one-channel world requires R4. If coverage cannot be proven, Game refuses. The dry run can resolve R4 before an independent approver signs. Admission requires a second independent approver with current permission and audience scope and evidence less than 30 minutes old, bound to the intent, preview digest and material revisions.

The production planning seam is `resolve_broadcast_plan`. It uses the Game clock and locks the topology and template revisions in the caller's transaction. The ADM caller must authenticate and independently authorize before exposing a preview. Execution must use this seam inside its commit transaction and separately prove current actor and approver authority, enforce expiry, and commit admission and the receipt. GPO-0 owns that authority and transaction integration. The operation is absent from executor advertisement on this branch.

### Result schema v1

The closed `preview` result contains a Game-resolved scope, schedule, locale, optional template ID and revision, rendered message and message digest. When the request signs a job plan, the preview object also carries its `plan_digest`, so the approval covers the job; otherwise the member is absent. Its `preview_digest` is SHA-256 over the RFC 8785 canonical array of operation name, operation version, actor ID, actor permission, reason, requested risk, preview object, typed audience selector and typed source message, encoded as unpadded base64url. The message digest is the same hash and encoding over the canonical JSON string of rendered text. The ADM `dry_run_preview.digest` carries the same preview digest. The preview creates no admission or dispatch effect.

The closed `scheduled` result carries the broadcast ID, admitted scope, message digest and approved schedule. ADM admission succeeds when the plan and receipt are durable. The panel reports scheduled until Game's separately authorized channel stages supply publication evidence or a terminal refusal. Each planned stage has an immutable identity for its broadcast and channel, a deadline and a durable publication outcome and time. Counts, when available, describe dispatch. Any content already delivered to players cannot be retracted.

### Admission and dispatch contract to implement

Admission binds the authenticated issuer, logical operation ID and intent digest to one broadcast. Exact replay reads the retained receipt. Reuse with conflicting intent returns `ADM_IDEMPOTENCY_CONFLICT`. Before ADM expiry, persist the exact schedule, source and rendered message digests, audience, effective risk, revisions, actor and approval binding, and stage deadlines together with the receipt.

Rate policy is one broadcast per channel per rolling 60 seconds and one whole-world broadcast per world per rolling five minutes. Admission must account for overlapping reserved start times. Dispatch checks the same intervals against actual stage publication and applies the world limit once to the broadcast. Stage publication requires the admitted schedule and an independent Game stage fence, current topology and custody, matching channel and message and current rate policy. Publication is allowed from the scheduled start until the earlier of stage deadline and broadcast expiry. Changed audience or risk stops remaining work. An expired ADM envelope grants no stage authority. Persist an attempt before publication, deduplicate at the publication owner, and require durable evidence for a terminal publication receipt. At deadline, reconcile an uncertain attempt without issuing again. Require a fresh preview and any applicable approval for reconciled unpublished work under a new operation ID.

Both legacy `world.broadcast` and `world.broadcast.publish` must call the GameNode's
`publish_channel_broadcast` effect for each authorized Channel stage. It
checks the live runtime scope and ownership generation and uses the existing
Channel notification queue. The wrappers supply a stable per-Channel
publication ID and keep the current durable assignment and authorization
fences held through the call. The queue retains a replay result in the live
owner. Durable outcome evidence and reconciliation belong to the stage owner.

`NotIssued` is a definitive pre-effect disposition. `ReadFailed` identifies an unavailable evidence read. `IssuedUnknown` requires reconciliation by Game. `Committed` requires authoritative receipt evidence. Platform does not resend operation IDs. Application-layer retryability permits a fresh request after definitive refusal and any applicable controls.

### Refusals

| Code | Retryable | Meaning |
|---|---|---|
| `AUDIENCE_NOT_ALLOWED` | No | Missing, disabled or expired coverage, or channel outside the world. |
| `MESSAGE_INVALID` | No | Invalid locale, template arguments or rendered text. |
| `TEMPLATE_STALE` | No | Template absent, disabled or at a different locale revision. |
| `BROADCAST_RATE_LIMITED` | Yes | World or channel rate policy blocks admission or dispatch. |
| `BROADCAST_EXPIRED` | No | Broadcast window ended. |
| `ADM_RISK_CLASS_MISMATCH` | No | Claimed risk below the Game-derived minimum. |
| `ADM_PREVIEW_STALE` | No | Topology revision differs or the commit comparison fails. |
| `ADM_INVALID_PARAMS` | No | Invalid target, parameter shape or schedule. |
| `ADM_LIMIT_EXCEEDED` | No | The signed job would need more than 32 Channel stages. |
| `ADM_CONTROL_MISSING` | No | Required reason, case, step-up or approval evidence is missing. |
| `ADM_FORBIDDEN` | No | Actor or approver permission or scope fails. |
| `ADM_EXPIRED` | No | ADM request window ended. |
| `ADM_IDEMPOTENCY_CONFLICT` | No | A durable binding owns the logical operation ID for a different intent. |
| `ADM_UNKNOWN_OPERATION` | No | The operation or its version is unavailable. |
| `ADM_BUSY` | Yes | Concurrent work holds the Game evidence fence. |
| `ADM_TARGET_UNAVAILABLE` | Yes | The Game owner is unavailable before issuance. |
| `ADM_INTERNAL` | Yes | Game could not construct the response before issuance. |

Shared ADM authentication, signature, nonce and agent ownership errors follow the common contract. The signed operation examples and refusal vectors are in [fixtures/gpo-2](fixtures/gpo-2/). The scheduled vector pins the planned admission result shape. The Game commit cited in the hand-off pins these fixtures and the generated schema pair.

Platform source [§9 in-world broadcast](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#9-in-world-broadcast), [capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md) and [canonical topology identifiers](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_WORLD_TOPOLOGY_CONTRACT.md#canonical-identities).

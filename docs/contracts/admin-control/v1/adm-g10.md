# ADM-G10 stats and GM grant profiles

Operation v1 profiles for [ADM-02 §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#8-delivery-plan). The contracts and vectors describe the Game wire. Provision both the node opt-in and the agent policy for the exact environment and WorldId before advertising either operation.

| Operation | Version | Kind | Minimum tier | Permission |
| --- | --- | --- | --- | --- |
| `player.stats.set` | 1 | command | R3 | `game.player.value.write` |
| `player.gm.grant` | 1 | command | R3 | `game.staff.admin` |

## Common wire and controls

Use the [ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) envelope and the [ratified Platform framing](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md). Both commands require `target.account_ref` (Platform account UUID), `target.character_id` and `target.world_id` (canonical Game IDs), with `target.node_id` null. Game resolves the account/character/placement binding in the configured environment. These commands are world-scoped. If placement has a channel, Game resolves its distinct ChannelId under the WorldId and fences that placement. A channel is never accepted in place of a world.

The requester needs the operation grant, world scope, reason with case/change reference in `reason.ticket_ref`, and step-up within five minutes of issuance. R3 needs no second approval. A Game policy raised to R4 allows the requester to obtain a dry run before approval. R4 execution requires distinct current approver authority, the shared approval profile and a matching preview. Keep the profile disabled at R4 until GPO-0 can enforce those controls. Neither command delegates host authority or initiates a lifecycle action under [ADM-03](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md).

The operation JSON Schemas in [the fixture directory](fixtures/adm-g10/) expose `#/$defs/params` and `#/$defs/result`. Every object is closed, including nested stats objects. Game exports the operation payload schemas from the contracts catalog. Omit unused optional fields. Null is accepted only where specified. A character revision is a positive u64 decimal string. Encode wide integers in canonical decimal without a sign or leading zeroes. Bounds involving a resolved domain or current state are checked by Game after typed decoding.

### Preview and terminal variants

- A successful dry run has `status=succeeded`, `result=null` and the existing closed `dry_run_preview={effects,digest}`. It writes no domain effect, effective revision, or effect outbox event. The preview has its own operation ID. Effects identify the aggregate and expected before/after revisions.
- At R3 a preview is optional. Execution may carry its digest in `params.preview_digest`. At R4 execution must carry it. A dry run omits this member. The GPO-0 digest binds the environment, requester, operation/version, signed target, canonical intent with the digest member removed, and trusted domain preview evidence. Re-evaluate the bound evidence inside the same fence used for execution. A missing required digest is `ADM_CONTROL_MISSING`. A supplied digest that no longer matches is `ADM_PREVIEW_STALE`. The vectors pin the exact typed GPO-0 preview artifacts. Their digest uses base64url without padding of SHA-256 over JCS of the recorded digest input.
- A successful execution has `status=succeeded`, the closed operation result and `dry_run_preview=null`. Put the durable receipt reference, effective revision and audit event IDs in the existing envelope fields. The two commands have immediate terminal effects, with no accepted or progress result body.
- A final refusal uses `status=rejected`, or `status=expired` for `ADM_EXPIRED`. It carries a closed error, null result and null preview. A refusal after shared attempt admission needs a durable no-effect disposition that prevents a later commit, with the authenticated evidence exposed through GPO-0. The body remains closed in v1.

### Refusals

| Code | Retryable | Condition |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | no | Unsupported version, disabled operation or operation absent from the agent advertisement |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | no | Environment trust or signature validation failed |
| `ADM_EXPIRED`, `ADM_REPLAY` | no | Request freshness check failed or transport nonce was reused |
| `ADM_INVALID_PARAMS` | no | Closed schema, canonical encoding or input bounds violation |
| `ADM_FORBIDDEN` | no | Current requester permission/scope or required approver authority denied |
| `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | no | Signed risk below policy or required controls missing |
| `ADM_TARGET_NOT_FOUND` | no | Canonical target absent or outside the agent's route |
| `ADM_PRECONDITION_FAILED` | no | Ownership, domain revisions, target state or domain invariants failed |
| `ADM_PREVIEW_STALE` | no | Bound preview evidence no longer matches |
| `ADM_IDEMPOTENCY_CONFLICT` | no | Same issuer and logical ID used for a different canonical intent |
| `ADM_AGENT_SUPERSEDED` | no | Serving agent delivery epoch no longer owns the attempt |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY` | yes | Unavailable dependency or competing writer, with a proven pre-issue or fenced no-effect disposition |
| `ADM_INTERNAL` | yes, once | Unexpected failure with verified no-effect evidence and a durable record |

Retryability does not authorize Platform to resend an operation ID. Platform reconciles the original delivery and may submit a fresh intent only after authoritative no-effect evidence, a fresh eligibility check and a new authorized decision. Transport replay of a captured signed command is `ADM_REPLAY`. An internal lookup of the same issuer, operation ID and intent returns the original durable outcome, including after expiry, without renewing the execution window. After admission checks, resolve any occupied identity before trying to apply its new parameters or revalidate its preview. A changed intent under that identity conflicts. An expired fresh attempt cannot execute. A local transport replay refusal never replaces a signed outcome already associated with the original delivery.

## `player.stats.set` v1

The closed params require `expected_character_revision` and nonempty `changes`. Optional `preview_digest` follows the common rule. A change replaces the specified value. Absent members retain their values.

| Change | Wire type and meaning |
| --- | --- |
| `progression` | `{level,total_experience}`. Level is a positive u32 and total experience is a nonnegative i64 decimal string. Both must correspond to the same level on the pinned XP curve. |
| `skills` | Nonempty object keyed by `fist`, `club`, `sword`, `axe`, `distance`, `shielding`, `fishing`. Each value is `{level,tries}`, with level 10–1000 and tries a nonnegative i64 decimal string. |
| `magic` | `{level,mana_spent}`, with level 0–1000 and mana spent a nonnegative i64 decimal string. |
| `health`, `mana` | Current values, positive i32 health and nonnegative i32 mana, bounded by the post-change maximums. |
| `capacity_centi_ounces` | Base capacity override, u32 in centi-ounces, before other capacity modifiers. The native pickup, inventory and bazaar readers consume the persisted override under their existing Character Authority fences. |
| `stamina_minutes` | Integer 0–2520. |
| `blessings` | Full replacement of the character-held blessing keys, sorted lexicographically and unique, at most 32. An empty array clears the holdings. Each key must resolve to the world's blessing catalog. Store-owned copies retain their existing custody and provenance. |

Result is `{before,after}`. Both objects have the same members as the requested changes, including the same selected skill keys. Values come from the committed before/after state. Derived impacts are bound in the preview and domain receipt. Reject an empty patch, a patch that leaves the entire applied state unchanged, or a combination that would violate Game's progression, build, vitals, or blessing rules.

Character Authority owns the write. V1 requires an offline character and no pending respawn, handoff or unreconciled authority. Recheck account, placement, character revision, current session generation and absence of a live writer under the same fence that serializes admission, logout and resume. A retained offline snapshot alone cannot authorize the write. Bind the preview to that generation and the pinned domain rules used to calculate the result.

The existing [XP receipt](../../../../apps/game-server/migrations/0009_character_progression.sql) and [build receipt](../../../../apps/game-server/migrations/0030_character_build_state.sql) chains distinguish earned progression and death. A new administrative correction must participate in the owning consistency guards and the native reload/publication paths. For characters with no override the base capacity follows [native derivation](../../protocol-oteryn/v1/inventory-capacity-v1.md). Health or mana edits require a saved position in the current world. An edit must never be represented as earned XP, training, a death, or a store purchase.

## `player.gm.grant` v1

The closed params require `principal`, `expected_roster_revision` (lowercase SHA-256 of the currently loaded roster artifact) and `grant_expires_at` (UTC RFC3339 seconds), with optional `preview_digest`. The principal is a Game staff signer principal of 1–64 ASCII letters, digits or `_.@-`. The signed target binds one character and world. The grant has the fixed `GM` role and expires at the stated time, which must be strictly later than the commit and within the environment's configured maximum grant lifetime. That expiry is distinct from the request deadline.

Resolve the principal and exact key fingerprint from independently verified staff enrollment and verify its binding to the target account and character. Enforce the world scope and expiry at native authorization time, and reject an existing active or pending binding rather than replacing or expanding it. The accepted grant is eligibility for the next independently verified roster reload. It supplies no native signing key and confers no Platform rights. Preserve the existing [off-host roster trust](../../../../crates/gameplay/durability/src/durability/staff/trust.rs) and [owner-only activation](../../../../apps/game-server/migrations/0170_staff_actions.sql). Game-effect authorization cannot install or replace the roster trust root. Game control provisions the exact signer enrollment and publishes a successor signed roster. After the existing verified reload, native authorization reads the exact enrollment revision, signer fingerprint, account, character, world and expiry under the native roster and session fences. A changed or disabled enrollment removes eligibility. Bind the preview to the current enrollment and roster head and recheck both before staging the grant.

Result is `{principal,role,grant_expires_at,activation}` with `role=GM` and `activation=pending_roster_reload`. Success means the grant decision is durable. Active native authority follows only from a verified reload and current scope, expiry and session checks.

## Effect boundary and qualification

1. The GPO-0 delivery owner resolves the immutable request, trusted environment, operation identity and current attempt. It authenticates the commit-time grant decision for this exact operation, actor and target, and serializes grant revocation with the effect.
2. The domain owner acquires the canonical target fence and rechecks eligibility, applicable revisions, preview evidence and request deadline. The shared authority and attempt fences remain in force through commit.
3. Commit the domain effect, append-only ADM receipt, attempt completion and restricted ANL `ADMIN_ACTION` outbox event together. Record source `ADMIN`, the operation ID as causation, the reason reference and the checked authority decision/revisions. Any domain publication uses administrative provenance. Dry-run and no-effect outcomes emit no effect event.
4. Keep `NotIssued`, `ReadFailed`, `IssuedUnknown` and `Committed` distinct. A read failure supplies no evidence about the effect. After uncertain issuance, reconcile under the original attempt and owner epoch instead of returning a guessed refusal or applying the effect again. Recover a committed receipt through the shared authenticated ledger and republish the original signed result through the result journal.

The optional node configuration `[admin.value_changes]` uses `stats_set`, `gm_grant`, and `maximum_gm_lifetime_seconds`. An absent section disables both handlers. The agent advertises an operation only when its environment trust and exact WorldId policy entry are present. Install the matching GPO-0 effect authority and owner epoch in that Game database. Both profiles are intended for test, pre-production and staging under the current GPO-0 ratification.

Before advertising either operation, require per-environment opt-in, Platform catalog support for the exact version, and GPO-0 environment trust, effect authorization/revocation ordering, preview digest, durable effect ledger, owner-epoch attempt fencing, and authenticated receipt/no-effect recovery. The [Platform proposed operations](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#shared-controls-and-wire-conventions) and [capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/architecture/PANELS_CAPABILITY_MATRIX.md) supply the shared consumer controls. They do not establish either operation's rollout.

Each production caller must be qualified for success, forbidden/no-effect, malformed input, exact receipt recovery, conflicting logical-ID reuse, expired execution and stale preview. Exercise authority revocation ordered before commit, a competing session or roster revision at commit, and a lost result acknowledgment after commit. Assert the effect, receipt and `ADMIN` event are atomic and a repeat yields no additional effect. Use the mounted PostgreSQL case conventions for the durable path.

# GPO-5 character rescue

## §6 Stuck-character rescue or teleport

**ACCEPTED** for test, pre-production and staging. Production requires a separate
owner decision. The Game operator enables this profile for the environment and
Channel after the [rollout prerequisites](#environment-enablement-and-gpo-0-integration)
are met.

The ADM command is `character.rescue.teleport` version **1**, with permission
`game.player.rescue` and risk **R3**. The Platform actor submits a reason code,
reason text and case reference in the signed envelope. The actor needs a step-up
within five minutes before issuance. Game dry runs and executions use distinct
operation IDs. Execution requires the digest of an issued Game preview. This
profile requires one actor. See Platform's [§6 proposed operation][proposal] and
[panel capability matrix][matrix].

### Request v1

The closed ADM target requires `account_ref`, `character_id` and `world_id`
as canonical UUIDv7 strings. `node_id` is null or absent. Game validates
ownership against the active Character root.

| Closed parameter | Type and meaning |
| --- | --- |
| `channel_id` | Canonical UUIDv7 of the last admitted Channel, scoped under the signed World. |
| `expected_location_revision` | Two positive canonical decimal u64 values separated by a colon. The values are the stored character lease generation and position write sequence, in that order. |
| `stuck_evidence_ref` | Opaque case evidence reference, up to 160 ASCII characters. The first character is alphanumeric. Subsequent characters may also use `._:/-`. |
| `safe_destination_id` | Opaque Game allowlist key, one to 64 ASCII lowercase letters, digits, underscores or hyphens, starting with a letter. |
| `destination_policy_revision` | Positive canonical decimal u64 string for the allowlisted destination. |
| `expected_session_generation` | Nullable positive canonical decimal u64 string. An offline execution requires null or omission. |
| `preview_digest` | Canonical unpadded base64url SHA-256. Required for execution. Omit it or set it to null for a dry run. |

The case reference uses the evidence reference syntax. The reason code and reason
text are nonempty and bounded to 64 and 1,024 UTF-8 bytes respectively. Version 1
refuses a Character with a live, reconnectable or pending session. The owner also
refuses a held account, an outstanding respawn, an unsupported transition or a
saved position whose Channel, lease or frame cannot be established. Operators
allowlist safe public Channel cells such as a temple. The node checks the
allowlisted cell against the pinned bundle, current public collision and zone
facts, and House boundaries. A pending or active confinement blocks this
profile. Game holds the admission, topology, content, destination policy and
movement restriction fences over the decision and effect.

### Results and refusals v1

Dry run and execution both use terminal `succeeded`. A dry run has `result: null`
and the existing closed ADM `dry_run_preview` with two effects
(`character_placement` and `character_rescue_destination`). It records preview
evidence but leaves placement unchanged. Execution has `dry_run_preview: null`
and exactly these four result members.

| Result member | Meaning |
| --- | --- |
| `prior_location_ref` | Opaque digest of the Character and prior location revision. Contains no coordinates. |
| `resolved_destination_id` | Game allowlist key used for the move. |
| `location_revision` | New durable position revision. |
| `relocation_receipt` | Logical operation UUID of the committed relocation. |

The closed payloads have schema version **1**. There is no deferred or progress
state in this synchronous operation. Signed success carries the Game ledger ID.
The stored placement is applied by ordinary admission, which checks the admitted
map and current tile conditions again.

| Wire code | Panel meaning | Retryable |
| --- | --- | --- |
| `ADM_PRECONDITION_FAILED` | Rescue ineligible, destination absent or unsafe, or session generation incompatible with an offline target. | No |
| `ADM_BUSY` | Character state busy or a fenced change is in progress. | Yes |
| `ADM_FORBIDDEN` | Permission, scope, authorization evidence, or movement restrictions deny placement. | No |
| `ADM_TARGET_NOT_FOUND` | Target or route binding cannot be established. | No |
| `ADM_INVALID_PARAMS`, `ADM_CONTROL_MISSING`, `ADM_RISK_CLASS_MISMATCH` | Invalid fields, missing bounded case or step-up evidence, or wrong tier. | No |
| `ADM_PREVIEW_STALE` | Missing, changed or unissued preview, or changed location or destination revision at execution. | No |
| `ADM_IDEMPOTENCY_CONFLICT` | Conflicting logical or request identity. | No |
| `ADM_EXPIRED` | Execution window has closed. Status is `expired`. | No |
| `ADM_UNKNOWN_OPERATION`, `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_REPLAY`, `ADM_LIMIT_EXCEEDED` | Shared ADM admission refusals. | No |
| `ADM_TARGET_UNAVAILABLE`, `ADM_INTERNAL` | Authoritative pre-effect refusal when the target or required service is unavailable. | Yes |

Other table entries use `rejected`. Retryable means the condition can change.
Platform reconciles by the original ID and uses a fresh submission for a new
effect. It never resends an operation ID. A node `NotIssued` is a known
pre-effect refusal. `ReadFailed` and `IssuedUnknown` leave delivery unresolved.
`Committed` has a durable receipt. Internal delivery retries can return the
original signed body. Conflicting intent reuse changes no placement.

### Preview binding and audit

Game computes `SHA-256(JCS(value))` encoded as unpadded base64url. The v1 effect
intent value is the ordered array of the literal
`character.rescue.teleport.intent.v1`, the ADM target, actor ID, reason and
typed parameter object without `preview_digest`. The preview value is the
ordered array of `character.rescue.teleport.preview.v1`, trusted issuer, effect
intent digest and the Game placement decision. The decision binds the World,
Channel, owner generation, source and successor revisions, allowlisted cell and
policy revision, movement restriction decision and revision, placement frame
character lease generation, content activation sequence and reset epoch. The signed preview exposes only the closed
effect references and their revisions. The restricted fixture
`preview-digest.json` gives the canonical digest input for a synthetic case.

Game checks the preview against current facts under the placement fence and
checks its issuer against the retained dry-run record. It binds a committed
receipt to issuer, operation ID and intent digest and stores it in the same
transaction as the ordered position write, decision audit and ADM ledger.
Exact socket replay reads the immutable receipt before considering a second
write. The node's `relocate_character` effect owns that write independently
of the ADM operation and can be shared by the legacy teleport handler. A stale
lease or position key cannot advance the write. The audit
retains source and destination references, both involved revisions, the
restriction decision and the commit-boundary authorization revision.

### Environment enablement and GPO-0 integration

Omit `character.rescue.teleport` from the agent policy for the pinned Platform receiver.
Keep its v1 advertisement disabled until the Platform catalogue supports
that operation and version. The current agent omits the operation from
`/hello`. Once the local rescue gate is lifted, the pin would reject an
advertisement for this operation with `400 ADM_UNKNOWN_OPERATION`.
[Platform catalogue phase-2 names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other hello names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
· [HTTP error](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L142-L144)

The agent must have an explicit operation grant for the serving World. Game
control must publish the destination for the exact World and Channel and active
content pin. The migration publishes zero destinations. Game also requires
current movement-restriction policy evidence. The Platform-facing operation
stays disabled until GPO-0 supplies the local
`public.game_admin_authorize_character_rescue(jsonb,uuid,uuid,numeric,text)`
adapter. Its arguments are the NodeAdminRequest, World, Channel, owner
generation and canonical intent digest. A single row of `issuer text` and
`authorization_revision text` means the request passed the current bound
signer, route, actor and scope checks. The adapter acquires the GPO-0
authorization and revocation fence in the caller's transaction, with locks
held through commit. The adapter verifies the authenticated delivery route
and owner epoch for the request. The GPO-0 delivery owner fences superseded
attempts and closes authoritative no-effect outcomes. No row means denied. Game checks this interface before
receipt access and again immediately before the effect. The issuer must be
stable across signer rotation. This adapter does not issue attempts or
introduce request reissuance.

The panel needs a Game-owned read carrying the remembered Channel, location
revision and destination policy revision before submission. Exposing those
fields through the existing character dossier requires a versioned read
profile. Game control can read the same inputs for isolated qualification.

Platform can copy the signed requests, preview, success, refusal set and
provenance files from [fixtures/gpo-5](fixtures/gpo-5/) at the Game delivery
commit. The public key in the provenance file is for fixture verification
only. The provenance file pins the Game commit containing the signed vectors.

[proposal]: https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#6-stuck-character-rescue-or-teleport
[matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/architecture/PANELS_CAPABILITY_MATRIX.md

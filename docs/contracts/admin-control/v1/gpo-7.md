# GPO-7 staff character rename

## 1. Acceptance and routing

Accepted for test, pre-production and staging. Production activation requires a
separate owner decision. This is the Character Services revision 3 staff
rename profile, carried only as the ADM command `character.rename.staff`
operation version **1**. The native mapping is `RenameCharacter` under the
staff issuer, with the ADM operation ID serving as its Character Services
operation ID. Character Authority and its global name registry own the effect. Platform attests the decision in a
signed ADM request. Its agent delivers the request to the private GameNode
socket and publishes the signed Game result.

The required permission is `game.player.rename.staff` at R3. The requester
supplies reason and case evidence and steps up at or within five minutes
before issuance. The signed window is at most five minutes. This profile
requires a successful Game dry run before execution and uses one requester.

Omit `character.rename.staff` from the agent policy for the pinned Platform receiver.
Keep its v1 advertisement disabled until the Platform catalogue supports
that operation and version. With a matching World policy and node route, the
agent sends this advertisement and the pin rejects the entire `/hello` with
`400 ADM_UNKNOWN_OPERATION`. The agent exits startup before polling.
[Platform catalogue phase-2 names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other hello names](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
· [HTTP error](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L142-L144)

Once the Platform catalogue supports the v1 advertisement, enable it with a
node route and an explicit operation policy for its World. The Game owner
also requires a Game control grant for the local environment, signer, actor
and World. Migration 3643
installs an empty grant roster. Game control enables a scope by installing
the actor's environment-specific public key and its validity window in
`game_character_staff_rename_grants`. Revocation deletes the grant. A replacement
gets a new authority revision. Game control owns the grant roster, and
Character Authority owns the Character tables.

## 2. Closed request

Use the existing ADM request envelope with `kind: "command"`,
`risk_class: "R3"` and empty `approvals`. The signed operation ID is the
Character Authority staff operation ID under the
`OTERYN_PLATFORM_CHARACTER_STAFF_AUTHORITY` issuer. The target uses
`account_ref`, `character_id` and `world_id` as canonical lowercase UUIDv7
strings. `node_id` is null. Game resolves the target World to the scoped
GameNode and checks its separate Channel custody. `reason.code` and
`reason.text` are required. `reason.ticket_ref` is the case ID.

| Parameter | Type and meaning |
| --- | --- |
| `expected_character_revision` | Positive canonical unsigned 64-bit decimal string. |
| `requested_name` | String bounded to 128 UTF-8 bytes at the envelope. Character naming policy CHAR-NAME-1 validates the actual display name. |
| `evidence_ref` | Opaque, nonblank reference, 1–128 UTF-8 bytes, without control characters. Case ID and reason code use the same reference bounds. Reason text is nonblank and at most 1,024 UTF-8 bytes. |
| `namelock_ref` | Optional closed object with `sanction_stream_id` (canonical lowercase UUIDv7) and `decision_revision` (positive canonical signed-64-bit decimal string). Game checks the exact active projected namelock, revision, account and Character. |
| `preview_digest` | Optional unpadded base64url SHA-256. Omit or set null when `dry_run` is true. Required for execution. |

Optional parameters accept null or omission. Unknown members, including
duplicated envelope facts in `params`, are rejected. The signed staff decision
and Game grant authorize the correction independently of paid-service
reservations. A moderation change uses its own operation and receipt.

## 3. Preview, result and refusals

A successful dry run has ADM status `succeeded`, a Game ledger ID, null
`result` and the closed ADM `dry_run_preview`. One `character` effect names
the target and before and planned after revisions. Its digest is base64url
SHA-256 over JCS encoding of the array
`["character.rename.staff/v1/preview", effect_intent_digest, grant_revision, previous_name, effects]`.
The effect intent digest is computed over the issuer, operation, version,
actor ID, target, reason, expected Character revision, requested name,
evidence reference and namelock reference in that order. Absent namelock is
JSON null. Game records the preview receipt without changing Character,
name holds, or projection. Platform uses a new request and logical operation
ID for the actual effect. Game requires the supplied digest to refer to a
Game-issued preview and match the recalculated effect under the same fences.

Successful execution returns a closed **v1** `result` with exactly these
string members.

| Member | Meaning |
| --- | --- |
| `previous_name` | Restricted name before correction. |
| `name` | Accepted CHAR-NAME-1 display spelling. |
| `character_revision` | Resulting Character revision, also in envelope `effective_revision`. |
| `projection_epoch` | Character Services projection epoch captured by the committed outbox row. |
| `projection_revision` | Corresponding account-scoped service projection revision. |

This bounded operation emits a terminal response. Refusals have null
`result` and preview. ADM expiry uses `expired`, and other refusals use
`rejected`. All native codes have `retryable: false`.

| Refusal | Condition |
| --- | --- |
| `CHAR_CMD_NAME_INVALID` | Display name fails CHAR-NAME-1. |
| `CHAR_CMD_NAME_UNAVAILABLE` | Its case-folded, space-stripped global key is already occupied, held, reserved by Store, or equal to the current key. Neither the current nor a former owner can claim a held key during the standard 30 days. |
| `CHAR_CMD_OWNER_MISMATCH` | The Character is absent or its current account or World differs from the target. |
| `CHAR_CMD_CHARACTER_IN_SESSION` | A live or reconnectable Character session or an outstanding holder prevents the offline transition. |
| `CHAR_CMD_STALE_PRECONDITION` | The expected revision or lifecycle fails preview, a conflicting lifecycle or paid service blocks preview, or the referenced namelock differs from the current projection. |
| `ADM_PREVIEW_STALE` | Execution has a missing, unissued or changed digest, or the Character revision or lifecycle precondition no longer holds. |
| `ADM_IDEMPOTENCY_CONFLICT` | A retained logical operation or request identity is bound to conflicting intent. |
| `ADM_EXPIRED`, `ADM_CONTROL_MISSING`, `ADM_RISK_CLASS_MISMATCH`, `ADM_PRECONDITION_FAILED` | Expired or invalid window, missing reason/case or recent step-up, or insufficient risk tier at the node. |
| `ADM_FORBIDDEN`, `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_TARGET_NOT_FOUND` | Current grant, trusted signer, signature or route scope verification fails. |
| `ADM_INVALID_PARAMS`, `ADM_UNKNOWN_OPERATION`, `ADM_LIMIT_EXCEEDED`, `ADM_REPLAY` | Invalid envelope or typed fields, disabled or unknown operation/version, oversized frame, or reused transport nonce. |
| `ADM_BUSY`, `ADM_TARGET_UNAVAILABLE`, `ADM_INTERNAL` | Retryable operational refusals when the node can prove no effect. |

Platform assigns a fresh logical operation ID for each submission. The
retryability flag describes the refusal. Failed evidence reads and
issued-but-unknown commits remain unresolved on the base ADM delivery path. Game distinguishes those outcomes from proven refusal and
recovers a committed result from the original receipt.

## 4. Durable ownership and hand-off

The Game transaction locks the current Game actor/signer/World grant and
optional namelock revision, proves the current recovery and Channel custody
fences, and holds the admission relation locks until commit. An offline
Character has no live or reconnectable generation to mutate. Account and
Character locks serialize the offline transition against admission, another
service, or a change of ownership. The name lock and global registry
serialize the requested key across Worlds. A staff correction keeps the
existing history and revision chain, old-name hold, and projection triggers.
The success receipt, change history, projection and ADM ledger commit
together. The history binds the grant revision and receipt. The restricted
ledger retains the signed case, evidence and namelock facts. Replay uses the
issuer's logical operation ID plus the canonical intent digest. The requester
still needs a current scoped grant to retrieve an exact receipt.

The `lock_effect_authorization` seam uses a locked Game-local roster on the
ADM-01 executor base. GPO-0 supplies shared environment trust, the Platform
effect-authorization revision and revocation fence, and portable
delivery-attempt evidence. Integration must connect the seam to that
authority before panel rollout with Platform-managed grants. Previews and
effect receipts use the existing ADM ledger and result reconciliation.

Copy the JSON under [fixtures/gpo-7](fixtures/gpo-7/) from Game commit
`185a2e6fc9177a372b20f38f760a4fc6f4f23e86` (fixture tree
`dfa9acec3df421c0d29ab7fa390349e16154c0b7`). The corpus includes two signed
requests, both success variants, a signed response for each refusal, and
public fixture keys. The result schema is **character.rename.staff v1**,
using the ADM v1 envelope.
[Result schema](character.rename.staff.result.schema.json)

The Platform consumer references are the GM character rename proposal in §3
and the character authority rename row in the panel capability matrix.
[Platform proposal](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#3-gm-character-rename)
[Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/architecture/PANELS_CAPABILITY_MATRIX.md)

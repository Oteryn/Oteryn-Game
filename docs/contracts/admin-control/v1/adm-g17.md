# ADM-G17 node enrolment and removal

Status is a Game wire candidate. Both operations remain unavailable in hello.
The request and result envelope is `oteryn.admin-control.v1`. Each operation
is a version 1 R4 command with permission `game.node.admin`.
[ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) ·
[ADM-03](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md) ·
[Platform shared controls](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#shared-controls-and-wire-conventions)

| Operation | Effect | Closed success body |
| --- | --- | --- |
| `node.enroll` | Create one 15-minute enrollment grant for a new host agent in the pinned inventory. | `enrollment_id` (opaque reference), `token_expires_at` (UTC Unix second, exclusive) |
| `node.remove` | Drain the node, revoke its channel assignments and launch authorization, and revoke its host-agent credentials. | `revocation_id` (opaque reference to durable revocation evidence) |

The ADM result envelope carries the effective inventory revision and Game
ledger ID. References use 1–128 ASCII letters, digits, underscores or hyphens.
Execution success has `dry_run_preview: null`. Acceptance, progress and
terminal errors have `result: null`. Removal may publish acceptance and
progress through the existing envelope and may only report success once the
required revocations have been verified. Enrollment success reports issuance of
the grant; certificate issuance occurs at redemption.

## Signed request and preview

Use `target.node_id` as the sole node selector, with the same identifier syntax
as the success references. Leave the other target members null. Game resolves
the canonical host and every affected World and Channel from the environment's
pinned inventory and authoritative assignments. A Channel is identified under
its World. There is no request-side subset selector for removal from a shared
node. Both administrators need authorization over the entire resolved scope,
including any preassigned scope for a new node.

Both commands accept the same closed params.

| Member | Type | Rule |
| --- | --- | --- |
| `expected_inventory_revision` | 64 lowercase hex characters | Required; exact revision of the authority's node/host inventory record. |
| `preview_digest` | 43-character unpadded base64url SHA-256 digest, or null | Omit or set to null for dry run. Execution requires the digest from the corresponding approved preview. |

A dry run checks current requester authority and recent step-up before
approval, uses its own request and operation IDs, and returns
`status: "succeeded"`, `result: null` and the closed
`dry_run_preview: {effects, digest}` on success. It stages no token, drain,
assignment change, or revocation. Each `Effect` names an aggregate and its ID
and carries nullable before and after revisions. Use an unknown after
revision for an effect whose resulting revision will be allocated at commit.
Enrollment previews identify the affected host and its enrollment grant.
Removal previews cover admission/drain, each affected World and Channel
assignment, launch authorization and all credentials that will be revoked.
A preview is refused if the owner cannot resolve the complete effect scope.

The shared preview digest binds the operation and version, canonical effect
intent, signed node selector, resolved host and environment, complete scope
and stages, owner epoch, inventory, admission, assignment and trust revisions
as applicable, and preview expiry. Omit execution-only `preview_digest`,
approval and transport metadata from the effect intent. Require fresh step-up,
a reason with a change reference and one independently scoped approver for
execution. Revalidate both grants, approval and exact preview at the effect
boundary. A changed scope, current revision, action plan or expired preview
requires a fresh preview and approval.

## PKI and runtime boundaries

Environment is deployment authority. Use disjoint Platform request keys, Game
result keys, operator PKI issuers and peer trust per environment. The host
agent's certificate is a transport identity with a pinned SPKI, separated
from the keys that authorize ADM-01 requests, ADM-03 transitions, releases
and supervisor receipts. Approval of this ADM command confers no host process
authority. Any separately requested ADM-03 process transition uses its own
approved command.

The operator PKI owns certificate issuance. Deliver the grant's secret
through an authenticated bootstrap path separate from ADM results. Bind the
grant to the exact environment, host, node and expected host key from trusted
inventory. Consume it once under the enrollment fence after proving possession
of the pinned key. The PKI chooses identity and scope from authoritative
inventory and retains issuance evidence with grant consumption. Secrets and
private keys stay out of ADM envelopes, receipts, command lines and logs.
Enrollment alone creates no channel assignment or launch authorization.

Removal first closes admission and drains through the owning runtime. Require
a current, verified drain/save receipt for this node and generation before
revoking rights. Reopening admission or changing the generation invalidates
that evidence. Session-affecting work preserves session-generation fencing.
Revoke all live assignments, launch authorizations, unredeemed enrollment
grants and active host-agent certificates for the bound inventory identity.
Serialize enrollment redemption and removal so a grant cannot mint a new
certificate after removal. Enforce certificate revocation and bounded
revocation freshness where host identities are admitted. Unavailable
revocation evidence leaves the operation at its last proven stage.

At each execution stage, the durable owner checks the current scope, grants,
approval, deadline and owner epoch under the shared effect fence. Commit
each effect and its durable receipt atomically in that owner's transaction.
Use the original operation ID and stage receipt to resolve a lost response.
Retain already committed stages if a later stage is refused.

## Refusal and recovery

| Codes | Retryable | Condition |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | no | Operation/version unavailable on the route. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | no | Untrusted signer or invalid signature. |
| `ADM_EXPIRED`, `ADM_REPLAY` | no | Closed issuance window or captured envelope. |
| `ADM_INVALID_PARAMS` | no | Invalid closed params or target. |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | no | Scope, permission, risk or required evidence failed. |
| `ADM_PREVIEW_STALE` | no | Execution preview digest absent, changed or expired. |
| `ADM_IDEMPOTENCY_CONFLICT` | no | Operation ID already bound to a different canonical intent. |
| `ADM_TARGET_NOT_FOUND` | no | Unknown node or no authorized route for it. |
| `ADM_PRECONDITION_FAILED` | no | Ineligible inventory or runtime state, including invalid drain evidence. |
| `ADM_AGENT_SUPERSEDED` | no | Delivery owner epoch superseded. |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY` | yes | Temporary authority read failure or conflicting work, with this attempt proven closed before reporting a refusal. |
| `ADM_INTERNAL` | once | Unexpected failure with this attempt proven closed before reporting a refusal. |

Return `expired` for an expired request, `rejected` for a proven pre-effect
denial and `failed` for a terminal denial after accepted work. Use the ledger
to show what committed. An exact verified replay of a retained effect returns
the durable receipt. The nonce check rejects a captured request envelope. Platform never resends an operation ID; recover by authenticated
read of the original intent/attempt and retry publication of the identical
signed result under the original delivery binding.

`NotIssued` proves no issuance across the fenced attempt. `ReadFailed` means
the authority could not be read. `IssuedUnknown` requires reconciliation of an
issued attempt without a conclusive receipt. `Committed` requires a matching
durable receipt. These are evidence states. Neither a timeout nor a missing
read establishes no effect.

## Fixtures and activation

The [fixtures](fixtures/adm-g17/) contain test-key-signed preview and execution
envelopes for each operation. `preview_evidence` in each vector gives the
test-only digest preimage; the production encoding comes from the shared
GPO-0 preview contract. The enclosing fixture object is test metadata. The
[v1 lock](LOCK.md) pins each fixture.

Activation is off by default and requires explicit configuration per
environment. The remaining dependencies are GPO-0's authenticated delivery and
result trust, shared R4 approval and effect-authorization fence, canonical
preview evidence, owner-epoch-fenced delivery attempts, authenticated effect
ledger and deferred-stage receipts. Runtime work also requires the operator
PKI bootstrap, redemption and revocation paths, the node drain and inventory
owners, atomic effect storage, and Game and Platform agreement on deployment
of the new operation payloads. Platform must recognize both operation/version
pairs and pin their closed success bodies before it accepts an advertisement.
If exact impact requires fields beyond the closed v1 `Effect`, ratify a
compatible preview profile before activation.

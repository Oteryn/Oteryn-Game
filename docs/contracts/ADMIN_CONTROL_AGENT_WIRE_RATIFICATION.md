# ADM-01 agent wire ratification

## GPO-0 result transport and deployment trust

**ACCEPTED for test, pre-production and staging.** This Game revision covers
result transport and key rotation. Production requires a separate owner
decision. Platform owns the four endpoint frames, the authenticated delivery
binding and operation availability. [Shared controls and wire conventions] ·
[Platform wire ratification] · [capability matrix]

### Result schema and acknowledgment

The supported outer result schema is `oteryn.admin-control.v1`. The stored
request selects the closed operation-specific payload using `operation` and
`operation_version`. The `admin.policy.get` v1 fixture sends `{}` under the
existing closed `ReadParams` schema, which has an optional, nullable
`preview_digest`. The query returns the closed policy view on `succeeded`.
Negative results carry an error and a null result payload. The query defines
only terminal results. The existing `player.kick` v2 operation uses the same
outer schema.

Send the bare signed envelope to `POST /internal/v1/admin-control/results`.
The signature is base64url Ed25519 over RFC 8785 canonical JSON with the
`signature` member omitted. Platform verifies against the currently valid
result key of the authenticated agent, validates the closed schema and checks
the stored request and delivery epoch before committing the result. Envelope
fields, statuses and codes are frozen. Adding a payload
field requires a negotiated operation version. Changing the envelope requires
a negotiated result schema revision. [v1 schemas]

The only acknowledgment is a successful response with the closed body
`{"status":"recorded"}`. Game retains a journaled envelope after an absent,
invalid or lost acknowledgment and retries that identical signed envelope
with the original request ID. This retry needs no repeat command from
Platform. The superseded response stops the agent. A journaled result from
another key is left unresolved and requires reconciliation.

### Environment trust and v1 key rotation

The stricter Game profile is off when `[environment_trust]` is absent. To enable
it, configure a matching top-level `environment` in the Game policy and set the
following fields in the agent configuration.

| Field | Value |
| --- | --- |
| `environment` | `test`, `pre-production` or `staging` |
| `public_key` | Unpadded base64url Ed25519 public key matching the local seed and Platform agent binding |
| `not_before`, `not_after` | UTC Unix seconds defining a half-open validity window |

Provision disjoint Platform request keys, Game result keys and mTLS trust roots
for each environment. The profile trusts only the configured CA for the HTTPS
peer. The endpoint hostname is verified normally. Game verifies the request
against the local policy's signer ID and public key, signer validity window
and signed target. Signed worlds and nodes must be in the agent's configured
scope. The policy allows one or two request keys to support request-key
overlap. Result keys are distinct from request keys. Platform binds its result
key to the registered mTLS agent identity, environment, allowed route and
delivery epoch.

V1 uses one active result key per agent binding and carries no result key ID.
For planned rotation, pause new Platform deliveries and drain and durably
acknowledge outstanding signed results under the old binding. Configure the
new public key, private seed and validity window in Game and the matching
public key and window for the agent binding in Platform, then resume delivery.
Give each key a nonoverlapping validity window. Game requires the configured
key to match the local seed and be current before hello and request processing.
At publication, Game also checks that the retained signature matches that key
and that the signed completion time lies inside its window. Game leaves
unresolved receipts in the journal after a key mismatch or expiry. Emergency
revocation can therefore leave unresolved outcomes that require the future
authenticated effect-ledger read. Keep old and new delivery epochs distinct.

### Refusals and hand-off

The selected read fixtures show `ADM_INVALID_PARAMS` for a nonempty unknown
param, `ADM_EXPIRED` for a closed issuance window, `ADM_SIGNER_UNTRUSTED` for
an absent local request signer, and `ADM_BAD_SIGNATURE` for a foreign key
signing under a trusted key ID. A signed node outside the agent's configured
scope returns `ADM_TARGET_NOT_FOUND`. These refusals have `retryable=false` and
`status=rejected` except `ADM_EXPIRED`, which has `status=expired`. A local
profile mismatch or inactive result key returns `ADM_SIGNER_UNTRUSTED` to the
agent runner before a new request is processed. A retained result that fails
its publish checks has no new wire outcome.

Platform can copy the JSON fixtures from the Game commit containing this
revision. The fixture set SHA-256 is
`14d1d743d0870f6a574b43d1a22e9e4f9993584518cf5e45c31d713d09468b3a`
(`LC_ALL=C sha256sum *.json | sha256sum` in that directory). The public keys
and signatures are deterministic test material. [JSON fixtures]

The remaining GPO-0 mutation prerequisites are the shared commit-time
authorization and revocation fence, R4 approval evidence, immutable commands
and owner-epoch-fenced attempts, authenticated no-effect and owner-change
ledger reads, typed canonical preview evidence, and authorized deferred stages
with their own deadlines and receipts. This revision ratifies no new operation.

[Shared controls and wire conventions]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#shared-controls-and-wire-conventions
[Platform wire ratification]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md
[capability matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/docs/architecture/PANELS_CAPABILITY_MATRIX.md
[v1 schemas]: admin-control/v1/
[JSON fixtures]: fixtures/adm-gpo-0-v1/

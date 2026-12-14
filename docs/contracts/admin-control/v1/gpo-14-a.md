# GPO-14a Bazaar panel contracts

## 1. Bazaar custody status

**ACCEPTED for test, pre-production and staging.** `bazaar.custody.status.get`,
operation version 1 and result schema version 1, is an R1 ADM query for a
Marketplace operator with `game.bazaar.custody.read`. Platform applies its
operator and target scope before dispatch. Game verifies the signed request,
permission, World allowlist and local World assignment. The Game agent owns the
read and its audit. Production enablement requires a separate owner decision.
[Platform §14](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#14-bazaar-custody-and-settlement-wire)

### Signed selectors

The standard ADM query uses equal `request_id` and `admin_operation_id`. The
signed `target.world_id` selects the Game World and `target.account_ref` binds
the listing seller. Exactly one of `target.character_id` and
`params.item_instance_id` selects the character or the actual item instance in
escrow. A split stack has its own escrow instance ID. `target.node_id` is null.
The operation requires canonical lowercase UUIDv7 selectors and is scoped to a
World. Use `dry_run: false` for this audited read.

The closed `params` body has `listing_id` and optional `sale_id`,
`item_instance_id` and `funding`. Optional selectors may be omitted or null.
The closed `funding` object selects exactly one Game gold hold by `hold_id` and
`buyer_account_id`, with `currency: "GOLD"`. Its optional `payout_operation_id`
asks for verification of one existing payout receipt. The hold must match the
listing, seller, World and any bound sale. Platform owns commercial listing
revisions and external currency reservations. The read reports the Game
revisions actually observed.
[Params schema](bazaar.custody.status.get.params.schema.json)

### Result and evidence

On `succeeded`, the closed result identifies the listing, the bound sale when
known, asset kind, custody ID, observed custody state and custody revision.
`admitted_generation` is the latest locally admitted Character Authority
generation in the same PostgreSQL snapshot, or null. `custody_step` carries the
linked committed native command, operation ID and SHA-256 receipt digest when
that evidence belongs to the observed generation. The funding result is present
for a matched requested hold and includes its state, revision and currency.
Funding delivery evidence must match the hold's own recorded delivery ID and
receipt digest. Payout evidence requires a separate committed payout, its burn
record and the same listing, hold, sale and verified delivery receipt.

An unlocked character can have retained delivery evidence after its latest
custody step advances to unlock. `RELEASED` is a hold state and is insufficient
to establish a payout. Null step evidence leaves the step unresolved by this
read. Stored states can survive restore and are advisory even when a linked
receipt belongs to the locally admitted generation. They confer no authority to
activate a listing, unlock custody, release funds, pay out or issue a fresh
attempt. Platform retains its own issuance and resync evidence. A missing Game
row cannot distinguish `NotIssued` from `IssuedUnknown`, and a failed read
cannot establish either. `Committed` describes only the verified native receipt
identified in the result. The body omits account identities, values, raw
receipts, signed snapshots and item attributes.
[Result schema](bazaar.custody.status.get.result.schema.json)

### Refusals and retryability

| Code | Condition | Retryable |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | Disabled in the agent scope or unsupported version | No |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | Trust or signature check failed | No |
| `ADM_EXPIRED`, `ADM_REPLAY` | Expired or invalid window, or an already claimed nonce | No |
| `ADM_INVALID_PARAMS` | Malformed selector, envelope binding or closed body | No |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH` | Signed permission, World scope or risk does not satisfy Game policy | No |
| `ADM_CONTROL_MISSING`, `ADM_PREVIEW_STALE` | A stricter local policy requires controls or preview evidence absent from the request | No |
| `ADM_IDEMPOTENCY_CONFLICT` | Changed intent or scope under the same logical operation ID | No |
| `ADM_TARGET_NOT_FOUND` | The World is unavailable to this agent or the exact custody/hold selector has no match | No |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY`, `ADM_INTERNAL` | A Game read, journal or audit dependency is unavailable | Yes |

Refusals use ADM `rejected` or `expired` and a null body. `ReadFailed` is an
unavailable read outcome and gives no Bazaar disposition. If the agent loses
the database commit response for its read audit, it recovers the signed result
from its existing ADM store before publication. Until recovery proves a result,
delivery remains unresolved.

### Audit, replay and rollout

Game observes one bounded read-only snapshot through masked views. The signed
result, logical-ID binding and append-only audit commit together. Under the
environment's single trusted Platform issuer, the retained binding covers
operation version, actor, signed target, the operation parameters and effective
World policy. Exact accepted replay returns the recorded signed receipt. A
repeated transport nonce is refused. Game retries publication of the original
result through the ADM delivery journal. A fresh status observation
uses a new query identity.

Game-side activation requires migration `3650`, a separate
`oteryn_game_admin_read` connection, environment-specific issuer and result
trust, and a policy rule for a served World. The fixture policy and test-only
keys exercise local Game admission. A compatible Platform receiver checks
environment, delivery binding, result signature and the version 1 body.

Omit `bazaar.custody.status.get` from the agent policy for the pinned Platform receiver.
The operation is absent from the pinned hello catalogue. A policy opt-in
would cause the receiver to reject the entire `/hello` with
`400 ADM_UNKNOWN_OPERATION`. Enable the policy only with a receiver that
supports the operation and its version.
[Pinned phase-2 catalogue](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L220-L240)
· [Other advertised operations](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L384-L394)
· [Pinned hello validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L340-L368)
[Signed fixtures](fixtures/gpo-14-a/custody-status.json)

## 2. Settlement reconciliation and delegated ownership repair

This revision accepts the R1 read in §1. `bazaar.settlement.reconcile` remains
pending GPO-0 integration and an accepted Bazaar custody and hold replay
contract. R3 may recover evidence by the exact original issuer, operation ID
and intent digest. Executing an original step requires the original still-valid
authorization, current effect authorization at commit, the same preview intent
and revisions, and the G-7 restore and custody replay gate. A native no-effect
decision must fence late commits before the saga can issue another attempt.
Payout stays separate and requires current funding and a committed delivery or
ownership receipt. Ambiguity preserves custody and funding reservations.

The delegated Character Authority ownership profile remains pending a separately
accepted R4 repair policy. It requires independent scoped approval of the Game
preview and the current and intended account IDs, expected ownership revision,
prior custody or settlement references, and consent or approved repair
evidence. The owning saga freezes conflicts and reconciles each affected leg.
Game checks the durable custody and session-generation fences and the current
authority of both staff actors at commit. A matching existing transfer leg
keeps its native operation identity. A distinct repair effect requires
independently approved intent against the reconciled baseline.

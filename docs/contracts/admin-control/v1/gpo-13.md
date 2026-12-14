# §13. Store delivery wire qualification

**Game acceptance.** `store.delivery.status.get` version 1 (R1) uses Store wire
contract version 1 evidence. The read profile is accepted for test, pre-prod
and staging, with Game qualification in this change covering exact intent reads
and retained Premium Time delivery decisions. Production requires a separate
owner decision. Staff authorize and read through Platform's Store ledger. Game's
production caller is the authenticated Store peer on the existing outbound
mTLS routes. [Platform §13][panel] · [Capability matrix][matrix]

## Staff read

Platform requires `game.store.delivery.read` for a scoped support or Store
operator. One read resolves a single issuer, operation kind and UUIDv7
operation ID. Platform verifies the order, account and entitlement scope before
returning or auditing evidence. Staff case references and the read's audit ID
belong to Platform. Mask the account, character, intent and digest details by
default and disclose only those permitted by the operator's scope.

For each unit, report the original kind and operation ID, ledger state and the
verified current receipt outcome, result code, decision time, recovery
generation and kind-specific quantities. `PENDING` and `REOPENED` have no
current receipt. An obsolete generation, mismatched digest or contradictory
scope is reconciliation-required. Report restore admission separately. A claim
stays unresolved until a verified current receipt or authenticated evidence
under the restore amendment establishes claimability.

The native version 1 request and result shapes below are closed. The panel
operation has no Game ADM command, preview, second approval or Game command
expiry. Platform owns the staff permission recheck, read audit and correlation
between its read ID and the Store key. Paid Store intents have no expiry
window. [Store wire §§5.5–5.8 and §9][wire]

## Exact reads and receipt recovery

| Native operation | Closed version 1 payload and result |
| --- | --- |
| `ReadStoreOperationIntentV1` | The authenticated head plus constant `issuer_authority=OTERYN_PLATFORM_STORE_AUTHORITY`, `operation_kind` and `operation_id`. The response is the stored immutable intent, byte for byte. Kind and ID must match the request. For a reconciliation entry the read must also match `source_revision`. |
| `ListStoreOperationStatesV1` | The authenticated head plus `after_source_revision`, `after_operation_id` and `max_entries`. The response has `contract_version` and `operations`, at most 32 ordered entries. Each carries kind, ID, revision, state, receipt digest and recovery generation. Digest and generation are both null for `PENDING` or `REOPENED` and both present for `COMMITTED` or `REJECTED`. |
| `PublishStoreDeliveryReceiptV1` | The authenticated head and original Store key, intent SHA-256, outcome/code, immutable account/entitlement/product/version echoes, committed members for the exact kind, recovery generation and original decision time. The answer has `contract_version=1` and `result=accepted` for first acceptance or exact replay. |

Each child intent has its own operation ID. `delivery_operation_id` names its
parent DELIVER, and a child cannot name itself as parent. The issuer and
operation ID identify the receipt slot. Verify kind, intent digest, identity
echoes and recovery generation under that key. Reconciliation uses the
`(source_revision, operation_id)` cursor and resets after an empty page.
Purchase continues to use its original Game purchase request ID and Platform
uses its Wallet debit key `store-purchase:<purchase_request_id>`. Platform
never reissues a Store operation ID. [Store wire §§5, 8–9][wire]

The default-off node option `store_delivery_status_reconciliation = true` in
the top-level node TOML enables the periodic evidence scan for that environment.
It uses the configured Store mTLS peer and authority. A retained Premium Time
registration provides the original intent digest, generation and decision
time. The scan checks the exact immutable intent against that digest and reads
only registrations made in the active reconciled Game generation. It
reconstructs the canonical version 1 receipt using the original Store source
authority, which must stay stable across republication. It republishes those
bytes for `PENDING` and `REOPENED`. For a terminal row it compares the digest,
outcome and generation. Conflicts surface for investigation. The scan does not
create registrations, change entitlements, move items or advance a receipt to
another generation. The existing Store and restore flows own those decisions.

Platform's publication transaction rechecks the authenticated source scope,
intent binding and generation under its restore and intent locks. A transport
failure during publication leaves the result unconfirmed. A later scan may
publish the same bytes if the exact receipt is still missing. A read failure
carries no conclusion about issuance or effect. In the panel, keep
`NotIssued` (no operation submitted), `ReadFailed` (evidence unavailable),
`IssuedUnknown` (publication or an owning operation lacks a proven outcome)
and `Committed` (verified current evidence) distinct. [Store wire
§§5.5–5.8][wire]

| Refusal | Retry |
| --- | --- |
| Invalid input, noncanonical response, wrong bound intent, HTTP 400 or 413 | Fix the request or investigate the peer response. |
| HTTP 401 / unauthorized staff or Store peer | Re-establish authorization and scope before a new read. |
| HTTP 404 exact read or receipt publication | No matching intent for the exact tuple. Investigate a receipt without an intent. |
| HTTP 409, digest/revision conflict or obsolete generation | Reconciliation required. Never publish alternate bytes to resolve a conflict. |
| HTTP 429 | Resume polling after `Retry-After`. |
| HTTP 503 or transient transport failure | Retry evidence reads or rescan using the original operation key. A lost response during publication remains unconfirmed. |
| Verified `REJECTED` receipt | Preserve the closed, kind-specific Store result code and original decision. Business operations use their own authorization. |

The native refusal matrix includes `STORE_ACCOUNT_NOT_FOUND`,
`STORE_GRANT_UNKNOWN`, `STORE_LINE_REVOKED`, `STORE_LINE_ALREADY_CLAIMED`,
`STORE_LINE_NOT_FOUND`, `STORE_INTENT_INVALID`, `STORE_OPERATION_CONFLICT`
and `STORE_UNSUPPORTED`. A verified receipt keeps its original kind. A
RECLAIM's shortfall remains a committed quantity with
`STORE_RECLAIM_SHORTFALL`. [Store wire §5.6][wire]

## Restore-only no-effect disposition

Use Store wire v2 `PublishStoreClaimRestoreDispositionV2` with the
`PublishGameRestoreNoticeV2` restore profile for this capability. Keep the
existing v1 intent, receipt, reconcile and restore notice bodies closed.
Enable the new profile only after both peers support the exchange. The
disposition binds the original CLAIM issuer, kind,
operation ID, parent DELIVER ID and intent digest to the active restore event
and recovery generation. Include authoritative restored-line and inventory
evidence and the Game transaction time of the disposition. The Game
claim fence must prove a surviving eligible line, the absence of both claim
effect and ordinary receipt, and current account, character and World scope.
Game records the disposition and its publication outbox together. Insufficient
or contradictory evidence keeps the restore obligation open.

Platform serializes disposition acceptance with the restore notice and exact
intent. An exact replay returns the original acceptance and a stale generation
or different disposition leaves the active obligation open. The disposition is
generation-scoped and resolves restore obligations only. Preserve the original
CLAIM key, ordinary receipt slot and historical evidence. In a newer notice,
carry pending claims with prior no-effect dispositions and no current ordinary
receipt, including claims on previously acknowledged notices. Deduplicate
against the normal reopen selection. A valid current disposition or ordinary
receipt answers every open obligation for the key. Platform locks affected
notices in stable order and recomputes acknowledgment in that transaction.

Game waits for Platform acknowledgment of the active notice before reopening
restore admission. A fresh authorized player claim may then apply the claim
under the original key with live account, character and World eligibility and
the current session generation. Keep WorldId and ChannelId distinct. Receipt
republication and restore disposition never mint. [Platform §13][panel] ·
[Restore contract][restore]

Periodic evidence recovery is sufficient. A staff recovery trigger has no route
in this contract. Any future trigger requires a separately ratified R3 profile
for evidence recovery with durable queue acknowledgment and a terminal
recovery receipt. [Platform §13][panel]

## Qualification scope

The Game fixtures cover the native Store wire result schema version 1. The
production periodic comparator qualifies already-decided Premium Time
deliveries with an exact durable binding in the active generation. Additional
item, cosmetic, CLAIM and reversal recovery qualification belongs to their
own durable receipt owners. The v2 restore exchange and joint restore
qualification remain pending. Enablement of claims with restore depends on
that paired implementation. This profile has no GPO-0 dependency.
[Fixture set](fixtures/gpo-13/manifest.json)

[panel]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#13-store-delivery-wire
[matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md
[wire]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_STORE_WIRE_CONTRACT.md
[restore]: https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_GAME_RESTORE_RECONCILIATION_CONTRACT.md

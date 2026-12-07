# GPO-12 · Account/World Bank gold correction

## 12.1 Status and authority

The Game-owned provenance intake and impact preview v1 are accepted for
test, pre-production, and staging. The Platform ADM operation
`economy.gold.correct` v1 remains proposed until the effect and authority
profile in §12.5 are integrated. Production requires a separate owner decision.

Account/World Bank and Gold Ledger own the data and the decision. The
Platform account UUID selects the account. The scope is the Account/World
pair. A Channel ID cannot substitute for the World ID. Preview reads the
bank and the canonical discrepancy. It performs no character or value write.
Item, escrow, Platform coin, and analytics changes have separate authorities.

The migration grants no privileges to the agent, Game runtime, or generic
Game control role. The Game database owner can explicitly grant
`EXECUTE` on the appropriate owner function to a dedicated Game login in
an enabled environment. The login may call that function across all scopes
in its database. Keep these grants separate for ledger reviewers and
preview consumers. No Platform identity receives either grant. The agent
does not advertise the operation.

## 12.2 Canonical Game ledger provenance

The ledger reviewer verifies the discrepancy against an immutable
`game_account_bank_entries` record and passes its entry UUID, the correction
direction (`CREDIT` or `DEBIT`), the verified maximum in whole gold coins
(1 through 999,999,999,999), and a review evidence reference (1–256 bytes
with at least one non-whitespace character) to
`game_register_gold_discrepancy(uuid, text, bigint, text)`.

Game assigns the discrepancy UUID and revision `"1"`. The source row
determines the account and World. The mapping is unique by source entry,
independent of case and correction line. Matching repeats return the
retained UUID and preserve the first recorded evidence, database principal,
and verification time. Conflicting direction or maximum returns SQLSTATE
`23505`, an absent source returns `23503`, and invalid verification
parameters return `22023`. All three refuse the intake. Each repeat claim
about one discrepancy must resolve through the same verified source, even
when a different case refers to it.

## 12.3 Owner preview v1

[Request fields and schema](fixtures/gpo-12/request.preview.schema.json) ·
[Sample request](fixtures/gpo-12/request.preview.json) ·
[Owner result schema](fixtures/gpo-12/result.preview.schema.json) ·
[Sample owner result](fixtures/gpo-12/result.previewed.json)

The request fixture pins the closed operation input and its ADM target and
case binding. A signed ADM envelope will supply actor, expiry, and other
shared metadata. The Game owner function takes the World, account, currency,
delta, expected bank revision, discrepancy ID, expected discrepancy revision,
source ledger entry reference, correction line ID, and expiry in that order.
It accepts only `GOLD` and a nonzero signed integer of at most 999,999,999,999
whole coins in absolute value. Identifiers and bank revisions are canonical
UUIDv7 strings in JSON. The expected discrepancy revision is a positive
decimal string in the signed 64-bit range. The bank revision is its current
ledger head UUID. A correction line identifies the proposed effect.

The owner locks the existing bank row used by ordinary bank writers and
Bazaar reservations. Under that lock it checks the canonical discrepancy
and both revisions, then reads unheld balance and current credit headroom.
Credit headroom includes existing bank and Bazaar incoming reservations.
An outgoing Bazaar hold also activates the Bazaar balance ceiling.
A permitted credit leaves room for reserved incoming net credits. A permitted
debit leaves held gold intact. The hypothetical balance and allowance use
the exact proposed direction and magnitude. At return the preview still
belongs to the supplied expiry window.

The `previewed` result contains restricted balance and allowance evidence,
both current revisions, the source and correction line, the correction direction
classification, and the signed delta. Its amounts fit interoperable JSON
integers. The Game-only classification labels describe the direction of the
hypothetical bank change. A new Admin Analytics classification requires a
separate accepted version. The owner preview has no progress variant.

## 12.4 Owner preview refusals

Results carry either `previewed` and the closed evidence object or the
status below with a null result. A database execution error has no owner
preview body. The future ADM adapter must keep a definitive refusal
(`NotIssued`), a storage read failure (`ReadFailed`), an indeterminate
write (`IssuedUnknown`), and a committed receipt (`Committed`) distinct.

| Status | Code | Retryable | Meaning |
| --- | --- | --- | --- |
| expired | `ADM_EXPIRED` | No | The preview window has elapsed or no valid deadline was supplied. |
| rejected | `ADM_BUSY` | Yes | The bank or discrepancy lock is contended. |
| rejected | `ADM_INVALID_PARAMS` | No | A required identifier or discrepancy revision is invalid. |
| rejected | `ADM_PREVIEW_STALE` | No | The current bank or discrepancy revision differs from the expected revision. |
| rejected | `CURRENCY_UNSUPPORTED` | No | The requested currency is outside Game gold. |
| rejected | `CORRECTION_LIMIT` | No | The delta is zero, out of bounds, or opposes the verified direction. |
| rejected | `DISCREPANCY_ALLOWANCE_EXCEEDED` | No | The absolute delta exceeds the remaining discrepancy allowance. |
| rejected | `LEDGER_PROVENANCE_UNVERIFIED` | No | The canonical source, discrepancy, account, and World do not resolve to the same bank. |
| rejected | `UNHELD_BALANCE_INSUFFICIENT` | No | The debit would consume held gold. |
| rejected | `BANK_HEADROOM_INSUFFICIENT` | No | The credit would consume reserved capacity or exceed the bank ceiling. |

A new preview request uses a fresh operation ID. Retryability describes
whether Platform may initiate a new request after reconciliation or
resolution. The immutable fixture pin is the Game commit that introduces
this directory, `docs/contracts/admin-control/v1/fixtures/gpo-12/`. The
fixtures are owner bodies and request fields. Platform copies them as
contract evidence, with the resulting signed ADM envelope separately
pinned during integration.

## 12.5 ADM effect and hand-off

The pending R4 profile requires `game.economy.gold.correct`, a case
reference, requester step-up within five minutes, a Game-issued impact
preview, and a separate scoped admin who approves the exact intent and
preview digest with fresh step-up. Approval must be under 30 minutes old at the effect boundary. GPO-0 must supply signed evidence, disjoint environment trust,
typed preview and digest, both current scoped grants and approval
revocation under the commit fence, effect receipts, and delivery recovery.
A caller-supplied digest cannot stand in for a Game preview.

The pending effect must lock the bank and discrepancy, recompute impact,
compare the bound digest, check the expiry and current scoped authority of
both actors, and atomically append a compensating bank ledger entry,
advance the bank and discrepancy revisions, consume allowance, and persist
the receipt. A consumed line presented under another operation requires
`CORRECTION_ALREADY_APPLIED`. Exact replay matches the issuer, logical
operation ID and intent digest and returns the prior receipt. Conflicting
reuse returns `ADM_IDEMPOTENCY_CONFLICT`. Different lines, cases, and
operation IDs share the discrepancy allowance. The result body will carry
prior and resulting bank revisions, applied delta, restricted balance
evidence, and the compensating ledger entry reference. Activation and the
signed ADM result schema are pending that implementation. The owner
preview schema published here stays closed.

Platform references are §12 of
[Panel proposed Game operations](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#12-game-economy-operations)
and the
[Panels capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md).

# GPO-12 · Account/World Bank gold correction

## 12.1 Status and authority

The Game-owned provenance intake, impact preview v1, and durable bank
executor are implemented for test, pre-production, and staging qualification.
The Platform ADM operation `economy.gold.correct` v1 remains proposed pending
the shared authorization and delivery profile in §12.6. Production requires a separate owner decision.

Account/World Bank and Gold Ledger own the data and the decision. The
Platform account UUID selects the account. The scope is the Account/World
pair. A Channel ID cannot substitute for the World ID. Preview reads the
bank and the canonical discrepancy. The owner effect changes account-scoped bank gold and does not write character state.
Item, escrow, Platform coin, and analytics changes have separate authorities.

The migration grants no privileges to the agent, Game runtime, or generic
Game control role. The Game database owner can explicitly grant
`EXECUTE` on the appropriate owner function to a dedicated Game login in
an enabled environment. The login may call that function across all scopes
in its database. Keep these grants separate for ledger reviewers and
preview consumers. Both functions are reserved for Game-managed access. The effect function is
private to the migration owner and has no service grant. Agent advertisement
is disabled.

## 12.2 Canonical Game ledger provenance

The ledger reviewer verifies the discrepancy against an immutable
`game_account_bank_entries` record and passes its entry UUID, the correction
direction (`CREDIT` or `DEBIT`), the verified maximum in whole gold coins
(1 through 999,999,999,999), and a review evidence reference (1–256 bytes
with at least one non-whitespace character) to
`game_register_gold_discrepancy(uuid, text, bigint, text)`.

Game assigns the discrepancy UUID and revision `"1"`. A compensating entry cannot open another discrepancy. The source row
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
resolution. Pin the exact Game commit and the Git fixture tree for
`docs/contracts/admin-control/v1/fixtures/gpo-12/`. These fixtures contain
owner bodies and request fields. The signed ADM envelope will be pinned
during integration.

## 12.5 Durable owner execution v1

[Owner request schema](fixtures/gpo-12/request.execute.schema.json) ·
[Sample execution request](fixtures/gpo-12/request.execute.json) ·
[Owner execution result schema](fixtures/gpo-12/result.execute.schema.json) ·
[Sample committed result](fixtures/gpo-12/result.committed.json)

`game_apply_authorized_gold_correction` is the private Account/World Bank
transaction entry point. Its arguments are the stable issuer, logical ADM
operation ID, 32-byte intent digest, authorization decision reference, then
the §12.3 arguments and the exact owner impact object from the approved
preview. The authorization reference identifies the Game-verified decision
for audit. The caller must already hold the shared authority locks in this
same transaction. The supplied digest and reference have no authority on
their own. Only the migration owner can call this entry point until a
shared verified caller is integrated.

The executor serializes issuer/operation and correction line, locks the
current account lifecycle and the Bank authority row, then recomputes
impact and compares it to the approved snapshot. A new effect needs a
current window, an open account, the expected revisions and a matching
impact. The caller supplies the earliest applicable execution deadline.
The commit-time receipt guard enforces that deadline again.

In one transaction the effect appends a compensating entry to the bank
chain, advances the balance and discrepancy revisions, consumes the
allowance, and records an immutable receipt. The retained evidence links
the source and compensating entries, operation, decision, revisions, and
before/after allowance. There is no Character actor on the bank entry.
Different cases, operations, and lines share the canonical allowance.
The SQL function returns a staged `committed` body. The caller can emit
that outcome after COMMIT succeeds. It must reconcile ambiguous COMMIT
errors against the retained receipt.

Exact replay of issuer, operation ID, digest, target, typed terms, and
approved impact returns the original durable receipt. A repeat lookup can
outlive the original execution window. A fresh effect always requires a
valid window. On conflicting reuse the executor returns
`ADM_IDEMPOTENCY_CONFLICT`. A line already consumed by another operation
returns `CORRECTION_ALREADY_APPLIED`. An account under closure returns
`ADM_PRECONDITION_FAILED`. These refusals are non-retryable and use the
closed refusal body. The expiry guard can fail COMMIT with SQLSTATE
`OTG12`, rolling back all correction writes. The remaining refusal codes
follow §12.4.

## 12.6 ADM authority and hand-off

The R4 profile requires `game.economy.gold.correct`, a case reference,
requester step-up within five minutes, a Game-issued impact preview, and a
separate scoped admin who approves that intent and preview digest with
fresh step-up. Approval must be under 30 minutes old at the effect boundary.

GPO-0 must supply the authenticated environment-bound route, verified
typed digest, issuer binding, and the independently current requester and
approver grants and approval revision under the commit-time fence. Wire
activation also needs immutable command and delivery-attempt reconciliation,
a signed result adapter, and end-to-end agent and socket tests for the
verified caller. The owner APIs and their fixtures are ready for that
integration, with the private execution grant closed.

Platform references are §12 of
[Panel proposed Game operations](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#12-game-economy-operations)
and the
[Panels capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md).

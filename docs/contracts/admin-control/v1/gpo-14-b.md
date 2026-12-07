# GPO-14b — character placement transfer

## World-transfer settlement evidence

**ACCEPTED for testing, pre-production and staging.** This section qualifies
Game's reconciliation of the existing native `TransferCharacterWorld`
character-services v2 wire for the `character.transfer.placement` panel
workflow. Production requires a separate owner decision. This section
authorizes reconciliation of an existing decision. Placement execution
requires the R4 profiles below.

Game's character-command consumer uses the existing environment-bound native
source identity to read the exact v2 intent under its original operation ID.
Game verifies the pending key's command, operation ID and source revision,
the canonical request bytes, and the retained receipt's source route. The v2
request and result bodies remain closed. The result schema is
`PublishCharacterCommandReceiptV2`, version **2**, with the World-transfer
members from the [Character Authority contract](../../OTERYN_GAME_CHARACTER_AUTHORITY_COMMANDS_V2.md#standard-world-transfer).
Fixtures in [fixtures/gpo-14-b](fixtures/gpo-14-b/) pin the read request,
bound intent, committed receipt and each release-eligible refusal as
canonical wire bytes. The containing Game Git commit pins the implementation
and fixtures.

The Character Authority takes the current recovery and node-incarnation
fences and the original issuer's operation lock. A committed result requires
the immutable World-move record and matching account, character, source and
destination Worlds, and resulting character revision. A terminal refusal
requires the immutable same-generation rejection and the absence of a move
under that operation. The existing unique receipt and operation lock fence
late execution under the original ID. Projection changes after the decision
leave the original receipt intact. Replay publishes its original bytes.

| Game observation | Reservation action in Platform | Retry |
| --- | --- | --- |
| Matching current-generation `COMMITTED` / `CHAR_CMD_OK` | Settle the charge or consume the reserved entitlement once. | Retry receipt ingestion or reconciliation by the original ID. |
| Matching current-generation `REJECTED` with a terminal code below | Release the reservation once. | Retry receipt ingestion or reconciliation by the original ID. |
| Missing, quarantined or older-generation receipt (`IssuedUnknown`) | Keep the reservation held. | Reconcile by original ID after recovery or on backoff. |
| Failed authority check or dependency read (`ReadFailed`) | Keep the reservation held. | Reconcile on backoff. |
| Invalid input or disabled publication (`NotIssued` by this read path) | Keep any listable intent's reservation held. | Correct the read binding or restore configuration and reconcile by original ID. |
| Conflicting binding or `CHAR_CMD_OPERATION_CONFLICT` | Keep the reservation held. | Investigate the conflicting evidence. |

Only the first two rows publish a receipt. The consumer logs internal read
outcomes without attaching them to the v2 wire. Platform verifies the
authenticated receipt against the original intent and its current recovery
generation under the reservation lock. It commits the receipt decision and
the Wallet or entitlement transition in one transaction using
operation-scoped ledger keys. The Game receipt contains no private payment
identifiers or prices. Timeout, receipt conflict, source-intent expiry and
later projections alone leave the hold in place.

Terminal refusal codes eligible for release are:

- `CHAR_CMD_ACCOUNT_NOT_ELIGIBLE`
- `CHAR_CMD_CHARACTER_IN_SESSION`
- `CHAR_CMD_CHARACTER_NOT_FOUND`
- `CHAR_CMD_CHARACTER_NOT_TRANSFERABLE`
- `CHAR_CMD_HOUSING_NOT_PREPARED`
- `CHAR_CMD_INTENT_EXPIRED`
- `CHAR_CMD_LIFECYCLE_CONFLICT`
- `CHAR_CMD_OWNER_MISMATCH`
- `CHAR_CMD_STALE_PRECONDITION`
- `CHAR_CMD_WORLD_NOT_ACCEPTED`

These are terminal for the original operation. An expired, malformed or
unsupported intent with no corresponding durable qualified rejection is
insufficient to release a published reservation. Settlement retries only
read and reconcile the original operation ID.

`platform.world_transfer_receipts_enabled` defaults to false and requires
`platform.services_v2_enabled`. When enabled, the v2 consumer reconciles
retained World decisions and cannot create one. The node's generic v2
service decision entry refuses fresh World movement as well. A v2 request
contains no R4 authorization or private commercial terms. Its receipt
qualifies only for the exact bound native intent and cannot authorize a
new panel move.

### Draft abandonment and recovery

Platform can abandon a draft only while holding the transfer-intent lock
and durably proving the executable intent was never listable. Abandonment
fences future publication and atomically releases the held reservation.
Publication records the ever-listable marker and the outbox handoff in the
same transaction under that lock.

After restore, Platform keeps the original debit or consumption and reopens
the original intent through the existing pending and exact-read routes. Game
processes the same canonical v2 intent under its current reconciled recovery
fence and node incarnation. A prior-generation receipt on its own keeps the
reservation pending. A surviving, unquarantined receipt gets a separate
successor attestation after Game rechecks the exact intent binding and the
presence or absence of its immutable World-move record.

The native `PublishWorldTransferRecoveryEvidenceV1` operation uses
`POST /internal/v1/game-auth/world-transfer-recovery/evidence` over the
same private Character command mTLS identity. It is an additional versioned
publication for recovery and leaves every member and byte of the original
v2 receipt intact. Its closed request is bounded by 2,048 bytes and contains
these members in order:

| Member | Type and meaning |
| --- | --- |
| `contract_version` | Integer `1`. |
| `operation` | String `PublishWorldTransferRecoveryEvidenceV1`. |
| `source_authority` | Character command source identity, matching the original receipt. |
| `operation_id` | Original UUIDv7 operation identity. |
| `current_recovery_generation` | Nonzero decimal uint64 string from Game's current fence, greater than the original receipt generation. |
| `recovery_event_id` | Current recovery event UUIDv7. |
| `intent_sha256` | Lowercase hexadecimal SHA-256 of the exact canonical original intent. |
| `original_receipt` | String containing the original canonical v2 receipt bytes. Its outcome identifies the retained move or durable no-effect decision. |

Platform verifies the transport identity and current recovery event and
generation, matches the exact original intent and prior receipt, and commits
the resulting decision under the original settlement lock. The HTTP 200
acknowledgement has exactly `contract_version` (integer `1`) and
`evidence_sha256` (lowercase hexadecimal SHA-256 of the exact request bytes).
Game retries missing or mismatched acknowledgements using the same evidence
while that recovery generation remains current. A receipt acknowledged by a
different generation cannot acknowledge this publication.

If both the original decision and movement are absent, Game can record a new
native v2 `CHAR_CMD_INTENT_EXPIRED` refusal under the original operation lock
once the original window has ended by both the Game clock and the current
recovery cut. This creates the durable late-execution fence in the same
transaction as the refusal. A live window, conflicting binding, uncertain
commit, or unverified recovery cut keeps the original operation pending.

A verified surviving move preserves the original settlement. When current
authoritative terminal evidence proves no effect survived and fences late
execution, Platform records one remedy keyed to the original operation and
proven generation. The original settlement lock prevents duplicate compensation
or funding both a compensation and a free replacement across generations.

`platform.world_transfer_recovery_enabled` defaults to false and requires
`platform.world_transfer_receipts_enabled`. Enable it in test, pre-production,
or staging only with a peer that accepts the successor publication and validates
the current restore event. Fixture pairs `world-recovery-committed*.json` and
`world-recovery-rejected*.json` pin the survivor publication and acknowledgement.
`world-recovery-lost-expired.json` pins the alternate current-generation v2
refusal when the original receipt and move are both absent.

## R4 placement execution

The remaining placement execution profiles depend on GPO-0 and Bazaar
custody contract acceptance. The owner-consent and case-bound staff profiles
require a Game preview,
independent R4 approval, and current authorization across both placements
at the commit boundary. The intent binds the owner or case proof, exact
character and lifecycle revisions, both placements, the capacity reservation,
transfer policy revision and paid-service terms. The Game owner must check
durable offline status, destination admissibility and source obligations
under the effect fence. See
[Panel proposed Game operations §1](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#1-character-world-or-channel-transfer)
and the [panel capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/architecture/PANELS_CAPABILITY_MATRIX.md#L181).

`TransferCharacterChannel` needs its own negotiated native version and
private audience. A Channel decision binds one World and distinct source
and destination Channels within it. A World decision binds distinct
Worlds. The v2 World receipt's existing field set stays closed. Exact
preview, approval and execution wire, and channel placement effects are pending.

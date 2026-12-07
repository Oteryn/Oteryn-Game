# ADM-G12 moderation profiles

This branch defines the `market.offer.cancel` v1 wire profile and a private
Market cancellation entry point. The agent can advertise the operation
after the socket supplies the GPO-0 commit-time authorization.
The ADM-01 catalog and ADR-0023 govern the profile. Cancellation uses the
Game effect authorization boundary. ADM-03 governs host lifecycle commands.

## market.offer.cancel v1

The ADM-01 command has minimum risk R2, requires `game.economy.moderate`,
and is scoped to one World. Supply a reason and case or change reference
in the signed envelope. The policy may raise the risk and require the
corresponding ADM-01 controls. The target has a canonical
lowercase World UUIDv7 in `world_id`. The other target fields may be absent
or null. Game resolves the Market owner within that World. Routing
to a node or Channel confers no World authority.

The closed params object has exactly these members.

| Member | Type | Required |
|---|---|---|
| `offer_id` | Canonical lowercase Market offer UUIDv7 | Yes |
| `preview_digest` | Unpadded base64url SHA-256 digest or null | No. Required for R4 execution |

Only an open, unexpired offer in the signed World can be cancelled. The
Market owner uses the same book, escrow and custody rules as native Market
settlement. It closes the offer to new fills and returns only unfilled escrow.
Sell items go to the owner's Character Inbox. Buy gold returns to the
owner's Account/World Bank or stays in Market held credit when the Bank
cannot receive it. Past fills, fees, and their receipts retain their original
dispositions. The command uses staff authority and requires no player session
impersonation. Any Character write requiring a live session continues to
use the owning session-generation fence.

### Result

A successful execution returns exactly one of the closed objects below.
`settlement_id` is the Market settlement UUIDv7. The versioned result records
what the original transaction did. A later held credit release leaves that
record intact.

| `outcome` | Other required members |
|---|---|
| `gold_returned` | `settlement_id`, `gold` as an integer from 1 to 999,999,999,999 |
| `gold_held` | `settlement_id`, `gold` as an integer from 1 to 999,999,999,999 |
| `items_returned` | `settlement_id`, `item_units` as an integer from 1 to 64,000 |

A dry run returns `result: null` and puts its effects and digest in
`dry_run_preview`. Execution uses a separate operation ID. Preview must
resolve the scoped open offer under the owner locks and bind the remaining
offer state, custody and refund or held-credit decision. The execution
boundary recomputes that binding under the same locks when a digest is
supplied. If the configured tier is R4,
approval must bind that preview under the shared GPO-0 rules. Before
enabling any tier whose review requires richer preview fields, Game and
Platform must agree on the negotiated typed preview schema.

### Refusals and reconciliation

| Code | Retryable | Condition |
|---|---|---|
| `ADM_UNKNOWN_OPERATION` | No | The agent does not advertise the operation or the version is unsupported |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_REPLAY` | No | ADM-01 signer, signature or nonce refusal |
| `ADM_INVALID_PARAMS` | No | Target, parameters or preview digest violate the closed shape |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | No | Current policy, scope, risk or control evidence refuses the request |
| `ADM_EXPIRED` | No | The signed window has expired |
| `ADM_TARGET_NOT_FOUND` | No | The offer is absent in the signed World |
| `ADM_PRECONDITION_FAILED` | No | The offer is already terminal or expired, or the owner refuses the custody precondition |
| `ADM_PREVIEW_STALE` | No | A required digest is absent, or the scoped, locked effect differs from the supplied preview |
| `ADM_IDEMPOTENCY_CONFLICT` | No | An operation ID is already bound to a different request |
| `ADM_AGENT_SUPERSEDED` | No | The issuing agent lost its owner epoch |
| `ADM_BUSY` | Yes | The owner cannot acquire a conflicting target lock within its execution budget |
| `ADM_TARGET_UNAVAILABLE` | Yes | The owner cannot be reached |
| `ADM_INTERNAL` | Once | An unexpected failure before a proven commit |

The Market settlement, domain event with `ADMIN` source and operation
causation, and ADM ledger and completion receipt must commit together.
Exact internal recovery returns the recorded receipt. Platform reconciles
using the original operation ID and never sends the operation again.
`NotIssued` denotes a refusal before issuing an effect. `ReadFailed` leaves
the outcome unreadable. `IssuedUnknown` means an effect may have committed.
`Committed` carries the immutable receipt.

### Market owner transaction

Migration 3657 installs `game_market_staff_cancel`. It derives cancellation
from the installed Market writer and keeps the player and job entry point's
session and expiry checks. The staff path takes the Character root, Market
book, offer and custody locks used at settlement. The Market occurrence, Bank
or Inbox settlement and domain outbox event commit together. The event carries
`source: "ADMIN"` and the original `admin_operation_id`. An exact historical
read of the native receipt returns the original amounts even after the signed
execution window or held-credit release.

The private preview returns the locked impact and rolls back planning writes.
Execution can compare that plan against the preview authenticated by GPO-0.
A changed plan refuses before settlement. The private owner maps SQLSTATE
`22023` to invalid input and `OM901` through `OM905` to target absent,
expired, conflicting binding, failed precondition and stale preview,
respectively. The production socket must translate those refusals only
after the enclosing transaction establishes that no effect committed.

## Activation and remaining profiles

Keep the operation off by default. The published GPO-0 revision covers
environment trust, result framing and key rotation. Activation also requires
GPO-0 node-side verification, the commit-time permission, scope and revocation
fence, preview digest and raised-tier approval evidence, the effect ledger
and delivery attempts. A socket adapter must authorize the request and
append the ADM receipt in the same transaction as the Market owner call.
The migration keeps this call private to its database owner.
Game and Platform must ratify the operation's version and payloads before
environment policy enables it for explicitly allowed Worlds.
[Game wire ratification](https://github.com/Oteryn/Oteryn-Game/blob/93af12f7eb64e447d3363afd650d732a1935e59b/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md)

### Guild rename owner

Migration 3657 also installs the private `game_guild_staff_rename` executor.
It checks the World, live Guild, expected revision and name against the
existing Guild owner and unique name index. It binds the exact name and
revision transition to an immutable staff receipt and one `ADMIN` event in
the native Guild outbox. The preview uses the same locked selection. The
receipt permits exact historical replay without using a member's session
or changing any membership. The ADM socket and versioned Guild profile
remain pending.

### House disposition read

The private `game_house_staff_disposition_snapshot` pins the current World
property and ownership revision. It uses the native bounded disposition
census, including nested contents and the existing owner-bound recipient
rules. It returns the item count and a fingerprint of the exact custody
inputs. The read creates no disposition job.

House eviction, reset and transfer still require effect admission under the
House Ownership and Contents Disposition owners. Guild disband and membership
still require their own Guild effect entry points. Deferred House and Guild
steps need separately authorized Game stages.

Platform main's Panels Capability Matrix and Proposed Game Operations
describe Bazaar moderation separately. The Market profile here addresses
native Game item offers.
[Panels Capability Matrix](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/architecture/PANELS_CAPABILITY_MATRIX.md)
· [Proposed Game Operations](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md)

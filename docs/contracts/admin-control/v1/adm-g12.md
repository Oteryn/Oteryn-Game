# ADM-G12 moderation profiles

This branch defines the v1 wire profiles and GPO-0 fenced node executors
for Market cancellation, Guild disband, member removal and rename, and
House eviction, reset and transfer.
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

## Activation

These operations default off. Game advertises them when environment trust is
configured, the node route is present and the operation's Game policy
allows the routed World. Game control provisions the GPO-0 current owner and
effect grants. The resolved grant target is `{world_id, offer_id}` for Market
cancellation or `{world_id, guild_id}` for Guild rename. The owner checks the
registered signed attempt, grant and approval revision in the effect
transaction. The node writes the ADM ledger and receipt before committing
that transaction. Platform enables the operation after accepting the
versioned payload. [GPO-0 mutation prerequisites](gpo-0.md)

## guild.rename v1

The minimum tier is R3 and the permission is `game.player.manage`. Use
the shared reason and step-up controls. The signed target uses the same
World-only form as Market cancellation.

| Member | Type | Required |
|---|---|---|
| `guild_id` | Canonical lowercase Guild UUIDv7 | Yes |
| `expected_revision` | Positive decimal revision encoded as a string | Yes |
| `name` | Native Guild name with 2–29 ASCII letters and single spaces between words | Yes |
| `preview_digest` | Unpadded base64url SHA-256 digest or null | No. Required for R4 execution |

The closed success object contains `guild_id`, `previous_name`, `name`,
`previous_revision` and `revision`. The revision advances by one. The dry
run returns `result: null`, and binds those same predicted fields in the
typed Game preview artifact. Execution reads the current Guild under lock
and verifies that the selected preview still describes the change.

An absent Guild in the selected World returns `ADM_TARGET_NOT_FOUND`.
A changed revision or impact returns `ADM_PREVIEW_STALE`. An inactive Guild,
duplicate or identical name returns `ADM_PRECONDITION_FAILED`. The shared
refusals and retryability above apply to the Guild command as well.

The native executor uses the existing name index, revision and Guild outbox.
It binds the exact transition to an immutable staff receipt and one
`ADMIN` event. Exact historical replay returns the recorded transition.

For each operation, a committed preview has its own operation ID and typed
Game artifact. The Market preview uses a dedicated internal receipt with
no settlement identifier. The outer ADM v1 dry-run response has a null
result. Effect reconciliation recovers the original preview or settlement
receipt through the GPO-0 ledger.

## guild.member.remove v1

The minimum tier is R3 and the permission is `game.player.manage`. The
World-only envelope target and shared reason and step-up controls also apply
here. The Game grant binds the exact World, Guild and Character from the
request.

| Member | Type | Required |
|---|---|---|
| `guild_id` | Canonical lowercase Guild UUIDv7 | Yes |
| `character_id` | Canonical lowercase Character UUIDv7 | Yes |
| `expected_revision` | Positive decimal Guild revision encoded as a string | Yes |
| `preview_digest` | Unpadded base64url SHA-256 digest or null | No. Required for R4 execution |

The closed execution result contains `guild_id`, `character_id`,
`removed_rank` (integer 2–20), `previous_revision` and `revision`. A dry run
binds those predicted fields in the Game preview and returns `result: null`.
The revision advances once. Removing a vice leader also releases the
Character's leadership slot and preserves or starts the native active Guild
vice-deficit clock. The current Guild leader is ineligible for this operation.

An absent Character or Guild in the selected World yields
`ADM_TARGET_NOT_FOUND`. A changed Guild revision or preview yields
`ADM_PREVIEW_STALE`. A missing member, current Guild leader, or Guild outside
formation or active state yields `ADM_PRECONDITION_FAILED`. These refusals
are terminal. The shared refusals and reconciliation rules apply.

The native transaction locks the Character root before the Guild, then the
current membership and affected leadership slot. Guild rows, the immutable
staff receipt, the native outbox and the ADM ledger commit together. A
historical replay returns the committed transition.

## guild.disband v1

The minimum tier is R3. The permission is `game.player.manage`, scoped to
one World and the exact Guild. The shared reasons and controls apply.

| Member | Type | Required |
|---|---|---|
| `guild_id` | Canonical lowercase Guild UUIDv7 | Yes |
| `expected_revision` | Positive decimal Guild revision as a string | Yes |
| `job_id` | Canonical lowercase UUIDv7 reserved for the apply operation ID | Yes |
| `plan_expires_at` | UTC RFC 3339 timestamp to the second, at most 30 minutes ahead | Yes |
| `stage_ids` | Ordered 2–27 distinct canonical UUIDv7 identifiers, each distinct from `job_id` | Yes |
| `plan_digest` | Unpadded base64url SHA-256 of the canonical GPO-0 job plan | Yes |
| `preview_digest` | Unpadded base64url SHA-256 digest or null | No. Required for R4 execution |

The closed apply result contains `guild_id`, `job_id`, `pending_revision`
and integer `stages`. The result acknowledges a durable transition to
pending disband. The GPO-0 stage receipts identify the terminal outcome.
The dry run returns `result: null`. Its typed impact binds the revisions,
roster size, invitation count and Guild Bank balance. The dry-run operation
ID differs from the reserved apply ID. The signed parameters stay the same
except for `preview_digest` on apply.

The plan binds the exact World and Guild, with all stages using the plan
expiry as their deadline. It orders `guild.disband.payout`, one
`guild.disband.members` stage per 100 non-leader members rounded up, one
`guild.disband.invitations` stage per 100 invitations rounded up, and
`guild.disband.finalize`. Each stage has the closed `expected_revision`
decimal string. The stage digest hashes the canonical JSON string array
`[world_id, guild_id, expected_revision, operation]`. Payout keeps the
pending revision, and each cleanup batch advances it once. The pinned plan
fixture illustrates a Guild with a leader and a vice leader.

The parent seals the plan, creates the native pending checkpoint and Guild
`ADMIN` event, and commits the ADM receipt with those changes. The existing
World worker calls the native Bank payout and bounded Guild cleanup. Game
control provisions each stage for the current route-owner epoch. The worker
rechecks the grant and locked Guild revision and commits the native change
and stage receipt together. It records a current-authority refusal with no
native change. The final stage removes the last leader and releases ranks.

An absent Guild returns `ADM_TARGET_NOT_FOUND`. A changed revision, plan
or preview yields `ADM_PREVIEW_STALE`. Active Hall ownership, a live Hall
bid, active war escrow or a non-active and non-forming Guild yields
`ADM_PRECONDITION_FAILED`. An elapsed parent window or plan deadline yields
`ADM_EXPIRED`. The shared refusal retryability above applies. Banks keep the
native current leader payout and held-claim rules.

## house.evict v1, house.reset v1 and house.transfer v1

All three use R3 and `game.player.manage`. The World-only envelope target
binds the World. The Game authority grant names the exact House. A transfer
grant also names the current recipient of the accepted native offer.

| Member | Type | Required |
|---|---|---|
| `house_key` | Canonical named-House key, at most 512 bytes | Yes |
| `expected_revision` | Positive decimal property revision encoded as a string | Yes |
| `job_id` | Canonical lowercase UUIDv7 reserved for the apply operation ID | Yes |
| `plan_expires_at` | UTC RFC 3339 timestamp to the second, at most 30 minutes ahead | Yes |
| `stage_ids` | Two ordered distinct canonical lowercase UUIDv7s, each distinct from `job_id` | Yes |
| `plan_digest` | Unpadded base64url SHA-256 of the canonical Game job plan | Yes |
| `offer_id` | Canonical lowercase native House offer UUIDv7 | Required for transfer only |
| `preview_digest` | Unpadded base64url SHA-256 digest or null | No. Required for R4 execution |

Eviction returns the current movable contents through the native depot mail
inbox, clears access, and vacates the property and the Account/World slot.
Reset uses the same item disposition and clears access while preserving
ownership, the slot and paid rent. Transfer completes the selected, already
due accepted sale using its existing consent, recipient reservation, escrow,
rent and payout. The owner at the time of disposition and each item’s
explicit binding determine who receives it. None of these commands needs a
staff actor to take over a player's session.

The apply result has `house_key`, `job_id` and the starting
`ownership_generation`. It records admission of the job. The two Game stage
receipts identify the committed freeze and drain outcome. The dry run has
`result: null` and binds the exact property revision, ownership and access
revisions, owner and recipient, count, custody fingerprint and sale terms
where applicable. The dry run uses a different operation ID from `job_id`.

The signed plan first names `house.disposition.freeze`, then
`house.disposition.drain`. Both stage deadlines are `plan_expires_at`.
Each target is the resolved House grant. Each stage has the closed
`expected_revision` and `contents_digest` string parameters. Its revision
digest hashes the canonical JSON array
`[world_id, house_key, expected_revision, contents_digest, operation]`.
Game control provisions each stage separately. The current native worker
checks both decisions, applies the bounded native custody pass and release
under the ordinary House locks, and commits the entire House moderation
transaction with both stage receipts. A failed or expired drain rolls back
its new freeze. Established native transfer can continue once a pending
staff attachment expires.

| Code | Retryable | Condition |
|---|---|---|
| `ADM_TARGET_NOT_FOUND` | No | The House or selected offer is absent in the signed World |
| `ADM_PREVIEW_STALE` | No | The locked revision, current custody or plan differs from the preview |
| `ADM_PRECONDITION_FAILED` | No | A live competing disposition, a non-personal property, or a sale with missing consent or escrow prevents the action |
| `ADM_LIMIT_EXCEEDED` | No | The House census exceeds the single atomic moderation drain of 100 items |
| `ADM_EXPIRED` | No | The request, plan or bound stage window has elapsed |

The shared refusals, retryability and original-operation reconciliation
rules apply. These profiles cover personal houses and shops. A live House
session or handoff pauses the worker until it clears. No staff operation
accepts a simulated player confirmation or creates a sale offer.

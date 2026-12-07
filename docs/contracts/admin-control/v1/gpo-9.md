# GPO-9 item compensation and confiscation

## 1. Acceptance and activation

Game accepts the inventory owner's confiscation dry-run contract below for
test, pre-production and staging. The Platform-facing executor remains pending.
Production activation requires the separate owner decision. The Game preview
owner defaults to an empty set of enabled worlds. Game owns item state and
custody. Platform submits signed requests through ADM.

The proposal and matrix describe the character target, case binding, R4
confiscation and Game custody evidence. [Platform §7](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#7-item-compensation-or-confiscation)
[Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/architecture/PANELS_CAPABILITY_MATRIX.md#L119)

## 2. Confiscation dry run v1

The operation selector is `character.item.confiscate`, version `1`. It uses
an ADM v1 command with `dry_run=true`, `risk_class=R4` and
`actor.permission=game.player.item.confiscate`. A scoped senior GM must supply
a reason, case reference and a requester step-up less than five minutes old.
The request must be in its signed window. Approval follows the dry run.
The ADM dispatcher provides signature verification, current scoped grants and
response signing. The Inventory and Item Custody owner verifies that the
canonical account, character and world match the current Game root.

The sole authority for account, character and world is `target.account_ref`,
`target.character_id` and `target.world_id`. They are canonical lowercase
hyphenated RFC 4122 version 7 UUIDs. `target.node_id` is null. Channel
placement remains a separate Game concern.

| Parameter | Wire type and interpretation |
| --- | --- |
| `expected_inventory_revision` | Base64url unpadded SHA-256 for the Game direct-backpack projection |
| `item_definition_key` | Nonempty Game production key, up to 512 UTF-8 bytes |
| `definition_revision` | Nonempty exact stored definition revision, up to 512 UTF-8 bytes |
| `quantity` | Integer from 1 through 100, equal to the current whole instance quantity |
| `provenance_ref` | Canonical version 7 UUID identifying the Game-recorded mint transaction of the selected instance |
| `line_id` | Canonical version 7 UUID identifying the documented line |
| `item_instance_id` | Canonical version 7 UUID identifying the exact existing instance |
| `custody_location` | Literal `character_backpack` |
| `expected_custody_revision` | Positive canonical decimal string representing the item state revision as a u64 |

The preview covers a direct, active backpack entry of the offline character.
A stack is selected by its instance identity and whole quantity. An entry with
nested contents and a partial-stack selection are refused. Bazaar custody
takes precedence over ordinary inventory custody. The owner looks up the
Game escrow location using the signed seller character, account and world.
The owner takes one read-only PostgreSQL snapshot and checks the request
window before and after reading. [Bazaar custody proposal](https://github.com/Oteryn/Oteryn-Platform/blob/324919d1f98c1c196cbc005a18e6566ffabc6268/docs/contracts/OTERYN_V2_BAZAAR_CONTRACT_PROPOSAL.md#item-custody-and-transferability)

### Owner preview result schema version 1

The closed preview body contains `item_instance_id`, `item_definition_key`,
`definition_revision`, `quantity`, `provenance_ref`, `line_id`,
`custody_location`, `parent_item_instance_id`, `placement_ordinal`,
`inventory_revision`, `custody_revision` and `preview`. The placement ordinal is
a positive decimal string. `preview` is the ADM `Preview` shape, with ordered
`character_backpack` and `item_custody` effects and a base64url unpadded
digest. Both after-revisions are null for this preview. The owner completes
synchronously with a preview or refusal.

The inventory revision hashes the JCS array in `snapshot.json`. The ordered
backpack projection includes the root and bag state and at most 256 direct
entries in placement order. The preview digest hashes a JCS array containing
the operation name, operation version, requester ID, target, reason, typed
parameters, current character lease generation, full selected projection row
and ordered effects. The owner uses the ADM canonical encoder. Transport
identifiers, approval and execution-only parameters stay outside this digest.
Platform can use the pinned evidence to verify the expected digest. Publication
of the rich preview requires GPO-0's signed and negotiated preview variant.

### Owner refusals

| Code | Condition | Retryable |
| --- | --- | --- |
| `ADM_UNKNOWN_OPERATION` | World disabled or unsupported selector, version or mode | No |
| `ADM_INVALID_PARAMS` | Malformed closed parameters or target | No |
| `ADM_LIMIT_EXCEEDED` | Quantity or projection exceeds the admitted bound | No |
| `ADM_FORBIDDEN` | Requester lacks the operation permission | No |
| `ADM_RISK_CLASS_MISMATCH` | Envelope risk differs from R4 | No |
| `ADM_CONTROL_MISSING` | Case controls or recent requester step-up absent, or approval supplied to the dry run | No |
| `ADM_EXPIRED` | Outside the signed request window | No |
| `ADM_TARGET_NOT_FOUND` | Character unavailable under signed account and world | No |
| `ADM_PRECONDITION_FAILED` | Active or reconnecting character, or missing offline authority evidence | No |
| `ADM_PREVIEW_STALE` | Inventory or custody revision differs from the expected revision | No |
| `INVALID_ITEM_DEFINITION` | Definition identity differs from Game's persisted item | No |
| `PROVENANCE_UNVERIFIED` | Mint transaction differs from Game's persisted item | No |
| `ITEM_CUSTODY_MISMATCH` | Item moved, outside the admitted source, contains items, or requested quantity differs from the whole stack | No |
| `ITEM_HELD_IN_ESCROW` | The target's selected item is in Game Bazaar custody | No |

The owner reports infrastructure failure as `ReadFailed`. The caller can
reconcile independently of a new business action. `NotIssued` records a
pre-effect refusal. `IssuedUnknown` and `Committed` are execution outcomes
owned by the shared effect path.

### Pinned fixtures

The fixture set lives in [fixtures/gpo-9](fixtures/gpo-9/). It contains a
test-key signed ADM request, the closed owner preview, the digest evidence and
one specimen of each owner refusal. Copy the fixtures from Game commit
`001ba3aa002178ec6a2f67fbfd25ef8225f99a02` and verify the co-located
`SHA256SUMS` manifest. The signed Platform-facing preview envelope will be
pinned in the negotiated GPO-0 result schema revision.

## 3. Remaining executor work

The base ADM verifier requires approval even for R4 previews. GPO-0 must
allow scoped pre-approval dry runs and wire the signed typed result. The
Platform also needs a Game-owned source of the inventory revision and
provenance in a newly negotiated read profile.

Confiscation execution needs GPO-0's trusted issuer identity, independent
current requester and approver authorization, revocation fence, bound
preview evidence, effect ledger, transactional receipt and delivery recovery.
The deciding transaction must re-resolve the item, whole stack, provenance,
inventory, custody, offline lease generation and restrictions under Game
locks, then move the exact instance and its attributes to restricted Game
custody. It must refuse escrow and preserve session-generation fencing.
The executor must retain the same receipt for issuer, operation and intent
replay and refuse conflicting intent with `ADM_IDEMPOTENCY_CONFLICT`.
Game and Platform must qualify the end-to-end authority, preview, expiry,
refusals, receipt and replay before advertising the execution profile.

`character.item.compensate` remains pending. Its executor requires a
canonical Game loss record for each authoritative loss occurrence and item
line, ownership and definition bindings, allowance and revision checks,
capacity admission, stack-safe grants and an atomic decrement under that
canonical loss lock. The R3 limit and R4 escalation remain to be ratified
alongside the admissible loss sources. Cases, aliases and new operation IDs
must resolve to the same allowance.

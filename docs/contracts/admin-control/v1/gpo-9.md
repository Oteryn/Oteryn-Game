# GPO-9 item compensation and confiscation

## 1. Acceptance and activation

Game accepts item compensation and confiscation v1 for test, pre-production
and staging. Production activation requires a separate owner decision. The
agent advertises the operations for an explicitly configured world rule and
node route. The node issues effects only for GPO-0 registered attempts under
an active Game authority snapshot. Platform submits signed requests through ADM.
Game owns all item writes, custody and loss allowance state.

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
Platform can use the pinned evidence to verify the owner digest. The signed
response also carries the canonical GPO-0 approval digest described in §4.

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
| `ADM_IDEMPOTENCY_CONFLICT` | Operation ID is already bound to another intent | No |
| `INVALID_ITEM_DEFINITION` | Definition identity differs from Game's persisted item | No |
| `PROVENANCE_UNVERIFIED` | Mint transaction differs from Game's persisted item | No |
| `ITEM_CUSTODY_MISMATCH` | Item moved, outside the admitted source, contains items, or requested quantity differs from the whole stack | No |
| `ITEM_HELD_IN_ESCROW` | The target's selected item is in Game Bazaar custody | No |

The owner reports infrastructure failure as `ReadFailed`. The caller can
reconcile independently of a new business action. `NotIssued` records a
pre-effect refusal. `IssuedUnknown` and `Committed` are execution outcomes
owned by the shared effect path.

### Pinned fixtures

The fixture set contains signed ADM requests and preview, success and refusal
responses for both operations, plus canonical preview artifacts, the R4
approval and the test public key. Copy the files from Game commit
`432d3076756eec54aff25e8b1cb4a8bdf7311ef1` and verify the co-located
`SHA256SUMS` manifest. Its SHA-256 is
`39ba4a2d274738d3161f70c0c0d134df94a86e70ceea75170de6f5ac8bbfa8b2`. [fixtures/gpo-9](fixtures/gpo-9/)

## 3. Game-side effects

The dispatcher stages the Game effect inside its authorized transaction. The
scope and approval fence, shared operation claim, ledger and receipt use
GPO-0. Migration `3645` exposes fenced dispatch to Game runtime. The custody
and grant tables require an authorization audit and a shared committed receipt
for the same operation, instance and transaction.

Confiscation recomputes the preview under the admission and inventory locks.
It removes the exact backpack entry and places the existing item in
restricted Game custody. The custody row binds the issuer, operation and
intent to the previous placement and session lease generation. The original
instance, definition, quantity and attributes are retained. The closed
effect result carries the instance, quantity, resulting inventory revision
and resulting custody revision.

### Compensation v1

`character.item.compensate` uses `game.player.item.compensate` and the same
signed account, character, world and case controls. The Game limit is 20
units per line at R3. A line of 21 to 100 units requires R4. The amount is
also bounded by the exact recorded loss allowance. The closed parameters
use the common item definition, definition revision, quantity, provenance
and line fields, with `expected_inventory_revision`, `loss_id` and
`expected_loss_revision`. The inventory revision refers to the Game-owned
Character Inbox for this operation. Provenance is the exact retired item ID.

A Game operator admits a loss only after reviewing a completed Game world
reset or activity retirement of a descendant of a death drop. The native
retirement transaction identifies the loss. The registration binds the
eligible account, character, world and exact item definition to a curated
content digest. A different case or line binds the same allowance and the
native item identity can register only once. Registration caps the allowance
at the proven retired quantity. The first profile compensates plain items;
the Game operator vets their definition against the pinned content before
admission.

The preview binds the exact remaining allowance, current definition, Inbox
revision and offline lease. The executor locks the same loss, checks the
current world content activations and Inbox capacity, decrements the
allowance and mints one whole stack into the Character Inbox in the same
transaction. The closed effect result contains `item_instance_id`,
`quantity`, `inventory_revision`, `custody_revision`, `loss_revision`
and `remaining_quantity`. `QUANTITY_LIMIT`, `PROVENANCE_UNVERIFIED`,
`LOSS_ALLOWANCE_EXCEEDED`, `INVALID_ITEM_DEFINITION` and `INVENTORY_CAPACITY`
are terminal owner refusals. ADM expiry, stale preview, permission and
control refusals apply as above.

## 4. ADM result and replay

The node returns its retained receipt through the ADM channel. Each new
operation has a closed operation-specific result type with a preview and
a committed variant. The signed dry-run response uses `dry_run_preview.digest`
as the canonical GPO-0 approval digest. The nested domain projection carries
its own snapshot digest for auditing. Execution of either operation binds
the canonical preview digest in `params.preview_digest`.

Both operations keep the existing ADM v1 status semantics. A dry run or a
committed effect returns `succeeded` with the corresponding typed result
and ledger ID. Native refusals are terminal. The agent seals authoritative
pre-effect refusals using the shared ledger and keeps unresolved delivery
outcomes separate from final receipts. A duplicate correction line with a
different operation returns `CORRECTION_ALREADY_APPLIED` when the proposed
correction otherwise matches current evidence. An exact registered delivery
recovers the original receipt and a conflicting command binding returns
`ADM_IDEMPOTENCY_CONFLICT`.

## 5. Item correction candidate reads

`player.inventory.get` v2 is an R1 scoped read. It looks up one offline
character under the signed account, character and world. A trusted environment
advertises version 2 when its route enables either item operation. The agent
checks the world against the current rule for the selected item operation
before reading a candidate or returning a retained response.
Its closed parameters are `{kind:"compensation",loss_id}` or
`{kind:"confiscation",item_instance_id}`. The closed result carries the
same kind and one typed `candidate` with the exact source, definition,
quantity or allowance, and expected revisions needed by the dry run.
The v1 inventory result retains its existing shape.

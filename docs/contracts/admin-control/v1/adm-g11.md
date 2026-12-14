# ADM-G11 World configuration

This candidate specifies the boot-time native content activation issuance for
one Channel. It is a contract and conformance slice of ADM-02 Phase 3. Game and
Platform must enable the operation explicitly in each environment after the
executor and consumer pass qualification. The current agent omits it from
`hello`.

[ADM-02 §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#8-delivery-plan) ·
[ADM-01 §§3–7](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) ·
[Platform ADM wire ratification](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md)

## World Topology ownership

Platform World Registry owns canonical `WorldId`, `ChannelId`, their membership
relation, lifecycle configuration, and routing eligibility. Game consumes the
exact `(WorldId, ChannelId)` under that authority. Game owns the fenced runtime
assignment for that pair and its content issuance. A node, route, local
database key, or assignment generation cannot stand in for either ID.

[World Topology contract](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/OTERYN_V2_WORLD_TOPOLOGY_CONTRACT.md#canonical-owner-and-consumers) ·
[Platform panel operations](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#shared-controls-and-wire-conventions)

## `world.content.activate` version 1

Command, minimum R3, permission `game.world.config`, with a reason and requester
step-up under ADM-01. R3 supports dry run. A policy that raises the risk to R4
requires the shared GPO-0 R4 approval and mandatory preview controls.
`target.world_id` carries the canonical lowercase RFC 9562 UUIDv7. The other
target members must be omitted or null. The Channel in `params.channel_id`
uses the same lexical format and must resolve under that World to a separate
`ChannelId`.

[Closed parameters](fixtures/adm-g11/world.content.activate.v1.params.schema.json)

| Member | Value |
|---|---|
| `channel_id` | The existing canonical Channel UUIDv7 in the signed target World. |
| `activation_sequence` | Requested positive u64 activation sequence as a canonical decimal string. |
| `previous_sequence` | Current positive u64 activation sequence as a canonical decimal string, or explicit null for first issuance. |
| `server_artifact_digest` | SHA-256 of the server artifact, 64 lowercase hex characters. |
| `client_artifact_digest` | SHA-256 of the client artifact, 64 lowercase hex characters. |
| `frame_binding_digest` | SHA-256 of the native entry frame binding, 64 lowercase hex characters. |
| `preview_digest` | Optional on R3 execution, required on R4 execution. Unpadded base64url of 32 bytes. Omit for preview. |

All fields except `preview_digest` are required. Sequences must have no sign,
zero prefix, fraction, or exponent, and the requested sequence must exceed its
non-null predecessor. Validate these constraints and reject unknown keys or
repeated envelope target fields.

### Effect and terminal results

Resolve the digest tuple from already-built content qualified for the exact
scope. The caller supplies no paths, artifact URLs, release credentials, host
verbs, or executable inputs. The native writer applies the sequence
compare-and-swap and existing World reset constraints. A new ADM command
requires an unused sequence, including when a CLI issuance already recorded
identical artifact bytes at that sequence. Reconcile a previously committed
ADM command by its original effect receipt.

The effect is one durable issuance for the next qualified boot. The node
validates the latest issuance against the artifacts before starting Channel
runtime. Live reload, restarting a node, admitting sessions, and changing
routing eligibility are outside this profile. Host transitions require
separate ADM-03 authority. Session holders and their generations stay under
the existing runtime and admission fences.

[Native issuance owner](../../../../crates/gameplay/durability/src/durability/content_activation.rs) ·
[World reset guard](../../../../apps/game-server/migrations/0148_world_reset.sql) ·
[ADM-03 §7](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md#7-adm-01-relation-and-acceptance-limits)

| Terminal variant | Envelope fields |
|---|---|
| Issued | `status: succeeded`, `error: null`, closed result with the Channel, predecessor, issued sequence, the three digests and `activation: next_boot`. `effective_revision` equals the issued sequence. `game_ledger_id` identifies the durable receipt. `dry_run_preview: null`. |
| Preview | `status: succeeded`, `error: null`, `result: null`, `effective_revision: null`, one `dry_run_preview` effect. A preview has no activation effect or effect receipt. |
| Refusal | `status: rejected` before acceptance, `expired` for admission expiry, or `failed` for a fenced terminal refusal after acceptance. `result`, `dry_run_preview`, and `effective_revision` are null. The existing `error` object carries the code and retryability. |

[Closed issued result body](fixtures/adm-g11/world.content.activate.v1.result.schema.json)

### Dry-run impact

Compute the preview using the same scope, artifact, grant, predecessor and reset
checks as execution, under a consistent read of the owning state. The preview
effect has `aggregate: channel_content_activation`, the canonical Channel ID
in `id`, and the observed and proposed sequences in `before_revision` and
`after_revision`. The before revision is null for first issuance.

The operation's input to the shared preview binder includes the operation and
version, issuer environment, actor and permission, World target, typed params
excluding `preview_digest`, one effect, and current owner facts. The facts
include the authoritative topology revision, reset epoch and digest of the
qualified staged manifest. The signed preview fixture pins a candidate JCS
digest over those inputs. GPO-0 owns the production digest and any additional
approval or expiry binding. Re-read the same facts in the effect transaction
and reject a supplied digest that differs from the current preview. Preserve
the predecessor CAS even for an R3 execution without a preview.

### Refusals and reconciliation

| Code | Retryable | Condition |
|---|---|---|
| `ADM_UNKNOWN_OPERATION` | no | Unknown version or operation omitted from this agent's advertisement. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | no | Invalid environment trust or request signature. |
| `ADM_INVALID_PARAMS` | no | Invalid target shape, identifier, sequence, digest, or closed params. |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | no | Missing current grant or scope, incorrect risk or missing controls. |
| `ADM_REPLAY` | no | Captured signed envelope is submitted again to normal ADM admission. |
| `ADM_EXPIRED` | no | Outside the signed window at admission or before commit. |
| `ADM_AGENT_SUPERSEDED` | no | Delivery owner epoch is no longer current. |
| `ADM_TARGET_NOT_FOUND` | no | Authorized lookup proves the World or Channel does not exist, or the Channel belongs to a different World. |
| `ADM_PREVIEW_STALE` | no | Bound preview differs from the recomputed preview, or a required preview is missing or expired. |
| `ADM_PRECONDITION_FAILED` | no | Sequence collision, changed predecessor, unavailable or incompatible qualified content, or reset state denies activation. |
| `ADM_IDEMPOTENCY_CONFLICT` | no | An already bound operation ID is reused with another effect binding. |
| `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY`, `ADM_INTERNAL` | yes | Authoritatively closed pre-effect attempt with unavailable dependencies, contention, or an internal error. ADM-01 limits internal retry to once. |

Platform never resends an operation ID. Game may retry publication of the same
signed result for its original delivery until Platform records it.
After a lost reply, authenticated readback of the exact original binding
returns the original committed receipt. An expired original delivery can be
reconciled against that receipt. A captured envelope remains subject to the
ADM nonce check. The conflict vector seeds a retained operation binding before
any native activation. Its alternate delivery has a fresh nonce and changed
intent, and tests the receiver's refusal of conflicting reuse. Platform never
sends that alternate delivery. Keep `NotIssued` (authoritative pre-effect refusal),
`ReadFailed` (no authoritative lookup), `IssuedUnknown` (possible commit),
and `Committed` (receipt proven) distinct. `ReadFailed` and `IssuedUnknown` require reconciliation before another attempt
can be considered. They never establish that the effect was refused.

### Commit and enablement dependencies

Use the GPO-0 ratified result transport and environment trust profile. The
remaining shared prerequisites include the effect authorization fence,
R4 approval evidence, preview binding, the effect ledger, and fenced delivery
attempts. In the native owner transaction, recheck the signed deadline,
current owner epoch, actor's permission and exact scope, native control grant,
current World Topology reference, predecessor and reset state. Serialize these
checks with revoke and effect writers. Advance the native issuance and persist
the effect binding and durable receipt in that transaction. Reuse the native
activation owner's CAS and reset restrictions. Calling its standalone
`record_content_activation` and writing a receipt later leaves a crash window.
A new catalog entry is safe to advertise only after both sides support the
version and the environment's signer, Game role, and exact scope are enabled.

The signed vectors describe independent scenarios. Fixture responses with a
non-null result contain this proposed profile's body. The existing ADM result
union requires a new operation variant before it can carry that body. All
prior v1 operation result bodies retain their current shapes. The vector keys are
test-only Ed25519 keys.

[Signed wire vectors](fixtures/adm-g11/world.content.activate.v1.vectors.json) ·
[Game wire ratification and remaining GPO-0 prerequisites](https://github.com/Oteryn/Oteryn-Game/blob/93af12f7eb64e447d3363afd650d732a1935e59b/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md#refusals-and-hand-off)

## Runtime consumers and qualification

Channel boot reads the newest native issuance for its World and Channel before
constructing gameplay state. The resulting content pin supplies movement
collision cells, door content, spawn source, and the active gameplay catalogue
used to load spells. A change to the staged manifest alone must fail boot until
the same Channel has a matching issuance. Qualification must observe gameplay
data from the newly issued generation and keep other Channels on their own
issuances.

[Channel boot consumer](../../../../apps/game-server/src/node/serve/channel_boot.rs) ·
[Native activation](../../../../crates/gameplay/content/src/content/activation.rs) ·
[Boot and movement tests](../../../../apps/game-server/src/lifted_tests/auto/adm_g11_content_activation.rs)

The scheduled-event catalogue supplies concrete multipliers to kill rewards,
combat training and spawn, with time-bound settlement for training. It has no
durable per-World base-rate input. Each supported base rate needs an owned
revision read at the corresponding gameplay boundary, combined with the
existing event rate. Pending settlements must retain the rate used to prepare
them. The durable field-world policy already supplies PvP mode through the
runtime scope's current policy revision.

[Scheduled rates](../../../../crates/gameplay/foundation/src/scheduled_events.rs) ·
[Kill reward consumer](../../../../crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs) ·
[World PvP policy](../../../../crates/gameplay/durability/src/durability/spell_field_policy.rs)

The node loads Store purchase mode from its startup configuration. Store
purchase admission and reconciliation use that mode. A separate World flag
needs a durable runtime input that gates fresh purchases and preserves
completion of retained operations. Node restore restrictions continue to
apply independently of a World flag. The coin market's client capability
switch also comes from deployment configuration. No ADM flag uses these
startup settings as its authority.

[Node Store config](../../../../apps/game-server/src/node/config.rs) ·
[Store purchase consumer](../../../../crates/gameplay/dispatch/src/gameplay_transport/store.rs) ·
[Coin market consumer](../../../../crates/gameplay/dispatch/src/gameplay_transport/coin_market.rs)

## Remaining ADM-G11 operations

- `world.configure` includes rates under ADM-01 §6.1. It needs a Game-owned
  versioned rules/configuration writer, declared save-versus-boot application
  per field, and proof that the normal gameplay consumers use that revision.
  Registry display and lifecycle fields stay with the Registry owner.
- `world.feature_flag.set` needs a closed Game feature registry, an owned
  per-World revision and activation semantics for each supported flag.
- `world.channel.assign` and `world.channel.revoke` must use the native
  assignment writer and its selected current node incarnation and assignment
  generation, under authoritative Registry membership. They grant no route
  eligibility or session authority.
- `node.launch_authorization.issue` and `node.launch_authorization.revoke`
  must use the native registration owner. Launch secrets need an approved
  protected delivery path outside ordinary ADM results and audit fields. A
  registration grant supplies no ADM-03 start or deploy authority.
- Content activation still needs the GPO-0 caller, transaction integration,
  an authoritative staged manifest lookup, environment binding, and
  production-caller PostgreSQL cases.

# ADM-G16 world lifecycle

Status is a Game wire profile proposal under [ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) and [ADM-02 §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#8-delivery-plan). The wire codec and fixtures can be consumed for contract review. Execution and advertisement require the dependencies below.

Both operations are ADM-01 commands at operation version `1`, with minimum risk `R4` and permission `game.world.admin`. Use the ratified ADM-01 hello, channel and results framing. `target.world_id` is the sole request source of the Platform Registry's canonical lowercase UUIDv7 WorldId. The other target slots are null. The operations address the whole world. The Registry supplies its complete current ChannelId roster under the same WorldId. Each ChannelId is independently issued and scoped to its owning world.

## `world.create` v1

| Parameter | Type and meaning |
|---|---|
| `registry_snapshot_digest` | SHA-256 digest of the expected Registry reservation for this closed world, including its WorldId, channel roster and topology revision. |
| `bundle_digest` | SHA-256 digest identifying the verified, already-built world bundle, including the map and content. |
| `ruleset_revision` | ASCII token of 1–128 bytes using letters, digits, `.`, `_`, `:` and `-`. Identifies an installed ruleset compatible with that bundle. |
| `preview_digest` | Null or omitted for a dry run. Required digest for execution. |

Platform reserves a fresh WorldId and its ChannelIds in a closed Registry entry with native routing disabled before seeking a Game preview. That reservation is independently authorized and retained on an uncertain outcome. Game resolves the reservation and artifact compatibility through their current authorities. Creation prepares the Game persistence namespace scoped to the reserved ID, binds the verified map, content and ruleset, and initializes the declared channel scopes with admission closed. Game commits that state and the durable success receipt together. On a verified success, Platform records the Game receipt against its reservation under the Registry fence and leaves admission closed. Runtime assignment, startup and opening admission are separately authorized operations.

Terminal success has the closed result body `{ "world_id": "<WorldId>", "state": "closed" }`. The envelope carries the committed Game revision and receipt reference. The successful dry run describes the proposed world initialization and each declared ChannelId. It read-checks the reservation, absence of conflicting Game state, and the installed artifact and ruleset bindings.

## `world.retire` v1

| Parameter | Type and meaning |
|---|---|
| `registry_snapshot_digest` | SHA-256 digest of the expected closed Registry topology, including its WorldId, channel roster and topology revision. |
| `expected_world_revision` | SHA-256 digest of the expected Game world lifecycle revision. |
| `preview_digest` | Null or omitted for a dry run. Required digest for execution. |

Enter retirement with Registry routing closed and Game admission closed through the authorized admission workflow. Reopening or changing the roster invalidates the prepared retirement. The Game plan covers every live or persisted runtime scope in the world. Drain under the current assignment and session-generation fences, ensure that admission and writes stay sealed, and obtain authoritative final-save evidence for the sealed revisions. Archive or retain a verifiably restorable immutable copy of those revisions. The archive manifest covers every affected scope and final-save receipt. Retain character authority and support the existing transfer path for characters in the retired world. Pin the archive manifest and commit the Game retirement marker and durable receipt in one transaction. Platform marks the reserved identity retired under its Registry fence only after verifying the Game receipt. Retain the WorldId and ChannelIds permanently. Host process transitions, when needed, require independently authorized ADM-03 actions and their verified terminal receipts.

Terminal success has the closed result body `{ "world_id": "<WorldId>", "state": "retired", "archive_digest": "<digest>" }`. The archive digest identifies the manifest committed by Game. The envelope carries the committed Game revision and receipt reference. The successful dry run describes the change to the world and each affected channel. It binds the preconditions for sealing, saving and archiving, including the current topology and assignments. The final save and archive receipts are execution evidence generated at those stages.

## Preview, outcomes and reconciliation

Parameter and result objects are closed. Digests on this profile are canonical unpadded base64url encodings of 32-byte SHA-256 hashes. The Registry snapshot and Game lifecycle revision fields are expectations for comparison with current authority. Establish the Registry snapshot definition and fence in the Registry producer contract before enabling either operation.

Dry run uses a separate operation ID, requires scoped requester authority, reason and recent step-up, and returns `succeeded` with `result: null`. Use the existing `dry_run_preview` type. List the world effect followed by the channel effects in ascending ChannelId order. Use `world` and `channel` as aggregate names with their respective IDs and the relevant before and proposed after revisions. GPO-0 binds the digest to the exact intent, world, environment, and current authoritative preconditions, independent of the dry-run delivery identity. Approval is obtained after preview and binds that digest to the same intent, revisions and scope. Execution requires a distinct, currently scoped approver. Re-read the preconditions, authorization and expiry under the effect fence immediately before any commit, including job admission and each separately authorized deferred stage. A new preview and new approval are required when an unconsumed preview precondition changes. Later stages recognize the plan's own changes through its durable stage receipts and revalidate the remaining preconditions. A stage refusal after plan admission has `error.retryable: false` for that attempt, even if the underlying failure condition could clear.

Only terminal execution success carries an operation result. `accepted` records durable plan admission and `in_progress` follows recorded stage boundaries. Refusals and other terminal statuses have `result: null`. After admission, a stage refusal records `failed` and the last durable stage; the previous stage receipts remain recoverable by the original ID. Cancellation, where supported by the owning orchestrator, stops at a recorded safe point before the next effect. A committed retirement requires reconciliation to its terminal receipt.

| Refusal | Retryable | Meaning |
|---|---|---|
| `ADM_UNKNOWN_OPERATION` | No | Operation or version unavailable in the serving environment. |
| `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE` | No | Signer or environment binding fails authentication. |
| `ADM_INVALID_PARAMS` | No | Unknown member, invalid field value, unsupported target slot, or preview digest supplied for a dry run. |
| `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING` | No | Scope, permission, risk, reason, step-up or approval refused. |
| `ADM_EXPIRED`, `ADM_REPLAY`, `ADM_AGENT_SUPERSEDED` | No | Freshness, nonce, or serving owner fence refused. |
| `ADM_IDEMPOTENCY_CONFLICT` | No | Operation ID reused with a different signed intent binding. |
| `ADM_PREVIEW_STALE` | No | Execution digest missing, unknown or mismatched, or approved preview preconditions changed. |
| `ADM_LIMIT_EXCEEDED` | No | Complete preview exceeds the negotiated wire bounds. Omitting affected scopes is forbidden. |
| `ADM_TARGET_NOT_FOUND` | No | Authoritative Registry lookup finds no matching world or reservation. |
| `ADM_PRECONDITION_FAILED` | No | Live state is ineligible, such as a conflicting namespace, incompatible artifact, open admission, unfenced scope, or missing verified save or archive evidence after an authoritative read. |
| `ADM_BUSY`, `ADM_TARGET_UNAVAILABLE`, `ADM_INTERNAL` | Yes | Conflicting work, unavailable authority or unexpected pre-effect failure, with durable evidence that the attempt cannot commit. |

Platform sends one attempt per `admin_operation_id`. It reconciles delivery uncertainty and reads the original receipt by that ID. A same-binding exact duplicate at Game's boundary recovers the recorded receipt without running the effect. A new approved operation ID requires an authoritative determination that previous work cannot still commit. Retryable describes the failure condition and gives no permission to resend an operation ID or bypass a fence.

Keep `NotIssued` (durable proof that the effect cannot commit), `ReadFailed` (authoritative read could not establish state), `IssuedUnknown` (effect may have committed), and `Committed` (durable receipt) distinct. A read failure or issue uncertainty keeps Platform in reconciliation. The Game effect and its durable receipt commit together, and each change of Platform Registry state commits with its own verified Game receipt correlation. The two stores reconcile through durable evidence across the boundary.

## Game effect storage

Migration `3661_admin_world_lifecycle.sql` installs the Game-owned create and retire effects. Creation records the closed admission row, immutable bundle and ruleset binding, and between 1 and 100 distinct ChannelIds in one transaction. The channel bound matches the existing admin world read limit. The read-only availability function checks the Game namespace before preview, and creation repeats that check under its write fence. The exact read in `admin_read.world_lifecycle` exposes the stored lifecycle revision, the creation bindings and any retirement record.

Retirement checks a closed admission revision, no nonterminal sessions across the world, and revoked runtime assignments across every scope kind. The cut includes the latest assignment source revision for the world. An assignment change invalidates that cut even if all assignments later return to revoked. The retire effect records the verified archive manifest digest, advances the admission fence and leaves admission closed. The database rejects reopening, new assignments, and incoming character placement for a retired world. Outgoing character transfer remains governed by Character Authority.

Both write functions are private to the database owner until a fenced production caller is available. A deferred constraint requires a matching GPO-0 authorization and committed success receipt in the same transaction as each write. The retirement cut establishes Game eligibility. Before retirement, the caller must also verify the final-save and archive evidence required by this contract.

## Dependencies and enablement

GPO-0 owns environment-bound signing and trust, current requester and approver authorization, the R4 preview digest and approval checks, the effect fence and ledger, and delivery-attempt reconciliation. Platform Registry needs an authenticated reservation and complete topology read plus a fence that serializes topology changes with lifecycle commits, and the Platform consumer needs the two version-1 result cases in its trusted catalogue. Game needs the authorized caller for the storage effects and an immutable retirement plan binding the drain, final-save, archive and finalization stages to GPO-0's deferred-stage APIs. ADM-03 controls apply wherever an independently issued host effect is necessary.

Keep both commands off by default. Enable per environment only with the Registry and Game fences, the approved authorization profile, verified signed result handling, and production-caller coverage for success, refusal, invalid input, exact replay, conflicting reuse, expiry and stale preview. The schema pairs and test vectors for the proposal are in [fixtures/adm-g16](fixtures/adm-g16/). Existing ADM-01 schemas and operation bodies retain their pins.

The signed examples use fixture-only keys. The example preview digest illustrates the link from preview to approval and execution. The digest computation and revocation fences are GPO-0 dependencies. [LOCK.md](LOCK.md) pins the signed examples and schema bytes.

# ADM delivery dispositions v1

**Status: DRAFT.** Game and Platform must accept this amendment before implementation. It covers test, pre-production and staging. Platform owns authenticated dispatch and acceptance. Game owns identity reservation, outcome evidence and disposition IDs. The ADM v1 request and ordinary result envelope schemas stay intact. Negotiated poll and result correlation add delivery records and an explicit status mapping. Revision-zero bare HTTP behavior is specified separately below. [Game wire pin][game-wire] · [Platform wire ratification][platform-wire]

At the Platform pin `a2be8f5606203bfa9d276dee7c53e547e9c500c3`, the poll emits a bare envelope array. An agent binding can serve multiple World and Node routes. The bare result handler looks up an epoch from the request UUID and authenticated agent, then checks ownership. Those paths cannot correlate a conflicting envelope or safely infer an envelope's assignment from the mTLS agent alone. Keep the existing wire mode for unnegotiated deployments. It cannot enable GPO-0 under this amendment. [Pinned poll][old-poll] · [Pinned results][old-results] · [Pinned epoch lookup][old-epoch]

## Common encodings and closed schemas

All objects below are closed. Every listed member is required. Null is allowed only where stated. Reject duplicate members, extra fields, invalid UTF-8, and noncanonical input where this contract requires JCS. The tables and tagged unions are the normative schemas. ADM result and historical receipt bodies use their pinned closed schemas. ADM request structure and operation validation are separate. All hashes are SHA-256, base64url without padding, exactly 43 characters decoding to 32 bytes. Signatures are Ed25519, base64url without padding, exactly 86 characters decoding to 64 bytes. Compare canonical bytes on replay. Use RFC 8785 JCS, UTF-8, with interoperable JSON numbers. No BOM, trailing newline or whitespace is part of canonical bytes. [Game canonicalization and signing][canonical]

| Type | Encoding |
| --- | --- |
| UUID | Canonical lowercase RFC 4122-variant UUIDv7 string. |
| ID text | At Game structural decode, exact incoming JSON string, 0–128 UTF-8 bytes. Platform issuance, dispatch storage and negotiated receiver correlation require canonical UUIDs. |
| Dispatch reference | Positive base-10 integer as a string, no leading zero, at most 19 digits and at most signed 64-bit max. Platform assigns this transport record key per environment. It is never an ADM UUID reservation. |
| Epoch or generation | JSON integer in `1..9007199254740991`. |
| Agent or key ID | ASCII `[A-Za-z0-9][A-Za-z0-9._-]{0,127}`. |
| Route | `global` or `world/<canonical World UUID>`. This comes from assignment metadata. World and Node target checks still apply to operation semantics. |
| Time | UTC RFC 3339 to whole seconds, canonical `YYYY-MM-DDTHH:MM:SSZ`. Historical receipt bytes keep their source encoding. |
| Fingerprint | Hash of JCS of the full incoming request **including** its `signature`. Signature verification on the request still uses JCS with that member omitted. |

Cap a signed request at 256 KiB and a decoded retained receipt at 512 KiB before base64url encoding. The largest encoded receipt is 699,051 bytes. Together with a maximum request and 16 KiB of assignment, grant, evidence and JSON framing, a replay item is at most 977,579 bytes. Cap a poll response, disposition body or control exchange body at 1 MiB and a poll at 32 items. Pack against actual encoded bytes. Oversize new-mode input is rejected before issuance or disclosure. Legacy bare limits remain in force in revision zero. Preserve oversize historical evidence for control reconciliation without truncation or automatic settlement. The complete Oteryn-Admin-Publication header value is at most 2,048 ASCII bytes before decoding. Every signed object omits only its own `signature` when computing signed bytes.

1. **Structural decode.** Decode the bounded, closed ADM v1 outer request and its typed metadata. Keep `params` as an opaque JSON value, including valid JSON values the operation schema would reject. Keep the IDs as bounded strings. Parse JSON and canonicalize for authentication without interpreting `params` or choosing an operation schema.
2. **Authenticate and classify binding collisions.** Verify the signed request and assigned route, then classify both parseable UUIDs and any occupied exact-envelope or role binding. Return an authenticated binding conflict when the binding evidence proves one. A potential same-logical-operation retry whose intent still needs comparison proceeds to semantic validation.
3. **Operation validation.** Only now select the catalogue entry and its closed operation/version-specific request schema and decode `params`. Validate UUIDs, kind/operation consistency, target and current authorization before admission. Compare immutable intent for any proposed logical reuse under the existing locks. [Game request structure][envelope]

## Authenticated dispatch record and poll

The Platform flag `PORTAL_ADMIN_DELIVERY_DISPOSITIONS_ENABLED` is off by default. The Game hello sends the opt-in HTTP header `Oteryn-Admin-Dispatch: oteryn.admin-dispatch.v1`. Platform echoes it only when the feature is available for the authenticated agent and epoch. Persist negotiation with that hello session and require the header on negotiated poll requests and responses. Loss of negotiation pauses the activation lane. Negotiated polls return a JSON array of items with exactly `assignment`, `request` and `history`. The request is the original ADM v1 signed request object. `history` is null for `execute` and the closed replay bundle below for `replay_only`. The session and route state below governs issuance and polling. An agent cannot choose the generation or route by supplying a poll parameter.

### Delivery rows and uniqueness

Platform adds a forward migration for a separate `admin_control_deliveries` table. `logical_request_id` references the original `admin_control_requests.request_id`. The original logical row owns the unique `admin_operation_id` and existing request-ID equality rules, including the explicit query check. The delivery row stores `delivery_id`, the signed envelope's request UUID, the original logical reference, signed bytes and fingerprint, mode, assignment, generation and outcome. A fresh replay-only delivery creates only a delivery row. Its signed `admin_operation_id` must equal the value on the original logical row. A replay-only query would violate the v1 query equality rule and is ineligible for a fresh replay-only delivery. Its existing result can be recovered on its original delivery.

Per environment, make `dispatch_ref` the immutable primary transport key and `delivery_id` unique across deliveries. Index `logical_request_id` without uniqueness so one logical command can have distinct delivery UUIDs. A bare bridge uses the original request UUID as its delivery ID and uniquely binds the logical row and delivered event. That is also how an original negotiated delivery may reuse its own request UUID. A distinct delivery UUID cannot alias a different logical request UUID or operation UUID. Enforce those cross-table checks on both writers under a shared identity reservation fence for absent IDs. Each dispatch has one disposition settlement slot and at most one terminal delivery transition. A replay-only transition settles its delivery record and preserves the original work, receipt and result slot. [Pinned request-store uniqueness][platform-request-store]

### Route owner, generation and negotiation

Use the signed World to select `world/<world_id>`. For negotiated Node-targeted work, Platform resolves the Node's registered World before signing and includes both selectors. Both sides verify their relationship and the agent's Node scope. A World selector selects the route for Character or Account targets in that World. Work with neither World nor Node may use `global` only if its operation is explicitly global in Game policy. The Game controller configures one named global owner per environment. No route falls back to an arbitrary agent or infers ownership from served arrays. A legacy Node-only request can be bridged only with corroborating historical route evidence.

Game control provisions a durable route-to-`(agent_id, epoch)` map on both sides from Game authority. Platform adds a route-owner table as the negotiated authority over its per-agent scope arrays. Arrays constrain scope. Rows establish exclusive ownership. A route move advances its epoch. An agent negotiated for multiple routes takes only routes assigned to its current agent session epoch. Never reduce the high-water epoch, including rollback to revision zero. Game control also configures and persists the environment, admission generation, drain state and activation confirmation in each database before enabling admission. A drain seals the previous generation. A pre-install fallback reopens a fresh generation and retains still-valid original publication fences.

Persist the negotiated version and feature bit, environment, authenticated agent identity, session epoch, active result-key ID, and admission generation for a successful hello. Poll and publish recheck this binding and the current route owner against the persisted assignment for negotiated deliveries. Publication for bridged bare deliveries uses the retained original publication fence described below. A generation, key or epoch change invalidates the old negotiation for new work and requires a new hello. Bare revision-zero publication can use the original still-current publication fence without a negotiated session. [Pinned agent columns][platform-request-store] · [Pinned legacy ownership][platform-owns]

| Assignment field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-dispatch.v1`. |
| `dispatch_ref`, `request_fingerprint` | Dispatch reference and fingerprint as above. |
| `route`, `agent_id`, `owner_epoch`, `admission_generation` | Assigned route, original claimant, its epoch, and the Game admission generation for this dispatch. |
| `mode` | `execute` or `replay_only`. |
| `history_ref` | Null for `execute`. For `replay_only`, the hash of the canonical signed historical-evidence object recorded with the grant. |

Platform creates the record with immutable assignment, exact request bytes, both UUIDs and the exact logical work-record reference, in the transaction that authorizes dispatch. It commits before returning the record over the authenticated Platform mTLS channel. Only the assigned claimant receives it. Game matches the authenticated peer and local claimant, recomputes the fingerprint and verifies the request signer, then checks the Game route owner, epoch and generation under the admission lock. The scope of a multi-route agent, or a target in the request alone, supplies no assignment. Record the assignment with Game's nonce claim. An expired or sealed-generation ingress can resume exact classification and recovery. It cannot gain an execution slot.

Platform retains the dispatch lookup by `dispatch_ref` independently of the UUID indexes. Matching includes fingerprint, both UUIDs, route and the original assignment or explicit recovery grant. For a collision, use the dispatched record for that exact envelope even if Game has a conflicting reservation. Platform cannot generate or store a delivery with malformed IDs. Game can classify a parseable UUID in a malformed envelope locally, but the synthetic 702 and 703 decode fixtures have no Platform dispatch and cannot be submitted. Unknown and foreign references get the same response. A conflict resolves the response slot for that exact dispatch and has no authority to move the ordinary result slot or a different work record. Unbound diagnostics stay suppressed in this version.

## Disposition frame, outcome schemas and publishing proof

The mTLS endpoint is `POST /internal/v1/admin-control/delivery-dispositions`. Its JSON body is the **immutable outcome frame**, sent as canonical bytes. Game assigns `disposition_id` from the same UUID registry that holds logical operation and delivery IDs, including for a historical replay. Platform's dispatch references remain transport record keys. Each frame has exactly these members:

| Field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-delivery-disposition.v1`. |
| `disposition_id` | Game-reserved UUID. |
| `dispatch_ref`, `request_fingerprint` | Exact Platform dispatch reference and fingerprint. |
| `request_id`, `admin_operation_id` | Exact incoming canonical UUIDs for Platform submissions. Only the synthetic Game decode frames carry invalid ID text. |
| `route` | Dispatch route. |
| `kind` | `binding_conflict` or `historical_replay`. Selects the closed payload below. |
| `recorded_at` | Time at which Game durably recorded the outcome. |
| `payload` | The object selected by `kind`. |

- **`binding_conflict`** payload has just `code`, the literal `ADM_IDEMPOTENCY_CONFLICT`. The existing owner's envelope, receipt and actor are never included.
- **`historical_replay`** payload has exactly `evidence` and `receipt_base64url`. The latter is the unpadded base64url encoding of the original retained canonical UTF-8 receipt bytes. Where storage retained a JSON value, use its JCS bytes and verify the preserved signature when present. Verify the receipt hash and schema against the evidence. An agent result uses [result.schema.json](result.schema.json) and the stored operation schema. A node receipt uses the `completed.receipt` shape from [node-admin.reply.schema.json](node-admin.reply.schema.json), including the operation-specific result. It has no original independent signature. The Game evidence signature authenticates that node receipt and its provenance.

The **historical evidence** is a closed object signed by the dedicated Game control-evidence key. It has `contract` (literal `oteryn.admin-legacy-receipt-evidence.v1`), `issuer` (one of `platform/test`, `platform/pre-production`, `platform/staging`), `route`, `original_request_id` (UUID), `admin_operation_id` (UUID), `original_request_fingerprint` (hash), `intent_digest` (GPO command digest), `original_agent_id`, `original_owner_epoch`, `receipt_kind` (`agent_result` or `node_receipt`), `receipt_sha256` (hash), `attested_at` (time), `signer_key_id` and `signature`. On replay, attestation, bridge and settlement, decode each embedded receipt as canonical UTF-8 JCS and validate its closed receipt-kind schema. Match the receipt's own request and operation IDs to the original issuance and its ledger ID, completion and terminal outcome to the authenticated record for that issuance. Bind the original agent and epoch to the delivery record. For a signed agent result, also match its embedded `agent_id` and verify its signature with the original result key. A node receipt carries the Game ledger ID and gets its agent binding from the authenticated delivery evidence. These revision-one checks use the pinned receiver's canonical encoding, delivered-epoch lookup, typed result fields and operation checks, and Game's completed node receipt shape. [Platform canonical.rs:6–15,60–65](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/canonical.rs#L6-L65) · [Platform http.rs:501–522](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L501-L522) · [Platform store.rs:1129–1136](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1129-L1136) · [Platform store.rs:1594–1604](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1594-L1604) · [Platform result_schema.rs:185–222](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/result_schema.rs#L185-L222) · [Platform result_schema.rs:284–294](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/result_schema.rs#L284-L294) · [Game node_admin.rs:86–102][node-receipt] Resolve the original result key at completion by the assigned epoch, including within the history window below. Revoked or unverifiable evidence needs control reconciliation. A node result's evidence must identify an authenticated Game executor receipt. Journal-only terminal outcomes qualify only with provenance, exact authenticated binding and the original verified terminal result. A weak legacy digest or absence of a receipt does not qualify. [GPO evidence authority][gpo] · [Game command digest][intent] · [Node receipt][node-receipt]

### Key registry

Platform configures a registry in `PORTAL_ADMIN_CONTROL_KEY_REGISTRY_JSON`; Game control configures the corresponding public registry and a dedicated signing seed path in its control service. Keep the existing per-agent result seed in the Game agent's configuration. Register environment, key ID, purpose, Ed25519 public key, validity interval, retirement and revocation; associate result keys with agent ID and assigned epochs. IDs are immutable and unique per environment. Use explicit values such as `control-staging-1` and `result-staging-agent-a-1`; `fixture-control` denotes the synthetic control key. The control-evidence key is distinct from all per-agent result keys and is never usable for request signing or ordinary results.

Resolve `signer_key_id` in signed evidence and control statements by environment, ID and the required control-evidence purpose. The existing proof and bare result envelope have no key ID field. For bare results use the authenticated agent binding's key ID. For negotiated publication use the authenticated session's key ID. For successor recovery and historical agent results use the key ID assigned to the authenticated publisher or original delivery epoch, respectively. Resolve each selector against the same registry and refuse null, missing, off-registry or ambiguous IDs. Bindings store selectors only. The registry supplies ownership, key bytes, validity and revocation. Verify historical result signatures at original completion. An epoch names one result key. Rotation installs a distinct key and advances the publisher epoch before new issuance. Keep retired keys verify-only on the half-open 30-day window starting at retirement. Evidence or results signed within the original validity interval remain verifiable during that window, subject to their own time and authorization checks. Revocation immediately blocks all further use of the key for trust decisions, including historical verification. Retain existing acceptance and provenance for audit. A missing, ambiguous, expired-history or revoked binding requires control reconciliation. [Pinned single-key configuration][platform-keys]

Check the control-evidence key at `attested_at` for retained evidence and at the accepting transaction's recorded `db_now` for a control exchange. A later publication uses its own clock to validate the publisher's result key. The exchange clock is fixture metadata outside the signed wire statement. Apply the same half-open validity rule as the pinned result verifier (`portal-rs/crates/admin/src/control/signer.rs:198–207,356–371`).

**Publishing proof.** The required `Oteryn-Admin-Publication` header is unpadded base64url of a canonical signed object with exactly the following members:

| Field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-publication.v1`. |
| `purpose` | `disposition` for this route or `result` for ordinary results. |
| `dispatch_ref`, `request_fingerprint`, `route` | Must match the exact dispatch and, on this route, the body. |
| `body_sha256` | Hash of the complete JCS body, including any body signature. |
| `publisher_agent_id`, `publishing_epoch` | Authenticated posting principal and current route epoch. |
| `signature` | Signature of the proof with its `signature` member omitted, using the publisher's current trusted Game result key. |

### Ordinary results and revision-zero fallback

Apply the [HTTP validation stages](#http-errors-and-retry) to both `/results` paths.

For negotiated `/results`, require the same header with `purpose=result`, leaving the signed ADM result body unchanged. Validate both signatures, the authenticated principal, proof epoch, exact dispatch, fingerprint and result IDs/operation semantics. Tie the dispatch to the original eligible work record before updating it. Authorization comes from the explicit proof and the recorded current assignment for a negotiated delivery, or from the explicit proof and the original publication fence for a bridged bare delivery as specified below. The historical request-UUID-plus-agent epoch lookup is insufficient for this mode. A result from a successor for an original retired epoch uses historical disposition recovery. A negotiated receipt conflict returns HTTP 422. In unnegotiated revision-zero fallback, `/results` uses the bare signed body, the authenticated agent's current result key and the epoch of that agent's original delivery. It ignores `Oteryn-Admin-Publication` and accepts an eligible original claimant without a negotiated hello or admission generation. The pinned steps are `portal-rs/crates/admin/src/control/http.rs:500–512,520–539` and `portal-rs/crates/admin/src/control/store.rs:1594–1604`. The pinned bare receiver qualifies and records legal results directly on the original work row, including a qualified rejection from Delivered. A different payload that would advance terminal work returns `409 ADM_PRECONDITION_FAILED`. A qualified exact recorded retry returns the v1 `{"status":"recorded"}`. The amendment checks attested receipt agreement before negotiated settlement and reconciles pinned bare outcomes against the mapping afterward. [Pinned transition rules][platform-result-transition] · [Pinned recorded retry][platform-result-retry] · [Pinned acknowledgement][bare-accepted] · [Pinned error mapping][platform-errors] [Pinned results][old-results] · [Game result profile][game-wire]

## Replay authorization, exactly-once acceptance and successor recovery

**Fresh replay-only.** Platform authenticates a currently scoped operator, verifies disclosure rights and uses verified completed evidence uploaded by the Game control publisher. Validate the evidence against the original retained Platform issuance and immutable intent, including both original IDs, issuer, route, fingerprint and recomputed command digest. Validate the receipt and record its hash. Authorize a new signed envelope with a fresh delivery UUID and nonce, the same logical UUID and immutable intent, and a durable `replay_only` assignment pinned to the evidence hash. Game verifies the grant and receipt again and reserves just the new delivery under the existing operation. The resulting dispatch can only disclose the bound outcome. It has no executor path. This proposed read-only authorization is distinct from a fresh executable delivery, which still requires prior durable no-effect and normal authority. Historical account-ban outcomes can be disclosed by this path. New account-ban apply/lift use Platform's enforcement authority. [Current fresh-delivery rule][gpo] · [Account-ban ownership][account-owner]

### Replay-only bundle and disclosure grant

Platform commits the exact canonical signed historical evidence and original canonical receipt bytes with the new dispatch and its disclosure grant, before serving any of them. The closed `history` object contains exactly `grant`, `evidence` and `receipt_base64url`. The latter two use the historical payload encodings above. Recompute `assignment.history_ref` from the complete JCS evidence, including its signature, and verify the decoded receipt against `evidence.receipt_sha256`. Validate the result with the original operation's schema and verify both the new assignment and the original receipt provenance before staging anything.

The closed `grant` contains these required fields. It is Platform-owned state delivered over the authenticated, negotiated mTLS channel. The embedded historical evidence retains its separate Game signature.

| Grant field | Binding |
| --- | --- |
| `dispatch_ref`, `request_fingerprint`, `history_ref` | Exact assignment and history hashes. The dispatch reference keys one disclosure grant. |
| `principal_admin_id`, `principal_session_ref` | Opaque, nonempty Platform operator and session identifiers, each at most 128 UTF-8 bytes. Derive them from the authenticated disclosure request. These identify the current reader, independently of the original actor preserved in the receipt and command intent. |
| `issued_at`, `expires_at` | Platform database times. `expires_at = min(issued_at + 300 s, replay request expires_at, authenticated session expires_at)`. The grant is valid on the half-open interval `[issued_at, expires_at)`. |

The dispatch stores the authorized route, owner epoch, current disclosure scope and original subject references with the grant. Game verifies and persists the exact bundle with its authenticated ingress and nonce. Ordinary negotiated polling can redeliver the exact assignment until acceptance or grant invalidation. The exact lookup below also covers accepted work. After a crash before Game's commit, Platform returns the same replay-only item to the authorized claimant. After commit, Game reloads the exact bytes from durable ingress. A retry cannot rebuild history from the hash, sign a new evidence object, extend expiry or change the principal.

For revalidation and exact resume, a negotiated `/channel` call can send `Oteryn-Admin-Replay-Dispatch: <dispatch_ref>` with `wait_seconds=0` and `limit=1`. Exact lookup returns the original recorded item, or an empty array when ineligible. It claims no new work and retains the original assignment, bundle, disclosure principal, session and expiry. The assigned claimant can look up an unsettled replay under the live grant. The same grant also permits these recovery lookups:

| Exact replay lookup state | Current publisher | Required lookup authorization | Result with original live disclosure grant |
| --- | --- | --- | --- |
| `accepted` | `assigned_claimant` | `assignment` | `same_bundle_for_ack` |
| `ingress_committed_unstaged` | `successor` | `ingress_continuation` | `same_bundle_for_staging` |
| `staged_or_accepted` | `successor` | `frame_recovery` | `same_bundle_for_retry` |

An accepted replay remains eligible for exact lookup throughout the original live grant. Platform need not know whether the acknowledgement arrived. Game can revalidate and resend the identical frame, and Platform returns the stored ack without another terminal transition.

For a rollover before staging, Game control reads the committed ingress and its evidence under the current route-owner and dispatch fence. Platform verifies that evidence against the exact dispatch reference, route, request fingerprint, history hash and original claimant/epoch, and checks the current owner and live disclosure grant. Platform records **ingress continuation** for the authenticated successor and its current epoch under the owner and dispatch locks. This authorizes exact lookup and staging from the original ingress even when there is no disposition ID or frame hash yet. The unchanged assignment in the response is historical provenance. Current authority comes from the verified continuation for that owner and epoch. Game continues the already committed ingress without a second nonce claim. Under its route and dispatch fence, Game reuses a frame if one exists, or stages one immutable disposition. Before POST, the successor obtains the separate frame-bound recovery grant below. Continuation alone grants no publication, ordinary redelivery, or execution. It expires or is revoked with the original disclosure grant or loss of the successor's ownership.

Before returning that bundle, and again in the acceptance transaction, Platform verifies the grant is unexpired and unrevoked, the session still belongs to that principal, and current role, route and receipt-target disclosure checks still allow access. Cancellation, role/scope loss, logout or session revocation permanently invalidates the grant. Serialize those authorization changes with acceptance. For writers of session or RBAC state used by ADM, acquire ownership then exclusive ingress before any principal/session or grant row mutation. If a writer also needs request and dispatch rows, take them in the acceptance order before grant rows. Acceptors take shared ownership/ingress and read current rights and session after locking the dispatch. Persist revocation before acknowledging the change. No authorization writer may take a principal or grant row and then wait for ownership or ingress. Restoring rights cannot reactivate a revoked grant. Game revalidates before staging and each publication attempt, including from its local cache. Missing or unavailable verification holds the frame. Platform closes the race between revalidation and the POST by rechecking at acceptance and before exposing the result to the operator. An accepted outcome remains evidence after expiry or revocation. Further disclosure requires current authorization. Any new authorization after expiry or revocation requires an explicit new replay-only dispatch and grant.

### Bridge bare-mode completions to a dispatch record

Before enabling activation, Platform and Game control reconcile retained bare-mode deliveries. The pinned store commits the request row, original claiming agent and delivered audit event with its owner epoch, but these deliveries have no `dispatch_ref`. The Game control publisher reads the immutable source evidence with `lookup_bare_issuance` below. Reconstruct the exact signed envelope from the retained canonical request plus stored signature. For a phase-2 command, require the original `admin.control.phase2.signed` audit for that request and a wire version qualified by the pinned operation-result schema. Retain the issuance audit reference with the mapping. [Pinned signing audit][platform-phase2-audit] · [Pinned results qualification][platform-phase2-results] Game matches it to independently retained canonical request/terminal receipt evidence, verifies the original claimant and the corroborated epoch, derives the route from the signed selectors and historical binding, and attests the original outcome. If Game did not journal an epoch, the unique Platform delivered audit event may supply it. A current route owner or a UUID match alone supplies neither legacy epoch nor legacy route. [Pinned bare delivery writes][bare-delivered] · [Pinned bare poll reconstruction][old-poll] · [Pinned epoch lookup][old-epoch]

In one Platform transaction, take the same ownership, ingress and original request locks as the bare result handler, revalidate exactly one original work row and delivered audit event, then insert or reuse a legacy mapping. Give the mapping unique keys on the original work row and its delivered audit event per environment. The mapping fixes a single `dispatch_ref`, both original IDs, full signed-envelope fingerprint, route, original agent and epoch, and the attested receipt reference. Retain those source references. This is a recovery-only record for an already-issued delivery. It has no fabricated admission generation and is never served as executable or polled again. Repeating reconciliation with the same evidence returns the same reference. Missing, ambiguous or inconsistent matches stay unresolved and yield no recovery grant. Reconcile again under the same locks if later evidence establishes a unique match.

Apply the receipt comparison below to any already accepted ordinary result under the same locks. Record a matching result as already settled and link it to the mapping. Later historical acceptance returns only the recovery acknowledgement without a second terminal transition. A different accepted terminal outcome leaves the delivery unresolved for control reconciliation. A Platform timeout without a verified terminal result leaves recovery available. A committed mapping starts **prepared**. It fences first bare acceptance only after Platform durably confirms the committed Game revision-one install for this environment and cutover generation through the authenticated Game control path. Record that confirmation under the ownership and ingress fences used by acceptance. A drain, an install request, or an uncertain install result cannot switch the fence. If installation fails and Game confirms revision zero, reopen the bare result path with the mapping intact. The valid original claimant can still submit under the original publication fence. Reconcile the recorded result against the mapping under the locks above. A matching recorded result settles the mapping, and a different accepted terminal outcome stays unresolved for control reconciliation. [Pinned bare result write][bare-accepted] A new legacy admission generation does not invalidate that publication binding. A retired claimant remains fenced and a qualified successor can use historical recovery.

**Negotiated publication for a bridged bare delivery.** A current original claimant can negotiate publication before install confirmation, including while executable admission is closed. Game control makes the committed bridge binding available to that claimant for publication of its retained result. Platform uses that mapping's retained original publication fence in place of a negotiated assignment. Under the ownership, ingress, original request and dispatch locks, require a live hello for the authenticated agent in the same environment, with the current session epoch, trusted result key and current configured admission generation. The generation check applies to the hello. The mapped delivery has no admission generation. Require the current scoped route owner, the hello and the mapping's original claimant and epoch to agree. Verify both signatures with the negotiated result key and bind the `purpose=result` proof to the exact mapped dispatch, signed-request fingerprint, route, publisher, epoch and complete signed result body. Check the original work row, delivered event, both original IDs and any required issuance audit, then apply ordinary result qualification and the receipt and settlement rules below. First ordinary acceptance requires a prepared, unsettled mapping. An exact retry of an already recorded ordinary result follows the stored-ack rule below. This publication authority only covers the original result slot and grants no poll, admission or execution rights.

Read World scope from the authenticated hello for dispatch visibility and route validation. An absent or empty World scope cannot authorize a World dispatch.

**Receipt match for mapped settlement.** Under the same ownership, ingress and original request locks, load the exact verified receipt named by the mapping and check its attested receipt hash. After normal sender, request and schema validation, compare a negotiated terminal POST with that receipt before advancing the work. When reconciling a pinned bare result, compare its recorded body with the receipt before linking it to the mapping. Apply the progress, refusal and stream rules below. Use both original IDs, the immutable request and operation/version, and the authenticated original claimant, route and epoch. The POST cannot supply replacement evidence. [Pinned result acceptance][bare-accepted] · [Pinned operation receipt checks][bare-result-schema]

- For an agent result, require equality of the complete JCS signed envelope to the attested receipt. This binds the outcome, error, result and preview payloads, ledger and completion fields, and original signature.
- For a node receipt, project its original successful outcome using the Game result conversion for the bound operation/version and request. Require the projected status and error, both IDs, ledger ID, completion time, any bound effective revision and preview, and the SHA-256 of the JCS result payload to agree. For example, a live World-state result uses the receipt's operation ID as its effective revision and the receipt's typed result payload. A preview uses its exact receipt preview and a null result. Ordinary schema validation still applies to wrapper fields the receipt does not bind. [Game node result conversion][node-response]

At the **Store** stage in the [HTTP table](#http-errors-and-retry), before receipt comparison, require any non-null `game_ledger_id` to be nonblank after trimming Unicode whitespace, contain no Unicode control characters, and occupy at most 256 UTF-8 bytes. Limit the complete typed result envelope, including its signature, to 1,048,576 bytes after compact JSON serialization. Apply the separate **Ingress body limit** row to the received bytes, including JSON whitespace. [Pinned result bounds][platform-result-bounds] · [Pinned bounded string predicate][platform-bounded]

The pinned Platform result schema's `ErrorCode` enum for 706 is `ADM_UNKNOWN_OPERATION`, `ADM_SIGNER_UNTRUSTED`, `ADM_BAD_SIGNATURE`, `ADM_EXPIRED`, `ADM_REPLAY`, `ADM_INVALID_PARAMS`, `ADM_FORBIDDEN`, `ADM_RISK_CLASS_MISMATCH`, `ADM_CONTROL_MISSING`, `ADM_PREVIEW_STALE`, `ADM_IDEMPOTENCY_CONFLICT`, `ADM_TARGET_NOT_FOUND`, `ADM_PRECONDITION_FAILED`, `ADM_TARGET_UNAVAILABLE`, `ADM_BUSY`, `ADM_AGENT_SUPERSEDED`, `ADM_LIMIT_EXCEEDED`, `ADM_INTERNAL`. Reject other codes at the **Params** stage in the [HTTP table](#http-errors-and-retry) before receipt comparison. [Pinned result error enum][platform-result-error-enum]

Use the same original work row for negotiated and historical acceptance. A matching negotiated POST settles the work and links the mapping atomically. A conflicting negotiated POST returns `422 ADM_IDEMPOTENCY_CONFLICT` with `retryable:false` and zero terminal transitions. An authorized historical disposition can still settle the prepared mapping. An ordinary result already accepted can recover its existing ack under the original fence when the complete signed POST payload equals the recorded payload, including all wrapper fields and the signature. A different qualified payload after terminal settlement returns `ADM_PRECONDITION_FAILED` with `retryable:false` (422 negotiated, 409 at the pin). If a historical disposition settled first, preserve that terminal result. The table applies to the amendment’s mapped settlement. At the pin, a qualified first terminal POST can record from Delivered before any mapping reconciliation. [Pinned recorded payload comparison][platform-result-retry] · [Pinned transition rules][platform-result-transition] · [Pinned error mapping][platform-errors]

| Bare mapping fence | Original work settlement | Attested receipt agreement | Recorded body equality | Valid original bare POST decision | Terminal transitions |
| --- | --- | --- | --- | --- | --- |
| `prepared` | `unsettled` | `matches` | `not_recorded` | `settle_and_link` | 1 |
| `prepared` | `unsettled` | `mismatch` | `not_recorded` | `receipt_conflict` | 0 |
| `prepared` | `matching_bare_terminal` | `matches` | `matches` | `stored_ack` | 0 |
| `prepared` | `matching_bare_terminal` | `any` | `differs` | `fenced` | 0 |
| `confirmed` | `unsettled` | `any` | `not_recorded` | `fenced` | 0 |
| `confirmed` | `matching_bare_terminal` | `matches` | `matches` | `stored_ack` | 0 |
| `confirmed` | `matching_bare_terminal` | `any` | `differs` | `fenced` | 0 |

A successful install confirmation and a racing first bare POST are ordered by those fences. A bare result accepted first remains the terminal result. After confirmation, an unsettled mapped delivery uses historical recovery. [Pinned result acceptance][bare-accepted]

### Prepared mappings, progress and streams

A prepared mapping represents a verified completed outcome. Preserve progress already stored. For a newly submitted or duplicate `accepted` or `in_progress` frame while mapped, hold the authoritative state and return `ADM_PRECONDITION_FAILED` with `retryable:false` (422 negotiated, 409 v1 fallback). For an invalid result in the audited phase-2 refusal path, retain the pinned `refuse_invalid_result` behavior under the same locks. Commit only the `console.command.result_refused` audit and return the **Params** response in the [HTTP table](#http-errors-and-retry). A Delivered request with an empty result list stays Delivered with an empty result list until a valid result arrives or it expires. The mapping is unchanged and the refusal produces zero terminal transitions. [Pinned refusal and audit][platform-refuse-audit] · [Pinned regression][platform-refuse-test]

The existing `/stream` request remains epoch-bound. Keep authenticated, byte-identical duplicates of previously recorded chunks eligible for the original stored acknowledgement. Reject novel chunks for a prepared or confirmed mapping with v1 `409 ADM_PRECONDITION_FAILED` (`retryable:false`). Changed bytes at an existing index use v1 `409 ADM_IDEMPOTENCY_CONFLICT` (`retryable:false`). Check original claimant/epoch and exact chunk bytes under the same ownership, ingress, original-request and dispatch locks before any chunk insert. Stored chunks never advance settlement. A historical receipt that needs chunks is eligible only with complete corroborated original chunks and the associated disclosure grant. The delivery-mode resolver checks the mapping even for a body served by a legacy sender. [Pinned invalid-result branch][platform-invalid] · [Pinned stream writes][platform-stream]

Game control receives the verified mapping from `bridge_bare_delivery` and persists the reference with the original Game binding before allocating a disposition ID. The successor uses the original dispatch reference, fingerprint and IDs and the ordinary successor proof and grant below. If the old executor committed and its result POST was lost, the authorized historical disposition can resolve that original delivery exactly once while retaining the original receipt.

### Successor and acceptance

**Successor.** For publication after rollover, the authenticated current owner reads the staged immutable disposition from Game under the route, dispatch and evidence fence. A replay-only successor with committed but unstaged ingress first uses the ingress continuation lookup above, then stages the immutable frame. Platform control verifies the Game-signed statement submitted by `recover_disposition` using the dedicated control-evidence registry. Its closed members are `contract` (literal `oteryn.admin-disposition-recovery.v1`), `dispatch_ref`, `request_fingerprint`, `route`, `disposition_id`, `body_sha256`, `attested_at`, `signer_key_id` and `signature`. The Game control reader signs only an existing immutable disposition after commit. Platform checks the dispatch, current disclosure and freshness of the Game control proof, and creates an expiring grant for that exact frame hash and the current publisher/epoch under the same dispatch/owner locks used by acceptance. For replay-only work this publisher grant cannot extend or replace the original principal's disclosure grant. For bridged bare-mode recovery, require an operator authorization from the Platform workflow below before granting the exact frame to the successor. The original request deadline bars execution and does not determine the recovery grant's expiry. For a newly submitted timed control statement, sample Platform database `clock_timestamp()` once inside the fenced transaction and require `db_now - 300s <= attested_at <= db_now + 30s`, inclusive. A future stamp never moves a grant start or expiry forward. Receipt completion remains the original evidence time. Rechecking an accepted immutable frame does not recreate its control statement. A grant expires at the earlier of 300 seconds from grant issuance or the end of the publisher's authorized ownership and disclosure. For bare recovery the grant is also capped by the operator authorization's expiry, and loses authority on session or RBAC revocation. A successor submission requires a current grant, including when retrieving an existing ack. Accepted records outlive the grant. For a bridged bare-mode receipt without a staged disposition, Game first commits the verified historical outcome for the existing dispatch. Platform verifies the historical evidence and receipt before granting recovery. Preserve the dispatch assignment and its original epoch.

#### Platform operator authorization for bare recovery

When disposition support is enabled, a staff operator submits the CSRF-protected Platform action `POST /console/commands/{request_id}/authorize-recovery` for the exact mapped `dispatch_ref`, with password and TOTP. Resolve the admin and session from the authenticated staff session. Under the account lock, require the pinned console step-up (password and TOTP) afresh for this action and record it with `record_sudo_confirmation`. Require both factors for bare recovery, active staff, current target access and the operation's catalogue capability. Resolve the original request and its unique bridged dispatch server-side. A successful action creates exactly one row and commits one `console.command.recovery_authorized` audit identifying the operator, original request, dispatch and authorization. Return HTTP 204 to the operator only after commit. [Pinned staff action and step-up][platform-sudo]

Platform's forward migration adds `admin_control_recovery_authorizations` with UUID primary key `id`, `admin_id`, `request_id` referencing the original request, `dispatch_digest`, catalogue `capability`, `created_at`, `expires_at`, nullable `consumed_at` and `session_id` referencing the authenticated staff session. The original request ID is also the mapped delivery ID. The unique mapping for that request supplies the exact dispatch reference. Compute the digest as unpadded base64url SHA-256 of the JCS array `["oteryn.admin-bare-recovery-target.v1", operation, operation_version, params, world_id]` from the retained signed request, including the full arguments. Use Platform database time and `expires_at = min(created_at + 300 s, session expiry)`; a new row has `consumed_at = NULL`. Under the same dispatch lock, reject a second live unconsumed authorization for that exact target. No authorization ID, operator session credential or bearer token goes to Game. Game uses the original signed dispatch and the existing evidence exchange.

On the authenticated control request, Platform ingress resolves the sole live candidate by the signed dispatch reference and the exact mapped request and digest. It passes that row's `authorization_id` to the Platform-local `recover_disposition` handler. This lookup conveys no authority. The handler opens its own transaction, takes the fences below, and selects that exact row `FOR UPDATE`. Under those locks, require the referenced row to remain the sole live match. Revalidate the mapping, request ID, digest and catalogue capability against the recorded dispatch and verified Game evidence. Require an unexpired, unconsumed row for a still-active admin with current RBAC and target rights, and an unexpired, unrevoked session belonging to that admin. Sample `clock_timestamp()` after taking the locks. Refuse absent, ambiguous, stale or mismatched authorization with HTTP 403 `ADM_FORBIDDEN` for a visible dispatch. Set `consumed_at` and record the frame-bound recovery grant in the same transaction, or roll back both. A consumed authorization cannot run the handler again. If the control ack was lost, the authorized publisher may submit the same disposition using the committed grant. Acceptance and disclosure recheck the originating admin's current rights and session. If the committed grant expires or its publisher loses ownership, a fresh operator authorization is required to grant recovery of the same frame.

**Accept.** In one transaction take `ownership_lock` → `ingress_lock` → `lock_request` on the original logical request → dispatch row. Where applicable, then take the operator account lock → `admin_control_recovery_authorizations` row → grant and outcome rows. Authorization creation and consumption follow that order. Session/RBAC writers acquire ownership and exclusive ingress before the account lock and follow the same row order when they touch dispatch or recovery rows. A nonlocking lookup may discover the original request; revalidate it under these locks. Recompute `request_fingerprint` from the exact stored signed bytes and compare the proof and frame against it. Recheck `publishing_epoch` against the current route owner, publisher authorization and immutable assignment or successor grant inside the transaction. Then compare or insert `admin_control_dispositions` keyed by `disposition_id`. Retain the canonical frame bytes and accepted publication proof. Compare any existing frame byte-for-byte. A unique terminal disposition slot per dispatch and a compare-and-set on the referenced delivery outcome serialize races with ordinary results. [Pinned lock prefix][platform-locks]

- A conflict settles the dispatched envelope's independent rejection slot. It leaves any ordinary result slot untouched.
- A historical replay resolves the authorized current delivery exactly once by reference to verified history. If an ordinary result already settled the original dispatch before recovery, equal historical outcome evidence only records recovery acknowledgement. Apply the same receipt comparison from the bare-mode bridge to that accepted result. A different terminal outcome is refused.
- If the original disposition POST committed and its ack was lost, authorize the successor for the same frame and return the stored acknowledgement. If the old POST never committed, the successor can insert the **same ID and same bytes** with a current publication proof. If the old publisher is still racing, the route and dispatch locks order its acceptance before takeover or fence it after. A controller may supersede an expired recovery grant only for the same dispatch, disposition ID and frame hash. Never generate a replacement disposition ID or rewrite the frame to update the publishing epoch.

For an eligible disposition POST, the settlement decision is:

| Disposition settlement | Decision | Terminal transitions |
| --- | --- | --- |
| `unsettled` | `settle` | 1 |
| `exact_frame_accepted` | `stored_ack` | 0 |
| `matching_bare_terminal` | `record_recovery_ack` | 0 |

Return the closed ack `{"status":"recorded","disposition_id":"…","dispatch_ref":"…","body_sha256":"…"}` after commit. It is stable across authorized exact retries. Game checks it against the submitted proof and deletes only that attempt's queue row by exact handle, frame hash, publisher and epoch. If ownership moved during HTTP, the old ack cannot delete the successor's row. Platform rejects a stale publisher's new POST. The authorized successor can recover the ack.

## Agent-initiated control evidence exchange

All cross-repository control calls below are `POST /internal/v1/admin-control/delivery-evidence`, initiated by the Game control publisher towards Platform. Platform needs no outbound client. The publisher reads the local Game authority, ingress and receipt stores under their existing locks before sending. Authenticate the dedicated Game control mTLS identity by environment and SAN/SPKI at Platform ingress. Ordinary agent identities use the poll and publication routes. Control statements are signed with the dedicated control-evidence key. Platform validates role, route, issued evidence and original assignment, using the same ownership and ingress fences as acceptance. Request and success response are closed objects. Request `kind` selects one of these exact member sets. [Machine-readable control exchanges][control-fixtures]

| `kind` | Additional request members | Success response |
| --- | --- | --- |
| `lookup_bare_issuance` | `original_request_id` (UUID) | `request` (full signed ADM request), `delivered_event_id` (UUID), `original_agent_id`, `original_owner_epoch`. Require a unique delivered event for that work and an authorized original route. |
| `attest_receipt` | `evidence` (signed historical evidence), `receipt_base64url` | `{"status":"recorded"}`. Validate original delivery, intent, signer and receipt. Persist the exact signed evidence and bytes keyed by evidence hash for a later authorized replay-only grant. |
| `bridge_bare_delivery` | `delivered_event_id` (UUID), `evidence`, `receipt_base64url` | `dispatch_ref`, `request_fingerprint`, `route`, `original_agent_id`, `original_owner_epoch`. Corroborate the event and receipt before the idempotent mapping transaction. |
| `continue_ingress` | `ingress` (signed continuation statement) | `{"status":"recorded"}`. Record lookup/staging eligibility for the authenticated current successor, under the original live disclosure grant. |
| `recover_disposition` | `recovery` (existing signed recovery statement), `publisher_agent_id`, `publishing_epoch` | `{"status":"recorded"}`. Bind the current authorized publisher and epoch to the exact staged body. For a bare mapping, Platform supplies the resolved `authorization_id` to the local handler and consumes it atomically. |
| `confirm_install` | `install` (signed installation statement) | `{"status":"recorded"}`. Verify the exact configured cutover generation and committed revision-one state before switching the bare acceptance fence. |

The closed continuation statement members are `contract` (literal `oteryn.admin-ingress-continuation.v1`), `dispatch_ref`, `request_fingerprint`, `history_ref`, `route`, `original_agent_id`, `original_owner_epoch`, `publisher_agent_id`, `publishing_epoch`, `admission_generation`, `attested_at`, `signer_key_id` and `signature`. The closed installation statement members are `contract` (literal `oteryn.admin-install-confirmation.v1`), `environment`, `authority_revision` (literal integer 1), `admission_generation`, `attested_at`, `signer_key_id` and `signature`. Match environment to the authenticated control identity. For new uploads of evidence or new grants apply the same database clock freshness rule. A successful repeated request with the same authorized evidence preserves the originally committed record and cannot extend a grant. Bare `recover_disposition` is single-use under the referenced operator authorization. Its Game control request has the same closed members shown above. The Platform-local handler call adds the UUID `authorization_id`, and never accepts that member from Game.

## Retention bounds

Retain full dispositions, accepted proof, acknowledgement material and mapping evidence for 30 days from recording. Retain full disclosure and publisher grants at most 24 hours after expiry or revocation. Retain the recovery authorization row at most 24 hours after expiry or revocation; the creation audit and settlement evidence keep their own retention. Keep a compact immutable settlement or unresolved tombstone (IDs, hashes, event link and grant revocation or expiry) while the original work row is retained. After payload retention expires, require control reconciliation for an unresolved delivery and prevent automatic repeat settlement. Never recycle a dispatch reference or delivery identity. Replay is limited by the original grant or an independently authorized recovery grant, the key verification window and the payload retention window. Retention cleanup is neither disclosure authority nor proof of no effect.

## HTTP errors and retry

Use a dedicated typed error mapper for `/delivery-dispositions`, `/delivery-evidence` and the negotiated checks on `/results`. The negotiated mapper sends compact canonical UTF-8 JSON. Rows with a code use the Platform JSON shape `{"error":{"code":"<code>","retryable":<boolean>}}`. The new endpoints emit this JSON for flag-off even if the existing master dispatcher would return a bodyless 404. Keep the existing mapper for unnegotiated v1. A correctly signed bare `/results` POST for an unknown request or a request claimed by another agent finds no matching delivered audit for the posting agent. The pinned epoch lookup returns `Unavailable`, so both cases return the same `409 ADM_AGENT_SUPERSEDED` with `retryable:false`. [Pinned results][old-results] · [Pinned epoch lookup][old-epoch] · [Pinned v1 mapper][platform-errors] Verify dispatch visibility before attributing an error to any particular dispatch. Resolve the submitted reference among all assignments and bridge mappings for the authenticated publisher and epoch, including the publisher's own global assignments and World assignments within current World scope. An explicit recovery grant can establish visibility for its bound successor under the recovery rules above. Unknown, foreign and out-of-scope references have identical status, bytes and disclosure behavior. Only positive evidence of a newer epoch or changed current owner on a dispatch already bound to that authenticated claimant or recovery principal can cause a negotiated 409. Unavailability, lack of ownership evidence and wrong scope do not imply supersession. [Pinned v1 mapper][platform-errors] · [Pinned flag-off][platform-flag] · [Pinned session check][platform-session] · [Game HTTP mapping][http]

For authenticated `/hello` and `/results`, the pinned guard checks JSON transport headers first, then declared length and collected length. The cap is 1 MiB. It then parses a UTF-8 object with unique members, and the handler deserializes its closed type. Invalid transport, JSON or typed members yield `400 ADM_INVALID_PARAMS`. On bare `/results`, the typed agent ID is compared with the authenticated agent. The receiver selects a current trusted key before decoding the signature. The verified result then goes through delivery epoch lookup, ownership, target scope and the phase-2 audit or qualified-read check. The receiver rechecks the signing window against the database clock before qualifying and recording the receipt. A qualified invalid live success can follow the pre-recording refusal branch. Normal live phase-2 recording checks store bounds before validating the operation receipt. An exact stored reply retains its acknowledgement across request expiry after requalification. The store evaluates expiry and eligible late completion for a new transition (`portal-rs/crates/admin/src/control/store.rs:1138–1188,1553–1584`). On `/hello`, the typed agent, epoch and scope precede clock, advertised operations and catalogue digest, followed by the ownership checks and registration. Revision one adds the publication-header cap and outer decoding between the ingress cap and body decoding. After typed decoding, revision one authenticates the current negotiated session, its epoch and its trusted key. It then verifies the signatures and body hash and binds the proof to that authenticated publisher and epoch. Only then does it resolve dispatch visibility using the negotiated World scope and applicable recovery grants. It returns the visibility 404 for a hidden reference and checks a visible reference for conflicts before dispatch validation and receipt comparison. After dispatch validation it qualifies the signed parameters and applies the negotiated store checks before comparing the receipt. The session and scoped visibility rules extend the pinned claimant and key checks before signature verification and delivery lookup at `portal-rs/crates/admin/src/control/http.rs:501–511,520–530` and `portal-rs/crates/admin/src/control/signer.rs:200–207,356–371`. See `portal-rs/crates/internal-api/src/guard.rs:253–285,324–359`, `portal-rs/crates/admin/src/control/canonical.rs:60–67,104–118`, `portal-rs/crates/admin/src/control/http.rs:290–318,340–424,496–574`, `portal-rs/crates/admin/src/control/commands.rs:1828–1841` and `portal-rs/crates/admin/src/control/store.rs:324–389,1062–1079,1138–1165`.

The result-key registration supplies the key bytes, registered agent and validity window. Bare result verification checks that record against the authenticated binding before signature verification and rechecks the same window at transaction time. Negotiated and historical verification also require the assigned epoch. Only an explicit boolean `false` for that record's `revoked` field represents a key available for the window check. The pinned receiver selects the binding from the verified agent and checks the key and window on that binding at `portal-rs/crates/admin/src/control/http.rs:82–96,218–223,275–286,501–511` and `portal-rs/crates/admin/src/control/signer.rs:198–207`.

| HTTP | Code | `retryable` | Stage | Condition and sender behavior |
| --- | --- | --- | --- | --- |
| 413 | — | — | Ingress guard | Raw internal guard response to a declared or collected body over cap. Empty body. `portal-rs/crates/internal-api/src/guard.rs:234–239,275–285,324–345`. |
| 413 | `ADM_LIMIT_EXCEEDED` | false | Ingress body limit | Routed request body over cap. Revision one uses the same response when the complete publication header exceeds 2,048 ASCII bytes before outer decoding or a decoded receipt exceeds its own cap. Hold for repair. `portal-rs/crates/admin/src/control/http.rs:139–141,244–252,295–296`. |
| 400 | `ADM_INVALID_PARAMS` | false | Outer header decode | The negotiated `/results` and `/delivery-dispositions` handlers require `Oteryn-Admin-Publication`. An absent, null or invalidly encoded value fails before body decoding. Hold for repair. The pin registers only bare `/results`, which proceeds straight to the typed body. See `portal-rs/crates/admin/src/control/http.rs:244–268,496–504`. |
| 403 | `ADM_BAD_SIGNATURE` | false | Signature | Invalid signature encoding, including a noncanonical inner signature, or failed signature or negotiated body-hash verification. Hold for investigation. `portal-rs/crates/admin/src/control/http.rs:505–511` and `portal-rs/crates/admin/src/control/signer.rs:348–371`. |
| 400 | `ADM_INVALID_PARAMS` | false | Params | Invalid transport media type, malformed or duplicate-member JSON, or missing or mistyped required body members fail before signature verification. Invalid qualified parameters fail at the route's qualification step. Hold for repair. `portal-rs/crates/internal-api/src/guard.rs:253–262,348–359`, `portal-rs/crates/admin/src/control/canonical.rs:60–67`, `portal-rs/crates/admin/src/control/http.rs:290–294,310–339,379–396,500–511,541–555` and `portal-rs/crates/admin/src/control/signer.rs:156–181`. |
| 400 | `ADM_INVALID_PARAMS` | false | Store | Invalid store input, including a compact signed result envelope over 1 MiB or an invalid ledger ID. Hold for repair. `portal-rs/crates/admin/src/control/store.rs:324–354,1062–1079,1093–1099` and `portal-rs/crates/admin/src/control/http.rs:155`. |
| 200 | — | — | — | Recorded or authorized exact duplicate. Use the applicable closed ack. Missing or invalid ack retains the exact outbox row. `portal-rs/crates/admin/src/control/http.rs:556–574` and `portal-rs/crates/admin/src/control/store.rs:1138–1165`. |
| 400 | `ADM_UNKNOWN_OPERATION` | false | Operation | Unqualified operation or version. Bare `/results` requires a phase-2 signing audit for the request or a qualified, non-dry-run read of an advertised operation version. `/hello` skips phase-2 operations outside the local allowlist and rejects unrecognized advertisements outside that branch. Hold for repair. `portal-rs/crates/admin/src/control/http.rs:142–144,340–361,393,531–534`, `portal-rs/crates/admin/src/control/store.rs:1607–1612`, `portal-rs/crates/admin/src/control/result_schema.rs:126–139` and `portal-rs/crates/admin/src/control/catalog.rs:264–270,387–393`. |
| 403 | `ADM_SIGNER_UNTRUSTED` | false | Signer trust | Bare `/results` refuses an absent, weak or inactive result key before decoding the signature. The window includes `not_before` and excludes `not_after`. Revocation removes the key from the current binding. Expiry at the transaction clock also fails, after bare operation qualification. Revision one checks the current publisher key before signature verification and dispatch visibility. A revoked or expired key takes this response even for a visible sibling or an unknown dispatch reference. Hold for trust recovery. `portal-rs/crates/admin/src/control/http.rs:90–96,136–138,505–511,531–539,757–783` and `portal-rs/crates/admin/src/control/signer.rs:200–207,356–371`. |
| 403 | `ADM_FORBIDDEN` | false | — | Unauthorized transport or authenticated claimant mismatch. In revision one, a signing-key epoch that differs from the current negotiated session epoch takes this response before dispatch visibility. A proof whose publisher or epoch differs from the authenticated publisher binding also takes this response before visibility. This code also covers invalid bare-recovery authorization or an absent, expired or revoked grant for a dispatch already visible to the authenticated principal. A publisher with neither assignment nor recovery visibility receives the dispatch visibility response below. Hold for authorization recovery. The negotiated publisher check extends the bare authenticated-agent check at `portal-rs/crates/admin/src/control/http.rs:279–291,380–391,501–504`. The pin registers no disposition-proof handler at `portal-rs/crates/admin/src/control/http.rs:225–268`. |
| 404 | `ADM_CONTROL_MISSING` | false | — | Negotiated flag-off response. Hold until capability is negotiated. The pinned dispatcher sends an empty 404 at `portal-rs/crates/admin/src/control/http.rs:263–278`. |
| 404 | `ADM_TARGET_NOT_FOUND` | false | Dispatch visibility | Unknown, foreign or out-of-scope reference in negotiated `/results` or `/delivery-dispositions`. With no recovery grant, agent-b/11 gets the same response for `705` and `999`. A publisher with empty World scope gets the same response for World dispatch `706` and `999`. Apply visibility only after authenticating the current negotiated publisher and key. A missing negotiated World scope makes every reference invisible. An explicit empty scope still permits the authenticated publisher's own global assignments. Use only the negotiated scope for visibility. Compare the submitted dispatch binding with the expected one after this stage. Hold for dispatch reconciliation. The pin registers only bare `/results` at `portal-rs/crates/admin/src/control/http.rs:244–268`. Its mapper handles `NotFound` at `portal-rs/crates/admin/src/control/http.rs:158` and the bare delivery lookup uses `Unavailable` at `portal-rs/crates/admin/src/control/store.rs:1594–1604`. |
| 409 | `ADM_AGENT_SUPERSEDED` | false | Delivery ownership | On bare `/results`, the request and claimant must have exactly one matching delivered audit and still satisfy ownership and target scope. Missing or ambiguous delivery evidence, including unknown and foreign requests, maps to this response. In revision one this response requires a confirmed stale publisher session or superseded route owner for a dispatch already bound to that authenticated claimant or recovery principal. A mismatch between the key and current session epoch is the publisher binding refusal above. Close the bare delivery on this response. Stop the superseded session on a confirmed negotiated supersession. The pinned `Unavailable` mapping and ownership checks are at `portal-rs/crates/admin/src/control/http.rs:156,520–530,583–593` and `portal-rs/crates/admin/src/control/store.rs:1594–1604`. |
| 422 | `ADM_IDEMPOTENCY_CONFLICT` | false | — | In revision one, changed bytes for an existing ID, a dispatch reference, route or fingerprint mismatch for a visible dispatch, a competing terminal outcome, or a receipt mismatch. After the current-session, key, authenticated proof and dispatch visibility checks above, a `705` frame with a proof for the publisher's visible `704` and a `706` result with a proof for the publisher's visible global `701` both take this conflict path. Hold for reconciliation and keep the session. The pinned legacy `Conflict` mapping is 409 at `portal-rs/crates/admin/src/control/http.rs:157`. The pinned router has no disposition-proof endpoint at `portal-rs/crates/admin/src/control/http.rs:225–268`. |
| 422 | `ADM_PRECONDITION_FAILED` | false | — | Illegal transition or mapped progress under the negotiated rules. Hold for reconciliation and keep the session. The pinned legacy `IllegalTransition` mapping is 409 at `portal-rs/crates/admin/src/control/http.rs:159–160` and the transition check is at `portal-rs/crates/admin/src/control/store.rs:1179–1188`. |
| 503 | `ADM_TARGET_UNAVAILABLE` | true | — | In revision one, unavailable authority evidence or a transient storage or audit failure. Back off and retry exact bytes. The pinned storage and audit mapper uses retryable `ADM_INTERNAL` at `portal-rs/crates/admin/src/control/http.rs:146–149,163–172`. |
| 500 | `ADM_INTERNAL` | false | — | Negotiated internal invariant failure. Hold for investigation. The pinned mapper uses a different status and retry policy for its storage and audit errors at `portal-rs/crates/admin/src/control/http.rs:146–149,163–172`. |

A recorded conflict disposition is HTTP 200 with an acknowledgement and the conflict code in its signed outcome. An HTTP 422 is rejection of the submission. A publication proof has no independent expiry field or nonce. Verify the current publisher epoch, key and applicable grant on every use. Replace the proof only with a proof for the same frame and an authorized current publisher. Timeout or connection loss retains the frame and follows transient retry behavior. [Exact HTTP vectors][http-fixtures]

On Game `4c1055a96aabec530a26cee35af37b8890cace56`, the bare 409 maps to `AdmAgentSuperseded` and a journal publication takes the close-delivery branch for that request. This is a contract hazard for unknown or foreign requests because the response establishes no newer owner and can close an unresolved delivery. The Game design parent has the same behavior. [Game transport][game-bare-conflict] · [Game journal][game-bare-journal] · [Design parent transport][game-current-http] · [Design parent journal][game-retry]

## Platform questions

**(a) Is 422 on Game's current `/results` non-stopping?** Yes. On Game design parent `716890d0`, `HttpsTransport::post` maps non-success statuses other than 409 to `AdmTargetUnavailable` at `crates/admin/agent/src/channel.rs:77–83`. The publisher leaves this error pending for journal retry until expiry at `channel.rs:644–655`. For legacy 409 the transport inspects `error.code` at `channel.rs:95–104`. Only `ADM_AGENT_SUPERSEDED` closes that delivery, while hello, channel and heartbeat determine agent-session ownership. A v1 409 receipt conflict therefore also stays pending. [Game current transport][game-current-http] · [Game result retry][game-retry]

**(b) What is immutable intent for fresh replay-only?** Keep the original logical operation UUID and issuer/route separately bound. Compare the reviewed GPO-0 `effect_command_digest` (`crates/admin/contracts/src/effect.rs:5–33` at `b0dc1d21`) over operation and version, actor admin ID and permission, reason, risk, target, typed params, preview/execution and expected preview digest. `issued_at`, `expires_at` and `actor.step_up_at` are signed delivery authorization fields outside that digest, along with request UUID, nonce, approvals, other actor session fields and signer. The pinned claim gate checks the current issuance window and phase-2 eligibility; the signer uses a fresh DB time, a 60-second lifetime, the fresh request UUID as nonce, current step-up within five minutes for R3+, and fresh approval timestamps where applicable. The replay-only delivery row uses equivalent current checks plus the original bound intent and disclosure grant. Never copy stale step-up into a fresh request. Obtain current authorization for the bound actor or use original-delivery control recovery where eligible. Game's verifier preserves its lifetime limits and step-up checks. Neither refreshed credentials nor a replay-only grant authorizes execution. [Game command digest][intent] · [Game verifier freshness][game-freshness] · [Game step-up][game-step-up] · [Pinned claim gate][platform-claim] · [Pinned signing and freshness][platform-signing] · [Pinned step-up and approvals][platform-freshness]

## Conformance vectors and acceptance cases

The immutable vector inputs come from Game commit `b0dc1d21ab2adcbeca413c89e8349f996c3922c1`. Platform pins the machine-readable fixtures by the Game commit accepting the contract and runs them independently. The 702 and 703 fixture frames and their synthetic signatures are Game-only decode/crypto vectors. Platform never signs, stores or accepts them. See the [wire fixtures][wire-fixtures] and the byte-identical [node reply schema fixture][node-fixture]. All additional signing material is synthetic and restricted to tests. Negotiated owner epochs and generations are capped at 2^53−1, including the Platform check helper and its boundary tests. [Pinned helper][platform-check] [Original policy request][policy-fixture] · [Original World-state request][world-fixture] · [Original node receipt][receipt-fixture]

### Reproducible fixture derivation

Use 32-byte Ed25519 seeds filled with hex `11` (Platform), `22` (agent-a), `33` (agent-b) and `44` (Game control evidence). Use `platform-admin-signer-1` for the Platform seed and `fixture-control` for Game control evidence. The pinned Platform `AdminKey::new` requires the prefix `platform-admin-signer-` followed by one or more ASCII digits and a nonempty validity interval. Fixture UUID suffixes below replace the last 12 hex digits of `019a5620-0000-7000-8000-000000000000`. For collision fixtures `701` through `703`, repeat the specified nonce byte 16 times and encode it as unpadded base64url. The original node receipt for `704` uses `completed_at = 2026-11-05T12:00:00.000000Z`. All evidence and recovery `attested_at` values and disposition `recorded_at` values are `2026-11-05T12:00:10Z`, except the stated changed-bytes case. For all overrides, discard the old signature and sign with the indicated fixture key. [Pinned key constructor][platform-admin-key]

- Derive the three collision requests from the pinned policy request. Set the fixture Platform signer ID and nonce `51`, `52`, or `53`. Keep both original IDs for `51`. Set only `request_id` to `bad-request` for `52`, or only `admin_operation_id` to `bad-operation` for `53`. Dispatch refs are `701`, `702`, `703` with disposition suffixes `61`, `62`, `63`, all on `global`. The `701` request and poll copy are synthetic receiver-only inputs. Seed the receivers with the conflicting `policy_original` binding and the exact `701` dispatch assignment to exercise collision, publication and recovery. The pinned query issuer allocates one UUID for both IDs and derives the nonce from that UUID. The synthetic inputs retain the legacy fixture actor and identity hash placeholders and deliberately change the nonce under the same IDs. The `702` and `703` requests intentionally fail ADM ID semantics and exercise only Game-side decoding and collision classification. [Pinned query issuer](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/console/stored.rs#L423-L473)
- Derive the original World-state issuance from the pinned World fixture's `request`. The Platform and Game catalogues place `world.state.set` in phase 2. The Platform issuer stamps wire version 1, which Game accepts. Set the actor UUID suffix to `24`, the World UUID suffix to `11`, and `params.expected_revision` to UUID suffix `20`. Hash `192.0.2.1/32` and 32 bytes of hex `24` with SHA-256 for the actor's existing hex-encoded `ip_hash` and `session_ref`. Give the live command one approval with UUID suffix `26`, a distinct approver UUID suffix `27` and approval time `2026-11-05T11:59:55Z`. Set `params.preview_digest` to the digest of the legacy World preview array `[world_id, expected_revision, "maintenance", []]`. The original request and operation UUID are both suffix `21`, matching the pinned console issuer's normal live World-state path. Use the raw request UUID bytes for its nonce and sign with the fixture Platform signer. The fixture's `historical_signing_audit` records the issuer's `admin.control.phase2.signed` write for the original request, with the actor UUID, request UUID as target, and null before and after values. The replay-only envelope changes the request UUID to suffix `31` and uses its UUID bytes as the nonce before signing again. Use the node clock's six fractional digits for completion and preserve the pinned receipt's ledger and typed result, with the operation UUID updated to suffix `21` to match the issuance. Use dispatch `704` and disposition suffix `64`. [Pinned Game phase][game-world-phase] · [Pinned Game wire versions][game-world-version] · [Pinned Platform phase and wire version][platform-world-version] · [Pinned Platform issuer][platform-world-issuer] · [Pinned UUID actor][platform-uuid-actor] · [Pinned legacy preview digest][game-world-preview]
- Derive dispatch `705` from the pinned `ops.alerts.ack` fixture's `request`. Use the issuer's live wire version 1 with both original IDs set to UUID suffix `33`. Set the World, Node and `params.alert_id` UUID suffixes to `11`, `12` and `35`. Node `12` is registered in World `11` and served by agent-a. Set the actor UUID suffix to `24`, roles to `["game_operator"]` and `step_up_at` to `2026-11-05T11:59:50Z`. As in `704`, use the hex SHA-256 hashes of `192.0.2.1/32` and 32 bytes of hex `24` for `ip_hash` and `session_ref`. Issue the original at `2026-11-05T11:59:59Z` and expire it at `2026-11-05T12:00:59Z`. The original audit is the issuer's `admin.control.phase2.signed` entry with the original actor and request IDs. The replay-only request uses request UUID suffix `32`, issue time `2026-11-05T12:00:00Z` and expiry `2026-11-05T12:01:00Z`. Derive each nonce from its raw request UUID bytes and sign both requests with the fixture Platform key. The existing `ban_original` and `ban_replay` table keys identify this alert-acknowledgement case. [Pinned alert request](https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/admin-control/v1/vectors/phase-2/ops.alerts.ack-valid.json) · [Pinned command target validation](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/commands.rs#L1560-L1594) · [Pinned command dispatch][platform-world-issuer] · [Pinned actor evidence](https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/commands.rs#L1688-L1717) · [Pinned signing and freshness][platform-signing] · [Pinned signing audit][platform-phase2-audit]
- For `705`, the scoped alert lookup finds no matching row on the original legacy execution path. Derive the original signed agent refusal from the pinned policy result shape. Use both original IDs, agent/build `agent-a`/`fixture`, ledger UUID suffix `34`, status `rejected`, null result and error `{"code":"ADM_TARGET_NOT_FOUND","message":"AdmTargetNotFound","retryable":false}`. Keep the agent clock's whole-second `completed_at` at `2026-11-05T12:00:00Z` and sign with agent-a. Use disposition suffix `65` and route `world/019a5620-0000-7000-8000-000000000011` throughout. The assignment and publication proof use agent-a at epoch `10`. The disclosure grant uses principal UUID suffix `25` and the hex SHA-256 hash of 32 bytes of hex `25` as its session reference. [Pinned alert lookup](https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/agent/src/store.rs#L550-L594) · [Pinned agent clock and refusal](https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/agent/src/channel.rs#L156-L239) · [Policy result][policy-result-fixture]
- Both historical evidence objects use issuer `platform/staging`, original claimant `agent-a` at epoch `10`, and `fixture-control`. Historical grants pin the hash of this signed evidence, not a hash of the replay result.

| Fixture | Request fingerprint | Canonical frame SHA-256 |
| --- | --- | --- |
| `policy_original` | `6IW9JxJnsrtz9Cc9ACmPp5zklyguuMXBWXcnvhlnOUs` | — |
| `collision` | `_YA2BrI2aZREMUSDL1dHKHNLZBKkyxgVh9vLuuVm874` | `mEhgF4jxXnp_5UQT-zxLCxAah3gaTX_pG-cBsF_agS8` |
| `bad_request` | `0njYt9JM9f3X5A4YHqXuQ0ZtG681TY3vYhfLO2FaN54` | `L-jv7iAK7mFOc-M5a_G5c6-fdAVeqLpGFjtNPJKBt7Y` |
| `bad_operation` | `B_50-lYWdUYXUwDmdD6mhrsiGyjrVYqctEjYxxLWE9w` | `z17ZxA6lKUuuWuTM_kjGwxlDYiDwKdrJggPRqBzmz9M` |
| `world_original` | `VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng` | — |
| `world_replay` | `1RuPwkR8K-mW545nY3jQxZzU--ZEQAxTDClwrLR9xHU` | `6b0Mv7nwXFuru1cjgtX_51vngnej11I8bdaTo7y846M` |
| `ban_original` | `aYRtm2bBmPPMGBpeC2olkp0jBBsxgIdRR-Jfuhl9rrU` | — |
| `ban_replay` | `PSf3gdj7T2VOrlZQuGHdYJS_SmlqZwomIIajB6Nklsk` | `nCdqY8kF_gVqdcIT6Xyo4gSvNn8axb21yGKWpNgwmGE` |

| Historical fixture | Immutable intent | Original receipt SHA-256 | Signed evidence SHA-256 |
| --- | --- | --- | --- |
| `world_replay` | `bPFBrq_imZuuUwWpTwTDvLphESvI34rp0Ner3z_l7i4` | `dMMLqxaB8xjdo2GdPvPN96HQHvHqNWY_VsOq7f_N0JA` | `PrftODDek0Fa0hYL08apjqNSFeB0MWj8FnnsYAIvn6s` |
| `ban_replay` | `lOC0LWPCX0FVHftpQl1rPzXjAi5mtBxpRHh4P7gR-lY` | `l3tUOClRPZsxSCkCMPBtCXX9XgDsypw-PS8yJ8dpMTo` | `tUEuaghFiKaQsaG8fDWmF8moIOkaFBcUoRAx-g5oxck` |

Fixture public keys in seed order:

- `0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc`
- `oJql9HpnWYAv-VX43C0qFKXJnSO-l_hkEn_5ODRVpPA`
- `F8t5-ytBIPKx7GXkGY1uCLKOgT_rAeSkAIObheGAgM4`
- `11l5O7wTooGagnx2rbb7qKSa7gB_SfLQmS2ZuCWtLEg`

Canonical collision body. It stays byte-identical through rollover.

```json
{"admin_operation_id":"019a5620-0000-7000-8000-000000000001","contract":"oteryn.admin-delivery-disposition.v1","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","kind":"binding_conflict","payload":{"code":"ADM_IDEMPOTENCY_CONFLICT"},"recorded_at":"2026-11-05T12:00:10Z","request_fingerprint":"_YA2BrI2aZREMUSDL1dHKHNLZBKkyxgVh9vLuuVm874","request_id":"019a5620-0000-7000-8000-000000000001","route":"global"}
```

Canonical publication proofs before header base64url encoding, for the original publisher and the authorized successor.

```json
{"body_sha256":"mEhgF4jxXnp_5UQT-zxLCxAah3gaTX_pG-cBsF_agS8","contract":"oteryn.admin-publication.v1","dispatch_ref":"701","publisher_agent_id":"agent-a","publishing_epoch":10,"purpose":"disposition","request_fingerprint":"_YA2BrI2aZREMUSDL1dHKHNLZBKkyxgVh9vLuuVm874","route":"global","signature":"HxKA0SIbWHfuA6ab-3Qzj_Qbr0c3Um6N8NmxdzGDF_0QZ7-EILS6ufPk-0ODIEzjvOm8HI0yB9lWW_qnGGzaAA"}
```

```json
{"body_sha256":"mEhgF4jxXnp_5UQT-zxLCxAah3gaTX_pG-cBsF_agS8","contract":"oteryn.admin-publication.v1","dispatch_ref":"701","publisher_agent_id":"agent-b","publishing_epoch":11,"purpose":"disposition","request_fingerprint":"_YA2BrI2aZREMUSDL1dHKHNLZBKkyxgVh9vLuuVm874","route":"global","signature":"DvoCxBqz_wFqR2i8V1fVLkGGebIhys3WQm-phaGJKPymNek9JKFwIAdaLVcPvGpc7-MCL5nyuNUqaG0KUkf3Dg"}
```

Canonical successor grant evidence and the stable ack for either successful publisher.

```json
{"attested_at":"2026-11-05T12:00:10Z","body_sha256":"mEhgF4jxXnp_5UQT-zxLCxAah3gaTX_pG-cBsF_agS8","contract":"oteryn.admin-disposition-recovery.v1","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","request_fingerprint":"_YA2BrI2aZREMUSDL1dHKHNLZBKkyxgVh9vLuuVm874","route":"global","signature":"kmboLnw1xnkGUYbFW62NMJICNmAIRqvOprI_ImOgprmFwnDOpSczI090n9m5Ji8FojWvoSD-o06Zddx-8In6Bw","signer_key_id":"fixture-control"}
```

```json
{"body_sha256":"mEhgF4jxXnp_5UQT-zxLCxAah3gaTX_pG-cBsF_agS8","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","status":"recorded"}
```

Canonical historical replay body for dispatch `704`. Its envelope fingerprint is for the **fresh** replay-only delivery.

```json
{"admin_operation_id":"019a5620-0000-7000-8000-000000000021","contract":"oteryn.admin-delivery-disposition.v1","dispatch_ref":"704","disposition_id":"019a5620-0000-7000-8000-000000000064","kind":"historical_replay","payload":{"evidence":{"admin_operation_id":"019a5620-0000-7000-8000-000000000021","attested_at":"2026-11-05T12:00:10Z","contract":"oteryn.admin-legacy-receipt-evidence.v1","intent_digest":"bPFBrq_imZuuUwWpTwTDvLphESvI34rp0Ner3z_l7i4","issuer":"platform/staging","original_agent_id":"agent-a","original_owner_epoch":10,"original_request_fingerprint":"VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng","original_request_id":"019a5620-0000-7000-8000-000000000021","receipt_kind":"node_receipt","receipt_sha256":"dMMLqxaB8xjdo2GdPvPN96HQHvHqNWY_VsOq7f_N0JA","route":"world/019a5620-0000-7000-8000-000000000011","signature":"s8ZVFEPCPZfDuF8uYRG53vzVtDfIFjsf5eb7PbrYOcvIxwr5pEpD9uIDPgLraECEICu85Ghz-_VhTMII5Dz_Ag","signer_key_id":"fixture-control"},"receipt_base64url":"eyJjb21wbGV0ZWRfYXQiOiIyMDI2LTExLTA1VDEyOjAwOjAwLjAwMDAwMFoiLCJsZWRnZXJfaWQiOiIwMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMjMiLCJvcGVyYXRpb25faWQiOiIwMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMjEiLCJwcmV2aWV3IjpudWxsLCJyZXF1ZXN0X2lkIjoiMDE5YTU2MjAtMDAwMC03MDAwLTgwMDAtMDAwMDAwMDAwMDIxIiwicmVzdWx0Ijp7Im9wZXJhdGlvbiI6IndvcmxkLnN0YXRlLnNldCIsInJlc3VsdCI6eyJwcmV2aW91c19zdGF0ZSI6Im9wZW4iLCJzZXNzaW9uc19raWNrZWQiOjAsInN0YXRlIjoibWFpbnRlbmFuY2UifX19"},"recorded_at":"2026-11-05T12:00:10Z","request_fingerprint":"1RuPwkR8K-mW545nY3jQxZzU--ZEQAxTDClwrLR9xHU","request_id":"019a5620-0000-7000-8000-000000000031","route":"world/019a5620-0000-7000-8000-000000000011"}
```

For the changed-bytes vector, change only the collision frame's `recorded_at` to `2026-11-05T12:00:11Z` and sign a new proof for agent-a at epoch 10. The frame hash is `FGm-hiedJWU515n4cI6RlPadxFaq1XLQD30ASpf1lb4` and the proof signature is `OJ6rLQUbN9_U_2ijAW6L62dA7gMhnoQYTKVaMcOYG_eiJZQsTsgvErOTacsyZhnrGgGibconJKQq5adE2c1dCw`. Once the original is stored, the changed frame returns 422. The valid successor proof above returns the original ack.

For dispatch `704`, the lost-ack retry uses agent-a at epoch 10 with proof signature `5-uDWRopGpl0yHUkiPfQCrDusIzAFSkqoZr0B3Ykuf7Ijeg24e_FhWjm-ZJqTgyPbOJgUroxv8xZfKaSetldAA`. The rollover uses agent-b at epoch 11 with proof signature `N3oTWHpYoCXBbxCvAgetmv9T5kKm0f0mT_reEFS1CPjMRacbozDLugf8q7hSXmL8n-OOXYd9r6hHRBaqlpCRAA`.

For bridged dispatch `706`, the operator authorization binds dispatch digest `3A50g3NzAPEVEWJqewbhxRCv_fbEonoJ5UKeUF3a6sY`. The canonical disposition body SHA-256 is `hHp28lLkIXA3c_kSZYwDCpsQE99DD24WPhSvHsMi-ak`. The control recovery statement signature is `D25Svi8E1wn05_S7kBEh1y-pbxhmbqFYghonF4grUs19vGa9h4MgxHvbhyMenH9imDgU3FYSj1oW7etDK3y6Cw` and the publication proof signature is `52mF5HdyvaMK-nMdko31h4wFJE7tljbL9PT5oQixEVOthxtXQm0qK3bNDELJ5xfTmSIWsZA7Tiaur3UuHlfhBw`. The authorization is created at `12:01:00Z`, expires at `12:06:00Z`, and is consumed in the successful transaction at `12:01:10Z` on the fixture date. [Bare recovery control vector][control-fixtures]

### Recovery sequence vectors

These are contract state vectors. They reuse the existing signed wire fixtures and add no wire members. For the replay traces use the original live disclosure grant throughout. For the fallback trace keep the original claimant and its publication epoch valid and preserve the mapped dispatch. SHA-256 `fHAQ-Y5i9maErILCkaCvegxQn0i7MiwzmayIt7oV__E` is over the JCS of the JSON object below.

```json
{
  "ack_lost_after_accept": {
    "dispatch_ref": "704",
    "disposition_id": "019a5620-0000-7000-8000-000000000064",
    "frame_sha256": "6b0Mv7nwXFuru1cjgtX_51vngnej11I8bdaTo7y846M",
    "terminal_transitions": 1,
    "timeline": [
      "accept_exact_post",
      "lose_ack",
      "revalidate_accepted",
      "retry_exact_post"
    ],
    "ordinary_poll_eligible": false,
    "lookup": {
      "state": "accepted",
      "requester": "assigned_claimant",
      "authorization": "assignment",
      "expected": "same_bundle_for_ack"
    },
    "post_states": [
      "unsettled",
      "exact_frame_accepted"
    ],
    "post_outcomes": [
      "settle",
      "stored_ack"
    ]
  },
  "rollover_between_ingress_and_staging": {
    "dispatch_ref": "704",
    "disposition_id": "019a5620-0000-7000-8000-000000000064",
    "frame_sha256": "6b0Mv7nwXFuru1cjgtX_51vngnej11I8bdaTo7y846M",
    "terminal_transitions": 1,
    "timeline": [
      "commit_ingress",
      "roll_owner",
      "authorize_ingress_lookup",
      "revalidate_unstaged",
      "stage_frame",
      "authorize_frame_post",
      "accept_exact_post"
    ],
    "assigned_epoch": 10,
    "publisher_epoch": 11,
    "disposition_id_at_lookup": null,
    "lookup": {
      "state": "ingress_committed_unstaged",
      "requester": "successor",
      "authorization": "ingress_continuation",
      "expected": "same_bundle_for_staging"
    },
    "post_authorization": "frame_recovery",
    "post_states": [
      "unsettled"
    ],
    "post_outcomes": [
      "settle"
    ],
    "recover_disposition": {
      "db_now": "2026-11-05T12:00:10Z",
      "request": {
        "kind": "recover_disposition",
        "recovery": {
          "contract": "oteryn.admin-disposition-recovery.v1",
          "dispatch_ref": "704",
          "route": "world/019a5620-0000-7000-8000-000000000011",
          "request_fingerprint": "1RuPwkR8K-mW545nY3jQxZzU--ZEQAxTDClwrLR9xHU",
          "disposition_id": "019a5620-0000-7000-8000-000000000064",
          "body_sha256": "6b0Mv7nwXFuru1cjgtX_51vngnej11I8bdaTo7y846M",
          "attested_at": "2026-11-05T12:00:10Z",
          "signer_key_id": "fixture-control",
          "signature": "iLc3BZWKsLTLTCtL5hLYcEkBoMglkhERpWiQYFZ0IjczK78LWPXf6KWRpdGPmTGu8VIIF8sstIi78KenDkRJDQ"
        },
        "publisher_agent_id": "agent-b",
        "publishing_epoch": 11
      },
      "response": {
        "status": "recorded"
      }
    }
  },
  "install_failure_after_mapping_commit_then_fallback_retry_settles": {
    "timeline": [
      "commit_game_completion",
      "lose_bare_post",
      "commit_mapping",
      "fail_install",
      "confirm_revision_zero",
      "reopen_revision_zero",
      "retry_bare_post",
      "retry_bare_post"
    ],
    "dispatch_ref_before_retry": "706",
    "dispatch_ref_after_retry": "706",
    "authority_revision": 0,
    "fence": "prepared",
    "post_states": [
      "unsettled",
      "matching_bare_terminal"
    ],
    "post_outcomes": [
      "settle_and_link",
      "stored_ack"
    ],
    "terminal_transitions": 1,
    "post_body_sha256": "kDJRk7LOFbzJEpltVBf74YcMcOcB7k9g1SfH96xda84",
    "recorded_body": {
      "request_id": "019a5620-0000-7000-8000-000000000021",
      "admin_operation_id": "019a5620-0000-7000-8000-000000000021",
      "status": "succeeded",
      "error": null,
      "result": {
        "previous_state": "open",
        "state": "maintenance",
        "sessions_kicked": 0
      },
      "dry_run_preview": null,
      "game_ledger_id": "019a5620-0000-7000-8000-000000000023",
      "audit_event_ids": [],
      "effective_revision": "019a5620-0000-7000-8000-000000000021",
      "progress": null,
      "completed_at": "2026-11-05T12:00:00.000000Z",
      "agent_id": "agent-a",
      "agent_build": "fixture",
      "signature": "WdqP779G0BYe99C9x0MsVZd-YrAx5pUJve6jTr7ESE5IPB-ZcjakuiEEXCGdJEMGlu2_64YdK9zZcn79m1ohCQ"
    }
  },
  "prepared_bare_post_requires_attested_receipt": {
    "dispatch_ref": "706",
    "original_request_fingerprint": "VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng",
    "original_owner_epoch": 10,
    "attested_history": {
      "dispatch_ref": "704",
      "disposition_id": "019a5620-0000-7000-8000-000000000064",
      "frame_sha256": "6b0Mv7nwXFuru1cjgtX_51vngnej11I8bdaTo7y846M"
    },
    "qualification": {
      "source": "https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/fixtures/admin-control-v1/result.schema.json#L713-L735",
      "error_codes": [
        "ADM_UNKNOWN_OPERATION",
        "ADM_SIGNER_UNTRUSTED",
        "ADM_BAD_SIGNATURE",
        "ADM_EXPIRED",
        "ADM_REPLAY",
        "ADM_INVALID_PARAMS",
        "ADM_FORBIDDEN",
        "ADM_RISK_CLASS_MISMATCH",
        "ADM_CONTROL_MISSING",
        "ADM_PREVIEW_STALE",
        "ADM_IDEMPOTENCY_CONFLICT",
        "ADM_TARGET_NOT_FOUND",
        "ADM_PRECONDITION_FAILED",
        "ADM_TARGET_UNAVAILABLE",
        "ADM_BUSY",
        "ADM_AGENT_SUPERSEDED",
        "ADM_LIMIT_EXCEEDED",
        "ADM_INTERNAL"
      ]
    },
    "attested_result_sha256": "Kwa1jdT1xdIkc8QjArgiatZ7gvnM1WNn9hRLxyBaBA8",
    "post_order": [
      "signed_rejection",
      "wrong_result_digest",
      "matching_success"
    ],
    "negotiated": {
      "method": "POST",
      "path": "/internal/v1/admin-control/results",
      "db_now": "2026-11-05T12:00:20Z",
      "authenticated_agent_id": "agent-a",
      "hello_ref": "policies.json#/negotiation",
      "route_owners_ref": "policies.json#/route_owners",
      "current_admission_generation": 7,
      "install_confirmed": false,
      "issuance_ref": "control.json#/lookup_bare_issuance/response",
      "signing_audit_ref": "wire.json#/704/historical_signing_audit",
      "bridge_ref": "control.json#/bridge_bare_delivery",
      "delivery_admission_generation": null,
      "fence_before": "prepared",
      "settlement_before": "unsettled",
      "work_status_before": "Delivered",
      "results_before": [],
      "expected_publication_authority": "original_publication_fence"
    },
    "posts": {
      "signed_rejection": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000021",
          "status": "rejected",
          "error": {
            "code": "ADM_PRECONDITION_FAILED",
            "message": "Precondition failed",
            "retryable": false
          },
          "result": null,
          "dry_run_preview": null,
          "game_ledger_id": "019a5620-0000-7000-8000-000000000023",
          "audit_event_ids": [],
          "effective_revision": null,
          "progress": null,
          "completed_at": "2026-11-05T12:00:00Z",
          "agent_id": "agent-a",
          "agent_build": "fixture",
          "signature": "Cv8debdPhJZGXZ-SoF-Ttfoespt744dzIU8NM2Y3pwiHXRk2ke6LEzADlzJ-8TwNzgxUEE83agKjN3LGRYZ_Dw"
        },
        "body_sha256": "jYzzoWwiEE0LbBQH-qs2FZaieRelKiIEdomIpNqGEdU",
        "result_sha256": "dCNOmK_nSY-12vHzasLXiswzlGT5UHA7jAGYkvmCuQs",
        "receipt_agreement": "mismatch",
        "decision": "receipt_conflict",
        "response": {
          "status": 422,
          "body": {
            "error": {
              "code": "ADM_IDEMPOTENCY_CONFLICT",
              "retryable": false
            }
          }
        },
        "terminal_transitions": 0,
        "settlement_after": "unsettled",
        "fence_after": "prepared",
        "dispatch_ref_after": "706",
        "v1_response": {
          "status": 200,
          "body": {
            "status": "recorded"
          }
        },
        "publication": {
          "proof": {
            "contract": "oteryn.admin-publication.v1",
            "purpose": "result",
            "dispatch_ref": "706",
            "request_fingerprint": "VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng",
            "route": "world/019a5620-0000-7000-8000-000000000011",
            "body_sha256": "jYzzoWwiEE0LbBQH-qs2FZaieRelKiIEdomIpNqGEdU",
            "publisher_agent_id": "agent-a",
            "publishing_epoch": 10,
            "signature": "yEmZBbZdXRl7VqBgSF_meYVMs2U9UBMbbUY9fEltePSXEfkPJvk3z5a_DYRZMBqUQ7rwOka7ujOf8wRSp_EKAw"
          },
          "header_base64url": "eyJib2R5X3NoYTI1NiI6ImpZenpvV3dpRUUwTGJCUUgtcXMyRlphaWVSZWxLaUlFZG9tSXBOcUdFZFUiLCJjb250cmFjdCI6Im90ZXJ5bi5hZG1pbi1wdWJsaWNhdGlvbi52MSIsImRpc3BhdGNoX3JlZiI6IjcwNiIsInB1Ymxpc2hlcl9hZ2VudF9pZCI6ImFnZW50LWEiLCJwdWJsaXNoaW5nX2Vwb2NoIjoxMCwicHVycG9zZSI6InJlc3VsdCIsInJlcXVlc3RfZmluZ2VycHJpbnQiOiJWbkVlcmpZTWtxOGJ1bXdOcVFoY0R6bFN5YnhJQjhjQ0VqVHVMTjBXV25nIiwicm91dGUiOiJ3b3JsZC8wMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMTEiLCJzaWduYXR1cmUiOiJ5RW1aQmJaZFhSbDdWcUJnU0ZfbWVZVk1zMlU5VUJNYmJVWTlmRWx0ZVBTWEVma1BKdmszejVhX0RZUlpNQnFVUTdyd09rYTd1ak9mOHdSU3BfRUtBdyJ9"
        },
        "receipt_comparison_reached": true
      },
      "wrong_result_digest": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000021",
          "status": "succeeded",
          "error": null,
          "result": {
            "previous_state": "closed",
            "state": "maintenance",
            "sessions_kicked": 0
          },
          "dry_run_preview": null,
          "game_ledger_id": "019a5620-0000-7000-8000-000000000023",
          "audit_event_ids": [],
          "effective_revision": "019a5620-0000-7000-8000-000000000021",
          "progress": null,
          "completed_at": "2026-11-05T12:00:00.000000Z",
          "agent_id": "agent-a",
          "agent_build": "fixture",
          "signature": "Snp9vpZNZLQLaZ8ug6A1fj_Eh-Uc6riVbwp1wsoT9F-ukCBbxZhAHE58IAuyKtSuDZpFw55zsJbCb-rNMxKPBw"
        },
        "body_sha256": "ms-PY7SP6LLbw0sw-8V5gV_dXQNQM8wZ7KhY2boj7oY",
        "result_sha256": "wen4oZivIKu0x9pwyeYW6dDLWR53jbbThfhuCx0DU-o",
        "receipt_agreement": "mismatch",
        "decision": "receipt_conflict",
        "response": {
          "status": 422,
          "body": {
            "error": {
              "code": "ADM_IDEMPOTENCY_CONFLICT",
              "retryable": false
            }
          }
        },
        "terminal_transitions": 0,
        "settlement_after": "unsettled",
        "fence_after": "prepared",
        "dispatch_ref_after": "706",
        "v1_response": {
          "status": 409,
          "body": {
            "error": {
              "code": "ADM_PRECONDITION_FAILED",
              "retryable": false
            }
          }
        },
        "publication": {
          "proof": {
            "contract": "oteryn.admin-publication.v1",
            "purpose": "result",
            "dispatch_ref": "706",
            "request_fingerprint": "VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng",
            "route": "world/019a5620-0000-7000-8000-000000000011",
            "body_sha256": "ms-PY7SP6LLbw0sw-8V5gV_dXQNQM8wZ7KhY2boj7oY",
            "publisher_agent_id": "agent-a",
            "publishing_epoch": 10,
            "signature": "eZNhh_aa7j9sIbEU8PlvowvLsMucKr-mVoEqQvUXtZTTXmEyYjjbTTwdpWF_xjQJHd_QzmQ3ZQQsxQIpivunAw"
          },
          "header_base64url": "eyJib2R5X3NoYTI1NiI6Im1zLVBZN1NQNkxMYncwc3ctOFY1Z1ZfZFhRTlFNOHdaN0toWTJib2o3b1kiLCJjb250cmFjdCI6Im90ZXJ5bi5hZG1pbi1wdWJsaWNhdGlvbi52MSIsImRpc3BhdGNoX3JlZiI6IjcwNiIsInB1Ymxpc2hlcl9hZ2VudF9pZCI6ImFnZW50LWEiLCJwdWJsaXNoaW5nX2Vwb2NoIjoxMCwicHVycG9zZSI6InJlc3VsdCIsInJlcXVlc3RfZmluZ2VycHJpbnQiOiJWbkVlcmpZTWtxOGJ1bXdOcVFoY0R6bFN5YnhJQjhjQ0VqVHVMTjBXV25nIiwicm91dGUiOiJ3b3JsZC8wMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMTEiLCJzaWduYXR1cmUiOiJlWk5oaF9hYTdqOXNJYkVVOFBsdm93dkxzTXVjS3ItbVZvRXFRdlVYdFpUVFhtRXlZampiVFR3ZHBXRl94alFKSGRfUXptUTNaUVFzeFFJcGl2dW5BdyJ9"
        },
        "receipt_comparison_reached": true
      },
      "matching_success": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000021",
          "status": "succeeded",
          "error": null,
          "result": {
            "previous_state": "open",
            "state": "maintenance",
            "sessions_kicked": 0
          },
          "dry_run_preview": null,
          "game_ledger_id": "019a5620-0000-7000-8000-000000000023",
          "audit_event_ids": [],
          "effective_revision": "019a5620-0000-7000-8000-000000000021",
          "progress": null,
          "completed_at": "2026-11-05T12:00:00.000000Z",
          "agent_id": "agent-a",
          "agent_build": "fixture",
          "signature": "WdqP779G0BYe99C9x0MsVZd-YrAx5pUJve6jTr7ESE5IPB-ZcjakuiEEXCGdJEMGlu2_64YdK9zZcn79m1ohCQ"
        },
        "body_sha256": "kDJRk7LOFbzJEpltVBf74YcMcOcB7k9g1SfH96xda84",
        "result_sha256": "Kwa1jdT1xdIkc8QjArgiatZ7gvnM1WNn9hRLxyBaBA8",
        "receipt_agreement": "matches",
        "decision": "settle_and_link",
        "response": {
          "status": 200,
          "body": {
            "status": "recorded"
          }
        },
        "terminal_transitions": 1,
        "settlement_after": "matching_bare_terminal",
        "fence_after": "prepared",
        "dispatch_ref_after": "706",
        "v1_response": {
          "status": 409,
          "body": {
            "error": {
              "code": "ADM_PRECONDITION_FAILED",
              "retryable": false
            }
          }
        },
        "publication": {
          "proof": {
            "contract": "oteryn.admin-publication.v1",
            "purpose": "result",
            "dispatch_ref": "706",
            "request_fingerprint": "VnEerjYMkq8bumwNqQhcDzlSybxIB8cCEjTuLN0WWng",
            "route": "world/019a5620-0000-7000-8000-000000000011",
            "body_sha256": "kDJRk7LOFbzJEpltVBf74YcMcOcB7k9g1SfH96xda84",
            "publisher_agent_id": "agent-a",
            "publishing_epoch": 10,
            "signature": "OMqqhLreBj3GYroNuz1O6ap32HLwqT1j0xUYKIw9IvKDIAOAGDIL-D5Fj9IziCj26dzPn2iVmbOtoHoBMtmCCA"
          },
          "header_base64url": "eyJib2R5X3NoYTI1NiI6ImtESlJrN0xPRmJ6SkVwbHRWQmY3NFljTWNPY0I3azlnMVNmSDk2eGRhODQiLCJjb250cmFjdCI6Im90ZXJ5bi5hZG1pbi1wdWJsaWNhdGlvbi52MSIsImRpc3BhdGNoX3JlZiI6IjcwNiIsInB1Ymxpc2hlcl9hZ2VudF9pZCI6ImFnZW50LWEiLCJwdWJsaXNoaW5nX2Vwb2NoIjoxMCwicHVycG9zZSI6InJlc3VsdCIsInJlcXVlc3RfZmluZ2VycHJpbnQiOiJWbkVlcmpZTWtxOGJ1bXdOcVFoY0R6bFN5YnhJQjhjQ0VqVHVMTjBXV25nIiwicm91dGUiOiJ3b3JsZC8wMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMTEiLCJzaWduYXR1cmUiOiJPTXFxaExyZUJqM0dZcm9OdXoxTzZhcDMySEx3cVQxajB4VVlLSXc5SXZLRElBT0FHRElMLUQ1Rmo5SXppQ2oyNmR6UG4yaVZtYk90b0hvQk10bUNDQSJ9"
        },
        "receipt_comparison_reached": true
      }
    }
  }
}
```

The `prepared_bare_post_requires_attested_receipt` vector uses the original bare World-state issuance whose signed fingerprint and node receipt appear in the replay frame for dispatch `704`. The bare mapping uses dispatch `706`, the original agent-a at epoch 10, the verified success receipt and the same original phase-2 signing audit. The pinned `/results` path qualifies the bare POST using that audit and the stored wire-version-1 request. The success payload echoes the requested `state`. The negotiated matching POST returns HTTP 200 with the recorded acknowledgement after settlement. In fixture order at the pin, the signed rejection records first and both later successes fail the terminal-transition check. A differing success submitted alone also qualifies because the signed request binds `state` and the receipt schema permits its `previous_state`. [Pinned World-state echo][platform-world-result-echo] · [Pinned transition rules][platform-result-transition] · [Pinned acknowledgement][bare-accepted] · [Pinned error mapping][platform-errors] [Pinned phase-2 result gate][platform-phase2-results] · [Pinned result qualification][platform-result-version] The bare recovery exchange uses disposition UUID suffix `66`, the original request fingerprint and the same receipt, the operator authorization UUID suffix `72` and the successor agent-b at epoch 11. The separate operator and original command actor use UUID suffixes `25` and `24` respectively. Apply the named POSTs in order in two independent runs. In the negotiated run, start from an unsettled prepared mapping and use the live hello, route owner and original publication fence in the vector before install confirmation. At the pin, start from the original Delivered work and submit the same signed bodies as bare POSTs without publication headers. The mapping state and transition fields describe the negotiated run. The `v1_response` fields describe the pinned sequence. Construct the matching bare result from the pinned policy result shape, with `agent_id=agent-a`, `agent_build=fixture`, the World-state receipt IDs, completion, ledger ID and typed result, and `effective_revision` equal to the operation ID. The rejection uses the agent clock's whole-second completion timestamp, `status=rejected`, the given error, null result and null effective revision. The wrong-result case keeps the success outcome and changes only `result.previous_state` to `closed`. Sign each body with fixture seed `22`. `body_sha256` hashes the JCS body including its signature. `result_sha256` hashes JCS of the result field. [Policy result shape][policy-result-fixture] · [Original node receipt][receipt-fixture]

The [fixture schema][fixture-schema] covers the new closed objects. Nested ADM requests and results use the existing ADM schemas, and the node fixture uses the exact copied reply schema. The [policy vectors][policy-vectors] pin storage identity, negotiation, owner, key purpose, lock order, nonterminal decisions and clock edges. The replay bundle examples use a control attestation ten seconds ahead of the Platform issue clock, within the defined skew window. The governance suite checks these files and the contract lock.

Platform consumer cases:

- `disposition_platform_issuer_bytes_match` runs the pinned Platform request signer with the fixture key, IDs, inputs and issuance clocks. Compare the stored canonical request and signature and the reconstructed full signed JCS bytes against the fresh, poll and original requests for `704` and `705`, and against the original request returned by the `706` bare lookup. Verify the dependent fingerprints, evidence and publications from those signed bytes.
- `disposition_dispatch_matches_exact_envelope_and_assigned_route` exercises a multi-route agent, same IDs with different fingerprints, either one-valid-ID case, and an authenticated collision with opaque JSON that fails the operation schema.
- `disposition_bare_result_uses_explicit_dispatch_proof` rejects UUID-derived substitution, retired epochs and replay-only work posted as an ordinary result.
- `disposition_replay_only_requires_verified_original_receipt_and_intent` accepts valid history once. Wrong receipt, mismatched intent and an execution attempt from replay-only all fail.
- `disposition_replay_bundle_and_grant_survive_restart` restarts before and after Game ingress commit, re-fetches the exact evidence and receipt bytes, and proves a different principal or session cannot use the grant.
- `disposition_replay_grant_expires_and_revocation_fences_acceptance` uses the signed `705` replay request. Sign the request and bind the grant in the same issuance transaction at `2026-11-05T12:00:00Z`. The request expires 60 seconds later at `12:01:00Z`. Keep the scoped reader session live through `12:10:10Z` so the request expiry also caps the grant. A valid first POST at `12:00:59Z` returns HTTP 200 and settles once. In a separate run from the same unsettled state, the first POST at `12:01:00Z` returns HTTP 403 `ADM_FORBIDDEN` with `retryable:false` and zero terminal transitions. Also race revocation after Game revalidation but before Platform acceptance, and verify that an earlier session expiry caps the grant.
- `disposition_bridges_bare_delivery_after_lost_post_and_rollover` commits the Game outcome in bare mode, loses the POST, lets the original request expire, changes owner and reruns reconciliation. Require one dispatch reference and one terminal historical acceptance. `disposition_bare_recovery_consumes_operator_authorization_once` races two consumers of an authorization from a fresh staff password/TOTP check. Cover missing or wrong authorization, wrong dispatch digest, expiry, revoked session, inactive admin and lost capability. Only one transaction may consume the row and grant the exact frame. The same disposition can recover a lost acknowledgement without a second authorization consumption or settlement.
- `disposition_bridges_bare_delivery_with_already_accepted_result` accepts the ordinary result but loses its ack, then rolls ownership. Require a linked recovery ack and one terminal transition. `disposition_leaves_ambiguous_bare_delivery_unresolved` covers a duplicate delivered event, unknown route and mismatched terminal result.
- `disposition_successor_acceptance_converges_after_lost_post_or_ack` runs both rollover orders, tests delayed original/duplicate submissions and checks one outcome transition and no queue deletion across epochs.
- `ack_lost_after_accept` commits a replay, loses its ack and revalidates through exact lookup while ordinary redelivery is closed. The exact POST retry returns the recorded ack and the terminal transition count remains one.
- `rollover_between_ingress_and_staging` commits ingress, rolls the owner before any disposition ID exists, and uses the original live grant and ingress continuation to stage. The staged frame gets a separate publisher recovery grant and settles once.
- `install_failure_after_mapping_commit_then_fallback_retry_settles` commits a prepared mapping for a lost bare POST, fails installation before revision-one commit, reopens revision zero, and accepts the original retry once. Reconciliation links the recorded result to the same mapping, and a second exact POST retrieves its ack. [Pinned recorded retry][platform-result-retry]
- `prepared_bare_post_requires_attested_receipt` runs the full receiver path for each of the three signed POSTs. In the negotiated run, verify the hello, original publication fence, both signatures, exact dispatch and original audited issuance, then require that each POST reaches receipt comparison. In the negotiated run, the signed rejection and differing success each return `422 ADM_IDEMPOTENCY_CONFLICT` with zero writes and zero transitions. The matching success records once and links the mapping atomically. In a separate negotiated run, follow either refusal with a qualified historical submission and require one terminal transition. At the pin the rejection records with HTTP 200 and closes the Game delivery on acknowledgement. Replaying the remaining fixture bodies on the now-Rejected work returns `409 ADM_PRECONDITION_FAILED` twice with `retryable:false` and preserves the recorded rejection. [Pinned transition rules][platform-result-transition] · [Pinned acknowledgement][bare-accepted] · [Pinned error mapping][platform-errors] · [Game journal][game-bare-journal]
- `prepared_mapping_nonterminal_paths_preserve_settlement` checks progress, invalid-result refusal, exact chunk retries and novel/changed chunks against the prepared mapping without a terminal transition. Require the invalid-result refusal audit to commit while the request remains Delivered, the result list remains empty and the mapping stays prepared and unsettled.
- `disposition_http_errors_match_status_and_retry_contract` pins flag-off, unknown dispatch, untrusted signer, bad signature, changed bytes, wrong proof purpose and true supersession. Assert that changed bytes do not stop the agent and that the route defaults off.

[game-wire]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md#L11-L36
[platform-wire]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md#L1-L42
[old-poll]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L463-L488
[old-results]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L496-L528
[old-epoch]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1594-L1604
[canonical]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/lib.rs#L25-L77
[gpo]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/admin-control/v1/gpo-0.md#L99-L120
[intent]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/effect.rs#L3-L33
[node-receipt]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/node_admin.rs#L86-L101
[account-owner]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/admin-control/offline/world-emergency.md#L35-L38
[http]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/agent/src/channel.rs#L68-L104
[policy-fixture]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/fixtures/adm-gpo-0-v1/request.json
[world-fixture]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/admin-control/v1/vectors/phase-2/world.state.set-valid.json
[receipt-fixture]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/fixtures/adm-gpo-0-mutations/effect-ledger-committed.json
[ban-fixture]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/admin-control/v1/vectors/phase-2/sanction.ban.account-valid.json
[policy-result-fixture]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/docs/contracts/fixtures/adm-gpo-0-v1/succeeded.json
[envelope]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/envelope.rs#L54-L76
[bare-delivered]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1028-L1059
[bare-accepted]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L515-L574
[bare-result-schema]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/result_schema.rs#L143-L212
[node-response]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/agent/src/channel.rs#L486-L503
[platform-request-store]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/migrations/20261105231401_adm-p1a_request_store.sql#L2-L45
[platform-owns]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L583-L593
[platform-keys]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L789-L810
[platform-invalid]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L541-L555
[platform-stream]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L632-L653
[platform-results-limit]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L244-L252
[platform-guard-length]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/internal-api/src/guard.rs#L275-L285
[platform-guard-body]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/internal-api/src/guard.rs#L324-L345
[platform-guard-empty]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/internal-api/src/guard.rs#L234-L239
[platform-limit-dispatch]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L286-L299
[platform-limit-code]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L139-L141
[platform-bare-verify]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L496-L512
[platform-result-signature]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/signer.rs#L348-L371
[platform-invalid-params]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L129-L132
[platform-errors]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L146-L174
[platform-flag]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L263-L278
[game-retry]: https://github.com/Oteryn/Oteryn-Game/blob/716890d0ed59b93e952053e9ba48bfd12439381f/crates/admin/agent/src/channel.rs#L644-L655
[game-freshness]: https://github.com/Oteryn/Oteryn-Game/blob/716890d0ed59b93e952053e9ba48bfd12439381f/crates/admin/agent/src/verifier.rs#L43-L58
[game-step-up]: https://github.com/Oteryn/Oteryn-Game/blob/716890d0ed59b93e952053e9ba48bfd12439381f/crates/admin/agent/src/verifier.rs#L132-L147
[platform-claim]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L898-L918
[platform-admin-key]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/signer.rs#L223-L234
[platform-signing]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L530-L554
[platform-freshness]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1353-L1369
[platform-check]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L301-L308
[platform-locks]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L515-L527
[control-fixtures]: fixtures/delivery-dispositions/control.json
[wire-fixtures]: fixtures/delivery-dispositions/wire.json
[http-fixtures]: fixtures/delivery-dispositions/http.json
[node-fixture]: fixtures/delivery-dispositions/node-admin.reply.schema.json
[fixture-schema]: fixtures/delivery-dispositions/contract.schema.json
[policy-vectors]: fixtures/delivery-dispositions/policies.json
[platform-session]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L397-L408
[game-current-http]: https://github.com/Oteryn/Oteryn-Game/blob/716890d0ed59b93e952053e9ba48bfd12439381f/crates/admin/agent/src/channel.rs#L77-L104
[platform-refuse-audit]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/commands.rs#L1821-L1895
[platform-refuse-test]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/commands_tests.rs#L705-L728
[platform-sudo]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/console/commands.rs#L1261-L1338
[game-world-phase]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/catalog.rs#L182
[game-world-version]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/crates/admin/contracts/src/catalog.rs#L279-L280
[game-world-preview]: https://github.com/Oteryn/Oteryn-Game/blob/b0dc1d21/apps/game-server/src/node/admin_socket.rs#L655-L676
[platform-world-issuer]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/commands.rs#L1029-L1069
[platform-world-version]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/catalog.rs#L239-L270
[platform-uuid-actor]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L587-L591
[platform-phase2-audit]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L699-L710
[platform-phase2-results]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/http.rs#L528-L555
[platform-result-version]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/result_schema.rs#L108-L123
[platform-result-bounds]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1062-L1079
[platform-bounded]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1409-L1411
[platform-result-error-enum]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/fixtures/admin-control-v1/result.schema.json#L713-L735
[platform-result-retry]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1138-L1165
[platform-result-transition]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/store.rs#L1186-L1208
[platform-world-result-echo]: https://github.com/Oteryn/Oteryn-Platform/blob/a2be8f5606203bfa9d276dee7c53e547e9c500c3/portal-rs/crates/admin/src/control/result_schema.rs#L284-L294
[game-bare-conflict]: https://github.com/Oteryn/Oteryn-Game/blob/4c1055a96aabec530a26cee35af37b8890cace56/crates/admin/agent/src/channel.rs#L97-L105
[game-bare-journal]: https://github.com/Oteryn/Oteryn-Game/blob/4c1055a96aabec530a26cee35af37b8890cace56/crates/admin/agent/src/channel.rs#L694-L714

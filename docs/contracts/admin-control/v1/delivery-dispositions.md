# ADM delivery dispositions v1

**Status: DRAFT.** Game and Platform must accept this amendment before implementation. It covers test, pre-production and staging. Platform owns authenticated dispatch and acceptance. Game owns identity reservation, outcome evidence and disposition IDs. The closed ADM v1 request and ordinary result bodies keep their existing schemas. The amendment adds negotiated poll framing and result correlation and a separate disposition route. [Game wire pin][game-wire] · [Platform wire ratification][platform-wire]

At the Platform pin `a2be8f5606203bfa9d276dee7c53e547e9c500c3`, the poll emits a bare envelope array. An agent binding can serve multiple World and Node routes. The bare result handler looks up an epoch from the request UUID and authenticated agent, then checks ownership. Those paths cannot correlate a conflicting envelope or safely infer an envelope's assignment from the mTLS agent alone. Keep the existing wire mode for unnegotiated deployments. It cannot enable GPO-0 under this amendment. [Pinned poll][old-poll] · [Pinned results][old-results] · [Pinned epoch lookup][old-epoch]

## Common encodings and closed schemas

All objects below are closed. Every listed member is required. Null is allowed only where stated. Reject duplicate members, extra fields, invalid UTF-8, and noncanonical input where this contract requires JCS. The tables and tagged unions are the normative schemas. ADM result and historical receipt bodies use their pinned closed schemas. ADM request structure and operation validation are separate. All hashes are SHA-256, base64url without padding, exactly 43 characters decoding to 32 bytes. Signatures are Ed25519, base64url without padding, exactly 86 characters decoding to 64 bytes. Compare canonical bytes on replay. Use RFC 8785 JCS, UTF-8, with interoperable JSON numbers. No BOM, trailing newline or whitespace is part of canonical bytes. [Game canonicalization and signing][canonical]

| Type | Encoding |
| --- | --- |
| UUID | Canonical lowercase RFC 4122-variant UUIDv7 string. |
| ID text | Exact incoming ID JSON string, 0–128 UTF-8 bytes. The assignment and frame carry these strings verbatim even if either fails UUID validation. |
| Dispatch reference | Positive base-10 integer as a string, no leading zero, at most 19 digits and at most signed 64-bit max. Platform assigns this transport record key per environment. It is never an ADM UUID reservation. |
| Epoch or generation | JSON integer in `1..9007199254740991`. |
| Agent or key ID | ASCII `[A-Za-z0-9][A-Za-z0-9._-]{0,127}`. |
| Route | `global` or `world/<canonical World UUID>`. This comes from assignment metadata. World and Node target checks still apply to operation semantics. |
| Time | UTC RFC 3339 to whole seconds, canonical `YYYY-MM-DDTHH:MM:SSZ`. Historical receipt bytes keep their source encoding. |
| Fingerprint | Hash of JCS of the full incoming request **including** its `signature`. Signature verification on the request still uses JCS with that member omitted. |

The cap is 1 MiB for a response batch or disposition body and 32 poll items. A terminal receipt must fit the existing operation's limits and the enclosing cap. Every signed object omits only its own `signature` when computing signed bytes.

1. **Structural decode.** Decode the bounded, closed ADM v1 outer request and its typed metadata. Keep `params` as an opaque JSON value, including valid JSON values the operation schema would reject. Keep the IDs as bounded strings. Parse JSON and canonicalize for authentication without interpreting `params` or choosing an operation schema.
2. **Authenticate and classify binding collisions.** Verify the signed request and assigned route, then classify both parseable UUIDs and any occupied exact-envelope or role binding. Return an authenticated binding conflict when the binding evidence proves one. A potential same-logical-operation retry whose intent still needs comparison proceeds to semantic validation.
3. **Operation validation.** Only now select the catalogue entry and its closed operation/version-specific request schema and decode `params`. Validate UUIDs, kind/operation consistency, target and current authorization before admission. Compare immutable intent for any proposed logical reuse under the existing locks. [Game request structure][envelope]

## Authenticated dispatch record and poll

The Platform flag `PORTAL_ADMIN_DELIVERY_DISPOSITIONS_ENABLED` is off by default. The Game hello sends the opt-in HTTP header `Oteryn-Admin-Dispatch: oteryn.admin-dispatch.v1`. Platform echoes it only when the feature is available for the authenticated agent and epoch. Persist negotiation with that hello session and require the header on negotiated poll requests and responses. Loss of negotiation pauses the activation lane. Negotiated polls return a JSON array of items with exactly `assignment`, `request` and `history`. The request is the original ADM v1 signed request object. `history` is null for `execute` and the closed replay bundle below for `replay_only`. Both peers configure the same environment and current admission generation before issuing work. Platform checks its configured generation and route owner when recording an assignment and before handing it out. A Game agent cannot choose the generation or route by supplying a poll parameter.

| Assignment field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-dispatch.v1`. |
| `dispatch_ref`, `request_fingerprint` | Dispatch reference and fingerprint as above. |
| `route`, `agent_id`, `owner_epoch`, `admission_generation` | Assigned route, original claimant, its epoch, and the Game admission generation for this dispatch. |
| `mode` | `execute` or `replay_only`. |
| `history_ref` | Null for `execute`. For `replay_only`, the hash of the canonical signed historical-evidence object recorded with the grant. |

Platform creates the record with immutable assignment, exact request bytes, both ID strings and the exact work-record reference, in the transaction that authorizes dispatch. It commits before returning the record over the authenticated Platform mTLS channel. Only the assigned claimant receives it. Game matches the authenticated peer and local claimant, recomputes the fingerprint and verifies the request signer, then checks the Game route owner, epoch and generation under the admission lock. The scope of a multi-route agent, or a target in the request alone, supplies no assignment. Record the assignment with Game's nonce claim. An expired or sealed-generation ingress can resume exact classification and recovery. It cannot gain an execution slot.

Platform retains the dispatch lookup by `dispatch_ref` independently of the UUID indexes. Matching always includes fingerprint, the two incoming strings, route, and the original assignment or an explicit publisher recovery grant. For a collision, use the dispatched record for **that envelope** even if a different record owns one or both IDs. For a malformed ID, compare the raw string and use the dispatch reference and fingerprint. Do not cast an invalid string or fall back to the other UUID. A missing dispatch is an error. A conflicting or malformed issuance can carry a conflict disposition only when Game proves the occupied binding and verifies the dispatch. A conflict resolves the response slot for that exact dispatch and has no authority to move the ordinary result slot or a different work record. Unbound diagnostics stay suppressed in this version.

## Disposition frame, outcome schemas and publishing proof

The mTLS endpoint is `POST /internal/v1/admin-control/delivery-dispositions`. Its JSON body is the **immutable outcome frame**, sent as canonical bytes. Game assigns `disposition_id` from the same UUID registry that holds logical operation and delivery IDs, including for a historical replay. Platform's dispatch references remain transport record keys. Each frame has exactly these members:

| Field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-delivery-disposition.v1`. |
| `disposition_id` | Game-reserved UUID. |
| `dispatch_ref`, `request_fingerprint` | Exact Platform dispatch reference and fingerprint. |
| `request_id`, `admin_operation_id` | Exact incoming ID text. A historical replay requires canonical UUIDs. |
| `route` | Dispatch route. |
| `kind` | `binding_conflict` or `historical_replay`. Selects the closed payload below. |
| `recorded_at` | Time at which Game durably recorded the outcome. |
| `payload` | The object selected by `kind`. |

- **`binding_conflict`** payload has just `code`, the literal `ADM_IDEMPOTENCY_CONFLICT`. The existing owner's envelope, receipt and actor are never included.
- **`historical_replay`** payload has exactly `evidence` and `receipt_base64url`. The latter is the unpadded base64url encoding of the original retained canonical UTF-8 receipt bytes. Where storage retained a JSON value, use its JCS bytes and verify the preserved signature when present. Verify the receipt hash and schema against the evidence. An agent result uses [result.schema.json](result.schema.json) and the stored operation schema. A node receipt uses the `completed.receipt` shape from [node-admin.reply.schema.json](node-admin.reply.schema.json), including the operation-specific result. It has no original independent signature. The Game evidence signature authenticates that node receipt and its provenance.

The **historical evidence** is a closed object signed by the Game result key authorized for the authenticated Game control evidence reader. It has `contract` (literal `oteryn.admin-legacy-receipt-evidence.v1`), `issuer` (one of `platform/test`, `platform/pre-production`, `platform/staging`), `route`, `original_request_id` (UUID), `admin_operation_id` (UUID), `original_request_fingerprint` (hash), `intent_digest` (GPO command digest), `original_agent_id`, `original_owner_epoch`, `receipt_kind` (`agent_result` or `node_receipt`), `receipt_sha256` (hash), `attested_at` (time), `signer_key_id` and `signature`. Verify receipt-embedded operation ID, request ID, completion and outcome shape, and original claimant/key on signed agent receipts. Verify the original key as trusted at original completion, even after an ordinary rotation. Revoked or unverifiable evidence needs control reconciliation. A node result's evidence must identify an authenticated Game executor receipt. Journal-only terminal outcomes qualify only with provenance, exact authenticated binding and the original verified terminal result. A weak legacy digest or absence of a receipt does not qualify. [GPO evidence authority][gpo] · [Game command digest][intent] · [Node receipt][node-receipt]

**Publishing proof.** The required `Oteryn-Admin-Publication` header is unpadded base64url of a canonical signed object with exactly the following members:

| Field | Type and rule |
| --- | --- |
| `contract` | Literal `oteryn.admin-publication.v1`. |
| `purpose` | `disposition` for this route or `result` for ordinary results. |
| `dispatch_ref`, `request_fingerprint`, `route` | Must match the exact dispatch and, on this route, the body. |
| `body_sha256` | Hash of the complete JCS body, including any body signature. |
| `publisher_agent_id`, `publishing_epoch` | Authenticated posting principal and current route epoch. |
| `signature` | Signature of the proof with its `signature` member omitted, using the publisher's current trusted Game result key. |

For negotiated bare `/results`, require the same header with `purpose=result`, leaving the signed ADM result body unchanged. Validate both signatures, the authenticated principal, proof epoch, exact dispatch, fingerprint and result IDs/operation semantics. Tie the dispatch to the original eligible work record before updating it. Authorization comes from the explicit proof and recorded current assignment. The historical request-UUID-plus-agent epoch lookup is insufficient for this mode. A bare result from a successor for an original retired epoch is ineligible. Use the historical disposition. [Pinned results][old-results] · [Game result profile][game-wire]

## Replay authorization, exactly-once acceptance and successor recovery

**Fresh replay-only.** Platform authenticates a currently scoped operator, verifies disclosure rights and obtains verified completed evidence over the authenticated Game control path. Validate the evidence against the original retained Platform issuance and immutable intent, including both original IDs, issuer, route, fingerprint and recomputed command digest. Validate the receipt and record its hash. Authorize a new signed envelope with a fresh delivery UUID and nonce, the same logical UUID and immutable intent, and a durable `replay_only` assignment pinned to the evidence hash. Game verifies the grant and receipt again and reserves just the new delivery under the existing operation. The resulting dispatch can only disclose the bound outcome. It has no executor path. This proposed read-only authorization is distinct from a fresh executable delivery, which still requires prior durable no-effect and normal authority. Historical account-ban outcomes can be disclosed by this path. New account-ban apply/lift use Platform's enforcement authority. [Current fresh-delivery rule][gpo] · [Account-ban ownership][account-owner]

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

Before returning that bundle, and again in the acceptance transaction, Platform verifies the grant is unexpired and unrevoked, the session still belongs to that principal, and current role, route and receipt-target disclosure checks still allow access. Cancellation, role/scope loss, logout or session revocation permanently invalidates the grant. Serialize those authorization changes with acceptance by checking the current principal/session and rights under their authorization fences and the dispatch and grant rows under the acceptance locks. Persist the revocation under that fence before acknowledging the authorization change. Restoring rights cannot reactivate a revoked grant. Game revalidates before staging and each publication attempt, including from its local cache. Missing or unavailable verification holds the frame. Platform closes the race between revalidation and the POST by rechecking at acceptance and before exposing the result to the operator. An accepted outcome remains evidence after expiry or revocation. Further disclosure requires current authorization. Any new authorization after expiry or revocation requires an explicit new replay-only dispatch and grant.

### Bridge bare-mode completions to a dispatch record

Before enabling activation, Platform and Game control reconcile retained bare-mode deliveries. The pinned store commits the request row, original claiming agent and delivered audit event with its owner epoch, but these deliveries have no `dispatch_ref`. Platform control supplies that immutable source evidence to Game over the authenticated control path. Reconstruct the exact signed envelope from the retained canonical request plus stored signature. Game matches it to independently retained canonical request/terminal receipt evidence, verifies the original claimant and the corroborated epoch, derives the route from the signed selectors and historical binding, and attests the original outcome. If Game did not journal an epoch, the unique Platform delivered audit event may supply it. A current route owner or a UUID match alone supplies neither legacy epoch nor legacy route. [Pinned bare delivery writes][bare-delivered] · [Pinned bare poll reconstruction][old-poll] · [Pinned epoch lookup][old-epoch]

In one Platform transaction, take the same ownership, ingress and original request locks as the bare result handler, revalidate exactly one original work row and delivered audit event, then insert or reuse a legacy mapping. Give the mapping unique keys on the original work row and its delivered audit event per environment. The mapping fixes a single `dispatch_ref`, both original IDs, full signed-envelope fingerprint, route, original agent and epoch, and the attested receipt reference. Retain those source references. This is a recovery-only record for an already-issued delivery. It has no fabricated admission generation and is never served as executable or polled again. Repeating reconciliation with the same evidence returns the same reference. Missing, ambiguous or inconsistent matches stay unresolved and yield no recovery grant. Reconcile again under the same locks if later evidence establishes a unique match.

Apply the receipt comparison below to any already accepted ordinary result under the same locks. Record a matching result as already settled and link it to the mapping. Later historical acceptance returns only the recovery acknowledgement without a second terminal transition. A different accepted terminal outcome leaves the delivery unresolved for control reconciliation. A Platform timeout without a verified terminal result leaves recovery available. A committed mapping starts **prepared**. It fences first bare acceptance only after Platform durably confirms the committed Game revision-one install for this environment and cutover generation through the authenticated Game control path. Record that confirmation under the ownership and ingress fences used by acceptance. A drain, an install request, or an uncertain install result cannot switch the fence. If installation fails and Game confirms revision zero, reopen the bare result path with the mapping intact. The valid original claimant can still settle its retained result under the original publication fence once it matches the attested receipt. A new legacy admission generation does not invalidate that publication binding. A retired claimant remains fenced and a qualified successor can use historical recovery.

**Receipt match before bare settlement.** Under the same ownership, ingress and original request locks, load the exact verified receipt named by the mapping and check its attested receipt hash. After normal sender, request and schema validation, compare the incoming POST with that receipt **before any first bare settlement or result-handling write that could advance the work**, including the rejection path. Use both original IDs, the immutable request and operation/version, and the authenticated original claimant, route and epoch. The POST cannot supply replacement evidence. [Pinned result acceptance][bare-accepted] · [Pinned operation receipt checks][bare-result-schema]

- For an agent result, require equality of the complete JCS signed envelope to the attested receipt. This binds the outcome, error, result and preview payloads, ledger and completion fields, and original signature.
- For a node receipt, project its original successful outcome using the Game result conversion for the bound operation/version and request. Require the projected status and error, both IDs, ledger ID, completion time, any bound effective revision and preview, and the SHA-256 of the JCS result payload to agree. For example, a live World-state result uses the receipt's operation ID as its effective revision and the receipt's typed result payload. A preview uses its exact receipt preview and a null result. Ordinary schema validation still applies to wrapper fields the receipt does not bind. [Game node result conversion][node-response]

Use the same original work-row settlement for bare and historical acceptance. A matching first bare POST settles the work and links the mapping atomically. A conflicting POST returns HTTP `422` with `{"error":{"code":"ADM_IDEMPOTENCY_CONFLICT"}}` and zero terminal transitions, leaving the same mapping **prepared and unsettled** with its original evidence. An authorized historical disposition can still settle it. A matching ordinary result already accepted can recover its existing ack under the original fence. If a historical disposition settled first, preserve that terminal result.

| Bare mapping fence | Original work settlement | Attested receipt agreement | Valid original bare POST decision | Terminal transitions |
| --- | --- | --- | --- | --- |
| `prepared` | `unsettled` | `matches` | `settle_and_link` | 1 |
| `prepared` | `unsettled` | `mismatch` | `receipt_conflict` | 0 |
| `prepared` | `matching_bare_terminal` | `matches` | `stored_ack` | 0 |
| `confirmed` | `unsettled` | `any` | `fenced` | 0 |
| `confirmed` | `matching_bare_terminal` | `matches` | `stored_ack` | 0 |

A successful install confirmation and a racing first bare POST are ordered by those fences. A bare result accepted first remains the terminal result. After confirmation, an unsettled mapped delivery uses historical recovery. [Pinned result acceptance][bare-accepted]

Game control receives the verified mapping over the authenticated control path and persists the reference with the original Game binding before allocating a disposition ID. The successor uses the original dispatch reference, fingerprint and IDs and the ordinary successor proof and grant below. If the old executor committed and its result POST was lost, the authorized historical disposition can resolve that original delivery exactly once while retaining the original receipt.

### Successor and acceptance

**Successor.** For publication after rollover, the authenticated current owner reads the staged immutable disposition from Game under the route, dispatch and evidence fence. A replay-only successor with committed but unstaged ingress first uses the ingress continuation lookup above, then stages the immutable frame. Platform control verifies a Game-signed recovery statement, obtained through authenticated Game control, under the same trusted-key policy as historical evidence. Its closed members are `contract` (literal `oteryn.admin-disposition-recovery.v1`), `dispatch_ref`, `request_fingerprint`, `route`, `disposition_id`, `body_sha256`, `attested_at`, `signer_key_id` and `signature`. The Game control reader signs only an existing immutable disposition after commit. Platform checks the dispatch, current disclosure and freshness of the Game control proof, and creates an expiring grant for that exact frame hash and the current publisher/epoch under the same dispatch/owner locks used by acceptance. For replay-only work this publisher grant cannot extend or replace the original principal's disclosure grant. For bridged bare-mode recovery, bind disclosure to a currently authorized Platform recovery operator and session. The recovery authorization expires no later than 300 seconds from its issuance or the end of that session, whichever comes first, and uses the same revocation checks. The original request deadline bars execution and does not determine the recovery grant's expiry. Accept a new recovery statement within 300 seconds of attestation with at most 30 seconds of future skew. A grant expires at the earlier of 300 seconds from grant issuance or the end of the publisher's authorized ownership and disclosure. A successor submission requires a current grant, including when retrieving an existing ack. Accepted records outlive the grant. For a bridged bare-mode receipt without a staged disposition, Game first commits the verified historical outcome for the existing dispatch. Platform verifies the historical evidence and receipt before granting recovery. Preserve the dispatch assignment and its original epoch.

**Accept.** In one transaction, lock ownership and the exact dispatch, recheck authorization, then compare or insert `admin_control_dispositions` keyed by `disposition_id`. Retain the canonical frame bytes and accepted publication proof. Compare any existing frame byte-for-byte. A unique terminal disposition slot per dispatch and a compare-and-set on the referenced delivery outcome prevent a second effect on Platform, including races with an ordinary result:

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

## HTTP errors and retry

All listed errors have the closed body `{"error":{"code":"<code>"}}`. Reject before any acceptance or delivery transition. An unacknowledged frame remains durable. Each retry submits identical body bytes and the authorized proof. Replacing an expired publication proof under approved ownership does not change the frame. The disposition transport parses its own bounded status and body. It never runs the current blanket supersession shortcut for non-`results` endpoints. In this table only `409 ADM_AGENT_SUPERSEDED` stops the stale session. [Game HTTP mapping][http]

| HTTP | Case and code | Sender behavior |
| --- | --- | --- |
| 200 | First recorded or authorized exact duplicate. Closed ack above. | Delete only the exact acknowledged queue row. Missing or invalid ack is retryable. |
| 400 | Malformed frame, proof, encoding, or schema. `ADM_INVALID_PARAMS`. | Hold for repair. No automatic retry of invalid bytes. |
| 403 | Untrusted or inactive signing key. `ADM_SIGNER_UNTRUSTED`. | Hold for trust recovery. No retry with the same invalid proof. |
| 403 | Signature or body-hash verification fails. `ADM_BAD_SIGNATURE`. | Hold for investigation. |
| 403 | Missing publisher authorization, wrong route, or ineligible disclosure/replay. `ADM_FORBIDDEN`. | Hold for control reconciliation. |
| 404 | Disabled feature flag. `ADM_CONTROL_MISSING`. | No fallback to `/results`. Retry only after negotiated capability is enabled. |
| 404 | Unknown dispatch reference. `ADM_TARGET_NOT_FOUND`. | Hold for dispatch reconciliation. No retry by UUID. |
| 409 | Superseded publisher. `ADM_AGENT_SUPERSEDED`. | Stop that session. Resolve via the successor grant. |
| 413 | Body over cap. `ADM_LIMIT_EXCEEDED`. | Hold for repair. |
| 422 | Same disposition ID with changed bytes, dispatch mismatch, or competing terminal outcome. `ADM_IDEMPOTENCY_CONFLICT`. | Hold for evidence reconciliation. The agent stays connected. |
| 503 | Storage or transient acceptance failure. `ADM_TARGET_UNAVAILABLE`. Timeout and connection loss have the same disposition. | Back off and retry exact bytes. |

A conflict **recorded as an outcome** is HTTP 200 with an ack. The conflict code is in its signed payload. HTTP 422 is rejection of the submission itself.

## Conformance vectors and acceptance cases

The immutable vector inputs come from Game commit `b0dc1d21ab2adcbeca413c89e8349f996c3922c1`. The vectors below are part of this draft. Platform pins them by the Game commit accepting the contract and runs them independently. All additional signing material is synthetic and restricted to tests. [Original policy request][policy-fixture] · [Original World-state request][world-fixture] · [Original node receipt][receipt-fixture]

### Reproducible fixture derivation

Use 32-byte Ed25519 seeds filled with hex `11` (Platform), `22` (agent-a), `33` (agent-b) and `44` (Game control evidence). The key IDs are `fixture-platform` and `fixture-control`. Fixture UUID suffixes below replace the last 12 hex digits of `019a5620-0000-7000-8000-000000000000`. A fixture nonce is the given hex byte repeated 16 times and encoded as unpadded base64url. Both original receipts have `completed_at = 2026-11-05T12:00:00Z`. All evidence and recovery `attested_at` values and disposition `recorded_at` values are `2026-11-05T12:00:10Z`, except the stated changed-bytes case. For all overrides, discard the old signature and sign with the indicated fixture key.

- Derive the three collision requests from the pinned policy request. Set the fixture Platform signer ID and nonce `51`, `52`, or `53`. Keep both original IDs for `51`. Set only `request_id` to `bad-request` for `52`, or only `admin_operation_id` to `bad-operation` for `53`. Dispatch refs are `701`, `702`, `703` with disposition suffixes `61`, `62`, `63`, all on `global`. These are genuine signed envelopes. The latter two intentionally fail ADM ID semantics.
- Derive the old World-state request from the pinned World fixture's `request`. Use the pinned node receipt's request ID and operation ID, set the World UUID suffix to `11`, set the fixture Platform signer and sign. The current replay-only request changes only request ID to suffix `31` and nonce to `54` before signing again. Preserve `evidence.receipt` from the pinned node receipt fixture. Use dispatch `704` and disposition suffix `64`.
- Derive the old account-ban request from the pinned account-ban fixture's `request` and sign with the fixture Platform signer ID and key. The current replay-only request changes only request ID to suffix `32` and nonce to `55` before signing again. Derive the old refusal from the pinned policy result and keep `completed_at` at `2026-11-05T12:00:00Z` before signing. Replace its IDs with the old ban IDs, set agent/build to `agent-a`/`fixture`, ledger ID suffix to `33`, status to `rejected`, result to null, and error to `{"code":"ADM_TARGET_NOT_FOUND","message":"Target unavailable","retryable":false}`. Sign it with agent-a. Use dispatch `705` and disposition suffix `65` on `global`. [Account-ban request][ban-fixture] · [Policy result][policy-result-fixture]
- Both historical evidence objects use issuer `platform/staging`, original claimant `agent-a` at epoch `10`, and `fixture-control`. Historical grants pin the hash of this signed evidence, not a hash of the replay result.

| Fixture | Request fingerprint | Canonical frame SHA-256 |
| --- | --- | --- |
| `policy_original` | `6IW9JxJnsrtz9Cc9ACmPp5zklyguuMXBWXcnvhlnOUs` | — |
| `collision` | `WyGt_KmDcz1HEUcKeNp_n3pYUvz7FNXeGW8hMHwIlxU` | `jzw1z8XtGDTUV7ge5OnbL4W7rQxUkIaf89vPkpIKQAM` |
| `bad_request` | `UNht_IJx4v2G_NJNRk1d7zSBNS3tCIdSJHaCIjv1PXw` | `fjVlFAyYxVzS_TUjgl-gxELIkEBtJU9yWQoYShRI9r8` |
| `bad_operation` | `OzJHW1FtdrxJBV6E59bMiBTjhJDjcOoZ-WPjh-KvUzs` | `pYMbTKiptJLVFr3pBT_yCcdZjgwcBM5hJTidsU3cGO0` |
| `world_original` | `IfLhmXRxzCyo5wqQ6-aJ8HUhtRAs477SodSlN1oY6hk` | — |
| `world_replay` | `Bl8hjfd6BMWKRjBezah5dScfOWT7vKg21Q4a1QlqnA4` | `I8voZcGxL6Wa20TEdvYgZcLAqs1rgWkMzJnh2LLQAsw` |
| `ban_original` | `R9Atu-RYu4kSa-uK0dhJS1myHph7kuoIgzMtrn8fWm4` | — |
| `ban_replay` | `sO_2VuNQwdjkZMI6F2qLglJ24-3dINnW7uPB15m1q0Y` | `5ibgVLHBPVkl-Y8hOiHXbAj3N5pFPowmcbAKUCHu92M` |

| Historical fixture | Immutable intent | Original receipt SHA-256 | Signed evidence SHA-256 |
| --- | --- | --- | --- |
| `world_replay` | `A9yJqW113mLYCeUqdhzWAs_udnhd7_-mvr4LNr3EkKk` | `0RTXJyFMl1hE9yq0AGkdx2c8nCRB5YANka3RL7bxTUQ` | `7-xscaN4fbqOUQvN1DKCp0q7nVKDZBXssMOBWCPTV2M` |
| `ban_replay` | `tjdZWDKLS5WKu1KSwwxOgE0SbIT_H77fLO-4oGk5Auw` | `aKljwBY6S_ztc5Zf8TWDwXjzY7vcwJiYt7HQqXrbL8Q` | `251cfwhfmyBZoLBR0MPc5Lurz3rxWzH84Xsbwd2tDP8` |

Fixture public keys in seed order:

- `0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc`
- `oJql9HpnWYAv-VX43C0qFKXJnSO-l_hkEn_5ODRVpPA`
- `F8t5-ytBIPKx7GXkGY1uCLKOgT_rAeSkAIObheGAgM4`
- `11l5O7wTooGagnx2rbb7qKSa7gB_SfLQmS2ZuCWtLEg`

Canonical collision body. It stays byte-identical through rollover.

```json
{"admin_operation_id":"019a5620-0000-7000-8000-000000000001","contract":"oteryn.admin-delivery-disposition.v1","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","kind":"binding_conflict","payload":{"code":"ADM_IDEMPOTENCY_CONFLICT"},"recorded_at":"2026-11-05T12:00:10Z","request_fingerprint":"WyGt_KmDcz1HEUcKeNp_n3pYUvz7FNXeGW8hMHwIlxU","request_id":"019a5620-0000-7000-8000-000000000001","route":"global"}
```

Canonical publication proofs before header base64url encoding, for the original publisher and the authorized successor.

```json
{"body_sha256":"jzw1z8XtGDTUV7ge5OnbL4W7rQxUkIaf89vPkpIKQAM","contract":"oteryn.admin-publication.v1","dispatch_ref":"701","publisher_agent_id":"agent-a","publishing_epoch":10,"purpose":"disposition","request_fingerprint":"WyGt_KmDcz1HEUcKeNp_n3pYUvz7FNXeGW8hMHwIlxU","route":"global","signature":"mTMxb1oy6iZy7vyzx4t68ZA0jZxjJZ6krm67HT4vlCwEh2HbJrcOQvk4vHuAZQE9qAACvEL9516XdJHA68qeBQ"}
```

```json
{"body_sha256":"jzw1z8XtGDTUV7ge5OnbL4W7rQxUkIaf89vPkpIKQAM","contract":"oteryn.admin-publication.v1","dispatch_ref":"701","publisher_agent_id":"agent-b","publishing_epoch":11,"purpose":"disposition","request_fingerprint":"WyGt_KmDcz1HEUcKeNp_n3pYUvz7FNXeGW8hMHwIlxU","route":"global","signature":"kyVNfQJOHGYmnbZDytpD2FCV7guRUE5_ucoZTJ8pJ-GByiswWmFF0FMMQLp-R0plYG8WUpcph0JL3dXg0RcHCQ"}
```

Canonical successor grant evidence and the stable ack for either successful publisher.

```json
{"attested_at":"2026-11-05T12:00:10Z","body_sha256":"jzw1z8XtGDTUV7ge5OnbL4W7rQxUkIaf89vPkpIKQAM","contract":"oteryn.admin-disposition-recovery.v1","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","request_fingerprint":"WyGt_KmDcz1HEUcKeNp_n3pYUvz7FNXeGW8hMHwIlxU","route":"global","signature":"_29qbTdd6RRv2bf_a9th1omthaCO_cuOzUfMVEcn6h7OZmNoGq3NLxpLew8DVq8uSBGfjE-6u0RCVxvhwUQECg","signer_key_id":"fixture-control"}
```

```json
{"body_sha256":"jzw1z8XtGDTUV7ge5OnbL4W7rQxUkIaf89vPkpIKQAM","dispatch_ref":"701","disposition_id":"019a5620-0000-7000-8000-000000000061","status":"recorded"}
```

Canonical historical replay body for dispatch `704`. Its envelope fingerprint is for the **fresh** replay-only delivery.

```json
{"admin_operation_id":"019a5620-0000-7000-8000-000000000022","contract":"oteryn.admin-delivery-disposition.v1","dispatch_ref":"704","disposition_id":"019a5620-0000-7000-8000-000000000064","kind":"historical_replay","payload":{"evidence":{"admin_operation_id":"019a5620-0000-7000-8000-000000000022","attested_at":"2026-11-05T12:00:10Z","contract":"oteryn.admin-legacy-receipt-evidence.v1","intent_digest":"A9yJqW113mLYCeUqdhzWAs_udnhd7_-mvr4LNr3EkKk","issuer":"platform/staging","original_agent_id":"agent-a","original_owner_epoch":10,"original_request_fingerprint":"IfLhmXRxzCyo5wqQ6-aJ8HUhtRAs477SodSlN1oY6hk","original_request_id":"019a5620-0000-7000-8000-000000000021","receipt_kind":"node_receipt","receipt_sha256":"0RTXJyFMl1hE9yq0AGkdx2c8nCRB5YANka3RL7bxTUQ","route":"world/019a5620-0000-7000-8000-000000000011","signature":"T9Hl4loozCTS0-iBDqjU1sscy01JGK_n8O4qtunhCtBP7EBTBlKtyjcWsXrtW9bwpyh0KkOcpf87KwTlYSsCDg","signer_key_id":"fixture-control"},"receipt_base64url":"eyJjb21wbGV0ZWRfYXQiOiIyMDI2LTExLTA1VDEyOjAwOjAwWiIsImxlZGdlcl9pZCI6IjAxOWE1NjIwLTAwMDAtNzAwMC04MDAwLTAwMDAwMDAwMDAyMyIsIm9wZXJhdGlvbl9pZCI6IjAxOWE1NjIwLTAwMDAtNzAwMC04MDAwLTAwMDAwMDAwMDAyMiIsInByZXZpZXciOm51bGwsInJlcXVlc3RfaWQiOiIwMTlhNTYyMC0wMDAwLTcwMDAtODAwMC0wMDAwMDAwMDAwMjEiLCJyZXN1bHQiOnsib3BlcmF0aW9uIjoid29ybGQuc3RhdGUuc2V0IiwicmVzdWx0Ijp7InByZXZpb3VzX3N0YXRlIjoib3BlbiIsInNlc3Npb25zX2tpY2tlZCI6MCwic3RhdGUiOiJtYWludGVuYW5jZSJ9fX0"},"recorded_at":"2026-11-05T12:00:10Z","request_fingerprint":"Bl8hjfd6BMWKRjBezah5dScfOWT7vKg21Q4a1QlqnA4","request_id":"019a5620-0000-7000-8000-000000000031","route":"world/019a5620-0000-7000-8000-000000000011"}
```

For the changed-bytes vector, change only the collision frame's `recorded_at` to `2026-11-05T12:00:11Z` and sign a new proof for agent-a at epoch 10. The frame hash is `b8Y0AOHOBXuley0djpNNd-rTI2vbUa6Tu830BkIJFJU` and the proof signature is `ERYj1ZIKTR-6gyHwdl6ZlLeLWDpjSXlH3IZMLkfJO73Su5zjuW-9gLnEaIlVTwJpCCGyGnukb5aO-yKvHD8RBA`. Once the original is stored, the changed frame returns 422. The valid successor proof above returns the original ack.

For dispatch `704`, the current proof uses agent-b at epoch 11. Its signature is `w9mKAgvGPx__gr8nl_juPYot0xmPmoAwBrnsFlqEQ3ZFn6QusvWdEG1gpX_GW6fQN9VuT52I5HKBDpsw8aWyCA`.

### Recovery sequence vectors

These are contract state vectors. They reuse the existing signed wire fixtures and add no wire members. For the replay traces use the original live disclosure grant throughout. For the fallback trace keep the original claimant and its publication epoch valid and preserve the mapped dispatch. SHA-256 `d67e570a6c47b9e462e1b595c3ead95b8d7ccf5cecc71f9524f2077ada0542dc` is over the JCS of the JSON object below.

```json
{
  "ack_lost_after_accept": {
    "dispatch_ref": "704",
    "disposition_id": "019a5620-0000-7000-8000-000000000064",
    "frame_sha256": "I8voZcGxL6Wa20TEdvYgZcLAqs1rgWkMzJnh2LLQAsw",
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
    "frame_sha256": "I8voZcGxL6Wa20TEdvYgZcLAqs1rgWkMzJnh2LLQAsw",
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
    ]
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
    "terminal_transitions": 1
  },
  "prepared_bare_post_requires_attested_receipt": {
    "dispatch_ref": "706",
    "original_request_fingerprint": "IfLhmXRxzCyo5wqQ6-aJ8HUhtRAs477SodSlN1oY6hk",
    "original_owner_epoch": 10,
    "attested_history": {
      "dispatch_ref": "704",
      "disposition_id": "019a5620-0000-7000-8000-000000000064",
      "frame_sha256": "I8voZcGxL6Wa20TEdvYgZcLAqs1rgWkMzJnh2LLQAsw"
    },
    "attested_result_sha256": "Kwa1jdT1xdIkc8QjArgiatZ7gvnM1WNn9hRLxyBaBA8",
    "post_order": [
      "signed_rejection",
      "wrong_result_digest",
      "matching_success"
    ],
    "posts": {
      "signed_rejection": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000022",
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
          "signature": "zcch8t5IvrV-dOoHy4vKh6UZb7kUkb1UlQM67Au30ctjPVGJClSSCy1fmVnTCoDaNjT_PRy8e8iScVKdmWiSCw"
        },
        "body_sha256": "n-fYGeKV3gtcjiwl-YAlW-Wtlbz6WOGeSxENrENk_Ag",
        "result_sha256": "dCNOmK_nSY-12vHzasLXiswzlGT5UHA7jAGYkvmCuQs",
        "receipt_agreement": "mismatch",
        "decision": "receipt_conflict",
        "response": {
          "status": 422,
          "body": {
            "error": {
              "code": "ADM_IDEMPOTENCY_CONFLICT"
            }
          }
        },
        "terminal_transitions": 0,
        "settlement_after": "unsettled",
        "fence_after": "prepared",
        "dispatch_ref_after": "706"
      },
      "wrong_result_digest": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000022",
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
          "effective_revision": "019a5620-0000-7000-8000-000000000022",
          "progress": null,
          "completed_at": "2026-11-05T12:00:00Z",
          "agent_id": "agent-a",
          "agent_build": "fixture",
          "signature": "0sy-6LB-fPTrRxZ3qvJASTA38mgzvlK4XZTX36VVHIGQgCx1ffueORY8Ia_xCl6j0BC7bEdNJvk3QaFWUM3cBA"
        },
        "body_sha256": "PMT4a5wiTTPZw0sUDJJq8S33p8IIiigyHgjo3OTzlVw",
        "result_sha256": "wen4oZivIKu0x9pwyeYW6dDLWR53jbbThfhuCx0DU-o",
        "receipt_agreement": "mismatch",
        "decision": "receipt_conflict",
        "response": {
          "status": 422,
          "body": {
            "error": {
              "code": "ADM_IDEMPOTENCY_CONFLICT"
            }
          }
        },
        "terminal_transitions": 0,
        "settlement_after": "unsettled",
        "fence_after": "prepared",
        "dispatch_ref_after": "706"
      },
      "matching_success": {
        "body": {
          "request_id": "019a5620-0000-7000-8000-000000000021",
          "admin_operation_id": "019a5620-0000-7000-8000-000000000022",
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
          "effective_revision": "019a5620-0000-7000-8000-000000000022",
          "progress": null,
          "completed_at": "2026-11-05T12:00:00Z",
          "agent_id": "agent-a",
          "agent_build": "fixture",
          "signature": "7mcrMC4oWHn9io9mXeWOjp0IRIvFMjLiuQ3xGL7f4qiphE6sMpzIg-iQBCzn8ZECr1_Ec7s0T49P-_GzaSEWAg"
        },
        "body_sha256": "QPMucDVE1Wb4wMpPwdhPlaSCddLJnXHB73PU-AeEHxc",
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
        "dispatch_ref_after": "706"
      }
    }
  }
}
```

The `prepared_bare_post_requires_attested_receipt` vector uses the original bare World-state issuance whose signed fingerprint and node receipt appear in the replay frame for dispatch `704`. The bare mapping uses dispatch `706`, the original agent-a at epoch 10 and that verified success receipt. Apply the named POSTs in order while the original publisher remains current after revision-zero fallback. Construct the matching bare result from the pinned policy result shape, with `agent_id=agent-a`, `agent_build=fixture`, the World-state receipt IDs, completion, ledger ID and typed result, and `effective_revision` equal to the operation ID. The rejection instead sets `status=rejected`, the given error, null result and null effective revision. The wrong-result case keeps the success outcome and changes only `result.previous_state` to `closed`. Sign each body with fixture seed `22`. `body_sha256` hashes the JCS body including its signature. `result_sha256` hashes JCS of the result field. [Policy result shape][policy-result-fixture] · [Original node receipt][receipt-fixture]

Platform consumer cases:

- `disposition_dispatch_matches_exact_envelope_and_assigned_route` exercises a multi-route agent, same IDs with different fingerprints, either one-valid-ID case, and an authenticated collision with opaque JSON that fails the operation schema.
- `disposition_bare_result_uses_explicit_dispatch_proof` rejects UUID-derived substitution, retired epochs and replay-only work posted as an ordinary result.
- `disposition_replay_only_requires_verified_original_receipt_and_intent` accepts valid history once. Wrong receipt, mismatched intent and an execution attempt from replay-only all fail.
- `disposition_replay_bundle_and_grant_survive_restart` restarts before and after Game ingress commit, re-fetches the exact evidence and receipt bytes, and proves a different principal or session cannot use the grant.
- `disposition_replay_grant_expires_and_revocation_fences_acceptance` uses a separate timing case with a grant issued at `2026-11-05T12:00:10Z`, a replay request expiring at `12:05:10Z`, and a session expiring at `12:10:10Z`. A valid first publication at `12:05:09Z` can be accepted. In a separate run, the first POST at `12:05:10Z` is denied by the existing disclosure error. Also race revocation after Game revalidation but before Platform acceptance, and verify that an earlier session expiry caps the grant.
- `disposition_bridges_bare_delivery_after_lost_post_and_rollover` commits the Game outcome in bare mode, loses the POST, lets the original request expire, changes owner and reruns reconciliation. Require one dispatch reference and one terminal historical acceptance.
- `disposition_bridges_bare_delivery_with_already_accepted_result` accepts the ordinary result but loses its ack, then rolls ownership. Require a linked recovery ack and one terminal transition. `disposition_leaves_ambiguous_bare_delivery_unresolved` covers a duplicate delivered event, unknown route and mismatched terminal result.
- `disposition_successor_acceptance_converges_after_lost_post_or_ack` runs both rollover orders, tests delayed original/duplicate submissions and checks one outcome transition and no queue deletion across epochs.
- `ack_lost_after_accept` commits a replay, loses its ack and revalidates through exact lookup while ordinary redelivery is closed. The exact POST retry returns the recorded ack and the terminal transition count remains one.
- `rollover_between_ingress_and_staging` commits ingress, rolls the owner before any disposition ID exists, and uses the original live grant and ingress continuation to stage. The staged frame gets a separate publisher recovery grant and settles once.
- `install_failure_after_mapping_commit_then_fallback_retry_settles` commits a prepared mapping for a lost bare POST, fails installation before revision-one commit, reopens revision zero, and accepts the original retry once. The same mapping links that result and a second POST retrieves its ack.
- `prepared_bare_post_requires_attested_receipt` rejects a signed rejection and a differing successful result against the same prepared success mapping. Require HTTP 422, zero terminal transitions, and the unchanged unsettled mapping in both cases. A matching POST then settles once. In a separate run, follow either refusal with a qualified historical submission and require one terminal transition.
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

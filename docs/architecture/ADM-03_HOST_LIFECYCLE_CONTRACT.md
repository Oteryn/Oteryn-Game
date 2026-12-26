# ADM-03: Host lifecycle contract

Status: **accepted for test/staging only** (owner, 2026-12-07); production needs
a separate owner decision. ImplementationStatus: **IN_PROGRESS** (test/staging executors for every verb; runtime drain-receipt and ADM-01 delegation issuers pending).
Owner/coordinator decisions accepted on 2026-12-06: stop/restart are R4 with
four eyes; deploy is R3 for test and R4 for production; the closed verb enum
uses nested `action: {verb, arguments}`. These decisions are accepted contract
policy, not open questions. The remaining candidate and executor gates below
still apply.
Owner, 2026-12-07 ("tak, akceptuje 1 2 3"): this contract is accepted for test/staging
only; production stays refused until a separate owner decision.
Amendment 2026-12 (owner decision relayed by Platform; it replaces the four-eyes
rule of 2026-12-06 for `stop` and `restart` only): one admin stops or restarts a
node, without an approval by another admin. Step-up, node-id confirmation, the
current preview digest and `drain_receipt` stay required. Deploy, provisioning,
reconciliation and a delegated `start` keep their approval rules.

No verb is advertised or enabled by this contract's publication. Production
activation requires separate owner acceptance and rollout authorization.

Source reference, not incorporated text: Oteryn-Platform,
[`docs/architecture/LIVEOPS_ARCHITECTURE.md`](https://github.com/Oteryn/Oteryn-Platform/blob/efa874f3fa2fd179c172231bb855616c01d6eb52/docs/architecture/LIVEOPS_ARCHITECTURE.md#L309),
commit `efa874f3fa2fd179c172231bb855616c01d6eb52`, **Game-server management**.
Game-side binding: [ADM-01 §12.4](ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md#124-host-lifecycle-boundary)
(the ADM-01 file in this branch is authoritative, including §5 risk semantics).
Machine contract: [host lifecycle v1](../contracts/admin-host-lifecycle/v1/README.md).

## 1. Actors and authority

| Actor | Responsibility and boundary |
|---|---|
| Platform console | Authenticates admins, permission/target checks, reason, step-up, second-admin workflow, preview and target confirmation. Requests the dedicated ops signer; never sends a shell command. |
| Admin-control agent | Owns ADM-01 gameplay orchestration and its command ledger. Obtains drain/save receipts and requests a separately authorized host transition. Its admin-control signing key cannot authorize the supervisor. |
| Unprivileged host agent | Outbound mTLS transport, SPKI pinning and revocation enforcement; relays signed bounded frames and signed receipts. No sudo, Docker group, admission signer, ops private key or release private key. |
| Root supervisor | Local, networkless, narrowly installed service. Verifies peer credentials, pinned ops key, local target inventory, controls, seq, expiry and release provenance before any effect. Owns durable host ordering, execution and receipts. |

The ops signer, admission signer, admin-control signer, Game release signer
and supervisor receipt signer are distinct keys and trust stores. Transport
identity is not command authority. The relay cannot alter arguments, invent an
approval or convert an ADM-01 operation into root authority. Root privilege is
confined to preinstalled handlers; no shell, arbitrary argv, privileged
containers, arbitrary URLs, user-selected filesystem paths, access outside the
configured node root, or unrelated system administration is expressible.
Digest-addressed inputs resolve only through pinned local staging, beneath the
node root, with symlink/traversal checks. An unavailable artifact is a refusal,
never permission to fetch an arbitrary location or run a package script.

## 2. Closed action policy

Risk meanings follow ADM-01: R2 reversible change with reason; R3 durable or
configuration change with reason and step-up; R4 destructive/service-wide,
adding second admin, impact preview and explicit confirmation. `status` uses
the conservative R2 authorization floor but has no mutation. Risk is derived
locally, never accepted from Platform. Production/test identity comes from
pinned inventory and must equal the signed environment. Stop/restart are
always R4: a node may host a world, so there is no single-node bypass of the
world-stop requirement. A production deploy and reconciliation are always R4.

All verbs use `(host_id, command_id)` as idempotency key, bound to SHA-256 of
the complete canonical unsigned envelope. All return the signed receipt of
§6. `D` below means supported dry-run; `P` means a fresh mandatory preview
for real execution, plus step-up and typed node-id confirmation. Four eyes
means requester plus **one distinct authenticated approving admin**, not two
clicks by one person. Stop and restart need one admin only (see the amendment
in the header): `approvals` stays present and must be an empty list, and a
non-empty list is refused with `invalid-params`, in a dry-run too. Approvals are bound by the ops signature to the whole
command and preview; approver identity cannot come from an editable form.

| Verb | Typed arguments | Risk | Four eyes | Dry-run/preview | Safe points | Receipt evidence |
|---|---|---|---|---|---|---|
| status | empty object | R2 | no | D | before-effect | observed state, no transition |
| start | empty object | R2 | no | D | before-effect | running or failed; existing running state is no-op |
| stop | drain_receipt SHA-256 | R4 | no | D/P | before-effect, after-drain, after-save | stopped only after process exit |
| restart | drain_receipt SHA-256 | R4 | no | D/P | before-effect, after-drain, after-save, after-switch | running only after old process exit and new readiness |
| deploy | signed release, forward/rollback, drain_receipt (null only for a rollback of a stopped unit) | R3 test / R4 production | production | D; P production | before-effect, after-drain, after-save, after-switch | pinned release switch and readiness recorded |
| apply-nodespec | nodespec_digest, expected_revision | R3 | no | D | before-effect, after-switch | revision installed atomically |
| provision-node | profile_id, nodespec_digest | R4 | yes | D/P | before-effect, reconciled | configured local node root; real provisioning out of scope |
| install-cert | certificate_digest, spki_digest | R3 | no | D | before-effect, after-switch | staged certificate validated, atomic replacement |
| clear-reconciliation | reconciliation_id, evidence_digest | R4 | yes | D/P | before-effect, reconciled | proven reconciliation gate cleared |

NodeSpec handlers may change only allowlisted configuration inside an existing
node root. They cannot stop/restart a running world, launch a new image or
provision infrastructure; such effects require their own verb and policy.
Certificate replacement changes transport material only; it cannot change
ops/release pins or supervisor policy. Provision profiles are installed,
closed local profiles, not cloud API requests, executable templates or scripts.
Reconciliation never erases a high-water mark, audit record or failed effect.

A dry run has no host effect, uses its own command id/seq, and can be performed
before collecting any second approval. R3/R4 still require step-up. For a
restart, the preview that binds the exact action (including `drain_receipt`)
is obtained after the runtime drain/save receipt exists; an earlier planning
preview cannot authorize execution. For R4
execution, supervisor recomputes the impact digest against current inventory,
revision, world/session count and the unsigned preview payload (excluding its
`digest`). Preview includes exact action, environment and targets, expires
within 120 seconds, and is invalidated by any relevant change. The real
command has a new command id/seq and the same action/targets as the preview;
its `controls.preview_digest` must equal the trusted current preview digest.
`target_confirmation` must equal the node id. The console displays affected
world and sessions before requesting confirmation. No preview reuse across
changed targets/actions/revisions. Safe-point names describe boundaries, not
permission to cancel between arbitrary system calls.

## 3. Signed bytes, types and key lifecycle

`HostEnvelope` has a closed contract discriminator
`oteryn.admin-host-lifecycle.v1`, command_id, host_id, node_id,
`action: {verb, arguments}`, environment, seq, not_before, expires_at, dry_run,
controls, optional delegation, signer_key_id and signature. Nesting verb and arguments in `action`
makes their pairing closed and rejects unrelated argument fields. Identifiers
are ASCII alphanumeric/underscore/hyphen, 1–128 bytes; reasons are printable
ASCII, 1–512 bytes. Hashes are exactly 64 lowercase hex characters, Git SHA
40 lowercase hex characters, signatures 86 unpadded base64url characters.
Numbers are unsigned JSON integers at most 2^53−1. Times are Unix seconds.
No floats, duplicate properties, trailing data or unknown fields at any depth.
Optional fields serialize explicitly as null; producers use the wire serializer.

Signed bytes use RFC 8785 JCS over the entire envelope with **only the top-level
`signature` removed**, using the existing contracts crate `signed_bytes` and
Ed25519 strict verification. Nested release signatures remain in the ops-signed
bytes. On input use the duplicate-rejecting `parse_json`, verify original
unsigned JSON, then closed typed decoding and semantic validation; never drop
unknown fields or coerce numbers before verifying. Reject a noncanonical typed
roundtrip. `verify_host_command` supplies pure fresh-command conformance checks;
it does not implement socket admission, durable retries or an executor.

The dedicated Game release signer signs the JCS release object with only its
own top-level signature removed. All of image digest, Git SHA, package digest,
rules ABI, migration scope (`none`, `expand-only`, `maintenance`), rollback_safe
and release signer key id are bound. The release-signing pipeline checks the
image digest before signing; the host records it as provenance and relies on the
package digest. Both forward and rollback require a
trusted release signature; rollback additionally requires rollback_safe=true
on the destination release. Local compatibility/migration preconditions must
also hold; the flag cannot reverse an irreversible database migration.

A deploy also selects the node configuration for the content of the release
(owner, 2026-12-21, test/staging). The package, and so the release signature,
carries the content, map and World bundle pins. The host replaces only those pins
in the selected nodespec and switches both links under one lock. A rollback
returns to the pins of its release. Every other key still needs `apply-nodespec`.

A rollback may set `drain_receipt` to null when the unit is proven stopped or failed
(owner, 2026-12-21, test/staging). There is no process to drain. The host refuses it
while the unit runs or its state is unknown, and while a reconciliation is open. A
rollback of a running node and every forward deploy still need a current receipt.
Every other release, launch and approval rule is unchanged.

Pins are provisioned out of band by the owner, scoped by purpose and inventory.
Rotation installs the new key id/public key with an explicit validity interval,
then switches the signer, drains the <=120-second overlap, then removes the
old pin. Revocation overrides overlap immediately. No key id supplied by a
command can install its own pin; admission/admin-control keys are never
fallbacks. PR-F may call conformance verification only after resolving an
unrevoked, in-window, purpose-correct local pin. Loss of revocation freshness
fails closed for mutations. Receipt verification uses the host-specific
supervisor key, not a key supplied by the relay. Key rotation does not reset
sequence or idempotency state. No production keys or seeds belong in fixtures.

## 4. Replay, ordering and crash recovery

The supervisor serializes all requests per host, across every connection and
node. `seq` is positive and exactly durable `last_seq + 1` for a fresh command;
<=last_seq is replay, greater than the next seq is out-of-order. Bootstrap
last_seq is zero. Exhaustion requires owner recovery, never wraparound. The
ops issuer serializes allocation per host. Rejected requests do not consume a
sequence. Dry runs and status do consume a sequence when accepted.

Require `not_before <= now < expires_at`, positive lifetime <=120 seconds,
with no grace period. Fail closed on an untrusted/backwards clock. Under the
host lock, authenticate first, then consult durable `(host_id, command_id)`:
identical binding returns its stored receipt, including after TTL expiry,
without repeating any effect; changed binding is idempotency-conflict. Only
then apply fresh-request sequence/time/control checks. Revoked keys cannot
retrieve outcomes through an authenticated retry. New ids cannot reuse seq.

Persist accepted binding, seq/high-water mark and receipt transactionally,
fsync before beginning effects, and retain the idempotency index and high-water
mark across process/host restart. Retain compact command-id/binding tombstones
for host lifetime; prune large receipts only to an auditable archive, never
make a pruned id executable again. Crash after acceptance resumes/reconciles
the same command at a recorded safe point. Ambiguous effects yield failure or
reconciliation with observed state, never an invented success or a new command.
A lost sequence allocation is reconciled through signed status and recorded
issuer state (`last_consumed_seq` of a rejected receipt, section 6); no
skip/reset verb exists. Non-final accepted/in-progress receipt
means durable admission only. Conflicting fresh work receives retryable busy.

## 5. Supervisor socket and hardening (PR-F requirements)

Use a root-owned AF_UNIX stream socket under the configured node management
root, with owner/group access restricted to the dedicated host-agent identity.
Immediately after accept, read SO_PEERCRED; require configured UID/GID and
expected service identity. Filesystem mode alone or a client-asserted UID is
insufficient. Check credentials on every connection. Root supervisor has no
network listener or outbound network access; staged artifacts arrive via the
unprivileged agent's authenticated path.

Each request/response frame is a four-byte unsigned big-endian payload length
followed by exactly that many UTF-8 JSON bytes. Length must be 1..65,536 before
allocation. One complete request at a time per host, including across sockets;
no pipelining. Accepted and progress receipts may precede a final receipt for
that request. Reject malformed/oversized frames and close the connection;
truncation/EOF has no implied cancellation. A 10-second deadline covers reading
a frame. An operation deadline is handler-specific and bounded by PR-F policy;
TTL is admission lifetime, not a license to abandon accepted work mid-effect.
Other connections may receive busy but cannot execute concurrently. Reconnect
uses the same signed command and retrieves durable progress/outcome.

Agent is unprivileged, no sudo and no Docker-group access, outbound mTLS only.
Both services use NoNewPrivileges, strict filesystem and home isolation,
private tmp, empty capability set, and allowlisted address families/syscalls
compatible with the installed closed handlers. Supervisor is networkless.
Enrollment uses a 15-minute, one-use, host-bound token, consumed atomically;
certificate revocation and SPKI pins are enforced. Secrets never enter argv,
receipts or logs. Sudo in the source means console step-up for privileged
approval; it does not grant sudo to the agent.

## 6. Receipts, errors and audit

`HostReceipt` binds contract, command/host/node, seq, request_digest, status,
observed state, last safe point, optional error, audit_id, time and host receipt
key id, signed with the supervisor key. Emit accepted after durable admission,
in-progress at recorded boundaries, then exactly one durable final succeeded,
failed, rejected or cancelled. A success requires verified effect evidence;
readiness, process exit, revision/release checks and drain/save proof are
stored in the audit entry referenced by audit_id. Parent orchestration verifies
the receipt key, target, request digest and final status before proceeding.
A dry-run receipt includes the `impact` payload in its supervisor signature.
Impact preview uses the separately generated `HostImpact` shape; its digest is
referenced by the signed command and recorded audit, never a relay assertion.

Closed error codes (kebab-case wire names):

| Codes | Meaning | Retryable |
|---|---|---|
| invalid-frame, invalid-params, peer-denied | framing, closed schema/bounds, local credential failure | no |
| signer-untrusted, bad-signature, wrong-target | purpose/pin/revocation, signature, inventory mismatch | no |
| expired, ttl-exceeded | early/expired admission or invalid lifetime | no |
| replay, out-of-order, idempotency-conflict | ordering or binding violation | no |
| control-missing, preview-stale | authorization/step-up/second identity/confirmation or changed impact | no |
| release-untrusted, unsafe-rollback | release provenance or destination safety | no |
| delegation-missing | missing signed delegation or authenticated ADM-01 approval | no |
| delegation-target-mismatch | parent request/operation/approval binding, owning node or approved world mismatch | no |
| delegation-verb-mismatch | signed or requested host verb differs from the authenticated approved verb | no |
| delegation-expired, delegation-consumed | expired or already-used ADM-01 delegation authorization | no |
| precondition-failed | drain/save, revision, ABI, migration or reconciliation precondition | no |
| busy, target-unavailable, internal | concurrent work, unavailable local target, internal failure | yes |

Peer/framing failures before a trustworthy command is parsed close the socket
and create a local audit record; no fabricated target-bound receipt is sent.

A `rejected` receipt answers a command whose ops signature, host and node were
verified, but which failed a fresh-request check before admission. It has state
`unknown`, safe point `before-effect`, an error and no impact, and it consumes no
sequence. It is final: the supervisor stores it before sending it, returns it for
an identical retry and does not admit the same bytes later, also when a sequence
gap was filled meanwhile. It is kept at least until the command's expiry. The
issuer must use a new command id for the next attempt. The supervisor only closes
the socket, as before, for a refusal that is not final or not provable:

- a retryable error (busy, target-unavailable, internal);
- a command whose `not_before` is still ahead of the host clock;
- idempotency-conflict, because the id already belongs to another binding;
- a refusal before the signature check, by the environment policy or by local
  trust (signer or release pin, target);
- more than 256 refusals of commands that have not expired yet.

A rejected receipt, and no other, carries `last_consumed_seq`: the host's durable
high-water mark when it was signed (zero before the first command). An issuer that
lost its counter continues at `last_consumed_seq + 1`. It must not go back on a
receipt that arrives late: only the newest `recorded_at` counts, and never a value
below a sequence it knows as consumed. A signed `status` with any sequence is
therefore enough to read the mark: it is executed, or refused with the mark.

Retryable does not authorize changing a command binding or bypassing its TTL.
Cancellation is available only through the owning orchestration at a declared
safe point; this version adds no cancellation verb. After an irreversible
boundary, reconcile to a terminal receipt instead of claiming cancellation.

`HostAuditRecord` is the bounded correlation/index record. The append-only
local audit also retains the signed envelope/receipt by request digest,
authenticated peer identity, key purpose/id, requester/approval evidence,
step-up age, preview and confirmation, release evidence, before/after revision,
each admission/check/effect/safe-point/recovery outcome and linked parent
ADM-01 operation id in the orchestrator ledger. Chain entries with
previous_digest; ship signed receipts to the authorized console audit store.
If audit admission cannot be persisted, refuse mutations. Audit every refusal
without copying untrusted payloads into free text.

Redact bearer tokens, seed material and Authorization lines before buffering,
signing or forwarding diagnostics. Use an allowlist of diagnostic fields;
drop unknown free text. Runtime buffering is bounded to 2,000 redacted records
and 4 MiB, evict oldest; forwarding is authorized and audited. Local redacted
diagnostic retention is at most 24 hours/32 MiB. Durable command tombstones
and authority audit are separate from evictable diagnostic logs. PR-F must
configure a bounded durable audit capacity, archive securely, and fail closed
on capacity exhaustion rather than silently discard authority evidence.

## 7. ADM-01 relation and acceptance limits

`node.drain` remains an ADM-01 runtime command: close admission, drain sessions,
seal gameplay and save through the owning runtime. It grants no root authority.
The supplied drain_receipt digest must resolve locally to a verified current
runtime receipt for this node, generation and saved revision, with no admission
reopened since; a hash alone is not proof. Stop/restart/deploy refuse stale or
missing evidence, except the stopped rollback of §3. `world.restart` keeps its countdown/drain/save/reopen ledger,
requests a separately signed ADM-03 transition and waits for its verified
terminal receipt before reopening. Its R3 orchestration envelope cannot lower
the R4 host-transition controls. The console obtains approval for the disruptive
ADM-01 orchestration before countdown/drain/save. After drain/save produces the
verified receipt, it obtains a fresh host preview bound to that exact receipt
and the host-action approval/confirmation before the host transition. If that
preview expires or its inputs change, obtain a new preview and confirmation;
do not reuse a planning preview from before drain/save.

### Delegated transition authorization

A transition delegated by ADM-01 `world.restart`, or by `node.drain` if that
workflow needs a host transition, MUST carry `delegation` inside the ops-signed
envelope. The closed `HostDelegation` carries `delegation_id`, operation
(`world-restart` or `node-drain`), ADM-01 `admin_operation_id`, `request_digest`
(SHA-256 of the canonical unsigned approved ADM-01 request), `approval_id`,
approved `world_id`, owning `node_id` and `approved_verb` (exactly one of
`start`, `stop`, `restart`). The identifiers refer to authenticated
ADM-01 ledger/approval evidence; strings supplied by the relay are not evidence.
Each one-use authorization is specific to one node transition. Multiple owning
nodes or restart substeps require separately approved delegation authorizations.
Delegated actions are limited to start/stop/restart; the parent cannot authorize
a deploy or a configuration change through this path.

Before fresh admission, both the orchestrating agent and supervisor MUST resolve
the parent request and its approval through authenticated evidence, require the
same operation/request digest/approval/delegation ids, approved world/node and host verb,
and verify the approval is present, unexpired and unused. The supervisor MUST
check current authenticated Game assignment evidence: the envelope's node is
assigned to that approved world and matches the delegation's node. Merely
existing in local inventory or sharing a host is insufficient. Reject a changed
world, wrong owning node, absent/stale assignment or missing parent binding;
never substitute another world, node or approval. A reassignment invalidates
the authorization until the binding is reapproved. Revalidate assignment at the
effect boundary and fence its revision so reassignment cannot race execution.

`HostVerification.delegation` is trusted resolved ADM-01 approval state, including
its authoritative expiry and consumed state; `assigned_world_id` is resolved
from the current assignment of the target node for this operation. Neither comes
from the request. `verify_host_command` compares this evidence with the signed
binding. A changed signed `approved_verb` or an action verb different from the
authenticated approved verb is rejected as `delegation-verb-mismatch`.
It rejects a missing wire delegation when the authenticated workflow
requires one, and rejects any supplied delegation without matching approval
state. The authenticated delegated ingress path MUST always provide this
context, even when the wire field is absent. It cannot downgrade a delegated
request to a direct host operation. Direct operations use null delegation and
must enter through independently authorized host-action ingress. A delegated
command, including `start`, has an R4 floor: step-up and, for execution, a
distinct approver (`start` only), current preview digest and target
confirmation. Only an
independently authorized direct `start` without delegation retains R2.
Parent approval is additional
scope evidence, not a substitute for the host-action controls. The ADM-01
`world.restart` or `node.drain` request keeps its own approval.

Consumption is durable and atomic with acceptance of the fresh host command,
its request binding and seq. Competing fresh commands cannot consume the same
authorization twice. A rejected request or a dry-run does not consume it; even
a dry-run validates its scope and live approval. Persist the consuming host
command binding and return the existing receipt on an identical authenticated
retry before fresh-admission checks, as in §4; a consumed delegation cannot
admit another command. Crash recovery resumes that same accepted command,
never resets consumption. Include delegation in impact previews and authority
audit records so the approved world/node and parent request remain reviewable.
PR-F owns evidence transport, assignment fencing and atomic consumption; this
contract's conformance checker has no persistent effects.

Consumers: Platform console/ops signer, ADM-01 orchestration agent, host agent
and root supervisor. This PR adds no runtime caller, capability advertisement,
agent integration, migrations or deployment tooling. PR-F must implement the
socket, durable ledger/recovery, hardened service units and pin lifecycle,
current-preview comparison, local artifact validation, receipt signing and
runtime evidence checks; pure contract tests do not qualify those executors.
Real infrastructure provisioning, production activation and GM observe are
outside this acceptance. The policy decisions recorded above are accepted;
the candidate contract and executor/production-activation gates otherwise
remain in effect.

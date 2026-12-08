# Game Admin mutation prerequisites

## Commit-time authority

Accepted for test, pre-production and staging. Migration 3636 installs the
revision-zero foundation. Migration 3688 enables the control role to install an
authority snapshot. Migration 3691 reapplies the activation checks and function
compatibly when 3688 has already run. A deployment stays at revision zero until
Game control installs its first snapshot. New mutation owners use the strict API
with an authenticated ADM command
and the exact targets they resolved under their domain locks. Each target
contains the signed selectors, with additional resolved scope fields where
applicable. World and Channel are separate fields. Legacy ADM-01 executors
enforce the fence after the first Game authority snapshot is installed.

Game control installs a snapshot using
`game_admin_replace_effect_authority(environment, revision, grants)`.
Revisions advance monotonically and bind a database to one environment.
Each grant has the closed shape
`{admin_id, operation, version, permission, target}`. Its target must equal
the owner's resolved target. Replace the snapshot without a grant to revoke
that grant. An empty snapshot revokes every grant. Platform sends signed
requests through the existing channel. Game control provisions the Game
authority snapshot.

The effect transaction holds a shared lock on the authority revision until
commit. Snapshot replacement takes the conflicting lock, so a revocation
ordered first denies the effect. The decision records the revision, requester,
approver, permission and resolved targets with the effect and its receipt.
Database time controls expiry, including a deferred commit check. A missing
snapshot or missing grant returns `ADM_FORBIDDEN`. An elapsed deadline returns
`ADM_EXPIRED`. These refusals are terminal for that execution attempt.

R4 execution requires both actors to have the current operation grant for each
resolved target. The R4 approval profile additionally binds the signed evidence
to the execution intent and preview.

ready: authorize_effect at crates/gameplay/durability/src/admin_effects.rs:17

## Commands, attempts and owner epochs

In the activated profile, the agent reserves a delivery in the same Game
transaction that journals it. The command fixes the issuer, logical operation
ID, canonical command digest and route. The attempt retains the exact signed
envelope, request ID, claimant and epoch. An exact registration replay is
idempotent. Reusing the command with different intent or reusing a request ID
with different signed bytes returns `ADM_IDEMPOTENCY_CONFLICT`.

Game control advances the owner using
`game_admin_set_effect_owner(route, agent_id, epoch)`. The route is
`world/<signed World UUID>` or `global` for commands without a signed World.
The durable effect owner locks and checks the original delivery at execution
and writes its receipt with the effect. A stale owner receives
`ADM_AGENT_SUPERSEDED`. A recorded attempt is read-only. Platform still
dispatches a command once.

ready: register_effect_attempt, lock_effect_attempt, record_effect_attempt at crates/gameplay/durability/src/admin_effects.rs:80

## Typed canonical previews

`oteryn.admin-effect-preview.v1` binds the operation and version, canonical
effect intent, signed target, and the owner's resolved impact and revisions.
`player.kick` v2 binds the selected session generation and route.
`world.state.set` v1 binds the expected admission revision, states, and exact
sessions selected for fencing. An outer v1 signed preview carries this
artifact's digest in the existing closed preview object. Typed artifacts can
also be signed separately for an authenticated consumer.

The preview transaction persists the typed artifact, authorization and preview
receipt together without changing gameplay state. R4 agent preflight obtains
the expected digest from the Game preview store using the authenticated
requester's exact effect intent. The effect owner recomputes the digest inside
its transaction. Missing or changed evidence yields `ADM_PREVIEW_STALE`.
Approval evidence and its active revision are additionally checked under the
R4 profile.

The pinned [signed World State fixture] covers the exact artifact and digest.

ready: EffectPreview::new at crates/admin/contracts/src/effect.rs:89 and store_effect_preview at crates/gameplay/durability/src/admin_effects.rs:147

[signed World State fixture]: ../../fixtures/adm-gpo-0-mutations/world-state-r4-preview.json

## R4 approval evidence

An authenticated Game control writer registers the closed
`oteryn.admin-effect-approval.v1` evidence using
`game_admin_record_effect_approval`. The record binds the logical execution ID,
requester, independent approver, Game preview digest, Game authority revision,
approval revision, approval time and approver step-up. It references an
already committed preview from the requester. Approver step-up is within five
minutes of approval. Approval expires in 30 minutes.

Under the effect fence, Game matches the signed approval reference and exact
preview intent, verifies both current grants for all resolved targets, and
audits the active approval revision. Game control revokes the approval with
`game_admin_revoke_effect_approval`. Revocation takes the same authority lock
and blocks a later effect. Missing, stale, mismatched or revoked evidence
returns `ADM_FORBIDDEN` at the effect boundary. The closed ADM v1 approval
object keeps its existing fields.

ready: EffectApprovalEvidence at crates/admin/contracts/src/effect.rs:169 and game_admin_record_effect_approval at apps/game-server/migrations/3636_admin_effect_foundation.sql:386

## Authenticated effect ledger and no-effect proof

The Game control reader names issuer, immutable command ID and digest, original
request ID, and the authenticated current owner and epoch. Game takes a cut
under the route and attempt locks. A committed attempt returns its original
receipt and original epoch. A missing or conflicting binding yields no
evidence. A pending attempt reports `issued_unknown` until the owner either
commits or durably closes it. An authenticated close seals the exact attempt
before returning `no_effect`. A replacement owner can close a superseded
attempt while preserving its original request and epoch.

The agent recovers lost replies and seals authoritative pre-effect refusals
through the same ledger. It publishes a refusal only after the no-effect
receipt has committed and carries that receipt's ID in the existing
`game_ledger_id`. A new delivery requires the previous attempt's durable
no-effect state and the same immutable command. The original receipt can
never be published as the current epoch's delivery.

The Game control API signs `oteryn.admin-effect-ledger.v1` evidence after
committing the cut. The verifier checks the signature against the trusted
current Game result key and uses the original receipt unchanged. This
evidence is a separate schema from the closed v1 result envelope.

ready: read_effect_ledger at crates/gameplay/durability/src/admin_effects.rs:183 and signed_effect_ledger at crates/admin/agent/src/store.rs:690

## Deferred Game stages

The signed operation's typed params bind the job plan digest and its execution
window. The Game owner admits `oteryn.admin-effect-job.v1` with the authorized
parent receipt. The ordered plan is immutable. Every stage has a distinct ID,
a named Game service operation, exact targets, a deadline, and the expected
digest of the owner's locked revisions. Operation lanes own the closed stage
params and compute the observed digest under their domain locks.

Game control provisions a separate authority decision for each stage and owner
epoch using `game_admin_provision_stage_authority`. The durable stage checks
the plan, preceding receipts, current route owner, active authority decision,
current requester and approver grants, and any active R4 approval. It also
verifies the observed revisions. If a stage refuses, commit its refusal
receipt without applying the effect. A successful stage commits its effect
and receipt together. The database blocks a commit with missing or expired
stage receipt evidence.

A replacement owner uses the authenticated `game_admin_read_effect_stage` cut
before retrying an unknown stage. It can close a superseded stage and provision
a fresh authorization for that stage. Earlier committed receipts remain
authoritative. A fresh R4 approval may be supplied to stage provisioning for
the same immutable plan and preview. None of these APIs add fields to the
envelope used by existing ADM v1 operations.

ready: admit_effect_job, begin_effect_stage, commit_effect_stage, read_effect_stage at crates/gameplay/durability/src/admin_effects.rs:204

## Operation versions and result schema revisions

Keep the existing hello and result frames by default. The legacy hello lists
the implemented operation/version pairs, including `player.kick` version 2.
The agent accepts only those advertised pairs in legacy mode.

Set `negotiate_wire_versions = true` on an agent whose Platform peer supports
the extended hello. The hello adds `"result_schema_revisions": [1, 2]` to the
existing frame. Platform replies on the authenticated connection with an object
containing its supported pairs and revisions.

```json
{
  "operations": [{"operation": "admin.policy.get", "version": 1}],
  "result_schema_revisions": [1, 2]
}
```

The agent accepts only pairs present in both lists. The signed request's
`operation_version` selects the payload schema for that operation. An
unnegotiated pair is refused before nonce claim, journal admission or executor
dispatch. A null hello reply selects the legacy pairs and revision 1. A
malformed explicit reply or one without a shared result revision ends the
session.

The highest shared result schema revision applies to fresh deliveries.
Revision 1 keeps its bare envelope. The agent maps ADM5 refusal codes to
legacy codes and re-signs when a downgrade is needed. Revision 2 adds the required
numeric `result_schema_revision` member with value `2` to the existing
envelope and covers it in the signature. Operation payload schemas stay
selected by operation and version. The [revision 2 schema] also includes the
ADM5 result payloads and typed refusal codes.
Acknowledgment stays `{"status":"recorded"}`. Retained signed deliveries retry
byte for byte when their revision is shared in the current session.

Account executors can build signed pending frames with
`Agent::pending_account_result` and `PendingAccountResult`.
Both `accepted` and `in_progress` carry null `result`, `error`,
`dry_run_preview` and `completed_at`. Accepted has null `progress`.
In-progress requires progress with `of > 0` and `step <= of`. The executor
owns the pending stage and terminal receipt lifecycle.

ready: result-schema-revision

## Platform hand-off

The [mutation fixtures] pin the World State preview and approval evidence,
ledger outcomes, and deferred plan. Fixture set SHA-256 is
`623ac2a40e5cab1cd7af456bf7bcadbc3148d66e03a6566ad141eaa56fdb81ea` (`LC_ALL=C sha256sum *.json | sha256sum`).
Use the full migration chain when qualifying a fresh database.

[mutation fixtures]: ../../fixtures/adm-gpo-0-mutations/
[revision 2 schema]: revisions/2/result.schema.json
